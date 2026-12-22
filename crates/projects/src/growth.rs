//! `work/growth.py` in Rust: the growth report of a `grow` goal (US-133).
//!
//! The report is `Canon`, so its keys stay in Python's order. The top AI tasks
//! follow `priorities.rank`, whose promotion bonus this crate does not have, so
//! [`report`] serves at most one open AI task and leaves the rest to Python.

use crate::{field, float, priorities, python_round, read_jsonl, read_yaml, text, truthy};
use crate::{ProjectError, Result};
use careerbrew_vault::canon::Canon;
use chrono::{Datelike, NaiveDate};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::Path;

pub const SUGGEST: &str = "careerbrew goals set \"Grow into AI engineering\" --kind grow --topics \"ai engineering\" --minutes 30";
const NOTHING_FINISHED: &str = "no task was finished in the last 28 days";
const NOTHING_OPEN: &str = "no open task";
const WINDOW_DAYS: i64 = 28;

fn s(value: impl Into<String>) -> Canon {
    Canon::Str(value.into())
}

fn int(value: i64) -> Canon {
    Canon::Int(value.into())
}

fn map(pairs: Vec<(&str, Canon)>) -> Canon {
    Canon::Map(pairs.into_iter().map(|(k, v)| (s(k), v)).collect())
}

/// A repo file of the AI engineering curriculum.
fn curriculum(repo: &Path, name: &str) -> Result<Value> {
    yaml_file(&repo.join("knowledge/curricula/ai-engineering").join(name))
}

fn yaml_file(path: &Path) -> Result<Value> {
    let data = std::fs::read_to_string(path)?;
    let canon = careerbrew_vault::json_yaml::yaml_read(&data)
        .map_err(|_| ProjectError::value("invalid YAML"))?;
    Ok(careerbrew_setup::value::from_canon(&canon))
}

fn list(value: Option<&Value>) -> Vec<Value> {
    value.and_then(Value::as_array).cloned().unwrap_or_default()
}

/// ` word word `: lower-case words, so a phrase matches whole words only.
fn words(value: &str) -> String {
    let lower = value.to_lowercase();
    let parts = lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>();
    format!(" {} ", parts.join(" "))
}

/// `growth.area_of`: the `ai-<area>` tag, else the longest phrase in the title.
pub fn area_of(task: &Value, work: &Value) -> Option<String> {
    let areas = list(field(work, "areas"));
    for tag in list(field(task, "competencies")) {
        let tag = text(Some(&tag));
        if let Some(id) = tag.strip_prefix("ai-") {
            if areas.iter().any(|a| text(field(a, "id")) == id) {
                return Some(id.to_owned());
            }
        }
    }
    let title = words(&text(field(task, "title")));
    let (mut best, mut size) = (None, 0);
    for area in &areas {
        for phrase in list(field(area, "words")) {
            let phrase = text(Some(&phrase));
            if phrase.chars().count() > size && title.contains(&words(&phrase)) {
                best = Some(text(field(area, "id")));
                size = phrase.chars().count();
            }
        }
    }
    best
}

/// The first `grow` goal in the queue.
pub fn grow_goal(root: &Path) -> Result<Option<Value>> {
    let data = read_yaml(root, "goals.yaml", json!({}))?;
    Ok(list(field(&data, "queue"))
        .into_iter()
        .find(|goal| text(field(goal, "kind")) == "grow"))
}

fn months(since: &str, day: NaiveDate) -> i64 {
    let head = since.chars().take(10).collect::<String>();
    let Ok(start) = NaiveDate::parse_from_str(&head, "%Y-%m-%d") else {
        return 0;
    };
    let whole = i64::from(day.year() - start.year()) * 12 + i64::from(day.month())
        - i64::from(start.month())
        - i64::from(day.day() < start.day());
    whole.max(0)
}

