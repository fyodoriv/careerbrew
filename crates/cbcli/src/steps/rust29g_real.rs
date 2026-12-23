//! rust-29g (#452): the inputs of a real home that `work focus`, `day
//! pm-grade` and `day send` now read natively, on top of rust-28c and
//! rust-28l.
//!
//! - The inbox's decisions: `inbox.open_items()` sorts the open items by
//!   their signal weight (`signals.weights`), so a kind and source the
//!   owner keeps dismissing sinks in the day log's "Open questions for me".
//!   Dismissed items and `day/signal-resets.json` are read here.
//! - The `timezone` setting (a zone name `chrono_tz` knows by that exact
//!   name) and any `pm_slack` text, which a non-owner run never prints.
//! - Files these commands never read: `telemetry.json`, `day/loops.json`
//!   and `work/feed/feed-cycle.json`.
//! - `day pm-grade --record`: `ladder_grade.record` keeps each tagged line
//!   as evidence and `evidence.note` writes one `work.note` row each.
//!
//! No state: every call reads the data root again.
use super::Ctx;
use super::{emit, field, COMPETENCIES, F};
use careerbrew_vault::canon::Canon;
use careerbrew_vault::store::Store;
use std::path::Path;

/// Files a real home keeps that these commands never read, the signal
/// resets `questions` reads, and the `.plaintext` marker (encryption off),
/// which the native store reads as `store` does.
pub(super) const UNREAD: &[&str] = &[
    ".plaintext",
    "telemetry.json",
    "day/loops.json",
    "work/feed/feed-cycle.json",
    "day/signal-resets.json",
];

/// A field as Python's `str(x or "")` reads a string: None when it is
/// missing, null, false or empty; refuses (outer None) any other value.
fn text(value: Option<&Canon>) -> Option<Option<&str>> {
    match value {
        None | Some(Canon::Null) | Some(Canon::Bool(false)) => Some(None),
        Some(Canon::Str(s)) if s.is_empty() => Some(None),
        Some(Canon::Str(s)) => Some(Some(s.as_str())),
        _ => None,
    }
}

/// `signals.key(item)`: its kind and `signals.source(item)`.
fn key(fields: &[(Canon, Canon)]) -> Option<(String, String)> {
    let kind = text(field(fields, "kind"))?.unwrap_or("").to_owned();
    let origin = text(field(fields, "origin"))?.unwrap_or("");
    if origin.starts_with("plugin:") {
        return Some((kind, origin.to_owned()));
    }
    let data: &[(Canon, Canon)] = match field(fields, "data") {
        None | Some(Canon::Null) => &[],
        Some(Canon::Map(pairs)) => pairs,
        Some(_) => return None,
    };
    if let Some(project) = text(field(data, "project"))? {
        return Some((kind, format!("project:{project}")));
    }
    if kind == "project" {
        if let Some(what) = text(field(data, "kind"))? {
            return Some((kind, what.to_owned()));
        }
    }
    let src = text(field(data, "source"))?.unwrap_or("careerbrew");
    let src = if src == "pr" { "github" } else { src };
    Some((kind, src.to_owned()))
}

/// `datetime.fromisoformat(value)` in UTC microseconds (a naive value is
/// UTC, as `signals._when` reads it), for the forms this port serves:
/// `YYYY-MM-DD`, or `YYYY-MM-DDTHH:MM[:SS[.ffffff]]` with no offset, `Z`
/// or `+HH:MM`. None refuses any other form.
fn iso_utc(value: &str) -> Option<i64> {
    let b = value.as_bytes();
    let num = |from: usize, to: usize| -> Option<u32> {
        if to > b.len() {
            return None;
        }
        let mut n = 0u32;
        for &d in &b[from..to] {
            if !d.is_ascii_digit() {
                return None;
            }
            n = n * 10 + u32::from(d - b'0');
        }
        Some(n)
    };
    if b.len() < 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let date =
        chrono::NaiveDate::from_ymd_opt(i32::try_from(num(0, 4)?).ok()?, num(5, 7)?, num(8, 10)?)?;
    let (mut hour, mut minute, mut second, mut micro, mut offset) = (0, 0, 0, 0, 0i64);
    let mut i = 10;
    if b.len() > 10 {
        if b[10] != b'T' || b.get(13) != Some(&b':') {
            return None;
        }
        hour = num(11, 13)?;
        minute = num(14, 16)?;
        i = 16;
        if b.get(i) == Some(&b':') {
            second = num(i + 1, i + 3)?;
            i += 3;
            if b.get(i) == Some(&b'.') {
                micro = num(i + 1, i + 7)?;
                i += 7;
            }
        }
        match b.get(i) {
            None => {}
            Some(b'Z') if i + 1 == b.len() => i += 1,
            Some(&sign @ (b'+' | b'-')) if i + 6 == b.len() && b[i + 3] == b':' => {
                let (oh, om) = (num(i + 1, i + 3)?, num(i + 4, i + 6)?);
                if oh > 23 || om > 59 {
                    return None;
                }
                offset = i64::from(oh * 3600 + om * 60);
                if sign == b'-' {
                    offset = -offset;
                }
                i += 6;
            }
            _ => return None,
        }
    }
    if i != b.len() {
        return None;
    }
    let at = date.and_hms_micro_opt(hour, minute, second, micro)?;
    Some(at.and_utc().timestamp_micros() - offset * 1_000_000)
}

