//! `GET /api/workday` (#1, #2): the state of the work day that `day update`
//! writes. It reads only. The web view adds goals, promises, projects and
//! the day log from their own routes, in the order of `SECTIONS`.

use crate::json::{self, J};
use chrono::{DateTime, FixedOffset};
use serde_json::Value;
use std::path::Path;

/// The sections of the Work day view, in page order.
pub const SECTIONS: &[(&str, &str)] = &[
    ("needs_you", "Needs you"),
    ("goals", "Goals"),
    ("commitments", "Commitments"),
    ("projects", "Projects"),
    ("steps", "Steps"),
    ("updates", "Updates"),
];

/// A running step with no write for this long is stale, and so is the whole
/// page.
pub const STALE_AFTER_MINUTES: i64 = 30;

fn text(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

fn older_than_limit(at: &str, now: DateTime<FixedOffset>) -> bool {
    careerbrew_vault::clock::aware_at(at)
        .is_some_and(|at| (now - at).num_minutes() >= STALE_AFTER_MINUTES)
}

fn need(step: &str, words: String, link: String, age: String) -> J {
    json::obj(vec![
        ("step", json::s(step)),
        ("text", json::s(words)),
        ("link", json::s(link)),
        ("age", json::s(age)),
    ])
}

/// The view of one day. An error is the text the reader needs: a damaged
/// file, or a schema version that is too new.
pub fn view(root: &Path, now: DateTime<FixedOffset>) -> Result<J, String> {
    use careerbrew_workday::{questions, status};
    let day = now.date_naive();
    let (version, updated_at) = status::header(root, day).map_err(|error| error.message)?;
    let rows = status::stored(root, day).map_err(|error| error.message)?;
    let open = questions::open_records(root, day).map_err(|error| error.message)?;

    let mut needs: Vec<J> = open
        .iter()
        .map(|q| {
            let step = text(q, "step");
            let link = rows
                .get(&step)
                .map(|row| text(row, "link"))
                .unwrap_or_default();
            need(&step, text(q, "text"), link, text(q, "age"))
        })
        .collect();
    let mut steps = Vec::new();
    for (name, row) in &rows {
        let mut state = text(row, "status");
        if state == "running" && older_than_limit(&text(row, "at"), now) {
            state = "stale".into();
        }
        let asked = open.iter().any(|q| text(q, "step") == *name);
        let words = [text(row, "needs_you"), text(row, "next")]
            .into_iter()
            .find(|words| !words.is_empty());
        let waits = !text(row, "needs_you").is_empty() || state == "blocked" || state == "failed";
        if waits && !asked {
            let words = words.unwrap_or_else(|| text(row, "summary"));
            needs.push(need(name, words, text(row, "link"), String::new()));
        }
        let mut item: Vec<(&str, J)> = vec![("step", json::s(name.as_str()))];
        item.push(("status", json::s(state)));
        for key in ["summary", "needs_you", "link", "started", "ended", "next"] {
            item.push((key, json::s(text(row, key))));
        }
        item.push((
            "seconds",
            row.get("seconds")
                .and_then(Value::as_i64)
                .map_or(J::Null, J::Int),
        ));
        steps.push(json::obj(item));
    }

    let sections = SECTIONS
        .iter()
        .map(|(id, title)| json::obj(vec![("id", json::s(*id)), ("title", json::s(*title))]))
        .collect();
    Ok(json::obj(vec![
        ("day", json::s(day.format("%Y-%m-%d").to_string())),
        ("version", version.map_or(J::Null, J::Int)),
        ("updated_at", json::s(updated_at)),
        ("stale_after_minutes", J::Int(STALE_AFTER_MINUTES)),
        ("sections", J::List(sections)),
        ("needs_you", J::List(needs)),
        ("steps", J::List(steps)),
    ]))
}
