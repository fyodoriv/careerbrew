//! Daily log, inbox and approval contracts (#2088).
//! Native program only, synthetic data only.

mod common;

use careerbrew_web::http::Request;
use careerbrew_web::server::{Outcome, State};
use common::{Home, Setup, Side};
use serde_json::{json, Value};
use std::io::Write;
use std::process::{Command, Stdio};

const FRIDAY: &str = "2026-10-16T16:00:00+00:00";
const FRIDAY_EVENING: &str = "2026-10-16T17:45:00+00:00";
const RESULTS: &str = concat!(
    "{\"id\": \"pr:1\", \"at\": \"2026-10-16T11:00\", \"kind\": \"pr\", \"title\": \"Backfill old invoices for PROJ-55\", \"source\": \"evidence\", \"origin\": \"user\"}\n",
    "{\"id\": \"meeting:1\", \"at\": \"2026-10-16T10:00\", \"kind\": \"meeting\", \"title\": \"Billing sync\", \"source\": \"calendar\", \"origin\": \"user\"}\n",
);
const DAY_FILE: &str = "day/2026-10-16.jsonl";
const JIRA_SOURCE: &str =
    "sources:\n- {kind: jira, token: 'env:CB_T', base_url: 'https://jira.example.com', email: me@example.com}\n";

fn task(title: &str) -> String {
    format!("tasks:\n- id: t001\n  title: {title}\n  impact: 3\n  urgency: 3\n  estimate_h: 1.0\n  competencies: []\n  status: open\n  source: user\n")
}

/// A home with these files. `sealed` leaves encryption on.
fn home(id: &'static str, sealed: bool, files: &[(&'static str, String)]) -> Home {
    let mut all = vec![("settings.yaml", "timezone: Etc/UTC\n")];
    if !sealed {
        all.push((".plaintext", ""));
    }
    for (name, text) in files {
        all.push((*name, text.clone().leak()));
    }
    // Times in the fixtures and the answers are read in one zone.
    std::env::set_var("CAREERBREW_TEST_ZONE", "UTC");
    let setup = Setup {
        id,
        cli: &[],
        files: all.leak(),
    };
    let dir = tempfile::tempdir().unwrap();
    let mut home = common::prepare_step(&setup, dir, |_, _| {});
    common::restore(&home);
    common::native_checkout(&mut home);
    let fixtures = common::repo().join("tests/fixtures/http");
    common::with_env(
        &mut home,
        "CAREERBREW_HTTP_FIXTURES",
        fixtures.to_str().unwrap(),
    );
    common::with_env(&mut home, "CB_T", "synthetic");
    home
}

fn run(home: &Home, args: &[&str]) -> String {
    let got = common::observe_current(home, args, &Side::Native);
    assert_eq!(got.code, Some(0), "{args:?}: {got:?}");
    got.stdout
}

fn text(home: &Home, name: &str) -> String {
    std::fs::read_to_string(home.data.join(name)).unwrap_or_default()
}

fn yaml(h: &Home, name: &str) -> Value {
    careerbrew_setup::value::yaml_read(&text(h, name)).unwrap()
}

fn saved_task(h: &Home, id: &str) -> Value {
    yaml(h, "work/tasks.yaml")["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == id)
        .unwrap()
        .clone()
}

fn open_items(home: &Home) -> Vec<Value> {
    let inbox: Value = serde_json::from_str(&text(home, "day/inbox.json")).unwrap();
    let mut items = inbox["items"].as_array().unwrap().clone();
    items.retain(|item| item["status"] == "open");
    items
}

fn item(home: &Home, kind: &str) -> Value {
    open_items(home)
        .into_iter()
        .find(|item| item["kind"] == kind)
        .unwrap_or_else(|| panic!("no open {kind}: {}", text(home, "day/inbox.json")))
}

fn id_of(item: &Value) -> String {
    item["id"].as_str().unwrap().to_owned()
}

#[cfg(target_os = "linux")]
#[test]
fn a_web_save_and_decrypt_wait_for_the_same_mode_lock() {
    common::strict_here(FRIDAY_EVENING);
    let h = home("web-decrypt", true, &[(DAY_FILE, RESULTS.to_owned())]);
    run(&h, &["data", "encrypt"]);
    let lock = h.data.join(".encryption.lock");
    let held = careerbrew_vault::lock::acquire_exact(&lock).unwrap();
    let spawn = |args: &[&str]| {
        let mut cmd = Command::new(common::BIN);
        common::base(&mut cmd, &h);
        cmd.args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    };
    let save = spawn(&["__web-daylog"]);
    assert!(common::waiting_on_lock(&save, &lock));
    let decrypt = spawn(&["data", "decrypt", "--yes"]);
    assert!(common::waiting_on_lock(&decrypt, &lock));
    drop(held);
    for child in [save, decrypt] {
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success(), "{out:?}");
    }
    assert!(h.data.join(".plaintext").exists());
    assert!(text(&h, "day/log-2026-10-16.md").contains("Backfill"));
    assert_eq!(std::fs::metadata(lock).unwrap().len(), 0);
}

