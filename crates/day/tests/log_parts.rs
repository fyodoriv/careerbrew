//! Each expected value is what the pinned Python `day/log.py` returned for
//! the same synthetic input (#1073). Record `fixtures/log_parts.json` again:
//! `the hosted oracle-drivers recording`.
use careerbrew_day::{log_parts, pm_checks, pm_text, text};
use serde_json::{json, Value};
use std::collections::BTreeMap;

fn recorded() -> Value {
    serde_json::from_str(include_str!("fixtures/log_parts.json")).unwrap()
}

/// Every recorded case of `name`: `got` returns None where Rust refuses,
/// which must be exactly where Python raised.
fn replay(name: &str, got: impl Fn(&Value) -> Option<Value>) {
    let record = recorded();
    let cases = record[name].as_array().unwrap();
    assert!(!cases.is_empty(), "no {name} cases");
    for case in cases {
        let input = &case["input"];
        assert_eq!(got(input).as_ref(), case.get("want"), "{name}: {input}");
    }
}

fn strings(value: &Value) -> Vec<String> {
    serde_json::from_value(value.clone()).unwrap()
}

fn rows(value: &Value) -> &[Value] {
    value.as_array().unwrap()
}

fn str_of(value: &Value) -> &str {
    value.as_str().unwrap()
}

#[test]
fn text_reads_like_python_str_or_empty() {
    replay("text", |input| Some(json!(text(Some(&input[0])))));
}

#[test]
fn refs_and_evidence_links_read_like_python() {
    replay("refs", |input| {
        let texts = strings(input);
        let texts = texts.iter().map(String::as_str).collect::<Vec<_>>();
        Some(json!(log_parts::refs(&texts)))
    });
    replay("links", |input| {
        Some(json!(log_parts::links_of(rows(&input[0]))))
    });
}

#[test]
fn meeting_notes_read_like_python() {
    replay("meeting_notes", |input| {
        let originals: BTreeMap<String, Value> = serde_json::from_value(input[2].clone()).unwrap();
        log_parts::meeting_notes(rows(&input[0]), rows(&input[1]), &originals, &[])
            .ok()
            .map(|notes| json!(notes))
    });
}

#[test]
fn a_write_time_rounds_like_python() {
    let dir = tempfile::tempdir().unwrap();
    let zone = chrono_tz::America::Toronto;
    replay("written_at", |input| {
        let path = dir.path().join(if input.is_null() { "no" } else { "f" });
        if let Some(seconds) = input[0].as_u64() {
            let nanos = input[1].as_u64().unwrap() as u32;
            let at = std::time::UNIX_EPOCH + std::time::Duration::new(seconds, nanos);
            std::fs::File::create(&path)
                .unwrap()
                .set_modified(at)
                .unwrap();
        }
        Some(json!(log_parts::written_at(&path, zone).unwrap()))
    });
}

// The only test here that reads the data root, so it alone sets it.
#[test]
fn the_ladder_grades_the_draft_lines() {
    let home = tempfile::tempdir().unwrap();
    std::env::set_var("CAREERBREW_HOME", home.path());
    assert_eq!(log_parts::ladder("x", "nope", "senior").unwrap(), json!({}));
    replay("ladder", |input| {
        log_parts::ladder(str_of(&input[0]), "generic-swe", "senior").ok()
    });
}

#[test]
fn plain_words_labels_and_states_read_like_python() {
    let ticket = pm_text::Ticket::new(&[], &[]);
    replay("plain", |input| {
        let limit = input[1].as_u64().unwrap() as usize;
        Some(json!(pm_text::plain(str_of(&input[0]), limit, &ticket)))
    });
    replay("state_note", |input| {
        Some(json!(pm_text::state_note(&input[0])))
    });
    replay("label", |input| {
        Some(json!(pm_text::label(&input[0], str_of(&input[1]), &ticket)))
    });
    replay("few", |input| {
        Some(json!(pm_text::few(&strings(&input[0]))))
    });
    replay("all", |input| {
        Some(json!(pm_text::all(&strings(&input[0]))))
    });
}

#[test]
fn a_done_phrase_reads_like_python() {
    let ticket = pm_text::Ticket::new(&[], &[]);
    replay("done_phrase", |input| {
        pm_text::done_phrase(rows(&input[0]), str_of(&input[1]), &ticket, &[])
            .ok()
            .map(|phrase| json!(phrase))
    });
}

#[test]
fn content_rules_with_done_work_read_like_python() {
    let done = [("Shipped".to_owned(), vec!["docs: Guide".to_owned()])];
    let draft = [json!({"title": "Draft PR: Cache index", "repo": "org/app"})];
    replay("content_checks", |input| {
        let found = pm_checks::content_checks_for(str_of(&input[0]), &done, &draft, &[]);
        Some(
            found
                .iter()
                .map(|check| json!({"rule": check.rule, "line": check.line, "fix": check.fix}))
                .collect(),
        )
    });
}

#[test]
fn a_term_across_a_done_title_cut_is_hidden() {
    let ticket = pm_text::Ticket::new(&[], &[]);
    let title = format!("Ship {} Blue Otter", "a".repeat(57));
    let terms = ["Blue Otter".to_owned()];
    for noun in ["PR", "led meeting"] {
        let items = [json!({"noun": noun, "title": title, "repo": "shop", "reviews": 0})];
        let phrase = pm_text::done_phrase(&items, "shop", &ticket, &terms).unwrap();
        assert!(phrase.contains("aaaa"), "{phrase}");
        assert!(!phrase.contains("Blue"), "{phrase}");
    }
}

#[test]
fn a_meeting_goal_and_outcome_hold_no_part_of_a_term() {
    let long = format!("{} Zorblatt", "q".repeat(155));
    let rows = [json!({"id": "meeting:1", "kind": "meeting", "title": "Planning", "led": true})];
    let events = [json!({"id": "notes:1", "kind": "meeting-notes", "thread": "meeting:1"})];
    let originals = BTreeMap::from([(
        "notes:1".to_owned(),
        json!({"original": {"goal": long, "outcome": long}}),
    )]);
    let terms = ["Zorblatt".to_owned()];
    let notes = log_parts::meeting_notes(&rows, &events, &originals, &terms).unwrap();
    let note = &notes["meeting:1"];
    assert!(note.contains("qqqqqqqq"), "{note}");
    assert!(!note.to_lowercase().contains("zorb"), "{note}");
}
