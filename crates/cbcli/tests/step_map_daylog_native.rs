//! Native proofs for the `test_daylog.py` rows of the unit test map (#2088).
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
            ("work/sources.yaml", JIRA_SOURCE.to_owned()),
        ],
    );
    run(&h, &["day", "inbox"]);
    let done = id_of(&item(&h, "task-done"));
    run(&h, &["day", "accept", &done]);
    assert!(text(&h, "work/tasks.yaml").contains("status: done"));
    let new = id_of(&item(&h, "new-task"));
    run(&h, &["day", "accept", &new]);
    let tasks = text(&h, "work/tasks.yaml");
    assert!(tasks.contains("PROJ-"), "{tasks}");
    run(&h, &["day", "inbox"]);
    assert!(open_items(&h).iter().all(|i| i["id"] != done.as_str()));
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
    let answer = |kind: &str, value: &str| {
        let id = id_of(&item(&h, kind));
        run(&h, &["day", "answer", &id, value]);
    };
    answer("impact", "cut invoice time from 4 h to 10 min");
    assert!(text(&h, "work/evidence.jsonl").contains("4 h to 10 min"));
    answer("project", "billing");
    assert!(text(&h, "work/projects.yaml").contains("PROJ-55"));
    answer("competency", "delivery");
    assert!(text(&h, "work/tasks.yaml").contains("delivery"));
    answer("memory", "work/billing.md");
    assert!(text(&h, "work/projects.yaml").contains("work/billing.md"));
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

/// The first object below `value` that holds `key`.
fn find<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    match value {
        Value::Object(map) => map
            .get(key)
            .or_else(|| map.values().find_map(|inner| find(inner, key))),
        Value::Array(list) => list.iter().find_map(|inner| find(inner, key)),
        _ => None,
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
        ("CAREERBREW_HOME", h.data.as_os_str()),
        ("CAREERBREW_KEY_FILE", std::ffi::OsStr::new(&h.key)),
        ("CAREERBREW_NOW", std::ffi::OsStr::new(FRIDAY_EVENING)),
    ] {
        std::env::set_var(key, value);
    }

    let log: Value = serde_json::from_str(&run(&h, &["__web-daylog"])).unwrap();
    let details = find(&log, "details").unwrap_or_else(|| panic!("{log}"));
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
    assert_ne!(refused.code, Some(0), "{refused:?}");
    assert!(!text(&h, "goals.yaml").contains("promotion"));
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
    let goals = text(&h, "goals.yaml");
    assert!(goals.contains("kind: promotion"), "{goals}");
}

/// `test_day_sessions_page.py`: a run page with no blocker and no table still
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
        .env("CAREERBREW_HOME", dir.path().join("data"))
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
