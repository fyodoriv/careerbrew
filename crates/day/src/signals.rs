//! Feedback signals (`signals.py`, #1255): the owner's inbox decisions,
//! turned into counts and weights that rank later suggestions.
//!
//! Only the inbox half is here: keys, counts, resets and weights. A stored
//! time this reader cannot parse, but Python may, refuses.

use crate::inbox::{cstr, get, py_str, truthy, Stop, R};
use crate::{parse_iso, Stamp};
use careerbrew_vault::canon::Canon;
use chrono::{DateTime, Duration, FixedOffset, Utc};
use std::collections::{BTreeMap, BTreeSet};

pub const WEIGHT_MIN: f64 = 0.1;
/// Decisions older than this no longer count.
pub const WINDOW_DAYS: i64 = 90;
/// Decisions that can change the order of inbox suggestions.
pub const DECIDED: [&str; 3] = ["accepted", "dismissed", "answered"];

/// (kind, source).
pub type Key = (String, String);

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Counts {
    pub accepted: u32,
    pub dismissed: u32,
    /// The dismissals in a row at the end, and when the last decision was.
    pub run: u32,
    pub last: Option<DateTime<FixedOffset>>,
    pub question: bool,
}

/// `is_muted`: the last three questions of this key were skipped, the last
/// one under 14 days ago.
pub fn muted(counts: Option<&Counts>, now: DateTime<Utc>) -> bool {
    counts.is_some_and(|c| {
        c.question
            && c.run >= 3
            && c.last
                .is_some_and(|at| now.fixed_offset() - at < Duration::days(14))
    })
}

/// Where an inbox item comes from.
pub fn source(item: &Canon) -> R<String> {
    let text = |value: Option<&Canon>| -> R<String> {
        match value {
            Some(v) if truthy(v) => py_str(Some(v), ""),
            _ => Ok(String::new()),
        }
    };
    let origin = text(get(item, "origin"))?;
    if origin.starts_with("plugin:") {
        return Ok(origin);
    }
    let data = get(item, "data").filter(|d| truthy(d));
    let field = |name: &str| data.and_then(|d| get(d, name)).filter(|v| truthy(v));
    if let Some(project) = field("project") {
        return Ok(format!("project:{}", py_str(Some(project), "")?));
    }
    if cstr(item, "kind") == Some("project") {
        if let Some(kind) = field("kind") {
            return py_str(Some(kind), "");
        }
    }
    let source = match field("source") {
        Some(value) => py_str(Some(value), "")?,
        None => "careerbrew".to_owned(),
    };
    Ok(if source == "pr" {
        "github".to_owned()
    } else {
        source
    })
}

pub fn key(item: &Canon) -> R<Key> {
    let kind = match get(item, "kind") {
        Some(v) if truthy(v) => py_str(Some(v), "")?,
        _ => String::new(),
    };
    Ok((kind, source(item)?))
}

/// `_when`: a naive time is UTC; the earliest time when missing or bad.
fn when(value: Option<&Canon>) -> R<DateTime<FixedOffset>> {
    let text = match value {
        Some(Canon::Str(text)) => text.as_str(),
        // Python reads `str(value)`, and `20261101` is a date there.
        Some(other) if truthy(other) => return Err(Stop::Refuse("an inbox time that is not text")),
        _ => "",
    };
    match parse_iso(text) {
        Some(Stamp::Aware(stamp)) => Ok(stamp),
        Some(Stamp::Naive(naive)) => Ok(naive.and_utc().fixed_offset()),
        // Python reads more ISO forms than `parse_iso`.
        None if text.starts_with(|c: char| c.is_ascii_digit()) => {
            Err(Stop::Refuse("an inbox time in another ISO form"))
        }
        None => Ok(DateTime::<Utc>::MIN_UTC.fixed_offset()),
    }
}

fn decided_at(item: &Canon) -> R<DateTime<FixedOffset>> {
    when(
        get(item, "decided_at")
            .filter(|v| truthy(v))
            .or_else(|| get(item, "created_at")),
    )
}

/// Per key: accepts (and answers) and dismissals of the last `WINDOW_DAYS`
/// days, after that key's reset. The rows of one Accept all count once.
/// `resets` is the `resets` map of `day/signal-resets.json`.
pub fn inbox_counts(
    items: &[Canon],
    resets: Option<&Canon>,
    now: DateTime<Utc>,
) -> R<BTreeMap<Key, Counts>> {
    let cut = now - Duration::days(WINDOW_DAYS);
    let mut rows = Vec::new();
    for item in items {
        if !cstr(item, "status").is_some_and(|s| DECIDED.contains(&s)) {
            continue;
        }
        let at = decided_at(item)?;
        if at < cut {
            continue;
        }
        let k = key(item)?;
        if let Some(since) = resets
            .and_then(|r| get(r, &format!("{}|{}", k.0, k.1)))
            .filter(|v| truthy(v))
        {
            if at <= when(Some(since))? {
                continue;
            }
        }
        rows.push((at, k, item));
    }
    rows.sort_by_key(|row| row.0);
    let mut out: BTreeMap<Key, Counts> = BTreeMap::new();
    let mut groups = BTreeSet::new();
    for (at, k, item) in rows {
        if let Some(group) = get(item, "decided_group").filter(|v| truthy(v)) {
            if !groups.insert(py_str(Some(group), "")?) {
                continue;
            }
        }
        let counts = out.entry(k).or_insert_with(|| Counts {
            question: cstr(item, "type") == Some("question"),
            ..Counts::default()
        });
        if cstr(item, "status") == Some("dismissed") {
            counts.dismissed += 1;
            counts.run += 1;
        } else {
            counts.accepted += 1;
            counts.run = 0;
        }
        counts.last = Some(at);
    }
    Ok(out)
}

/// `weight_of`: 1.0 with no decisions, lower as the owner dismisses.
pub fn weight_of(counts: Option<&Counts>) -> f64 {
    let Some(c) = counts else { return 1.0 };
    let raw = 2.0 * f64::from(c.accepted + 1) / f64::from(c.accepted + c.dismissed + 2);
    // `round(x, 3)`: Rust formats the exact value, half to even, as Python.
    format!("{:.3}", raw.clamp(WEIGHT_MIN, 1.0))
        .parse()
        .unwrap_or(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weights_match_python() {
        let counts = |accepted, dismissed| Counts {
            accepted,
            dismissed,
            ..Counts::default()
        };
        assert_eq!(weight_of(None), 1.0);
        assert_eq!(weight_of(Some(&counts(3, 0))), 1.0);
        assert_eq!(weight_of(Some(&counts(0, 1))), 0.667);
        assert_eq!(weight_of(Some(&counts(0, 4))), 0.333);
        assert_eq!(weight_of(Some(&counts(0, 40))), WEIGHT_MIN);
    }

    #[test]
    fn dismissing_ten_suggestions_together_counts_once() {
        let items: Vec<_> = (0..10).map(|n| careerbrew_vault::json_yaml::json_read(
            &format!(r#"{{"id":"p-{n}","kind":"plugin","origin":"plugin:demo","status":"dismissed","decided_group":"all","decided_at":"2026-10-20T10:00:{n:02}Z"}}"#)
        ).unwrap()).collect();
        let now = "2026-10-21T00:00:00Z".parse().unwrap();
        let result = inbox_counts(&items, None, now).unwrap();
        let counts = &result[&("plugin".into(), "plugin:demo".into())];
        assert_eq!((counts.accepted, counts.dismissed), (0, 1));
        assert_eq!(weight_of(Some(counts)), 0.667);
    }
}