fn hours(task: &Value) -> f64 {
    field(task, "actual_h")
        .and_then(float)
        .filter(|h| h.is_finite() && (0.05..=200.0).contains(h))
        .unwrap_or_else(|| priorities::estimate(task))
}

fn share(rows: &[(Option<String>, f64)]) -> Option<i64> {
    let total = rows.iter().map(|(_, h)| h).sum::<f64>();
    if total == 0.0 {
        return None;
    }
    let ai = rows
        .iter()
        .filter(|(area, _)| area.is_some())
        .map(|(_, h)| h)
        .sum::<f64>();
    Some(python_round(100.0 * ai / total, 0) as i64)
}

fn recent(task: &Value, day: NaiveDate) -> bool {
    let done = text(field(task, "done_at"))
        .chars()
        .take(10)
        .collect::<String>();
    let first = day - chrono::Duration::days(WINDOW_DAYS - 1);
    text(field(task, "status")) == "done"
        && first.format("%Y-%m-%d").to_string() <= done
        && done <= day.format("%Y-%m-%d").to_string()
}

/// `growth.bonus`: 1.5 to 2.5, more while the share is further below target.
pub fn bonus(now: Option<i64>, target: i64) -> f64 {
    let gap = match now {
        None => 1.0,
        Some(now) => ((target - now) as f64 / target as f64).clamp(0.0, 1.0),
    };
    python_round(1.5 + gap, 2)
}

fn optional(value: Option<i64>) -> Canon {
    value.map_or(Canon::Null, int)
}

/// `(solved exercise ids, confirmed lesson patterns)`.
fn progress(root: &Path) -> Result<(BTreeSet<String>, BTreeSet<String>)> {
    let solved = read_jsonl(root, "tutor/exercise-attempts.jsonl")?
        .iter()
        .filter(|row| truthy(field(row, "correct")))
        .map(|row| text(field(row, "exercise")))
        .collect();
    let context = crate::context()?;
    let state =
        context
            .store()
            .read_json(&root.join("teach/state.json"), Canon::Map(Vec::new()), true)?;
    let state = careerbrew_setup::value::from_canon(&state);
    let known = list(field(&state, "confirmed_patterns"))
        .iter()
        .map(|p| text(Some(p)))
        .collect();
    Ok((solved, known))
}

/// `(id, pattern)` of every exercise in the catalog.
fn exercise_patterns(repo: &Path) -> Result<Vec<(String, String)>> {
    let dir = std::env::var_os("CAREERBREW_EXERCISES")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| repo.join("knowledge/exercises"));
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir)?.flatten() {
        let path = entry.path();
        if path.extension().is_some_and(|ext| ext == "yaml") {
            let exercise = yaml_file(&path)?;
            out.push((
                text(field(&exercise, "id")),
                text(field(&exercise, "pattern")),
            ));
        }
    }
    Ok(out)
}