/// One decided inbox item, as `signals._decided` reads it.
struct Decided {
    /// `_decided_at(i)` in UTC microseconds; `i64::MIN` when it is missing.
    at: i64,
    key: (String, String),
    dismissed: bool,
    group: Option<String>,
}

fn decided(fields: &[(Canon, Canon)], dismissed: bool) -> Option<Decided> {
    let at = match text(field(fields, "decided_at"))? {
        Some(at) => Some(at),
        None => text(field(fields, "created_at"))?,
    };
    Some(Decided {
        at: match at {
            Some(at) => iso_utc(at)?,
            None => i64::MIN,
        },
        key: key(fields)?,
        dismissed,
        group: text(field(fields, "decided_group"))?.map(str::to_owned),
    })
}

/// `signals._resets()`: each `kind|source` key and its reset time.
fn resets(store: &Store, root: &Path) -> Option<Vec<(String, i64)>> {
    let path = root.join("day/signal-resets.json");
    let pairs = match store.read_json(&path, Canon::Null, false).ok()? {
        Canon::Null => return Some(Vec::new()),
        Canon::Map(pairs) => pairs,
        _ => return None,
    };
    let mut out = Vec::new();
    match field(&pairs, "resets") {
        None | Some(Canon::Null) => {}
        Some(Canon::Map(rows)) => {
            for (k, v) in rows {
                let Canon::Str(k) = k else {
                    return None;
                };
                if let Some(since) = text(Some(v))? {
                    out.push((k.clone(), iso_utc(since)?));
                }
            }
        }
        Some(_) => return None,
    }
    Some(out)
}

/// `signals.weights(items)`: each key's weight from its decisions of the
/// last 90 days after its reset, one Accept all or Dismiss all once.
fn weights(store: &Store, root: &Path, rows: Vec<Decided>) -> Option<Vec<((String, String), f64)>> {
    const DAY_US: i64 = 86_400_000_000;
    let now = careerbrew_teacher::now_utc(root).timestamp_micros();
    let cut = now - 90 * DAY_US;
    let resets = resets(store, root)?;
    let mut kept: Vec<Decided> = rows
        .into_iter()
        .filter(|r| {
            if r.at < cut {
                return false;
            }
            let name = format!("{}|{}", r.key.0, r.key.1);
            resets
                .iter()
                .find(|(k, _)| *k == name)
                .is_none_or(|(_, since)| r.at > *since)
        })
        .collect();
    kept.sort_by_key(|r| r.at);
    let mut groups: Vec<String> = Vec::new();
    let mut counts: Vec<((String, String), i64, i64)> = Vec::new();
    for r in kept {
        if let Some(g) = &r.group {
            if groups.contains(g) {
                continue;
            }
            groups.push(g.clone());
        }
        let at = match counts.iter().position(|(k, _, _)| *k == r.key) {
            Some(at) => at,
            None => {
                counts.push((r.key.clone(), 0, 0));
                counts.len() - 1
            }
        };
        if r.dismissed {
            counts[at].2 += 1;
        } else {
            counts[at].1 += 1;
        }
    }
    Some(
        counts
            .into_iter()
            .map(|(k, a, d)| {
                #[allow(clippy::cast_precision_loss)]
                let raw = (2 * (a + 1)) as f64 / (a + d + 2) as f64;
                (k, careerbrew_career::py::round(raw.clamp(0.1, 1.0), 3))
            })
            .collect(),
    )
}

type OpenQuestion = (String, (String, String));

