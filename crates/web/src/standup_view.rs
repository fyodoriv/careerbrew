//! `GET /api/standup` (#1280, `server.standup_view`): the report of
//! `careerbrew work standup` and the feed health. It reads only, so None
//! forwards the request to the Python handler.
//!
//! Like Python's view it shows your own titles, unredacted: the server is
//! local, and `privacy.redact` is for text that leaves careerbrew.
//! `serde_json` sorts object keys, so each object is written in the order
//! Python builds it: the page lists some of them as they arrive.

use crate::json::J;
use crate::views::Answer;
use careerbrew_vault::transfer::Context;
use serde_json::{Map, Value};

const REPORT: &[&str] = &[
    "window", "rows", "groups", "hidden", "has_rows", "cleared", "saved_at", "updated", "counts",
    "page",
];
const WINDOW: &[&str] = &[
    "start", "end", "tz", "since", "until", "days", "time", "minutes", "mode", "compares",
];
const COUNTS: &[&str] = &[
    "actions", "rows", "shown", "yours", "matched", "hidden", "on_rows", "by_group", "talked",
    "extra", "gated", "passed", "failed",
];
const ROW: &[&str] = &[
    "title",
    "status",
    "owner",
    "keys",
    "url",
    "project",
    "mine",
    "talking_point",
    "talking_points",
    "agent_written",
    "actions",
    "proofs",
];
const GROUP: &[&str] = &[
    "label",
    "never_rows",
    "talking_point",
    "talking_points",
    "actions",
];
/// An action of the evidence or feed; `_out` adds `extra` last.
const ACTION: &[&str] = &[
    "title", "at", "kinds", "ids", "repo", "url", "project", "keys", "when", "nouns", "via",
    "extra",
];
/// An agent's extra action already holds `extra` before `_out`.
const EXTRA: &[&str] = &[
    "title", "at", "kinds", "ids", "repo", "url", "project", "keys", "extra", "when", "nouns",
    "via",
];
const PROOF: &[&str] = &["source", "url", "checked_at", "quote", "when"];

/// The Python key order of one object of the report, by a key only it has.
fn order(map: &Map<String, Value>) -> &'static [&'static str] {
    if map.contains_key("window") {
        REPORT
    } else if map.contains_key("compares") {
        WINDOW
    } else if map.contains_key("by_group") {
        COUNTS
    } else if map.contains_key("agent_written") {
        ROW
    } else if map.contains_key("never_rows") {
        GROUP
    } else if map.contains_key("checked_at") {
        PROOF
    } else if map.get("extra") == Some(&Value::Bool(true)) {
        EXTRA
    } else {
        ACTION
    }
}

/// A value as response JSON.
fn out(value: &Value) -> J {
    match value {
        Value::Null => J::Null,
        Value::Bool(flag) => J::Bool(*flag),
        Value::Number(number) => J::Num(number.to_string()),
        Value::String(text) => J::Str(text.clone()),
        Value::Array(items) => J::List(items.iter().map(out).collect()),
        Value::Object(map) => {
            let keys = order(map);
            let place = |key: &str| keys.iter().position(|k| *k == key).unwrap_or(keys.len());
            let mut fields: Vec<(&String, &Value)> = map.iter().collect();
            fields.sort_by_key(|(key, _)| place(key));
            J::Obj(
                fields
                    .into_iter()
                    .map(|(key, value)| (key.clone(), out(value)))
                    .collect(),
            )
        }
    }
}

pub fn read(ctx: &Context) -> Option<Answer> {
    let view = careerbrew_day::standup::view(&ctx.root)?;
    let J::Obj(mut fields) = out(&view) else {
        return None;
    };
    fields.push(("feed_health".into(), crate::views::feed_health_get(ctx)?));
    Some(Ok(J::Obj(fields)))
}
