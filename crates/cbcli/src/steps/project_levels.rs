//! Project levels (#20) in the session list, the day brief and the day plan.
//! Also the window before a meeting (#21).
//! A home where no project has a level or a window gets the same output as before.

use crate::steps::Ctx;
use crate::Outcome;
use careerbrew_day::loader::{self, DayPlan};
use careerbrew_day::meetings::{Calendar, Fetch};
use careerbrew_projects::levels::Level;
use careerbrew_projects::projects;
use careerbrew_vault::canon::Canon;
use chrono::{Days, NaiveDate};
use serde_json::{json, Value};
use std::path::Path;

/// The fewest days of the calendar read for the next meeting.
const HORIZON: i64 = 35;

/// Where a project with a meeting window stands today.
enum Window {
    Open,
    /// `next` is the day the next window starts, if a meeting is in sight.
    /// `meeting` is private text: show it only where business reading is on.
    Closed {
        meeting: String,
        next: Option<String>,
    },
    /// No calendar could answer. Nothing is blocked.
    Unchecked,
}

struct Calendars {
    calendar: Option<Calendar>,
    today: i64,
    work_days: Vec<i64>,
}

/// The weekday numbers of `work_days`, Monday is 0. The personal setting
/// wins over the selected team's defaults.
fn work_days(root: &Path, store: &careerbrew_vault::store::Store) -> Vec<i64> {
    let settings = store
        .read_yaml(&root.join("settings.yaml"), Canon::Null, false)
        .map(|saved| careerbrew_setup::value::from_canon(&saved))
        .unwrap_or_default();
    let saved = careerbrew_day::promises::effective_work_days(root, &settings)
        .ok()
        .flatten();
    let days: Vec<i64> = saved
        .as_ref()
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_i64)
        .filter(|n| (0..7).contains(n))
        .collect();
    if days.is_empty() {
        vec![0, 1, 2, 3, 4]
    } else {
        days
    }
}

/// Day 0, 1 January 1970, was a Thursday.
fn works(work_days: &[i64], day: i64) -> bool {
    work_days.contains(&(day + 3).rem_euclid(7))
}

/// The workdays a window opens before its meeting.
fn before(record: &Value) -> i64 {
    record
        .get("window_days")
        .and_then(Value::as_i64)
        .unwrap_or(1)
        .clamp(0, 20)
}

/// The calendar days to read: every meeting whose window could be open today.
fn horizon(work_days: &[i64], today: i64, before: i64) -> i64 {
    let (mut day, mut left) = (today, before);
    while left >= 0 {
        if works(work_days, day) {
            left -= 1;
        }
        day += 1;
    }
    HORIZON.max(day - today)
}

/// The calendars as they look on `on`, or today.
fn read_calendars(
    root: &Path,
    open: &[(String, Value)],
    on: Option<NaiveDate>,
) -> Option<Calendars> {
    let now = careerbrew_teacher::now_local(root).naive_local();
    let now = on.and_then(|day| day.and_hms_opt(0, 0, 0)).unwrap_or(now);
    let context = careerbrew_vault::transfer::Context::from_env().ok()?;
    let store = context.store();
    let mut plan = DayPlan::new(now.and_utc().timestamp_micros());
    let work_days = work_days(root, &store);
    plan.days = open
        .iter()
        .filter(|(_, record)| record.get("window_before").is_some())
        .map(|(_, record)| horizon(&work_days, plan.day.0, before(record)))
        .max()
        .unwrap_or(HORIZON);
    plan.remote_calendars = true;
    plan.calendar_fetch = Fetch::Tolerant;
    Some(Calendars {
        calendar: loader::calendar(root, &store, &plan),
        today: plan.day.0,
        work_days,
    })
}

fn date(day: i64) -> Option<String> {
    let epoch = NaiveDate::from_ymd_opt(1970, 1, 1)?;
    let date = epoch.checked_add_days(Days::new(u64::try_from(day).ok()?))?;
    Some(date.to_string())
}

/// The window of one record, or None when it has none.
fn window(record: &Value, calendars: &Calendars) -> Option<Window> {
    let meeting = record.get("window_before")?.as_str()?.to_owned();
    let before = before(record);
    let Some(calendar) = calendars.calendar.as_ref().filter(|c| c.connected) else {
        return Some(Window::Unchecked);
    };
    let wanted = meeting.to_lowercase();
    let today = calendars.today;
    let end = today + horizon(&calendars.work_days, today, before);
    let found = (today..end).find(|day| {
        calendar
            .day(*day)
            .iter()
            .any(|event| event.title.to_lowercase().contains(&wanted))
    });
    let start = found.map(|found| {
        let (mut start, mut left) = (found, before);
        while left > 0 {
            start -= 1;
            if works(&calendars.work_days, start) {
                left -= 1;
            }
        }
        start
    });
    if start.is_some_and(|start| today >= start) {
        return Some(Window::Open);
    }
    // A day no source answered for may hide an earlier meeting.
    let gap = (today..found.unwrap_or(end)).any(|day| !calendar.errors_on(day).is_empty());
    Some(if gap {
        Window::Unchecked
    } else {
        Window::Closed {
            meeting,
            next: start.and_then(date),
        }
    })
}

/// Why no session may open for this project today.
pub(crate) fn outside_window(root: &Path, project: &str, show: bool) -> Option<String> {
    let open = open_projects(root);
    let at = open.iter().position(|(name, _)| name == project)?;
    let record = &open[at].1;
    record.get("window_before")?;
    let calendars = read_calendars(root, &open[at..=at], None)?;
    let why = match window(record, &calendars)? {
        Window::Closed {
            next: Some(day), ..
        } => format!("the next window starts {day}"),
        Window::Closed { meeting, .. } if show => {
            format!("no \"{meeting}\" meeting in sight for its window")
        }
        Window::Closed { .. } => "no meeting for its window is in sight".to_owned(),
        Window::Open | Window::Unchecked => return None,
    };
    Some(format!(
        "{project} is outside its meeting window: {why}. To open it anyway, clear the window: careerbrew work project set {project} --window-before none"
    ))
}

