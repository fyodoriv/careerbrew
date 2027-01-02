//! The native day watcher loop (#1421). The expected answers are Python's,
//! recorded by `tests/oracles/day_watch_loop.py`. Every home is synthetic,
//! and the only "Python" is a script that counts its starts.
#[path = "common/collector.rs"]
mod collector;
mod common;
#[path = "common/day_plan.rs"]
mod day_plan;

use careerbrew_day::watch::{in_work_hours, next_wait};
use careerbrew_workexec::watch::day_watcher_running;
use serde_json::Value;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

const BIN: &str = env!("CARGO_BIN_EXE_careerbrew-native");

fn record() -> Value {
    serde_json::from_str(include_str!("fixtures/watch_loop.json")).unwrap()
}

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

/// What `careerbrew init` writes, as plain files.
struct Home {
    dir: tempfile::TempDir,
}

impl Home {
    fn new() -> Self {
        let home = Home {
            dir: tempfile::tempdir().unwrap(),
        };
        home.write(".plaintext", "");
        for name in [
            "day/calendars.yaml",
            "mail.yaml",
            "profile.yaml",
            "sensitive-terms.txt",
            "settings.yaml",
            "work/sources.yaml",
        ] {
            let example = repo().join("profile/examples").join(name);
            home.write(name, &fs::read_to_string(example).unwrap());
        }
        home.write("day/watch.json", "{\"state\": \"on\"}");
        // Each start appends one line and saves a new cycle, as a turn does.
        let script = home.dir.path().join("python");
        fs::write(
            &script,
            "#!/bin/sh\necho \"$*\" >> \"$HOME/python.log\"\n\
             echo $$ > \"$HOME/child.pid\"\n\
             [ -f \"$HOME/spawn\" ] && { sleep 30 & echo $! > \"$HOME/grandchild.pid\"; }\n\
             while [ -f \"$HOME/hold\" ]; do sleep 0.05; done\n\
             n=$(wc -l < \"$HOME/python.log\")\n\
             a=$(cat \"$HOME/added\" 2>/dev/null || echo 0)\n\
             printf '{\"state\": \"on\", \"last_cycle\": {\"at\": \"%s\", \"added\": %s}}' \"$n\" \"$a\" > \"$CAREERBREW_HOME/day/watch.json\"\n\
             echo >> \"$HOME/done.log\"\n",
        )
        .unwrap();
        fs::set_permissions(script, fs::Permissions::from_mode(0o700)).unwrap();
        home
    }

    fn data(&self) -> PathBuf {
        self.dir.path().join("data")
    }

