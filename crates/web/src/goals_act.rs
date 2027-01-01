//! `POST /api/goals` on the native front: `goals.set_long_term`,
//! `set_upcoming` and `set_queue`, with the day re-planned as
//! `planner.build(persist=True)` does.
//!
//! Preflight checks the plan before the first write. None forwards the request
//! to the Python handler, which then answers it, errors included:
//! - an unknown field or unexpected type. A queue save can also replace
//!   the long-term goals in the same request;
//! - a change Python refuses (a bad kind, title, date or minutes, two equal
//!   titles). A job-hunt goal on a corporate machine is refused here, with
//!   Python's sentence;
//! - an interview goal that names a company (its loop stays in Python);
//! - a home whose day plan this port cannot build: a plugin, projects, a
//!   calendar, an Outlook source, a setting that is not listed here, or a
//!   task, metrics row or saved plan that the planner does not read as Python
//!   does.

use crate::acts::pyyaml;
use crate::json::{self, J};
use crate::server::emit;
use crate::tutor_views::{cj, plain, sub, truthy};
use crate::views::Answer;
use careerbrew_day::planner::{self, Gate, Planner};
use careerbrew_teacher::{goals, seams};
use careerbrew_vault::canon::Canon;
use careerbrew_vault::transfer::Context;
use chrono::{DateTime, Datelike, FixedOffset, NaiveDate, Offset, TimeZone};
use serde_json::{Map, Value};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

type Pairs = Vec<(Canon, Canon)>;

fn s(text: &str) -> Canon {
    Canon::Str(text.to_owned())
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

fn text_of<'a>(value: &'a Canon, key: &str) -> Option<&'a str> {
    match get(value, key)? {
        Canon::Str(text) => Some(text),
        _ => None,
    }
}

/// Text without U+001C..U+001F, where Python's `split` and `strip` also cut.
fn plain_text(value: &Value) -> bool {
    value
        .as_str()
        .is_some_and(|t| !t.chars().any(|c| ('\u{1c}'..='\u{1f}').contains(&c)))
}

/// Null, empty, or `YYYY-MM-DD` as Python's `date.fromisoformat` takes it:
/// the date printed again is the input, and the year is at least 1.
fn plain_date(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(d) => {
            d.is_empty()
                || (d.len() == 10
                    && NaiveDate::parse_from_str(d, "%Y-%m-%d").is_ok_and(|day| {
                        day.year() >= 1 && day.format("%Y-%m-%d").to_string() == *d
                    }))
        }
        _ => false,
    }
}

/// A goal whose fields `_clean` reads the same way here.
fn plain_goal(goal: &Value) -> bool {
    let Some(fields) = goal.as_object() else {
        return false;
    };
    fields.iter().all(|(key, value)| match key.as_str() {
        "kind" | "id" | "company" | "set_at" => value.is_null() || plain_text(value),
        "title" => plain_text(value),
        "date" => plain_date(value),
        "topics" => value.is_null() || value.as_array().is_some_and(|a| a.iter().all(plain_text)),
        // A quoted whole number, typed by hand: `int()` reads it.
        "minutes_per_day" => {
            value.as_i64().is_some()
                || value.as_str().is_some_and(|text| {
                    (1..=4).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_digit())
                })
        }
        _ => true,
    })
}

/// `goals._clean`, with the keys in Python's order.
fn clean(ctx: &careerbrew_teacher::Ctx, goal: &Value) -> Option<Pairs> {
    if !plain_goal(goal) {
        return None;
    }
    let row = goals::clean(ctx, goal).ok()?;
    [
        "id",
        "kind",
        "title",
        "date",
        "company",
        "topics",
        "minutes_per_day",
        "set_at",
    ]
    .iter()
    .map(|key| Some((s(key), careerbrew_setup::value::to_canon(row.get(*key)?))))
    .collect()
}

/// `goals._current` over ordered goals.
fn current(queue: &[Canon], today: NaiveDate) -> Option<Option<Canon>> {
    let today = today.format("%Y-%m-%d").to_string();
    let mut ahead = Vec::new();
    let mut undated = None;
    for goal in queue {
        match get(goal, "date") {
            Some(Canon::Str(d)) if !d.is_empty() => {
                if d.as_str() >= today.as_str() {
                    ahead.push((d, goal));
                }
            }
            Some(value) if truthy(value) => return None,
            _ => {
                undated.get_or_insert(goal);
            }
        }
    }
    ahead.sort_by(|a, b| a.0.cmp(b.0));
    Some(ahead.first().map(|(_, g)| *g).or(undated).cloned())
}

/// A value the answer and the YAML file hold as Python does: no YAML date,
/// and only maps with distinct text keys.
fn jsonable(value: &Canon) -> bool {
    match value {
        Canon::Date(_) | Canon::DateTime(_) => false,
        Canon::List(items) => items.iter().all(jsonable),
        Canon::Map(pairs) => plain(value) && pairs.iter().all(|(_, v)| jsonable(v)),
        _ => true,
    }
}

/// The file without a YAML day or time as a long-term goal's `by`: the
/// owner can type one, and a queue edit writes it back as it is.
fn without_long_term_dates(data: &Canon) -> Canon {
    let mut data = data.clone();
    if let Canon::Map(pairs) = &mut data {
        for (key, rows) in pairs {
            let (Canon::Str(key), Canon::List(rows)) = (key, rows) else {
                continue;
            };
            if key != "long_term" {
                continue;
            }
            for row in rows {
                let Canon::Map(fields) = row else { continue };
                for (name, value) in fields {
                    if matches!(name, Canon::Str(name) if name == "by")
                        && matches!(value, Canon::Date(_) | Canon::DateTime(_))
                    {
                        *value = Canon::Null;
                    }
                }
            }
        }
    }
    data
}