/// The log is sealed on disk, `day history` lists it, and the PM update that
/// the owner's terminal shows names the shipped work and the next task.
#[test]
fn the_log_is_sealed_listed_and_named_in_the_pm_update() {
    common::strict_here(FRIDAY_EVENING);
    let h = home(
        "daylog-sealed",
        true,
        &[
            (DAY_FILE, RESULTS.to_owned()),
            ("work/tasks.yaml", task("Write the queue design doc")),
        ],
    );
    run(&h, &["day", "log"]);
    let raw = std::fs::read(h.data.join("day/log-2026-10-16.md")).unwrap();
    assert!(raw.starts_with(careerbrew_vault::MAGIC));
    assert!(!raw.windows(8).any(|part| part == b"Backfill"));
    assert!(run(&h, &["day", "history"]).contains("2026-10-16"));
    let view: Value = serde_json::from_str(&run(&h, &["__web-daylog"])).unwrap();
    assert_eq!(view["history"], json!(["2026-10-16"]));
    assert_eq!(
        view["log"]["done"]["Shipped"],
        json!(["Backfill old invoices for PROJ-55"])
    );
    assert_eq!(view["log"]["done"]["Meetings"], json!(["Billing sync"]));
    assert_eq!(view["log"]["tomorrow"], "2026-10-19");
    assert!(view["markdown"].as_str().unwrap().contains("## Done today"));
    let shown = common::terminal_current(&h, &["day", "send"]).stdout;
    let (sent, _own) = shown.split_once("Why it matters").expect(&shown);
    for part in ["backfill old invoices", "next: write the queue design doc"] {
        assert!(sent.contains(part), "{part}: {shown}");
    }
    assert!(!sent.to_lowercase().contains("impact"), "{shown}");
}

/// At 16:00 the one-hour task is for later today, not for tomorrow. The PM
/// update still names it as next.
#[test]
fn the_pm_update_names_later_today_work_as_next() {
    common::strict_here(FRIDAY);
    let h = home(
        "daylog-later",
        false,
        &[
            (DAY_FILE, RESULTS.to_owned()),
            ("work/tasks.yaml", task("Write the queue design doc")),
        ],
    );
    run(&h, &["day", "log"]);
    assert!(text(&h, "day/log-2026-10-16.md").contains("today's plan holds every open task"));
    let shown = common::terminal_current(&h, &["day", "send"]).stdout;
    assert!(
        shown.contains("next: write the queue design doc"),
        "{shown}"
    );
}

