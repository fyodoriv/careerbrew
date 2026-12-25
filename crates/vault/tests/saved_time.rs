//! The shared reader of saved times answers as Python does (#2095). The
//! answers are recorded from `datetime.fromisoformat` of Python 3.12; the
//! texts are synthetic.

use careerbrew_vault::clock;
use chrono::Timelike;

/// `datetime.isoformat()` of what the reader took.
fn isoformat(text: &str) -> Option<String> {
    let (naive, offset) = clock::parse(text).ok()?;
    let mut out = naive.format("%Y-%m-%dT%H:%M:%S").to_string();
    let micros = naive.nanosecond() / 1_000;
    if micros != 0 {
        out.push_str(&format!(".{micros:06}"));
    }
    if let Some(offset) = offset {
        out.push_str(&offset.to_string());
    }
    Some(out)
}

/// `[text, answer or null]` rows.
const PYTHON: &str = include_str!("saved_time.json");

#[test]
fn the_reader_answers_as_fromisoformat() {
    let rows: Vec<(String, Option<String>)> = serde_json::from_str(PYTHON).unwrap();
    assert!(rows.len() >= 300, "{}", rows.len());
    let differences: Vec<String> = rows
        .iter()
        .filter(|(text, python)| isoformat(text) != *python)
        .map(|(text, python)| format!("{text:?}: Python {python:?}, Rust {:?}", isoformat(text)))
        .collect();
    assert!(differences.is_empty(), "{}", differences.join("\n"));
}
