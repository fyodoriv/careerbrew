//! Recorded Python answers for the day log rows of the unit test map (#2088).
mod common;
#[allow(dead_code)]
#[path = "common/oracle.rs"]
mod oracle;
#[path = "common/seed.rs"]
pub mod seed;

use common::{Home, Setup};
use serde_json::Value;

const FRIDAY: &str = "2026-10-16T16:00:00";
const FRIDAY_EVENING: &str = "2026-10-16T17:45:00";
const RESULTS: &str = concat!(
    "{\"id\": \"pr:1\", \"at\": \"2026-10-16T11:00\", \"kind\": \"pr\", \"title\": \"Backfill old invoices for PROJ-55\", \"source\": \"evidence\", \"origin\": \"user\"}\n",
    "{\"id\": \"meeting:1\", \"at\": \"2026-10-16T10:00\", \"kind\": \"meeting\", \"title\": \"Billing sync\", \"source\": \"calendar\", \"origin\": \"user\"}\n",
);

/// One open task per (title, estimate in hours, impact).
fn tasks(rows: &[(&str, &str, u8)]) -> String {
    let mut text = String::from("tasks:\n");
    for (n, (title, hours, impact)) in rows.iter().enumerate() {
        text.push_str(&format!(
            "- id: t{:03}\n  title: {title}\n  impact: {impact}\n  urgency: 3\n  estimate_h: {hours}\n  competencies: []\n  status: open\n  source: user\n",
            n + 1
        ));
    }
    text
}

fn home(id: &'static str, files: &[(&'static str, String)]) -> Home {
    let mut all = vec![(".plaintext", ""), ("settings.yaml", "timezone: Etc/UTC\n")];
    for (name, text) in files {
        all.push((*name, text.clone().leak()));
    }
    let mut home = oracle::prepare_setup(&Setup {
        id,
        cli: &[],
        files: all.leak(),
    });
    common::native_checkout(&mut home);
    home
}

/// Runs one command in both programs and keeps the result for the next one.
fn step(home: &Home, args: &[&str]) -> String {
    let label = args.join(" ");
    let (got, _) = oracle::compare_live(home, args, true, &label);
    assert_eq!(got.code, Some(0), "{label}: {got:?}");
    seed::snapshot(home);
    got.stdout
}

/// A command both programs refuse with the same words.
fn refused(home: &Home, args: &[&str]) {
    let label = args.join(" ");
    let (got, _) = oracle::compare_live(home, args, true, &label);
    assert_ne!(got.code, Some(0), "{label}: {got:?}");
    seed::snapshot(home);
}

fn read(home: &Home, name: &str) -> String {
    std::fs::read_to_string(home.data.join(name)).unwrap_or_default()
}

