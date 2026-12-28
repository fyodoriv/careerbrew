//! `work.standup`: the settings, the window and the stored inputs of the
//! standup report (issue #110), shared by `careerbrew work standup` and
//! `GET /api/standup`. None means Python has to answer.

use crate::clock::{py_now, read_map_yaml, zone_name};
use careerbrew_career::{standup, when};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::Path;

/// The standup settings `standup.window` reads, in the forms served here.
pub struct StandupCfg {
    pub days: Vec<i64>,
    pub hh: u32,
    pub mm: u32,
    pub minutes: i64,
    pub mode: String,
    pub tz: String,
    pub proof_minutes: i64,
    pub me: Vec<String>,
    /// Minutes before the standup the day watcher builds the page; 0: off.
    pub prep_minutes: i64,
    /// The owner or the team set `standup_time`.
    pub time_set: bool,
    ranked: Vec<Value>,
}

/// The window `standup.window` returns, as the report prints it.
pub struct StandupWindow {
    pub range: standup::Window,
    pub end_day: String,
    pub since: String,
    pub until: String,
    pub compares: String,
    pub tz_name: String,
}

fn strings(value: Option<&Value>) -> Option<Vec<String>> {
    value?
        .as_array()?
        .iter()
        .map(|item| item.as_str().map(str::to_owned))
        .collect()
}

/// `standup.window`'s settings, or None for a value Python could read
/// another way or crash on.
pub fn cfg(root: &Path) -> Option<StandupCfg> {
    let mut settings = read_map_yaml(&root.join("settings.yaml"))?;
    for (key, (value, _)) in careerbrew_career::strategy::team_layers(root)? {
        if key.starts_with("standup_") || key == "project_priority" {
            settings
                .entry(key)
                .or_insert_with(|| careerbrew_setup::value::from_canon(&value));
        }
    }
    let falsy = |key: &str| !careerbrew_career::truthy(settings.get(key));
    let days: Vec<i64> = match settings.get("standup_days") {
        None => vec![0, 1, 2, 3, 4],
        Some(value) => value
            .as_array()?
            .iter()
            .map(|d| if d.is_boolean() { None } else { d.as_i64() })
            .collect::<Option<_>>()?,
    };
    if days.is_empty() {
        return None;
    }
    let time = match settings.get("standup_time") {
        None => "10:00",
        Some(value) => value.as_str()?,
    };
    let (h, m) = time.split_once(':')?;
    let short =
        |part: &str| (1..=2).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_digit());
    if !short(h) || !short(m) {
        return None;
    }
    let (hh, mm): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    if hh > 23 || mm > 59 {
        return None;
    }
    let minutes = match settings.get("standup_minutes") {
        None => 15,
        Some(value) if !value.is_boolean() => value.as_i64()?,
        Some(_) => return None,
    };
    if !(0..=100_000).contains(&minutes) {
        return None;
    }
    let mode = if falsy("standup_window") {
        "previous-day"
    } else {
        // Only previous-day excludes today's meeting. The report shows the original label.
        settings.get("standup_window")?.as_str()?
    }
    .to_owned();
    let proof_minutes = match settings.get("standup_proof_minutes") {
        None => 60,
        Some(v) => v.as_i64()?,
    };
    let me = if falsy("standup_me") {
        vec![]
    } else {
        strings(settings.get("standup_me"))?
    };
    let ranked = if falsy("project_priority") {
        Vec::new()
    } else {
        let priority = settings.get("project_priority")?;
        strings(Some(priority))?;
        careerbrew_projects::project_priority::entries_from(priority)
    };
    let tz = if falsy("standup_tz") {
        zone_name(root)?
    } else {
        let name = settings.get("standup_tz")?.as_str()?;
        let shape = name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_+-/".contains(&b));
        if !shape || when::zone(name).is_err() {
            return None;
        }
        name.to_owned()
    };
    let prep_minutes = settings
        .get("standup_prep_minutes")
        .and_then(Value::as_i64)
        .filter(|m| (0..=240).contains(m))
        .unwrap_or(0);
    let time_set = settings.contains_key("standup_time");
    Some(StandupCfg {
        days,
        hh,
        mm,
        minutes,
        mode,
        tz,
        proof_minutes,
        me,
        prep_minutes,
        time_set,
        ranked,
    })
}