/// The long-term goals as a JSON answer shows them: Python writes a YAML day
/// or time there as its text (`default=str`).
pub(crate) fn long_term_shown(rows: &Canon) -> Canon {
    let mut rows = rows.clone();
    if let Canon::List(rows) = &mut rows {
        for row in rows {
            let Canon::Map(fields) = row else { continue };
            for (name, value) in fields {
                if !matches!(name, Canon::Str(name) if name == "by") {
                    continue;
                }
                match value {
                    Canon::Date(day) => *value = Canon::Str(day.clone()),
                    Canon::DateTime(at) => *value = Canon::Str(at.replacen('T', " ", 1)),
                    _ => {}
                }
            }
        }
    }
    rows
}

/// Python's text of a saved YAML time is no `date.fromisoformat`, so it
/// refuses to save the long-term goals again. It drops a goal without text
/// before it reads the date.
fn saved_time_refusal(rows: &[Canon]) -> Option<(u16, String)> {
    let cut = |c: char| c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c);
    rows.iter()
        .any(|row| {
            matches!(get(row, "by"), Some(Canon::DateTime(_)))
                && get(row, "text")
                    .is_some_and(|t| !matches!(t, Canon::Str(t) if t.chars().all(cut)))
        })
        .then(|| (400, "by must be a date like 2026-11-05".to_owned()))
}

/// `goals.load()` of the saved file.
struct Saved {
    long_term: Canon,
    queue: Vec<Canon>,
    upcoming: Option<Canon>,
    history: Vec<Canon>,
}

fn load(ctx: &Context, path: &Path, today: NaiveDate) -> Option<Saved> {
    let data = ctx.store().read_yaml(path, Canon::Null, false).ok()?;
    let data = if truthy(&data) {
        data
    } else {
        Canon::Map(Vec::new())
    };
    if !matches!(data, Canon::Map(_)) || !jsonable(&without_long_term_dates(&data)) {
        return None;
    }
    let queue = match get(&data, "queue") {
        Some(Canon::Null) | None => match get(&data, "upcoming") {
            Some(goal) if truthy(goal) => vec![goal.clone()],
            _ => Vec::new(),
        },
        Some(Canon::List(items)) => items.clone(),
        Some(_) => return None,
    };
    if !queue.iter().all(|g| matches!(g, Canon::Map(_))) {
        return None;
    }
    let history = match get(&data, "history") {
        None => Vec::new(),
        Some(Canon::List(items)) => items.clone(),
        Some(_) => return None,
    };
    Some(Saved {
        long_term: get(&data, "long_term")
            .cloned()
            .unwrap_or(Canon::List(Vec::new())),
        upcoming: current(&queue, today)?,
        queue,
        history,
    })
}

fn failed() -> (u16, String) {
    (
        500,
        "server error: the change started but did not finish; check it before you repeat it"
            .to_owned(),
    )
}

/// The file `goals._save` writes, with the last 20 history rows, through
/// PyYAML's own emitter. None for a value it cannot write as Python does.
fn file_text(data: &Saved) -> Option<String> {
    let keep = data.history.len().saturating_sub(20);
    pyyaml::safe_dump(&Canon::Map(vec![
        (s("long_term"), data.long_term.clone()),
        (s("queue"), Canon::List(data.queue.clone())),
        (s("history"), Canon::List(data.history[keep..].to_vec())),
    ]))
}

fn save(ctx: &Context, path: &Path, text: &str) -> Result<(), (u16, String)> {
    ctx.store().write_text(path, text).map_err(|_| failed())
}

fn saved_fields(data: &Saved) -> Option<Vec<(&'static str, J)>> {
    Some(vec![
        ("long_term", cj(&long_term_shown(&data.long_term))?),
        ("queue", cj(&Canon::List(data.queue.clone()))?),
        (
            "upcoming",
            match &data.upcoming {
                Some(goal) => cj(goal)?,
                None => J::Null,
            },
        ),
        ("history", cj(&Canon::List(data.history.clone()))?),
    ])
}

fn updated(ctx: &Context, status: &str, items: usize) {
    emit(
        &ctx.root,
        "goals.update",
        vec![
            ("items", Canon::Int((items as i64).into())),
            ("status", s(status)),
        ],
    );
}

/// `goals._date` takes every form of `date.fromisoformat` and saves one form.
/// A value it refuses stays as it was sent.
fn iso_in(row: &mut Value, field: &str) {
    let Some(value) = row.get_mut(field) else {
        return;
    };
    let text = match value {
        Value::String(text) => text.clone(),
        Value::Number(n) if n.is_i64() => n.to_string(),
        _ => return,
    };
    if let Some(day) = crate::day_views::iso_day(&text) {
        *value = Value::String(day.format("%Y-%m-%d").to_string());
    }
}

/// The body with each sent goal date in the saved form.
fn with_iso_dates(body: &Map<String, Value>) -> Map<String, Value> {
    let mut body = body.clone();
    for (key, value) in &mut body {
        match (key.as_str(), value) {
            ("queue", Value::Array(rows)) => rows.iter_mut().for_each(|r| iso_in(r, "date")),
            ("long_term", Value::Array(rows)) => rows.iter_mut().for_each(|r| iso_in(r, "by")),
            ("upcoming", goal) => iso_in(goal, "date"),
            _ => {}
        }
    }
    body
}

const OLD_LIST: &str = "Your goals changed somewhere else, so nothing was saved";

/// True when each list the page says it saw is still the saved one. A save
/// sends a whole list, so an old list would delete what was added since.
/// None for another shape, as for any unknown field.
fn unchanged(data: &Saved, seen: &Value) -> Option<bool> {
    let mut same_all = true;
    for (key, rows) in seen.as_object()? {
        let saved = match key.as_str() {
            "queue" => Canon::List(data.queue.clone()),
            "long_term" => long_term_shown(&data.long_term),
            _ => return None,
        };
        same_all &= same(&careerbrew_setup::value::from_canon(&saved), rows);
    }
    Some(same_all)
}

/// Equal as the page reads them: a browser writes `90.0` as `90`, and it
/// never sends back the `_label` fields the server added.
fn same(saved: &Value, seen: &Value) -> bool {
    match (saved, seen) {
        (Value::Number(a), Value::Number(b)) => a.as_f64() == b.as_f64(),
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(a, b))
        }
        (Value::Object(a), Value::Object(b)) => {
            let fields =
                |m: &Map<String, Value>| m.keys().filter(|k| !k.ends_with("_label")).count();
            fields(a) == fields(b)
                && a.iter()
                    .filter(|(k, _)| !k.ends_with("_label"))
                    .all(|(k, v)| b.get(k).is_some_and(|w| same(v, w)))
        }
        _ => saved == seen,
    }
}

