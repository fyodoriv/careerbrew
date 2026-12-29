//! Cases of #265 (#2088): the work day ends by clock,
//! writes tomorrow's handoff, and the next start rechecks it. Each test runs
//! the built program on a synthetic home with no Python.

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const DAY: &str = "2026-10-29";
const NEXT: &str = "2026-10-30";
const CANARY: &str = "zq-endofday-canary-5";
const SETTINGS: &str = "timezone: Etc/UTC\nwork_end: '17:30'\nwork_wrap_minutes: 30\nrun_pages: false\nnotify_events: false\n";
const REVIEW: &str = "work_steps:\n  - /review-prs\n";
const PR: &str = "https://github.com/example/shop/pull/12";

struct Home {
    temp: tempfile::TempDir,
}

impl Home {
    fn new(settings: &str) -> Home {
        let home = Home {
            temp: tempfile::tempdir().unwrap(),
        };
        std::fs::create_dir_all(home.path("data/day")).unwrap();
        std::fs::create_dir_all(home.path("bin")).unwrap();
        std::fs::write(home.path("data/.plaintext"), "").unwrap();
        home.settings(settings);
        home
    }

    fn settings(&self, text: &str) {
        std::fs::write(self.path("data/settings.yaml"), text).unwrap();
    }

    fn path(&self, name: &str) -> PathBuf {
        self.temp.path().join(name)
    }

