//! Content-free JSONL event rows. The invocation supplies its data root,
//! clock, version and environment switch; no production dispatch uses this.

use crate::atomic::StoreError;
use crate::canon::Canon;
use crate::json_yaml::{json_line_with_float, python_json_float};
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};

/// The careerbrew version: this crate's Cargo version. `scripts/release.sh`
/// moves it together with `Cargo.lock`.
pub fn project_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// Fixed words only. Never accept a path or even an arbitrary identifier.
pub const HANDOVER_REASONS: &[&str] = &[
    "arguments",
    "registry",
    "home",
    "redaction",
    "team",
    "policy",
    "terminal",
    "handler",
    "route",
    "stream",
    "binary",
    "legacy",
    "delegate",
    "webroute",
    "webguard",
    "unmapped",
];

const ALLOWED_STRING_KEYS: &[&str] = &[
    "event",
    "story",
    "command",
    "status",
    "route",
    "action",
    "source_kind",
    "tier",
    "error",
    "saves",
    "step",
    "step_kind",
    "from_version",
    "error_class",
    "via",
    "signin",
    "source",
    "recheck",
    "tool",
];

pub trait Clock {
    fn stamp(&self) -> String;
    fn version(&self) -> String;
}

pub fn log_path(root: &Path) -> PathBuf {
    root.join("logs/events.jsonl")
}

/// Visit the plaintext event log with one reusable buffer. Keep CR and other
/// separators for readers that validate them. Return the next byte offset.
pub fn visit_lines(
    path: &Path,
    mut offset: u64,
    mut visit: impl FnMut(&str) -> Option<()>,
) -> Option<u64> {
    use std::io::{BufRead, BufReader, Seek, SeekFrom};
    let mut file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some(0),
        Err(_) => return None,
    };
    if offset != 0 {
        file.seek(SeekFrom::Start(offset)).ok()?;
    }
    let mut reader = BufReader::new(file);
    let mut line = String::new();
    loop {
        line.clear();
        let n = reader.read_line(&mut line).ok()?;
        if n == 0 {
            return Some(offset);
        }
        offset += n as u64;
        visit(line.strip_suffix('\n').unwrap_or(&line))?;
    }
}

fn identifier(value: &str) -> bool {
    // Python's `$` also matches immediately before one terminal newline.
    // Keep the original value when that boundary matches.
    let matched = value.strip_suffix('\n').unwrap_or(value);
    (1..=48).contains(&matched.len())
        && matched.bytes().all(|byte| {
            byte.is_ascii_lowercase()
                || byte.is_ascii_digit()
                || matches!(byte, b'_' | b'.' | b':' | b'-')
        })
}

fn python_event_float(value: f64) -> String {
    python_json_float(value)
}

fn event_json_float(value: f64) -> Result<String, String> {
    Ok(python_event_float(value))
}

pub fn clean(fields: &Canon) -> Result<Canon, StoreError> {
    let Canon::Map(items) = fields else {
        return Err(StoreError::Codec("event-fields"));
    };
    let mut out = Vec::new();
    for (key, value) in items {
        let Canon::Str(key) = key else {
            return Err(StoreError::Codec("event-key"));
        };
        let value = if key == "error" {
            match value {
                Canon::Str(value) => Canon::Str(value.to_lowercase()),
                value => value.clone(),
            }
        } else {
            value.clone()
        };
        let keep = match &value {
            _ if key == "reason" => {
                matches!(&value, Canon::Str(s) if HANDOVER_REASONS.contains(&s.as_str()))
            }
            Canon::Bool(_) | Canon::Int(_) | Canon::Float(_) => true,
            Canon::Str(value) => ALLOWED_STRING_KEYS.contains(&key.as_str()) && identifier(value),
            _ => false,
        };
        if keep {
            out.push((Canon::Str(key.clone()), value));
        }
    }
    Ok(Canon::Map(out))
}

fn insert(items: &mut Vec<(Canon, Canon)>, key: &str, value: Canon) {
    if let Some((_, old)) = items
        .iter_mut()
        .find(|(name, _)| matches!(name, Canon::Str(name) if name == key))
    {
        *old = value;
    } else {
        items.push((Canon::Str(key.into()), value));
    }
}

pub fn record(
    event: &str,
    fields: &Canon,
    stamp: &str,
    version: &str,
) -> Result<Canon, StoreError> {
    let Canon::Map(input) = fields else {
        return Err(StoreError::Codec("event-fields"));
    };
    let mut with_event = Vec::with_capacity(input.len() + 1);
    with_event.push((Canon::Str("event".into()), Canon::Str(event.into())));
    with_event.extend(input.iter().cloned());
    let Canon::Map(cleaned) = clean(&Canon::Map(with_event))? else {
        unreachable!()
    };
    let mut row = vec![
        (Canon::Str("ts".into()), Canon::Str(stamp.into())),
        (Canon::Str("v".into()), Canon::Str(version.into())),
    ];
    for (key, value) in cleaned {
        let Canon::Str(key) = key else {
            return Err(StoreError::Codec("event-key"));
        };
        insert(&mut row, &key, value);
    }
    Ok(Canon::Map(row))
}

/// Append one sorted, unencrypted JSON line without a storage lock, like the
/// Python provider. Event rows are plaintext by design.
pub fn write_row(root: &Path, row: &Canon) -> Result<(), StoreError> {
    let path = log_path(root);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut file = OpenOptions::new().append(true).create(true).open(&path)?;
    file.write_all(
        json_line_with_float(row, event_json_float)
            .map_err(|_| StoreError::Codec("jsonl"))?
            .as_bytes(),
    )?;
    crate::store::trace_write(&path)
}

pub fn emit(
    root: &Path,
    events_env: Option<&str>,
    event: &str,
    fields: &Canon,
    clock: &dyn Clock,
) -> Result<(), StoreError> {
    if events_env == Some("off") {
        return Ok(());
    }
    let row = record(event, fields, &clock.stamp(), &clock.version())?;
    write_row(root, &row)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifiers_keep_python_terminal_newline_boundary() {
        assert!(identifier(&"a".repeat(48)));
        assert!(!identifier(&"a".repeat(49)));
        assert!(identifier("ok\n"));
        assert!(!identifier("ok\n\n"));
    }

    #[test]
    fn event_floats_use_python_json_spellings() {
        for (value, expected) in [
            (f64::NAN, "NaN"),
            (f64::INFINITY, "Infinity"),
            (f64::NEG_INFINITY, "-Infinity"),
            (-0.0, "-0.0"),
            (1e-7, "1e-07"),
            (1e-4, "0.0001"),
            (1e-5, "1e-05"),
            (1e15, "1000000000000000.0"),
            (1e16, "1e+16"),
            (1e20, "1e+20"),
        ] {
            assert_eq!(python_event_float(value), expected);
        }
    }
}