/// The served body shapes; None forwards the request.
pub(crate) fn post(ctx: &Context, repo: PathBuf, body: &Map<String, Value>) -> Option<Answer> {
    let terms = match careerbrew_setup::redaction::terms_for_print(&ctx.root) {
        Ok(terms) => terms,
        Err(reason) => return Some(Err((500, reason))),
    };
    let mut body = with_iso_dates(body);
    // The lists the page built its save on (#3079). A caller without them is not checked.
    let seen = body.remove("seen");
    let body = &body;
    let teacher = teacher(&repo)?;
    if teacher.root != ctx.root {
        return None;
    }
    let now = careerbrew_teacher::now_local(&ctx.root);
    let path = sub(&ctx.root, "goals.yaml")?;
    let _lock = careerbrew_vault::lock::acquire_parent(&path).ok()?;
    let data = load(ctx, &path, now.date_naive())?;
    if let Some(seen) = seen {
        if !unchanged(&data, &seen)? {
            return Some(Err((409, OLD_LIST.to_owned())));
        }
    }
    // Check both POST forms before a combined request can write long-term goals.
    let today = now.date_naive().to_string();
    let queue = body
        .get("queue")
        .and_then(Value::as_array)
        .into_iter()
        .flatten();
    for goal in body.get("upcoming").into_iter().chain(queue) {
        let Some(date) = goal
            .get("date")
            .filter(|d| plain_date(d))
            .and_then(Value::as_str)
        else {
            continue;
        };
        if date.is_empty() || date >= today.as_str() {
            continue;
        }
        // The form submits the whole queue. An existing goal can expire between visits.
        let retained = !body.contains_key("upcoming")
            && data.queue.iter().any(|saved| {
                let same = |key| text_of(saved, key) == goal.get(key).and_then(Value::as_str);
                // A goal with an id may get a new name.
                let known = goal.get("id").and_then(Value::as_str).is_some();
                same("date") && same(if known { "id" } else { "title" })
            });
        if !retained {
            return Some(Err((400, format!("{date} is in the past. Your goals are unchanged. Choose today ({today}) or a later date."))));
        }
    }
    if body.len() == 2 {
        let queue = body.get("queue")?.as_array()?;
        let items = body.get("long_term")?.as_array()?;
        let long_term = long_term_rows(items, &terms)?;
        if job_hunt_on_work_machine(ctx, &teacher, &kept_dates(queue, &data.queue)) {
            // Python saves the long-term goals, then refuses the queue.
            let read = || reload_long_term(ctx, &path, &data, now.date_naive());
            if let Err(e) = set_long_term(ctx, &path, read, items, &terms)? {
                return Some(Err(e));
            }
        }
        return set_queue(ctx, &teacher, data, queue, Some(long_term), &now);
    }
    if body.len() != 1 {
        return None;
    }
    let (key, value) = body.iter().next()?;
    match key.as_str() {
        "long_term" => set_long_term(
            ctx,
            &path,
            || reload_long_term(ctx, &path, &data, now.date_naive()),
            value.as_array()?,
            &terms,
        ),
        "queue" => set_queue(ctx, &teacher, data, value.as_array()?, None, &now),
        "upcoming" => {
            let queue = with_upcoming(&data, value)?;
            set_queue(ctx, &teacher, data, &queue, None, &now)
        }
        _ => None,
    }
}

/// `goals.set_upcoming`: the queue with the current goal replaced (null
/// removes it).
fn with_upcoming(data: &Saved, value: &Value) -> Option<Vec<Value>> {
    let mut queue = Vec::new();
    if !value.is_null() {
        let mut goal = value.as_object()?.clone();
        goal.insert("id".into(), Value::Null);
        queue.push(Value::Object(goal));
    }
    let dropped = match data.upcoming.as_ref().filter(|g| truthy(g)) {
        Some(current) => Some(get(current, "id")?),
        None => None,
    };
    for goal in &data.queue {
        if let Some(dropped) = dropped {
            if get(goal, "id")? == dropped {
                continue;
            }
        }
        queue.push(careerbrew_setup::value::from_canon(goal));
    }
    Some(queue)
}

/// A date can expire between saving the queue and retrying the plan.
/// Never insert a new goal on this path.
pub fn resume_dated_goal(
    ctx: &Context,
    repo: &Path,
    goal: &Value,
) -> Option<Result<String, (u16, String)>> {
    let teacher = teacher(repo)?;
    if teacher.root != ctx.root {
        return None;
    }
    let _lock = careerbrew_vault::lock::acquire_parent(&ctx.root.join("goals.yaml")).ok()?;
    let now = careerbrew_teacher::now_local(&ctx.root);
    resume_plan(
        ctx,
        &teacher,
        &now,
        &format!("# careerbrew pending set {goal}\n"),
    )
}