/// `growth.report(day)`, without task titles unless `show`. None: Python must
/// answer (two or more open AI tasks need the full ranking).
pub fn report(root: &Path, repo: &Path, day: NaiveDate, show: bool) -> Result<Option<Canon>> {
    let Some(goal) = grow_goal(root)? else {
        return Ok(Some(map(vec![
            ("goal", Canon::Null),
            ("suggest", s(SUGGEST)),
        ])));
    };
    let work = curriculum(repo, "work.yaml")?;
    let tasks = priorities::load(root)?;
    let areas_of = tasks.iter().map(|t| area_of(t, &work)).collect::<Vec<_>>();
    let finished = tasks
        .iter()
        .zip(&areas_of)
        .filter(|(t, _)| recent(t, day))
        .map(|(t, a)| (a.clone(), hours(t)))
        .collect::<Vec<_>>();
    let waiting = tasks
        .iter()
        .zip(&areas_of)
        .filter(|(t, _)| priorities::is_open(t))
        .map(|(t, a)| (a.clone(), priorities::estimate(t)))
        .collect::<Vec<_>>();
    let top = tasks
        .iter()
        .zip(&areas_of)
        .filter(|(t, a)| priorities::is_open(t) && a.is_some())
        .collect::<Vec<_>>();
    if top.len() > 1 {
        return Ok(None);
    }
    let ramp = |key: &str| {
        field(&work, "ramp")
            .and_then(|r| field(r, key))
            .and_then(Value::as_i64)
            .ok_or_else(|| ProjectError::value("work.yaml has no ramp"))
    };
    let since = text(field(&goal, "set_at"));
    let target = ramp("max")?.min(ramp("start")? + ramp("step")? * months(&since, day));
    let (now, open) = (share(&finished), share(&waiting));
    let amount = bonus(now, target);
    let (solved, known) = progress(root)?;
    let exercises = exercise_patterns(repo)?;
    let catalog = list(field(&curriculum(repo, "areas.yaml")?, "areas"));
    // (area id, lesson confirmed, finished work tasks)
    let mut state = Vec::new();
    let mut areas = Vec::new();
    for area in &catalog {
        let id = text(field(area, "id"));
        let pattern = field(area, "pattern").and_then(Value::as_str);
        let lesson = pattern.is_some_and(|p| known.contains(p));
        let mine = exercises
            .iter()
            .filter(|(_, p)| pattern == Some(p.as_str()))
            .collect::<Vec<_>>();
        let done = tasks
            .iter()
            .zip(&areas_of)
            .filter(|(t, a)| {
                text(field(t, "status")) == "done" && a.as_deref() == Some(id.as_str())
            })
            .count();
        areas.push(map(vec![
            ("id", s(id.clone())),
            ("title", s(text(field(area, "title")))),
            ("lesson", Canon::Bool(lesson)),
            (
                "solved",
                int(mine.iter().filter(|(e, _)| solved.contains(e)).count() as i64),
            ),
            ("exercises", int(mine.len() as i64)),
            ("done_tasks", int(done as i64)),
        ]));
        state.push((id, lesson, done));
    }
    let why = format!(
        "AI tasks rank {} points higher while your share is {} and the target is {target}%",
        crate::python_g(amount),
        now.map_or_else(|| "unknown".to_owned(), |n| format!("{n}%")),
    );
    let top = top
        .iter()
        .map(|(t, a)| {
            let mut row = vec![("id", s(text(field(t, "id"))))];
            if show {
                row.push(("title", s(text(field(t, "title")))));
            }
            row.push(("area", s(a.as_deref().unwrap_or_default())));
            map(row)
        })
        .collect();
    let topics = list(field(&goal, "topics"))
        .iter()
        .map(|t| s(text(Some(t))))
        .collect();
    let minutes = field(&goal, "minutes_per_day").and_then(Value::as_i64);
    Ok(Some(map(vec![
        (
            "goal",
            map(vec![
                ("title", s(text(field(&goal, "title")))),
                ("topics", Canon::List(topics)),
                ("minutes_per_day", optional(minutes)),
                ("set_at", s(since)),
            ]),
        ),
        (
            "share",
            map(vec![
                ("now", optional(now)),
                (
                    "now_why",
                    now.map_or_else(|| s(NOTHING_FINISHED), |_| Canon::Null),
                ),
                ("open", optional(open)),
                (
                    "open_why",
                    open.map_or_else(|| s(NOTHING_OPEN), |_| Canon::Null),
                ),
                ("target", int(target)),
            ]),
        ),
        ("tasks", Canon::List(top)),
        ("areas", Canon::List(areas)),
        ("moves", Canon::List(moves(&state, &tasks, &work))),
        (
            "push",
            map(vec![("bonus", Canon::Float(amount)), ("why", s(why))]),
        ),
    ])))
}