/// A Jira source: the inbox proposes a done task and an assigned ticket as a
/// new task. Accepting each changes the tasks, and a decided item stays away.
#[test]
fn accepted_jira_proposals_change_the_tasks_and_never_come_back() {
    common::strict_here(FRIDAY);
    let h = home(
        "daylog-jira",
        false,
        &[
            (DAY_FILE, RESULTS.to_owned()),
            ("work/tasks.yaml", task("Backfill old invoices")),
        ],
    );
    run(
        &h,
        &[
            "connect",
            "jira",
            "--ref",
            "env:CB_T",
            "--base-url",
            "https://jira.example.com",
            "--email",
            "me@example.com",
            "--no-verify",
        ],
    );
    run(&h, &["day", "inbox"]);
    let done = id_of(&item(&h, "task-done"));
    let new = id_of(&item(&h, "new-task"));
    run(&h, &["day", "accept", &done]);
    assert_eq!(saved_task(&h, "t001")["status"], "done");
    run(&h, &["day", "accept", &new]);
    let tasks = yaml(&h, "work/tasks.yaml");
    assert!(tasks["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .any(|t| t["id"] != "t001" && t["title"].as_str().unwrap().starts_with("PROJ-")));
    run(&h, &["day", "inbox"]);
    assert!(open_items(&h).iter().all(|i| i["id"] != done.as_str()));
}

#[test]
fn a_watch_turn_rebuilds_the_log_and_inbox_from_new_evidence() {
    common::strict_here(FRIDAY);
    let h = home(
        "daylog-turn",
        false,
        &[(
            "work/evidence.jsonl",
            format!(
                "{}\n",
                json!({"id":"pr:9","at":"2026-10-16T15:00:00Z","kind":"pr","title":"Ship the export","origin":"user","tags":[]})
            ),
        )],
    );
    let out = run(&h, &["day", "watch", "once"]);
    assert!(out.starts_with("cycle: 1 new result(s), "), "{out}");
    let log = text(&h, "day/log-2026-10-16.md");
    let done = log
        .split_once("## Done today")
        .unwrap()
        .1
        .split("\n## ")
        .next()
        .unwrap();
    assert!(done.contains("Ship the export"), "{log}");
    let question = item(&h, "impact");
    assert_eq!(question["type"], "question");
    assert_eq!(question["data"]["title"], "Ship the export");
}

#[test]
fn the_daily_question_limit_caps_open_questions() {
    common::strict_here(FRIDAY);
    let tasks:String=(1..=10).map(|i|format!("- {{id: t{i:03}, title: Task {i}, impact: 3, urgency: 3, estimate_h: 1, competencies: [], status: open, source: user}}\n")).collect();
    let h = home(
        "daylog-cap",
        false,
        &[("work/tasks.yaml", format!("tasks:\n{tasks}"))],
    );
    run(&h, &["config", "set", "questions_per_day", "3"]);
    run(&h, &["day", "inbox"]);
    assert_eq!(
        open_items(&h)
            .iter()
            .filter(|i| i["type"] == "question")
            .count(),
        3
    );
}

/// Each question kind takes its answer and writes it where it belongs.
#[test]
fn answers_land_on_the_evidence_project_task_and_memory() {
    common::strict_here(FRIDAY);
    let h = home(
        "daylog-answers",
        false,
        &[
            (DAY_FILE, RESULTS.to_owned()),
            ("work/tasks.yaml", task("Plan the migration")),
        ],
    );
    run(&h, &["work", "project", "add", "billing"]);
    run(
        &h,
        &[
            "work",
            "project",
            "source",
            "billing",
            "repo",
            "acme/billing",
        ],
    );
    run(&h, &["day", "inbox"]);
    for kind in ["impact", "project", "competency", "memory"] {
        assert_eq!(item(&h, kind)["type"], "question");
    }
    let answer = |kind: &str, value: &str| {
        let id = id_of(&item(&h, kind));
        run(&h, &["day", "answer", &id, value]);
    };
    answer("impact", "cut invoice time from 4 h to 10 min");
    let evidence = text(&h, "work/evidence.jsonl");
    let note = evidence
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .find(|r| r["kind"] == "note")
        .unwrap();
    assert_eq!(note["impact"], "cut invoice time from 4 h to 10 min");
    answer("project", "billing");
    assert!(
        yaml(&h, "work/projects.yaml")["projects"]["billing"]["sources"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["ref"] == "PROJ-55")
    );
    answer("competency", "delivery");
    assert_eq!(saved_task(&h, "t001")["competencies"], json!(["delivery"]));
    answer("memory", "work/billing.md");
    assert_eq!(
        yaml(&h, "work/projects.yaml")["projects"]["billing"]["memory"],
        "work/billing.md"
    );
}

/// A dismiss that lands while a refresh waits for the inbox lock stays. A
/// refresh that writes what it read before the lock would bring the item back.
#[test]
fn a_dismiss_during_a_refresh_survives_it() {
    common::strict_here(FRIDAY);
    let h = home(
        "daylog-race",
        false,
        &[("work/tasks.yaml", task("Backfill old invoices"))],
    );
    run(&h, &["day", "inbox"]);
    let dismissed = id_of(&item(&h, "competency"));
    let mut inbox: Value = serde_json::from_str(&text(&h, "day/inbox.json")).unwrap();
    let lock = careerbrew_vault::lock::acquire_exact(&h.data.join("day/inbox.lock")).unwrap();
    let mut cmd = Command::new(common::BIN);
    cmd.args(["day", "inbox"]);
    common::base(&mut cmd, &h);
    let mut child = cmd.stdout(Stdio::null()).spawn().unwrap();
    std::thread::sleep(std::time::Duration::from_secs(3));
    assert!(
        child.try_wait().unwrap().is_none(),
        "the refresh did not wait"
    );
    for entry in inbox["items"].as_array_mut().unwrap() {
        if entry["id"] == dismissed.as_str() {
            entry["status"] = json!("dismissed");
        }
    }
    std::fs::write(h.data.join("day/inbox.json"), inbox.to_string()).unwrap();
    drop(lock);
    assert!(child.wait().unwrap().success());
    assert!(open_items(&h).iter().all(|i| i["id"] != dismissed.as_str()));
}

/// A bare start writes today's log and answers with what needs the owner,
/// with run pages and without them.
#[test]
fn a_bare_start_logs_the_day_and_says_what_needs_you() {
    common::strict_here(FRIDAY);
    let mut h = home("daylog-start", false, &[(DAY_FILE, RESULTS.to_owned())]);
    // No Python: a hand-over fails the start (#2631).
    common::with_env(&mut h, "CAREERBREW_NATIVE_PYTHON", "/nonexistent/python");
    let start = ["--no-watch", "--no-web", "--no-refresh"];
    let out = run(&h, &start);
    assert!(
        out.contains("for you: ") && out.contains("task(s) done today"),
        "{out}"
    );
    assert!(h.data.join("day/log-2026-10-16.md").is_file());
    run(&h, &["config", "set", "run_pages", "false"]);
    let out = run(&h, &start);
    for part in ["today:", "for you:", "careerbrew config set"] {
        assert!(out.contains(part), "{part}: {out}");
    }
}

fn web_get(h: &Home, path: &str) -> Value {
    const TOKEN: &str = "synthetic-token-synthetic-token";
    let ctx = careerbrew_vault::transfer::Context::from_env().unwrap();
    let state = State::new(ctx, 8765, Some(TOKEN.to_owned()), h.home.join("dist"));
    let request = Request {
        method: "GET".to_owned(),
        target: path.to_owned(),
        headers: vec![
            ("Host".to_owned(), "127.0.0.1:8765".to_owned()),
            ("X-Careerbrew-Token".to_owned(), TOKEN.to_owned()),
        ],
        http09: false,
    };
    match state.handle(&request, b"") {
        Outcome::Forward(_) => panic!("{path} was forwarded"),
        Outcome::Answer(response) => {
            assert_eq!(response.status, 200, "{path}");
            serde_json::from_slice(&response.body).unwrap()
        }
    }
}

/// The web server reads the process environment, so every web check of this
/// file is in this one test: the plan and done rows with their details, the
/// text of each suggestion, and the goal that only the web app approves.
#[test]
fn the_web_app_explains_rows_and_suggestions_and_approves_a_goal() {
    common::strict_here(FRIDAY_EVENING);
    let tasks = "tasks:\n- id: t001\n  title: Backfill old invoices\n  impact: 3\n  urgency: 3\n  estimate_h: 2.0\n  competencies: [delivery]\n  status: open\n  source: user\n- id: t002\n  title: Ship PROJ-9 retries\n  impact: 3\n  urgency: 3\n  estimate_h: 1.0\n  competencies: [delivery]\n  status: open\n  source: agent\n  added_at: '2026-10-16T09:00'\n  why: from ticket PROJ-9\n  due: '2026-10-30'\n  links: ['https://jira.example.com/browse/PROJ-9']\n";
    let evidence =
        "{\"id\": \"pr:1\", \"kind\": \"commit\", \"url\": \"https://github.example.com/o/r/pull/7\"}\n".to_owned();
    let h = home(
        "daylog-web",
        false,
        &[
            (DAY_FILE, RESULTS.to_owned()),
            ("work/tasks.yaml", tasks.to_owned()),
            ("work/evidence.jsonl", evidence),
            ("work/sources.yaml", JIRA_SOURCE.to_owned()),
        ],
    );
    run(&h, &["work", "project", "add", "billing"]);
    run(&h, &["work", "project", "absorb", "billing", "t002"]);
    run(&h, &["day", "log"]);
    run(&h, &["day", "inbox"]);
    for (key, value) in [
        ("HOME", h.home.as_os_str()),
        (
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(h.data.as_os_str()),
        ),
        ("CAREERBREW_KEY_FILE", std::ffi::OsStr::new(&h.key)),
        ("CAREERBREW_NOW", std::ffi::OsStr::new(FRIDAY_EVENING)),
    ] {
        std::env::set_var(key, value);
    }

    let log: Value = serde_json::from_str(&run(&h, &["__web-daylog"])).unwrap();
    let details = &log["log"]["details"];
    let shipped = &details["done"]["Shipped"][0];
    assert_eq!(shipped["url"], "https://github.example.com/o/r/pull/7");
    assert!(
        shipped["related"].to_string().contains("PROJ-55"),
        "{shipped}"
    );
    assert!(
        shipped["why"]
            .as_str()
            .unwrap()
            .starts_with("Found by the evidence source"),
        "{shipped}"
    );
    assert_eq!(shipped["history"][0]["at"], "2026-10-16T11:00");
    let planned = details["planned"].as_array().unwrap();
    assert_eq!(
        planned.len(),
        log["log"]["planned"].as_array().unwrap().len()
    );
    let row = planned
        .iter()
        .find(|row| row["task"] == "t002")
        .unwrap_or_else(|| panic!("{details}"));
    assert_eq!(row["project"], "billing");
    assert!(row["url"].as_str().unwrap().ends_with("PROJ-9"), "{row}");
    assert!(row["related"].to_string().contains("PROJ-9"), "{row}");
    assert!(
        row["why"].as_str().unwrap().contains("from ticket PROJ-9"),
        "{row}"
    );
    let events: Vec<&Value> = row["history"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| &entry["event"])
        .collect();
    assert_eq!(events, [&json!("added by agent"), &json!("due")]);

    let inbox = web_get(&h, "/api/inbox");
    let items = inbox["inbox"].as_array().unwrap();
    let proposals: Vec<&Value> = items
        .iter()
        .filter(|item| item["type"] == "proposal")
        .collect();
    let of = |kind: &str| {
        *proposals
            .iter()
            .find(|item| item["kind"] == kind)
            .unwrap_or_else(|| panic!("no {kind}: {inbox}"))
    };
    for proposal in &proposals {
        for field in ["what", "why", "accept", "dismiss"] {
            assert!(
                proposal[field]
                    .as_str()
                    .is_some_and(|t| !t.trim().is_empty()),
                "{field}: {proposal}"
            );
        }
    }
    let has = |item: &Value, field: &str, part: &str| {
        assert!(
            item[field].as_str().unwrap().contains(part),
            "{field} {part}: {item}"
        );
    };
    has(of("new-task"), "what", "PROJ-");
    has(of("new-task"), "why", "assigned to you");
    has(of("new-task"), "accept", "Week");
    has(of("task-done"), "why", "Backfill");
    has(of("task-done"), "accept", "done");

    let goal = id_of(of("goal"));
    let refused = common::observe_current(&h, &["day", "accept", &goal], &Side::Native);
    assert_eq!(refused.code, Some(2), "{refused:?}");
    assert!(refused.stdout.contains("web app only"));
    if h.data.join("goals.yaml").exists() {
        assert_eq!(yaml(&h, "goals.yaml")["queue"], json!([]));
    }
    let mut cmd = Command::new(common::BIN);
    cmd.args(["__web-inbox", &format!("/api/inbox/{goal}/accept")]);
    common::base(&mut cmd, &h);
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"{}").unwrap();
    let answer = child.wait_with_output().unwrap();
    assert!(
        answer.status.success() && answer.stdout.starts_with(b"200\n"),
        "{answer:?}"
    );
    assert_eq!(yaml(&h, "goals.yaml")["queue"][0]["kind"], "promotion");
}

/// A run page with no blocker and no table still
/// has its three sections.
#[test]
fn the_web_day_log_reads_the_saved_pm_edits() {
    let edit = r#"{"day":"2026-10-20","saved":"2026-10-20T15:00:00+00:00","via":"web","shown":"Billing: check receipts","body":""}"#;
    let h = home(
        "daylog-pm-edits",
        false,
        &[
            ("day/pm-edits.jsonl", format!("{edit}\n")),
            ("day/pm-resets.json", "{}\n".to_owned()),
        ],
    );
    let log: Value = serde_json::from_str(&run(&h, &["__web-daylog"])).unwrap();
    assert!(log["pm"]["draft"].is_string(), "{log}");
}

#[test]
fn a_page_without_blockers_or_tables_keeps_its_three_sections() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("data")).unwrap();
    std::fs::write(dir.path().join("data/.plaintext"), "").unwrap();
    std::fs::write(dir.path().join("run.log"), "## docs\nall good\n").unwrap();
    let output = Command::new(common::BIN)
        .args(["__report-html", "html", "Quiet run", "run.log", "page.html"])
        .current_dir(dir.path())
        .env_clear()
        .env("HOME", dir.path().join("home"))
        .env(
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(dir.path().join("data")),
        )
        .env("DO_NOT_TRACK", "1")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let page = std::fs::read_to_string(dir.path().join("page.html")).unwrap();
    for want in [
        "href=\"#h-blockers\">Blockers (0)",
        "href=\"#h-next\">Next (",
        "href=\"#h-done\">Done (",
        "No blockers.",
    ] {
        assert!(page.contains(want), "{want}: {page}");
    }
}