/// Owner CLI edits use the same planner and commit as the Goals page.
/// A refusal is possible only before the first write.
pub fn set_owner_goal(
    ctx: &Context,
    repo: &Path,
    goal: &Value,
    before_save: impl FnOnce(&goals::QueueEdit),
    after_save: impl FnOnce(),
) -> Option<Result<String, (u16, String)>> {
    let teacher = teacher(repo)?;
    if teacher.root != ctx.root || !plain_goal(goal) {
        return None;
    }
    let now = careerbrew_teacher::now_local(&ctx.root);
    let path = ctx.root.join("goals.yaml");
    let _lock = careerbrew_vault::lock::acquire_parent(&path).ok()?;
    let data = load(ctx, &path, now.date_naive())?;
    let marker = format!("# careerbrew pending set {goal}\n");
    if let Some(answer) = resume_plan(ctx, &teacher, &now, &marker) {
        return Some(answer);
    }
    let queue = data
        .queue
        .iter()
        .map(careerbrew_setup::value::from_canon)
        .collect::<Vec<_>>();
    let mut ids = HashSet::new();
    for row in &queue {
        let id = row["id"].as_str()?;
        if id.is_empty() || !ids.insert(id) || !plain_goal(row) || !row["title"].is_string() {
            return None;
        }
    }
    let current = data
        .upcoming
        .as_ref()
        .map(careerbrew_setup::value::from_canon)
        .unwrap_or(Value::Null);
    let edit = goals::queue_edit(&teacher, goal, &current, queue).ok()?;
    let rows = kept_dates(&edit.queue, &data.queue);
    apply_queue(
        ctx,
        &teacher,
        || {
            before_save(&edit);
            reload_queue(ctx, &data, &now)
        },
        &rows,
        &now,
        Some(&marker),
        after_save,
        |saved, _, study| {
            let Some(upcoming) = &saved.upcoming else {
                return Some("Goal saved. There is no upcoming goal.".to_owned());
            };
            let mut line = if !edit.kept.is_null() {
                let title = goal["title"]
                    .as_str()?
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ");
                let kept = edit.kept["title"].as_str()?;
                let until = edit.kept["date"].as_str()?;
                // At work a `grow` goal drives lessons from any place in the queue.
                let drives = goals::study_goal(&teacher, None)
                    .ok()
                    .flatten()
                    .is_some_and(|study| study["title"] == title.as_str());
                let then = if drives {
                    ". Your lessons already follow the new goal."
                } else {
                    "; to switch sooner, remove it in Goals in the web app."
                };
                format!(
                    "goal added to the queue: {title}. {kept} stays current until {until}{then}"
                )
            } else {
                let title = text_of(upcoming, "title")?;
                let mut line = format!("upcoming goal set: {title}.");
                if !edit.replaced.is_null() {
                    let gone = edit.replaced["title"].as_str()?;
                    line.push_str(&format!(" It replaced: {gone} (kept in history)."));
                }
                line
            };
            line.push_str(&format!(" Today re-planned: {study} study block(s) first."));
            Some(line)
        },
    )
}

/// `goals remove`: drop one goal by its id or title, then re-plan today.
/// `Err(line)` inside `Ok` says that no goal has that name; nothing is saved then.
pub fn remove_owner_goal(
    ctx: &Context,
    repo: &Path,
    name: &str,
) -> Option<Result<Result<String, String>, (u16, String)>> {
    let teacher = teacher(repo)?;
    if teacher.root != ctx.root {
        return None;
    }
    let now = careerbrew_teacher::now_local(&ctx.root);
    let path = ctx.root.join("goals.yaml");
    let _lock = careerbrew_vault::lock::acquire_parent(&path).ok()?;
    let data = load(ctx, &path, now.date_naive())?;
    let marker = format!("# careerbrew pending remove {}\n", Value::from(name));
    if let Some(answer) = resume_plan(ctx, &teacher, &now, &marker) {
        return Some(answer.map(Ok));
    }
    let words =
        |s: &str| careerbrew_tutor::casefold(&s.split_whitespace().collect::<Vec<_>>().join(" "));
    let titles = data
        .queue
        .iter()
        .map(|goal| text_of(goal, "title"))
        .collect::<Option<Vec<_>>>()?;
    // An exact id wins over another goal's title.
    let at = |want: &dyn Fn(&Canon) -> bool| data.queue.iter().position(want);
    let found = at(&|goal| text_of(goal, "id") == Some(name))
        .or_else(|| at(&|goal| text_of(goal, "title").map(words) == Some(words(name))));
    let Some(found) = found else {
        let known = if titles.is_empty() {
            "none".to_owned()
        } else {
            titles.join("; ")
        };
        return Some(Ok(Err(format!(
            "no saved goal has that name. Your goals: {known}"
        ))));
    };
    let gone = titles[found].to_owned();
    let mut queue = data
        .queue
        .iter()
        .map(careerbrew_setup::value::from_canon)
        .collect::<Vec<_>>();
    queue.remove(found);
    let rows = kept_dates(&queue, &data.queue);
    let line = apply_queue(
        ctx,
        &teacher,
        || reload_queue(ctx, &data, &now),
        &rows,
        &now,
        Some(&marker),
        || {},
        |saved, _, _| {
            let next = match &saved.upcoming {
                Some(goal) => format!("Upcoming goal: {}.", text_of(goal, "title")?),
                None => "There is no upcoming goal.".to_owned(),
            };
            Some(format!("goal removed: {gone}. {next} Today is re-planned."))
        },
    )?;
    Some(line.map(Ok))
}

/// The saved file is one that `append_owner_goal` can read.
pub fn long_term_list(ctx: &Context) -> bool {
    let today = careerbrew_teacher::today(&ctx.root);
    load(ctx, &ctx.root.join("goals.yaml"), today)
        .is_some_and(|data| matches!(data.long_term, Canon::List(_)))
}

/// Append to the same list that the Goals page replaces. The command
/// counts the requested entries, while the event counts saved entries.
pub fn append_owner_goal(
    ctx: &Context,
    text: &str,
    by: Option<&str>,
    before_lock: impl FnOnce(),
    before_save: impl FnOnce(),
) -> Option<Result<usize, (u16, String)>> {
    let today = careerbrew_teacher::today(&ctx.root);
    let path = ctx.root.join("goals.yaml");
    // Validate the list before taking the lock, then use only the
    // locked snapshot. Another writer may replace any of the three lists.
    let seen = load(ctx, &path, today)?;
    let Canon::List(rows) = &seen.long_term else {
        return None;
    };
    if let Some(refusal) = saved_time_refusal(rows) {
        return Some(Err(refusal));
    }
    let terms = match careerbrew_setup::redaction::terms_for_print(&ctx.root) {
        Ok(terms) => terms,
        Err(reason) => return Some(Err((500, reason))),
    };
    before_lock();
    let _lock = careerbrew_vault::lock::acquire_parent(&path).ok()?;
    let data = load(ctx, &path, today)?;
    let Canon::List(saved) = &data.long_term else {
        return None;
    };
    if let Some(refusal) = saved_time_refusal(saved) {
        return Some(Err(refusal));
    }
    let mut items = saved
        .iter()
        .map(careerbrew_setup::value::from_canon)
        .collect::<Vec<_>>();
    items.push(serde_json::json!({"text":text,"by":by}));
    let read_for_save = || {
        before_save();
        reload_long_term(ctx, &path, &data, today)
    };
    Some(set_long_term(ctx, &path, read_for_save, &items, &terms)?.map(|_| items.len()))
}

