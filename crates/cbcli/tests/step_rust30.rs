//! The `rust-30` native handler (`work growth`, US-133). The report, the idea
//! and the evening counts live only in Rust, so these cases check the native
//! output, not a Python twin. Route key: "work.growth".
mod common;
use common::{observe, observe_current, prepare_setup, strict, Home, Observed, Setup, Side};

const NOW: &str = "2026-11-20T09:00:00";
const CORPORATE: (&str, &str) = ("machine.yaml", "role: corporate\n");
const GOAL: (&str, &str) = (
    "goals.yaml",
    "queue:\n- id: g1\n  kind: grow\n  title: Grow into AI engineering\n  topics: [ai engineering]\n  minutes_per_day: 30\n  set_at: '2026-10-01T09:00:00+00:00'\n",
);
const TASKS: (&str, &str) = (
    "work/tasks.yaml",
    "tasks:\n- {id: t001, title: Add LLM timeouts and retries, status: done, actual_h: 1.0, done_at: '2026-11-20T08:00:00'}\n- {id: t002, title: Fix the login redirect, status: done, actual_h: 3.0, done_at: '2026-11-20T08:00:00'}\n- {id: t003, title: Add vector search to the docs, status: open, estimate_h: 2.0}\n- {id: t004, title: Rename a table, status: open, estimate_h: 2.0}\n",
);

fn home(id: &'static str, files: &'static [(&'static str, &'static str)]) -> Home {
    strict(NOW);
    prepare_setup(&Setup {
        id,
        cli: &[],
        files,
    })
}

fn served(home: &Home, args: &[&str]) -> Observed {
    let got = observe_current(home, args, &Side::Native);
    assert_eq!(got.code, Some(0), "{args:?}: {}", got.stdout);
    got
}

fn has(text: &str, parts: &[&str]) {
    for part in parts {
        assert!(text.contains(part), "missing {part:?} in {text}");
    }
}

/// `work growth --json` on the home as it was built.
fn json(home: &Home) -> String {
    observe(home, &["work", "growth", "--json"], &Side::Native).stdout
}

#[test]
fn without_a_goal_it_only_names_the_command_that_sets_one() {
    let home = home("growth-none", &[CORPORATE]);
    has(
        &json(&home),
        &["{\"goal\": null, \"suggest\": \"careerbrew goals set"],
    );
    has(
        &served(&home, &["work", "growth"]).stdout,
        &["No growth goal yet"],
    );
    let idea = served(&home, &["work", "growth", "--propose"]);
    has(&idea.stdout, &["no new growth idea today"]);
    let recorded = served(&home, &["work", "growth", "--record-day"]);
    assert!(!recorded.files.iter().any(|f| f.starts_with("growth/")));
}

#[test]
fn a_goal_gives_the_share_the_moves_and_the_lane() {
    let home = home("growth-goal", &[CORPORATE, GOAL, TASKS]);
    let report = json(&home);
    has(
        &report,
        &[
            "\"now\": 25, \"now_why\": null, \"open\": 50, \"open_why\": null, \"target\": 20",
            "\"id\": \"t003\", \"area\": \"retrieval\"",
            "\"area\": \"python\", \"move\"",
            "\"lane\": {\"id\": \"ai-lessons\", \"title\": \"AI lessons\", \"minutes\": 30",
        ],
    );
    assert!(!report.contains("Add vector search"), "no task title");
    has(
        &served(&home, &["work", "growth"]).stdout,
        &["25%; target 20%", "Next moves:"],
    );
}

#[test]
fn one_idea_a_day_waits_in_the_inbox_and_the_day_keeps_counts() {
    let home = home("growth-keep", &[CORPORATE, GOAL, TASKS]);
    json(&home);
    let first = served(&home, &["work", "growth", "--propose"]);
    has(&first.stdout, &["proposed t005:", "waits in your inbox"]);
    assert!(first.files.iter().any(|f| f.starts_with("day/inbox.json ")));
    has(
        &first.events.join("\n"),
        &["growth.idea", "day.inbox.suggest"],
    );
    let again = served(&home, &["work", "growth", "--propose"]);
    has(&again.stdout, &["no new growth idea today"]);
    served(&home, &["work", "growth", "--record-day"]);
    let twice = served(&home, &["work", "growth", "--record-day"]);
    assert!(twice
        .files
        .iter()
        .any(|f| f.starts_with("growth/days.jsonl ")));
    has(&twice.events.join("\n"), &["growth.day"]);
    has(
        &served(&home, &["work", "growth"]).stdout,
        &["by week, last 4: 0/0, 0/0, 0/0, 1/4"],
    );
}

/// Every growth key the work-day skill and `/work` name is in the real report.
#[test]
fn the_keys_the_agent_docs_name_are_in_the_report() {
    let home = home("growth-keys", &[CORPORATE, GOAL, TASKS]);
    let report: serde_json::Value = serde_json::from_str(&json(&home)).unwrap();
    let roots = ["share.", "tasks[", "moves[", "push.", "lane."];
    let mut named = 0;
    for doc in ["commands/work.md", "skills/careerbrew-work-day/SKILL.md"] {
        let text = std::fs::read_to_string(common::repo().join(doc)).unwrap();
        for span in text.split('`').skip(1).step_by(2) {
            if roots.iter().any(|root| span.starts_with(root)) {
                let pointer = format!("/{}", span.replace('[', ".").replace(']', ""));
                let found = report.pointer(&pointer.replace('.', "/"));
                assert!(found.is_some(), "{doc}: `{span}`");
                named += 1;
            }
        }
    }
    assert!(named >= 8, "the docs name the growth keys: {named}");
}