/// `standup.window(now)`, using the standup zone and the local schedule.
pub fn window(root: &Path, cfg: &StandupCfg) -> Option<StandupWindow> {
    let tz = when::zone(&cfg.tz).ok()?;
    let end = when::into(&py_now(root)?, tz);
    let end_naive = end.naive_local();
    let end_wall = end_naive.and_utc().timestamp();
    let mut day = end.date_naive();
    if cfg.mode == "previous-day" {
        day = day.pred_opt()?;
    }
    for _ in 0..15 {
        let weekday: i64 = day.format("%u").to_string().parse::<i64>().ok()? - 1;
        if cfg.days.contains(&weekday) {
            let start_naive = day.and_hms_opt(cfg.hh, cfg.mm, 0)?;
            let start_wall = start_naive.and_utc().timestamp();
            if start_wall + cfg.minutes * 60 <= end_wall {
                let start = when::attach(start_naive, tz);
                let label = "%a %b %d, %H:%M";
                return Some(StandupWindow {
                    range: standup::Window {
                        start,
                        end,
                        zone: tz,
                        minutes: cfg.proof_minutes,
                    },
                    end_day: end.date_naive().to_string(),
                    since: when::strftime(&start, label),
                    until: when::strftime(&end, label),
                    compares: when::strftime(&start, "%a %b %d"),
                    tz_name: cfg.tz.clone(),
                });
            }
        }
        day = day.pred_opt()?;
    }
    None
}

/// The rows of a JSONL store file, or None when a line break, a read or a
/// row could read another way in Python.
fn jsonl(path: &Path) -> Option<Vec<Value>> {
    let context = careerbrew_vault::transfer::Context::from_env().ok()?;
    let store = context.store();
    let text = store
        .read_text(path, Some(""), true)
        .ok()?
        .unwrap_or_default();
    if text.chars().any(|c| {
        matches!(
            c,
            '\r' | '\u{0b}'
                | '\u{0c}'
                | '\u{1c}'
                | '\u{1d}'
                | '\u{1e}'
                | '\u{85}'
                | '\u{2028}'
                | '\u{2029}'
        )
    }) {
        return None;
    }
    Some(
        store
            .read_jsonl(path, true)
            .ok()?
            .iter()
            .map(careerbrew_setup::value::from_canon)
            .collect(),
    )
}

/// `standup.updated(saved_at, w)` interprets a local saved time in the calendar zone.
pub fn updated(root: &Path, saved_at: &str, w: &StandupWindow, cfg: &StandupCfg) -> Option<String> {
    if saved_at.is_empty() {
        return Some(String::new());
    }
    let (naive, offset) = when::parse(crate::strip(saved_at)).ok()?;
    let stamp = match offset {
        Some(offset) => when::fixed(naive, offset),
        None => when::attach(naive, when::zone(&zone_name(root)?).ok()?),
    };
    let at = when::into(&stamp, when::zone(&cfg.tz).ok()?);
    Some(if at.date_naive().to_string() == w.end_day {
        format!("updated {}", when::strftime(&at, "%H:%M"))
    } else {
        format!("updated {}", when::strftime(&at, "%a %b %d, %H:%M"))
    })
}

/// The report over the stored evidence, feed and project ranking.
pub fn report(
    root: &Path,
    cfg: &StandupCfg,
    w: &StandupWindow,
    saved: &Value,
    notes: &Value,
) -> Option<standup::Report> {
    standup::build(
        &w.range,
        standup::Inputs {
            saved,
            notes,
            evidence: &jsonl(&root.join("work/evidence.jsonl"))?,
            feed: &jsonl(&root.join("work/feed/events.jsonl"))?,
            ranked: &cfg.ranked,
            me: &cfg.me,
            terms: &saved_terms(root)?,
        },
    )
}

/// Every command that prints a report loads this list and stops without it.
fn saved_terms(root: &Path) -> Option<Vec<String>> {
    careerbrew_setup::redaction::terms_for_print(root).ok()
}

/// `standup.load_rows()`: the stored rows, normalized again as Python does.
pub fn load_rows(root: &Path) -> Option<Value> {
    let data = careerbrew_career::read_json(&root.join("work/standup.json"), json!({})).ok()?;
    if !data["rows"].is_array() {
        return Some(json!({}));
    }
    let saved_at = match data.get("saved_at") {
        None | Some(Value::Null) => "",
        Some(value) => value.as_str()?,
    };
    standup::parse_rows(&data, saved_at, &saved_terms(root)?)
}