/// The part of an open item the day log can read.
fn open_question(fields: &[(Canon, Canon)], wide: bool) -> Option<Option<OpenQuestion>> {
    match field(fields, "type")? {
        Canon::Str(kind) if kind == "question" => {
            let Canon::Str(text) = field(fields, "text")? else {
                return None;
            };
            let key = if wide {
                key(fields)?
            } else {
                Default::default()
            };
            Some(Some((text.clone(), key)))
        }
        Canon::Str(kind) if kind == "proposal" => match field(fields, "kind") {
            Some(Canon::Str(kind)) if matches!(kind.as_str(), "agent-task" | "goal") => Some(None),
            Some(Canon::Str(kind)) if wide && kind == "source" => Some(None),
            _ => None,
        },
        _ => None,
    }
}

/// `[i["text"] for i in inbox.open_items() if i["type"] == "question"]`.
/// `wide` serves dismissed items and the signal weights; otherwise every
/// weight is 1.0 and a dismissed item refuses. None refuses.
pub(super) fn questions(store: &Store, root: &Path, wide: bool) -> Option<Vec<String>> {
    let top = match store
        .read_json(&root.join("day/inbox.json"), Canon::Null, false)
        .ok()?
    {
        Canon::Map(top) => top,
        _ => return None,
    };
    let items = match field(&top, "items") {
        None => return Some(Vec::new()),
        Some(Canon::List(items)) => items,
        Some(_) => return None,
    };
    questions_in(store, root, items, wide)
}

/// The day log's open questions over the planned inbox, before commit.
pub(super) fn questions_in(
    store: &Store,
    root: &Path,
    items: &[Canon],
    wide: bool,
) -> Option<Vec<String>> {
    let mut open = Vec::new();
    let mut done: Vec<Decided> = Vec::new();
    for item in items {
        let Canon::Map(fields) = item else {
            return None;
        };
        let Some(Canon::Str(status)) = field(fields, "status") else {
            return None;
        };
        if !matches!(field(fields, "type"), Some(Canon::Str(_))) {
            return None;
        }
        match status.as_str() {
            "open" => {}
            "expired" if wide => continue,
            "accepted" | "answered" | "dismissed" => {
                let dismissed = status == "dismissed";
                if dismissed && !wide {
                    return None;
                }
                if wide {
                    done.push(decided(fields, dismissed)?);
                }
                continue;
            }
            _ => return None,
        }
        open.extend(open_question(fields, wide)?);
    }
    if wide && !done.is_empty() {
        let weights = weights(store, root, done)?;
        let weight = |k: &(String, String)| {
            weights
                .iter()
                .find(|(w, _)| w == k)
                .map_or(1.0, |(_, w)| *w)
        };
        // A stable sort by `-weight`, as `open_items` sorts.
        open.sort_by(|a, b| {
            weight(&b.1)
                .partial_cmp(&weight(&a.1))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
    }
    Some(open.into_iter().map(|(text, _)| text).collect())
}

/// `ladder_grade.record(g, day)` for the draft's tagged lines, then one
/// `work.note` row per line kept (`evidence.note`). Returns how many.
pub(super) fn record(ctx: &Ctx, draft: &str, tagged: &[Vec<usize>], day: &str) -> Option<usize> {
    if tagged.iter().all(Vec::is_empty) {
        return Some(0);
    }
    let lines: Vec<serde_json::Value> = draft
        .lines()
        .filter(|l| !l.trim().is_empty())
        .zip(tagged)
        .map(|(line, dims)| {
            let dims: Vec<&str> = dims.iter().map(|&i| COMPETENCIES[i].0).collect();
            serde_json::json!({ "line": line, "dims": dims })
        })
        .collect();
    let graded = serde_json::json!({ "lines": lines });
    let added = careerbrew_career::ladder_grade::record(&graded, day).ok()?;
    for _ in 0..added {
        emit(ctx, "work.note", &[("status", F::S("ok"))]);
    }
    Some(added)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso_forms_read_like_fromisoformat() {
        assert_eq!(iso_utc("1970-01-02"), Some(86_400_000_000));
        assert_eq!(iso_utc("1970-01-01T00:01:00Z"), Some(60_000_000));
        assert_eq!(iso_utc("1970-01-01T01:00:00+01:00"), Some(0));
        assert_eq!(iso_utc("1970-01-01T00:00:00.000001"), Some(1));
        assert_eq!(iso_utc("1970-01-01 00:00:00"), None);
    }
}
