//! `tests/unit/test_regrade_notion.py` without Python: lapses and leeches, the
//! local day, the streak, an empty `CAREERBREW_HOME` and a damaged export.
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
        serde_json::from_str(&seen.stdout).unwrap()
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

/// A manifest that counts nothing, a job with no valid date and a job with no
/// title: the ledger refuses a damaged export, and nothing is saved.
#[test]
fn a_damaged_notion_export_is_refused_unwritten() {
    let h = home("map-cards-damaged-export", &[PLAIN]);
    let fixture = repo().join("tests/fixtures/notion-bundle");
    let jobs = std::fs::read_to_string(fixture.join("jobs.json")).unwrap();
    let edited = |row: usize, key: &str, value: Option<&str>| {
        let mut rows: Value = serde_json::from_str(&jobs).unwrap();
        let fields = rows[row].as_object_mut().unwrap();
        match value {
            Some(value) => fields.insert(key.into(), value.into()),
            None => fields.remove(key),
        };
        rows.to_string()
    };
    let damaged = [
        ("no-counts", "manifest.json", r#"{"counts": {}}"#.to_owned()),
        (
            "bad-date",
            "jobs.json",
            edited(2, "created", Some("garbage")),
        ),
        ("no-title", "jobs.json", edited(1, "title", None)),
    ];
    // Every run restores the home from this copy.
    let saved = h.home.parent().unwrap().with_file_name("snap").join("home");
    for (case, name, text) in damaged {
        let bundle = saved.join(case);
        std::fs::create_dir_all(&bundle).unwrap();
        for entry in std::fs::read_dir(&fixture).unwrap() {
            let entry = entry.unwrap();
            std::fs::copy(entry.path(), bundle.join(entry.file_name())).unwrap();
        }
        std::fs::write(bundle.join(name), text).unwrap();
        if case == "no-counts" {
            std::fs::remove_file(bundle.join("stories.json")).unwrap();
        }
        let live = h.home.join(case);
        let args = ["import", "notion", "--dir", live.to_str().unwrap()];
        assert_refused_unwritten(&h, &args, case);
    }
}
