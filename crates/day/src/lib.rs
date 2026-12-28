//! Day records and sent-PM learning (rust-17, part 1).
//!
//! Each record lives in a file under the invocation's data root.
//! No record stays in memory between calls. Lock order matches
//! Python: the canonical sent-day lock, then the feed, PM history or project lock.
//! Sent-Tomorrow promise writes go through the typed `PromiseRecorder` seam.

pub mod board;
pub mod clock;
pub mod difflib;
pub mod done_elsewhere;
pub mod focus;
pub mod handoff;
mod impact;
pub mod inbox;
pub mod loader;
pub mod log_build;
pub mod log_detail;
pub mod log_parts;
pub mod log_view;
pub mod meetings;
pub mod page;
pub mod planner;
pub mod pm_checks;
pub mod pm_hints;
pub mod pm_learn;
pub mod pm_report;
pub mod pm_shape;
pub mod pm_text;
mod promise_target;
pub mod promises;
pub mod results;
pub mod saved_inputs;
pub mod signals;
pub mod standup;
pub mod standup_prep;
pub mod synthetic;
pub mod token_use;
pub mod watch;

use careerbrew_career::py;
pub use careerbrew_feed::{FeedError as DayError, Result};
use careerbrew_vault::canon::Canon;
use chrono::{DateTime, FixedOffset, NaiveDate, NaiveDateTime};
use serde_json::Value;
use std::path::Path;

pub fn value_error(message: impl Into<String>) -> DayError {
    DayError::value(message)
}

pub fn field<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    value.as_object().and_then(|map| map.get(key))
}

/// Python `str(value)` of a JSON value. None for an object with two or more
/// keys: its key order is lost here, so the caller hands the input to Python.
pub fn py_str(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        other => py_repr(other),
    }
}

/// `py_str` of a value that keeps its key order, so any object prints.
pub fn py_str_ordered(value: &Canon) -> Option<String> {
    match value {
        Canon::Str(text) => Some(text.clone()),
        other => py_repr_ordered(other),
    }
}

fn py_repr_ordered(value: &Canon) -> Option<String> {
    Some(match value {
        Canon::List(items) => {
            let items = items
                .iter()
                .map(py_repr_ordered)
                .collect::<Option<Vec<_>>>()?;
            format!("[{}]", items.join(", "))
        }
        Canon::Map(pairs) => {
            let pairs = pairs
                .iter()
                .map(|(key, item)| {
                    Some(format!(
                        "{}: {}",
                        py_repr_ordered(key)?,
                        py_repr_ordered(item)?
                    ))
                })
                .collect::<Option<Vec<_>>>()?;
            format!("{{{}}}", pairs.join(", "))
        }
        other => py_repr(&careerbrew_setup::value::from_canon(other))?,
    })
}

fn py_repr(value: &Value) -> Option<String> {
    Some(match value {
        Value::Null => "None".into(),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        Value::Number(number) => {
            let source = number.to_string();
            match source.contains(['.', 'e', 'E']) {
                true => py::float_repr(source.parse().ok()?),
                false if source == "-0" => "0".into(),
                false => source,
            }
        }
        Value::String(text) => py::repr(text),
        Value::Array(items) => {
            let items = items.iter().map(py_repr).collect::<Option<Vec<_>>>()?;
            format!("[{}]", items.join(", "))
        }
        Value::Object(items) if items.len() > 1 => return None,
        Value::Object(items) => {
            let pair = match items.iter().next() {
                Some((key, item)) => format!("{}: {}", py::repr(key), py_repr(item)?),
                None => String::new(),
            };
            format!("{{{pair}}}")
        }
    })
}

/// Python `str(value or "")`. An object with two or more keys prints as JSON.
pub fn text(value: Option<&Value>) -> String {
    match value {
        Some(value) if truthy(Some(value)) => py_str(value).unwrap_or_else(|| value.to_string()),
        _ => String::new(),
    }
}

/// Python truthiness of a JSON value.
pub fn truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(flag)) => *flag,
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Array(items)) => !items.is_empty(),
        Some(Value::Object(items)) => !items.is_empty(),
        Some(Value::Number(number)) => number.as_f64().is_some_and(|n| n != 0.0),
    }
}

