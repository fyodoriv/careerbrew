//! `tests/unit/test_regrade_notion.py` without Python: lapses and leeches, the
//! local day, the streak and an empty `CAREERBREW_HOME`. The damaged export
//! cases are in `step_notion_damaged.rs`.
//! FSRS spreads long intervals at random, so no answer is recorded.
mod common;

use chrono::{DateTime, Duration, Utc};
use common::*;
use serde_json::Value;
use std::process::Command;

const PLAIN: (&str, &str) = (".plaintext", "");
const ONE_CARD: (&str, &str) = (
    "tutor/decks/t.yaml",
    "cards:\n- {id: c1, question: q, answer: a, topic: x, tags: []}\n",
);
/// `cards.LEECH_LAPSES`.
const LAPSES: u64 = 8;

fn home(id: &'static str, files: &'static [(&'static str, &'static str)]) -> Home {
    let h = prepare_setup(&Setup {
        id,
        cli: &[],
        files,
    });
    restore(&h);
    h
}

fn start() -> DateTime<Utc> {
    "2026-10-19T13:00:00Z".parse().unwrap()
}

fn run_at(h: &Home, time: DateTime<Utc>, args: &[&str]) -> Observed {
    strict(&time.format("%Y-%m-%dT%H:%M:%S+00:00").to_string());
    observe_current(h, args, &Side::Native)
}

/// Grades a card and returns the saved review row.
fn grade(h: &Home, id: &str, time: DateTime<Utc>, answer: &str) -> Value {
    let seen = run_at(h, time, &["cards", "grade", id, answer]);
    assert_eq!(seen.code, Some(0), "{seen:?}");
    let log = std::fs::read_to_string(h.data.join("tutor/card-reviews.jsonl")).unwrap();
    serde_json::from_str(log.lines().last().unwrap()).unwrap()
}

/// The one-line totals of `cards stats`.
fn totals(h: &Home, time: DateTime<Utc>) -> String {
    let seen = run_at(h, time, &["cards", "stats"]);
    assert_eq!(seen.code, Some(0), "{seen:?}");
    seen.stdout.lines().next().unwrap().to_owned()
}

/// Learns the card again and forgets it, `n` times; returns the last row and
/// the next free time.
fn graduate_and_lapse(h: &Home, n: u64, mut time: DateTime<Utc>) -> (Value, DateTime<Utc>) {
    let mut row = Value::Null;
    for _ in 0..n {
        grade(h, "c1", time, "good");
        time += Duration::days(30);
        grade(h, "c1", time, "good");
        time += Duration::days(60);
        row = grade(h, "c1", time, "again");
        time += Duration::days(1);
    }
    (row, time)
}

#[test]
fn failing_while_learning_is_not_a_lapse() {
    let h = home("map-cards-learning", &[PLAIN, ONE_CARD]);
    let mut time = start();
    for _ in 0..LAPSES + 2 {
        let row = grade(&h, "c1", time, "again");
        assert_eq!(row["leech"], false, "{row}");
        assert_eq!(row["lapses"], 0, "{row}");
        time += Duration::minutes(1);
    }
    let totals = totals(&h, time);
    assert!(totals.ends_with("leeches 0"), "{totals}");
}

#[test]
fn a_leech_is_suspended_and_unsuspend_gives_room() {
    let h = home("map-cards-leech", &[PLAIN, ONE_CARD]);
    let (row, time) = graduate_and_lapse(&h, LAPSES, start());
    assert_eq!(row["leech"], true, "{row}");
    assert_eq!(row["lapses"], LAPSES, "{row}");
    let refused = run_at(&h, time, &["cards", "grade", "c1", "good"]);
    assert_ne!(refused.code, Some(0), "{refused:?}");
    assert!(refused.stdout.contains("suspended"), "{refused:?}");
    let freed = run_at(&h, time, &["cards", "unsuspend", "c1"]);
    assert_eq!(freed.code, Some(0), "{freed:?}");
    let (row, _) = graduate_and_lapse(&h, 1, time);
    assert_eq!(row["lapses"], LAPSES + 1, "{row}");
    assert_eq!(row["leech"], false, "half the threshold first: {row}");
}

#[test]
fn today_is_the_local_day() {
    let mut h = home(
        "map-cards-zone",
        &[PLAIN, ("settings.yaml", "cards_new_per_day: 3\n")],
    );
    with_env(&mut h, "TZ", "Etc/GMT+4");
    let queue = |h: &Home, time| -> Vec<Value> {
        let seen = run_at(h, time, &["cards", "next", "--json"]);
        assert_eq!(seen.code, Some(0), "{seen:?}");
        serde_json::from_str::<Value>(&seen.stdout).unwrap()["cards"]
            .as_array()
            .unwrap()
            .clone()
    };
    // 19:30 at UTC-4.
    let evening: DateTime<Utc> = "2026-10-19T23:30:00Z".parse().unwrap();
    let first = queue(&h, evening);
    assert_eq!(first.len(), 3, "{first:?}");
    for card in &first {
        grade(&h, card["id"].as_str().unwrap(), evening, "good");
    }
    // 20:30 at UTC-4: the next day in UTC, the same day here.
    let later = evening + Duration::hours(1);
    let second = queue(&h, later);
    assert!(second.iter().all(|c| c["mode"] == "review"), "{second:?}");
    let totals = totals(&h, later);
    assert!(totals.contains("reviewed today 3 "), "{totals}");
    assert!(totals.contains("streak 1 d"), "{totals}");
}

#[test]
fn the_streak_counts_yesterday_until_today_has_a_review() {
    let h = home("map-cards-streak", &[PLAIN, ONE_CARD]);
    grade(&h, "c1", start(), "good");
    let totals = totals(&h, start() + Duration::days(1));
    assert!(totals.contains("reviewed today 0 "), "{totals}");
    assert!(totals.contains("streak 1 d"), "{totals}");
}

#[test]
fn an_empty_careerbrew_home_is_an_error_not_the_real_data() {
    let h = home("map-cards-empty-home", &[PLAIN, ONE_CARD]);
    let mut command = Command::new(BIN);
    base(&mut command, &h);
    command.env("CAREERBREW_HOME", "").args(["cards", "stats"]);
    let done = command.output().unwrap();
    let said = [done.stdout, done.stderr].concat();
    let said = String::from_utf8_lossy(&said);
    assert!(!done.status.success(), "{said}");
    assert!(said.contains("set CAREERBREW_HOME"), "{said}");
}
