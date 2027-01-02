//! Day watch checkpoints. Providers belong to one invocation. The work-day
//! executor supplies a clock, resource usage and source actions. It must
//! select all its providers before the first call.
use crate::{results, value_error, Result};
use careerbrew_feed::{emit, read_json, write_json};
use careerbrew_vault::{canon::Canon, lock::with_exact_lock};
use chrono::{NaiveDate, NaiveDateTime, NaiveTime};
use serde_json::{json, Value};
use std::path::Path;

const STATE: &str = "day/watch.json";
const CURSORS: &str = "day/cursors.json";
const SOURCES: [(&str, i64); 6] = [
    ("feed", 900),
    ("evidence", 0),
    ("memory", 0),
    ("calendar", 900),
    ("mail", 900),
    ("changes", 3600),
];

#[derive(Default)]
pub struct Batch {
    pub rows: Vec<Value>,
    /// A good account can deliver rows even if another account failed.
    pub incomplete_mail: bool,
}

pub trait Providers {
    fn wall_time(&self) -> NaiveDateTime;
    fn collect(&mut self, name: &str, day: NaiveDate, mail_days: i64) -> Result<Batch>;
    /// Rebuild after changes, otherwise learn from retained sent updates.
    /// Then run notifications, telemetry and the daily scan.
    fn finish(&mut self, day: NaiveDate, rebuild: bool, new_mail: usize) -> Result<()>;
    /// CPU milliseconds since the start of this pass and peak RSS in MB.
    fn usage(&self) -> (i64, f64);
}

fn stamp(time: NaiveDateTime) -> String {
    time.format("%Y-%m-%dT%H:%M:%S").to_string()
}

fn elapsed(time: NaiveDateTime, at: &str) -> Result<chrono::Duration> {
    let last = at
        .parse::<NaiveDateTime>()
        .map_err(|_| value_error("invalid watch cursor"))?;
    Ok(time - last)
}

/// `watch.MAX_INTERVAL`: the longest back-off, in seconds.
const MAX_INTERVAL: u64 = 1800;

/// `watch.loop`: the wait after a turn. New rows return to `base`; a quiet
/// turn doubles the last wait, up to `MAX_INTERVAL`.
pub fn next_wait(base: u64, wait: u64, added: u64) -> u64 {
    if added > 0 {
        base
    } else {
        MAX_INTERVAL.min(wait.saturating_mul(2))
    }
}

/// A work hour as `planner._at` reads it: two numbers around one colon, each
/// as Python's `int` takes it, including Unicode decimal digits.
pub fn python_hour(text: &str) -> Option<(u32, u32)> {
    let number = |part: &str| {
        let part = part.trim();
        let digits = part.strip_prefix(['+', '-']).unwrap_or(part);
        digits
            .split('_')
            .all(|run| !run.is_empty() && run.bytes().all(|b| b.is_ascii_digit()))
            .then(|| part.replace('_', "").parse::<i64>().ok())
            .flatten()
    };
    let normalized;
    let text = if text.is_ascii() {
        text
    } else {
        normalized = careerbrew_policy::text::ascii_digits(text);
        &normalized
    };
    let (hour, minute) = text.split_once(':')?;
    let (hour, minute) = (number(hour)?, number(minute)?);
    ((0..24).contains(&hour) && (0..60).contains(&minute))
        .then(|| Some((u32::try_from(hour).ok()?, u32::try_from(minute).ok()?)))
        .flatten()
}

/// `watch._in_work_hours`: from 30 minutes before `start` to 30 minutes
/// after `end` (`HH:MM`). None for a time Python would refuse.
pub fn in_work_hours(
    now: NaiveDateTime,
    start: &str,
    end: &str,
    weekends: bool,
    schedule: &crate::planner::Inputs,
) -> Option<bool> {
    // Weekday collection continues on days off. A configured weekend
    // workday collects too, even without the weekend override.
    let day = (now.date() - NaiveDate::default()).num_days();
    if !weekends
        && !schedule.workday(day)
        && !crate::planner::is_workday(&crate::planner::DEFAULT_WORK_DAYS, day)
    {
        return Some(false);
    }
    let at = |text: &str| {
        let (h, m) = python_hour(text)?;
        let time = NaiveTime::from_hms_opt(h, m, 0)?;
        Some(now.date().and_time(time))
    };
    let margin = chrono::Duration::minutes(30);
    // Python reads both hours before it compares one of them.
    let (start, end) = (at(start)?, at(end)?);
    Some(start - margin <= now && now <= end + margin)
}

pub fn state(root: &Path) -> Result<Value> {
    let mut state = read_json(root, STATE, Value::Null)?;
    if !crate::truthy(Some(&state)) {
        state = json!({"state":"off"});
    }
    let fields = state
        .as_object_mut()
        .ok_or_else(|| value_error("invalid watcher state"))?;
    let upgrade = fields
        .get("version")
        .map_or(Some(true), old_version)
        .ok_or_else(|| value_error("unsupported watcher state version"))?;
    if upgrade {
        fields.entry("reloads").or_insert(json!(0));
        fields.entry("cpu_history").or_insert(json!([]));
        fields.insert("version".into(), json!(2));
    }
    Ok(state)
}

/// The status fields that both the CLI and a live panel must be able to read.
/// Older watchers can omit the process, counter and last cycle.
pub struct Status<'a> {
    pub mode: &'a str,
    pub pid: Option<u64>,
    pub reloads: u64,
    pub at: &'a str,
    pub added: Option<&'a serde_json::Number>,
    pub cpu_ms: Option<&'a serde_json::Number>,
    pub rss_mb: Option<&'a serde_json::Number>,
}