fn reload_long_term(ctx: &Context, path: &Path, before: &Saved, today: NaiveDate) -> Option<Saved> {
    let latest = load(ctx, path, today)?;
    (latest.long_term == before.long_term).then_some(latest)
}

/// `goals.set_long_term`.
fn set_long_term(
    ctx: &Context,
    path: &Path,
    read_for_save: impl FnOnce() -> Option<Saved>,
    items: &[Value],
    terms: &[String],
) -> Option<Answer> {
    let rows = long_term_rows(items, terms)?;
    let count = rows.len();
    let mut data = read_for_save()?;
    data.long_term = Canon::List(rows);
    let answer = json::obj(saved_fields(&data)?);
    let text = file_text(&data)?;
    if let Err(e) = save(ctx, path, &text) {
        return Some(Err(e));
    }
    updated(ctx, "long_term", count);
    Some(Ok(answer))
}

fn long_term_rows(items: &[Value], terms: &[String]) -> Option<Vec<Canon>> {
    let mut rows = Vec::new();
    for item in items {
        let item = item.as_object()?;
        let line = match item.get("text") {
            None => String::new(),
            Some(text) if plain_text(text) => text
                .as_str()?
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" "),
            Some(_) => return None,
        };
        if line.is_empty() {
            continue;
        }
        let id = match item.get("id") {
            None | Some(Value::Null) => goals::slug(&line),
            Some(Value::String(id)) if id.is_empty() => goals::slug(&line),
            Some(Value::String(id)) => id.clone(),
            Some(_) => return None,
        };
        let by = item.get("by").unwrap_or(&Value::Null);
        if !plain_date(by) {
            return None;
        }
        rows.push(Canon::Map(vec![
            (s("id"), Canon::Str(id)),
            (
                s("text"),
                Canon::Str(careerbrew_policy::outputs::cut(&line, 300, terms)),
            ),
            (
                s("by"),
                by.as_str().filter(|d| !d.is_empty()).map_or(Canon::Null, s),
            ),
        ]));
    }
    Some(rows)
}

/// A goal sent without `set_at` under a stored title keeps that goal's date,
/// so an edit never restarts a `grow` ramp.
fn kept_since(goal: &Value, stored: &[Canon]) -> Value {
    let key = |title: &str| {
        careerbrew_tutor::casefold(&title.split_whitespace().collect::<Vec<_>>().join(" "))
    };
    let mut goal = goal.clone();
    let title = goal.get("title").and_then(Value::as_str).map(key);
    if !truthy_json(goal.get("set_at")) {
        let since = stored
            .iter()
            .find(|g| text_of(g, "title").map(key) == title)
            .and_then(|g| text_of(g, "set_at"));
        if let (Some(since), Some(fields)) = (since, goal.as_object_mut()) {
            fields.insert("set_at".into(), Value::String(since.to_owned()));
        }
    }
    goal
}

fn kept_dates(queue: &[Value], stored: &[Canon]) -> Vec<Value> {
    queue.iter().map(|goal| kept_since(goal, stored)).collect()
}

fn truthy_json(value: Option<&Value>) -> bool {
    value
        .and_then(Value::as_str)
        .is_some_and(|text| !text.is_empty())
}

/// `goals.set_queue`.
fn set_queue(
    ctx: &Context,
    teacher: &careerbrew_teacher::Ctx,
    data: Saved,
    queue: &[Value],
    long_term: Option<Vec<Canon>>,
    now: &DateTime<FixedOffset>,
) -> Option<Answer> {
    let rows = kept_dates(queue, &data.queue);
    if job_hunt_on_work_machine(ctx, teacher, &rows) {
        let text = format!("bad request: {}", goals::CORPORATE_JOB_HUNT);
        return Some(Err((400, text)));
    }
    let long_count = long_term.as_ref().map(Vec::len);
    apply_queue(
        ctx,
        teacher,
        || {
            let mut latest = reload_queue(ctx, &data, now)?;
            if let Some(items) = long_term {
                if latest.long_term != data.long_term {
                    return None;
                }
                latest.long_term = Canon::List(items);
            }
            Some(latest)
        },
        &rows,
        now,
        None,
        || {
            if let Some(count) = long_count {
                updated(ctx, "long_term", count);
            }
        },
        |saved, answer, _| {
            let mut fields = saved_fields(saved)?;
            fields.push(("plan", answer));
            Some(json::obj(fields))
        },
    )
}

/// True when Python refuses this queue for its job-hunt goal: every goal
/// reads, the titles differ, and the role is corporate. Nothing is written.
fn job_hunt_on_work_machine(
    ctx: &Context,
    teacher: &careerbrew_teacher::Ctx,
    queue: &[Value],
) -> bool {
    if !matches!(ctx.role(), Ok(careerbrew_vault::sync::Role::Corporate)) {
        return false;
    }
    let Some(rows) = queue
        .iter()
        .map(|goal| clean(teacher, goal).map(Canon::Map))
        .collect::<Option<Vec<_>>>()
    else {
        return false;
    };
    let mut titles = HashSet::new();
    rows.iter().all(|row| {
        text_of(row, "title").is_some_and(|title| titles.insert(careerbrew_tutor::casefold(title)))
    }) && rows
        .iter()
        .any(|row| text_of(row, "kind").is_some_and(|kind| goals::JOB_HUNT_KINDS.contains(&kind)))
}