    fn write(&self, name: &str, text: &str) {
        let path = self.data().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn command(&self, args: &[&str]) -> Command {
        self.command_at(Path::new(BIN), args)
    }

    fn command_at(&self, program: &Path, args: &[&str]) -> Command {
        let record = record();
        let mut cmd = Command::new(program);
        cmd.args(args)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", self.dir.path())
            .env(
                "CAREERBREW_HOME",
                careerbrew_vault::test_home::marked(self.data()),
            )
            .env("CAREERBREW_NATIVE_REPO", repo())
            .env("CAREERBREW_NATIVE_PYTHON", self.dir.path().join("python"))
            .env("CAREERBREW_NOTIFY", "off")
            .env("CAREERBREW_NOW", record["now"].as_str().unwrap())
            .env("TZ", record["zone"].as_str().unwrap())
            .env("COLUMNS", "80")
            .stdin(Stdio::null());
        cmd
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }

    /// One turn of the loop, then it stops.
    fn turn(&self) {
        let out = self.run(&["__day-watch", "--interval=1", "--turns=1"]);
        assert!(out.status.success(), "{out:?}");
    }

    fn python_starts(&self) -> Vec<String> {
        fs::read_to_string(self.dir.path().join("python.log"))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    fn state(&self) -> Value {
        // A reader can meet a write in progress.
        fs::read_to_string(self.data().join("day/watch.json"))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    fn cycles(&self) -> usize {
        fs::read_to_string(self.data().join("logs/events.jsonl"))
            .unwrap_or_default()
            .matches("\"day.cycle\"")
            .count()
    }

    /// Change the state word under the watcher's state lock, as the CLI does.
    fn set_state(&self, word: &str) {
        let lock = fs::File::create(self.data().join("day/watch.state.lock")).unwrap();
        lock.lock().unwrap();
        let mut state = self.state();
        state["state"] = word.into();
        // A rename, so the loop never reads half a file.
        self.write("day/watch.json.new", &state.to_string());
        let day = self.data().join("day");
        fs::rename(day.join("watch.json.new"), day.join("watch.json")).unwrap();
    }

    /// `day watch off` saves its state before it signals the loop. A bare
    /// kill can meet the wake of an `on` that is still pending: Linux runs
    /// the later handler first, and a loop whose state says on stays (#3058).
    fn set_off(&self) {
        self.set_state("off");
    }

    /// The event rows without their clock and usage values.
    fn events(&self) -> Vec<Value> {
        fs::read_to_string(self.data().join("logs/events.jsonl"))
            .unwrap_or_default()
            .lines()
            .map(|line| {
                let mut row: Value = serde_json::from_str(line).unwrap();
                let fields = row.as_object_mut().unwrap();
                for name in ["ts", "v", "cpu_ms", "rss_mb", "ms", "via"] {
                    fields.remove(name);
                }
                row
            })
            .collect()
    }
}

/// A running loop. It is killed when the test ends.
struct Watcher(Child);

impl Drop for Watcher {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Watcher {
    fn signal(&self, name: &str) {
        let sent = Command::new("/bin/kill")
            .args([name, &self.0.id().to_string()])
            .status()
            .unwrap();
        assert!(sent.success());
    }
}

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(30);
    while !done() {
        assert!(Instant::now() < end, "timeout: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn start(home: &Home, env: &[(&str, &str)]) -> Watcher {
    let mut cmd = home.command(&["__day-watch"]);
    cmd.envs(env.iter().copied()).stdout(Stdio::null());
    let watcher = Watcher(cmd.spawn().unwrap());
    let pid = u64::from(watcher.0.id());
    until("the watcher starts", || {
        home.state()["pid"].as_u64() == Some(pid)
    });
    watcher
}

fn start_logged(home: &Home, log: &Path) -> Watcher {
    let mut cmd = home.command(&["__day-watch"]);
    cmd.stdout(fs::File::create(log).unwrap());
    let watcher = Watcher(cmd.spawn().unwrap());
    let pid = u64::from(watcher.0.id());
    until("the watcher starts", || {
        home.state()["pid"].as_u64() == Some(pid)
    });
    watcher
}

/// How many times the log has `line`.
fn said(log: &Path, line: &str) -> usize {
    fs::read_to_string(log).unwrap().matches(line).count()
}

#[test]
fn work_hours_and_waits_are_pythons() {
    let record = record();
    for row in record["work_hours"].as_array().unwrap() {
        let text = |name: &str| row[name].as_str().unwrap();
        let now = chrono::NaiveDateTime::parse_from_str(text("now"), "%Y-%m-%dT%H:%M:%S").unwrap();
        let weekends = row["weekends"].as_bool().unwrap();
        assert_eq!(
            in_work_hours(
                now,
                text("start"),
                text("end"),
                weekends,
                &Default::default()
            ),
            row["work"].as_bool(),
            "{row}"
        );
    }
    let waits = &record["waits"];
    let base = waits["base"].as_u64().unwrap();
    let mut wait = base;
    let seconds: Vec<u64> = waits["added"]
        .as_array()
        .unwrap()
        .iter()
        .map(|added| {
            wait = next_wait(base, wait, added.as_u64().unwrap());
            wait
        })
        .collect();
    assert_eq!(serde_json::json!(seconds), waits["seconds"]);
}

#[test]
fn plaintext_board_warns_once_and_keeps_running() {
    let home = Home::new();
    home.write("work/board.jsonl",concat!(r#"{"id":"b1","kind":"claim","task":"issue:sample/one#42","number":1,"chat":"a","host":"codex","process":{"pid":2147483647,"started_at":"old"},"at":"2026-12-02T12:00:00Z","text":"","answers":null}"#,"\n"));
    let before = fs::read(home.data().join("work/board.jsonl")).unwrap();
    let out = home.run(&["__day-watch", "--interval=1", "--turns=2"]);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        String::from_utf8(out.stdout)
            .unwrap()
            .matches("watcher: cannot return tasks")
            .count(),
        1
    );
    assert_eq!(
        fs::read(home.data().join("work/board.jsonl")).unwrap(),
        before
    );
    assert_eq!(home.state()["last_cycle"]["added"], 0);
}

#[test]
fn two_quiet_turns_leave_what_python_leaves() {
    let home = Home::new();
    home.write("day/watch.loop.999999.lock", "999999");
    // The second turn also meets the first one's `watch.loop.lock`.
    home.turn();
    home.turn();
    assert_eq!(home.python_starts(), Vec::<String>::new());
    let want = &record()["quiet_turns"];
    let events: Vec<Value> = home
        .events()
        .into_iter()
        .filter(|row| !row["event"].as_str().unwrap().starts_with("day.watch."))
        .collect();
    assert_eq!(serde_json::json!(events), want["events"]);
    let state = home.state();
    assert_eq!(state["last_plan_day"], want["state"]["last_plan_day"]);
    assert_eq!(state["last_inbox"], want["state"]["last_inbox"]);
    assert_eq!(state["last_cycle"]["added"], want["state"]["added"]);
    for file in want["files"].as_array().unwrap() {
        let file = file.as_str().unwrap();
        assert!(home.data().join(file).exists(), "missing {file}");
    }
}

/// Twenty turns in a home with planned tasks, a goal, results of today, both
/// tasks and results, and an empty goal (#1665), and with a results file of
/// an earlier day, with and without tasks (#1835): no Python starts, and the
/// first two turns leave what Python's two turns leave.
#[test]
fn twenty_turns_with_work_need_no_python() {
    let mut record = record();
    // Intentional difference #3337: on December 3 the graphs goal rotates
    // to lesson, cards and mistakes. Coding comes first on the weekly list.
    let goals = &mut record["work_turns"]["goals"];
    let suggestion = &mut goals["state"]["last_suggestion"];
    assert_eq!(*suggestion, "study:goal:exercise");
    *suggestion = "study:goal:lesson".into();
    let saved = &mut goals["saved"];
    let plan = &mut saved["day/plan-2026-12-03.json"];
    let mut data: Value = serde_json::from_str(plan.as_str().unwrap()).unwrap();
    let blocks = data["schedule"].as_array_mut().unwrap();
    let coding = blocks.remove(0);
    assert_eq!(coding["task"], "goal:exercise");
    for (block, (start, end)) in
        blocks
            .iter_mut()
            .zip([("10:00", "10:10"), ("10:15", "10:25"), ("10:30", "10:40")])
    {
        block["start"] = format!("2026-12-03T{start}-05:00").into();
        block["end"] = format!("2026-12-03T{end}-05:00").into();
    }
    *plan = serde_json::to_string_pretty(&data).unwrap().into();
    let log = &mut saved["day/log-2026-12-03.md"];
    *log = log
        .as_str()
        .unwrap()
        .replace(
            "This week: Mistake review: your prevention cards",
            "This week: Coding: 1 exercise(s) in graphs",
        )
        .into();
    for event in goals["events"].as_array_mut().unwrap() {
        if event["event"] == "day.plan" {
            assert_eq!(event["tasks"], 4);
            event["tasks"] = 3.into();
        }
    }
    for name in [
        "tasks",
        "goals",
        "results",
        "shipped",
        "empty_goal",
        "earlier_results",
        "proposed",
        "recorded",
        "passed_goal",
        "two_proposed",
        "decided_proposal",
        "two_passed_goals",
        "earlier_shipped",
    ] {
        let want = &record["work_turns"][name];
        let home = Home::new();
        let text = |value: &Value| value.as_str().unwrap().to_owned();
        for input in want["inputs"].as_array().unwrap() {
            home.write(&text(&input["path"]), &text(&input["text"]));
        }
        let turn = || {
            let out = home.run(&["__day-watch", "--interval=1", "--turns=1"]);
            assert!(out.status.success(), "{name}: {out:?}");
            let said = String::from_utf8(out.stdout).unwrap();
            assert!(!said.contains("failed"), "{name}: {said}");
        };
        turn();
        turn();
        assert_eq!(home.python_starts(), Vec::<String>::new(), "{name}");
        let events: Vec<Value> = home
            .events()
            .into_iter()
            .filter(|row| !row["event"].as_str().unwrap().starts_with("day.watch."))
            .collect();
        assert_eq!(serde_json::json!(events), want["events"], "{name}");
        let state = home.state();
        for field in ["last_plan_day", "last_inbox", "last_suggestion"] {
            assert_eq!(state[field], want["state"][field], "{name}: {field}");
        }
        assert_eq!(
            state["last_cycle"]["added"], want["state"]["added"],
            "{name}"
        );
        for file in want["files"].as_array().unwrap() {
            let file = file.as_str().unwrap();
            assert!(home.data().join(file).exists(), "{name}: missing {file}");
        }
        let saved = || {
            for (file, content) in want["saved"].as_object().unwrap() {
                let got = fs::read_to_string(home.data().join(file)).unwrap();
                // #816: the parser shipment earns delivery.
                assert_eq!(
                    got,
                    content
                        .as_str()
                        .unwrap()
                        .replace("closes promotion gap ;", "closes promotion gap delivery;"),
                    "{name}: {file}"
                );
            }
        };
        saved();
        for _ in 2..20 {
            turn();
        }
        assert_eq!(home.python_starts(), Vec::<String>::new(), "{name}");
        assert_eq!(home.cycles(), 20, "{name}");
        saved();
    }
}

/// An unquoted date on a completed goal still takes the Python planner.
/// The interpreter stub records the handover without contacting a service.
fn handover_files() -> Vec<(&'static str, String)> {
    vec![
        ("work/tasks.yaml", ONE_TASK.to_owned()),
        ("goals.yaml", "long_term: []\nqueue:\n- id: graphs\n  kind: learn\n  title: Learn graph search\n  date: 2026-01-05\n".to_owned()),
    ]
}

#[test]
fn a_broken_subscription_does_not_hide_a_healthy_calendar_at_startup() {
    for args in [
        &["start", "--no-web", "--no-watch"][..],
        &["__day-watch", "--interval=1", "--turns=1"],
    ] {
        let home = Home::new();
        home.write("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n");
        home.write("day/calendars.yaml", "calendars:\n- {kind: ics, url: 'env:CB_BROKEN_LINK'}\n- {kind: ics, path: ~/working.ics}\n");
        let link = home.dir.path().join("bad.ics");
        fs::write(&link, "BEGIN:VCALENDAR\nBEGIN:VEVENT\nEND:VCALENDAR\n").unwrap();
        fs::write(home.dir.path().join("working.ics"), "BEGIN:VCALENDAR\nVERSION:2.0\nBEGIN:VEVENT\nUID:sample\nSUMMARY:Healthy meeting\nDTSTART:20261203T010000Z\nDTEND:20261203T013000Z\nEND:VEVENT\nEND:VCALENDAR\n").unwrap();
        let output = home
            .command(args)
            .env("CB_BROKEN_LINK", format!("file://{}", link.display()))
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert!(home.python_starts().is_empty());
        assert!(home.events().iter().any(|e| e["event"] == "calendar.error"));
        let rows = fs::read_to_string(home.data().join("day/2026-12-03.jsonl")).unwrap();
        assert!(rows.contains("Healthy meeting"), "{rows}");
    }
}

const ASSIGNED_JIRA: &str =
    r#"{"issues":[{"key":"SYN-2","fields":{"summary":"Synthetic assigned ticket"}}]}"#;

#[test]
fn invalid_assignments_record_a_failed_inbox_step() {
    let home = Home::new();
    home.write("work/tasks.yaml", ONE_TASK);
    home.write("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n");
    home.write("work/connectors.yaml", "connectors:\n- kind: jira\n  base_url: https://jira.example.invalid\n  token: env:CB_SYNTH_ITEM\n");
    let fixtures = home.dir.path().join("replies");
    let jira = fixtures.join("jira.example.invalid");
    fs::create_dir_all(&jira).unwrap();
    fs::write(jira.join("rest_api_3_myself.json"), "{}").unwrap();
    fs::write(jira.join("rest_api_3_search_jql.json"), "{}").unwrap();
    let out = home
        .command(&["day", "watch", "once"])
        .env("CAREERBREW_HTTP_FIXTURES", &fixtures)
        .env("CB_SYNTH_ITEM", "synthetic")
        .output()
        .unwrap();
    assert!(
        out.status.success()
            && String::from_utf8_lossy(&out.stderr).contains("Ticket lookup failed"),
        "{out:?}"
    );
    assert!(home
        .events()
        .iter()
        .any(|row| row["event"] == "day.source.error"
            && row["source_kind"] == "inbox"
            && row["error"] == "invalidticketlist"));
    assert!(home
        .events()
        .iter()
        .any(|row| row["event"] == "day.inbox" && row["status"] == "partial"));
}

#[test]
fn missing_ticket_list_keeps_assignments_and_adds_an_impact_question() {
    let home = Home::new();
    home.write("work/tasks.yaml", ONE_TASK);
    home.write("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n");
    home.write("work/connectors.yaml", "connectors:\n- kind: jira\n  base_url: https://jira.example.invalid\n  token: env:CB_SYNTH_ITEM\n");
    let fixtures = home.dir.path().join("replies");
    let jira = fixtures.join("jira.example.invalid");
    fs::create_dir_all(&jira).unwrap();
    fs::write(jira.join("rest_api_3_myself.json"), "{}").unwrap();
    let reply = jira.join("rest_api_3_search_jql.json");
    let turn = || {
        home.command(&["day", "watch", "once"])
            .env("CAREERBREW_HTTP_FIXTURES", &fixtures)
            .env("CB_SYNTH_ITEM", "synthetic")
            .output()
            .unwrap()
    };
    fs::write(&reply, ASSIGNED_JIRA).unwrap();
    let first = turn();
    let inbox = home.data().join("day/inbox.json");
    assert!(
        first.status.success() && fs::read_to_string(&inbox).unwrap().contains("SYN-2"),
        "{first:?}"
    );
    fs::write(reply, r#"{"errorMessages":["Unavailable"]}"#).unwrap();
    home.write(
        "day/2026-12-03.jsonl",
        record()["work_turns"]["shipped"]["inputs"][1]["text"]
            .as_str()
            .unwrap(),
    );
    fs::remove_file(home.data().join("day/log-2026-12-03.md")).unwrap();
    let out = turn();
    assert!(
        out.status.success()
            && String::from_utf8_lossy(&out.stderr).contains("Ticket lookup failed"),
        "{out:?}"
    );
    let saved = fs::read_to_string(inbox).unwrap();
    assert!(
        saved.contains("SYN-2") && saved.contains("\"impact\""),
        "{saved}"
    );
}

#[test]
fn fractional_cursors_keep_the_fresh_source_and_poll_the_due_one() {
    for (fresh, due) in [("mail", "feed"), ("feed", "mail")] {
        let home = Home::new();
        let later = "2099-12-03T08:00:00.123456";
        let earlier = "2020-12-03T08:00:00.5";
        let saved =
            serde_json::json!({(fresh):{"at":later,"ok":true}, (due):{"at":earlier,"ok":true}});
        home.write("day/cursors.json", &saved.to_string());
        let turn = home.run(&["day", "watch", "once"]);
        assert!(turn.status.success(), "{turn:?}");
        assert!(home.python_starts().is_empty());
        let cursors: Value =
            serde_json::from_slice(&fs::read(home.data().join("day/cursors.json")).unwrap())
                .unwrap();
        assert_eq!(cursors[fresh], saved[fresh]);
        assert_eq!(cursors[due]["ok"], true);
        assert_ne!(cursors[due]["at"], earlier);
    }
}

#[test]
fn one_bad_slack_feed_leaves_the_other_reader_running() {
    for (field, days, after) in [
        ("token: 3", "'7'", "2026-11-25"),
        (
            "token: env:CB_SYNTH_ITEM, feed_queries: 3",
            "3.75",
            "2026-11-29",
        ),
        (
            "token: env:CB_SYNTH_ITEM, feed_days: bad",
            "true",
            "2026-12-01",
        ),
        (
            "token: env:CB_SYNTH_ITEM, feed_days: '99999999999999999999'",
            "false",
            "2026-12-02",
        ),
        (
            "token: env:CB_SYNTH_ITEM, feed_days: null",
            "-1.9",
            "2026-12-03",
        ),
    ] {
        let home = Home::new();
        home.write("work/tasks.yaml", ONE_TASK);
        home.write("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n");
        home.write("work/connectors.yaml",&format!("connectors:\n- {{kind: slack, {field}}}\n- {{kind: slack, token: env:CB_SYNTH_ITEM, api: 3, feed_queries: [3], feed_days: {days}}}\n"));
        let fixtures = home.dir.path().join("replies");
        let slack = fixtures.join("slack.com");
        fs::create_dir_all(&slack).unwrap();
        fs::write(
            slack.join("api_auth.test.json"),
            r#"{"ok":true,"user_id":"U0"}"#,
        )
        .unwrap();
        fs::write(
            slack.join("api_search.messages.json"),
            r#"{"ok":true,"messages":{"matches":[]}}"#,
        )
        .unwrap();
        // Only the second feed searches this exact window. Evidence and default queries see no messages.
        fs::write(
            slack.join(format!("api_search.messages@query=3%20after%3A{after}&count=100.json")),
            r#"{"ok":true,"messages":{"matches":[{"ts":"1796288400.000001","user":"U1","text":"Synthetic second reader","channel":{"id":"D2","is_im":true}}]}}"#,
        ).unwrap();
        let output = home
            .command(&["__day-watch", "--interval=1", "--turns=1"])
            .env("CAREERBREW_HTTP_FIXTURES", fixtures)
            .env("CB_SYNTH_ITEM", "synthetic")
            .output()
            .unwrap();
        assert!(output.status.success(), "{field}: {output:?}");
        assert!(home.python_starts().is_empty(), "{field}");
        let events = home.events();
        assert!(
            events
                .iter()
                .any(|e| e["event"] == "work.feed.error" && e["source_kind"] == "slack"),
            "{field}: {events:?}"
        );
        assert!(
            events
                .iter()
                .any(|e| e["event"] == "work.feed.pull" && e["sources"] == 2 && e["errors"] == 1),
            "{field}: {events:?}"
        );
        let feed = fs::read_to_string(home.data().join("work/feed/events.jsonl")).unwrap();
        assert!(
            feed.lines()
                .any(|line| serde_json::from_str::<Value>(line).unwrap()["id"]
                    == "slack:D2:1796288400.000001"),
            "{days}: {feed}"
        );
        assert!(home.data().join("day/plan-2026-12-03.json").is_file());
    }
}

/// Evidence uses the configured search window and JQL. Assignments use
/// a separate query for open tickets and must survive either source error.
#[test]
fn a_bad_jira_evidence_query_still_proposes_assigned_tickets() {
    for setting in ["days: 'bad'", "jql: 3"] {
        let home = Home::new();
        home.write("work/tasks.yaml", ONE_TASK);
        home.write("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n");
        home.write(
            "work/connectors.yaml",
            &format!("connectors:\n- kind: jira\n  base_url: https://jira.example.invalid\n  token: env:CB_SYNTH_ITEM\n  {setting}\n"),
        );
        let fixtures = home.dir.path().join("replies");
        let jira = fixtures.join("jira.example.invalid");
        fs::create_dir_all(&jira).unwrap();
        fs::write(jira.join("rest_api_3_myself.json"), "{}").unwrap();
        fs::write(jira.join("rest_api_3_search_jql.json"), ASSIGNED_JIRA).unwrap();
        let output = home
            .command(&["__day-watch", "--interval=1", "--turns=1"])
            .env("CAREERBREW_HTTP_FIXTURES", fixtures)
            .env("CB_SYNTH_ITEM", "synthetic")
            .output()
            .unwrap();
        assert!(output.status.success(), "{setting}: {output:?}");
        assert!(home.python_starts().is_empty(), "{setting}");
        let events = home.events();
        assert!(
            events
                .iter()
                .any(|e| e["event"] == "work.collect.error" && e["source_kind"] == "jira"),
            "{setting}: {events:?}"
        );
        assert!(events
            .iter()
            .any(|e| e["event"] == "work.collect" && e["errors"] == 1));
        let inbox = fs::read_to_string(home.data().join("day/inbox.json")).unwrap();
        assert!(inbox.contains("Add a task for SYN-2"), "{setting}: {inbox}");
    }
}

#[test]
fn a_failed_jira_source_does_not_block_github_at_start_or_during_a_turn() {
    for args in [
        &["__day-watch", "--interval=1", "--turns=1"][..],
        &["start", "--no-web", "--no-watch"],
    ] {
        let home = Home::new();
        home.write("work/tasks.yaml", ONE_TASK);
        home.write("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n");
        home.write("work/connectors.yaml", concat!(
            "connectors:\n",
            "- {kind: jira, base_url: 'http://remote.example.invalid', token: 'env:CB_SYNTH_ITEM'}\n",
            "- {kind: github, api: 'http://[::1]:8123', user: sample, token: 'env:CB_SYNTH_ITEM'}\n",
        ));
        let fixtures = home.dir.path().join("replies");
        for (path, data) in [
            ("remote.example.invalid/rest_api_3_myself", "{}"),
            (
                "remote.example.invalid/rest_api_3_search_jql",
                ASSIGNED_JIRA,
            ),
            (
                "[::1]:8123/search_issues",
                r#"{"items":[{"id":7,"title":"Healthy source","created_at":"2026-12-03T08:00:00Z"}]}"#,
            ),
        ] {
            let file = fixtures.join(format!("{path}.json"));
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, data).unwrap();
        }
        let output = home
            .command(args)
            .env("CAREERBREW_HTTP_FIXTURES", fixtures)
            .env("CB_SYNTH_ITEM", "synthetic")
            .output()
            .unwrap();
        assert!(output.status.success(), "{args:?}: {output:?}");
        assert!(home.python_starts().is_empty());
        let events = home.events();
        assert!(
            events
                .iter()
                .any(|e| e["event"] == "work.collect.error" && e["source_kind"] == "jira"),
            "{events:?}"
        );
        assert!(events
            .iter()
            .any(|e| e["event"] == "work.collect" && e["errors"] == 1));
        let evidence = fs::read_to_string(home.data().join("work/evidence.jsonl")).unwrap();
        assert!(evidence.contains("Healthy source"), "{evidence}");
        let inbox = fs::read_to_string(home.data().join("day/inbox.json")).unwrap_or_default();
        assert!(!inbox.contains("SYN-2"), "{args:?}: {inbox}");
    }
}

#[test]
fn invalid_connector_settings_report_the_source_before_any_request() {
    let (base, received) = collector::collector();
    for (kind, setting, reason) in [
        (
            "jira",
            format!("base_url: '{base}', email: 7, days: 'bad'"),
            "days must be",
        ),
        (
            "jira",
            "base_url: 'http://remote.example.invalid'".into(),
            "base_url needs HTTPS",
        ),
        (
            "github",
            "api: 'http://[2001:db8::1]'".into(),
            "api needs HTTPS",
        ),
        ("github", "api: 3".into(), "api must be text"),
        ("jira", "base_url: 3".into(), "base_url must be text"),
        (
            "jira",
            format!("base_url: '{base}', jql: 3"),
            "jql must be text",
        ),
        ("github", "token: 3".into(), "token must be text"),
        ("jira", "token: 3".into(), "token must be text"),
        ("zoom", "token: 3".into(), "token must be text"),
        ("gdocs", "token: 3".into(), "token must be text"),
        ("slack", "query: 3".into(), "query must be text"),
        ("outlook", "api: 3".into(), "api must be text"),
        ("pagerduty", "api: 3".into(), "api must be text"),
        (
            "pagerduty",
            "days: 0, feed_days: bad".into(),
            "feed_days must be",
        ),
    ] {
        let home = Home::new();
        home.write("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n");
        let token = if setting.starts_with("token:") {
            ""
        } else {
            ", token: 'env:CB_SYNTH_ITEM'"
        };
        home.write(
            "work/connectors.yaml",
            &format!("connectors:\n- {{kind: {kind}, {setting}{token}}}\n"),
        );
        let output = home
            .command(&["work", "collect"])
            .env("CB_SYNTH_ITEM", "synthetic")
            .output()
            .unwrap();
        assert_eq!(received.try_iter().count(), 0, "{setting}");
        assert!(home.python_starts().is_empty(), "{setting}");
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stdout)
                .contains(&format!("source error {kind}: {reason}")),
            "{output:?}"
        );
    }
}

/// Every registered reader runs once. Unknown kinds do not become failed sources.
#[test]
fn watcher_and_start_collect_the_configured_readers() {
    for args in [
        &["__day-watch", "--interval=1", "--turns=1"][..],
        &["start", "--no-web", "--no-watch"],
    ] {
        let home = Home::new();
        home.write("work/tasks.yaml", ONE_TASK);
        home.write("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n");
        let configs = [
            "kind: github, user: 42, days: '30'",
            "kind: jira, base_url: 'https://tickets.example.invalid', email: 7, days: '10'",
            "kind: slack",
            "kind: gdocs",
            "kind: zoom, days: 40000",
            "kind: outlook",
            "kind: pagerduty",
            "kind: unknown",
            "kind: github, user: sample, days: 'bad'",
            "kind: github, user: sample, days: -9223372036854775808",
        ];
        let mut sources = "connectors:\n".to_owned();
        for row in configs {
            sources.push_str(&format!("- {{{row}, token: 'env:CB_SYNTH_ITEM'}}\n"));
        }
        home.write("work/connectors.yaml", &sources);
        let fixtures = home.dir.path().join("replies");
        for (path, data) in [
            ("api.github.com/search_issues", r#"{"items":[]}"#),
            ("tickets.example.invalid/rest_api_3_myself", "{}"),
            (
                "tickets.example.invalid/rest_api_3_search_jql",
                r#"{"issues":[]}"#,
            ),
            ("slack.com/api_search.messages", r#"{"ok":true}"#),
            ("www.googleapis.com/drive_v3_files", r#"{"files":[]}"#),
            (
                "api.zoom.us/v2_users_me_meetings",
                r#"{"meetings":[{"uuid":"sample","topic":"Synthetic meeting","start_time":"2026-12-03T08:00:00Z"}]}"#,
            ),
            (
                "graph.microsoft.com/v1.0_me_calendarView",
                r#"{"value":[]}"#,
            ),
            ("api.pagerduty.com/users_me", r#"{"user":{"id":"sample"}}"#),
            (
                "api.pagerduty.com/users_sample_log_entries",
                r#"{"log_entries":[],"more":false}"#,
            ),
        ] {
            let file = fixtures.join(format!("{path}.json"));
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, data).unwrap();
        }
        let output = home
            .command(args)
            .env("CAREERBREW_HTTP_FIXTURES", fixtures)
            .env("CB_SYNTH_ITEM", "synthetic")
            .output()
            .unwrap();
        assert!(output.status.success(), "{args:?}: {output:?}");
        assert!(home.python_starts().is_empty(), "{args:?}");
        let events = home.events();
        let kinds: Vec<_> = events
            .iter()
            .filter(|e| e["event"] == "connector.run")
            .map(|e| e["source_kind"].as_str().unwrap())
            .collect();
        assert_eq!(
            kinds,
            [
                "github",
                "jira",
                "slack",
                "gdocs",
                "zoom",
                "outlook",
                "pagerduty"
            ],
            "{args:?}"
        );
        assert!(events
            .iter()
            .any(|row| row["event"] == "work.collect" && row["errors"] == 2));
        let evidence = fs::read_to_string(home.data().join("work/evidence.jsonl")).unwrap();
        assert_eq!(evidence.matches("Synthetic meeting").count(), 1, "{args:?}");
        assert!(!evidence.contains("env:CB_SYNTH_ITEM"));
    }
}

/// In New York the UTC note is from yesterday. The unzoned note is local.
#[test]
fn a_watcher_turn_places_an_unzoned_note_on_its_local_day() {
    let home = Home::new();
    home.write("settings.yaml", "timezone: America/New_York\n");
    home.write(
        "work/evidence.jsonl",
        r#"{"id":"local","kind":"note","title":"Local result","at":"2026-12-03T00:15:00"}
{"id":"utc","kind":"note","title":"Earlier result","at":"2026-12-03T00:15:00Z"}
"#,
    );
    let out = home
        .command(&["__day-watch", "--interval=1", "--turns=1"])
        .env("TZ", "Etc/UTC")
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert!(home.python_starts().is_empty());
    assert_eq!(home.cycles(), 1, "{out:?}");
    for stream in [&out.stdout, &out.stderr] {
        assert!(
            !String::from_utf8_lossy(stream).contains("Nothing was changed."),
            "{out:?}"
        );
    }
    let results = fs::read_to_string(home.data().join("day/2026-12-03.jsonl")).unwrap();
    let note: Value = serde_json::from_str(&results).unwrap();
    assert_eq!(note["id"], "local");
    assert_eq!(note["at"], "2026-12-03T00:15:00");
    assert_eq!(note["source"], "evidence");
}

/// Check the boundary between a native turn, a stop and a handover.
#[test]
fn a_work_home_the_turn_cannot_serve_hands_over_before_it_writes() {
    let tasks = |extra: &str| {
        format!("tasks:\n- id: t1\n  title: Ship the parser cleanup\n{extra}  source: user\n")
    };
    let open = tasks("  status: open\n");
    let settings = fs::read_to_string(repo().join("profile/examples/settings.yaml")).unwrap();
    // Two fresh candidates of different kinds beside three dismissed goals:
    // a reset changes their order, so the turn must not weigh them itself.
    let shipped_log = record()["work_turns"]["shipped"]["inputs"][1]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    let dismissed: Vec<Value> = ["a", "b", "c"]
        .iter()
        .map(|id| {
            serde_json::json!({"id": id, "type": "proposal", "kind": "goal", "status": "dismissed",
                "data": {}, "decided_at": "2026-11-18T10:00:00-05:00"})
        })
        .collect();
    let decided_goals = serde_json::json!({ "items": dismissed }).to_string();
    let reset = |resets: &str| {
        vec![
            ("work/tasks.yaml", tasks("  status: done\n")),
            ("day/2026-12-03.jsonl", shipped_log.clone()),
            ("day/inbox.json", decided_goals.clone()),
            ("day/signal-resets.json", resets.to_owned()),
        ]
    };
    let homes = [
        (
            "a result row with no id",
            vec![
                ("day/2026-12-03.jsonl", "{\"kind\": \"pr\"}\n".to_owned()),
            ],
        ),
        (
            "a result title that is not text",
            vec![
                (
                    "day/2026-12-03.jsonl",
                    "{\"id\": \"a\", \"kind\": \"pr\", \"title\": 5}\n".to_owned(),
                ),
            ],
        ),
        (
            "an original with no id",
            vec![
                ("work/tasks.yaml", open.clone()),
                ("work/feed/originals.jsonl", "{\"text\": \"x\"}\n".to_owned()),
            ],
        ),
        (
            "a task id that is a time",
            vec![
                ("work/tasks.yaml", open.replace("id: t1", "id: 2026-01-05T10:00:00")),
                // The plan is made: only the next step reads the task.
                (
                    "day/watch.json",
                    r#"{"state": "on", "last_plan_day": "2026-12-03"}"#.to_owned(),
                ),
                ("day/log-2026-12-03.md", "# Work log 2026-12-03\n".to_owned()),
            ],
        ),
        (
            "task links that are not a list",
            vec![
                ("work/tasks.yaml", tasks("  status: open\n  links: 5\n")),
            ],
        ),
        (
            "a task link that is a number",
            vec![
                ("work/tasks.yaml", tasks("  status: open\n  links:\n  - 5\n")),
            ],
        ),
        (
            "an empty long-term goal line",
            vec![
                ("work/tasks.yaml", open.clone()),
                ("goals.yaml", "long_term:\nqueue: []\n".to_owned()),
                // With today's log and plan, the turn rebuilds nothing.
                ("day/log-2026-12-03.md", "# Day\n".to_owned()),
                (
                    "day/plan-2026-12-03.json",
                    r#"{"schedule": [], "meetings": []}"#.to_owned(),
                ),
            ],
        ),
        (
            "long-term goals that are a number",
            vec![
                ("work/tasks.yaml", open.clone()),
                ("goals.yaml", "long_term: 5\nqueue: []\n".to_owned()),
                // With today's log and plan, the turn rebuilds nothing.
                ("day/log-2026-12-03.md", "# Day\n".to_owned()),
                (
                    "day/plan-2026-12-03.json",
                    r#"{"schedule": [], "meetings": []}"#.to_owned(),
                ),
            ],
        ),
        (
            "a saved plan with no schedule",
            vec![
                ("day/plan-2026-12-03.json", r#"{"items": []}"#.to_owned()),
            ],
        ),
        ("damaged signal resets", reset("{\"resets\": ")),
        (
            "an odd value inside the signal resets",
            reset("{\"resets\": {\"goal|careerbrew\": 5}}"),
        ),
        (
            "impact saved as text",
            vec![(
                "work/tasks.yaml",
                tasks("  status: done\n  measured_impact: saved 2 hours\n"),
            )],
        ),
        (
            "proposed task with no why",
            vec![(
                "work/tasks.yaml",
                tasks("  status: proposed\n").replace("source: user", "source: agent"),
            )],
        ),
        (
            "unquoted passed date",
            vec![(
                "goals.yaml",
                "long_term: []\nqueue:\n- id: graphs\n  kind: learn\n  title: Learn graph search\n  date: 2026-01-05\n"
                    .to_owned(),
            )],
        ),
        (
            "an evidence time with no zone",
            vec![
                ("work/tasks.yaml", open.clone()),
                (
                    "work/evidence.jsonl",
                    "{\"id\": \"a\", \"title\": \"t\", \"at\": \"2026-01-05T08:00:00\"}\n".to_owned(),
                ),
            ],
        ),
        (
            "an unavailable notifier",
            vec![
                ("work/tasks.yaml", open.clone()),
                ("settings.yaml", "notify_backend: toast\n".to_owned()),
            ],
        ),
        (
            "a sparse notice with pop-ups on",
            vec![
                ("work/tasks.yaml", open.clone()),
                ("settings.yaml", "notify_events: true\n".to_owned()),
                (
                    "day/notifications.json",
                    "{\"items\": [{\"id\": \"a\", \"key\": \"feed:e1\", \"refs\": [\"e1\"]}]}".to_owned(),
                ),
            ],
        ),
        (
            "notices nested deeper than Rust reads",
            vec![
                ("work/tasks.yaml", open.clone()),
                ("settings.yaml", "notify_events: true\n".to_owned()),
                (
                    "day/notifications.json",
                    format!(
                        "{{\"items\": [], \"popups\": [], \"x\": {}{}}}",
                        "[".repeat(130),
                        "]".repeat(130)
                    ),
                ),
            ],
        ),
        (
            "a work start that is not a time",
            vec![
                ("work/tasks.yaml", open.clone()),
                ("settings.yaml", "work_start: 9am\n".to_owned()),
            ],
        ),
        (
            "an agent review that is no review",
            vec![
                ("work/tasks.yaml", open.clone()),
                (
                    "work/feed/events.jsonl",
                    "{\"id\": \"e1\", \"agent_analysis\": null}\n".to_owned(),
                ),
            ],
        ),
        (
            "a feed rule with a flag that is text",
            vec![
                ("work/tasks.yaml", open.clone()),
                ("work/feed-rules.yaml", "rules:\n- when: {kind: review}\n  personal: \"yes\"\n".to_owned()),
            ],
        ),
        (
            "a notice whose refs hold a number",
            vec![
                ("work/tasks.yaml", open.clone()),
                (
                    "day/notifications.json",
                    "{\"items\": [{\"id\": \"a\", \"key\": \"feed:e1\", \"refs\": [5]}]}".to_owned(),
                ),
            ],
        ),
        (
            "a marked feed event that is not kept yet",
            vec![
                ("work/tasks.yaml", open.clone()),
                ("work/feed/events.jsonl", "{\"id\": \"e1\", \"evidence\": true}\n".to_owned()),
            ],
        ),
        (
            "a feed rule with a number to match",
            vec![
                ("work/tasks.yaml", open.clone()),
                ("work/feed-rules.yaml", "rules:\n- when: {kind: 5}\n  triage: fyi\n".to_owned()),
            ],
        ),
        (
            "a connector with no user and no token",
            vec![
                ("work/tasks.yaml", open.clone()),
                ("work/connectors.yaml", "connectors:\n- kind: github\n".to_owned()),
            ],
        ),
        (
            "a github connector with days as text",
            vec![
                ("work/tasks.yaml", open.clone()),
                ("work/connectors.yaml", "connectors:\n- kind: github\n  user: sample\n  token: env:CB_SYNTH_ITEM\n  days: '30'\n".to_owned()),
            ],
        ),
        ("a goal beside a task", handover_files()),
        (
            "notices with no list",
            vec![
                ("work/tasks.yaml", open.clone()),
                ("day/notifications.json", "{\"items\": 5}".to_owned()),
            ],
        ),
        (
            "signal resets with no map",
            vec![
                ("work/tasks.yaml", open.clone()),
                ("day/signal-resets.json", "{\"resets\": null}".to_owned()),
            ],
        ),
        (
            "a sent update beside a broken edit history",
            vec![
                ("work/tasks.yaml", open.clone()),
                ("day/pm-sent-2026-12-03.md", "sample: shipped.\n".to_owned()),
                ("day/pm-edits.jsonl", "[1]\n".to_owned()),
            ],
        ),
        (
            "a sent update beside a broken shown draft",
            vec![
                ("work/tasks.yaml", open.clone()),
                ("day/pm-sent-2026-12-03.md", "sample: shipped.\n".to_owned()),
                ("day/pm-shown-2026-12-03.json", "{\"shown\": 5}".to_owned()),
            ],
        ),
        (
            "a sent update beside PM resets that are not dates",
            vec![
                ("work/tasks.yaml", open.clone()),
                ("day/pm-sent-2026-12-03.md", "sample: shipped.\n".to_owned()),
                ("day/pm-resets.json", "{\"sample\": 5}".to_owned()),
            ],
        ),
        (
            "daily job scan with a broken record",
            vec![
                ("work/tasks.yaml", open),
                ("settings.yaml", settings + "jobs_scan_daily: true\n"),
                ("jobs/daily-scan.json", "{\"runs\": 3}".to_owned()),
            ],
        ),
    ];
    for (name, files) in homes {
        let home = Home::new();
        for (path, text) in &files {
            home.write(path, text);
        }
        let out = home.run(&["__day-watch", "--interval=1", "--turns=1"]);
        assert!(out.status.success(), "{name}: {out:?}");
        if matches!(
            name,
            "a connector with no user and no token"
                | "a github connector with days as text"
                | "proposed task with no why"
                | "a sparse notice with pop-ups on"
                | "notices nested deeper than Rust reads"
                | "an evidence time with no zone"
                | "an unavailable notifier"
        ) {
            assert!(home.python_starts().is_empty(), "{name}");
            assert_eq!(home.cycles(), 1, "{name}: {out:?}");
            if name.starts_with("a connector") || name.starts_with("a github") {
                assert!(
                    home.events()
                        .iter()
                        .any(|row| row["event"] == "work.collect" && row["errors"] == 1),
                    "{name}"
                );
            }
            continue;
        }
        if name.starts_with("a feed rule") {
            assert_eq!(home.cycles(), 1, "{out:?}");
            assert!(home.python_starts().is_empty());
            assert!(String::from_utf8(out.stdout)
                .unwrap()
                .contains("work/feed-rules.yaml"));
            continue;
        }
        if name == "a work start that is not a time" {
            assert_eq!(home.cycles(), 1, "{out:?}");
            assert!(home.python_starts().is_empty());
            assert!(home.data().join("day/cursors.json").is_file());
            assert!(!home.data().join("day/plan-2026-12-03.json").exists());
            assert!(home
                .events()
                .iter()
                .any(|row| row["event"] == "day.source.error"
                    && row["source_kind"] == "log"
                    && row["error"] == "valueerror"));
            continue;
        }
        if matches!(
            name,
            "a result row with no id"
                | "a result title that is not text"
                | "an original with no id"
                | "a task id that is a time"
                | "task links that are not a list"
                | "a task link that is a number"
                | "an empty long-term goal line"
                | "long-term goals that are a number"
                | "a saved plan with no schedule"
                | "an agent review that is no review"
                | "a notice whose refs hold a number"
                | "notices with no list"
        ) {
            assert!(home.python_starts().is_empty(), "{name}");
            let log = String::from_utf8(out.stdout).unwrap();
            assert_eq!(
                log.matches("Nothing was changed.").count(),
                1,
                "{name}: {log}"
            );
        } else {
            assert_eq!(home.python_starts().len(), 1, "{name}");
        }
        assert_eq!(home.cycles(), 0, "{name}");
        for file in [
            "day/cursors.json",
            "day/inbox.json",
            "day/log-2026-12-03.md",
            "day/plan-2026-12-03.json",
            "day/suggestions.jsonl",
        ] {
            let saved = fs::read_to_string(home.data().join(file)).ok();
            let given = files.iter().find(|(path, _)| *path == file);
            assert_eq!(
                saved.as_ref(),
                given.map(|(_, text)| text),
                "{name}: {file}"
            );
        }
    }
}

/// Three skipped questions of one kind and source mute it in a watcher turn,
/// as `signals.is_muted` does. Two skipped ones do not.
#[test]
fn a_turn_mutes_a_question_skipped_three_times() {
    let shipped_log = record()["work_turns"]["shipped"]["inputs"][1]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    for (skipped, asked) in [(3, 0), (2, 1)] {
        let dismissed: Vec<Value> = (0..skipped)
            .map(|n| {
                serde_json::json!({"id": format!("old-{n}"), "type": "question", "kind": "impact",
                    "status": "dismissed", "data": {"source": "pr"},
                    "decided_at": "2026-12-02T10:00:00-05:00"})
            })
            .collect();
        let home = Home::new();
        home.write("day/2026-12-03.jsonl", &shipped_log);
        home.write(
            "day/inbox.json",
            &serde_json::json!({ "items": dismissed }).to_string(),
        );
        home.turn();
        assert!(home.python_starts().is_empty(), "{skipped} skipped");
        assert_eq!(home.cycles(), 1, "{skipped} skipped");
        let saved = fs::read_to_string(home.data().join("day/inbox.json")).unwrap();
        let inbox: Value = serde_json::from_str(&saved).unwrap();
        let open = inbox["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|item| item["kind"] == "impact" && item["status"] == "open")
            .count();
        assert_eq!(open, asked, "{skipped} skipped");
    }
}

#[test]
fn a_zero_add_watch_turn_reconciles_an_old_sent_edit_only_once() {
    use careerbrew_day::pm_learn::{shown_relative, HISTORY};

    // Read the learner in a child so its home cannot affect another watcher test.
    if let Some(root) = std::env::var_os("CB_WATCH_EDIT_HOME") {
        let rules = careerbrew_day::pm_learn::rules(Path::new(&root), None).unwrap();
        assert_eq!(rules["cut"], serde_json::json!([]));
        return;
    }
    let home = Home::new();
    home.write(
        "settings.yaml",
        "timezone: America/New_York\npm_slack: '#team-updates'\n",
    );
    home.write("day/log-2026-12-03.md", "Existing synthetic day log\n");
    home.write("work/tasks.yaml", "tasks: []\n");
    let day = "2026-11-30";
    let draft = "billing: shipped export.\ntooling: fixed CI.";
    let first = "billing: shipped export. In draft.";
    let edited = "billing: shipped export. In draft and shared the runbook.";
    home.write(
        &shown_relative(day),
        &serde_json::json!({"raw":draft, "shown":draft}).to_string(),
    );
    home.write(
        "work/feed/events.jsonl",
        "{\"id\":\"slack:C0PM:1.0\",\"source\":\"slack\",\"actor\":\"me\",\"channel\":\"team-updates\",\"kind\":\"message\",\"origin\":\"user\",\"title\":\"Synthetic update\",\"at\":\"2026-11-30T21:30:00Z\"}\n",
    );
    let input = |body: &str| {
        home.write(
            "work/feed/originals.jsonl",
            &format!(
                "{}\n",
                serde_json::json!({"id":"slack:C0PM:1.0","text":body})
            ),
        )
    };
    let history = || {
        fs::read_to_string(home.data().join(HISTORY))
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .collect::<Vec<_>>()
    };
    for body in [first, edited] {
        input(body);
        home.turn();
        assert_eq!(home.state()["last_cycle"]["added"], 0);
        assert!(home.python_starts().is_empty());
        let saved = history();
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0]["day"], day);
        assert_eq!(saved[0]["body"], body);
        assert!(saved[0]["edit_rules"]
            .as_array()
            .is_some_and(|rules| !rules.is_empty()));
    }
    let learner = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "a_zero_add_watch_turn_reconciles_an_old_sent_edit_only_once",
        ])
        .env_clear()
        .env("HOME", home.dir.path())
        .env(
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(home.data()),
        )
        .env("CB_WATCH_EDIT_HOME", home.data())
        .output()
        .unwrap();
    assert!(learner.status.success(), "{learner:?}");
    assert!(
        String::from_utf8_lossy(&learner.stdout).contains("1 passed"),
        "{learner:?}"
    );
    let history_path = home.data().join(HISTORY);
    let before = (
        fs::read(&history_path).unwrap(),
        fs::metadata(&history_path).unwrap().modified().unwrap(),
    );
    home.turn();
    assert_eq!(home.state()["last_cycle"]["added"], 0);
    assert!(home.python_starts().is_empty());
    assert_eq!(fs::read(&history_path).unwrap(), before.0);
    assert_eq!(
        fs::metadata(&history_path).unwrap().modified().unwrap(),
        before.1
    );
}

/// The shapes beside the refused ones stay native (#2083).
#[test]
fn a_work_home_with_shapes_python_reads_needs_no_python() {
    let home = Home::new();
    home.write(
        "work/tasks.yaml",
        "tasks:\n- id: t1\n  title: Ship the parser cleanup\n  status: open\n  links:\n  - https://example.com/a\n  - label: Notes\n    url: https://example.com/b\n  source: user\n",
    );
    home.write(
        "day/2026-12-03.jsonl",
        "{\"id\": \"a\", \"at\": \"2026-12-03T09:10:00\", \"kind\": \"pr\", \"title\": \"Trim the image\", \"source\": \"evidence\", \"origin\": \"user\"}\n",
    );
    home.write(
        "work/feed/originals.jsonl",
        "{\"id\": \"o1\", \"at\": \"2026-12-02T09:00:00Z\"}\n",
    );
    // Two marks of one place suggest no rule, and a finished or dropped ask
    // is no longer open.
    let ask = r#""agent_analysis": {"needs_user": true, "project": "", "summary": "Sample"}"#;
    let events: String = [
        r#""channel": "a", "ask_mark": "not-ask""#.to_owned(),
        r#""channel": "a", "ask_mark": "not-ask""#.to_owned(),
        r#""channel": "b", "marked": true"#.to_owned(),
        r#""channel": "b", "marked": true"#.to_owned(),
        format!(r#""channel": "c", "ask_mark": "done", {ask}"#),
        format!(r#""channel": "d", "ask_mark": "not-ask", {ask}"#),
    ]
    .iter()
    .enumerate()
    .map(|(n, more)| format!("{{\"id\": \"m{n}\", \"source\": \"slack\", {more}}}\n"))
    .collect();
    home.write("work/feed/events.jsonl", &events);
    home.write(
        "day/cursors.json",
        r#"{"mail": {"last_good": "2026-12-02T09:00:00"}}"#,
    );
    // What a turn that wrote the weekly numbers leaves behind.
    home.write(
        "metrics-share.json",
        r#"{"machine_id": "0123456789abcdef"}"#,
    );
    home.turn();
    assert_eq!(home.python_starts(), Vec::<String>::new());
    assert_eq!(home.cycles(), 1);
}

#[test]
fn a_scripted_day_starts_python_at_most_once_a_turn() {
    // A quiet home: no start in 20 turns.
    let quiet = Home::new();
    for _ in 0..20 {
        quiet.turn();
    }
    assert_eq!(quiet.python_starts().len(), 0);
    let cycles = |home: &Home| {
        home.events()
            .iter()
            .filter(|row| row["event"] == "day.cycle")
            .count()
    };
    assert_eq!(cycles(&quiet), 20);
    let configured = Home::new();
    configured.write(
        "settings.yaml",
        "ladder: generic-swe\ntarget_level: senior\nbackup_targets: [~/Backups/careerbrew]\nwork_start: '08:30'\nwork_end: '16:30'\nwatch_interval_s: 30\n",
    );
    configured.write("work/sources.yaml", "sources: []\n");
    for _ in 0..20 {
        configured.turn();
    }
    assert!(configured.python_starts().is_empty());
    assert_eq!(cycles(&configured), 20);
    assert_eq!(configured.state()["last_cycle"]["added"], 0);
    // One handover per turn, and the log names the steps.
    let busy = handover_home();
    let mut logged = 0;
    for turn in 1..=20 {
        let out = busy.run(&["__day-watch", "--interval=1", "--turns=1"]);
        assert!(out.status.success(), "{out:?}");
        let text = String::from_utf8(out.stdout).unwrap();
        logged += text
            .matches("steps not native here: feed, evidence")
            .count();
        assert_eq!(busy.python_starts().len(), turn);
    }
    assert_eq!(logged, 20);
    assert!(busy
        .python_starts()
        .iter()
        .all(|argv| argv == "-m careerbrew.day.watch --turn --interval=1"));
}

#[test]
fn a_manual_cycle_runs_while_the_watcher_is_off() {
    let home = Home::new();
    home.write("day/watch.json", r#"{"state":"off"}"#);
    let out = home.run(&["day", "watch", "once"]);
    assert!(out.status.success(), "{out:?}");
    assert!(String::from_utf8(out.stdout)
        .unwrap()
        .starts_with("cycle: 0 new result(s), "));
    assert!(home.python_starts().is_empty());
    assert_eq!(home.cycles(), 1);
    assert_eq!(home.state()["state"], "off");
    assert!(home.state()["last_plan_day"].is_null());
    assert!(home.state()["last_suggestion"].is_null());

    let busy = Home::new();
    busy.write("work/tasks.yaml", "tasks: []\n");
    // A task list takes the work turn, with no project file (#2456).
    let out = busy.run(&["day", "watch", "once"]);
    assert!(out.status.success(), "{out:?}");
    assert!(busy.python_starts().is_empty());
    assert_eq!(busy.cycles(), 1);

    // So does an empty feed or evidence file (#1835).
    for rel in ["work/evidence.jsonl", "work/feed/events.jsonl"] {
        let home = Home::new();
        home.write(rel, "");
        let out = home.run(&["day", "watch", "once"]);
        assert!(out.status.success(), "{rel}: {out:?}");
        assert!(home.python_starts().is_empty(), "{rel}");
        assert_eq!(home.cycles(), 1, "{rel}");
    }
}

const BOARD: [(&str, &str); 2] = [
    (
        "work/board.jsonl",
        concat!(
            r#"{"id":"b1","kind":"fact","task":"issue:sample/one#42","number":0,"chat":"fixture","#,
            r#""host":"test","process":null,"at":"2026-12-03T09:00:00Z","text":"synthetic","answers":null}"#,
            "\n"
        ),
    ),
    ("work/.board.jsonl.lock", ""),
];
const STAMP: (&str, &str) = (
    "work/update-success.json",
    r#"{"at":1796288400,"clients":{},"heads":{},"root":"sample"}"#,
);
const TARGET: (&str, &str) = ("jobs/target.yaml", "notice_weeks: 3\n");
const SEARCH_PLAN: (&str, &str) = ("jobs/search-plan.json", r#"{"weeks":[]}"#);
const LIVE: (&str, &str) = ("work/live-sources.yaml", "sources: []\n");

fn rebuild_beside(files: &[(&str, &str)]) {
    let home = Home::new();
    home.write("work/tasks.yaml", "tasks: []\n");
    for &(name, contents) in files {
        home.write(name, contents);
    }
    let log = home.data().join("day/log-2026-12-03.md");
    assert!(!log.exists());
    let out = home.run(&["day", "watch", "once"]);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert!(log.is_file());
    assert_eq!(home.cycles(), 1);
    let status = home.run(&["day", "watch", "status"]);
    assert!(status.status.success(), "{status:?}");
    let state = home.state();
    let at = state["last_cycle"]["at"].as_str().unwrap();
    assert!(String::from_utf8(status.stdout)
        .unwrap()
        .contains(&format!("last cycle: {at}  added ")));
    for &(name, contents) in files {
        assert_eq!(
            fs::read(home.data().join(name)).unwrap(),
            contents.as_bytes(),
            "{name}"
        );
    }
}

#[test]
fn a_manual_work_cycle_rebuilds_the_log_beside_the_board() {
    rebuild_beside(&BOARD);
}

#[test]
fn rebuild_after_update() {
    rebuild_beside(&[STAMP]);
}

#[test]
fn rebuild_with_job_target() {
    rebuild_beside(&[TARGET]);
}

#[test]
fn rebuild_with_search_plan() {
    rebuild_beside(&[SEARCH_PLAN]);
}

#[test]
fn rebuild_with_live_sources() {
    rebuild_beside(&[LIVE]);
}

#[test]
fn rebuild_with_board_and_all_settings() {
    rebuild_beside(&[BOARD[0], BOARD[1], STAMP, TARGET, SEARCH_PLAN, LIVE]);
}

#[test]
fn damage_outside_the_turn_does_not_block_the_log() {
    rebuild_beside(&[(STAMP.0, "{"), (TARGET.0, "["), (SEARCH_PLAN.0, "{")]);
}

fn native_turn_beside((name, contents): (&str, &str)) {
    let home = Home::new();
    home.write(name, contents);
    home.turn();
    assert!(home.python_starts().is_empty(), "{name}");
    assert_eq!(home.cycles(), 1);
}

#[test]
fn native_turn_after_update() {
    native_turn_beside(STAMP);
}

#[test]
fn native_turn_with_job_target() {
    native_turn_beside(TARGET);
}

fn quiet_turn_with_damaged_live_sources(args: &[&str]) {
    let home = Home::new();
    let first = home.run(&["day", "watch", "once"]);
    assert!(first.status.success(), "{first:?}");
    assert!(home.data().join("day/log-2026-12-03.md").is_file());
    home.write(LIVE.0, "sources: [\n");
    let out = home.run(args);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(home.cycles(), 2);
    assert!(home.python_starts().is_empty());
    for stream in [out.stdout, out.stderr] {
        let text = String::from_utf8(stream).unwrap();
        assert!(!text.contains(LIVE.0), "{text}");
    }
}

#[test]
fn manual_turn_ignores_damaged_live_sources_until_feed_is_due() {
    quiet_turn_with_damaged_live_sources(&["day", "watch", "once"]);
}

#[test]
fn loop_ignores_damaged_live_sources_until_feed_is_due() {
    quiet_turn_with_damaged_live_sources(&["__day-watch", "--interval=1", "--turns=1"]);
}

#[test]
fn manual_turn_skips_only_the_due_feed_for_damaged_live_sources() {
    let home = Home::new();
    home.write(LIVE.0, "sources: [\n");
    let out = home.run(&["day", "watch", "once"]);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let error = String::from_utf8(out.stderr).unwrap();
    assert!(error.contains(LIVE.0) && error.contains("fix:"), "{error}");
    assert_eq!(home.cycles(), 1);
    let cursors: Value =
        serde_json::from_slice(&fs::read(home.data().join("day/cursors.json")).unwrap()).unwrap();
    assert_eq!(cursors["feed"]["ok"], false);
    assert_eq!(cursors["calendar"]["ok"], true);
}

#[test]
fn a_missing_key_for_live_sources_fails_only_the_due_feed() {
    let home = Home::new();
    let data = home.data();
    let key = home.dir.path().join("other.key");
    let keys = |create| careerbrew_vault::synthetic::key_for_data(&data, &key, create);
    let store = careerbrew_vault::store::Store::new(&data, true, &keys);
    fs::remove_file(data.join(".plaintext")).unwrap();
    store.write_text(&data.join(LIVE.0), LIVE.1).unwrap();
    home.write(".plaintext", "");
    fs::rename(&key, home.dir.path().join("backup")).unwrap();
    assert!(careerbrew_web::watch_input::live_sources_problem(&store, &data).is_some());
    let out = home
        .command(&["__day-watch", "--interval=1", "--turns=1"])
        .env("CAREERBREW_KEY_FILE", &key)
        .output()
        .unwrap();
    assert!(
        out.status.success() && home.python_starts().is_empty(),
        "{out:?}"
    );
    assert_eq!(home.cycles(), 1);
    assert!(String::from_utf8(out.stdout).unwrap().contains(LIVE.0));
    let cursors: Value =
        serde_json::from_slice(&fs::read(data.join("day/cursors.json")).unwrap()).unwrap();
    assert_eq!(cursors["feed"]["ok"], false);
    assert_eq!(cursors["calendar"]["ok"], true);
}

#[test]
fn damaged_live_sources_skip_only_the_feed() {
    let home = Home::new();
    home.write("work/tasks.yaml", ONE_TASK);
    home.write("work/connectors.yaml", &format!("connectors:\n{CHAT}"));
    home.write(LIVE.0, "sources: 3\n");
    let out = watcher_replies(&home).output().unwrap();
    assert!(
        out.status.success() && home.python_starts().is_empty(),
        "{out:?}"
    );
    assert_eq!(home.cycles(), 1);
    let log = String::from_utf8(out.stdout).unwrap();
    assert!(log.contains(LIVE.0) && log.contains("fix:"), "{log}");
    let cursors: Value =
        serde_json::from_slice(&fs::read(home.data().join("day/cursors.json")).unwrap()).unwrap();
    assert_eq!(cursors["feed"]["ok"], false);
    assert_eq!(cursors["calendar"]["ok"], true);
}

#[test]
fn bare_start_launches_the_native_watcher() {
    let home = Home::new();
    let settings = fs::read_to_string(home.data().join("settings.yaml")).unwrap();
    home.write("settings.yaml", &(settings + "start_web: false\n"));
    let mut cmd = home.command(&[]);
    let out = cmd
        .env("CAREERBREW_NATIVE_PYTHON", "none")
        .output()
        .unwrap();
    let state = home.state();
    if let Some(pid) = state["pid"].as_u64() {
        let announced = home.data().join("day/watch.loop.lock");
        until("the loop announces its pid", || {
            fs::read_to_string(&announced).is_ok_and(|text| text == pid.to_string())
        });
        assert!(Command::new("/bin/kill")
            .arg(pid.to_string())
            .status()
            .unwrap()
            .success());
        until("the loop stops", || home.state()["pid"].is_null());
    }
    assert!(out.status.success(), "{out:?}");
    assert!(state["pid"].is_number());
    assert!(home.python_starts().is_empty());
}

#[test]
fn a_delegated_start_requires_its_checkout() {
    let home = Home::new();
    let state = r#"{"state":"off"}"#;
    home.write("day/watch.json", state);
    for checkout in [None, Some(home.dir.path())] {
        let mut cmd = home.command(&["__day-watch-start"]);
        if let Some(path) = checkout {
            cmd.env("CAREERBREW_NATIVE_REPO", path);
        } else {
            cmd.env_remove("CAREERBREW_NATIVE_REPO");
        }
        let out = cmd.output().unwrap();
        assert_eq!(out.status.code(), Some(64), "{out:?}");
        assert_eq!(
            fs::read_to_string(home.data().join("day/watch.json")).unwrap(),
            state
        );
        assert!(!home.data().join("day/watch.lock").exists());
        assert!(!home.data().join("logs/watcher.log").exists());
    }
}

#[cfg(target_os = "linux")]
#[test]
fn concurrent_cli_and_web_starts_keep_the_live_watchers_pid() {
    let home = Home::new();
    home.write("day/watch.json", r#"{"state":"off"}"#);
    let lock = fs::File::create(home.data().join("day/watch.state.lock")).unwrap();
    lock.lock().unwrap();
    let cli = home
        .command(&["day", "watch", "on"])
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let web = home
        .command(&["__day-watch-start"])
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let mut cli = Watcher(cli);
    let mut web = Watcher(web);
    until("both launchers wait for the state lock", || {
        let locks = fs::read_to_string("/proc/locks").unwrap();
        [cli.0.id(), web.0.id()].into_iter().all(|pid| {
            locks.lines().any(|line| {
                let mut fields = line.split_whitespace().skip(1);
                fields.next() == Some("->")
                    && fields.next() == Some("FLOCK")
                    && fields.nth(2).and_then(|value| value.parse::<u32>().ok()) == Some(pid)
            })
        })
    });
    lock.unlock().unwrap();
    let cli_done = cli.0.wait().unwrap();
    let web_done = web.0.wait().unwrap();
    let pid = fs::read_to_string(home.data().join("day/watch.loop.lock")).unwrap();
    let saved = home.state()["pid"].as_u64();
    home.set_off();
    assert!(Command::new("/bin/kill")
        .arg(&pid)
        .status()
        .unwrap()
        .success());
    until("the loop stops", || home.state()["pid"].is_null());
    assert!(cli_done.success() && web_done.success());
    assert_eq!(saved, pid.parse().ok());
}

#[test]
fn a_second_watcher_is_refused_and_signals_stop_the_first() {
    for stop in ["-TERM", "-INT"] {
        let home = Home::new();
        home.write("day/watch.json", "{\"state\": \"paused\"}");
        let mut first = start(&home, &[]);
        assert!(day_watcher_running(&home.data()).unwrap());
        let began = Instant::now();
        let second = home.run(&["__day-watch"]);
        // A watcher refuses at once; only a probe is waited out, for 2 s.
        assert!(began.elapsed() < Duration::from_secs(2));
        assert_eq!(second.status.code(), Some(1));
        assert_eq!(
            String::from_utf8(second.stdout).unwrap(),
            "error: another watcher is already running (see `careerbrew day watch status`)\n"
        );
        first.signal(stop);
        until("the watcher stops", || {
            first.0.try_wait().unwrap().is_some()
        });
        assert!(first.0.wait().unwrap().success(), "{stop}");
        assert!(!day_watcher_running(&home.data()).unwrap());
        assert_eq!(home.state()["pid"], Value::Null);
        assert_eq!(home.events().last().unwrap()["event"], "day.watch.stop");
    }
}

#[test]
fn a_source_edit_reloads_the_paused_watcher_without_a_signal() {
    let home = Home::new();
    home.set_state("paused");
    let code = home.dir.path().join("code");
    fs::create_dir(&code).unwrap();
    let file = code.join("fixture.py");
    fs::write(&file, "value = 1\n").unwrap();
    let mut command = home.command(&["__day-watch", "--interval=1"]);
    command
        .env("CAREERBREW_CODE_DIR", code)
        .env("CAREERBREW_RELOAD_PRECHECK", "true")
        .stdout(Stdio::null());
    let watcher = Watcher(command.spawn().unwrap());
    let pid = watcher.0.id();
    until("the original watcher starts", || home.state()["pid"] == pid);
    fs::write(&file, "value = 200\n").unwrap();
    until("the source edit reloads the watcher", || reloaded(&home));
    let state = home.state();
    assert_eq!(state["pid"], pid, "{state}");
    assert_eq!(state["state"], "paused", "{state}");
    assert_eq!(state["reloads"], 1, "{state}");
    assert!(home.python_starts().is_empty());
}

/// The update that removes Python leaves `__pycache__` folders in
/// `src/careerbrew`, and the old virtual environment stays. With no
/// `day/watch.py` there is nothing to check, so the update is taken (#3058).
#[test]
fn an_update_without_the_python_watcher_reloads() {
    let home = Home::new();
    home.write("day/watch.json", "{\"state\": \"paused\"}");
    let code = home.dir.path().join("src/careerbrew");
    let cache = code.join("day/__pycache__");
    fs::create_dir_all(&cache).unwrap();
    // The stub of the environment fails every import.
    fs::write(home.dir.path().join("python"), "#!/bin/sh\nexit 1\n").unwrap();
    let watcher = start(&home, &[("CAREERBREW_CODE_DIR", code.to_str().unwrap())]);
    fs::write(cache.join("watch.cpython-313.pyc"), "old").unwrap();
    // No `.py` file is left to change the code stamp: ask for the reload.
    watcher.signal("-USR2");
    until("the reload answers", || {
        home.state()["reload_error"].is_string() || reloaded(&home)
    });
    let state = home.state();
    assert_eq!(state["reload_error"], Value::Null, "{state}");
    assert_eq!(state["reloads"], 1, "{state}");
}

/// Some Python files stay but `day/watch.py` does not: a broken checkout, not
/// the removal of Python. The update is still refused (#3058).
#[test]
fn a_partial_checkout_without_the_python_watcher_does_not_reload() {
    let home = Home::new();
    home.write("day/watch.json", "{\"state\": \"paused\"}");
    let code = home.dir.path().join("src/careerbrew");
    fs::create_dir_all(code.join("day")).unwrap();
    fs::write(code.join("day/status.py"), "value = 1\n").unwrap();
    fs::write(home.dir.path().join("python"), "#!/bin/sh\nexit 1\n").unwrap();
    let watcher = start(&home, &[("CAREERBREW_CODE_DIR", code.to_str().unwrap())]);
    watcher.signal("-USR2");
    until("the reload answers", || {
        home.state()["reload_error"].is_string() || reloaded(&home)
    });
    let state = home.state();
    assert!(state["reload_error"].is_string(), "{state}");
    assert!(!reloaded(&home), "{state}");
}

#[test]
fn a_code_change_reloads_only_when_the_check_passes() {
    for (precheck, passes) in [("true", true), ("false", false)] {
        let home = Home::new();
        home.write("day/watch.json", "{\"state\": \"paused\"}");
        let code = home.dir.path().join("code");
        fs::create_dir(&code).unwrap();
        fs::write(code.join("a.py"), "a = 1\n").unwrap();
        let watcher = start(
            &home,
            &[
                ("CAREERBREW_CODE_DIR", code.to_str().unwrap()),
                ("CAREERBREW_RELOAD_PRECHECK", precheck),
            ],
        );
        let pid = home.state()["pid"].clone();
        fs::write(code.join("a.py"), "a = 200\n").unwrap();
        watcher.signal("-USR1");
        until("the reload", || {
            let state = home.state();
            if passes {
                // The new image logs its start once it handles signals.
                state["reloads"] == 1
                    && home.events().iter().any(|event| {
                        event["event"] == "day.watch.start" && event["status"] == "reloaded"
                    })
            } else {
                state["reload_error"].is_string()
            }
        });
        assert_eq!(home.state()["pid"], pid);
        assert_eq!(home.state()["state"], "paused");
        let reloads = home.state()["reloads"].as_u64().unwrap_or(0);
        assert_eq!(reloads, u64::from(passes));
        assert!(home.python_starts().is_empty());
        // The process that answers now still obeys the state.
        let mut watcher = watcher;
        home.set_state("off");
        watcher.signal("-USR1");
        until("the watcher stops", || {
            watcher.0.try_wait().unwrap().is_some()
        });
        assert!(watcher.0.wait().unwrap().success());
    }
}

#[test]
fn a_reload_signal_during_a_turn_is_not_lost() {
    let home = held();
    // Finish the in-flight turn with a pause so the replacement has no
    // second stub turn that overwrites its reload receipt.
    fs::write(
        home.dir.path().join("python"),
        "#!/bin/sh\necho \"$*\" >> \"$HOME/python.log\"\nwhile [ -f \"$HOME/hold\" ]; do sleep 0.05; done\nprintf '{\"state\":\"paused\"}' > \"$CAREERBREW_HOME/day/watch.json\"\n",
    )
    .unwrap();
    let code = home.dir.path().join("code");
    fs::create_dir(&code).unwrap();
    let mut cmd = home.command(&["__day-watch", "--interval=600"]);
    cmd.env("CAREERBREW_CODE_DIR", &code)
        .env("CAREERBREW_RELOAD_PRECHECK", "true")
        .stdout(Stdio::null());
    let watcher = Watcher(cmd.spawn().unwrap());
    until("the Python turn", || home.python_starts().len() == 1);
    watcher.signal("-USR2");
    fs::remove_file(home.dir.path().join("hold")).unwrap();
    // Without the signal the next pass would be 600 s away.
    until("the reload", || {
        home.state()["reloads"] == 1 && reloaded(&home)
    });
    assert_eq!(home.state()["pid"], Value::from(watcher.0.id()));
}

/// `off` during a long turn leaves the old loop alive with its stop flag.
/// An `on` in that time only wakes it, so it must stay (#3058).
#[test]
fn day_watch_off_then_on_during_a_turn_keeps_the_watcher() {
    let home = held();
    let mut watcher = start(&home, &[]);
    until("the Python turn", || home.python_starts().len() == 1);
    for action in ["off", "on"] {
        let out = home.run(&["day", "watch", action]);
        assert!(out.status.success(), "{action}: {out:?}");
    }
    fs::remove_file(home.dir.path().join("hold")).unwrap();
    // The fixture logs its start before it rewrites watch.json. Wait
    // for both writes to close before asking the watcher to stop again.
    let done = home.dir.path().join("done.log");
    until("the second turn finishes or the watcher exits", || {
        fs::read_to_string(&done).is_ok_and(|lines| lines.lines().count() == 2)
            || watcher.0.try_wait().unwrap().is_some()
    });
    assert!(
        watcher.0.try_wait().unwrap().is_none(),
        "no watcher is left"
    );
    assert_eq!(home.python_starts().len(), 2);
    // A later `off` still ends it.
    let out = home.run(&["day", "watch", "off"]);
    assert!(out.status.success(), "final off: {out:?}");
    until("the watcher stops", || {
        watcher.0.try_wait().unwrap().is_some()
    });
}

#[test]
fn day_watch_on_starts_the_native_loop_once() {
    starts_once("off");
}

#[test]
fn day_watch_on_starts_an_enabled_but_idle_watcher() {
    starts_once("on");
}

fn starts_once(state: &str) {
    let home = Home::new();
    home.write("day/watch.json", &format!(r#"{{"state":"{state}"}}"#));
    let before = home.run(&["day", "watch", "status"]);
    assert!(before.status.success(), "{before:?}");
    let before = String::from_utf8(before.stdout).unwrap();
    assert!(before.contains(&format!("state: {state}  running: False")));
    let on = || {
        let out = home.run(&["day", "watch", "on"]);
        assert!(out.status.success(), "{out:?}");
        String::from_utf8(out.stdout).unwrap()
    };
    let first = on();
    let pid = home.state()["pid"].as_u64().unwrap();
    let announced = home.data().join("day/watch.loop.lock");
    until("the loop names itself", || {
        fs::read_to_string(announced.as_path()).is_ok_and(|text| text == pid.to_string())
    });
    let advertised = fs::File::open(&announced).unwrap();
    let locked = matches!(
        advertised.try_lock_shared(),
        Err(fs::TryLockError::WouldBlock)
    );
    let loop_files: Vec<_> = fs::read_dir(announced.parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .filter(|name| name.to_string_lossy().starts_with("watch.loop."))
        .collect();
    let again = on();
    let running = home.run(&["day", "watch", "status"]);
    // The loop is not this test's child: stop it before the asserts.
    home.set_off();
    let stopped = Command::new("/bin/kill").arg(pid.to_string()).status();
    assert!(stopped.unwrap().success());
    until("the loop stops", || home.state()["pid"].is_null());
    assert!(running.status.success(), "{running:?}");
    let running = String::from_utf8(running.stdout).unwrap();
    assert!(running.contains("state: on  running: True"));
    let hint =
        "The watcher is on, but no process runs it. Run `careerbrew day watch on` to start it.";
    if state == "on" {
        assert_eq!(before.lines().nth(1), Some(hint));
    } else {
        assert!(!before.contains(hint));
    }
    assert!(!running.contains(hint));
    assert!(locked, "the advertised PID was visible without a held lock");
    assert_eq!(loop_files, [std::ffi::OsString::from("watch.loop.lock")]);
    let pause = "Pause any time: careerbrew day watch pause\n";
    assert_eq!(first, format!("day watcher on (pid {pid}). {pause}"));
    assert_eq!(
        again,
        format!("day watcher on (pid {pid}) \u{2014} already running. {pause}")
    );
    assert_eq!(home.python_starts(), Vec::<String>::new());
}

fn handover_home() -> Home {
    let home = Home::new();
    for (path, content) in handover_files() {
        home.write(path, &content);
    }
    home
}

/// A home whose turns need Python, which waits while `hold` exists.
fn held() -> Home {
    let home = handover_home();
    fs::write(home.dir.path().join("hold"), "").unwrap();
    home
}

#[test]
fn only_a_scheduled_weekend_needs_the_weekend_switch() {
    for args in [
        &["day", "watch", "once"][..],
        &["start", "--no-watch", "--no-web"],
    ] {
        let home = Home::new();
        home.write("settings.yaml", "watch_weekends: 1\nrun_pages: false\n");
        let out = home
            .command(args)
            .env("CAREERBREW_NOW", "2026-11-30T10:00:00")
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?}: {out:?}");
        assert_eq!(home.cycles(), 1, "{args:?}: {out:?}");
        assert!(home.python_starts().is_empty());
    }
    let home = Home::new();
    home.write("settings.yaml", "watch_weekends: 1\n");
    let out = home
        .command(&["__day-watch", "--turns=1"])
        .env("CAREERBREW_NOW", "2026-11-29T10:00:00")
        .output()
        .unwrap();
    let message = String::from_utf8(out.stdout).unwrap();
    assert!(
        message.contains("careerbrew data edit settings.yaml"),
        "{message}"
    );
    assert!(message.contains("watch_weekends: true"), "{message}");
    assert!(message.contains("weekend collection skipped"), "{message}");
    assert!(home.python_starts().is_empty());
    assert_eq!(home.cycles(), 0);

    // A configured Sunday needs no override, even when its value is malformed.
    let scheduled = Home::new();
    scheduled.write("settings.yaml", "work_days: [6]\nwatch_weekends: 1\n");
    let turn = scheduled
        .command(&["__day-watch", "--turns=1"])
        .env("CAREERBREW_NOW", "2026-11-29T10:00:00")
        .output()
        .unwrap();
    assert!(turn.status.success(), "{turn:?}");
    assert_eq!(scheduled.cycles(), 1, "{turn:?}");
    assert!(scheduled.python_starts().is_empty());

    home.write("settings.yaml", "watch_weekends: true\n");
    let corrected = home
        .command(&["__day-watch", "--turns=1"])
        .env("CAREERBREW_NOW", "2026-11-29T10:00:00")
        .output()
        .unwrap();
    assert!(corrected.status.success(), "{corrected:?}");
    assert_eq!(home.cycles(), 1);
    assert!(home.python_starts().is_empty());
}

#[test]
fn another_odd_setting_does_not_lose_the_saved_interval() {
    let home = Home::new();
    home.write("settings.yaml", "watch_interval_s: 1\nwatch_weekends: 1\n");
    let mut cmd = home.command(&["__day-watch", "--turns=2"]);
    cmd.env("CAREERBREW_NOW", "2026-11-30T10:00:00");
    let mut watcher = Watcher(cmd.stdout(Stdio::null()).spawn().unwrap());
    // With the default of 300 s the second turn would not come.
    until("the second turn", || {
        watcher.0.try_wait().unwrap().is_some()
    });
    assert!(home.python_starts().is_empty());
    assert_eq!(home.cycles(), 2);
    assert!(home.state()["last_cycle"].is_object());
}

/// A pre-#3429 replacement answers 86 even with extra probe arguments.
/// Read its own mask before installing handlers or starting children.
#[cfg(target_os = "linux")]
#[test]
fn rollback_leaves_both_controls_unblocked_and_counts_once() {
    let home = Home::new();
    home.set_state("paused");
    let dir = home.dir.path();
    let binary = dir.join("native");
    fs::copy(BIN, &binary).unwrap();
    let mut cmd = home.command_at(&binary, &["__day-watch", "--interval=1"]);
    cmd.env("CAREERBREW_RELOAD_PRECHECK", "true")
        .stdout(Stdio::null());
    let mut watcher = Watcher(cmd.spawn().unwrap());
    until("paused watcher", || home.state()["pid"] == watcher.0.id());
    let older = dir.join("older");
    fs::write(
        &older,
        r#"#!/bin/sh
[ "$2" = --probe ] && exit 86
[ "$CAREERBREW_RELOADED" = 1 ] || exit 1
while read -r key value; do
    if [ "$key" = SigBlk: ]; then
        echo "$value" > "$HOME/mask"
        exit 0
    fi
done < /proc/self/status
exit 2
"#,
    )
    .unwrap();
    fs::set_permissions(&older, fs::Permissions::from_mode(0o700)).unwrap();
    fs::rename(older, binary).unwrap();
    watcher.signal("-USR1");
    until("older watcher", || watcher.0.try_wait().unwrap().is_some());
    assert!(watcher.0.wait().unwrap().success());
    let mask = fs::read_to_string(dir.join("mask")).unwrap();
    let blocked = u64::from_str_radix(mask.trim(), 16).unwrap();
    let controls = (1 << (libc::SIGUSR1 - 1)) | (1 << (libc::SIGUSR2 - 1));
    assert_eq!(
        (blocked & controls, home.state()["reloads"].as_u64()),
        (0, Some(1))
    );
}

#[test]
fn upgrade_accepts_the_old_probe_and_preserves_the_old_count() {
    let home = Home::new();
    assert_eq!(
        home.run(&["__day-watch", "--probe"]).status.code(),
        Some(86)
    );
    home.write("day/watch.json", r#"{"state":"paused","reloads":1}"#);
    let _watcher = start(&home, &[("CAREERBREW_RELOADED", "1")]);
    until("replacement starts", || reloaded(&home));
    assert_eq!(home.state()["reloads"], 1);
}

#[test]
fn paused_reload_survives_a_signal_delivered_during_exec_handoff() {
    let home = Home::new();
    home.set_state("paused");
    let dir = home.dir.path();
    let binary = dir.join("native");
    fs::copy(BIN, &binary).unwrap();
    let mut cmd = home.command_at(&binary, &["__day-watch", "--interval=1"]);
    cmd.env("CAREERBREW_RELOAD_PRECHECK", "true")
        .stdout(Stdio::null());
    let mut watcher = Watcher(cmd.spawn().unwrap());
    let pid = watcher.0.id();
    until("paused watcher", || home.state()["pid"] == pid);

    // Delay the send after the real control path has validated the loop PID.
    // Give the next image a shared status probe to wait behind, so the
    // signal reaches it after exec but before it can install its handlers.
    let mut sent = false;
    careerbrew_workexec::watch::signal_loop(&home.data(), |target| {
        assert_eq!(target as u32, pid);
        let lock = home.data().join("day/watch.lock");
        fs::rename(&lock, dir.join("old.lock")).unwrap();
        let probe = fs::File::create(&lock).unwrap();
        probe.lock_shared().unwrap();
        let lock = lock.canonicalize().unwrap();
        let update = dir.join("update");
        fs::copy(BIN, &update).unwrap();
        fs::rename(update, binary).unwrap();
        watcher.signal("-USR1");
        until("replacement waiting on the probe", || has_open(pid, &lock));
        assert_eq!(home.state()["reloads"].as_u64().unwrap_or(0), 0);
        watcher.signal("-USR2");
        sent = true;
    });
    assert!(sent);
    until("both reloads", || {
        if let Some(status) = watcher.0.try_wait().unwrap() {
            panic!("paused watcher exited during reload: {status}");
        }
        home.state()["reloads"] == 2 && day_watcher_running(&home.data()).unwrap()
    });
    assert_eq!(home.state()["pid"], pid);
    assert_eq!(home.state()["state"], "paused");
}

#[test]
fn status_explains_a_watcher_lost_while_paused() {
    let home = Home::new();
    home.set_state("paused");
    let mut watcher = start(&home, &[]);
    let status = || {
        let out = home.run(&["day", "watch", "status"]);
        assert!(out.status.success(), "{out:?}");
        String::from_utf8(out.stdout).unwrap()
    };
    let paused = status();
    assert!(paused.contains("state: paused  running: True"));
    assert!(!paused.contains("The watcher is on"));
    watcher.0.kill().unwrap();
    watcher.0.wait().unwrap();
    let stopped = status();
    assert!(
        stopped.contains("state: stopped  running: False"),
        "{stopped}"
    );
    assert!(stopped.contains("watcher lock"), "{stopped}");
    assert!(!stopped.contains("The watcher is on"));
    assert!(stopped.contains("careerbrew day watch on"), "{stopped}");
    home.write("sensitive-terms.txt", "watcher lock\n");
    let hidden = status();
    assert!(
        hidden.contains("No process holds the [REDACTED]"),
        "{hidden}"
    );
    assert!(!hidden.contains("watcher lock"));
}

#[test]
fn a_watcher_replaced_while_waiting_for_a_status_probe_can_reload() {
    let home = Home::new();
    home.write("day/watch.json", "{\"state\": \"paused\"}");
    let dir = home.dir.path();
    let binary = dir.join("native");
    fs::copy(BIN, &binary).unwrap();
    // Count the replacement's child probe, then run the real command.
    let update = dir.join("update");
    fs::write(
        &update,
        "#!/bin/sh\nif [ \"$2\" = --probe ]; then echo probe >> \"$HOME/probes\"; fi\nexec \"$NATIVE\" \"$@\"\n",
    )
    .unwrap();
    fs::set_permissions(&update, fs::Permissions::from_mode(0o700)).unwrap();

    let lock = home.data().join("day/watch.lock");
    let status = fs::File::create(&lock).unwrap();
    status.lock_shared().unwrap();
    let mut cmd = home.command_at(&binary, &["__day-watch", "--interval=1"]);
    cmd.env("NATIVE", BIN)
        .env("CAREERBREW_RELOAD_PRECHECK", "true")
        .stdout(Stdio::null());
    let mut watcher = Watcher(cmd.spawn().unwrap());
    let pid = watcher.0.id();
    let lock = lock.canonicalize().unwrap();
    until("the watcher waits at the lock", || has_open(pid, &lock));
    fs::rename(update, binary).unwrap();
    drop(status);

    until("the watcher starts", || home.state()["pid"] == pid);
    watcher.signal("-USR2");
    until("the reload attempt", || {
        home.state()["reload_error"].is_string() || reloaded(&home)
    });
    let probes = fs::read_to_string(dir.join("probes")).unwrap_or_default();
    let state = home.state();
    assert_eq!(probes.lines().count(), 1, "{state}");
    assert_eq!(state["reloads"], 1);
    assert!(state["reload_error"].is_null());
    assert_eq!(state["pid"], pid);
    assert_eq!(state["state"], "paused");
    watcher.signal("-TERM");
    until("a clean stop", || {
        watcher.0.try_wait().unwrap().is_some_and(|s| s.success())
    });
}

#[test]
fn a_binary_without_the_watcher_is_not_started() {
    let home = Home::new();
    home.write("day/watch.json", "{\"state\": \"paused\"}");
    let code = home.dir.path().join("code");
    fs::create_dir(&code).unwrap();
    let binary = home.dir.path().join("native");
    fs::copy(BIN, &binary).unwrap();
    let mut cmd = home.command_at(&binary, &["__day-watch"]);
    cmd.env("CAREERBREW_CODE_DIR", &code)
        .env("CAREERBREW_RELOAD_PRECHECK", "true")
        .stdout(Stdio::null());
    let mut watcher = Watcher(cmd.spawn().unwrap());
    let pid = u64::from(watcher.0.id());
    until("the watcher starts", || {
        home.state()["pid"].as_u64() == Some(pid)
    });
    let older = home.dir.path().join("older");
    fs::write(&older, "#!/bin/sh\nexit 2\n").unwrap();
    fs::set_permissions(&older, fs::Permissions::from_mode(0o700)).unwrap();
    fs::rename(older, &binary).unwrap();
    watcher.signal("-USR1");
    until("the refused reload", || {
        home.state()["reload_error"].is_string()
    });
    assert_eq!(
        home.state()["reload_error"],
        "the updated binary cannot run the watcher; still running the previous version"
    );
    assert!(watcher.0.try_wait().unwrap().is_none());
}

#[test]
fn an_install_without_python_takes_a_binary_update() {
    let home = Home::new();
    home.write("day/watch.json", "{\"state\": \"paused\"}");
    let code = home.dir.path().join("code");
    fs::create_dir(&code).unwrap();
    let watcher = start(
        &home,
        &[
            ("CAREERBREW_CODE_DIR", code.to_str().unwrap()),
            ("CAREERBREW_NATIVE_PYTHON", "none"),
        ],
    );
    fs::write(code.join("b.py"), "b = 2\n").unwrap();
    watcher.signal("-USR1");
    until("the reload", || home.state()["reloads"] == 1);
}

#[test]
fn a_turn_that_finds_no_python_says_so() {
    let home = handover_home();
    let log = home.dir.path().join("watcher.log");
    let mut cmd = home.command(&["__day-watch", "--interval=1"]);
    cmd.env("CAREERBREW_NATIVE_PYTHON", "none")
        .stdout(fs::File::create(&log).unwrap());
    let _watcher = Watcher(cmd.spawn().unwrap());
    until("the log line", || {
        fs::read_to_string(&log)
            .unwrap()
            .contains("needs Python and none was found")
    });
}

#[test]
fn a_killed_watcher_leaves_the_lock_to_its_python_turn() {
    let home = held();
    let mut first = start(&home, &[]);
    until("the Python turn", || home.python_starts().len() == 1);
    let stale_pid = home.state()["pid"].clone();
    first.0.kill().unwrap();
    first.0.wait().unwrap();
    assert_eq!(home.state()["pid"], stale_pid);
    let mut second = Watcher(
        home.command(&["__day-watch"])
            .stdout(Stdio::null())
            .spawn()
            .unwrap(),
    );
    until("the second watcher is refused", || {
        second.0.try_wait().unwrap().is_some()
    });
    assert_eq!(second.0.wait().unwrap().code(), Some(1));
    fs::remove_file(home.dir.path().join("hold")).unwrap();
    until("the turn ends", || {
        home.dir.path().join("done.log").exists()
    });
    let lock = fs::File::open(home.data().join("day/watch.lock")).unwrap();
    until("the turn frees the lock", || lock.try_lock().is_ok());
    lock.unlock().unwrap();
}

#[test]
fn day_watch_on_replaces_the_stale_pid_after_a_crash() {
    let home = Home::new();
    home.set_state("paused");
    let mut first = start(&home, &[]);
    let stale_pid = home.state()["pid"].clone();
    first.0.kill().unwrap();
    first.0.wait().unwrap();
    assert_eq!(home.state()["pid"], stale_pid);
    let restarted = home.run(&["day", "watch", "on"]);
    assert!(restarted.status.success(), "{restarted:?}");
    let pid = home.state()["pid"].as_u64().unwrap();
    assert_ne!(Value::from(pid), stale_pid);
    let announced = home.data().join("day/watch.loop.lock");
    until("the replacement loop names itself", || {
        fs::read_to_string(&announced).is_ok_and(|text| text == pid.to_string())
    });
    let lock = fs::File::open(home.data().join("day/watch.lock")).unwrap();
    let locked = matches!(lock.try_lock_shared(), Err(fs::TryLockError::WouldBlock));
    let stopped = Command::new("/bin/kill").arg(pid.to_string()).status();
    assert!(stopped.unwrap().success());
    until("the restarted watcher stops", || {
        home.state()["pid"].is_null()
    });
    assert!(
        locked,
        "the replacement announced its PID without holding the watcher lock"
    );
}

#[test]
fn sigterm_during_a_python_turn_lets_the_turn_end() {
    let home = held();
    let log = home.dir.path().join("watcher.log");
    let mut watcher = start_logged(&home, &log);
    until("the Python turn", || home.python_starts().len() == 1);
    watcher.signal("-TERM");
    until("the watcher hears the stop", || {
        said(&log, "stopping once the running step ends") == 1
    });
    assert!(watcher.0.try_wait().unwrap().is_none());
    fs::remove_file(home.dir.path().join("hold")).unwrap();
    until("the watcher stops", || {
        watcher.0.try_wait().unwrap().is_some()
    });
    assert!(watcher.0.wait().unwrap().success());
    assert!(home.dir.path().join("done.log").exists());
    assert_eq!(home.state()["pid"], Value::Null);
}

#[test]
fn a_damaged_day_retries_in_the_same_watcher() {
    let home = Home::new();
    let log = home.dir.path().join("watcher.log");
    let file = "work/tasks.yaml";
    let damaged = "tasks:\n- id: 7\n  title: Private\n";
    let message = "error: work/tasks.yaml, line 2: id must be nonempty text (fix: give the task a unique text id). Nothing was changed.";
    home.write(file, damaged);
    let mut watcher = start_logged(&home, &log);
    until("the first refusal", || said(&log, message) >= 1);
    let status = home.run(&["day", "watch", "status"]);
    assert!(status.status.success(), "{status:?}");
    assert!(String::from_utf8_lossy(&status.stdout).contains("today:"));
    // Status emits its own cli.run event. Compare the retry in isolation.
    let before = common::data_tree(&home.data());
    let state = home.state();
    watcher.signal("-USR1");
    until("the second refusal", || said(&log, message) >= 2);
    assert_eq!(home.state(), state);
    assert_eq!(home.cycles(), 0);
    assert_eq!(common::data_tree(&home.data()), before);
    home.write(file, "tasks:\n- id: t001\n  title: Example\n  due: 20261208\n  status: open\n  estimate_h: 1.0\n");
    watcher.signal("-USR1");
    until("the repaired home runs", || home.cycles() > 0);
    assert_eq!(said(&log, message), 2);
    assert!(home.python_starts().is_empty());
    home.set_state("off");
    watcher.signal("-USR1");
    until("the watcher stops", || {
        watcher.0.try_wait().unwrap().is_some()
    });
}

#[test]
fn pause_and_off_take_effect_in_a_running_loop() {
    let home = Home::new();
    let log = home.dir.path().join("watcher.log");
    let mut watcher = start_logged(&home, &log);
    // A paused pass says so in the log.
    let wake = |watcher: &Watcher| {
        let before = said(&log, "watcher: paused");
        watcher.signal("-USR1");
        until("a paused pass", || said(&log, "watcher: paused") > before);
    };
    until("the first cycle", || home.cycles() >= 1);
    home.set_state("paused");
    wake(&watcher);
    let paused = home.cycles();
    wake(&watcher);
    assert_eq!(home.cycles(), paused);
    home.set_state("on");
    watcher.signal("-USR1");
    until("a cycle after resume", || home.cycles() > paused);
    home.set_state("off");
    watcher.signal("-USR1");
    until("the watcher stops", || {
        watcher.0.try_wait().unwrap().is_some()
    });
    assert!(watcher.0.wait().unwrap().success());
}

/// A paused watcher saves nothing. A watcher killed hard and started again
/// saves each note once. The clock is the machine's, so each note is newer
/// than the last checkpoint.
#[test]
fn a_paused_then_killed_watcher_saves_each_note_once() {
    let home = Home::new();
    home.write(
        "settings.yaml",
        "run_pages: false\nwatch_weekends: true\nwork_start: '00:00'\nwork_end: '23:59'\n",
    );
    let live = |args: &[&str]| {
        let mut command = home.command(args);
        command.env_remove("CAREERBREW_NOW");
        command
    };
    let ran = |args: &[&str]| {
        let out = live(args).output().unwrap();
        assert!(out.status.success(), "{args:?}: {out:?}");
    };
    let note = |text: &str| ran(&["work", "note", text, "--tags", "delivery"]);
    let log = home.dir.path().join("watcher.log");
    let spawn = || {
        let mut command = live(&["__day-watch", "--interval=1"]);
        command.stdout(fs::File::create(&log).unwrap());
        let watcher = Watcher(command.spawn().unwrap());
        let pid = u64::from(watcher.0.id());
        until("the watcher starts", || {
            home.state()["pid"].as_u64() == Some(pid)
        });
        watcher
    };
    // The saved notes of every day: id and title.
    let notes = || -> Vec<(String, String)> {
        let mut saved = Vec::new();
        for entry in fs::read_dir(home.data().join("day")).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|end| end == "jsonl") {
                let text = fs::read_to_string(path).unwrap();
                saved.extend(
                    text.lines()
                        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
                        .filter(|row| row["kind"] == "note")
                        .map(|row| (row["id"].to_string(), row["title"].to_string())),
                );
            }
        }
        saved
    };

    note("synthetic first note");
    let mut watcher = spawn();
    until("the first note", || notes().len() == 1);
    ran(&["day", "watch", "pause"]);
    let wake = |watcher: &Watcher| {
        let before = said(&log, "watcher: paused");
        watcher.signal("-USR1");
        until("a paused pass", || said(&log, "watcher: paused") > before);
    };
    wake(&watcher);
    note("synthetic note while paused");
    wake(&watcher);
    assert_eq!(notes().len(), 1, "a paused watcher saves nothing");
    ran(&["day", "watch", "resume"]);
    watcher.signal("-USR1");
    until("the note from the pause", || notes().len() == 2);
    watcher.signal("-KILL");
    watcher.0.wait().unwrap();
    assert!(!day_watcher_running(&home.data()).unwrap());
    note("synthetic note after the kill");
    let mut again = spawn();
    until("the note after the kill", || notes().len() == 3);
    ran(&["day", "watch", "off"]);
    again.signal("-USR1");
    until("the watcher stops", || {
        again.0.try_wait().unwrap().is_some()
    });
    let mut saved = notes();
    saved.sort();
    // The id and title of each note as the note command wrote it.
    let written = fs::read_to_string(home.data().join("work/evidence.jsonl")).unwrap();
    let mut planted: Vec<(String, String)> = written
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .map(|row| (row["id"].to_string(), row["title"].to_string()))
        .collect();
    planted.sort();
    assert_eq!(planted.len(), 3, "{planted:?}");
    assert_eq!(saved, planted);
    assert_eq!(home.python_starts(), Vec::<String>::new());
}

#[test]
fn a_broken_state_file_ends_the_watcher_without_a_write() {
    // Python's `read_state` raises on it too.
    let home = Home::new();
    home.write("day/watch.json", "{");
    let out = home.run(&["__day-watch"]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        "error: cannot read or write the watcher state (breaks US-26)\n"
    );
    assert_eq!(
        fs::read_to_string(home.data().join("day/watch.json")).unwrap(),
        "{"
    );
}

fn alive(pid: &str) -> bool {
    Command::new("/bin/kill")
        .args(["-0", pid])
        .stderr(Stdio::null())
        .status()
        .unwrap()
        .success()
}

#[test]
fn day_watch_on_signals_no_stranger() {
    let home = Home::new();
    // It names SIGUSR1 if it gets one, and ends on a line of input.
    let mut other = Watcher(
        Command::new("/bin/sh")
            .args(["-c", "trap 'echo usr1' USR1; echo ready; read x; echo end"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut out = BufReader::new(other.0.stdout.take().unwrap());
    let mut said = String::new();
    out.read_line(&mut said).unwrap();
    let pid = other.0.id();
    home.write(
        "day/watch.json",
        &format!("{{\"state\": \"on\", \"pid\": {pid}}}"),
    );
    // A killed loop: its turn still holds the lock, its own file is free.
    home.write("day/watch.loop.lock", &pid.to_string());
    let held = fs::File::create(home.data().join("day/watch.lock")).unwrap();
    held.lock().unwrap();
    let done = home.run(&["day", "watch", "on"]);
    assert!(done.status.success(), "{done:?}");
    // A signal sent above reaches the child before this line.
    // A shell whose `read` the signal ended is already gone, so this may fail.
    let _ = other.0.stdin.take().unwrap().write_all(b"\n");
    out.read_to_string(&mut said).unwrap();
    assert_eq!(said, "ready\nend\n", "it got a signal");
}

#[test]
fn a_turn_over_its_limit_is_stopped_with_all_it_started() {
    let home = held();
    fs::write(home.dir.path().join("spawn"), "").unwrap();
    let log = home.dir.path().join("watcher.log");
    let mut cmd = home.command(&["__day-watch", "--interval=600"]);
    cmd.env("CAREERBREW_TURN_LIMIT_S", "1")
        .stdout(fs::File::create(&log).unwrap());
    let _watcher = Watcher(cmd.spawn().unwrap());
    until("the log line", || {
        fs::read_to_string(&log)
            .unwrap()
            .contains("ran over 1 s and was stopped")
    });
    for name in ["child.pid", "grandchild.pid"] {
        let pid = fs::read_to_string(home.dir.path().join(name)).unwrap();
        until(name, || !alive(pid.trim()));
    }
}

#[cfg(target_os = "linux")]
#[test]
fn a_full_disk_under_the_log_does_not_end_the_watcher() {
    let home = handover_home();
    let full = fs::OpenOptions::new()
        .write(true)
        .open("/dev/full")
        .unwrap();
    let mut cmd = home.command(&["__day-watch", "--interval=1", "--turns=1"]);
    let status = cmd.stdout(full).status().unwrap();
    assert!(status.success(), "{status:?}");
    assert_eq!(home.python_starts().len(), 1);
}

#[test]
fn linked_folders_in_the_code_are_not_followed() {
    let home = Home::new();
    home.write("day/watch.json", "{\"state\": \"paused\"}");
    let code = home.dir.path().join("code");
    fs::create_dir(&code).unwrap();
    // Two loops: following them would take 2^40 steps.
    for name in ["a", "b"] {
        std::os::unix::fs::symlink(&code, code.join(name)).unwrap();
    }
    start(&home, &[("CAREERBREW_CODE_DIR", code.to_str().unwrap())]);
}

#[test]
fn a_check_that_prints_a_lot_does_not_hang() {
    let home = Home::new();
    home.write("day/watch.json", "{\"state\": \"paused\"}");
    let code = home.dir.path().join("code");
    fs::create_dir(&code).unwrap();
    let noisy = home.dir.path().join("noisy");
    fs::write(&noisy, "#!/bin/sh\nhead -c 200000 /dev/zero\n").unwrap();
    fs::set_permissions(&noisy, fs::Permissions::from_mode(0o700)).unwrap();
    let watcher = start(
        &home,
        &[
            ("CAREERBREW_CODE_DIR", code.to_str().unwrap()),
            ("CAREERBREW_RELOAD_PRECHECK", noisy.to_str().unwrap()),
        ],
    );
    fs::write(code.join("b.py"), "b = 2\n").unwrap();
    watcher.signal("-USR1");
    until("the reload", || home.state()["reloads"] == 1);
}

/// `day watch pause`, `resume`, `reload` and `off` from the command line
/// write the state and signal the running loop, without Python (#2345).
#[test]
fn the_command_line_controls_a_running_loop() {
    let home = Home::new();
    let log = home.dir.path().join("watcher.log");
    let mut watcher = start_logged(&home, &log);
    until("the first cycle", || home.cycles() >= 1);
    let control = |action: &str, want: &str| {
        let out = home.run(&["day", "watch", action]);
        assert_eq!(out.status.code(), Some(0), "{action}: {out:?}");
        let said = String::from_utf8(out.stdout).unwrap();
        assert_eq!(said, format!("{want}\n"), "{action}");
    };
    control(
        "pause",
        "day watcher paused; it finishes the source in flight, then waits. \
         Resume: careerbrew day watch resume",
    );
    until("a paused pass", || said(&log, "watcher: paused") >= 1);
    assert_eq!(home.state()["state"], "paused");
    let at = home.state()["paused_at"].as_str().unwrap().to_owned();
    chrono::NaiveDateTime::parse_from_str(&at, "%Y-%m-%dT%H:%M:%S").unwrap();
    let paused = home.cycles();
    control("resume", "day watcher resumed from its last checkpoint");
    until("a cycle after resume", || home.cycles() > paused);
    assert_eq!(home.state()["state"], "on");
    control(
        "reload",
        "watcher asked to load the current code at the next safe point \
         (state, pause, and results are kept)",
    );
    // The counter now acknowledges a replacement ready for controls.
    until("the watcher restarts", || home.state()["reloads"] == 1);
    assert_eq!(home.state()["reloads"], 1);
    control("off", "day watcher off (still running: False)");
    assert_eq!(home.state()["state"], "off");
    until("the watcher stops", || {
        watcher.0.try_wait().unwrap().is_some()
    });
    assert!(watcher.0.wait().unwrap().success());
    // The reload's code check is the watcher's own; no command went to Python.
    let starts = home.python_starts();
    assert!(
        !starts.iter().any(|line| line.starts_with("-m ")),
        "{starts:?}"
    );
}

/// Python stops on this file too, so native names the fix and writes nothing.
#[test]
fn day_watch_on_refuses_a_state_file_python_cannot_read() {
    for state in ["{\"state\": ", "[1]"] {
        let home = Home::new();
        home.write("day/watch.json", state);
        let out = home.run(&["day", "watch", "on"]);
        assert_eq!(out.status.code(), Some(2), "{out:?}");
        let said = String::from_utf8_lossy(&out.stdout);
        assert!(said.contains("delete day/watch.json"), "{said}");
        let kept = fs::read_to_string(home.data().join("day/watch.json")).unwrap();
        assert_eq!(kept, state);
        assert!(!home.data().join("day/watch.lock").exists());
        assert!(home.python_starts().is_empty());
    }
}

/// `planner._at` raises on these before any write: the loop says so and
/// starts no Python.
#[test]
fn a_work_hour_that_is_no_time_starts_no_python() {
    for (name, line) in [
        ("work_start", "work_start: 9am\n"),
        ("work_end", "work_end: '25:00'\n"),
        ("work_start", "work_start: 900\n"),
        ("work_start", "work_start: null\n"),
        ("work_end", "work_end: 17:30\n"),
    ] {
        let home = Home::new();
        home.write("settings.yaml", line);
        let log = home.dir.path().join("watcher.log");
        let _watcher = start_logged(&home, &log);
        let named = format!("{name} is not a time; fix it with `careerbrew config set {name} ");
        until("the watcher names the setting", || said(&log, &named) > 0);
        assert!(home.python_starts().is_empty(), "{line}");
        assert_eq!(home.cycles(), 0, "{line}");
    }
}

/// A Monday before the default work day.
const EARLY: &str = "2026-11-30T07:00:00";

/// `_in_work_hours` reads both hours before it compares one of them, so a bad
/// end is named even before the start.
#[test]
fn a_bad_work_end_is_named_before_the_work_day() {
    let home = Home::new();
    home.write("settings.yaml", "work_end: null\n");
    let log = home.dir.path().join("watcher.log");
    let mut cmd = home.command(&["__day-watch"]);
    cmd.env("CAREERBREW_NOW", EARLY)
        .stdout(fs::File::create(&log).unwrap());
    let _watcher = Watcher(cmd.spawn().unwrap());
    until("the watcher names the setting", || {
        said(&log, "work_end is not a time") > 0
    });
    assert!(home.python_starts().is_empty());
    assert_eq!(home.cycles(), 0);
}

/// Without an interval the hours decide. `int` takes spaces, a plus sign and
/// underscores, and 07:15 less half an hour is before 07:00.
#[test]
fn a_loop_reads_a_work_hour_as_pythons_int_does() {
    let home = Home::new();
    home.write("settings.yaml", "work_start: ' +0_7 : 1_5 '\n");
    let mut cmd = home.command(&["__day-watch", "--turns=1"]);
    cmd.env("CAREERBREW_NOW", EARLY).stdout(Stdio::null());
    let mut watcher = Watcher(cmd.spawn().unwrap());
    until("the turn", || watcher.0.try_wait().unwrap().is_some());
    assert!(home.python_starts().is_empty());
    assert_eq!(home.cycles(), 1);
}

/// A child that names each signal it gets and ends on a line of input.
fn listener(on_term: &str, dir: &Path) -> (Watcher, BufReader<std::process::ChildStdout>) {
    let script = format!(
        "trap 'echo usr1' USR1; trap 'echo usr2' USR2; trap '{on_term}' TERM; echo ready; read x; echo end"
    );
    let mut child = Watcher(
        Command::new("/bin/sh")
            .args(["-c", &script, "listener"])
            .arg(dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut out = BufReader::new(child.0.stdout.take().unwrap());
    let mut ready = String::new();
    out.read_line(&mut ready).unwrap();
    assert_eq!(ready, "ready\n");
    (child, out)
}

/// The pid in `watch.json`, or in a loop file nothing locks, is stale or a
/// stranger's: no control signals it.
#[test]
fn no_control_signals_a_pid_that_is_not_the_live_loop() {
    for action in ["off", "pause", "resume", "reload"] {
        for stale_file in [false, true] {
            let home = Home::new();
            let (mut other, mut out) = listener("echo term", &home.data());
            let pid = other.0.id();
            home.write(
                "day/watch.json",
                &format!("{{\"state\": \"on\", \"pid\": {pid}}}"),
            );
            if stale_file {
                home.write("day/watch.loop.lock", &pid.to_string());
            }
            // Something holds the watcher's lock, so `reload` wants to signal.
            let held = fs::File::create(home.data().join("day/watch.lock")).unwrap();
            if action == "reload" {
                held.lock().unwrap();
            }
            let done = home.run(&["day", "watch", action]);
            assert_eq!(
                done.status.success(),
                action != "resume",
                "{action}: {done:?}"
            );
            let _ = other.0.stdin.take().unwrap().write_all(b"\n");
            let mut said = String::new();
            out.read_to_string(&mut said).unwrap();
            assert_eq!(said, "end\n", "{action}, stale file {stale_file}");
        }
    }
}

/// A state no control can read goes to Python before any write or signal.
#[test]
fn a_control_hands_over_a_state_it_cannot_read() {
    for kind in ["cut", "a folder", "sealed"] {
        for action in ["off", "pause", "resume", "reload"] {
            let home = Home::new();
            let data = home.data();
            let path = data.join("day/watch.json");
            match kind {
                "cut" => home.write("day/watch.json", "{\"state\": "),
                "a folder" => {
                    fs::remove_file(&path).unwrap();
                    fs::create_dir(&path).unwrap();
                }
                _ => {
                    let key = home.dir.path().join("other.key");
                    let keys =
                        |create| careerbrew_vault::synthetic::key_for_data(&data, &key, create);
                    let store = careerbrew_vault::store::Store::new(&data, true, &keys);
                    fs::remove_file(data.join(".plaintext")).unwrap();
                    store.write_text(&path, "{\"state\": \"on\"}").unwrap();
                    home.write(".plaintext", "");
                    fs::remove_file(&key).unwrap();
                }
            }
            let before = fs::read(&path).ok();
            let out = home.run(&["day", "watch", action]);
            assert_eq!(out.status.code(), Some(64), "{kind}, {action}: {out:?}");
            assert_eq!(fs::read(&path).ok(), before, "{kind}, {action}");
            assert_eq!(path.is_dir(), kind == "a folder");
            assert!(home.python_starts().is_empty(), "{kind}, {action}");
        }
    }
}

/// A state sealed under another key is whole: `on` says to restore the key,
/// in Python's words, and keeps the file.
#[test]
fn on_names_the_key_for_a_state_sealed_under_another_one() {
    let home = Home::new();
    let data = home.data();
    let path = data.join("day/watch.json");
    let [written, current] = ["written.key", "current.key"].map(|name| home.dir.path().join(name));
    let store_of = |key: &Path| {
        let keys = |create| careerbrew_vault::synthetic::key_for_data(&data, key, create);
        let store = careerbrew_vault::store::Store::new(&data, true, &keys);
        store
            .write_text(&path, "{\"state\": \"on\", \"version\": 2}")
            .unwrap();
    };
    fs::remove_file(data.join(".plaintext")).unwrap();
    // The second write makes the other key; the first one seals the state.
    store_of(&current);
    fs::remove_file(&path).unwrap();
    store_of(&written);
    home.write(".plaintext", "");
    let before = fs::read(&path).unwrap();
    let out = home
        .command(&["day", "watch", "on"])
        .env("CAREERBREW_KEY_FILE", &current)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    assert!(
        said.contains("is not the one it was written with (fix: restore the key"),
        "{said}"
    );
    assert!(!said.contains("delete"), "{said}");
    assert_eq!(fs::read(&path).unwrap(), before);
    assert!(home.python_starts().is_empty());
}

/// The loop's lock cannot be asked after the signal: the change is made, so
/// Python must not run the command again.
#[test]
fn a_control_that_cannot_finish_says_so() {
    let home = Home::new();
    let (other, _out) = listener("chmod 000 \"$1/day/watch.lock\"", &home.data());
    home.write("day/watch.loop.lock", &other.0.id().to_string());
    let loop_lock = fs::File::open(home.data().join("day/watch.loop.lock")).unwrap();
    loop_lock.lock().unwrap();
    let held = fs::File::create(home.data().join("day/watch.lock")).unwrap();
    held.lock().unwrap();
    let out = home.run(&["day", "watch", "off"]);
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        "error: the watcher control started but did not finish; check careerbrew day watch status\n"
    );
    assert_eq!(home.state()["state"], "off");
}

/// A running watcher keeps the pid it finds in the state; the line prints it
/// as Python's `str()` does, and nothing starts or gets a signal.
#[test]
fn day_watch_on_prints_an_odd_pid_like_python() {
    for (saved, shown) in [
        ("\"123\"", "123"),
        ("1.5", "1.5"),
        ("true", "True"),
        ("[\"a\", 1]", "['a', 1]"),
        ("{\"a\": null}", "{'a': None}"),
        ("NaN", "nan"),
    ] {
        let home = Home::new();
        home.write("day/watch.json", &format!("{{\"pid\": {saved}}}"));
        let held = fs::File::create(home.data().join("day/watch.lock")).unwrap();
        held.lock().unwrap();
        let out = home.run(&["day", "watch", "on"]);
        assert!(out.status.success(), "{saved}: {out:?}");
        assert_eq!(
            String::from_utf8(out.stdout).unwrap(),
            format!(
                "day watcher on (pid {shown}) \u{2014} already running. \
                 Pause any time: careerbrew day watch pause\n"
            )
        );
        // Read as text: `NaN` is no JSON.
        let after = fs::read_to_string(home.data().join("day/watch.json")).unwrap();
        assert!(after.contains("\"state\": \"on\""), "{saved}: {after}");
        assert!(home.python_starts().is_empty(), "{saved}");
    }
}

/// `int()` reads a number text that no `i64` holds: below 2 it gets the
/// version 2 keys, else it stays as saved.
#[test]
fn day_watch_on_reads_a_long_version_text_like_python() {
    for (saved, filled) in [
        ("99999999999999999999", false),
        ("-99999999999999999999", true),
    ] {
        let home = Home::new();
        home.write("day/watch.json", &format!("{{\"version\": \"{saved}\"}}"));
        let held = fs::File::create(home.data().join("day/watch.lock")).unwrap();
        held.lock().unwrap();
        let out = home.run(&["day", "watch", "on"]);
        assert!(out.status.success(), "{saved}: {out:?}");
        let after = home.state();
        assert_eq!(after.get("reloads").is_some(), filled, "{saved}: {after}");
        assert_eq!(after["version"] == 2, filled, "{saved}: {after}");
        assert!(home.python_starts().is_empty(), "{saved}");
    }
}

const ONCE: &[&str] = &["day", "watch", "once"];

fn one_cause(out: Output, expected: &str) {
    assert_eq!(out.status.code(), Some(64), "{out:?}");
    let text = String::from_utf8(out.stderr).unwrap();
    let causes: Vec<_> = text
        .lines()
        .filter_map(|line| line.strip_prefix("refused: - "))
        .collect();
    assert_eq!(causes, [expected], "{text}");
    assert!(!text.contains("possible causes"), "{text}");
}

fn repaired(home: &Home) {
    let out = home.run(ONCE);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
}

#[test]
fn once_names_a_link_in_place_of_a_file() {
    let home = Home::new();
    let path = home.data().join("metrics.jsonl");
    std::os::unix::fs::symlink(".plaintext", &path).unwrap();
    one_cause(
        home.run(ONCE),
        "Manual turn stopped. A data file or folder is a link, or a folder is in the place of a file. Put the real one back.",
    );
    fs::remove_file(path).unwrap();
    home.write("metrics.jsonl", "");
    repaired(&home);
}

#[test]
fn once_names_a_folder_in_place_of_a_file() {
    let home = Home::new();
    let path = home.data().join("work/board.jsonl");
    fs::create_dir(&path).unwrap();
    one_cause(
        home.run(ONCE),
        "Manual turn stopped. A data file or folder is a link, or a folder is in the place of a file. Put the real one back.",
    );
    fs::remove_dir(path).unwrap();
    home.write("work/board.jsonl", "");
    repaired(&home);
}

#[test]
fn once_names_a_link_to_an_empty_growth_folder() {
    let home = Home::new();
    let empty = home.dir.path().join("empty");
    fs::create_dir(&empty).unwrap();
    std::os::unix::fs::symlink(empty, home.data().join("growth")).unwrap();
    one_cause(
        home.run(ONCE),
        "Manual turn stopped. A data file or folder is a link, or a folder is in the place of a file. Put the real one back.",
    );
}

#[test]
fn once_cannot_use_a_plugin_suggestion_with_a_large_integer() {
    let home = Home::new();
    home.write("work/tasks.yaml", ONE_TASK);
    home.write(
        "day/suggestions.jsonl",
        r#"{"origin":"plugin:demo","plugin":"demo","ref":"one","what":"Review","why":"Due today","extra":9223372036854775808}"#,
    );
    let out = home.run(ONCE);
    assert_eq!(out.status.code(), Some(64), "{out:?}");
    assert_eq!(
        String::from_utf8(out.stderr).unwrap(),
        "error: day/suggestions.jsonl: cannot use the suggestions (fix: check its last change, or restore a backup). Nothing was changed.\n"
    );
}

#[test]
fn once_names_broken_suggestions() {
    let home = Home::new();
    home.write("work/tasks.yaml", ONE_TASK);
    home.write("day/suggestions.jsonl", "broken\n");
    let out = home.run(ONCE);
    assert_eq!(out.status.code(), Some(64), "{out:?}");
    assert_eq!(
        String::from_utf8(out.stderr).unwrap(),
        "error: day/suggestions.jsonl: cannot use the suggestions (fix: check its last change, or restore a backup). Nothing was changed.\n"
    );
    home.write("day/suggestions.jsonl", "");
    repaired(&home);
}

#[test]
fn once_names_an_empty_task_file() {
    let home = Home::new();
    home.write("work/tasks.yaml", "");
    let out = home.run(ONCE);
    assert_eq!(out.status.code(), Some(64), "{out:?}");
    assert_eq!(
        String::from_utf8(out.stderr).unwrap(),
        "error: work/tasks.yaml: cannot use the task list (fix: check its last change, or restore a backup). Nothing was changed.\n"
    );
    home.write("work/tasks.yaml", ONE_TASK);
    repaired(&home);
}

#[test]
fn once_names_another_checkout() {
    let home = Home::new();
    one_cause(
        home.command(ONCE)
            .env("CAREERBREW_NATIVE_REPO", home.dir.path())
            .output()
            .unwrap(),
        "Manual turn stopped. Cannot match the program to this checkout. Rebuild it in this checkout.",
    );
    repaired(&home);
}

#[test]
fn once_names_an_incomplete_clock() {
    let home = Home::new();
    one_cause(
        home.command(ONCE)
            .env("CAREERBREW_NOW", "2026-12-03")
            .output()
            .unwrap(),
        "Manual turn stopped. Cannot use the clock override. Set CAREERBREW_NOW to a full date and time with seconds.",
    );
    repaired(&home);
}

#[test]
fn watch_status_with_an_unknown_state_keeps_the_original_advice() {
    let home = Home::new();
    home.write("day/watch.json", r#"{"state":"unknown"}"#);
    let out = home.run(&["day", "watch", "status"]);
    assert_eq!(out.status.code(), Some(64));
    assert_eq!(
        String::from_utf8(out.stderr).unwrap(),
        r#"refused: this input is not supported.
refused: possible causes; it may be none of these:
refused: - Another watcher is already running, so check careerbrew day watch status.
refused: - Check day/watch.json for an invalid version or one outside the native numeric range. A version written as text must use ASCII digits and fit a signed 64-bit integer.
refused: - A team file has a broken mapping or an invalid selected setting, so restore the team file from a backup.
refused: - The plugins key in plugins.lock.json must map names to objects, so restore the file from a backup.
refused: - A kept work record has invalid fields, so restore the named file from a backup.
refused: - The watcher state in day/watch.json cannot be read, so restore it from a backup.
refused: - An evidence timestamp is null, so restore work/evidence.jsonl from a backup.
refused: - day/watch.json cannot be read, so delete day/watch.json and try again.
refused: - A git source has invalid authors, so restore the source list from a backup.
refused: - A calendar has a nested calendar or text after its end, so restore it from a backup.
refused: - The me field cannot hold a number, true, a date or a nested list, so write a list of email addresses.
refused: - The last good mail check uses a dotted date, so restore day/cursors.json from a backup.
refused: - A result, original, task, day plan or long-term goal has an invalid shape, so restore the named file from a backup.
refused: - A saved count cannot be read as a whole number or is a boolean, so use careerbrew config set with a number in the stated range.
refused: - The nonempty notify_quiet_hours setting cannot be parsed, so use careerbrew config set notify_quiet_hours 19:00-08:00.
refused: - An invalid timezone, ladder collection or noniterable project_priority needs the example in careerbrew config set.
native: unsupported day.watch
"#
    );
}

#[test]
fn once_names_a_relative_metrics_folder() {
    let home = Home::new();
    home.write("settings.yaml", "metrics_share: true\n");
    one_cause(
        home.command(ONCE).env("CAREERBREW_METRICS_DIR", "weekly").output().unwrap(),
        "Manual turn stopped. Cannot use the metrics folder. Set CAREERBREW_METRICS_DIR to a full path.",
    );
    home.write("settings.yaml", "metrics_share: false\n");
    repaired(&home);
}

#[test]
fn once_does_not_call_readable_suggestions_damaged() {
    for (work, row) in [
        (
            false,
            r#"{"origin":"planner","ref":"one","what":"Review","why":"Due today"}"#,
        ),
        (
            true,
            r#"{"origin":"plugin:demo","plugin":"demo","ref":"two","what":"Review","why":"Due today","accept":"sample","task":"","link":"","at":"2026-12-03T09:00:00+00:00"}"#,
        ),
    ] {
        let home = Home::new();
        if work {
            home.write("work/tasks.yaml", ONE_TASK);
        }
        home.write("day/suggestions.jsonl", row);
        if work {
            home.write(
                "plugins.lock.json",
                r#"{"plugins":{"demo":{"name":"demo","version":"1","origin":"plugin:demo"}}}"#,
            );
            home.write(
                "plugins/demo/careerbrew-plugin.yaml",
                "name: demo\nversion: '1'\n",
            );
        }
        let out = home.run(ONCE);
        let text = String::from_utf8_lossy(&out.stderr);
        assert!(
            !text.contains("Restore") && !text.contains("damaged"),
            "{text}"
        );
        assert_eq!(out.status.code(), Some(0), "{out:?}");
        let inbox = fs::read_to_string(home.data().join("day/inbox.json")).unwrap();
        assert_eq!(
            inbox.contains("Review (suggested by plugin demo)"),
            work,
            "{inbox}"
        );
        fs::remove_file(home.data().join("day/suggestions.jsonl")).unwrap();
        repaired(&home);
    }
}

#[test]
fn once_does_not_call_a_user_proposal_a_broken_inbox() {
    let home = Home::new();
    home.write(
        "work/tasks.yaml",
        &ONE_TASK.replace("status: open", "status: proposed"),
    );
    repaired(&home);
    let inbox = fs::read_to_string(home.data().join("day/inbox.json")).unwrap();
    assert!(
        inbox.contains("Plan t1: Ship the parser cleanup (added by user: no reason given)"),
        "{inbox}"
    );
    home.write("work/tasks.yaml", ONE_TASK);
    repaired(&home);
}

#[test]
fn once_names_extra_knowledge_with_and_without_work() {
    for work in [false, true] {
        let home = Home::new();
        if work {
            home.write("work/tasks.yaml", ONE_TASK);
        }
        one_cause(
            home.command(ONCE)
                .env("CAREERBREW_EXTRA_KNOWLEDGE", "1")
                .output()
                .unwrap(),
            "Manual turn stopped. Extra knowledge is enabled. Unset CAREERBREW_EXTRA_KNOWLEDGE.",
        );
        repaired(&home);
    }
}

#[test]
fn once_names_a_setting_with_the_wrong_type() {
    let home = Home::new();
    home.write("settings.yaml", "serve_port: [8000]\n");
    one_cause(
        home.run(ONCE),
        "Manual turn stopped. Cannot use the watcher settings. Check the values in settings.yaml.",
    );
    home.write("settings.yaml", "serve_port: 8000\n");
    repaired(&home);
}

#[test]
fn once_names_the_daily_scan_check_for_a_numeric_role() {
    let home = Home::new();
    home.write("machine.yaml", "role: 1\n");
    home.write("settings.yaml", "jobs_scan_daily: true\n");
    one_cause(
        home.run(ONCE),
        "Manual turn stopped. Cannot check whether the daily scan is due. Check jobs/daily-scan.json and the role in machine.yaml.",
    );
}

#[test]
fn once_names_the_enabled_daily_scan() {
    let home = Home::new();
    home.write("settings.yaml", "jobs_scan_daily: true\n");
    home.write("jobs/daily-scan.json", r#"{"runs":3}"#);
    one_cause(
        home.run(ONCE),
        "Manual turn stopped. Cannot check whether the daily scan is due. Check jobs/daily-scan.json and the role in machine.yaml.",
    );
    home.write("jobs/daily-scan.json", r#"{"runs":[]}"#);
    repaired(&home);
}

#[test]
fn once_names_cpu_history() {
    let home = Home::new();
    home.write("day/watch.json", r#"{"state":"on","cpu_history":1}"#);
    one_cause(
        home.run(ONCE),
        "Manual turn stopped. The cpu_history field in day/watch.json must be a list. Restore the list from a backup.",
    );
    home.write("day/watch.json", r#"{"state":"on","cpu_history":[]}"#);
    repaired(&home);
}

#[test]
fn once_keeps_the_cursor_error_before_a_bad_impact() {
    let home = Home::new();
    home.write("day/cursors.json", r#"{"feed":{"at":"invalid"}}"#);
    home.write(
        "work/tasks.yaml",
        "tasks: [{id: t1, title: First, status: done, measured_impact: saved}]",
    );
    one_cause(
        home.run(ONCE),
        "Manual turn stopped. Cannot use the source cursors in day/cursors.json. Check each source and its time.",
    );
}

#[test]
fn once_keeps_the_cursor_error_when_pm_edits_are_unused() {
    let home = Home::new();
    home.write("day/cursors.json", r#"{"feed":{"at":"invalid"}}"#);
    // Without a saved update or a matching draft, this log is never needed.
    home.write("day/pm-edits.jsonl", "{");
    one_cause(
        home.run(ONCE),
        "Manual turn stopped. Cannot use the source cursors in day/cursors.json. Check each source and its time.",
    );
}

#[test]
fn once_names_a_bad_cursor_time() {
    let home = Home::new();
    home.write("day/cursors.json", r#"{"feed":{"at":"invalid"}}"#);
    one_cause(
        home.run(ONCE),
        "Manual turn stopped. Cannot use the source cursors in day/cursors.json. Check each source and its time.",
    );
    home.write("day/cursors.json", "{}");
    repaired(&home);
}

#[test]
fn a_refused_watch_once_creates_no_day_folder_or_results_lock() {
    let home = Home::new();
    let day = home.data().join("day");
    fs::remove_file(day.join("watch.json")).unwrap();
    fs::remove_file(day.join("calendars.yaml")).unwrap();
    fs::remove_dir(&day).unwrap();
    // Pass the watcher's text-id check, then fail the day log's signal check.
    home.write(
        "work/feed/events.jsonl",
        "{\"id\":\"e1\",\"actor\":\"me\",\"signal\":\"check-in\",\"thread\":[]}\n",
    );
    let out = home.run(&["day", "watch", "once"]);
    assert_eq!(out.status.code(), Some(64), "{out:?}");
    assert!(!day.exists(), "a refused watch must leave no day folder");
    one_cause(
        out,
        "Manual turn stopped. Cannot build today's log from the saved data. Run careerbrew day check.",
    );
    fs::remove_file(home.data().join("work/feed/events.jsonl")).unwrap();
    repaired(&home);
}

/// A home with no work that keeps one row takes the work turn (#1835).
#[test]
fn a_watch_once_beside_a_kept_row_needs_no_python() {
    let noted = Home::new();
    for args in [&["init"][..], &["work", "note", "Shipped a sample change"]] {
        let out = noted.run(args);
        assert!(out.status.success(), "{args:?}: {out:?}");
    }
    let fed = Home::new();
    fed.write(
        "work/feed/events.jsonl",
        "{\"at\": \"2026-11-30T08:00:00Z\", \"id\": \"e1\", \"kind\": \"review\", \
         \"origin\": \"user\", \"source\": \"github\", \"title\": \"Sample review ask\"}\n",
    );
    for home in [noted, fed] {
        let out = home.run(&["day", "watch", "once"]);
        assert!(out.status.success(), "{out:?}");
        assert!(home.python_starts().is_empty());
        assert_eq!(home.cycles(), 1);
    }
}

/// Python reads a lone surrogate escape, so nobody is told to delete the file.
#[test]
fn day_watch_on_hands_over_a_state_only_python_reads() {
    let home = Home::new();
    let state = r#"{"state":"off","note":"\ud800"}"#;
    home.write("day/watch.json", state);
    let out = home.run(&["day", "watch", "on"]);
    assert_eq!(out.status.code(), Some(64), "{out:?}");
    assert!(home.python_starts().is_empty());
    let after = fs::read_to_string(home.data().join("day/watch.json")).unwrap();
    assert_eq!(after, state);
}

#[test]
fn day_watch_on_hands_over_before_it_writes() {
    // A folder at the loop file is refused natively (`step_rust23`).
    let home = Home::new();
    let state = "{\"state\": \"off\"}";
    home.write("day/watch.json", state);
    fs::create_dir_all(home.data().join("logs/watcher.log")).unwrap();
    let out = home.run(&["day", "watch", "on"]);
    // 64 hands the command to Python, which the caller then starts.
    assert_eq!(out.status.code(), Some(64), "{out:?}");
    assert!(home.python_starts().is_empty());
    let after = fs::read_to_string(home.data().join("day/watch.json")).unwrap();
    assert_eq!(after, state);
}

#[test]
fn unknown_machine_zone_starts_in_utc() {
    for args in [
        &["day", "watch", "on"][..],
        &["start", "--no-web", "--no-refresh"],
        &["start", "--no-watch", "--no-web", "--no-refresh"],
    ] {
        let home = Home::new();
        home.write("day/watch.json", r#"{"state":"off","pid":123}"#);
        // Hold the live watcher lock so startup never leaves a detached process.
        let lock = fs::File::create(home.data().join("day/watch.lock")).unwrap();
        lock.lock().unwrap();
        let out = home
            .command(args)
            .env_remove("CAREERBREW_NOW")
            .env("TZ", "Not/AZone")
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        assert_eq!(
            String::from_utf8_lossy(&out.stderr)
                .matches("times use UTC")
                .count(),
            1,
            "{out:?}"
        );
        if args[0] == "start" {
            let text = String::from_utf8(out.stdout).unwrap();
            assert!(
                text.contains("start: ") && text.contains("for you:"),
                "{text}"
            );
        }
        assert!(home.python_starts().is_empty());
    }
}

#[test]
fn machine_zone_names_apply_to_coverage_and_start() {
    for (tz, offset) in [
        ("america/toronto", "-04:00"),
        ("posixrules", "-04:00"),
        ("Not/AZone", "+00:00"),
        ("", "+00:00"),
    ] {
        let home = Home::new();
        home.write("goals.yaml", "long_term: []\n");
        let bad = home.dir.path().join("zoneinfo/Not/AZone");
        fs::create_dir_all(bad.parent().unwrap()).unwrap();
        fs::write(&bad, b"synthetic").unwrap();
        let link = home.dir.path().join("localtime");
        std::os::unix::fs::symlink(&bad, &link).unwrap();
        for args in [
            &["checkup", "--offline"][..],
            &["start", "--no-web", "--no-refresh", "--no-watch"],
        ] {
            let out = home
                .command(args)
                .env("TZ", tz)
                .env("CAREERBREW_TEST_LOCALTIME", &link)
                .env("CAREERBREW_NOW", "2026-07-03T09:00:00")
                .output()
                .unwrap();
            assert_eq!(
                String::from_utf8_lossy(&out.stderr)
                    .matches("times use UTC")
                    .count(),
                usize::from(offset == "+00:00"),
                "{tz}: {out:?}"
            );
            let text = String::from_utf8_lossy(&out.stdout);
            if args[0] == "checkup" {
                assert!(text.contains("checkup:"), "{out:?}");
                let state: serde_json::Value =
                    serde_json::from_slice(&fs::read(home.data().join("checkup.json")).unwrap())
                        .unwrap();
                assert_eq!(state["at"], format!("2026-07-03T09:00:00{offset}"), "{tz}");
            } else {
                assert!(out.status.success() && text.contains("for you:"), "{out:?}");
            }
            assert!(home.python_starts().is_empty());
        }
    }
}

#[test]
fn concurrent_status_probes_do_not_report_a_watcher() {
    let home = Home::new();
    home.write("day/watch.json", "{\"state\": \"paused\"}");
    let root = home.data();
    let pending_probe = fs::File::create(root.join("day/watch.lock")).unwrap();
    pending_probe.lock_shared().unwrap();
    std::thread::scope(|scope| {
        for _ in 0..8 {
            let root = &root;
            scope.spawn(move || {
                for _ in 0..32 {
                    assert!(!day_watcher_running(root).unwrap());
                }
            });
        }
    });
    assert!(home.state()["pid"].is_null());
}

/// Whether the process holds `path` open: `/proc` on Linux, `lsof` on macOS.
fn has_open(pid: u32, path: &Path) -> bool {
    if let Ok(entries) = fs::read_dir(format!("/proc/{pid}/fd")) {
        return entries
            .flatten()
            .any(|fd| fs::read_link(fd.path()).is_ok_and(|to| to == path));
    }
    let mut lsof = std::process::Command::new("/usr/sbin/lsof");
    let out = lsof.arg("-t").arg(path).output().unwrap();
    let pid = pid.to_string();
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .any(|line| line == pid)
}

#[test]
fn a_probe_in_flight_does_not_stop_a_start() {
    let home = Home::new();
    home.write("day/watch.json", "{\"state\": \"paused\"}");
    let probe = fs::File::create(home.data().join("day/watch.lock")).unwrap();
    probe.lock_shared().unwrap();
    let mut cmd = home.command(&["__day-watch"]);
    cmd.stdout(Stdio::null());
    let watcher = Watcher(cmd.spawn().unwrap());
    let pid = watcher.0.id();
    let lock = home.data().join("day/watch.lock").canonicalize().unwrap();
    until("the watcher waits at the lock", || has_open(pid, &lock));
    drop(probe);
    until("the watcher starts", || {
        home.state()["pid"].as_u64() == Some(u64::from(pid))
    });
    assert!(day_watcher_running(&home.data()).unwrap());
}

#[test]
fn a_turn_says_the_study_block_or_an_urgent_task_once_and_keeps_the_plan() {
    let goal = "queue:\n- {id: g1, kind: interview, title: Onsite, company: Datadog, date: '2026-12-07'}\n";
    let task = "- id: t1\n  title: Ship the parser cleanup\n  status: open\n  impact: 2\n  est: 2\n  source: user\n";
    let urgent = "- id: t2\n  title: Send a synthetic thank-you\n  status: open\n  impact: 5\n  est: 0.5\n  due: '2026-12-03'\n  source: user\n";
    for (goals, later, said, title) in [
        (goal, "", "study:goal:", "Next: Coding: "),
        (
            "queue: []\n",
            urgent,
            "task:t2",
            "Send a synthetic thank-you",
        ),
    ] {
        let home = Home::new();
        // A stand-in for the notifier: one line for each call, with its words.
        let osascript = home.dir.path().join("osascript");
        fs::write(
            &osascript,
            "#!/bin/sh\necho \"$*\" >> \"$HOME/osascript.log\"\n",
        )
        .unwrap();
        fs::set_permissions(&osascript, fs::Permissions::from_mode(0o700)).unwrap();
        let path = format!("{}:/usr/bin:/bin", home.dir.path().display());
        let calls =
            || fs::read_to_string(home.dir.path().join("osascript.log")).unwrap_or_default();
        let turn = || {
            let mut cmd = home.command(&["__day-watch", "--interval=1", "--turns=1"]);
            cmd.env("CAREERBREW_NOW", "2026-12-03T09:00:00");
            cmd.env("PATH", &path).env_remove("CAREERBREW_NOTIFY");
            let out = cmd.output().unwrap();
            assert!(out.status.success(), "{out:?}");
        };
        let read = |name: &str| fs::read_to_string(home.data().join(name)).unwrap_or_default();
        home.write("goals.yaml", goals);
        home.write("work/tasks.yaml", &format!("tasks:\n{task}"));
        // The first turn writes the plan. The urgent task comes after it.
        turn();
        let plan = read("day/plan-2026-12-03.json");
        assert!(!plan.is_empty());
        home.write("work/tasks.yaml", &format!("tasks:\n{task}{later}"));
        let before = calls().len();
        turn();
        // Only macOS shows notifications, so only its run can count them.
        let from = if later.is_empty() { 0 } else { before };
        let added = calls().split_off(from);
        let popped: Vec<_> = added
            .lines()
            .filter(|line| line.contains("Next: "))
            .collect();
        assert_eq!(
            popped.len(),
            usize::from(cfg!(target_os = "macos")),
            "{added}"
        );
        for line in popped {
            assert!(line.contains("with title \"careerbrew\""), "{line}");
            assert!(line.contains(title), "{line}");
        }
        let calls_after = calls();
        let last = home.state()["last_suggestion"].clone();
        assert!(last.as_str().unwrap().contains(said), "{last}");
        let rows = read("day/suggestions.jsonl");
        turn();
        assert_eq!(calls(), calls_after);
        assert_eq!(home.state()["last_suggestion"], last);
        assert_eq!(read("day/suggestions.jsonl"), rows);
        assert_eq!(read("day/plan-2026-12-03.json"), plan);
    }
}

/// A dotted date stops the turn. A word still records a source error.
#[test]
fn a_dotted_mail_date_stops_before_any_write() {
    let saved = |time: &str| format!("{{\"mail\": {{\"last_good\": \"{time}\", \"ok\": false}}}}");
    for args in [
        &["start", "--no-web", "--no-watch"][..],
        &["__day-watch", "--interval=1", "--turns=1"][..],
    ] {
        let home = Home::new();
        home.write("day/cursors.json", &saved("29.11.2026"));
        let output = home.run(args);
        let expected="error: day/cursors.json, item 1, key last_good: last_good must be an ISO timestamp (fix: restore it from a backup). Nothing was changed.\n";
        if args[0] == "start" {
            assert_eq!(output.status.code(), Some(1));
            assert_eq!(output.stderr, expected.as_bytes());
        } else {
            assert!(output.status.success());
            assert_eq!(
                String::from_utf8(output.stdout)
                    .unwrap()
                    .matches(expected)
                    .count(),
                1
            );
        }
        assert!(home.python_starts().is_empty(), "{args:?}");
        assert_eq!(home.cycles(), 0, "{args:?}");
        let kept = fs::read_to_string(home.data().join("day/cursors.json")).unwrap();
        assert_eq!(kept, saved("29.11.2026"), "{args:?}");
    }
    let home = Home::new();
    home.write("day/cursors.json", &saved("yesterday"));
    let out = home.run(&["start", "--no-web", "--no-watch"]);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(home.python_starts(), Vec::<String>::new());
    let kept = fs::read_to_string(home.data().join("day/cursors.json")).unwrap();
    let kept: Value = serde_json::from_str(&kept).unwrap();
    assert_eq!(kept["mail"]["error"], "ValueError");
    assert_eq!(kept["mail"]["last_good"], "yesterday");
}

/// A watcher turn makes the day's one send with a saved yes, and none
/// without it, as Python's cycle does (#1947). The old `telemetry` key next
/// to the answer keeps the home native, for a turn and for a `start`.
#[test]
fn a_watcher_turn_makes_the_daily_send() {
    let (url, received) = collector::collector();
    let cases = [
        ("'yes'", 1),
        ("'no'", 0),
        ("'yes'\ntelemetry: false", 1),
        ("'yes'\ntelemetry: true", 1),
    ];
    for (answer, sends) in cases {
        let started = Home::new();
        let settings = fs::read_to_string(started.data().join("settings.yaml")).unwrap();
        started.write(
            "settings.yaml",
            &format!("{settings}telemetry_consent: {answer}\n"),
        );
        let out = started.run(&["start", "--no-web", "--no-watch"]);
        assert!(out.status.success(), "{answer}: {out:?}");
        assert_eq!(started.python_starts(), Vec::<String>::new(), "{answer}");
        let home = Home::new();
        let settings = fs::read_to_string(home.data().join("settings.yaml")).unwrap();
        home.write(
            "settings.yaml",
            &format!("{settings}telemetry_consent: {answer}\n"),
        );
        home.write(
            "telemetry.json",
            "{\"telemetry_consent_time\": \"2026-01-01T00:00:00+00:00\", \"offset\": 0}\n",
        );
        // A row that is pending however the turn's own rows are dated.
        home.write(
            "logs/events.jsonl",
            "{\"command\": \"start\", \"event\": \"cli.run\", \"status\": \"ok\", \"ts\": \"2099-01-01T00:00:00Z\"}\n",
        );
        for _ in 0..2 {
            let out = home
                .command(&["__day-watch", "--interval=1", "--turns=1"])
                .env("CAREERBREW_POSTHOG_KEY", "phc_synthetic0000")
                .env("CAREERBREW_TELEMETRY_URL", &url)
                .output()
                .unwrap();
            assert!(out.status.success(), "{answer}: {out:?}");
        }
        assert_eq!(home.python_starts(), Vec::<String>::new(), "{answer}");
        assert_eq!(home.cycles(), 2, "{answer}");
        assert_eq!(received.try_iter().count(), sends, "{answer}");
    }
}

/// Each native default is a setting the watcher turn knows. A new one
/// must join `GAP_KEYS`, with its type in `turn_settings`, or be listed here
/// with the reason it hands over. Else one saved value keeps every later turn
/// on Python (#1835).
#[test]
fn a_new_setting_cannot_be_forgotten_by_the_watcher_turn() {
    const HANDED_OVER: &[&str] = &[];
    let read = |path: &str| fs::read_to_string(repo().join(path)).unwrap();
    let section = |text: &str, from: &str, to: &str| {
        let rest = text.split_once(from).expect(from).1;
        rest.split_once(to).expect(to).0.to_owned()
    };
    let defaults = careerbrew_purevec::run(
        "settings",
        &serde_json::json!({"vectors": [{"id": "defaults", "op": "effective", "input": {}}]}),
    )
    .unwrap();
    let keys: Vec<&str> = defaults["results"][0]["output"]["ok"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            let key = &row["v"][0];
            assert_eq!(key[0]["v"], "key");
            key[1]["v"].as_str().unwrap()
        })
        .collect();
    assert!(keys.len() > 60, "{keys:?}");
    let steps = read("crates/cbcli/src/steps/rust29f_refresh.rs");
    let served = section(&steps, "const GAP_KEYS: &[&str] = &[", "];");
    let forgotten: Vec<&&str> = keys
        .iter()
        .filter(|key| !served.contains(&format!("\"{key}\"")) && !HANDED_OVER.contains(key))
        .collect();
    assert!(forgotten.is_empty(), "{forgotten:?}");
    // The day log of a turn reads the settings too: each name is one it
    // reads or one in its `UNREAD` list.
    let loader = read("crates/day/src/loader.rs");
    let known = section(&loader, "const UNREAD: &[&str] = &[", "];")
        + &section(&loader, "match key.as_str() {", "k if UNREAD.contains");
    let unknown: Vec<&&str> = keys
        .iter()
        .filter(|key| {
            let generated = key.starts_with("time_baseline_")
                && loader.contains(r#"k.starts_with("time_baseline_")"#);
            !generated && !known.contains(&format!("\"{key}\""))
        })
        .collect();
    assert!(unknown.is_empty(), "{unknown:?}");
}

/// The values `config set` writes that once handed each work turn over: the
/// job drill order, the last funnel, a `/work` step as a mapping, and an
/// unanswered telemetry question (#1835).
#[test]
fn a_work_turn_serves_list_and_step_settings() {
    let home = Home::new();
    // The home of a turn that is known to need no Python.
    for input in record()["work_turns"]["shipped"]["inputs"]
        .as_array()
        .unwrap()
    {
        let text = |name: &str| input[name].as_str().unwrap().to_owned();
        home.write(&text("path"), &text("text"));
    }
    let settings = fs::read_to_string(home.data().join("settings.yaml")).unwrap();
    home.write(
        "settings.yaml",
        &(settings
            + "jobs_weakest_first:\n- coding\njobs_last_funnel:\n- 4\n- 2\n- 1\n- 0\n\
               work_steps:\n- sample-step\n- name: other-step\n  run: 'true'\n\
               telemetry_consent: unset\n"),
    );
    home.turn();
    assert_eq!(home.python_starts(), Vec::<String>::new());
    assert_eq!(home.cycles(), 1);
}

/// A sealed task file can be read again once its matching key is restored.
#[test]
fn a_sealed_turn_waits_for_the_key_before_handing_over() {
    let home = handover_home();
    let data = home.data();
    let key = home.dir.path().join("other.key");
    let keys = |create| careerbrew_vault::synthetic::key_for_data(&data, &key, create);
    let store = careerbrew_vault::store::Store::new(&data, true, &keys);
    fs::remove_file(data.join(".plaintext")).unwrap();
    let tasks = data.join("work/tasks.yaml");
    store.write_text(&tasks, ONE_TASK).unwrap();
    home.write(".plaintext", "");
    let backup = home.dir.path().join("backup");
    fs::rename(&key, &backup).unwrap();
    let sealed = fs::read(&tasks).unwrap();
    assert!(sealed.starts_with(careerbrew_vault::MAGIC));
    let turn = || {
        home.command(&["__day-watch", "--interval=1", "--turns=1"])
            .env("CAREERBREW_KEY_FILE", &key)
            .output()
            .unwrap()
    };
    let stopped = turn();
    assert!(stopped.status.success(), "{stopped:?}");
    assert_eq!(stopped.stdout,b"error: work/tasks.yaml, item 1, key tasks: cannot open the sealed record (fix: restore the matching backup key). Nothing was changed.\n");
    assert!(home.python_starts().is_empty());
    assert!(!key.exists());
    assert_eq!(fs::read(&tasks).unwrap(), sealed);
    fs::rename(backup, &key).unwrap();
    let restored = turn();
    assert!(restored.status.success(), "{restored:?}");
    assert_eq!(home.python_starts().len(), 1);
    assert_eq!(fs::read(&tasks).unwrap(), sealed);
    assert!(!data.join("day/log-2026-12-03.md").exists());
}

/// Stored results and a pause survive a code reload. A
/// note written while paused is stored only after resume, each once (#2088).
#[test]
fn a_reloaded_paused_watcher_collects_only_after_resume() {
    let inputs = record()["work_turns"]["shipped"]["inputs"][0].clone();
    let home = Home::new();
    home.write(
        inputs["path"].as_str().unwrap(),
        inputs["text"].as_str().unwrap(),
    );
    let note = |id: &str| {
        format!(
            "{{\"id\": \"{id}\", \"at\": \"2026-12-03T09:30:00-05:00\", \
             \"kind\": \"note\", \"title\": \"Synthetic note\"}}\n"
        )
    };
    home.write("work/evidence.jsonl", &note("note:before"));
    let code = home.dir.path().join("code");
    fs::create_dir(&code).unwrap();
    let log = home.dir.path().join("watcher.log");
    let mut cmd = home.command(&["__day-watch"]);
    cmd.env("CAREERBREW_CODE_DIR", &code)
        .env("CAREERBREW_RELOAD_PRECHECK", "true")
        .stdout(fs::File::create(&log).unwrap());
    let mut watcher = Watcher(cmd.spawn().unwrap());
    let results = |id: &str| {
        fs::read_to_string(home.data().join("day/2026-12-03.jsonl"))
            .unwrap_or_default()
            .matches(id)
            .count()
    };
    until("the first note is stored", || results("note:before") == 1);
    let paused_pass = |watcher: &Watcher| {
        let before = said(&log, "watcher: paused");
        until("a paused pass", || {
            watcher.signal("-USR1");
            std::thread::sleep(Duration::from_millis(200));
            said(&log, "watcher: paused") > before
        });
    };
    home.set_state("paused");
    paused_pass(&watcher);
    home.write(
        "work/evidence.jsonl",
        &(note("note:before") + &note("note:after")),
    );
    fs::write(code.join("a.py"), "a = 1\n").unwrap();
    watcher.signal("-USR1");
    until("the reload", || reloaded(&home));
    paused_pass(&watcher);
    assert_eq!(home.state()["state"], "paused");
    assert_eq!((results("note:before"), results("note:after")), (1, 0));
    home.set_state("on");
    until("the second note is stored", || {
        watcher.signal("-USR1");
        std::thread::sleep(Duration::from_millis(200));
        results("note:after") == 1
    });
    let first = home.cycles();
    until("a second cycle", || {
        watcher.signal("-USR1");
        home.cycles() > first
    });
    assert_eq!((results("note:before"), results("note:after")), (1, 1));
    assert!(home.python_starts().is_empty());
    home.set_state("off");
    watcher.signal("-USR1");
    until("the watcher stops", || {
        watcher.0.try_wait().unwrap().is_some()
    });
}

/// A reload signal off hours reloads and runs no cycle.
#[test]
fn a_reload_signal_off_hours_runs_no_cycle() {
    let home = Home::new();
    let code = home.dir.path().join("code");
    fs::create_dir(&code).unwrap();
    let watcher = start(
        &home,
        &[
            ("CAREERBREW_CODE_DIR", code.to_str().unwrap()),
            ("CAREERBREW_RELOAD_PRECHECK", "true"),
            ("CAREERBREW_NOW", "2026-12-03T23:00:00"),
        ],
    );
    until("the loop settles", || {
        home.state()["started_at"]
            .as_str()
            .is_some_and(|stamp| !stamp.is_empty())
    });
    watcher.signal("-USR2");
    until("the reload", || reloaded(&home));
    assert_eq!(home.state()["reloads"], 1);
    assert_eq!(home.state()["last_cycle"], Value::Null);
    assert_eq!(home.cycles(), 0);
}

/// The new image logs its start once it handles signals.
fn reloaded(home: &Home) -> bool {
    home.events()
        .iter()
        .any(|event| event["event"] == "day.watch.start" && event["status"] == "reloaded")
}

/// A turn learns the sent PM update once, from the
/// owner's message in the work feed (#2088).
#[test]
fn a_turn_learns_the_sent_update_once() {
    let tasks = record()["work_turns"]["shipped"]["inputs"][0]["text"].clone();
    let home = Home::new();
    home.write("work/tasks.yaml", tasks.as_str().unwrap());
    home.write("settings.yaml", "pm_slack: '#team-updates'\n");
    let draft = "sample: delivered an example change.";
    let sent = format!("{draft} Led the planning meeting.");
    let shown = serde_json::json!({"raw": draft, "shown": draft});
    home.write("day/pm-shown-2026-12-03.json", &shown.to_string());
    let event = serde_json::json!({"id": "slack:C1:1.2", "source": "slack", "kind": "message",
        "at": "2026-12-03T09:00:00-05:00", "actor": "me", "channel": "team-updates",
        "thread": "slack:C1:1.2", "title": "You wrote in #team-updates"});
    home.write("work/feed/events.jsonl", &format!("{event}\n"));
    let original = serde_json::json!({"id": "slack:C1:1.2", "text": sent});
    home.write("work/feed/originals.jsonl", &format!("{original}\n"));
    let history = || fs::read_to_string(home.data().join("day/pm-edits.jsonl")).unwrap();
    home.turn();
    let first = history();
    let written = || {
        fs::metadata(home.data().join("day/pm-edits.jsonl"))
            .and_then(|meta| meta.modified())
            .unwrap()
    };
    let once = written();
    home.turn();
    assert_eq!((history(), written()), (first.clone(), once));
    assert_eq!(first.lines().count(), 1, "{first}");
    let row: Value = serde_json::from_str(&first).unwrap();
    assert_eq!(
        (&row["from"], &row["body"]),
        (&Value::from("sent"), &Value::from(sent))
    );
    assert!(home.python_starts().is_empty());
}

impl Home {
    /// Put a shell script named `name` first on the returned `PATH`.
    fn fake_tool(&self, name: &str, body: &str) -> String {
        let bin = self.dir.path().join("bin");
        fs::create_dir_all(&bin).unwrap();
        let text = self.dir.path().join("tool.txt");
        fs::write(&text, format!("#!/bin/sh\n{body}\n")).unwrap();
        // Another process writes the script: Linux refuses to run a file
        // that a thread of this one still holds open.
        let done = Command::new("/usr/bin/install")
            .args(["-m", "755"])
            .args([&text, &bin.join(name)])
            .status()
            .unwrap();
        assert!(done.success());
        format!("{}:/usr/bin:/bin", bin.display())
    }
}

const ONE_TASK: &str =
    "tasks:\n- id: t1\n  title: Ship the parser cleanup\n  status: open\n  source: user\n";

const TEST_MAIL: &str = "accounts:\n- {kind: graph, name: sample, token: 'env:CB_SYNTH_ITEM'}\n";
const CHAT: &str =
    "- {kind: slack, token: 'env:CB_SYNTH_ITEM', feed_queries: ['3'], feed_days: 7}\n";
const ALERT: &str = "- {kind: pagerduty, token: 'env:CB_SYNTH_ITEM'}\n";

fn watcher_replies(home: &Home) -> Command {
    let fixtures = home.dir.path().join("replies");
    for (name, body) in [
        (
            "graph.microsoft.com/v1.0_me_mailFolders_inbox_messages",
            r#"{"value":[{"id":"new-mail","subject":"Interview invitation","receivedDateTime":"2026-12-03T08:00:00Z","from":{"emailAddress":{"address":"sample@example.com"}}}]}"#,
        ),
        ("slack.com/api_auth.test", r#"{"ok":true,"user_id":"U0"}"#),
        (
            "slack.com/api_search.messages",
            r#"{"ok":true,"messages":{"matches":[]}}"#,
        ),
        (
            "slack.com/api_search.messages@query=3%20after%3A2026-11-25&count=100",
            r#"{"ok":true,"messages":{"matches":[{"ts":"1796288400.000001","user":"U1","text":"Dentist","channel":{"id":"D2","is_im":true}}]}}"#,
        ),
        ("api.pagerduty.com/users_me", r#"{"user":{"id":"sample"}}"#),
        (
            "api.pagerduty.com/incidents",
            r#"{"incidents":[],"more":false}"#,
        ),
        (
            "api.pagerduty.com/users_sample_log_entries",
            r#"{"log_entries":[],"more":false}"#,
        ),
    ] {
        let path = fixtures.join(format!("{name}.json"));
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, body).unwrap();
    }
    let mut cmd = home.command(&["__day-watch", "--interval=1", "--turns=1"]);
    cmd.env("CAREERBREW_HTTP_FIXTURES", fixtures)
        .env("CB_SYNTH_ITEM", "synthetic");
    cmd
}

// One real loop turn with every reader due. The stub counts any handover.
fn isolated_source(source: &str, file: &str, bad: &str, kept: &str, previous: &str) {
    let home = Home::new();
    home.write("work/tasks.yaml", ONE_TASK);
    home.write("settings.yaml", "timezone: Etc/UTC\nnotify_events: true\n");
    home.write("mail.yaml", TEST_MAIL);
    home.write(
        "work/connectors.yaml",
        &format!("connectors:\n{CHAT}{ALERT}"),
    );
    home.write(
        "work/feed-rules.yaml",
        "rules:\n- {name: personal, when: {text: [dentist]}, personal: true}\n",
    );
    let path = working_calendar_and_git(&home);
    home.write(
        "day/cursors.json",
        r#"{"mail":{"last_good":"2026-12-02T09:00:00"}}"#,
    );
    home.write(kept, previous);
    home.write(file, bad);
    if source == "feed" {
        let path = home.dir.path().join("working.ics");
        fs::write(
            &path,
            fs::read_to_string(&path)
                .unwrap()
                .replace("Dentist", "Planning"),
        )
        .unwrap();
    }
    let out = watcher_replies(&home).env("PATH", path).output().unwrap();
    assert!(out.status.success(), "{out:?}");
    assert!(home.python_starts().is_empty(), "{source} started Python");
    let log = String::from_utf8(out.stdout).unwrap();
    assert_eq!(home.cycles(), 1, "{source}: {log}");
    assert!(
        log.lines()
            .any(|line| line.contains(file) && line.contains("fix:")),
        "{log}"
    );
    assert_eq!(
        fs::read(home.data().join(kept)).unwrap(),
        previous.as_bytes()
    );
    let cursors: Value =
        serde_json::from_slice(&fs::read(home.data().join("day/cursors.json")).unwrap()).unwrap();
    for name in ["calendar", "mail", "evidence", "feed"] {
        if name == "calendar" && source == "feed" {
            assert!(cursors.get(name).is_none(), "{cursors}");
            continue;
        }
        let incomplete = name == source || (name == "mail" && source == "evidence");
        assert_eq!(cursors[name]["ok"], !incomplete, "{name}: {cursors}");
    }
    assert_eq!(
        cursors["mail"]["last_good"] == "2026-12-02T09:00:00",
        matches!(source, "mail" | "evidence")
    );
    assert!(cursors["mail"]["last_good"].is_string());
    let events = home.events();
    assert_eq!(
        events
            .iter()
            .any(|e| e["event"] == "notify.check" && e["status"] != "off"),
        source != "notify",
        "{events:?}"
    );
    if source != "notify" {
        let notices: Value =
            serde_json::from_slice(&fs::read(home.data().join("day/notifications.json")).unwrap())
                .unwrap();
        assert!(notices["items"].is_array() && notices["popups"].is_array());
    }
    if source == "notify" {
        assert!(events
            .iter()
            .any(|e| e["event"] == "day.source.error" && e["source_kind"] == "notify"));
    }
    if source != "mail" {
        assert!(fs::read_to_string(home.data().join("jobs/inbox.jsonl"))
            .unwrap()
            .contains("Interview invitation"));
    }
    if source != "feed" {
        let feed = fs::read_to_string(home.data().join("work/feed/events.jsonl")).unwrap();
        assert!(
            feed.lines().any(|line| {
                let row: Value = serde_json::from_str(line).unwrap();
                row["id"] == "slack:D2:1796288400.000001" && row["personal_by"] == "rule:personal"
            }),
            "{feed}"
        );
    }
    if source != "evidence" {
        assert!(fs::read_to_string(home.data().join("work/evidence.jsonl"))
            .unwrap()
            .contains("Fresh change"));
    }
    if source == "feed" {
        assert!(saved_meetings(&home).is_empty());
    } else if source != "calendar" {
        let results = fs::read_to_string(home.data().join("day/2026-12-03.jsonl")).unwrap();
        assert!(
            results.lines().any(|line| {
                let row: Value = serde_json::from_str(line).unwrap();
                row["kind"] == "meeting" && row["personal"] == true
            }),
            "{results}"
        );
    } else {
        assert!(!log.to_lowercase().contains("no meetings"));
        assert!(!home.data().join("day/plan-2026-12-03.json").exists());
    }
}

#[test]
fn ignored_calendar_kinds_keep_the_healthy_ics_meeting() {
    for kind in ["3", "\"\""] {
        let home = Home::new();
        home.write("settings.yaml", "timezone: Etc/UTC\n");
        home.write("work/tasks.yaml", ONE_TASK);
        let path = working_calendar_and_git(&home);
        home.write(
            "day/calendars.yaml",
            &format!("calendars:\n- {{kind: {kind}}}\n- {{kind: ics, path: ~/working.ics}}\n"),
        );
        let out = watcher_replies(&home).env("PATH", path).output().unwrap();
        assert!(
            out.status.success() && home.python_starts().is_empty(),
            "{out:?}"
        );
        let log = String::from_utf8(out.stdout).unwrap();
        assert!(!log.contains("day/calendars.yaml"), "{log}");
        let cursors: Value =
            serde_json::from_slice(&fs::read(home.data().join("day/cursors.json")).unwrap())
                .unwrap();
        assert_eq!(cursors["calendar"]["ok"], true, "{kind}: {cursors}");
        let meetings = saved_meetings(&home);
        assert_eq!(meetings.len(), 1, "{kind}: {log}");
        assert_eq!(meetings[0]["title"], "Dentist");
    }
}

#[test]
fn isolate_sample_calendar() {
    isolated_source(
        "calendar",
        "day/calendars.yaml",
        "calendars:\n- kind: sample\n",
        "day/log-2026-12-03.md",
        "Previous meeting\n",
    );
}

#[test]
fn isolate_misspelled_calendar() {
    isolated_source(
        "calendar",
        "day/calendars.yaml",
        "calendars:\n- kind: isc\n",
        "day/log-2026-12-03.md",
        "Previous meeting\n",
    );
}

#[test]
fn isolate_unreadable_mail() {
    isolated_source(
        "mail",
        "mail.yaml",
        "accounts: &accounts [*accounts]\n",
        "jobs/inbox.jsonl",
        "{\"id\":\"previous\"}\n",
    );
}

#[test]
fn isolate_unreadable_repositories() {
    isolated_source("evidence","work/sources.yaml","sources: 3\n","work/evidence.jsonl","{\"id\":\"previous\",\"at\":\"2026-12-02T09:00:00\",\"title\":\"Previous change\",\"kind\":\"commit\"}\n");
}

fn saved_meetings(home: &Home) -> Vec<Value> {
    let path = home.data().join("day/2026-12-03.jsonl");
    if !path.exists() {
        return Vec::new();
    }
    fs::read_to_string(path)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter(|row| row["kind"] == "meeting")
        .collect()
}

#[test]
fn repaired_rules_classify_the_deferred_meeting() {
    let home = Home::new();
    home.write("settings.yaml", "timezone: Etc/UTC\n");
    home.write("work/tasks.yaml", ONE_TASK);
    let path = working_calendar_and_git(&home);
    let ics = home.dir.path().join("working.ics");
    fs::write(
        &ics,
        fs::read_to_string(&ics)
            .unwrap()
            .replace("Dentist", "Planning"),
    )
    .unwrap();
    let pull = || {
        let out = watcher_replies(&home).env("PATH", &path).output().unwrap();
        assert!(
            out.status.success() && home.python_starts().is_empty(),
            "{out:?}"
        );
        String::from_utf8(out.stdout).unwrap()
    };
    let previous = serde_json::json!({"at": "2026-12-02T09:00:00", "ok": true});
    home.write(
        "day/cursors.json",
        &serde_json::json!({"calendar": previous}).to_string(),
    );
    home.write("work/feed-rules.yaml", "rules: [\n");
    let log = pull();
    assert!(log.contains("work/feed-rules.yaml"), "{log}");
    assert!(saved_meetings(&home).is_empty());
    let cursors: Value =
        serde_json::from_slice(&fs::read(home.data().join("day/cursors.json")).unwrap()).unwrap();
    assert_eq!(cursors["calendar"], previous);

    home.write(
        "work/feed-rules.yaml",
        "rules:\n- {name: personal, when: {text: [dentist]}, personal: true}\n",
    );
    let log = pull();
    let meetings = saved_meetings(&home);
    assert_eq!(meetings.len(), 1, "{log}");
    assert_eq!(meetings[0]["title"], "Planning");
    assert!(meetings[0].get("personal").is_none(), "{meetings:?}");
}

#[test]
fn damaged_rules_keep_one_calendar_read_and_one_plan_notice() {
    if std::env::var_os("CAPTURE_PLAN_NOTICE").is_some() {
        let calls = std::cell::Cell::new(0);
        let code = careerbrew_cli::steps::rust28a::watch_turn_with_notifier(&|args| {
            if args.last()?.contains("Today's plan is ready") {
                calls.set(calls.get() + 1);
            }
            Some(())
        });
        assert_eq!(code, 0);
        assert_eq!(calls.get(), 1);
        println!("plan notice checked");
        return;
    }
    for rules in ["rules: [{}]\n", "rules: [\n"] {
        let home = Home::new();
        home.write("settings.yaml", "timezone: Etc/UTC\n");
        home.write("work/tasks.yaml", ONE_TASK);
        home.write("work/feed-rules.yaml", rules);
        home.write(
            "day/calendars.yaml",
            "calendars:\n- {kind: ics, url: 'env:SYNTHETIC_ICS'}\n",
        );
        let previous = serde_json::json!({"at": "2026-12-02T09:00:00", "ok": true});
        home.write(
            "day/cursors.json",
            &serde_json::json!({"calendar": previous}).to_string(),
        );
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/team.ics", listener.local_addr().unwrap());
        let (send, reads) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let body = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:s\r\nSUMMARY:Planning\r\nDTSTART:20261203T110000Z\r\nDTEND:20261203T113000Z\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
            for mut stream in listener.incoming().flatten() {
                let _ = stream.read(&mut [0; 4096]);
                send.send(()).unwrap();
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
        });
        let out = home
            .command_at(
                &std::env::current_exe().unwrap(),
                &[
                    "--exact",
                    std::thread::current().name().unwrap(),
                    "--nocapture",
                ],
            )
            .env("CAPTURE_PLAN_NOTICE", "1")
            .env("SYNTHETIC_ICS", url)
            .env("CAREERBREW_NOW", "2026-12-03T09:30:00+00:00")
            .env("TZ", "UTC")
            .env("CAREERBREW_NOTIFY", "on")
            .output()
            .unwrap();
        assert!(
            out.status.success() && home.python_starts().is_empty(),
            "{out:?}"
        );
        assert!(
            String::from_utf8_lossy(&out.stdout).contains("plan notice checked"),
            "{out:?}"
        );
        assert_eq!(reads.try_iter().count(), 1, "{rules}");
        let plan: Value = serde_json::from_slice(
            &fs::read(home.data().join("day/plan-2026-12-03.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(plan["meetings"].as_array().unwrap().len(), 1, "{plan}");
        assert_eq!(home.state()["last_plan_day"], "2026-12-03");
        let cursors: Value =
            serde_json::from_slice(&fs::read(home.data().join("day/cursors.json")).unwrap())
                .unwrap();
        assert_eq!(cursors["calendar"], previous);
    }
}

#[test]
fn repaired_inputs_rebuild_the_inbox_without_another_result() {
    for (file, repaired, broken_notices) in [
        ("work/feed-rules.yaml", "rules: []\n", false),
        ("work/sources.yaml", "sources: []\n", false),
        ("work/feed-rules.yaml", "rules: []\n", true),
    ] {
        let home = Home::new();
        home.write("work/tasks.yaml", ONE_TASK);
        let result = record()["work_turns"]["shipped"]["inputs"][1]["text"]
            .as_str()
            .unwrap()
            .lines()
            .next()
            .unwrap()
            .to_owned()
            + "\n";
        home.write("day/2026-12-03.jsonl", &result);
        home.write(file, "[\n");
        if broken_notices {
            home.write("day/notifications.json", "{");
        }
        let log = home.data().join("day/log-2026-12-03.md");
        let inbox = home.data().join("day/inbox.json");
        home.turn();
        assert!(
            !log.exists() && !inbox.exists(),
            "{file}, broken notices: {broken_notices}"
        );

        home.write(file, repaired);
        if broken_notices {
            home.write("day/notifications.json", r#"{"items":[],"popups":[]}"#);
        }
        home.turn();
        assert!(home.python_starts().is_empty(), "{file}");
        assert_eq!(
            fs::read_to_string(home.data().join("day/2026-12-03.jsonl")).unwrap(),
            result
        );
        assert!(log.exists(), "{file}");
        let saved: Value = serde_json::from_slice(&fs::read(inbox).unwrap()).unwrap();
        assert!(
            saved["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|item| item["kind"] == "task-done" && item["status"] == "open"),
            "{file}: {saved}"
        );
    }
}

#[test]
fn standup_waits_for_the_source_list_before_reporting_a_missed_meeting() {
    // Each watcher installs signal handlers. Capture its notices in a child.
    if let Ok(expected) = std::env::var("EXPECTED_STANDUP_NOTICES") {
        let calls = std::cell::Cell::new(0);
        let code = careerbrew_cli::steps::rust28a::watch_turn_with_notifier(&|args| {
            if args.last()?.contains("Standup page") {
                calls.set(calls.get() + 1);
            }
            Some(())
        });
        assert_eq!(code, 0);
        assert_eq!(calls.get().to_string(), expected);
        println!("standup notices checked");
        return;
    }
    let home = Home::new();
    home.write(
        "settings.yaml",
        "standup_prep_minutes: 30\ntimezone: Etc/UTC\n",
    );
    home.write(
        "day/calendars.yaml",
        "calendars:\n- {kind: ics, path: ~/team.ics}\n",
    );
    fs::write(home.dir.path().join("team.ics"),
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:s\r\nSUMMARY:Team standup\r\nDTSTART:20261203T100000Z\r\nDTEND:20261203T101500Z\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n").unwrap();
    let pass = |expected: &str| {
        let out = home
            .command_at(
                &std::env::current_exe().unwrap(),
                &[
                    "--exact",
                    std::thread::current().name().unwrap(),
                    "--nocapture",
                ],
            )
            .env("CAREERBREW_NOW", "2026-12-03T11:02:00+00:00")
            .env("TZ", "UTC")
            .env("CAREERBREW_NOTIFY", "on")
            .env("EXPECTED_STANDUP_NOTICES", expected)
            .output()
            .unwrap();
        assert!(
            out.status.success() && home.python_starts().is_empty(),
            "{out:?}"
        );
        assert!(
            String::from_utf8_lossy(&out.stdout).contains("standup notices checked"),
            "{out:?}"
        );
    };
    home.write("work/sources.yaml", "sources: 3\n");
    pass("0");
    let state = home.state();
    for key in ["standup_day", "standup_page", "standup_reason"] {
        assert!(state.get(key).is_none(), "{state}");
    }
    home.write("work/sources.yaml", "sources: []\n");
    pass("1");
    assert_eq!(home.state()["standup_page"], "missed");
}

#[test]
fn isolate_damaged_rules() {
    isolated_source(
        "feed",
        "work/feed-rules.yaml",
        "rules: [\n",
        "work/feed/originals.jsonl",
        "{\"id\":\"previous\",\"at\":\"2026-12-02T09:00:00Z\"}\n",
    );
}

#[test]
fn isolate_bad_source_rows() {
    for row in ["3", "text", "null"] {
        isolated_source("evidence","work/sources.yaml",&format!("sources: [{row}]\n"),"work/evidence.jsonl","{\"id\":\"previous\",\"at\":\"2026-12-02T09:00:00\",\"title\":\"Previous change\",\"kind\":\"commit\"}\n");
    }
}

#[test]
fn isolate_graph_api_beside_local_calendar() {
    isolated_source("calendar","day/calendars.yaml","calendars:\n- {kind: ics, path: ~/working.ics}\n- {kind: graph, token: 'env:CB_SYNTH_ITEM', api: 3}\n","day/log-2026-12-03.md","Previous meeting\n");
}

#[test]
fn mail_reaches_back_over_two_skipped_outlook_pulls() {
    let home = Home::new();
    home.write("settings.yaml", "timezone: Etc/UTC\n");
    home.write("work/tasks.yaml", ONE_TASK);
    home.write("mail.yaml", TEST_MAIL);
    home.write("work/connectors.yaml", "connectors: [\n");
    // Force the full 14-day window regardless of the runner's wall clock.
    let old = "2001-01-01T00:00:00";
    home.write(
        "day/cursors.json",
        &serde_json::json!({"mail":{"last_good":old}}).to_string(),
    );
    let graph = home.dir.path().join("replies/graph.microsoft.com");
    for turn in 1..=3 {
        let mut cmd = watcher_replies(&home);
        let inbox = graph.join("v1.0_me_mailFolders_inbox_messages.json");
        let message = fs::read_to_string(&inbox).unwrap();
        fs::write(
            &inbox,
            message
                .replace("new-mail", &format!("mail-{turn}"))
                .replace("invitation", &format!("invitation {turn}")),
        )
        .unwrap();
        if turn == 3 {
            home.write("work/connectors.yaml", "connectors:\n- {kind: outlook, api: 'https://graph.microsoft.com/beta', token: 'env:CB_SECOND_MAIL'}\n");
            cmd.env("CB_SECOND_MAIL", "synthetic");
            fs::write(
                graph.join("beta_me.json"),
                r#"{"mail":"sample@example.com"}"#,
            )
            .unwrap();
            fs::write(graph.join("beta_me_messages.json"), r#"{"value":[]}"#).unwrap();
            fs::write(graph.join("beta_me_calendarView.json"), r#"{"value":[]}"#).unwrap();
            fs::write(
                graph.join("beta_me_mailFolders_inbox_messages@ge%202026-11-19.json"),
                message
                    .replace("new-mail", "missed-mail")
                    .replace("invitation", "during outage")
                    .replace("2026-12-03", "2026-12-01"),
            )
            .unwrap();
        }
        let out = cmd.output().unwrap();
        assert!(
            out.status.success() && home.python_starts().is_empty(),
            "{out:?}"
        );
        let saved = fs::read_to_string(home.data().join("jobs/inbox.jsonl")).unwrap();
        assert!(saved.contains(&format!("invitation {turn}")), "{saved}");
        let mut cursor: Value =
            serde_json::from_slice(&fs::read(home.data().join("day/cursors.json")).unwrap())
                .unwrap();
        if turn < 3 {
            assert_eq!(cursor["mail"]["last_good"], old);
            cursor["mail"].as_object_mut().unwrap().remove("at");
            home.write("day/cursors.json", &cursor.to_string());
        } else {
            assert!(saved.contains("during outage"), "{saved}");
            assert_ne!(cursor["mail"]["last_good"], old);
            assert_eq!(cursor["mail"]["ok"], true);
        }
    }
}

#[test]
fn damaged_mail_warns_once_over_three_due_pulls() {
    let home = Home::new();
    home.write("work/tasks.yaml", ONE_TASK);
    home.write("mail.yaml", "accounts: [\n");
    let mut watcher = Watcher(
        home.command(&["__day-watch", "--interval=1", "--turns=3"])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    for n in 1..=2 {
        until("mail poll", || home.cycles() >= n);
        fs::remove_file(home.data().join("day/cursors.json")).unwrap();
    }
    until("three pulls", || watcher.0.try_wait().unwrap().is_some());
    let log = std::io::read_to_string(watcher.0.stdout.take().unwrap()).unwrap();
    assert_eq!(
        home.events()
            .iter()
            .filter(|e| e["event"] == "day.source.error" && e["source_kind"] == "mail")
            .count(),
        3,
        "{log}"
    );
    assert_eq!(log.matches("mail.yaml").count(), 1, "{log}");
    assert!(home.python_starts().is_empty());
}

#[test]
fn unsupported_mail_transport_is_not_file_damage() {
    let home = Home::new();
    home.write("work/tasks.yaml", ONE_TASK);
    home.write("mail.yaml", TEST_MAIL);
    let out = home
        .command(&["__day-watch", "--interval=1", "--turns=1"])
        .env("https_proxy", "http://127.0.0.1:bad")
        .output()
        .unwrap();
    assert!(out.status.success());
    assert!(!String::from_utf8(out.stdout).unwrap().contains("mail.yaml"));
    assert_eq!(home.python_starts().len(), 1);
}

#[test]
fn partial_feed_keeps_the_position_of_each_slack_reader() {
    for missing_first in [true, false] {
        let home = Home::new();
        home.write("work/tasks.yaml", ONE_TASK);
        let broken = "- {kind: slack, token: 'env:CB_NO_SUCH_TOKEN'}";
        let (first, second) = if missing_first {
            ("  3", broken)
        } else {
            (broken, "  3")
        };
        home.write("work/sources.yaml", &format!("sources:\n{first}\n"));
        home.write("work/connectors.yaml", &format!("connectors:\n{second}\n"));
        let file = "work/feed/source-errors.json";
        let (held, current, place) = if missing_first {
            ("user/slack", "user/slack#2", 1)
        } else {
            ("user/slack#2", "user/slack", 2)
        };
        let old = serde_json::json!({"origin":"user","kind":"slack","place":place,"of":2,"since":"2026-12-02T09:00:00Z","error":"TimeoutError","fix":"careerbrew connect slack"});
        home.write(file, &serde_json::json!({(held):old}).to_string());
        let out = watcher_replies(&home).output().unwrap();
        assert!(
            out.status.success() && home.python_starts().is_empty(),
            "{out:?}"
        );
        let saved: Value =
            serde_json::from_slice(&fs::read(home.data().join(file)).unwrap()).unwrap();
        assert_eq!(saved[held], old);
        assert_eq!(saved[current]["place"], 3 - place, "{saved}");
        assert_eq!(saved[current]["of"], 2);
        assert!(saved[current]["error"].is_string());
    }
}

#[test]
fn a_partial_feed_pull_keeps_unseen_errors_until_a_full_pull() {
    let home = Home::new();
    home.write("work/tasks.yaml", ONE_TASK);
    home.write("work/sources.yaml", &format!("sources:\n{CHAT}"));
    home.write("work/connectors.yaml", "connectors: 3\n");
    let file = "work/feed/source-errors.json";
    let old = serde_json::json!({"origin":"user","kind":"pagerduty","place":1,"of":1,"since":"2026-12-02T09:00:00Z","error":"TimeoutError","fix":"careerbrew connect pagerduty"});
    home.write(file, &serde_json::json!({"user/pagerduty":old}).to_string());
    let saved =
        || serde_json::from_slice::<Value>(&fs::read(home.data().join(file)).unwrap()).unwrap();
    for partial in [true, false] {
        if !partial {
            home.write("work/connectors.yaml", &format!("connectors:\n{ALERT}"));
            fs::remove_file(home.data().join("day/cursors.json")).unwrap();
        }
        let out = watcher_replies(&home).output().unwrap();
        assert!(
            out.status.success() && home.python_starts().is_empty(),
            "{out:?}"
        );
        assert!(
            fs::read_to_string(home.data().join("work/feed/events.jsonl"))
                .unwrap()
                .contains("slack:D2:1796288400.000001")
        );
        if partial {
            assert_eq!(saved()["user/pagerduty"], old);
        } else {
            assert_eq!(saved(), serde_json::json!({}));
        }
    }
}

fn working_calendar_and_git(home: &Home) -> String {
    home.write(
        "day/calendars.yaml",
        "calendars:\n- {kind: ics, path: ~/working.ics}\n",
    );
    fs::write(home.dir.path().join("working.ics"), "BEGIN:VCALENDAR\nVERSION:2.0\nBEGIN:VEVENT\nUID:sample\nSUMMARY:Dentist\nDTSTART:20261203T010000Z\nDTEND:20261203T013000Z\nEND:VEVENT\nEND:VCALENDAR\n").unwrap();
    home.write(
        "work/sources.yaml",
        &format!(
            "sources:\n- kind: git\n  path: {}\n",
            home.dir.path().join("healthy").display()
        ),
    );
    home.fake_tool(
        "git",
        r#"head=1111111111111111111111111111111111111111
case "$3" in
rev-parse) echo "$head" ;;
log) printf '%s\037%s\037sample@example.com\037Fresh change\n' "$head" "$CAREERBREW_NOW" ;;
esac"#,
    )
}

#[test]
fn bad_outlook_keeps_direct_calendar_and_git() {
    for fields in ["api: 3, token: 'env:CB_SYNTH_ITEM'", "token: 3"] {
        let home = Home::new();
        home.write("work/tasks.yaml", ONE_TASK);
        home.write(
            "work/connectors.yaml",
            &format!("connectors:\n- {{kind: outlook, {fields}}}\n"),
        );
        // The 01:00 UTC event falls on the previous day in the default test zone.
        home.write("settings.yaml", "timezone: Etc/UTC\n");
        let path = working_calendar_and_git(&home);
        let out = watcher_replies(&home).env("PATH", path).output().unwrap();
        assert!(
            out.status.success() && home.python_starts().is_empty(),
            "{out:?}"
        );
        let log = String::from_utf8(out.stdout).unwrap();
        assert_eq!(log.matches("invalid Outlook connector").count(), 1, "{log}");
        assert!(fs::read_to_string(home.data().join("work/evidence.jsonl"))
            .unwrap()
            .contains("Fresh change"));
        let results = fs::read_to_string(home.data().join("day/2026-12-03.jsonl")).unwrap();
        assert!(
            results.lines().any(|line| {
                let row: Value = serde_json::from_str(line).unwrap();
                row["kind"] == "meeting"
                    && row["title"] == "Dentist"
                    && row["source"] == "calendar"
                    && row["id"]
                        .as_str()
                        .is_some_and(|id| id.starts_with("meeting:2026-12-03T01:00:00"))
            }),
            "{fields}: {results}"
        );
    }
}

#[test]
fn broken_local_calendar_names_the_component_once() {
    let home = Home::new();
    home.write("work/tasks.yaml", ONE_TASK);
    home.write(
        "day/calendars.yaml",
        "calendars:\n- {kind: ics, path: ~/synthetic.ics}\n",
    );
    fs::write(
        home.dir.path().join("synthetic.ics"),
        "BEGIN:VCALENDAR\nBEGIN:VEVENT\nSUMMARY:synthetic\nEND:VCALENDAR\n",
    )
    .unwrap();
    let out = home
        .command(&["__day-watch", "--interval=1", "--turns=2"])
        .output()
        .unwrap();
    assert!(
        out.status.success() && home.python_starts().is_empty(),
        "{out:?}"
    );
    let log = String::from_utf8(out.stdout).unwrap();
    assert_eq!(
        log.matches("line 2: invalid calendar component at key BEGIN")
            .count(),
        1,
        "{log}"
    );
    assert!(
        !log.contains("restore") && !log.contains("synthetic"),
        "{log}"
    );
}

#[test]
fn only_damaged_rules_still_complete_a_native_turn() {
    let home = Home::new();
    home.write("work/feed-rules.yaml", "rules: [\n");
    let out = watcher_replies(&home).output().unwrap();
    assert!(
        out.status.success() && home.python_starts().is_empty(),
        "{out:?}"
    );
    assert_eq!(home.cycles(), 1);
    assert!(String::from_utf8(out.stdout)
        .unwrap()
        .contains("work/feed-rules.yaml"));
}

#[test]
fn isolate_notification_setting() {
    isolated_source(
        "notify",
        "settings.yaml",
        "timezone: Etc/UTC\nnotify_events: true\nnotify_backend: []\n",
        "day/notifications.json",
        "{\"items\": [], \"popups\": []}\n",
    );
}

#[test]
fn a_bad_source_field_does_not_block_the_next_command() {
    for (field, kind) in [
        ("kind: git, path: ., authors: {3: private}", "git"),
        ("kind: git, path: ., authors: [{3: private}]", "git"),
        ("kind: git, path: [], authors: []", "git"),
        ("kind: gh, limit: []", "gh"),
        ("kind: gh, host: [private]", "gh"),
    ] {
        let home = Home::new();
        home.write("work/tasks.yaml", ONE_TASK);
        home.write(
            "work/sources.yaml",
            &format!("sources:\n- {{{field}}}\n- {{kind: gh, author: next}}\n"),
        );
        let path = home.fake_tool(
            "gh",
            r#"
printf '%s %s\n' "$4" "$6" >> "$HOME/calls"
[ "$4" = next ] || exit 1
echo '[{"number":7,"title":"Healthy change","url":"https://example.org/p/7","createdAt":"2026-12-03T07:00:00Z","repository":{"nameWithOwner":"sample/repo"}}]'"#,
        );
        let out = home
            .command(&["__day-watch", "--interval=1", "--turns=1"])
            .env("PATH", path)
            .output()
            .unwrap();
        assert!(out.status.success(), "{field}: {out:?}");
        assert!(home.python_starts().is_empty(), "{field}");
        let calls = fs::read_to_string(home.dir.path().join("calls")).unwrap();
        let expected = if field.contains("limit") {
            "@me []\nnext 200\n"
        } else {
            "next 200\n"
        };
        assert_eq!(calls, expected, "{field}");
        let evidence = fs::read_to_string(home.data().join("work/evidence.jsonl")).unwrap();
        assert!(evidence.contains("Healthy change"), "{field}: {evidence}");
        let events = home.events();
        assert!(
            events
                .iter()
                .any(|row| row["event"] == "work.collect.error" && row["source_kind"] == kind),
            "{field}: {events:?}"
        );
        assert!(
            events
                .iter()
                .any(|row| row["event"] == "work.collect" && row["errors"] == 1),
            "{field}: {events:?}"
        );
        assert!(home.data().join("day/plan-2026-12-03.json").exists());
    }
}

/// A `gh` source runs once in a turn, alone or beside a connector, and an
/// answer that is no JSON counts as one failed source.
#[test]
fn a_work_turn_runs_gh_once_and_counts_an_answer_that_is_no_json() {
    for beside in [false, true] {
        let home = Home::new();
        home.write("work/tasks.yaml", ONE_TASK);
        home.write(
            "work/sources.yaml",
            "sources:\n- kind: gh\n  author: synthetic\n",
        );
        let replies = home.dir.path().join("replies");
        fs::create_dir_all(replies.join("api.github.com")).unwrap();
        fs::write(
            replies.join("api.github.com/search_issues.json"),
            "{\"items\": []}",
        )
        .unwrap();
        if beside {
            home.write(
                "work/connectors.yaml",
                "connectors:\n- kind: github\n  user: sample\n  token: env:CB_SYNTH_ITEM\n",
            );
        }
        let path = home.fake_tool("gh", "echo run >> \"$HOME/gh.log\"\necho 'sample text'");
        let out = home
            .command(&["__day-watch", "--interval=1", "--turns=1"])
            .env("PATH", path)
            .env("CB_SYNTH_ITEM", "sample")
            .env("CAREERBREW_HTTP_FIXTURES", &replies)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        assert_eq!(home.python_starts(), Vec::<String>::new(), "{beside}");
        assert_eq!(home.cycles(), 1, "{beside}");
        let ran = fs::read_to_string(home.dir.path().join("gh.log")).unwrap();
        assert_eq!(ran.lines().count(), 1, "{beside}");
        let events: Vec<Value> = fs::read_to_string(home.data().join("logs/events.jsonl"))
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        let collected = events
            .iter()
            .find(|event| event["event"] == "work.collect")
            .unwrap();
        assert_eq!(collected["errors"], 1, "{beside}: {events:?}");
    }
}

/// With pop-ups on, a turn starts the presenter, and it runs the notifier.
#[test]
fn a_work_turn_delivers_a_pop_up() {
    let home = Home::new();
    home.write("work/tasks.yaml", ONE_TASK);
    home.write("settings.yaml", "notify_events: true\n");
    home.write(
        "work/feed/events.jsonl",
        "{\"actor\": \"other\", \"at\": \"2026-12-03T08:30:00Z\", \"id\": \"acme:1\", \"kind\": \"dm\", \"origin\": \"user\", \"rule\": \"asked-me\", \"source\": \"acme\", \"title\": \"Sample ask\", \"to_me\": true, \"triage\": \"act\"}\n",
    );
    let path = home.fake_tool(
        "alerter",
        "echo \"$*\" > \"$HOME/alerter.txt\"\necho @CLOSED",
    );
    // Python skips a non-executable and accepts relative search entries.
    let shadow = home.dir.path().join("shadow");
    fs::create_dir(&shadow).unwrap();
    fs::write(shadow.join("alerter"), "not executable").unwrap();
    let out = home
        .command(&["__day-watch", "--interval=1", "--turns=1"])
        .current_dir(home.dir.path())
        .env("PATH", format!("shadow:{path}"))
        .env("CAREERBREW_NOTIFY", "on")
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(home.python_starts(), Vec::<String>::new());
    let shown = home.dir.path().join("alerter.txt");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while fs::read_to_string(&shown).unwrap_or_default().is_empty() {
        assert!(std::time::Instant::now() < deadline, "no pop-up");
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// A state with no read permission is whole: `on` reports the permission, as
/// Python does, and keeps the file.
#[test]
fn on_names_the_permission_for_a_state_it_cannot_open() {
    let home = Home::new();
    let path = home.data().join("day/watch.json");
    let before = fs::read(&path).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
    let out = home.run(&["day", "watch", "on"]);
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    let said = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    assert!(said.contains("[Errno 13] Permission denied"), "{said}");
    assert!(!said.contains("delete"), "{said}");
    assert_eq!(fs::read(&path).unwrap(), before);
}

/// A turn that has started never retries a command or loses the plan to a
/// repository's cache. The trace records actual calls, not just output order.
#[test]
fn a_turn_keeps_source_order_and_plans_after_git_cache_errors() {
    use careerbrew_vault::canon::Canon;
    const HEAD: &str = "1111111111111111111111111111111111111111";
    let today = record()["now"].as_str().unwrap()[..10].to_owned();
    for fault in ["read", "value", "write", "git-only", "command"] {
        let home = Home::new();
        home.write("work/tasks.yaml", ONE_TASK);
        home.write("work/evidence.jsonl", "");
        let repo = home.dir.path().join("repo");
        fs::create_dir_all(repo.join(".git")).unwrap();
        fs::write(repo.join(".git/HEAD"), HEAD).unwrap();
        let git = format!("- kind: git\n  path: {}\n", repo.display());
        let key = careerbrew_vault::helpers::digest(&[
            Canon::Str("git-evidence".into()),
            Canon::Str(repo.to_str().unwrap().into()),
            Canon::Str(HEAD.into()),
            Canon::List(Vec::new()),
        ])
        .unwrap();
        let cache = format!("cache/{key}.json");
        if fault == "git-only" {
            home.write("work/sources.yaml", &format!("sources:\n{git}"));
        } else {
            home.write("work/sources.yaml", "sources: []\n");
            home.write("plugins.lock.json", r#"{"plugins":{"demo":{"name":"demo","origin":"plugin:demo","exec_allowed":true,"tree_sha256":"0"}}}"#);
            home.write(
                "plugins/demo/careerbrew-plugin.yaml",
                "name: demo\nversion: '1'\nprovides:\n  evidence_sources: evidence.yaml\n",
            );
            home.write(
                "plugins/demo/collect.sh",
                "echo \"$1\" >> \"$HOME/trace\"\n",
            );
            if fault == "command" {
                home.write(
                    "plugins/demo/collect.sh",
                    "echo \"$1\" >> \"$HOME/trace\"\n[ \"$1\" != before ]\n",
                );
            }
            let broken = if fault == "read" {
                "- name: missing-kind\n"
            } else {
                ""
            };
            home.write("plugins/demo/evidence.yaml", &format!(
                "sources:\n- kind: command\n  run: /bin/sh collect.sh before\n{git}{broken}- kind: command\n  run: /bin/sh collect.sh after\n"));
        }
        let path = home.fake_tool(
            "git",
            &format!("case \"$*\" in *rev-parse*) echo git >> \"$HOME/trace\"; echo {HEAD};; esac"),
        );
        let folder = home.data().join("cache");
        match fault {
            "read" => {
                home.write(&cache, r#"{"value":[]}"#);
                fs::set_permissions(home.data().join(&cache), fs::Permissions::from_mode(0o000))
                    .unwrap();
            }
            "command" => home.write(&cache, r#"{"value":[]}"#),
            "value" => home.write(&cache, r#"{"value":5}"#),
            _ => {
                fs::create_dir_all(&folder).unwrap();
                fs::set_permissions(&folder, fs::Permissions::from_mode(0o500)).unwrap();
            }
        }
        let out = home
            .command(&["__day-watch", "--interval=1", "--turns=1"])
            .env("PATH", path)
            .output()
            .unwrap();
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o700)).unwrap();
        assert!(out.status.success(), "{fault}: {out:?}");
        assert!(home.python_starts().is_empty(), "{fault}");
        assert!(
            home.data().join(format!("day/plan-{today}.json")).is_file(),
            "{fault}: {out:?}"
        );
        let trace = fs::read_to_string(home.dir.path().join("trace")).unwrap();
        assert_eq!(
            trace,
            if fault == "git-only" {
                "git\n"
            } else {
                "before\ngit\nafter\n"
            },
            "{fault}"
        );
        let cursors: Value =
            serde_json::from_slice(&fs::read(home.data().join("day/cursors.json")).unwrap())
                .unwrap();
        let events = home.events();
        match fault {
            "read" => assert_eq!(cursors["evidence"]["error"], "KeyError"),
            "value" => assert_eq!(cursors["evidence"]["error"], "TypeError"),
            _ => assert!(
                events
                    .iter()
                    .any(|row| row["event"] == "work.collect" && row["errors"] == 1),
                "{events:?}"
            ),
        }
        let kind = if fault == "command" { "command" } else { "git" };
        assert!(
            events
                .iter()
                .any(|row| row["event"] == "work.collect.error" && row["source_kind"] == kind),
            "{fault}: {events:?}"
        );
    }
}

#[test]
fn a_failed_git_cache_write_discards_only_the_failed_repository_commits() {
    use careerbrew_vault::canon::Canon;
    const HEAD: &str = "1111111111111111111111111111111111111111";
    let home = Home::new();
    home.write("work/tasks.yaml", ONE_TASK);
    home.write("work/evidence.jsonl", "");
    let root = home.dir.path();
    let blocked = root.join("blocked");
    let healthy = root.join("healthy");
    home.write(
        "work/sources.yaml",
        &format!(
            "sources:\n- kind: git\n  path: {}\n- kind: git\n  path: {}\n",
            blocked.display(),
            healthy.display()
        ),
    );
    let cache = |repo: &Path| {
        let key = careerbrew_vault::helpers::digest(&[
            Canon::Str("git-evidence".into()),
            Canon::Str(repo.to_str().unwrap().into()),
            Canon::Str(HEAD.into()),
            Canon::List(Vec::new()),
        ])
        .unwrap();
        home.data().join(format!("cache/{key}.json"))
    };
    // Block the first rename only after the cache lookup missed. Both logs
    // return a commit so an error counter alone cannot pass this test.
    let path = home.fake_tool(
        "git",
        &format!(
            r#"case "$3" in
rev-parse) echo {HEAD} ;;
log)
    name=$(basename "$2")
    echo "$name" >> "$HOME/logs-read"
    if [ "$name" = blocked ]; then mkdir -p "$BLOCKED_CACHE"; fi
    printf '{HEAD}\037%s\037sample@example.com\037%s\n' "$CAREERBREW_NOW" "$name"
    ;;
esac"#
        ),
    );
    let out = home
        .command(&["__day-watch", "--interval=1", "--turns=1"])
        .env("PATH", path)
        .env("BLOCKED_CACHE", cache(&blocked))
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert!(home.python_starts().is_empty());
    assert_eq!(
        fs::read_to_string(root.join("logs-read")).unwrap(),
        "blocked\nhealthy\n"
    );
    assert!(cache(&blocked).is_dir());
    assert!(cache(&healthy).is_file());
    let rows = fs::read_to_string(home.data().join("work/evidence.jsonl")).unwrap();
    let row: Value = serde_json::from_str(&rows).unwrap();
    assert_eq!(row["repo"], "healthy");
    let events = home.events();
    assert!(
        events
            .iter()
            .any(|row| row["event"] == "work.collect" && row["errors"] == 1 && row["new"] == 1),
        "{events:?}"
    );
    let today = record()["now"].as_str().unwrap()[..10].to_owned();
    assert!(home.data().join(format!("day/plan-{today}.json")).is_file());
}

/// Only the configured head's cache affects collection. A failed evidence
/// source leaves the cache intact and the other steps still run.
#[test]
fn a_turn_reads_only_the_configured_git_cache() {
    use careerbrew_vault::canon::Canon;
    const HEAD: &str = "1111111111111111111111111111111111111111";
    let text = |value: &str| Canon::Str(value.to_owned());
    // `entry` is the content of the source's own cache file, under the key the
    // run computes. `Some(None)` puts invalid JSON under another name.
    let turn = |entry: Option<Option<&str>>| {
        let home = Home::new();
        let source = home.dir.path().join("repo");
        fs::create_dir_all(source.join(".git")).unwrap();
        fs::write(source.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
        let packed = format!("{HEAD} refs/heads/main\n");
        fs::write(source.join(".git/packed-refs"), packed).unwrap();
        home.write(
            "work/sources.yaml",
            &format!(
                "sources:\n- kind: git\n  path: {}\n  authors: [sample@example.com]\n",
                source.display()
            ),
        );
        home.write("work/evidence.jsonl", "");
        let key = careerbrew_vault::helpers::digest(&[
            text("git-evidence"),
            text(source.to_str().unwrap()),
            text(HEAD),
            Canon::List(vec![text("sample@example.com")]),
        ])
        .unwrap();
        let name = match entry {
            Some(None) => "cache/damaged.json".to_owned(),
            _ => format!("cache/{key}.json"),
        };
        let content = entry.map(|body| body.unwrap_or("{\"at\": 1, \"value\": ["));
        if let Some(content) = content {
            home.write(&name, content);
        }
        let script = format!(
            "echo \"$*\" >> \"$HOME/git.log\"\ncase \"$*\" in *rev-parse*) echo {HEAD};; esac"
        );
        let path = home.fake_tool("git", &script);
        let out = home
            .command(&["__day-watch", "--interval=1", "--turns=1"])
            .env("PATH", path)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        if let Some(content) = content {
            assert_eq!(
                fs::read_to_string(home.data().join(&name)).unwrap(),
                content
            );
        }
        let git = fs::read_to_string(home.dir.path().join("git.log")).unwrap_or_default();
        assert!(home.python_starts().is_empty());
        assert!(home.data().join("day/inbox.json").exists());
        let cursors: serde_json::Value = serde_json::from_str(
            &fs::read_to_string(home.data().join("day/cursors.json")).unwrap(),
        )
        .unwrap();
        let cursor = &cursors["evidence"];
        let error = cursor["error"].as_str().map(str::to_owned);
        assert_eq!(cursor["ok"], error.is_none());
        (git.lines().count(), error)
    };
    assert_eq!(turn(None), (2, None));
    assert_eq!(turn(Some(None)), (2, None));
    // Empty iterables hold no rows. The collector catches JSONDecodeError
    // and KeyError per repository.
    for body in [
        r#"{"value":{}}"#,
        r#"{"value":""}"#,
        "{",
        r#"{"at":1}"#,
        r#"{"value":[{}]}"#,
    ] {
        assert_eq!(turn(Some(Some(body))), (1, None), "{body}");
    }
    for body in [
        "[]",
        r#"{"value":5}"#,
        r#"{"value":{"a":1}}"#,
        r#"{"value":[5]}"#,
    ] {
        assert_eq!(
            turn(Some(Some(body))),
            (1, Some("TypeError".into())),
            "{body}"
        );
    }
    assert_eq!(
        turn(Some(Some(r#"{"value":[{"title":1}]}"#))),
        (1, Some("AttributeError".into()))
    );
}

/// #2040: a turn records a failed inbox or day log write with Python's error
/// class and goes on, as `_rebuild` does. The next turn adds nothing again.
#[test]
fn a_failed_inbox_or_day_log_write_does_not_end_the_turn() {
    let today = record()["now"].as_str().unwrap()[..10].to_owned();
    for (fault, step, class) in [
        ("lock", "inbox", "permissionerror"),
        ("replace", "inbox", "oserror"),
        ("log", "log", "isadirectoryerror"),
    ] {
        let home = Home::new();
        home.write("work/tasks.yaml", ONE_TASK);
        let note = home
            .command(&["work", "note", "synthetic note", "--tags", "delivery"])
            .output()
            .unwrap();
        assert!(note.status.success(), "{note:?}");
        let data = home.data();
        let lock = data.join("day/inbox.lock");
        let log = data.join(format!("day/log-{today}.md"));
        // A dismissed question of 2 MB stays in the inbox, so only that file
        // passes the size limit. A rebuild drops the open one.
        let filler = "x".repeat(2_000_000);
        let stored = format!(
            "{{\"items\": [{{\"id\": \"q-synthetic\", \"type\": \"question\", \"kind\": \
             \"impact\", \"status\": \"open\", \"text\": \"synthetic?\", \"data\": {{}}}}, \
             {{\"id\": \"q-closed\", \"type\": \"question\", \"kind\": \"impact\", \
             \"status\": \"dismissed\", \"text\": \"closed?\", \"data\": \
             {{\"filler\": \"{filler}\"}}}}]}}"
        );
        match fault {
            // Every check reads past a lock that the write cannot open.
            "lock" => {
                home.write("day/inbox.lock", "");
                fs::set_permissions(&lock, fs::Permissions::from_mode(0o000)).unwrap();
            }
            "replace" => home.write("day/inbox.json", &stored),
            _ => fs::create_dir_all(&log).unwrap(),
        }
        let turn = |limited: bool| {
            let args = ["__day-watch", "--interval=1", "--turns=1"];
            // A write past the file size limit fails, and no signal ends it.
            let script = "trap '' XFSZ; ulimit -f 1024; exec \"$0\" \"$@\"";
            let mut command = if limited {
                let mut shell = vec!["-c", script, BIN];
                shell.extend(args);
                home.command_at(Path::new("/bin/sh"), &shell)
            } else {
                home.command(&args)
            };
            let before = home.events().len();
            let out = command.output().unwrap();
            assert!(out.status.success(), "{fault}: {out:?}");
            assert_eq!(home.python_starts(), Vec::<String>::new(), "{fault}");
            home.events().split_off(before)
        };
        let ids = || -> Vec<String> {
            fs::read_to_string(data.join(format!("day/{today}.jsonl")))
                .unwrap()
                .lines()
                .map(|line| serde_json::from_str::<Value>(line).unwrap()["id"].to_string())
                .collect()
        };
        let added = |events: &[Value]| {
            let cycle = events.iter().find(|row| row["event"] == "day.cycle");
            cycle.unwrap_or_else(|| panic!("{fault}: {events:?}"))["added"].clone()
        };

        let first = turn(fault == "replace");
        let at = |name: &str| first.iter().position(|row| row["event"] == name);
        let failed = at("day.source.error").unwrap_or_else(|| panic!("{fault}: {first:?}"));
        assert_eq!(first[failed]["source_kind"], step, "{first:?}");
        assert_eq!(first[failed]["error"], class, "{fault}: {first:?}");
        assert!(at("day.cycle") > Some(failed), "{fault}: {first:?}");
        assert_eq!(added(&first), 1, "{fault}");
        assert!(data.join(format!("day/plan-{today}.json")).is_file());
        let saved = ids();
        assert_eq!(saved.len(), 1, "{fault}: {saved:?}");
        if fault == "replace" {
            // The stored items stay, and the notice counts them.
            let kept = fs::read_to_string(data.join("day/inbox.json")).unwrap();
            assert_eq!(kept.len(), stored.len());
            assert_eq!(home.state()["last_inbox"], "0:1", "{fault}");
        }

        match fault {
            "lock" => fs::set_permissions(&lock, fs::Permissions::from_mode(0o600)).unwrap(),
            "log" => fs::remove_dir(&log).unwrap(),
            _ => {}
        }
        let second = turn(false);
        assert_eq!(added(&second), 0, "{fault}");
        assert_eq!(ids(), saved, "{fault}");
        assert!(
            !second.iter().any(|row| row["event"] == "day.source.error"),
            "{fault}: {second:?}"
        );
        assert!(log.is_file(), "{fault}");
    }
}

/// #2040: as `daylog.build`, a focus plan that cannot be saved drops the
/// advice and the day log is still written.
#[test]
fn a_failed_focus_plan_save_drops_the_advice_and_keeps_the_log() {
    let today = record()["now"].as_str().unwrap()[..10].to_owned();
    // `day log` and `day pm-grade` save the log on two code paths.
    for args in [["day", "log"], ["day", "pm-grade"]] {
        let home = Home::new();
        let tasks: String = (1..9)
            .map(|n| format!("- id: t{n}\n  title: Fix {n}\n  status: open\n  source: user\n"))
            .collect();
        home.write("work/tasks.yaml", &format!("tasks:\n{tasks}"));
        // `day pm-grade` needs one line to grade.
        let note = ["work", "note", "synthetic note", "--tags", "delivery"];
        let out = home.command_at(Path::new(BIN), &note).output().unwrap();
        assert!(out.status.success(), "{out:?}");
        // One block: the log passes under it, and the larger plan does not.
        let script = "trap '' XFSZ; ulimit -f 1; exec \"$0\" \"$@\"";
        let out = home
            .command_at(Path::new("/bin/sh"), &["-c", script, BIN, args[0], args[1]])
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?}: {out:?}");
        assert_eq!(home.python_starts(), Vec::<String>::new(), "{args:?}");
        let data = home.data();
        assert!(!data.join(format!("day/plan-{today}.json")).exists());
        let log = fs::read_to_string(data.join(format!("day/log-{today}.md"))).unwrap();
        assert!(!log.contains("## Focus"), "{args:?}: {log}");
    }
}

#[test]
fn each_damaged_turn_logs_once_then_retries_without_restarting() {
    check_damaged_turn(r#"{"id": "#, "cannot read the JSON record");
    check_damaged_turn(
        r#"{"id":"private","at":null}"#,
        "at must be a nonempty timestamp",
    );
}

fn check_damaged_turn(record: &str, reason: &str) {
    let home = Home::new();
    home.write("work/evidence.jsonl", record);
    let log = home.dir.path().join("retry.log");
    let message = &format!("error: work/evidence.jsonl, line 1: {reason} (fix: restore it from a backup). Nothing was changed.");
    retry_turn(&home, &log, message, || {
        fs::remove_file(home.data().join("work/evidence.jsonl")).unwrap()
    });
}

#[test]
fn a_bad_team_edit_retries_and_accepts_extra_keys_in_the_same_watcher() {
    let home = Home::new();
    home.write(
        "plugins.lock.json",
        r#"{"plugins":{"demo":{"name":"demo","version":"1","origin":"plugin:demo"}}}"#,
    );
    home.write(
        "plugins/demo/careerbrew-plugin.yaml",
        "name: demo\nversion: '1'\nteam_settings: teams.yaml\n",
    );
    let teams = "plugins/demo/teams.yaml";
    home.write(teams, "example:\n  work_start: [\n");
    let log = home.dir.path().join("retry.log");
    retry_turn(&home, &log, "error: plugins/demo/teams.yaml, line 2: invalid team_settings mapping (fix: restore the team file from a backup). Nothing was changed.", || home.write(teams, "example:\n  future_setting: 1\n"));
}

fn retry_turn(home: &Home, log: &Path, message: &str, repair: impl FnOnce()) {
    let mut cmd = home.command(&["__day-watch", "--interval=600"]);
    let watcher = Watcher(cmd.stdout(fs::File::create(log).unwrap()).spawn().unwrap());
    until("first refusal", || said(log, message) == 1);
    fn files(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
        let mut out = Vec::new();
        for entry in fs::read_dir(root).unwrap() {
            let p = entry.unwrap().path();
            if p.is_dir() {
                out.extend(files(&p));
                out.push((p, vec![]))
            } else {
                out.push((p.clone(), fs::read(p).unwrap()))
            }
        }
        out.sort();
        out
    }
    let before = files(&home.data());
    watcher.signal("-USR1");
    until("second refusal", || said(log, message) == 2);
    assert_eq!(files(&home.data()), before);
    assert_eq!(home.cycles(), 0);
    repair();
    watcher.signal("-USR1");
    until("a cycle after restore", || home.cycles() == 1);
    assert_eq!(said(log, message), 2);
    assert!(home.python_starts().is_empty());
}

// Pin a naive clock so it must resolve the zone, even on a UTC runner.
fn regular_localtime(home: &Home, cmd: &mut Command) {
    let localtime = home.dir.path().join("localtime");
    fs::write(&localtime, b"regular file").unwrap();
    cmd.env_remove("TZ")
        .env("CAREERBREW_TEST_LOCALTIME", localtime)
        .env("CAREERBREW_NOW", "2026-12-03T09:00:00");
}

const MACHINE_WARNING: &str = "careerbrew: cannot read this machine's time zone, so times use UTC; fix: careerbrew config set timezone <IANA name, for example Etc/UTC>\n";

#[test]
fn a_copied_localtime_warns_once_and_starts_in_utc() {
    let home = Home::new();
    let mut cmd = home.command(&["start", "--no-watch", "--no-web", "--no-refresh"]);
    regular_localtime(&home, &mut cmd);
    let out = cmd.output().unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.stderr, MACHINE_WARNING.as_bytes());
    assert!(String::from_utf8_lossy(&out.stdout).contains("for you:"));
    assert!(home.python_starts().is_empty());
}

#[test]
fn an_interval_with_a_saved_plan_and_a_bad_start_stops_before_collection() {
    let home = Home::new();
    home.write("settings.yaml", "work_start: 9am\nwork_end: '17:30'\n");
    home.write(
        "work/tasks.yaml",
        "tasks:\n- id: t1\n  title: Check the parser\n  status: open\n  est: 1\n  source: user\n",
    );
    let plan = r#"{"schedule":[{"task":"t1","start":"09:00","end":"10:00","reason":"scheduled"}],"meetings":[]}"#;
    let name = "day/plan-2026-12-03.json";
    home.write(name, plan);
    let before = common::data_tree(&home.data());
    for args in [
        &["__day-watch", "--interval=1", "--turns=1"][..],
        &["__day-watch-start", "--interval=1"],
        &["day", "watch", "on", "--interval", "1"],
    ] {
        let mut cmd = home.command(args);
        regular_localtime(&home, &mut cmd);
        let output = cmd.output().unwrap();
        assert_eq!(output.status.code(), Some(1), "{args:?}: {output:?}");
        assert!(output.stdout.is_empty(), "{args:?}");
        assert_eq!(String::from_utf8(output.stderr).unwrap(), format!("{MACHINE_WARNING}error: settings.yaml, line 1: work_start is not a time (fix: set work_start to a quoted time such as '09:00'). Nothing was changed.\n"));
        assert!(home.python_starts().is_empty());
        assert_eq!(common::data_tree(&home.data()), before);
    }
}

#[test]
fn a_running_interval_retries_a_bad_edit_across_reload_without_a_zone_link() {
    let home = Home::new();
    home.write("settings.yaml", "work_start: '09:00'\n");
    home.write("day/watch.json", r#"{"state":"paused"}"#);
    let log = home.dir.path().join("interval.log");
    let mut cmd = home.command(&["__day-watch", "--interval=600"]);
    regular_localtime(&home, &mut cmd);
    cmd.env("CAREERBREW_RELOAD_PRECHECK", "true");
    let watcher = Watcher(cmd.stdout(fs::File::create(&log).unwrap()).spawn().unwrap());
    until("paused loop", || said(&log, "watcher: paused") > 0);
    home.write("settings.yaml", "work_start: 900\n");
    home.write(
        "day/plan-2026-12-03.json",
        r#"{"schedule":[],"meetings":[]}"#,
    );
    home.set_state("on");
    let before = common::data_tree(&home.data());
    watcher.signal("-USR1");
    let message = "error: settings.yaml, line 1: work_start is not a time (fix: set work_start to a quoted time such as '09:00'). Nothing was changed.";
    until("damaged start", || said(&log, message) == 1);
    assert_eq!(common::data_tree(&home.data()), before);
    home.write("settings.yaml", "work_start: 9am\nwork_end: '17:30'\n");
    watcher.signal("-USR1");
    until("invalid text before reload", || said(&log, message) == 2);
    watcher.signal("-USR2");
    until("same damage after reload", || {
        reloaded(&home) && said(&log, message) == 3
    });
    assert_eq!(home.state()["pid"], watcher.0.id());
    assert_eq!(home.cycles(), 0);
    assert!(home.python_starts().is_empty());
    home.write("settings.yaml", "work_start: '9:00'\n");
    watcher.signal("-USR1");
    until("retry after repair", || {
        home.cycles() == 1 && home.state()["last_cycle"].is_object()
    });
    assert_eq!(said(&log, message), 3);
    assert!(home.python_starts().is_empty());
}

#[test]
fn interval_accepts_python_hours_at_start_and_after_edits() {
    let times = ["٠٩:٠٠", "-0:+00", "0_9:0_0"];
    for time in times {
        let home = Home::new();
        home.write("settings.yaml", &format!("work_start: '{time}'\n"));
        home.write(
            "day/plan-2026-12-03.json",
            r#"{"schedule":[],"meetings":[]}"#,
        );
        home.turn();
        assert!(home.python_starts().is_empty(), "{time}");
        assert_eq!(home.cycles(), 1, "{time}");
    }

    let home = Home::new();
    home.write("day/watch.json", r#"{"state":"paused"}"#);
    home.write(
        "day/plan-2026-12-03.json",
        r#"{"schedule":[],"meetings":[]}"#,
    );
    let log = home.dir.path().join("hours.log");
    let mut cmd = home.command(&["__day-watch", "--interval=600"]);
    let watcher = Watcher(cmd.stdout(fs::File::create(&log).unwrap()).spawn().unwrap());
    until("paused loop", || said(&log, "watcher: paused") > 0);
    for (i, time) in times.iter().enumerate() {
        home.write("settings.yaml", &format!("work_start: '{time}'\n"));
        if i == 0 {
            home.set_state("on");
        }
        watcher.signal("-USR1");
        until("accepted edit", || home.cycles() == i + 1);
        assert!(home.python_starts().is_empty(), "{time}");
    }
    assert_eq!(said(&log, "work_start is not a time"), 0);
}

#[test]
fn a_bad_score_is_reported_once_and_the_next_turn_retries() {
    let home = Home::new();
    home.write(
        "work/tasks.yaml",
        "tasks:\n- id: t1\n  title: Synthetic\n  impact: .inf\n",
    );
    let log = home.dir.path().join("watcher.log");
    let watcher = start_logged(&home, &log);
    let error="error: work/tasks.yaml, line 4: invalid impact (fix: restore it from a backup). Nothing was changed.";
    until("the bad score", || said(&log, error) > 0);
    let once = home.run(&["day", "watch", "once"]);
    assert_eq!(once.status.code(), Some(1));
    assert_eq!(once.stderr, format!("{error}\n").as_bytes());
    let status = home.run(&["day", "watch", "status"]);
    assert!(status.status.success(), "{status:?}");
    assert!(status.stderr.is_empty(), "{status:?}");
    assert!(String::from_utf8(status.stdout)
        .unwrap()
        .contains("today: nothing yet"));
    assert_eq!(home.cycles(), 0);
    assert!(!home.data().join("day/inbox.json").exists());
    home.write("work/tasks.yaml", "tasks: []\n");
    watcher.signal("-USR1");
    until("a successful retry", || home.cycles() == 1);
    assert!(home.python_starts().is_empty());
    assert_eq!(said(&log, error), 1);
}

/// #3298: a manual turn that skips a source keeps the check another watcher
/// saved for it while the turn ran. The test holds the cursor lock, as that
/// watcher does, and sees that the turn saved nothing before the lock. Linux
/// can see the wait.
#[cfg(target_os = "linux")]
#[test]
fn a_manual_turn_keeps_a_source_check_saved_meanwhile() {
    let home = Home::new();
    let (fresh, newer) = ("2099-12-03T08:00:00", "2099-12-03T08:00:02");
    let earlier = "2020-12-03T08:00:00";
    let saved = serde_json::json!({"feed": {"at": fresh, "ok": true},
        "mail": {"at": earlier, "ok": true}});
    home.write("day/cursors.json", &saved.to_string());
    let path = home.data().join("day/cursors.json");
    let read = || -> Value { serde_json::from_slice(&fs::read(&path).unwrap()).unwrap() };
    let lock = careerbrew_vault::lock::lock_path(&path);
    let held = careerbrew_vault::lock::acquire_exact(&lock).unwrap();
    let child = home
        .command(&["day", "watch", "once"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let waiting = common::waiting_on_lock(&child, &lock);
    let early = read();
    home.write(
        "day/cursors.json",
        &serde_json::json!({"feed": {"at": newer, "ok": true},
            "mail": {"at": earlier, "ok": true}})
        .to_string(),
    );
    drop(held);
    let out = child.wait_with_output().unwrap();
    assert!(waiting && out.status.success(), "{out:?}");
    assert_eq!(
        early["mail"]["at"], earlier,
        "saved before the lock: {early}"
    );
    let after = read();
    assert_eq!(after["feed"]["at"], newer, "{after}");
    assert_ne!(after["mail"]["at"], earlier, "{after}");
}

/// #3298: a `day loop run` from before an update holds the `day` folder shared
/// for its whole life. A manual turn that finds no new result must still end
/// when today's log is saved. (Writing the log or the plan takes the folder's
/// own lock.) The limit only stops a hang: the turn ends long before it.
#[test]
fn a_manual_turn_ends_while_an_older_loop_holds_the_day_folder() {
    let home = Home::new();
    let earlier = "2020-12-03T08:00:00";
    let saved = serde_json::json!({"mail": {"at": earlier, "ok": true}});
    home.write("day/cursors.json", &saved.to_string());
    home.write("day/log-2026-12-03.md", "# Day\n");
    let day = home.data().join("day");
    let old_loop = fs::File::open(&day).unwrap();
    old_loop.lock_shared().unwrap();
    let child = home
        .command(&["day", "watch", "once"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let (send, ended) = std::sync::mpsc::channel();
    let waiter = std::thread::spawn(move || send.send(child.wait_with_output().unwrap()));
    let out = ended.recv_timeout(std::time::Duration::from_secs(60));
    drop(old_loop);
    waiter.join().unwrap().ok();
    let out = out.expect("the turn waited for the day folder");
    assert!(out.status.success(), "{out:?}");
    // #3309: it names what holds the folder and what to do.
    let said = String::from_utf8_lossy(&out.stderr);
    assert_eq!(
        said.matches("`day loop run` started before an update")
            .count(),
        1,
        "{out:?}"
    );
    let after = fs::read(day.join("cursors.json")).unwrap();
    let after: Value = serde_json::from_slice(&after).unwrap();
    assert_ne!(after["mail"]["at"], earlier, "{after}");
}

/// #3309: one turn of the loop says it once. Saving then waits for the folder,
/// so the test lets go of it, and only after a second check would have spoken.
#[test]
fn a_loop_turn_names_the_held_day_folder_once() {
    let line = "another program holds the day folder";
    let home = Home::new();
    let old_loop = fs::File::open(home.data().join("day")).unwrap();
    old_loop.lock_shared().unwrap();
    let mut turn = Watcher(
        home.command(&["__day-watch", "--interval=1", "--turns=1"])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let out = BufReader::new(turn.0.stdout.take().unwrap());
    let (send, lines) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        out.lines()
            .map_while(Result::ok)
            .try_for_each(|text| send.send(text))
    });
    let limit = Duration::from_secs(60);
    let mut said = String::new();
    while !said.contains(line) {
        let next = lines
            .recv_timeout(limit)
            .expect("the turn named the folder");
        said.push_str(&next);
        said.push('\n');
    }
    std::thread::sleep(Duration::from_secs(4));
    drop(old_loop);
    loop {
        match lines.recv_timeout(limit) {
            Ok(next) => said.push_str(&next),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            Err(stuck) => panic!("the turn did not end: {stuck}"),
        }
        said.push('\n');
    }
    let status = turn.0.wait().unwrap();
    let errors = turn.0.stderr.take().unwrap();
    said.push_str(&std::io::read_to_string(errors).unwrap());
    assert!(status.success(), "{said}");
    assert_eq!(said.matches(line).count(), 1, "{said}");
}