pub fn store_read_text(root: &Path, relative: &str) -> Result<Option<String>> {
    Ok(careerbrew_feed::context()?
        .store()
        .read_text(&root.join(relative), None, true)?)
}

pub fn store_write_text_if_changed(root: &Path, relative: &str, text: &str) -> Result<bool> {
    Ok(careerbrew_feed::context()?
        .store()
        .write_text_if_changed(&root.join(relative), text)?)
}

/// Python `store.read_json(path)`: None when missing, Err when malformed.
pub fn read_json_optional(root: &Path, relative: &str) -> Result<Option<Value>> {
    if !root.join(relative).exists() {
        return Ok(None);
    }
    Ok(Some(careerbrew_feed::read_json(
        root,
        relative,
        Value::Null,
    )?))
}

pub fn unlink(root: &Path, relative: &str) -> Result<()> {
    match std::fs::remove_file(root.join(relative)) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}

/// Python `str.splitlines()` line boundaries.
pub fn splitlines(value: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut chars = value.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                out.push(std::mem::take(&mut current));
            }
            '\n' | '\u{0b}' | '\u{0c}' | '\u{1c}' | '\u{1d}' | '\u{1e}' | '\u{85}' | '\u{2028}'
            | '\u{2029}' => out.push(std::mem::take(&mut current)),
            other => current.push(other),
        }
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

/// Python whitespace for `str.split()` and `str.strip()`.
pub fn is_py_space(ch: char) -> bool {
    ch.is_whitespace() || matches!(ch, '\u{1c}'..='\u{1f}')
}

pub fn strip(value: &str) -> &str {
    value.trim_matches(is_py_space)
}

pub fn words(value: &str) -> Vec<&str> {
    value.split(is_py_space).filter(|w| !w.is_empty()).collect()
}

/// Python `str.casefold()` for the characters these records use.
pub fn casefold(value: &str) -> String {
    value.to_lowercase().replace('ß', "ss")
}

/// Python `str.casefold()` with full Unicode case folding.
pub(crate) fn casefold_full(value: &str) -> String {
    icu_casemap::CaseMapper::new()
        .fold_string(value)
        .into_owned()
}

/// `datetime.fromisoformat` for the stamp forms careerbrew writes.
pub enum Stamp {
    Aware(DateTime<FixedOffset>),
    Naive(NaiveDateTime),
}

pub fn parse_iso(value: &str) -> Option<Stamp> {
    let (naive, offset) = careerbrew_vault::clock::parse(value).ok()?;
    match offset {
        None => Some(Stamp::Naive(naive)),
        Some(offset) => naive.and_local_timezone(offset).single().map(Stamp::Aware),
    }
}

/// The local calendar day of a stamp; a naive stamp is local already.
pub fn local_day(value: &str) -> Option<NaiveDate> {
    let zone = careerbrew_feed::local_zone();
    match parse_iso(value)? {
        Stamp::Aware(stamp) => Some(stamp.with_timezone(&zone).date_naive()),
        Stamp::Naive(naive) => careerbrew_memory::memory_sync::local_naive(zone, naive)
            .map(|stamp| stamp.with_timezone(&zone).date_naive()),
    }
}

/// `date.fromisoformat(value)` for canonical `YYYY-MM-DD` days.
pub fn iso_day(value: &str) -> Result<NaiveDate> {
    if value.len() != 10 {
        return Err(value_error(format!("Invalid isoformat string: {value:?}")));
    }
    NaiveDate::parse_from_str(value, "%Y-%m-%d")
        .map_err(|_| value_error(format!("Invalid isoformat string: {value:?}")))
}

pub fn token_hex16() -> Result<String> {
    use std::io::Read;
    let mut bytes = [0u8; 16];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

pub fn sha256_hex(value: &str) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(value.as_bytes()))
}

pub fn write_count(base: &Path) -> usize {
    std::fs::read_to_string(base.join("writes.log"))
        .map(|text| text.lines().count())
        .unwrap_or(0)
}

pub fn reset_write_count(base: &Path) -> Result<()> {
    std::fs::write(base.join("writes.log"), "")?;
    Ok(())
}