// A legacy writer may have saved another list during validation.
// Preserve that edit. If the queue itself changed, do not replace it.
fn reload_queue(ctx: &Context, before: &Saved, now: &DateTime<FixedOffset>) -> Option<Saved> {
    let latest = load(ctx, &ctx.root.join("goals.yaml"), now.date_naive())?;
    (latest.queue == before.queue).then_some(latest)
}

struct PreparedQueue {
    data: Saved,
    text: String,
}

fn prepare_queue(
    ctx: &Context,
    teacher: &careerbrew_teacher::Ctx,
    read_for_save: impl FnOnce() -> Option<Saved>,
    queue: &[Value],
    now: &DateTime<FixedOffset>,
    prepare_plan: impl FnOnce(&[Canon]) -> Option<()>,
) -> Option<PreparedQueue> {
    let mut rows = queue
        .iter()
        .map(|goal| clean(teacher, goal).map(Canon::Map))
        .collect::<Option<Vec<_>>>()?;
    let mut titles = HashSet::new();
    for row in &rows {
        if !titles.insert(careerbrew_tutor::casefold(text_of(row, "title")?)) {
            return None;
        }
    }
    free_ids(queue, &mut rows)?;
    if !matches!(ctx.role(), Ok(careerbrew_vault::sync::Role::Personal))
        && rows
            .iter()
            .any(|g| text_of(g, "kind").is_none_or(|kind| goals::JOB_HUNT_KINDS.contains(&kind)))
    {
        return None;
    }
    let after = current(&rows, now.date_naive())?;
    prepare_plan(&rows)?;
    let mut data = read_for_save()?;
    if let Some(before) = data.upcoming.as_ref().filter(|g| truthy(g)) {
        let replaced = match &after {
            Some(after) => get(after, "id")? != get(before, "id")?,
            None => true,
        };
        if replaced {
            let Canon::Map(mut pairs) = before.clone() else {
                return None;
            };
            let stamp = Canon::Str(careerbrew_teacher::stamp(&ctx.root));
            match pairs
                .iter_mut()
                .find(|(k, _)| matches!(k, Canon::Str(k) if k == "replaced_at"))
            {
                Some(pair) => pair.1 = stamp,
                None => pairs.push((s("replaced_at"), stamp)),
            }
            data.history.push(Canon::Map(pairs));
        }
    }
    data.upcoming = after;
    data.queue = rows;
    // The file keeps 20 history rows, and the answer reads it back.
    let keep = data.history.len().saturating_sub(20);
    data.history.drain(..keep);
    let text = file_text(&data)?;
    Some(PreparedQueue { data, text })
}

/// A goal accepted from Inbox or Notifications while their target lock is held.
pub struct InboxGoal {
    data: Saved,
    text: String,
    day: DayPlan,
    path: PathBuf,
    _lock: std::fs::File,
}

impl InboxGoal {
    pub fn goals(&self) -> Vec<Value> {
        self.data
            .queue
            .iter()
            .map(careerbrew_setup::value::from_canon)
            .collect()
    }

    pub fn save(&self, ctx: &Context) -> Result<(), (u16, String)> {
        save(ctx, &self.path, &self.text)?;
        updated(ctx, "upcoming", self.data.queue.len());
        save_replan(
            ctx,
            &self.day.path,
            self.day.write.as_ref(),
            self.day.blocks,
            self.day.meetings,
        )
    }
}

pub fn prepare_inbox_goal(
    ctx: &Context,
    repo: &Path,
    proposal: &Canon,
    calendar: Option<&careerbrew_day::meetings::Calendar>,
) -> Option<InboxGoal> {
    let teacher = teacher(repo)?;
    if teacher.root != ctx.root {
        return None;
    }
    let now = careerbrew_teacher::now_local(&ctx.root);
    let path = ctx.root.join("goals.yaml");
    let lock = careerbrew_vault::lock::acquire_parent(&path).ok()?;
    let initial = load(ctx, &path, now.date_naive())?;
    let mut queue = initial
        .queue
        .iter()
        .map(careerbrew_setup::value::from_canon)
        .collect::<Vec<_>>();
    queue.push(careerbrew_setup::value::from_canon(proposal));
    let mut planned = None;
    let PreparedQueue { data, text } = prepare_queue(
        ctx,
        &teacher,
        || reload_queue(ctx, &initial, &now),
        &queue,
        &now,
        |rows| {
            planned = Some(inbox_plan(ctx, &teacher, rows, &now, calendar)?);
            Some(())
        },
    )?;
    let day = planned?;
    Some(InboxGoal {
        data,
        text,
        day,
        path,
        _lock: lock,
    })
}

// The queue and this comment share one atomic rename. A retry finishes
// today's plan under the same directory lock without editing history again.
fn resume_plan(
    ctx: &Context,
    teacher: &careerbrew_teacher::Ctx,
    now: &DateTime<FixedOffset>,
    marker: &str,
) -> Option<Result<String, (u16, String)>> {
    let path = ctx.root.join("goals.yaml");
    let text = ctx.store().read_text(&path, None, false).ok()??;
    let clean = text.strip_prefix(marker)?;
    Some(finish_plan(
        ctx,
        teacher,
        now,
        Some((&text, clean)),
        |_, _, study| {
            Some(format!(
                "Goal change already saved. Today re-planned: {study} study block(s) first."
            ))
        },
    ))
}

#[allow(clippy::too_many_arguments)]
fn apply_queue<T>(
    ctx: &Context,
    teacher: &careerbrew_teacher::Ctx,
    read_for_save: impl FnOnce() -> Option<Saved>,
    queue: &[Value],
    now: &DateTime<FixedOffset>,
    marker: Option<&str>,
    after_save: impl FnOnce(),
    respond: impl FnOnce(&Saved, J, usize) -> Option<T>,
) -> Option<Result<T, (u16, String)>> {
    let PreparedQueue { data, text } =
        prepare_queue(ctx, teacher, read_for_save, queue, now, |rows| {
            // Every other input of the day plan is read before the save.
            plan_load(ctx, teacher, now)?;
            study_gates(teacher, rows, now)
        })?;
    let path = ctx.root.join("goals.yaml");
    let count = data.queue.len();
    let marked = marker.map(|prefix| format!("{prefix}{text}"));
    if let Err(e) = save(ctx, &path, marked.as_deref().unwrap_or(&text)) {
        return Some(Err(e));
    }
    updated(ctx, "upcoming", count);
    after_save();
    Some(finish_plan(
        ctx,
        teacher,
        now,
        marked.as_deref().map(|raw| (raw, text.as_str())),
        respond,
    ))
}