fn open_items(home: &Home, kind: &str) -> Vec<Value> {
    let inbox: Value = serde_json::from_str(&read(home, "day/inbox.json")).unwrap();
    inbox["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| item["kind"] == kind && item["status"] == "open")
        .cloned()
        .collect()
}

/// test_daylog.py: Friday's log groups the done work and plans Monday.
#[test]
fn the_log_groups_today_and_plans_the_next_workday() {
    common::strict_here(FRIDAY_EVENING);
    let home = home(
        "log-friday",
        &[
            ("day/2026-10-16.jsonl", RESULTS.to_owned()),
            (
                "work/tasks.yaml",
                tasks(&[("Write the queue design doc", "1.0", 3)]),
            ),
        ],
    );
    step(&home, &["day", "log"]);
    let log = read(&home, "day/log-2026-10-16.md");
    for part in [
        "## Done today",
        "Backfill old invoices for PROJ-55",
        "Billing sync",
        "2026-10-19",
        "Write the queue design doc",
    ] {
        assert!(log.contains(part), "{part}: {log}");
    }
}

/// A job-hunt row, a kind careerbrew does not know and a row with no title
/// never reach the log, and the inbox still builds.
#[test]
fn job_hunt_and_unknown_rows_never_reach_the_log() {
    common::strict_here(FRIDAY);
    let rows = String::from(RESULTS)
        + "{\"id\": \"mail:1\", \"at\": \"2026-10-16T12:00\", \"kind\": \"mail-interview\", \"title\": \"Onsite with OtherCo\", \"source\": \"mail\", \"origin\": \"user\"}\n"
        + "{\"id\": \"x:1\", \"at\": \"2026-10-16T12:30\", \"kind\": \"mystery\", \"title\": \"Something odd\", \"source\": \"x\", \"origin\": \"user\"}\n";
    let home = home("log-hunt", &[("day/2026-10-16.jsonl", rows)]);
    step(&home, &["day", "log"]);
    let log = read(&home, "day/log-2026-10-16.md");
    assert!(log.contains("Billing sync"), "{log}");
    assert!(!log.contains("OtherCo"), "{log}");
    step(&home, &["day", "inbox"]);
}

/// A task that today's plan holds is not planned again for tomorrow, also
/// when it is the next step of a project.
#[test]
fn an_empty_plan_for_tomorrow_says_today_holds_every_task() {
    common::strict_here("2026-10-19T09:00:00");
    let project = "projects:\n  checkout: {incarnation_id: '44444444444444444444444444444444', \
        created_at: '2026-10-01T10:00:00+00:00', memory: '', sources: [], tasks: [t001]}\n";
    let home = home(
        "log-held",
        &[
            (
                "work/tasks.yaml",
                tasks(&[("Fix the flaky checkout test", "0.5", 3)]),
            ),
            ("work/projects.yaml", project.to_owned()),
        ],
    );
    step(&home, &["day", "log"]);
    let log = read(&home, "day/log-2026-10-19.md");
    assert!(
        log.contains("Nothing left for 2026-10-20: today's plan holds every open task."),
        "{log}"
    );
}

/// The log of a day that is over plans its next workday in full.
#[test]
fn a_past_day_log_plans_its_next_workday_in_full() {
    common::strict_here("2026-10-21T09:00:00");
    let home = home(
        "log-past",
        &[
            ("day/2026-10-16.jsonl", RESULTS.to_owned()),
            (
                "work/tasks.yaml",
                tasks(&[("Fix the flaky checkout test", "0.5", 3)]),
            ),
        ],
    );
    step(&home, &["day", "log", "--date", "2026-10-16"]);
    let log = read(&home, "day/log-2026-10-16.md");
    assert!(log.contains("Fix the flaky checkout test"), "{log}");
}

/// A competency question names the ids, an old open question gets the new
/// text, and the answer lands on the task.
#[test]
fn a_competency_question_lists_the_ids_and_takes_the_answer() {
    common::strict_here(FRIDAY);
    let home = home(
        "log-competency",
        &[(
            "work/tasks.yaml",
            tasks(&[("Fix the flaky checkout test", "0.5", 3)]),
        )],
    );
    let ids = "collaboration, delivery, design, impact, leadership, ownership, quality";
    step(&home, &["day", "inbox"]);
    let question = open_items(&home, "competency").remove(0);
    assert!(
        question["text"].as_str().unwrap().contains(ids),
        "{question}"
    );
    let old = read(&home, "day/inbox.json").replace(ids, "ids");
    std::fs::write(home.data.join("day/inbox.json"), old).unwrap();
    seed::snapshot(&home);
    step(&home, &["day", "inbox"]);
    let question = open_items(&home, "competency").remove(0);
    assert!(
        question["text"].as_str().unwrap().contains(ids),
        "{question}"
    );
    let id = question["id"].as_str().unwrap().to_owned();
    refused(&home, &["day", "answer", &id, "telepathy"]);
    step(&home, &["day", "answer", &id, "quality, delivery"]);
    let saved = read(&home, "work/tasks.yaml");
    assert!(
        saved.contains("quality") && saved.contains("delivery"),
        "{saved}"
    );
}

/// The goal suggestion is approved in the web app only.
#[test]
fn a_goal_suggestion_needs_the_web_app() {
    common::strict_here(FRIDAY);
    let home = home("log-goal", &[("day/2026-10-16.jsonl", RESULTS.to_owned())]);
    step(&home, &["day", "inbox"]);
    let goal = open_items(&home, "goal").remove(0);
    refused(&home, &["day", "accept", goal["id"].as_str().unwrap()]);
    assert_eq!(open_items(&home, "goal").len(), 1);
}

/// `config set` checks the value and the key, and `unset` brings the default
/// back.
#[test]
fn config_checks_what_it_saves() {
    common::strict_here(FRIDAY);
    let home = home("log-config", &[]);
    step(&home, &["config", "set", "work_end", "18:00"]);
    assert!(read(&home, "settings.yaml").contains("18:00"));
    refused(&home, &["config", "set", "work_end", "25:00"]);
    refused(&home, &["config", "set", "nope", "1"]);
    step(&home, &["config", "unset", "work_end"]);
    assert!(!read(&home, "settings.yaml").contains("work_end"));
    step(&home, &["config", "set", "pm_email", "pm@example.com"]);
    refused(&home, &["config", "set", "pm_email", "not-an-email"]);
}

const DAY_END: &str = "2026-10-29T17:40:00+00:00";
const CANARY: &str = "zq-endofday-canary-5";

fn ended(id: &'static str) -> Home {
    let settings =
        "timezone: Etc/UTC\nwork_end: '17:30'\nwork_wrap_minutes: 30\nrun_pages: false\n";
    let draft = format!("Daily update: {CANARY} shipped.");
    home(
        id,
        &[
            ("settings.yaml", settings.to_owned()),
            ("day/pm-2026-10-29.md", draft),
        ],
    )
}

/// test_issue_265.py: `day end` shows the owner's edited draft as edited and
/// prints no draft text for an agent; a second end of day adds nothing.
#[test]
fn day_end_prints_counts_not_the_draft() {
    common::strict_here(DAY_END);
    let home = ended("end-draft");
    let said = step(&home, &["day", "end"]);
    assert!(!said.contains(CANARY), "{said}");
    assert!(
        said.contains("careerbrew open --view dashboard") && said.contains("end of day:"),
        "{said}"
    );
    let again = step(&home, &["day", "end", "--json"]);
    let data: Value = serde_json::from_str(&again).unwrap();
    assert_eq!(data["pm"]["edited"], true, "{again}");
    assert!(!again.contains(CANARY), "{again}");
}

/// The open questions go into the handoff, and a loop only the agent can
/// stop is named with its stop command.
#[test]
fn day_end_hands_off_questions_and_names_loops() {
    common::strict_here(DAY_END);
    let home = ended("end-handoff");
    step(
        &home,
        &[
            "day",
            "question",
            "add",
            "/review-prs",
            "Is the deploy done?",
            "--recheck",
            "https://example.com/deploys/1",
        ],
    );
    step(
        &home,
        &[
            "day",
            "handoff",
            "add",
            "waiting",
            "Waiting on the design review",
        ],
    );
    step(
        &home,
        &["day", "loop", "add", "--kind", "cron", "--id", "cron-1"],
    );
    let (got, _) = oracle::compare_live(&home, &["day", "end"], true, "day end with a loop");
    assert_eq!(got.code, Some(1), "{got:?}");
    assert!(
        got.stdout.contains("careerbrew day loop stop --id cron-1"),
        "{got:?}"
    );
    seed::snapshot(&home);
    let handoff = read(&home, "day/handoff-2026-10-29.json");
    assert!(
        handoff.contains("deploys/1") && handoff.contains("design review"),
        "{handoff}"
    );
}