/// `standup.due` for a live cycle with saved rows.
pub fn live_due(root: &Path, state: &Value, fresh: &[Value]) -> Option<Option<&'static str>> {
    use chrono::{Datelike, Duration, NaiveTime};
    let cfg = cfg(root)?;
    let saved = load_rows(root)?;
    if saved["rows"].as_array().is_none_or(Vec::is_empty) {
        return Some(None);
    }
    let now = py_now(root)?;
    if standup::matches_live_rows(&saved, fresh, now)? {
        return Some(Some("match"));
    }
    let last = state["standup_at"].as_str().unwrap_or_default();
    let previous = careerbrew_vault::clock::aware_at(last);
    if previous.is_none_or(|last| now - last > Duration::minutes(60)) {
        return Some(Some("stale"));
    }
    let local = when::into(&now, when::zone(&cfg.tz).ok()?);
    let day = i64::from(local.weekday().num_days_from_monday());
    let start = NaiveTime::from_hms_opt(cfg.hh, cfg.mm, 0)?;
    let until = start - local.time();
    Some(
        (cfg.days.contains(&day) && until > Duration::zero() && until <= Duration::minutes(20))
            .then_some("standup next"),
    )
}

/// `standup.load_notes(w)`: the notes of this window; older ones are ignored.
fn load_notes(root: &Path, start: &str) -> Option<Value> {
    let data =
        careerbrew_career::read_json(&root.join("work/standup-notes.json"), json!({})).ok()?;
    let mut notes = json!({"talk": {}, "extra": [], "proof": null});
    if data["window"] == start {
        for key in ["talk", "extra"] {
            if careerbrew_career::truthy(data.get(key)) {
                notes[key] = data[key].clone();
            }
        }
        if data["proof"].is_object() {
            notes["proof"] = data["proof"].clone();
        }
        if !notes["talk"].is_object() || !notes["extra"].is_array() {
            return None;
        }
    }
    Some(notes)
}

/// `server.standup_view` without `feed_health`: `standup.build()` without the
/// failed rows. It reads only.
pub fn view(root: &Path) -> Option<Value> {
    let cfg = cfg(root)?;
    let w = window(root, &cfg)?;
    let saved = load_rows(root)?;
    let start = when::iso(&w.range.start);
    let notes = load_notes(root, &start)?;
    let saved_at = saved["saved_at"].as_str().unwrap_or("");
    let updated = updated(root, saved_at, &w, &cfg)?;
    let report = report(root, &cfg, &w, &saved, &notes)?;
    let rows = saved["rows"].as_array();
    let yours = report.yours;
    let passed = if report.gated { report.shown } else { 0 };
    let days: BTreeSet<i64> = cfg.days.iter().copied().collect();
    let by_group: Vec<Value> = report
        .groups
        .iter()
        .map(|(label, n)| json!([label, n]))
        .collect();
    Some(json!({
        "window": {
            "start": start,
            "end": when::iso(&w.range.end),
            "tz": w.tz_name,
            "since": w.since,
            "until": w.until,
            "days": days,
            "time": format!("{:02}:{:02}", cfg.hh, cfg.mm),
            "minutes": cfg.minutes,
            "mode": cfg.mode,
            "compares": w.compares,
        },
        "rows": report.rows,
        "groups": report.group_data,
        "hidden": report.hidden,
        "has_rows": rows.is_some_and(|r| !r.is_empty()),
        "cleared": rows.is_some_and(Vec::is_empty),
        "saved_at": saved_at,
        "updated": updated,
        "counts": {
            "actions": report.actions,
            "rows": rows.map_or(0, Vec::len),
            "shown": report.shown,
            "yours": yours,
            "matched": report.shown - yours,
            "hidden": report.hidden,
            "on_rows": report.on_rows,
            "by_group": by_group,
            "talked": report.talked,
            "extra": report.extra,
            "gated": report.gated,
            "passed": passed,
            "failed": report.failed.len(),
        },
        "page": root.join("out/standup.html").to_str()?,
    }))
}