fn finish_plan<T>(
    ctx: &Context,
    teacher: &careerbrew_teacher::Ctx,
    now: &DateTime<FixedOffset>,
    pending: Option<(&str, &str)>,
    respond: impl FnOnce(&Saved, J, usize) -> Option<T>,
) -> Result<T, (u16, String)> {
    let path = ctx.root.join("goals.yaml");
    let saved = load(ctx, &path, now.date_naive()).ok_or_else(failed)?;
    let plan = day_plan(ctx, teacher, now).ok_or_else(failed)?;
    // `calendar.events_for` logs each calendar it cannot read.
    for note in &plan.errors {
        if let Some((kind, error)) = careerbrew_day::meetings::damage::event_fields(note) {
            emit(
                &ctx.root,
                "calendar.error",
                vec![
                    ("error", s(&error.to_ascii_lowercase())),
                    ("source_kind", s(kind)),
                ],
            );
        }
    }
    let answer = respond(&saved, plan.answer, plan.study).ok_or_else(failed)?;
    save_replan(
        ctx,
        &plan.path,
        plan.write.as_ref(),
        plan.blocks,
        plan.meetings,
    )?;
    if let Some((marked, clean)) = pending {
        // An older writer can replace the queue without taking our lock.
        let cleared = ctx
            .store()
            .write_text_checked(&path, clean, |store| {
                store
                    .read_text(&path, None, false)
                    .ok()
                    .flatten()
                    .as_deref()
                    == Some(marked)
            })
            .map_err(|_| failed())?;
        if !cleared {
            let current = load(ctx, &path, now.date_naive()).ok_or_else(failed)?;
            // A replacement before planning was already used. A later one
            // invalidates both the plan we just wrote and the success text.
            if current.queue != saved.queue {
                let latest = day_plan(ctx, teacher, now).ok_or_else(failed)?;
                save_replan(
                    ctx,
                    &latest.path,
                    latest.write.as_ref(),
                    latest.blocks,
                    latest.meetings,
                )?;
                return Err(failed());
            }
            let text = ctx
                .store()
                .read_text(&path, None, false)
                .map_err(|_| failed())?;
            if text.is_none_or(|s| s.starts_with("# careerbrew pending ")) {
                return Err(failed());
            }
        }
    }
    Ok(answer)
}

fn save_replan(
    ctx: &Context,
    path: &Path,
    file: Option<&Canon>,
    blocks: usize,
    meetings: usize,
) -> Result<(), (u16, String)> {
    if let Some(file) = file {
        ctx.store().write_json(path, file).map_err(|_| failed())?;
    }
    emit(
        &ctx.root,
        "day.plan",
        vec![
            ("meetings", Canon::Int(meetings.into())),
            ("status", s("ok")),
            ("tasks", Canon::Int((blocks as i64).into())),
        ],
    );
    Ok(())
}

/// An edited goal keeps its id, even after a rename; a new goal gets its
/// title's slug, with `-2`, `-3`, ... when that id is taken.
fn free_ids(given: &[Value], rows: &mut [Canon]) -> Option<()> {
    let mut taken = HashSet::new();
    let mut fresh = Vec::new();
    for (index, (given, row)) in given.iter().zip(rows.iter()).enumerate() {
        let has_id = given
            .get("id")
            .and_then(Value::as_str)
            .is_some_and(|id| !id.is_empty());
        if !(has_id && taken.insert(text_of(row, "id")?.to_owned())) {
            fresh.push(index);
        }
    }
    for index in fresh {
        let base = goals::slug(text_of(&rows[index], "title")?);
        let mut id = base.clone();
        let mut n = 1;
        while taken.contains(&id) {
            n += 1;
            id = format!("{base}-{n}");
        }
        taken.insert(id.clone());
        let Canon::Map(pairs) = &mut rows[index] else {
            return None;
        };
        pairs[0].1 = Canon::Str(id);
    }
    Some(())
}

// ---------- the day plan ----------

struct DayPlan {
    answer: J,
    path: PathBuf,
    /// The plan file to write; None when the saved plan holds the same work.
    write: Option<Canon>,
    blocks: usize,
    meetings: usize,
    study: usize,
    errors: Vec<String>,
}

/// Study blocks never invoke the teacher's runner or planner.
struct Unserved;

fn unserved() -> careerbrew_teacher::TutorError {
    careerbrew_teacher::err("RuntimeError", "not served natively")
}

impl seams::Runner for Unserved {
    fn run(&self, _: &Value, _: &str) -> careerbrew_teacher::Result<Value> {
        Err(unserved())
    }
    fn grade(&self, _: &Value, _: &str, _: &Value) -> careerbrew_teacher::Result<Value> {
        Err(unserved())
    }
}

impl seams::Planner for Unserved {
    fn replan(&self) -> careerbrew_teacher::Result<Value> {
        Err(unserved())
    }
}

fn teacher(repo: &Path) -> Option<careerbrew_teacher::Ctx> {
    let seams = seams::Seams {
        runner: Box::new(Unserved),
        loops: Box::new(crate::jobs_views::planning_loops(
            &Context::from_env().ok()?,
            repo,
        )),
        planner: Box::new(Unserved),
        plant_utc_day: false,
    };
    careerbrew_teacher::Ctx::from_env(repo, seams).ok()
}

/// The new queue's study blocks: a goal the planner cannot read refuses
/// before the save.
fn study_gates(
    teacher: &careerbrew_teacher::Ctx,
    queue: &[Canon],
    now: &DateTime<FixedOffset>,
) -> Option<()> {
    let values = queue
        .iter()
        .map(careerbrew_setup::value::from_canon)
        .collect::<Vec<_>>();
    goals::study_blocks_for(teacher, &values, Some(now.date_naive()))
        .ok()?
        .iter()
        .map(Gate::study)
        .collect::<Option<Vec<_>>>()?;
    Some(())
}