pub fn status(state: &Value) -> Option<Status<'_>> {
    let fields = state.as_object()?;
    if let Some(version) = fields.get("version") {
        old_version(version)?;
    }
    let mode = match fields.get("state") {
        Some(value) => value.as_str()?,
        None => "None",
    };
    if !matches!(mode, "on" | "paused" | "off" | "None") {
        return None;
    }
    let pid = match fields.get("pid") {
        None | Some(Value::Null) => None,
        Some(value) => Some(value.as_u64()?),
    };
    let reloads = match fields.get("reloads") {
        None => 0,
        Some(value) => value.as_u64()?,
    };
    let last = &state["last_cycle"];
    if !last.is_null() && !last.is_object() {
        return None;
    }
    let at = match last.get("at") {
        Some(value) => {
            let text = value.as_str()?;
            crate::parse_iso(text)?;
            text
        }
        None => "-",
    };
    let number = |key: &str| match last.get(key) {
        None => Some(None),
        Some(Value::Number(n)) => Some(Some(n)),
        _ => None,
    };
    Some(Status {
        mode,
        pid,
        reloads,
        at,
        added: number("added")?,
        cpu_ms: number("cpu_ms")?,
        rss_mb: number("rss_mb")?,
    })
}

/// Whether Python's `int(version)` selects the version 1 migration.
fn old_version(value: &Value) -> Option<bool> {
    match value {
        // False is 0 and true is 1. Both need the old-state defaults.
        Value::Bool(_) => Some(true),
        Value::Number(n) if n.is_i64() => n.as_i64().map(|n| n < 2),
        Value::Number(n) if n.is_u64() => Some(false),
        Value::Number(n) => n
            .as_f64()
            .filter(|n| n.is_finite())
            .map(|n| n.trunc() < 2.0),
        Value::String(text) => {
            let text = text.trim();
            let digits = text.strip_prefix(['+', '-']).unwrap_or(text);
            if !digits
                .split('_')
                .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
            {
                return None;
            }
            text.replace('_', "").parse::<i64>().ok().map(|n| n < 2)
        }
        _ => None,
    }
}

/// A failure to persist a checkpoint ends the pass. Retrying the whole
/// command at that point could repeat provider writes.
pub fn run_cycle(root: &Path, day: NaiveDate, providers: &mut impl Providers) -> Result<Value> {
    let mut cursors = read_json(root, CURSORS, json!({}))?;
    if !crate::truthy(Some(&cursors)) {
        cursors = json!({});
    }
    if !cursors.is_object() {
        return Err(value_error("invalid watcher checkpoints"));
    }
    let (mut added, mut mail) = (0usize, 0usize);
    for (name, gap) in SOURCES {
        if state(root)?["state"] == "paused" {
            break;
        }
        let previous = &cursors[name];
        let last = previous["at"].as_str().filter(|s| !s.is_empty());
        let good = previous["last_good"]
            .as_str()
            .filter(|s| !s.is_empty())
            .or_else(|| last.filter(|_| previous["ok"] != false));
        let started = providers.wall_time();
        if gap > 0 {
            if let Some(at) = last {
                // A time in the future is due: the clock moved back (#3072).
                if (0..gap).contains(&elapsed(started, at)?.num_seconds()) {
                    continue;
                }
            }
        }
        let attempt = (|| {
            let days = match (name, good) {
                ("mail", Some(at)) => (elapsed(started, at)?.num_days() + 1).clamp(1, 14),
                _ => 1,
            };
            let batch = providers.collect(name, day, days)?;
            let n = results::append(root, &batch.rows, day)?;
            added += n;
            if name == "mail" {
                mail = n;
                if batch.incomplete_mail {
                    return Err(crate::DayError::new(
                        "RuntimeError",
                        "incomplete mail check",
                    ));
                }
            }
            Ok(())
        })();
        let mut checkpoint = json!({"at":stamp(providers.wall_time()),"ok":attempt.is_ok()});
        if let Err(error) = attempt {
            checkpoint["error"] = json!(error.class);
            if name == "mail" {
                if let Some(at) = good {
                    checkpoint["last_good"] = json!(at);
                }
            }
            emit(
                root,
                "day.source.error",
                vec![
                    ("source_kind", Canon::Str(name.into())),
                    ("error", Canon::Str(error.class.into())),
                    ("story", Canon::Str("us-26".into())),
                ],
            )?;
        } else if name == "mail" {
            checkpoint["last_good"] = json!(stamp(started));
        }
        cursors[name] = checkpoint;
        write_json(root, CURSORS, &cursors)?;
    }
    let rebuild = added > 0 || !root.join(format!("day/log-{day}.md")).try_exists()?;
    providers.finish(day, rebuild, mail)?;
    let (cpu, rss) = providers.usage();
    emit(
        root,
        "day.cycle",
        vec![
            ("added", Canon::Int(added.into())),
            ("cpu_ms", Canon::Int(cpu.into())),
            ("rss_mb", Canon::Float(rss)),
        ],
    )?;
    let stats = json!({"added":added,"cpu_ms":cpu,"rss_mb":rss,"at":stamp(providers.wall_time())});
    with_exact_lock(&root.join("day/watch.state.lock"), || -> Result<()> {
        let mut current = state(root)?;
        let mut history = current["cpu_history"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        history.push(json!(cpu));
        history.drain(..history.len().saturating_sub(50));
        current["cpu_history"] = Value::Array(history);
        current["last_cycle"] = stats.clone();
        write_json(root, STATE, &current)
    })??;
    Ok(stats)
}