/// At 09:00 the day still holds its two tasks, so tomorrow gets the third one.
/// After work hours the unfinished two come first again.
#[test]
fn tomorrow_leaves_out_what_today_still_holds_until_work_ends() {
    let tasks = "tasks:\n\
        - {id: t001, title: Fix the flaky checkout test, impact: 3, urgency: 3, estimate_h: 0.5, competencies: [], status: open, source: user}\n\
        - {id: t002, title: Write the queue design doc, impact: 3, urgency: 3, estimate_h: 1.5, competencies: [design], status: open, source: user}\n\
        - {id: t003, title: Migrate billing jobs, impact: 5, urgency: 3, estimate_h: 6.0, competencies: [], status: open, source: user}\n";
    for (id, now, want) in [
        ("plan-morning", "2026-10-19T09:00:00+00:00", &["t003"][..]),
        (
            "plan-evening",
            "2026-10-19T17:45:00+00:00",
            &["t001", "t002"],
        ),
    ] {
        common::strict_here(now);
        let h = home(id, false, &[("work/tasks.yaml", tasks.to_owned())]);
        run(&h, &["day", "log"]);
        let log = text(&h, "day/log-2026-10-19.md");
        let plan = log
            .split_once("## Plan for 2026-10-20")
            .unwrap_or_else(|| panic!("{log}"))
            .1;
        let plan = plan.split("\n## ").next().unwrap();
        let planned: Vec<&str> = plan
            .lines()
            .filter(|line| line.starts_with("- "))
            .filter_map(|line| {
                ["t001", "t002", "t003"]
                    .into_iter()
                    .find(|id| line.contains(id))
            })
            .collect();
        assert_eq!(planned, want, "{now}: {log}");
    }
}