/// Today's planner over the saved goals, as the Today page loads it.
fn plan_load(
    ctx: &Context,
    teacher: &careerbrew_teacher::Ctx,
    now: &DateTime<FixedOffset>,
) -> Option<crate::plan_views::Loaded> {
    crate::plan_views::load_at(ctx, || Some(teacher.repo.clone()), now, 1, true)
}

/// Today's planner over a queue that is not saved yet, with the calendar the
/// Inbox decision already read.
fn inbox_plan(
    ctx: &Context,
    teacher: &careerbrew_teacher::Ctx,
    queue: &[Canon],
    now: &DateTime<FixedOffset>,
    calendar: Option<&careerbrew_day::meetings::Calendar>,
) -> Option<DayPlan> {
    use careerbrew_day::loader;
    let root = &ctx.root;
    let store = ctx.store();
    let settings = loader::web_planner_settings(&store, root)?;
    let mut day = loader::DayPlan::new(now.naive_local().and_utc().timestamp_micros());
    day.days = 1;
    day.next_step = false;
    day.calendar_notes = false;
    day.remote_calendars = true;
    day.calendar_read = careerbrew_day::meetings::CalendarRead::Web;
    day.calendar_snapshot = calendar.cloned();
    day.goal_queue = Some(
        queue
            .iter()
            .map(careerbrew_setup::value::from_canon)
            .collect(),
    );
    day.interview_loops = Some(crate::jobs_views::planning_loops(ctx, &teacher.repo));
    let files = loader::Files {
        tasks: root.join("work/tasks.yaml").try_exists().ok()?,
        metrics: root.join("metrics.jsonl").try_exists().ok()?,
    };
    let planner = loader::planner(
        root,
        Some(&teacher.repo),
        &store,
        &day,
        files,
        settings.inputs,
        now,
    )?;
    render_plan(ctx, &planner, day.day.0, day.now)
}

/// Only build the schedule from tasks read after the goal replacement.
fn day_plan(
    ctx: &Context,
    teacher: &careerbrew_teacher::Ctx,
    now: &DateTime<FixedOffset>,
) -> Option<DayPlan> {
    let loaded = plan_load(ctx, teacher, now)?;
    render_plan(
        ctx,
        &loaded.planner,
        loaded.day_plan.day.0,
        loaded.day_plan.now,
    )
}

fn render_plan(ctx: &Context, planner: &Planner, day: i64, at: i64) -> Option<DayPlan> {
    let root = &ctx.root;
    let built = planner.build(day, at);
    let zone = careerbrew_tutor::local_zone(root);
    let file = planner.plan_canon(day, &built, &|wall| {
        let naive = DateTime::from_timestamp_micros(wall)?.naive_utc();
        // Python's default fold uses the offset before a clock change.
        let offset = match zone.offset_from_local_datetime(&naive).earliest() {
            Some(offset) => offset,
            None => chrono_tz::GapInfo::new(&naive, &zone)?.begin?.1,
        };
        let secs = offset.fix().local_minus_utc();
        let sign = if secs < 0 { '-' } else { '+' };
        (secs % 60 == 0).then(|| {
            format!(
                "{}{sign}{:02}:{:02}",
                naive.format("%Y-%m-%dT%H:%M"),
                secs.abs() / 3600,
                secs.abs() % 3600 / 60
            )
        })
    })?;
    let path = sub(root, &format!("day/plan-{}.json", planner::iso_day(day)))?;
    let file = careerbrew_projects::checks::add_to_plan(file, root, &planner::iso_day(day))?;
    // An unreadable saved plan is rebuilt, as Python does.
    let same = match ctx.store().read_json(&path, Canon::Null, false) {
        Ok(saved) => planner::same_plan(&saved, &file)?,
        Err(_) => false,
    };
    let Canon::List(schedule) = get(&file, "schedule")? else {
        return None;
    };
    let study = schedule
        .iter()
        .filter(|block| get(block, "goal").is_some_and(truthy))
        .count();
    Some(DayPlan {
        study,
        answer: plan_answer(&file)?,
        path,
        blocks: built.len(),
        meetings: planner.inputs.calendar.day(day).len(),
        errors: planner.inputs.calendar.errors_on(day).to_vec(),
        write: (!same).then_some(file),
    })
}

/// The plan's meetings, keys in `build`'s order.
fn meetings(file: &Canon) -> Option<J> {
    let Canon::List(rows) = get(file, "meetings")? else {
        return None;
    };
    let row = |row| {
        let value = |key| cj(get(row, key)?);
        Some(json::obj(vec![
            ("start", value("start")?),
            ("end", value("end")?),
            ("title", value("title")?),
        ]))
    };
    Some(J::List(rows.iter().map(row).collect::<Option<_>>()?))
}

/// The plan with its keys in the order `build` makes them; the file sorts
/// them.
pub(crate) fn plan_answer(file: &Canon) -> Option<J> {
    let Canon::List(blocks) = get(file, "schedule")? else {
        return None;
    };
    let mut schedule = Vec::new();
    for block in blocks {
        let mut fields = Vec::new();
        for key in [
            "task",
            "title",
            "start",
            "end",
            "carry_over",
            "reason",
            "gate",
            "project",
            "goal",
        ] {
            if let Some(value) = get(block, key) {
                fields.push((key, cj(value)?));
            }
        }
        schedule.push(json::obj(fields));
    }
    let mut schedule = Some(J::List(schedule));
    let mut fields = Vec::new();
    for key in [
        "day",
        "meetings",
        "free_minutes",
        "focus_minutes",
        "calibration",
        "schedule",
        "unplaced",
        "calendar_errors",
        "calendar_connected",
    ] {
        let value = if key == "schedule" {
            schedule.take()?
        } else if key == "meetings" {
            meetings(file)?
        } else {
            cj(get(file, key)?)?
        };
        fields.push((key, value));
    }
    Some(json::obj(fields))
}