    fn text(&self, name: &str) -> String {
        std::fs::read_to_string(self.path(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
    }

    fn json(&self, name: &str) -> Value {
        serde_json::from_str(&self.text(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
    }

    fn day_file(&self) -> Value {
        self.json(&format!("data/day/work-{DAY}.json"))
    }

    fn handoff(&self) -> Vec<Value> {
        let file = self.json(&format!("data/day/handoff-{DAY}.json"));
        file["items"].as_array().unwrap().clone()
    }

    /// A shell script in the home's `bin`, first on `PATH`.
    fn tool(&self, name: &str, body: &str) {
        let path = self.path("bin").join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn command(&self, day: &str, time: &str, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"));
        command
            .args(args)
            .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
            .env_clear()
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin", self.path("bin").display()),
            )
            .env("HOME", self.temp.path())
            .env(
                "CAREERBREW_HOME",
                careerbrew_vault::test_home::marked(self.path("data")),
            )
            .env("CAREERBREW_KEY_FILE", self.path("synthetic.key"))
            .env("CAREERBREW_EVENTS", "off")
            .env("CAREERBREW_LLM", "off")
            .env("CAREERBREW_NOTIFY", "on")
            .env("CAREERBREW_NATIVE_PYTHON", "/nonexistent")
            .env("CAREERBREW_NOW", format!("{day}T{time}:00+00:00"))
            // A start must not move the checkout the tests run from.
            .env("GIT_ALLOW_PROTOCOL", "none")
            .env("DO_NOT_TRACK", "1")
            .env("TZ", "UTC");
        command
    }

    /// The exit code and the printed text.
    fn run(&self, day: &str, time: &str, args: &[&str]) -> (i32, String) {
        let out = self.command(day, time, args).output().unwrap();
        let text = String::from_utf8([out.stdout, out.stderr].concat()).unwrap();
        (out.status.code().unwrap(), text)
    }

    fn ok(&self, time: &str, args: &[&str]) -> String {
        let (code, text) = self.run(DAY, time, args);
        assert_eq!(code, 0, "{args:?}: {text}");
        text
    }

    /// `day loop pass --json`. A home with no live source reports a failed
    /// feed with exit 1, so the answer is read and not the code.
    fn pass(&self, time: &str) -> Value {
        let (code, text) = self.run(DAY, time, &["day", "loop", "pass", "--json"]);
        assert!(code <= 1, "{text}");
        serde_json::from_str(&text).unwrap_or_else(|e| panic!("{e}: {text}"))
    }

    fn question(&self, text: &str, recheck: &str) -> String {
        let said = self.ok(
            "09:00",
            &[
                "day",
                "question",
                "add",
                "/review-prs",
                text,
                "--recheck",
                recheck,
            ],
        );
        let id = said.split_whitespace().nth(1).unwrap();
        assert!(id.starts_with("q-"), "{said}");
        id.to_owned()
    }

    /// The text `day start` prints the next morning.
    fn morning(&self, time: &str) -> String {
        let (code, text) = self.run(NEXT, time, &["day", "start"]);
        assert_eq!(code, 0, "{text}");
        text
    }
}

fn ids(items: &[Value]) -> Vec<&str> {
    items
        .iter()
        .map(|item| item["id"].as_str().unwrap())
        .collect()
}

/// The id of the handoff item with this text.
fn home_item(items: &[Value], text: &str) -> String {
    let item = items.iter().find(|item| item["text"] == text);
    let item = item.unwrap_or_else(|| panic!("no {text}: {items:?}"));
    item["id"].as_str().unwrap().to_owned()
}

/// A day with an open PR, a handled PR, three open questions and one wait.
struct Seed {
    home: Home,
    open: String,
    gone: String,
    link: String,
}

fn seed() -> Seed {
    let home = Home::new(&format!("{SETTINGS}{REVIEW}"));
    home.tool(
        "gh",
        "case \"$*\" in *shop*) echo OPEN ;; *) echo MERGED ;; esac",
    );
    std::fs::write(home.path("still-open"), "").unwrap();
    std::fs::write(home.path("will-close"), "").unwrap();
    home.ok(
        "09:00",
        &[
            "day",
            "update",
            "/review-prs",
            "--status",
            "done",
            "--link",
            PR,
            "--handled",
            "pr:example/tools#7",
        ],
    );
    let test = |name: &str| format!("test -e {}", home.path(name).display());
    let open = home.question(&format!("Merge the {CANARY} draft?"), &test("still-open"));
    let gone = home.question("Rename the flag?", &test("will-close"));
    let link = home.question("Is the deploy done?", "https://example.com/deploys/1");
    home.ok(
        "09:00",
        &[
            "day",
            "handoff",
            "add",
            "waiting",
            "Waiting on the design review",
        ],
    );
    Seed {
        home,
        open,
        gone,
        link,
    }
}

#[test]
fn wrap_up_starts_at_the_work_end_minus_the_lead_time_and_only_once() {
    let home = Home::new(SETTINGS);
    let before = home.pass("16:59");
    assert_eq!(before["wrap_up"]["phase"], "work", "{before}");
    assert!(!home.path(&format!("data/day/work-{DAY}.json")).exists());
    let got = home.pass("17:00");
    assert_eq!(got["wrap_up"]["phase"], "wrap-up", "{got}");
    assert_eq!(got["wrap_up"]["started"], true, "{got}");
    assert_eq!(got["wrap_up"]["wrap_at"], format!("{DAY}T17:00+00:00"));
    assert_eq!(
        home.day_file()["wrapup"]["at"],
        format!("{DAY}T17:00+00:00")
    );
    let again = home.pass("17:10");
    assert_eq!(again["wrap_up"]["phase"], "wrap-up", "{again}");
    assert_eq!(again["wrap_up"]["started"], false, "{again}");
}

#[test]
fn the_lead_time_is_a_setting_and_cannot_be_negative() {
    let home = Home::new(&SETTINGS.replace("work_wrap_minutes: 30", "work_wrap_minutes: 45"));
    let got = home.pass("16:45");
    assert_eq!(got["wrap_up"]["phase"], "wrap-up", "{got}");
    let (code, text) = home.run(DAY, "16:46", &["config", "set", "work_wrap_minutes", "-5"]);
    assert_eq!(code, 2, "{text}");
    assert!(text.contains("from 0 to 240"), "{text}");
}

fn reminder_home(events: bool) -> Home {
    let settings = SETTINGS.replace(
        "notify_events: false",
        &format!(
            "notify_events: {events}\nnotify_backend: terminal-notifier\nnotify_quiet_hours: none"
        ),
    );
    let home = Home::new(&settings);
    let log = home.path("notes");
    home.tool(
        "terminal-notifier",
        &format!("echo \"$*\" >> '{}'", log.display()),
    );
    home
}

#[test]
fn wrap_up_reminds_once_through_the_notifier() {
    let home = reminder_home(true);
    let first = home.pass("17:05");
    assert_eq!(first["wrap_up"]["reminded"], "sent", "{first}");
    home.pass("17:06");
    home.pass("17:20");
    let calls = home.text("notes");
    assert_eq!(calls.lines().count(), 1, "one reminder a day: {calls}");
    assert!(calls.contains("careerbrew day end"), "{calls}");
}

#[test]
fn wrap_up_shows_no_pop_up_when_notifications_are_off() {
    let home = reminder_home(false);
    let got = home.pass("17:05");
    assert_eq!(got["wrap_up"]["reminded"], "off", "{got}");
    assert!(!home.path("notes").exists());
}

#[test]
fn wrap_up_keeps_the_rows_start_record_and_questions_of_the_day_file() {
    let home = Home::new(&format!("{SETTINGS}{REVIEW}"));
    home.ok("09:00", &["day", "start"]);
    home.ok(
        "09:01",
        &["day", "update", "/review-prs", "--status", "done"],
    );
    home.question("Merge the draft?", "test -n synthetic");
    home.pass("17:05");
    let day = home.day_file();
    assert_eq!(day["start"]["at"], format!("{DAY}T09:00:00+00:00"), "{day}");
    assert_eq!(day["rows"][0]["status"], "done", "{day}");
    assert_eq!(day["questions"].as_array().unwrap().len(), 1, "{day}");
}

#[test]
fn a_pass_in_wrap_up_still_runs_the_cycle_and_keeps_the_loops() {
    let home = Home::new(SETTINGS);
    home.settings(&format!(
        "{SETTINGS}work_steps:\n  - step: /repo-watch\n    cycle: /usr/bin/touch {}\n",
        home.path("ran").display()
    ));
    // A live source that answers, so the whole pass can succeed.
    std::fs::create_dir_all(home.path("data/work/live")).unwrap();
    std::fs::write(home.path("inbox.json"), "[]").unwrap();
    std::fs::write(
        home.path("data/work/live-sources.yaml"),
        format!(
            "sources:\n- name: chat\n  kind: chat\n  adapter: file\n  inbox: {}\n",
            home.path("inbox.json").display()
        ),
    )
    .unwrap();
    std::fs::write(
        home.path("data/work/live/state.json"),
        r#"{"running":true,"cycles":0,"cursors":{},"seen":{}}"#,
    )
    .unwrap();
    let got = home.pass("17:05");
    assert_eq!(got["status"], "ok", "{got}");
    assert_eq!(got["phase"], "wrap-up", "{got}");
    assert!(home.path("ran").exists(), "{got}");
    let loops = home.json("data/day/loops.json");
    assert!(loops.get("ended").is_none(), "{loops}");
}

#[test]
fn a_pass_at_the_work_end_ends_the_day_and_the_run_loop_stops() {
    let home = Home::new(SETTINGS);
    let said = home.ok("17:30", &["day", "loop", "run"]);
    assert!(said.contains("watch loop ended after 1 pass(es)"), "{said}");
    assert_eq!(home.day_file()["end"]["by"], "clock");
    assert_eq!(
        home.json("data/day/loops.json")["ended"],
        format!("{DAY}T17:30+00:00")
    );
    let later = home.pass("17:31");
    assert_eq!(later["phase"], "ended", "{later}");
}

fn files(root: &Path, dir: &Path, out: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.strip_prefix(root).unwrap().display().to_string();
        if path.symlink_metadata().unwrap().is_dir() {
            if name != "logs" {
                files(root, &path, out);
            }
        } else {
            out.push(name);
        }
    }
}

// Rust adds the mode lock beside the records (#3234). The feed lock is older.
const EMPTY_LOCKS: [&str; 2] = ["work/feed/.lock", careerbrew_vault::lock::MODE_LOCK];

fn empty_lock(root: &Path, name: &str) -> bool {
    EMPTY_LOCKS.contains(&name)
        && root
            .join(name)
            .symlink_metadata()
            .is_ok_and(|meta| meta.is_file() && meta.len() == 0)
}

#[test]
fn only_empty_regular_locks_are_allowed() {
    let root = tempfile::tempdir().unwrap();
    let other = root.path().join("work/extra-report.md");
    std::fs::create_dir_all(root.path().join("work/feed")).unwrap();
    std::fs::write(&other, "").unwrap();
    for name in EMPTY_LOCKS {
        let path = root.path().join(name);
        std::fs::write(&path, "").unwrap();
        assert!(empty_lock(root.path(), name), "{name}");
        std::fs::write(&path, "report").unwrap();
        assert!(!empty_lock(root.path(), name), "{name}");
        std::fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink(&other, path).unwrap();
        assert!(!empty_lock(root.path(), name), "{name}");
    }
    assert!(!empty_lock(root.path(), "work/extra-report.md"));
}

#[test]
fn a_directory_symlink_is_visible_to_the_day_end_file_scan() {
    let home = Home::new(SETTINGS);
    let root = home.path("data");
    let feed = root.join("work/feed");
    std::fs::create_dir_all(&feed).unwrap();
    let empty = home.path("empty-target");
    std::fs::create_dir(&empty).unwrap();
    std::os::unix::fs::symlink(empty, feed.join(".lock")).unwrap();
    let mut found = Vec::new();
    files(&root, &root, &mut found);
    assert!(
        found.iter().any(|name| name == "work/feed/.lock"),
        "{found:?}"
    );
}

#[test]
fn a_repeated_owner_day_end_emits_only_one_shutdown() {
    let home = Home::new(SETTINGS);
    for time in ["17:40", "17:50"] {
        let out = home
            .command(DAY, time, &["day", "end"])
            .env("CAREERBREW_EVENTS", "on")
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
    }
    let events = home.text("data/logs/events.jsonl");
    let count = events
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter(|row| row["event"] == "workday.loop" && row["status"] == "ended")
        .count();
    assert_eq!(count, 1, "{events}");
}

#[test]
fn morning_rechecks_and_removes_three_closed_handoff_items() {
    let seed = seed();
    let home = &seed.home;
    let removed = home.path("will-close");
    let other = home.question(
        "Remove the old fixture flag?",
        &format!("test -e {}", removed.display()),
    );
    home.ok("17:40", &["day", "end"]);
    let merged = home_item(&home.handoff(), "PR example/tools#7 from /review-prs");
    std::fs::remove_file(removed).unwrap();
    let said = home.morning("09:00");
    assert!(said.contains("3 closed (dropped)"), "{said}");
    let day = home.json(&format!("data/day/work-{NEXT}.json"));
    let closed: std::collections::BTreeSet<_> = day["start"]["handoff"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| item["state"] == "closed")
        .map(|item| item["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        closed,
        std::collections::BTreeSet::from([seed.gone.as_str(), other.as_str(), merged.as_str()])
    );
    let remaining = home.handoff();
    assert!(
        ids(&remaining).iter().all(|id| !closed.contains(id)),
        "{remaining:?}"
    );
}

#[test]
fn a_day_end_writes_no_second_report() {
    let home = Home::new(SETTINGS);
    let root = home.path("data");
    let mut before = Vec::new();
    files(&root, &root, &mut before);
    let said = home.ok("17:40", &["day", "end"]);
    assert!(said.contains("careerbrew open --view dashboard"), "{said}");
    let mut after = Vec::new();
    files(&root, &root, &mut after);
    let allowed = [
        format!("day/log-{DAY}.md"),
        format!("day/plan-{DAY}.json"),
        format!("day/pm-shown-{DAY}.json"),
        format!("day/work-{DAY}.json"),
        format!("day/handoff-{DAY}.json"),
        "day/loops.json".to_owned(),
        "work/.sessions.json.lock".to_owned(),
    ];
    for name in after.iter().filter(|name| !before.contains(name)) {
        // An empty lock file is no report; a lock with text in it would be.
        let lock = empty_lock(&root, name);
        assert!(
            name.starts_with("day/.") || lock || allowed.contains(name),
            "end of day wrote {name}: {after:?}"
        );
    }
    assert_eq!(home.day_file()["end"]["pm"]["edited"], false);
}

#[test]
fn a_day_end_prints_counts_and_not_the_edited_draft() {
    let home = Home::new(SETTINGS);
    std::fs::write(
        home.path(&format!("data/day/pm-{DAY}.md")),
        format!("Daily update: {CANARY} shipped.\n"),
    )
    .unwrap();
    let said = home.ok("17:40", &["day", "end"]);
    assert!(!said.contains(CANARY), "{said}");
    for want in [
        "PM draft",
        "careerbrew open --view dashboard",
        "end of day:",
    ] {
        assert!(said.contains(want), "{want}: {said}");
    }
    let data = home.ok("17:41", &["day", "end", "--json"]);
    assert!(!data.contains(CANARY), "{data}");
    let data: Value = serde_json::from_str(&data).unwrap();
    assert_eq!(data["pm"]["edited"], true, "{data}");
    assert!(data["pm"].get("body").is_none(), "{data}");
}

#[test]
fn a_day_end_names_a_loop_it_cannot_stop_without_its_step_name() {
    let home = Home::new(SETTINGS);
    home.ok(
        "09:00",
        &[
            "day",
            "loop",
            "add",
            "--kind",
            "cron",
            "--id",
            "cron-1",
            "--step",
            "/zq-canary",
        ],
    );
    let (code, said) = home.run(DAY, "17:40", &["day", "end"]);
    assert_eq!(code, 1, "{said}");
    assert!(
        said.contains("careerbrew day loop stop --id cron-1"),
        "{said}"
    );
    assert!(!said.contains("zq-canary"), "{said}");
    assert_eq!(
        home.json("data/day/loops.json")["ended"],
        format!("{DAY}T17:40+00:00")
    );
    let (_, data) = home.run(DAY, "17:41", &["day", "end", "--json"]);
    assert!(!data.contains("zq-canary"), "{data}");
}

#[test]
fn a_day_end_hides_the_step_name_of_a_running_loop_in_json() {
    let home = Home::new(SETTINGS);
    home.ok(
        "09:00",
        &[
            "day",
            "loop",
            "add",
            "--kind",
            "cron",
            "--id",
            "cron-1",
            "--step",
            "/zq-canary",
        ],
    );
    let (_, data) = home.run(DAY, "17:40", &["day", "end", "--json"]);
    assert!(!data.contains("zq-canary"), "{data}");
    let data: Value = serde_json::from_str(&data).unwrap_or_else(|e| panic!("{e}: {data}"));
    assert_eq!(data["loops"]["running"][0]["id"], "cron-1", "{data}");
    assert_eq!(
        data["loops"]["running"][0]["step"], "other step 1",
        "{data}"
    );
}

#[test]
fn a_day_end_writes_open_prs_and_questions_into_the_handoff() {
    let seed = seed();
    let home = &seed.home;
    let said = home.ok("17:40", &["day", "end"]);
    assert!(
        said.contains("2 open PR(s), 3 open question(s), 1 other item(s)"),
        "{said}"
    );
    let items = home.handoff();
    let section = |name: &str| {
        items
            .iter()
            .filter(|item| item["section"] == name)
            .collect::<Vec<_>>()
    };
    let prs = section("prs");
    let text = |item: &Value, key: &str| item[key].as_str().unwrap_or("").to_owned();
    assert_eq!(
        prs.iter().map(|pr| text(pr, "text")).collect::<Vec<_>>(),
        [
            "PR example/shop#12 from /review-prs",
            "PR example/tools#7 from /review-prs"
        ]
    );
    assert_eq!(text(prs[0], "link"), PR);
    assert_eq!(text(prs[1], "link"), "", "a handled PR names no host");
    for pr in &prs {
        let recheck = text(pr, "recheck");
        assert!(recheck.contains("gh pr view"), "{recheck}");
        assert!(recheck.contains("MERGED|CLOSED"), "{recheck}");
    }
    assert!(text(prs[1], "recheck").contains("--repo"), "{prs:?}");
    let questions = section("questions");
    assert_eq!(
        questions.iter().map(|q| text(q, "id")).collect::<Vec<_>>(),
        [seed.open.clone(), seed.gone.clone(), seed.link.clone()]
    );
    assert_eq!(
        text(questions[0], "recheck"),
        format!("test -e {}", home.path("still-open").display())
    );
    assert_eq!(section("waiting").len(), 1, "{items:?}");
}

#[test]
fn ending_twice_keeps_one_item_each_and_drops_a_question_closed_since() {
    let seed = seed();
    let home = &seed.home;
    home.pass("17:05");
    assert!(ids(&home.handoff()).contains(&seed.gone.as_str()));
    home.ok("17:06", &["day", "question", "close", &seed.gone]);
    home.ok("17:40", &["day", "end"]);
    home.ok("17:41", &["day", "end"]);
    let items = home.handoff();
    let mut unique = ids(&items);
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(unique.len(), items.len(), "{items:?}");
    assert!(!unique.contains(&seed.gone.as_str()), "{items:?}");
}

#[test]
fn the_next_start_rechecks_each_handoff_item_and_records_the_result() {
    let seed = seed();
    let home = &seed.home;
    home.ok("17:40", &["day", "end"]);
    let before = home.handoff();
    let merged = home_item(&before, "PR example/tools#7 from /review-prs");
    std::fs::remove_file(home.path("will-close")).unwrap();
    let said = home.morning("09:00");
    assert!(
        said.contains(&format!("handoff from {DAY}: 6 item(s) rechecked")),
        "{said}"
    );
    assert!(said.contains("2 closed (dropped)"), "{said}");
    assert!(!said.contains(CANARY), "{said}");
    let day = home.json(&format!("data/day/work-{NEXT}.json"));
    let record = &day["start"]["handoff"];
    assert_eq!(record["from"], DAY, "{day}");
    let state = |id: &str| {
        record["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == id)
            .map(|row| row["state"].as_str().unwrap().to_owned())
            .unwrap_or_else(|| panic!("no {id}: {record}"))
    };
    let shop = home_item(&before, "PR example/shop#12 from /review-prs");
    assert_eq!(state(&shop), "open");
    assert_eq!(state(&seed.open), "open");
    assert_eq!(state(&seed.gone), "closed");
    assert_eq!(state(&seed.link), "agent");
    assert_eq!(state(&merged), "closed");
    assert!(!record.to_string().contains(CANARY), "{record}");
    let left = home.handoff();
    let left = ids(&left);
    assert!(!left.contains(&seed.gone.as_str()), "{left:?}");
    assert!(!left.contains(&merged.as_str()), "{left:?}");
    assert!(left.contains(&seed.open.as_str()), "{left:?}");
    assert!(left.contains(&shop.as_str()), "{left:?}");
    let closed = home.text(&format!("data/day/work-{DAY}.json"));
    let closed: Value = serde_json::from_str(&closed).unwrap();
    let row = closed["questions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == seed.gone.as_str())
        .unwrap();
    assert!(
        row["closed"].as_str().is_some_and(|s| !s.is_empty()),
        "{row}"
    );
    let (code, out) = home.run(NEXT, "09:00", &["day", "question", "list", "--json"]);
    assert_eq!(code, 0, "{out}");
    let questions: Value = serde_json::from_str(&out).unwrap();
    let open = questions["questions"].as_array().unwrap();
    assert!(
        open.iter().any(|q| q["id"] == seed.open.as_str()),
        "{open:?}"
    );
    assert!(
        open.iter().all(|q| q["id"] != seed.gone.as_str()),
        "{open:?}"
    );
}

#[test]
fn a_start_with_no_handoff_prints_no_handoff_line() {
    let home = Home::new(SETTINGS);
    let said = home.morning("09:00");
    assert!(!said.contains("handoff from"), "{said}");
    let day = home.json(&format!("data/day/work-{NEXT}.json"));
    assert_eq!(
        day["start"]["handoff"],
        serde_json::json!({"from": "", "items": []})
    );
}

#[test]
fn a_second_start_does_not_fall_back_to_an_older_handoff() {
    let home = Home::new(&format!("{SETTINGS}{REVIEW}"));
    home.tool("gh", "echo MERGED");
    let (code, text) = home.run(
        "2026-10-27",
        "09:00",
        &["day", "handoff", "add", "waiting", "An old wait"],
    );
    assert_eq!(code, 0, "{text}");
    home.ok(
        "09:00",
        &[
            "day",
            "update",
            "/review-prs",
            "--status",
            "done",
            "--link",
            PR,
        ],
    );
    home.ok("17:40", &["day", "end"]);
    let first = home.morning("09:00");
    assert!(
        first.contains(&format!("handoff from {DAY}: 1 item(s)")),
        "{first}"
    );
    let again = home.morning("09:05");
    assert!(
        again.contains(&format!("handoff from {DAY}: 0 item(s)")),
        "{again}"
    );
}

/// A `gh` that is missing an answer must never drop an open PR.
#[test]
fn a_pr_recheck_closes_only_on_a_merged_or_closed_answer() {
    for (answer, exit, closed) in [
        ("OPEN", 0, 0),
        ("MERGED", 0, 2),
        ("CLOSED", 0, 2),
        ("", 4, 0),
    ] {
        let home = Home::new(&format!("{SETTINGS}{REVIEW}"));
        home.tool(
            "gh",
            &format!("[ -n '{answer}' ] && echo {answer}\nexit {exit}"),
        );
        home.ok(
            "09:00",
            &[
                "day",
                "update",
                "/review-prs",
                "--status",
                "done",
                "--link",
                PR,
                "--handled",
                "pr:example/tools#7",
            ],
        );
        home.ok("17:40", &["day", "end"]);
        let said = home.morning("09:00");
        let want = format!(
            "2 item(s) rechecked: {} still open, {closed} closed (dropped)",
            2 - closed
        );
        assert!(said.contains(&want), "{answer:?}: {said}");
        let day = home.json(&format!("data/day/work-{NEXT}.json"));
        let items = day["start"]["handoff"]["items"].as_array().unwrap();
        assert_eq!(items.len(), 2);
        let state = if closed == 2 { "closed" } else { "open" };
        assert!(items.iter().all(|row| row["state"] == state), "{items:?}");
    }
}

#[test]
fn a_start_cannot_close_a_question_that_changed_during_its_recheck() {
    let home = Home::new(&format!("{SETTINGS}{REVIEW}"));
    let script = home.path("swap.sh");
    let flag = home.path("flag");
    let record = home.path(&format!("data/day/work-{DAY}.json"));
    let next = home.path("next.json");
    // Once the flag is there, the recheck stands in for another writer: it
    // gives the question a new recheck and then says "closed".
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\n[ -f '{flag}' ] || exit 0\nsed 's#swap.sh\"#other.sh\"#' '{record}' > '{next}' && mv '{next}' '{record}'\nexit 1\n",
            flag = flag.display(),
            record = record.display(),
            next = next.display(),
        ),
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let id = home.question("Draft a review ask?", &script.display().to_string());
    home.ok("17:40", &["day", "end"]);
    std::fs::write(&flag, "").unwrap();
    let said = home.morning("09:00");
    assert!(
        said.contains(&format!(
            "[{id}] questions open: the question changed during its recheck"
        )),
        "{said}"
    );
    let row = home.day_file()["questions"][0].clone();
    assert!(
        row["recheck"].as_str().unwrap().ends_with("other.sh"),
        "{row}"
    );
    assert_eq!(row["closed"], "", "{row}");
    assert!(ids(&home.handoff()).contains(&id.as_str()));
}

/// A recheck saved here with no source is not a plugin's, so it runs.
#[test]
fn a_handoff_recheck_with_no_source_runs() {
    let home = Home::new(SETTINGS);
    let ran = home.path("ran");
    let recheck = format!("touch {}", ran.display());
    let state = home.path(".local/state");
    careerbrew_workday::questions::trust_in(&state, &home.path("data"), &recheck).unwrap();
    let item = serde_json::json!({"day": DAY, "items": [{
        "id": "h-1", "section": "prs", "text": "PR example/shop#12",
        "recheck": recheck,
    }]});
    std::fs::write(
        home.path(&format!("data/day/handoff-{DAY}.json")),
        item.to_string(),
    )
    .unwrap();
    let said = home.morning("09:00");
    assert!(ran.exists(), "{said}");
    assert!(
        said.contains("[h-1] prs open: recheck: still open"),
        "{said}"
    );
}

#[test]
fn a_second_day_end_changes_nothing_and_returns_the_first() {
    let home = Home::new(SETTINGS);
    let run = |time, args: &[&str]| {
        home.command(DAY, time, args)
            .env("CAREERBREW_EVENTS", "on")
            .output()
            .unwrap()
    };
    let ended = run("17:40", &["day", "end"]);
    assert!(ended.status.success(), "{ended:?}");
    let first = home.day_file();
    let loops = home.json("data/day/loops.json");
    assert_eq!(loops["ended"], format!("{DAY}T17:40+00:00"), "{loops}");
    let shutdowns = || {
        home.text("data/logs/events.jsonl")
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .filter(|event| event["event"] == "workday.loop" && event["status"] == "ended")
            .count()
    };
    assert_eq!(shutdowns(), 1);
    let said = home.ok("17:50", &["day", "end"]);
    assert!(
        said.contains(&format!("already ended at {DAY}T17:40+00:00 (by owner)")),
        "{said}"
    );
    let data = home.ok("17:55", &["day", "end", "--json"]);
    let data: Value = serde_json::from_str(&data).unwrap();
    assert_eq!(data["already"], true, "{data}");
    assert_eq!(data["at"], format!("{DAY}T17:40+00:00"), "{data}");
    assert_eq!(data["by"], "owner", "{data}");
    // An explicit pass re-arms the loop, then its clock sees the owner end.
    let clock = run("17:57", &["day", "loop", "pass", "--json"]);
    assert!(
        clock.status.code().is_some_and(|code| code <= 1),
        "{clock:?}"
    );
    let clock: Value = serde_json::from_slice(&clock.stdout).unwrap();
    assert_eq!(clock["phase"], "ended", "{clock}");
    assert_eq!(home.day_file()["end"], first["end"]);
    assert_eq!(shutdowns(), 1);
}

#[test]
fn a_pass_that_finds_the_pass_lock_held_does_not_end_the_day() {
    let home = Home::new(SETTINGS);
    let holder = careerbrew_workexec::watch::try_pass_lock(&home.path("data"))
        .unwrap()
        .unwrap();
    let got = home.pass("17:30");
    assert_eq!(got["status"], "skipped", "{got}");
    assert!(!home.path(&format!("data/day/work-{DAY}.json")).exists());
    drop(holder);
    home.pass("17:30");
    assert_eq!(home.day_file()["end"]["by"], "clock");
}

#[test]
fn two_writers_of_one_handoff_wait_for_its_lock_and_keep_both_items() {
    let home = Home::new(&format!("{SETTINGS}{REVIEW}"));
    home.ok(
        "09:00",
        &[
            "day",
            "update",
            "/review-prs",
            "--status",
            "done",
            "--link",
            PR,
        ],
    );
    let lock =
        std::fs::File::create(home.path(&format!("data/day/.handoff-{DAY}.json.lock"))).unwrap();
    lock.lock().unwrap();
    let spawn = |args: &[&str]| {
        home.command(DAY, "17:40", args)
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    };
    let mut writers = [
        spawn(&[
            "day",
            "handoff",
            "add",
            "waiting",
            "Waiting on the design review",
        ]),
        spawn(&["day", "end"]),
    ];
    std::thread::sleep(std::time::Duration::from_secs(2));
    for writer in &mut writers {
        assert!(
            writer.try_wait().unwrap().is_none(),
            "a writer did not wait"
        );
    }
    drop(lock);
    for writer in writers {
        let out = writer.wait_with_output().unwrap();
        assert!(out.status.success(), "{out:?}");
    }
    let items = home.handoff();
    let mut sections = items
        .iter()
        .map(|item| item["section"].as_str().unwrap())
        .collect::<Vec<_>>();
    sections.sort_unstable();
    assert_eq!(sections, ["prs", "waiting"], "{items:?}");
}

#[test]
fn the_plan_names_the_wrap_up_time_and_phase() {
    let home = Home::new(SETTINGS);
    let plan: Value = serde_json::from_str(&home.ok("09:00", &["day", "run", "--json"])).unwrap();
    assert_eq!(
        plan["wrap_up"],
        serde_json::json!({"at": format!("{DAY}T17:00+00:00"), "phase": "work",
            "command": "careerbrew day end", "hold": false, "end_at": format!("{DAY}T17:30+00:00")}),
        "{plan}"
    );
    let lines = plan["end_of_day"].to_string();
    assert!(lines.contains("careerbrew day end"), "{lines}");
    assert!(
        !lines.contains("Today / Tomorrow"),
        "no second report: {lines}"
    );
}

#[test]
fn a_day_check_shows_a_held_clock_end() {
    let home = Home::new(SETTINGS);
    home.ok("09:00", &["day", "wrap", "--hold"]);
    let said = home.ok("09:01", &["day", "check"]);
    assert!(said.contains("automatic day end is paused"), "{said}");
    let data = home.ok("09:02", &["day", "check", "--json"]);
    let data: Value = serde_json::from_str(&data).unwrap();
    assert_eq!(data["wrap_up"]["phase"], "held", "{data}");
}

#[test]
fn a_day_end_asks_to_confirm_since_it_stops_loops() {
    let home = Home::new(SETTINGS);
    let list: Value = serde_json::from_str(&home.ok("09:00", &["actions", "--json"])).unwrap();
    let end = list["actions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|action| action["name"] == "day.end")
        .unwrap();
    assert!(
        end["confirm"]
            .as_str()
            .is_some_and(|why| why.contains("loops")),
        "{end}"
    );
}
