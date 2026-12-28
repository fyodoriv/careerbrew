//! `GET /api/study`: the study numbers of the Practice page (#539), from the
//! stored cards and card reviews. Synthetic data only.

mod common;

#[path = "common/web.rs"]
mod web;

use common::{with_env, Home};
use serde_json::{json, Value};
use std::io::Write;
use web::{ask, command, home, serve, token, Reply, NOW, TOKEN};

const DECK: &str = "cards:
- {id: a1, question: first arrays question, answer: a, topic: arrays, tags: []}
- {id: a2, question: second arrays question, answer: a, topic: arrays, tags: []}
- {id: b1, question: graphs question, answer: a, topic: graphs, tags: []}
";
const LOG: &str = "tutor/card-reviews.jsonl";

fn put(home: &Home, name: &str, text: &str) {
    let path = home.data.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn prepared() -> Home {
    let mut home = home("");
    with_env(&mut home, "TZ", "Etc/UTC");
    home
}

fn get(home: &Home) -> Reply {
    let server = serve(home, NOW);
    ask(&server, "GET", "/api/study", &[token(TOKEN)], "")
}

/// Grades `a2` long ago, so that it is due now, then adds later review rows.
fn studied() -> Home {
    let home = prepared();
    put(&home, "tutor/decks/t.yaml", DECK);
    let graded = command(
        &home,
        "2026-09-01T09:00:00+00:00",
        &["cards", "grade", "a2", "good"],
    )
    .output()
    .unwrap();
    assert!(graded.status.success(), "{graded:?}");
    let mut log = std::fs::OpenOptions::new()
        .append(true)
        .open(home.data.join(LOG))
        .unwrap();
    for (at, seconds) in [
        ("2026-09-22T08:00:00+00:00", json!(300)),
        ("2026-09-30T08:00:00+00:00", Value::Null),
        ("2026-10-01T08:00:00+00:00", json!(120)),
        ("2026-10-02T08:00:00+00:00", json!(60)),
    ] {
        let row = json!({"card": "a2", "topic": "arrays", "rating": "good", "first": false,
            "at": at, "due": at, "seconds": seconds, "lapse": false, "lapses": 0, "leech": false});
        writeln!(log, "{row}").unwrap();
    }
    home
}

#[test]
fn the_study_numbers_come_from_the_stored_reviews() {
    let reply = get(&studied());
    assert_eq!(reply.status, 200, "{}", reply.body);
    assert_eq!(
        reply.json(),
        json!({
            "open_question": {"id": "a2", "topic": "arrays", "question": "second arrays question"},
            "due_now": 1,
            "reviews_week": 3,
            "reviews_total": 5,
            "next_topic": "graphs",
            "weeks": [
                {"from": "2026-09-04", "reviews": 0},
                {"from": "2026-09-11", "reviews": 0},
                {"from": "2026-09-18", "reviews": 1},
                {"from": "2026-09-25", "reviews": 3},
            ],
            "minutes_per_study_day": 1.5,
        })
    );
}

#[test]
fn an_empty_home_has_no_open_question() {
    let reply = get(&prepared());
    assert_eq!(reply.status, 200, "{}", reply.body);
    let view = reply.json();
    assert_eq!(view["open_question"], Value::Null, "{view}");
    assert_eq!(view["next_topic"], Value::Null, "{view}");
    assert_eq!(view["reviews_week"], 0, "{view}");
    assert_eq!(view["reviews_total"], 0, "{view}");
    assert_eq!(view["minutes_per_study_day"], Value::Null, "{view}");
}

#[test]
fn a_damaged_review_log_is_an_error_and_stays_as_it_is() {
    let home = prepared();
    put(&home, "tutor/decks/t.yaml", DECK);
    put(&home, LOG, "{\"card\": \"a1\"}\n");
    let reply = get(&home);
    assert_eq!(reply.status, 500, "{}", reply.body);
    assert!(reply.body.contains("study records"), "{}", reply.body);
    let log = std::fs::read_to_string(home.data.join(LOG)).unwrap();
    assert_eq!(log, "{\"card\": \"a1\"}\n");
}

#[test]
fn a_corporate_machine_gets_no_study_numbers() {
    let home = prepared();
    put(&home, "machine.yaml", "role: corporate\n");
    let reply = get(&home);
    assert_eq!(reply.status, 403, "{}", reply.body);
}
