//! Parts of the day log and the PM report from `day/log.py` (#1073):
//! `_written_at`, `_ladder`, `_meeting_notes`, `_refs` and
//! `_evidence_links`. No state: each call reads its arguments and, where
//! Python does, the data root.
use crate::{field, py_str as shown, strip, truthy, value_error, words, Result};
use careerbrew_career::py::Re;
use careerbrew_career::{evidence, ladder_grade, py_str};
use chrono::{DateTime, Utc};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::os::unix::fs::MetadataExt;
use std::path::Path;

/// `_written_at(p)`: the file's last write in `zone`, to the minute; ""
/// when it is missing.
pub fn written_at(path: &Path, zone: chrono_tz::Tz) -> std::io::Result<String> {
    let meta = match std::fs::metadata(path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(String::new()),
        Err(error) => return Err(error),
    };
    // Python reads a float `st_mtime` and rounds it to the microsecond, so
    // the last nanoseconds of a minute can print as the next minute.
    let stamp = meta.mtime() as f64 + 1e-9 * meta.mtime_nsec() as f64;
    let micros = ((stamp - stamp.floor()) * 1e6).round_ties_even() as i64;
    let seconds = stamp.floor() as i64 + micros / 1_000_000;
    Ok(DateTime::<Utc>::from_timestamp(seconds, 0)
        .map(|at| {
            at.with_timezone(&zone)
                .format("%Y-%m-%dT%H:%M%:z")
                .to_string()
        })
        .unwrap_or_default())
}

/// `_ladder(text)` for the `ladder_grade.target()` pair: the grade, or an
/// empty object on a `LadderError`.
pub fn ladder(body: &str, ladder_id: &str, level: &str) -> careerbrew_career::Result<Value> {
    let lines = crate::splitlines(body);
    let lines = lines.iter().map(String::as_str).collect::<Vec<_>>();
    match ladder_grade::grade(&lines, ladder_id, level) {
        Err(error) if error.class == "LadderError" => Ok(json!({})),
        graded => graded,
    }
}

/// `_refs(*texts)`: ticket keys and PR numbers, in order, once each.
pub fn refs(texts: &[&str]) -> Vec<String> {
    let pattern = Re::new(r"\b[A-Z][A-Z0-9]+-\d+\b|#\d+\b", false);
    let mut out: Vec<String> = Vec::new();
    for value in texts {
        for (found, _) in pattern.find_iter(value) {
            if !out.contains(&found) {
                out.push(found);
            }
        }
    }
    out
}

/// The id to link map of stored evidence rows. A linked row with no id
/// drops every link, as Python's `KeyError` does.
pub fn links_of(rows: &[Value]) -> BTreeMap<String, String> {
    rows.iter()
        .filter(|row| truthy(field(row, "url")))
        .map(|row| {
            let id = field(row, "id")?;
            Some((py_str(Some(id)), py_str(field(row, "url"))))
        })
        .collect::<Option<_>>()
        .unwrap_or_default()
}

/// `_evidence_links()`: no links when the evidence cannot be read.
pub fn evidence_links() -> BTreeMap<String, String> {
    evidence::load()
        .map(|rows| links_of(&rows))
        .unwrap_or_default()
}

/// The row as a map; Python raises when it is no object.
fn entry(value: &Value) -> Result<&serde_json::Map<String, Value>> {
    value
        .as_object()
        .ok_or_else(|| value_error("a row that is not an object"))
}

type Note<'a> = (&'a String, &'a serde_json::Map<String, Value>);

/// `_meeting_notes(rows)`: the goal and outcome of each meeting the owner
/// led, by meeting id. `events` is the feed (`careerbrew_feed::feed::load`)
/// and `originals` its original texts by event id. An error means Python
/// raises for this input, or an id is not text and Python must answer.
pub fn meeting_notes(
    rows: &[Value],
    events: &[Value],
    originals: &BTreeMap<String, Value>,
    terms: &[String],
) -> Result<BTreeMap<String, String>> {
    let matches = matching_notes(rows, events)?;
    summarize(matches, originals, terms)
}

pub fn matching_notes<'a>(rows: &[Value], events: &'a [Value]) -> Result<Vec<Note<'a>>> {
    let standup = Re::new(r"\b(?:stand-?ups?|daily (?:sync|scrum|huddle))\b", true);
    let mut ids = BTreeSet::new();
    for row in rows {
        let row = entry(row)?;
        if row.get("kind").and_then(Value::as_str) != Some("meeting")
            || !truthy(row.get("led"))
            || truthy(row.get("recurring"))
        {
            continue;
        }
        let title = match row.get("title") {
            Some(title) => {
                shown(title).ok_or_else(|| value_error("a title only Python can print"))?
            }
            None => String::new(),
        };
        if standup.search(&title) {
            continue;
        }
        let id = row
            .get("ref")
            .filter(|value| truthy(Some(value)))
            .or_else(|| row.get("id"))
            .and_then(Value::as_str)
            .ok_or_else(|| value_error("a meeting with no text id"))?;
        ids.insert(id);
    }
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let mut matches = Vec::new();
    for event in events {
        let event = entry(event)?;
        if event.get("kind").and_then(Value::as_str) != Some("meeting-notes")
            || truthy(event.get("personal"))
        {
            continue;
        }
        match event.get("thread") {
            Some(Value::String(thread)) if ids.contains(thread.as_str()) => {
                matches.push((thread, event));
            }
            Some(Value::Array(_) | Value::Object(_)) => {
                return Err(value_error("unhashable thread"));
            }
            _ => {}
        }
    }
    Ok(matches)
}

fn summarize(
    matches: Vec<Note<'_>>,
    originals: &BTreeMap<String, Value>,
    terms: &[String],
) -> Result<BTreeMap<String, String>> {
    let mut summaries = BTreeMap::new();
    for (thread, event) in matches {
        let row = match event.get("id") {
            Some(Value::String(id)) => originals.get(id),
            Some(Value::Array(_) | Value::Object(_)) | None => {
                return Err(value_error("an event with no usable id"));
            }
            Some(_) => None,
        };
        let Some(row) = row else {
            continue;
        };
        let Some(fields) = entry(row)?.get("original").and_then(Value::as_object) else {
            continue;
        };
        let parts = ["goal", "outcome"]
            .iter()
            .filter_map(|key| {
                let value = fields.get(*key)?.as_str()?;
                if strip(value).is_empty() {
                    return None;
                }
                let joined = words(value).join(" ");
                let short = careerbrew_policy::outputs::cut(&joined, 160, terms);
                Some(format!("{key}: {short}"))
            })
            .collect::<Vec<_>>();
        if !parts.is_empty() {
            summaries.insert(thread.clone(), parts.join(", "));
        }
    }
    Ok(summaries)
}
