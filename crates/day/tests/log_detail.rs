//! Each expected value is what the pinned Python `day/log.py`,
//! `day/pm_promises.py` or `work/priorities.py` returned for the same
//! synthetic input (#1073). Record `fixtures/log_detail.json` again:
//! `uv run python tests/oracles/record_day_log.py`.
use careerbrew_day::log_detail::{self, Group};
use careerbrew_day::pm_text::Ticket;
use careerbrew_day::promises::view;
use chrono::{Datelike, NaiveDate};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

fn recorded() -> Value {
    serde_json::from_str(include_str!("fixtures/log_detail.json")).unwrap()
}

fn cases(name: &str) -> Vec<Value> {
    let cases = recorded()[name].as_array().unwrap().clone();
    assert!(!cases.is_empty(), "no {name} cases");
    cases
}

/// Every recorded case of `name`: `got` returns None where Rust refuses,
/// which must be exactly where Python raised.
fn replay(name: &str, got: impl Fn(&Value) -> Option<Value>) {
    for case in cases(name) {
        let input = &case["input"];
        assert_eq!(got(input).as_ref(), case.get("want"), "{name}: {input}");
    }
}

/// Inputs Python answers and Rust leaves to Python.
fn handed_over(name: &str, got: impl Fn(&Value) -> Option<Value>) {
    for case in cases(name) {
        assert!(case.get("want").is_some(), "{name}: {case}");
        assert_eq!(got(&case["input"]), None, "{name}: {case}");
    }
}

fn str_of(value: &Value) -> &str {
    value.as_str().unwrap()
}

fn ranked() -> Vec<Value> {
    recorded()["ranked"].as_array().unwrap().clone()
}

#[test]
fn done_rows_name_their_source_like_python() {
    let ranked = ranked();
    replay("done_detail", |input| {
        let links: BTreeMap<String, String> = serde_json::from_value(input[2].clone()).unwrap();
        Some(log_detail::done_detail(
            &input[0],
            str_of(&input[1]),
            &links,
            &ranked,
        ))
    });
}

#[test]
fn plan_rows_and_web_links_read_like_python() {
    let ranked = ranked();
    let plan = |input: &Value| {
        let of = input[1].as_object().unwrap();
        log_detail::plan_detail(&input[0], of, str_of(&input[2]), &ranked).ok()
    };
    replay("plan_detail", plan);
    handed_over("plan_detail_python_only", plan);
    replay("web_url", |input| {
        Some(json!(log_detail::web_url(&input[0])))
    });
}

#[test]
fn owner_notes_read_like_python() {
    let why = |input: &Value| {
        let tasks = input[1]
            .as_array()
            .unwrap()
            .iter()
            .map(|task| (!task.is_null()).then_some(task))
            .collect::<Vec<_>>();
        let rank: BTreeMap<String, i64> = serde_json::from_value(input[2].clone()).unwrap();
        log_detail::why(str_of(&input[0]), &tasks, &rank)
            .ok()
            .map(|note| json!(note))
    };
    replay("why", why);
    handed_over("why_python_only", why);
}

#[test]
fn a_pm_line_reads_like_python() {
    let ticket = Ticket::new(&[], &[]);
    replay("line", |input| {
        let strings = |key: &str| serde_json::from_value(input[1][key].clone()).unwrap();
        let group = Group {
            done: input[1]["done"].as_array().unwrap().clone(),
            next: strings("next"),
            late: strings("late"),
            impact: strings("impact"),
        };
        log_detail::line(str_of(&input[0]), &group, &ticket)
            .ok()
            .map(|line| json!(line))
    });
}

// The only test here that reads a data root, so it owns the environment.
#[test]
fn yesterdays_promises_read_like_python() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("data");
    std::env::set_var("HOME", temp.path());
    std::env::set_var("CAREERBREW_HOME", &root);
    std::env::set_var("CAREERBREW_KEY_FILE", temp.path().join("backup.key"));
    std::env::set_var("CAREERBREW_EVENTS", "off");
    std::env::set_var("CAREERBREW_ENCRYPT", "off");
    std::fs::create_dir_all(root.join("work")).unwrap();
    std::fs::create_dir_all(root.join("day")).unwrap();
    let sent = root.join("day/pm-sent-2026-11-04.md");
    let day = NaiveDate::from_ymd_opt(2026, 11, 5).unwrap();
    let works = |date: NaiveDate| date.weekday().num_days_from_monday() < 5;
    for case in cases("view") {
        let input = &case["input"];
        std::fs::write(root.join("work/projects.yaml"), str_of(&input[0])).unwrap();
        match input[1].as_str() {
            Some(text) => std::fs::write(&sent, text).unwrap(),
            None => {
                let _ = std::fs::remove_file(&sent);
            }
        }
        let live: BTreeSet<String> = serde_json::from_value(input[2].clone()).unwrap();
        let seen = view::view(&root, day, &works, &live).unwrap();
        assert_eq!(seen, case["want"], "{input}");
        assert_eq!(
            json!(view::report_lines(&root, day, &works).unwrap()),
            case["report_lines"],
            "{input}"
        );
        let public = view::public(seen);
        assert_eq!(public, case["public"], "{input}");
        for row in public["items"].as_array().unwrap() {
            for key in ["title", "project", "session_project"] {
                assert_eq!(row.get(key), None, "{input}");
            }
        }
    }
}