#[test]
fn history_sums_only_live_ask_counts_in_range() {
    // Intentional Python difference (#55): measured days include numeric ask totals.
    common::strict_here("2026-10-17T16:00:00+00:00");
    let h = home("live-ask-history", false, &[]);
    let log = h.data.join("logs/events.jsonl");
    std::fs::create_dir_all(log.parent().unwrap()).unwrap();
    let row = json!({"event":"work.live.listen","ts":"2026-10-16T10:00:00Z",
        "operator_pointed_asks":1,"already_tracked_asks":1});
    let mut zero = row.clone();
    zero["ts"] = json!("2026-10-17T10:00:00Z");
    zero["operator_pointed_asks"] = json!(0);
    zero["already_tracked_asks"] = json!(0);
    let mut data = format!("{row}\n").into_bytes();
    data.extend_from_slice(b"\xff\n");
    data.extend_from_slice(format!("{row}\n{zero}\n").as_bytes());
    std::fs::write(log, data).unwrap();
    let output = common::native_command(&h, &["day", "history", "--days", "2", "--json"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let view: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(view["days"].as_array().unwrap().len(), 1);
    assert_eq!(view["days"][0]["day"], "2026-10-16");
    assert_eq!(view["days"][0]["asks_only"], true);
    assert!(String::from_utf8_lossy(&output.stderr).contains("incomplete"));
    let result = common::native_command(&h, &["day", "history", "--days", "2"])
        .output()
        .unwrap();
    assert!(result.status.success());
    let text = String::from_utf8(result.stdout).unwrap();
    assert!(text.contains("2026-10-16  asks only"));
    assert!(text.contains("2 operator-pointed asks, 2 already tracked"));
    assert!(text.contains("0 day(s)"));
    assert!(!text.contains("2026-10-17  "));
    assert_eq!(view["days"][0]["operator_pointed_asks"], 2);
    assert_eq!(view["days"][0]["already_tracked_asks"], 2);
}
