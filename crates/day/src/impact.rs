//! A task's `expected_impact` and `measured_impact` as the report reads them
//! (`day/log.py`, `_why`, and `priorities.measured_on`): `str()` of each value
//! it prints, so that JSON keeps what Python shows.

use std::path::Path;

use careerbrew_career::py;
use careerbrew_projects::priorities;
use careerbrew_vault::canon::Canon;
use careerbrew_vault::clock;
use chrono::{Datelike, Timelike};
use serde_json::{Map, Value};

/// What a Python traceback would be about.
pub(crate) const CRASH: &str = "a task impact record";
/// Marks a `result` that was not text.
pub(crate) const NOT_TEXT: &str = "result_not_text";

/// `priorities.load()` with both impact records read as Python prints them.
pub(crate) fn tasks(root: &Path) -> crate::Result<Vec<Value>> {
    let mut tasks = priorities::load(root)?;
    let saved = careerbrew_feed::context()?.store().read_yaml(
        &root.join("work/tasks.yaml"),
        Canon::Null,
        true,
    )?;
    if let Some(Canon::List(rows)) = get(&saved, "tasks") {
        for (task, row) in tasks.iter_mut().zip(rows) {
            let Some(task) = task.as_object_mut() else {
                continue;
            };
            for key in ["expected_impact", "measured_impact"] {
                if let Some(value) = get(row, key) {
                    task.insert(key.to_owned(), record(value));
                }
            }
        }
    }
    Ok(tasks)
}

fn get<'a>(value: &'a Canon, key: &str) -> Option<&'a Canon> {
    match value {
        Canon::Map(pairs) => pairs
            .iter()
            .find(|(name, _)| matches!(name, Canon::Str(name) if name == key))
            .map(|(_, value)| value),
        _ => None,
    }
}

/// One record. A value Python would stop on stays one the report stops on:
/// `true` for a record or evidence with no `get` or `len`.
fn record(value: &Canon) -> Value {
    if !truthy(value) {
        return Value::Null;
    }
    let Canon::Map(_) = value else {
        return Value::Bool(true);
    };
    let mut out = Map::new();
    for key in ["who", "hypothesis", "metric", "result", "at", "evidence"] {
        let Some(found) = get(value, key) else {
            continue;
        };
        if key == "evidence" {
            if !truthy(found) {
                continue;
            }
            let links = match found {
                Canon::Str(text) => Value::String(text.clone()),
                Canon::List(items) => Value::Array(vec![Value::Null; items.len()]),
                Canon::Map(pairs) => Value::Array(vec![Value::Null; pairs.len()]),
                _ => Value::Bool(true),
            };
            out.insert(key.to_owned(), links);
            continue;
        }
        // `str(measured.get("at", ""))` prints any value.
        if key != "at" && !truthy(found) {
            continue;
        }
        let Some(text) = said(found) else {
            return Value::Bool(true);
        };
        if key == "result" && !matches!(found, Canon::Str(_)) {
            out.insert(NOT_TEXT.to_owned(), Value::Bool(true));
        }
        out.insert(key.to_owned(), Value::String(text));
    }
    Value::Object(out)
}

fn truthy(value: &Canon) -> bool {
    match value {
        Canon::Null => false,
        Canon::Bool(value) => *value,
        Canon::Int(value) => value.to_string() != "0",
        Canon::Float(value) => *value != 0.0,
        Canon::Str(text) => !text.is_empty(),
        Canon::List(list) => !list.is_empty(),
        Canon::Map(map) => !map.is_empty(),
        Canon::Date(_) | Canon::DateTime(_) => true,
    }
}

/// `str(value)` of a YAML value.
pub(crate) fn said(value: &Canon) -> Option<String> {
    match value {
        Canon::Str(text) | Canon::Date(text) => Some(text.clone()),
        Canon::DateTime(text) => Some(text.replacen('T', " ", 1)),
        other => repr(other),
    }
}

/// `repr(value)`. None for a date or a time that is none.
pub(crate) fn repr(value: &Canon) -> Option<String> {
    Some(match value {
        Canon::Null => "None".to_owned(),
        Canon::Bool(true) => "True".to_owned(),
        Canon::Bool(false) => "False".to_owned(),
        Canon::Int(number) => number.to_string(),
        Canon::Float(number) => py::float_repr(*number),
        Canon::Str(text) => py::repr(text),
        Canon::Date(text) => {
            let parts = text
                .split('-')
                .map(|part| part.parse::<u32>().ok())
                .collect::<Option<Vec<_>>>()?;
            match parts[..] {
                [year, month, day] => format!("datetime.date({year}, {month}, {day})"),
                _ => return None,
            }
        }
        Canon::DateTime(text) => datetime_repr(text)?,
        Canon::List(items) => {
            let items = items.iter().map(repr).collect::<Option<Vec<_>>>()?;
            format!("[{}]", items.join(", "))
        }
        Canon::Map(pairs) => {
            let pairs = pairs
                .iter()
                .map(|(key, item)| Some(format!("{}: {}", repr(key)?, repr(item)?)))
                .collect::<Option<Vec<_>>>()?;
            format!("{{{}}}", pairs.join(", "))
        }
    })
}

/// `repr()` of the `datetime.datetime` PyYAML makes.
fn datetime_repr(text: &str) -> Option<String> {
    let (at, offset) = clock::parse(text).ok()?;
    let micros = at.nanosecond() / 1000;
    let mut parts = format!(
        "{}, {}, {}, {}, {}",
        at.year(),
        at.month(),
        at.day(),
        at.hour(),
        at.minute()
    );
    if at.second() > 0 || micros > 0 {
        parts.push_str(&format!(", {}", at.second()));
    }
    if micros > 0 {
        parts.push_str(&format!(", {micros}"));
    }
    match offset.map(|offset| offset.local_minus_utc()) {
        None => {}
        Some(0) => parts.push_str(", tzinfo=datetime.timezone.utc"),
        Some(seconds) => {
            let days = if seconds < 0 { "days=-1, " } else { "" };
            let seconds = seconds.rem_euclid(86_400);
            parts.push_str(&format!(
                ", tzinfo=datetime.timezone(datetime.timedelta({days}seconds={seconds}))"
            ));
        }
    }
    Some(format!("datetime.datetime({parts})"))
}
