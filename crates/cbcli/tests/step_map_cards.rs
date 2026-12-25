//! Recorded scenarios for `tests/unit/test_regrade_notion.py`: lapses and
//! leeches, the local day, the streak, and an empty `CAREERBREW_HOME`.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
#[allow(dead_code)]
#[path = "common/seed.rs"]
mod seed;

use chrono::{DateTime, Duration, Utc};
use common::*;
use oracle::{assert_same, prepare_setup};
use std::process::Command;

const PLAIN: (&str, &str) = (".plaintext", "");
const ONE_CARD: (&str, &str) = (
    "tutor/decks/t.yaml",
    "cards:\n- id: c1\n  question: q\n  answer: a\n  topic: x\n  tags: []\n",
);
const FIVE_CARDS: (&str, &str) = (
    "tutor/decks/t.yaml",
    "cards:\n- {id: c0, question: q, answer: a, topic: x, tags: []}\n- {id: c1, question: q, answer: a, topic: x, tags: []}\n- {id: c2, question: q, answer: a, topic: x, tags: []}\n- {id: c3, question: q, answer: a, topic: x, tags: []}\n- {id: c4, question: q, answer: a, topic: x, tags: []}\n",
);
/// `cards.LEECH_LAPSES`.
const LAPSES: usize = 8;

fn home(id: &'static str, files: &'static [(&'static str, &'static str)]) -> Home {
    prepare_setup(&Setup {
        id,
        cli: &[],
        files,
    })
}

fn at(time: DateTime<Utc>) {
    strict(&time.format("%Y-%m-%dT%H:%M:%S+00:00").to_string());
}

fn start() -> DateTime<Utc> {
    "2026-10-19T13:00:00Z".parse().unwrap()
}

/// Compares one command and keeps its result as the next command's start.
fn step(h: &Home, args: &[&str]) {
    assert_same(h, args, true, &args.join(" "));
    seed::snapshot(h);
}

fn grade(h: &Home, id: &str, time: DateTime<Utc>, answer: &str) {
    at(time);
    step(h, &["cards", "grade", id, answer]);
}

/// Learns the card again and forgets it, `n` times; returns the next free time.
fn graduate_and_lapse(h: &Home, n: usize, mut time: DateTime<Utc>) -> DateTime<Utc> {
    for _ in 0..n {
        grade(h, "c1", time, "good");
        time += Duration::days(30);
        grade(h, "c1", time, "good");
        time += Duration::days(60);
        grade(h, "c1", time, "again");
        time += Duration::days(1);
    }
    time
}

#[test]
fn failing_while_learning_is_not_a_lapse() {
    at(start());
    let h = home("map-cards-learning", &[PLAIN, ONE_CARD]);
    let mut time = start();
    for _ in 0..LAPSES + 2 {
        grade(&h, "c1", time, "again");
        time += Duration::minutes(1);
    }
    step(&h, &["cards", "stats", "--json"]);
}

#[test]
fn a_leech_is_suspended_and_unsuspend_gives_room() {
    at(start());
    let h = home("map-cards-leech", &[PLAIN, ONE_CARD]);
    let time = graduate_and_lapse(&h, LAPSES, start());
    grade(&h, "c1", time, "good");
    step(&h, &["cards", "unsuspend", "c1"]);
    graduate_and_lapse(&h, 1, time);
    step(&h, &["cards", "stats", "--json"]);
}

#[test]
fn today_is_the_local_day() {
    let evening: DateTime<Utc> = "2026-10-19T23:30:00Z".parse().unwrap();
    at(evening);
    let mut h = home(
        "map-cards-zone",
        &[
            PLAIN,
            FIVE_CARDS,
            ("settings.yaml", "cards_new_per_day: 3\n"),
        ],
    );
    with_env(&mut h, "TZ", "Etc/GMT+4");
    step(&h, &["cards", "next", "--json"]);
    for id in ["c0", "c1", "c2"] {
        grade(&h, id, evening, "good");
    }
    // 20:30 at UTC-4: the next day in UTC, the same day here.
    at(evening + Duration::hours(1));
    step(&h, &["cards", "next", "--json"]);
    step(&h, &["cards", "stats", "--json"]);
}

#[test]
fn the_streak_counts_yesterday_until_today_has_a_review() {
    at(start());
    let h = home("map-cards-streak", &[PLAIN, ONE_CARD]);
    grade(&h, "c1", start(), "good");
    at(start() + Duration::days(1));
    step(&h, &["cards", "stats", "--json"]);
}

#[test]
fn an_empty_careerbrew_home_is_an_error_not_the_real_data() {
    at(start());
    let h = home("map-cards-empty-home", &[PLAIN, ONE_CARD]);
    restore(&h);
    let mut command = Command::new(BIN);
    base(&mut command, &h);
    command.env("CAREERBREW_HOME", "").args(["cards", "stats"]);
    let done = command.output().unwrap();
    let said = [done.stdout, done.stderr].concat();
    let said = String::from_utf8_lossy(&said);
    assert!(!done.status.success(), "{said}");
    assert!(said.contains("CAREERBREW_HOME is set but empty"), "{said}");
}

/// A manifest that counts nothing, a job with no valid date and a job with no
/// title: the ledger refuses a damaged export, and nothing is saved.
#[test]
fn a_damaged_notion_export_is_refused_unwritten() {
    at(start());
    let h = home("map-cards-damaged-export", &[PLAIN]);
    let fixture = repo().join("tests/fixtures/notion-bundle");
    let jobs = std::fs::read_to_string(fixture.join("jobs.json")).unwrap();
    let edited = |row: usize, key: &str, value: Option<&str>| {
        let mut rows: serde_json::Value = serde_json::from_str(&jobs).unwrap();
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
    for (case, name, text) in damaged {
        let bundle = h.home.join(case);
        std::fs::create_dir_all(&bundle).unwrap();
        for entry in std::fs::read_dir(&fixture).unwrap() {
            let entry = entry.unwrap();
            std::fs::copy(entry.path(), bundle.join(entry.file_name())).unwrap();
        }
        std::fs::write(bundle.join(name), text).unwrap();
        if case == "no-counts" {
            std::fs::remove_file(bundle.join("stories.json")).unwrap();
        }
        let args = ["import", "notion", bundle.to_str().unwrap()];
        assert_refused_unwritten(&h, &args, case);
    }
}