/// The projects that are not inactive, by name.
fn open_projects(root: &Path) -> Vec<(String, Value)> {
    let every = projects::load(root).unwrap_or_default();
    let mut open: Vec<(String, Value)> = every
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(_, record)| projects::status_fields(record)["status"] != "inactive")
        .map(|(name, record)| (name.clone(), record.clone()))
        .collect();
    open.sort_by(|a, b| a.0.cmp(&b.0));
    open
}

fn level_of(open: &[(String, Value)], project: &str) -> Level {
    open.iter()
        .find(|(name, _)| name == project)
        .map_or(Level::Unset, |(_, record)| Level::of(record))
}

fn project_of(row: &Value) -> &str {
    row.get("project").and_then(Value::as_str).unwrap_or("")
}

/// Session rows with focus projects first and background ones last.
pub(crate) fn sort_sessions(root: &Path, rows: &mut [Value]) {
    let open = open_projects(root);
    rows.sort_by_key(|row| level_of(&open, project_of(row)));
}

/// `says` has one line for each row and then the totals. The lines of the
/// background sessions become one. `show` is false where names are hidden.
pub(crate) fn fold_sessions(root: &Path, rows: &[Value], show: bool, says: &mut Vec<String>) {
    let open = open_projects(root);
    let Some(first) = rows
        .iter()
        .position(|row| level_of(&open, project_of(row)) == Level::Background)
    else {
        return;
    };
    let end = rows.len().min(says.len());
    let line = if show {
        let names: Vec<String> = rows[first..]
            .iter()
            .map(|row| {
                let id = row.get("id").and_then(Value::as_str).unwrap_or("");
                format!("{} ({id})", project_of(row))
            })
            .collect();
        format!("background: {}", names.join(", "))
    } else {
        format!("background: {} session(s)", rows.len() - first)
    };
    says.splice(first..end, [line]);
}

/// The `projects` part of the day brief, or None when nothing is set.
pub(crate) fn brief(root: &Path, show: bool, on: Option<NaiveDate>) -> Option<Value> {
    let open = open_projects(root);
    let named = |level| -> Vec<&str> {
        open.iter()
            .filter(|(_, record)| Level::of(record) == level)
            .map(|(name, _)| name.as_str())
            .collect()
    };
    let (focus, background) = (named(Level::Focus), named(Level::Background));
    let (waiting, unchecked) = windows(root, &open, show, on);
    if focus.is_empty() && background.is_empty() && waiting.is_empty() && unchecked.is_empty() {
        return None;
    }
    let mut out = serde_json::Map::new();
    out.insert("focus".into(), json!(focus));
    out.insert("background".into(), json!(background.join(", ")));
    if !waiting.is_empty() {
        out.insert("waiting".into(), Value::Array(waiting));
    }
    if !unchecked.is_empty() {
        out.insert("unchecked".into(), json!(unchecked));
    }
    out.insert(
        "rule".into(),
        json!("After promises, open sessions for focus projects first, then projects with no level. Open a background project only when work_session_cap still has room, and report background projects in one line. Open no session for a project in `waiting`."),
    );
    Some(Value::Object(out))
}

/// The projects outside their window, and those no calendar could answer for.
fn windows<'a>(
    root: &Path,
    open: &'a [(String, Value)],
    show: bool,
    on: Option<NaiveDate>,
) -> (Vec<Value>, Vec<&'a str>) {
    let (mut waiting, mut unchecked) = (Vec::new(), Vec::new());
    if !open
        .iter()
        .any(|(_, record)| record.get("window_before").is_some())
    {
        return (waiting, unchecked);
    }
    let Some(calendars) = read_calendars(root, open, on) else {
        return (waiting, unchecked);
    };
    for (name, record) in open {
        match window(record, &calendars) {
            Some(Window::Closed { meeting, next }) => waiting.push(match next {
                Some(day) => json!({"project": name, "next_window": day}),
                None if show => json!({"project": name, "meeting": meeting}),
                None => json!({"project": name}),
            }),
            Some(Window::Unchecked) => unchecked.push(name.as_str()),
            Some(Window::Open) | None => {}
        }
    }
    (waiting, unchecked)
}

/// The same brief under the day plan text.
pub(crate) fn under_plan(ctx: &Ctx, date: Option<&str>, mut outcome: Outcome) -> Outcome {
    let show = ctx.business_visibility() == Some(true);
    let on = date.and_then(|day| day.parse().ok());
    let Some(brief) = brief(&ctx.root, show, on).filter(|_| outcome.code == 0) else {
        return outcome;
    };
    let focus: Vec<&str> = brief["focus"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    if !focus.is_empty() {
        outcome
            .stdout
            .push_str(&format!("focus projects: {}\n", focus.join(", ")));
    }
    if let Some(names) = brief["background"].as_str().filter(|s| !s.is_empty()) {
        outcome
            .stdout
            .push_str(&format!("background projects: {names}\n"));
    }
    for row in brief["waiting"].as_array().into_iter().flatten() {
        let name = row["project"].as_str().unwrap_or("");
        let line = match row["next_window"].as_str() {
            Some(day) => format!("{name}: next window starts {day}\n"),
            None => format!("{name}: no meeting for its window is in sight\n"),
        };
        outcome.stdout.push_str(&line);
    }
    outcome
}