/// `growth.moves`: learned areas with no work first, then the next untaught.
fn moves(state: &[(String, bool, usize)], tasks: &[Value], work: &Value) -> Vec<Canon> {
    let taken = tasks
        .iter()
        .map(|t| words(&text(field(t, "title"))))
        .collect::<BTreeSet<_>>();
    let ready = state
        .iter()
        .filter(|(_, lesson, done)| *lesson && *done == 0);
    let later = state.iter().filter(|(_, lesson, _)| !*lesson);
    let catalog = list(field(work, "areas"));
    let mut out = Vec::new();
    for (id, _, _) in ready.chain(later) {
        let Some(area) = catalog.iter().find(|a| text(field(a, "id")) == *id) else {
            continue;
        };
        if taken.contains(&words(&text(field(area, "move")))) {
            continue;
        }
        let mut row = vec![("area", s(id.clone()))];
        for key in ["move", "benefit", "first_step", "evidence"] {
            row.push((key, s(text(field(area, key)))));
        }
        out.push(map(row));
        if out.len() == 3 {
            break;
        }
    }
    out
}

fn get<'a>(value: &'a Canon, key: &str) -> Option<&'a Canon> {
    let Canon::Map(pairs) = value else {
        return None;
    };
    pairs
        .iter()
        .find(|(k, _)| matches!(k, Canon::Str(k) if k == key))
        .map(|(_, v)| v)
}

/// A value as the text report prints it.
fn shown(value: Option<&Canon>) -> String {
    match value {
        Some(Canon::Str(t)) => t.clone(),
        Some(Canon::Int(n)) => n.to_string(),
        _ => String::new(),
    }
}

fn items<'a>(value: &'a Canon, key: &str) -> &'a [Canon] {
    match get(value, key) {
        Some(Canon::List(items)) => items,
        _ => &[],
    }
}

/// `growth.text`: the one-screen form.
pub fn screen(r: &Canon) -> String {
    let Some(goal) = get(r, "goal").filter(|g| !matches!(g, Canon::Null)) else {
        return format!("No growth goal yet. Only you set it, in your own terminal:\n  {SUGGEST}");
    };
    let empty = Canon::Null;
    let numbers = get(r, "share").unwrap_or(&empty);
    let pct = |value: &str, why: &str| match get(numbers, value) {
        Some(Canon::Int(n)) => format!("{n}%"),
        _ => shown(get(numbers, why)),
    };
    let mut lines = vec![
        format!("Growing into AI engineering: {}", shown(get(goal, "title"))),
        format!(
            "AI share of finished work (28 days): {}; target {}%; open tasks: {}",
            pct("now", "now_why"),
            shown(get(numbers, "target")),
            pct("open", "open_why"),
        ),
        format!("{}.", shown(get(r, "push").and_then(|p| get(p, "why")))),
    ];
    let tasks = items(r, "tasks");
    lines.push(if tasks.is_empty() {
        "Top AI tasks: none open".to_owned()
    } else {
        "Top AI tasks:".to_owned()
    });
    for t in tasks {
        let line = format!(
            "  {} [{}] {}",
            shown(get(t, "id")),
            shown(get(t, "area")),
            shown(get(t, "title"))
        );
        lines.push(line.trim_end().to_owned());
    }
    lines.push("Areas (lesson, exercises, work done):".to_owned());
    for a in items(r, "areas") {
        let learned = if matches!(get(a, "lesson"), Some(Canon::Bool(true))) {
            "learned"
        } else {
            "not yet"
        };
        lines.push(format!(
            "  {}: {learned}, {}/{}, {}",
            shown(get(a, "title")),
            shown(get(a, "solved")),
            shown(get(a, "exercises")),
            shown(get(a, "done_tasks")),
        ));
    }
    let next = items(r, "moves");
    lines.push(if next.is_empty() {
        "Next moves: all are already tasks".to_owned()
    } else {
        "Next moves:".to_owned()
    });
    for m in next {
        lines.push(format!(
            "  [{}] {}. First step: {}",
            shown(get(m, "area")),
            shown(get(m, "move")),
            shown(get(m, "first_step")),
        ));
    }
    lines.join("\n")
}
