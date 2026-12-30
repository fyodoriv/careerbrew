//! The growth report, ideas and evening counts of a `grow` goal (US-133).
//! `work/growth.py` keeps only the ranking bonus.
//!
//! The report is `Canon`, so its keys stay in Python's order. [`Push`] is the
//! ranking bonus every Rust ranking adds. The promotion bonus lives in the
//! career crate, so [`report`] takes the ranked order from its caller.

use crate::goals::{first_growth, pick_study_goal};
use crate::{field, float, priorities, python_round, read_jsonl, read_yaml, text, truthy};
use crate::{ProjectError, Result};
use careerbrew_vault::canon::Canon;
use chrono::{DateTime, Datelike, FixedOffset, NaiveDate, TimeZone};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::Path;

pub const SUGGEST: &str = "careerbrew goals set \"Grow into AI engineering\" --kind grow --topics \"ai engineering\" --minutes 30";
const NOTHING_FINISHED: &str = "no task was finished in the last 28 days";
const NOTHING_OPEN: &str = "no open task";
const WINDOW_DAYS: i64 = 28;
const AI_TOPIC: &str = "ai engineering";
const DEFAULT_MINUTES: i64 = 90;
const MAX_WAITING: usize = 3;
/// Fewer finished tasks say too little about the share a person starts from.
const MIN_FINISHED: usize = 5;
const DAYS: &str = "growth/days.jsonl";
// Python reads the same file at run time.
const WORK: &str = include_str!("../../../knowledge/curricula/ai-engineering/work.yaml");

fn work_file() -> Result<Value> {
    let canon = careerbrew_vault::json_yaml::yaml_read(WORK)
        .map_err(|_| ProjectError::value("invalid YAML"))?;
    Ok(careerbrew_setup::value::from_canon(&canon))
}

fn ramp(work: &Value, key: &str) -> Result<i64> {
    field(work, "ramp")
        .and_then(|r| field(r, key))
        .and_then(Value::as_i64)
        .ok_or_else(|| ProjectError::value("work.yaml has no ramp"))
}

/// The share to reach. It starts one step above the share the person had when
/// the goal was set, then grows each full month.
fn target<Z: TimeZone>(
    root: &Path,
    work: &Value,
    goal: &Value,
    day: NaiveDate,
    tasks: &[Value],
    zone: Z,
) -> Result<i64>
where
    Z::Offset: std::fmt::Display,
{
    let settings = read_yaml(root, "settings.yaml", json!({}))?;
    // `growth_share_max` (10 to 100) moves the ceiling.
    let max = match field(&settings, "growth_share_max").and_then(Value::as_i64) {
        Some(set) if (10..=100).contains(&set) => set,
        _ => ramp(work, "max")?,
    };
    target_under(max, work, goal, day, tasks, zone)
}

fn target_under<Z: TimeZone>(
    max: i64,
    work: &Value,
    goal: &Value,
    day: NaiveDate,
    tasks: &[Value],
    zone: Z,
) -> Result<i64>
where
    Z::Offset: std::fmt::Display,
{
    let since = text(field(goal, "set_at"));
    let step = ramp(work, "step")?;
    // The local day: a goal set in the evening can have tomorrow's UTC date.
    let start = match careerbrew_vault::clock::aware_at(&since) {
        Some(at) => Some(at.with_timezone(&zone).date_naive()),
        None => start_day(&since),
    };
    let first = start
        .and_then(|start| share_before(tasks, work, start, zone))
        .map_or(0, |had| had + step)
        .max(ramp(work, "start")?);
    Ok(max.min(first + step * start.map_or(0, |start| months(start, day))))
}

/// The AI share up to the day before `since`; None below `MIN_FINISHED` tasks.
fn share_before<Z: TimeZone>(
    tasks: &[Value],
    work: &Value,
    start: NaiveDate,
    zone: Z,
) -> Option<i64>
where
    Z::Offset: std::fmt::Display,
{
    let day = start.pred_opt()?;
    let finished = tasks.iter().filter(|t| recent(t, day, &zone)).count();
    if finished < MIN_FINISHED {
        return None;
    }
    share_now(tasks, work, day, zone)
}

/// `growth.share_now`: the AI share of the work finished in the window.
fn share_now<Z: TimeZone>(tasks: &[Value], work: &Value, day: NaiveDate, zone: Z) -> Option<i64>
where
    Z::Offset: std::fmt::Display,
{
    let rows = tasks
        .iter()
        .filter(|t| recent(t, day, &zone))
        .map(|t| (area_of(t, work), hours(t)))
        .collect::<Vec<_>>();
    share(&rows)
}

/// `growth.push`: the bonus an open AI task gets while a `grow` goal exists.
#[derive(Clone, Debug)]
pub struct Push {
    pub bonus: f64,
    work: Value,
}

impl Push {
    /// The AI area of a task with this title and these tags.
    pub fn area(&self, title: &str, tags: &[String]) -> Option<String> {
        area_of(&json!({"title": title, "competencies": tags}), &self.work)
    }

    /// The area of a task row.
    pub fn area_of(&self, task: &Value) -> Option<String> {
        area_of(task, &self.work)
    }
}

/// None without a `grow` goal: every score stays as it was.
pub fn push(root: &Path, day: NaiveDate) -> Result<Option<Push>> {
    push_with_tasks(root, day, None)
}

/// The planner already read the tasks, including legacy YAML due values.
/// The goal uses task areas and hours, never the due value.
pub fn push_with_tasks(
    root: &Path,
    day: NaiveDate,
    rows: Option<&[Value]>,
) -> Result<Option<Push>> {
    let Some(goal) = grow_goal(root)? else {
        return Ok(None);
    };
    let work = work_file()?;
    let saved;
    let tasks = match rows {
        Some(rows) => rows,
        None => {
            saved = priorities::load(root)?;
            &saved
        }
    };
    let zone = crate::zone::local_zone(root);
    let amount = bonus(
        share_now(tasks, &work, day, zone),
        target(root, &work, &goal, day, tasks, zone)?,
    );
    Ok(Some(Push {
        bonus: amount,
        work,
    }))
}

/// While a goal pushes, an `ai-*` tag names an AI area, not a promotion
/// dimension. Without a goal the tags stay as they are.
pub fn ladder_tags(tags: impl IntoIterator<Item = String>, pushing: bool) -> Vec<String> {
    tags.into_iter()
        .filter(|tag| !(pushing && tag.starts_with("ai-")))
        .collect()
}

/// A task due in 2 days or less stays above an AI task it ranked above with the
/// goal off, whatever their sizes. `rows`: (id, goal-off score, score with the
/// goal, due soon). Returns the scores in the same order.
pub fn capped(rows: &[(&str, f64, f64, bool)]) -> Vec<f64> {
    let mut order = (0..rows.len()).collect::<Vec<_>>();
    order.sort_by(|&a, &b| {
        rows[b]
            .1
            .total_cmp(&rows[a].1)
            .then_with(|| rows[a].0.cmp(rows[b].0))
    });
    let mut out = rows.iter().map(|row| row.2).collect::<Vec<_>>();
    let mut ceiling = f64::INFINITY;
    for i in order {
        let (_, reference, score, due) = rows[i];
        if score > reference && ceiling.is_finite() {
            out[i] = score.min(python_round(ceiling - 0.01, 2)).max(reference);
        }
        // A due task never drops below its goal-off score, even when the goal
        // takes its `ai-*` tag.
        if due {
            out[i] = out[i].max(reference);
            ceiling = ceiling.min(out[i]);
        }
    }
    out
}

/// `growth.lane`: today's AI lesson minutes of a goal that teaches AI.
fn lane(goal: &Value, studied: i64) -> Canon {
    if !list(field(goal, "topics"))
        .iter()
        .any(|t| text(Some(t)) == AI_TOPIC)
    {
        return Canon::Null;
    }
    let minutes = field(goal, "minutes_per_day")
        .and_then(Value::as_i64)
        .filter(|m| *m != 0)
        .unwrap_or(DEFAULT_MINUTES);
    let left = (minutes - studied).max(0);
    map(vec![
        ("id", s("ai-lessons")),
        ("title", s("AI lessons")),
        ("minutes", int(minutes)),
        ("minutes_left", int(left)),
        ("state", s(if left > 0 { "open" } else { "done for today" })),
        ("skill", s("skills/careerbrew-ai-lessons/SKILL.md")),
        ("start", s("careerbrew work teacher")),
        (
            "finish",
            s("careerbrew work teacher --session <id> --grade <confirmed|not-yet>"),
        ),
    ])
}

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
    // Some: the rule names this phrase, and whether the title holds one of its words.
    let held = |rule: &str, phrase: &str| {
        let listed = field(work, rule).and_then(|rules| field(rules, phrase))?;
        Some(
            list(Some(listed))
                .iter()
                .any(|w| title.contains(&words(&text(Some(w))))),
        )
    };
    let (mut best, mut size) = (None, 0);
    for area in &areas {
        for phrase in list(field(area, "words")) {
            let phrase = text(Some(&phrase));
            let blocked = held("only_with", &phrase) == Some(false)
                || held("never_with", &phrase) == Some(true);
            if phrase.chars().count() > size && !blocked && title.contains(&words(&phrase)) {
                best = Some(text(field(area, "id")));
                size = phrase.chars().count();
            }
        }
    }
    best
}

/// The first `grow` goal in the queue.
pub fn grow_goal(root: &Path) -> Result<Option<Value>> {
    Ok(first_growth(&goal_queue(root)?).cloned())
}

fn goal_queue(root: &Path) -> Result<Vec<Value>> {
    let data = read_yaml(root, "goals.yaml", json!({}))?;
    Ok(list(field(&data, "queue")))
}

fn start_day(since: &str) -> Option<NaiveDate> {
    let head = since.chars().take(10).collect::<String>();
    NaiveDate::parse_from_str(&head, "%Y-%m-%d").ok()
}

fn months(start: NaiveDate, day: NaiveDate) -> i64 {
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

/// The day a task was finished in `zone`. A stamp without an offset is local.
fn done_day<Z: TimeZone>(task: &Value, zone: &Z) -> String
where
    Z::Offset: std::fmt::Display,
{
    let at = text(field(task, "done_at"));
    careerbrew_vault::clock::aware_at(&at).map_or_else(
        || at.chars().take(10).collect(),
        |at| at.with_timezone(zone).format("%Y-%m-%d").to_string(),
    )
}

fn recent<Z: TimeZone>(task: &Value, day: NaiveDate, zone: &Z) -> bool
where
    Z::Offset: std::fmt::Display,
{
    let done = done_day(task, zone);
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

/// Open task ids in `priorities.rank` order; asked only when needed.
pub type Ranked<'a> = &'a dyn Fn() -> Option<Vec<String>>;

/// Today's minutes in the teacher log (`teacher.summary`), counted by the
/// local day of `now`.
fn studied(root: &Path, now: DateTime<FixedOffset>) -> Result<i64> {
    let zone = crate::zone::local_zone(root);
    let seconds = read_jsonl(root, "teach/steps.jsonl")?
        .iter()
        .filter(|row| text(field(row, "outcome")) != "skipped")
        .filter(|row| {
            careerbrew_vault::clock::aware_at(&text(field(row, "at"))).is_some_and(|at| {
                at.with_timezone(&zone).date_naive() == now.with_timezone(&zone).date_naive()
            })
        })
        .filter_map(|row| field(row, "seconds").and_then(float))
        .map(|s| s.trunc() as i64)
        .sum::<i64>();
    Ok(seconds / 60)
}

/// Read just the lane for /work without ranking all tasks again.
/// None means no growth goal. A null lane means another subject leads.
pub fn work_lane(root: &Path, now: DateTime<FixedOffset>) -> Result<Option<Canon>> {
    let goals = goal_queue(root)?;
    if first_growth(&goals).is_none() {
        return Ok(None);
    }
    selected_lane(root, &goals, now).map(Some)
}

fn selected_lane(root: &Path, goals: &[Value], now: DateTime<FixedOffset>) -> Result<Canon> {
    let study = pick_study_goal(goals, now.date_naive())
        .map_err(|err| ProjectError::new(err.class, err.message))?;
    match study {
        Some(selected) if text(field(&selected, "kind")) == "grow" => {
            Ok(lane(&selected, studied(root, now)?))
        }
        _ => Ok(Canon::Null),
    }
}

/// `growth.weeks`: AI hours and all hours of the last 4 weeks, oldest first.
fn weeks(root: &Path, day: NaiveDate) -> Result<Canon> {
    let rows = read_jsonl(root, DAYS)?;
    let mut out = Vec::new();
    for back in [3, 2, 1, 0] {
        let last = day - chrono::Duration::days(7 * back);
        let first = (last - chrono::Duration::days(6))
            .format("%Y-%m-%d")
            .to_string();
        let last = last.format("%Y-%m-%d").to_string();
        let sum = |key: &str| {
            let total = rows
                .iter()
                .filter(|r| {
                    let at = text(field(r, "day"));
                    first <= at && at <= last
                })
                .filter_map(|r| field(r, key).and_then(float))
                .fold(0.0, |a, b| a + b);
            Canon::Float(python_round(total, 2))
        };
        out.push(map(vec![("ai_h", sum("ai_h")), ("hours", sum("hours"))]));
    }
    Ok(Canon::List(out))
}

/// `growth.report(day)`, without task titles unless `show`. None: the ranking
/// could not be read here.
pub fn report(
    root: &Path,
    repo: &Path,
    now: DateTime<FixedOffset>,
    show: bool,
    ranked: Ranked,
) -> Result<Option<Canon>> {
    let day = now.date_naive();
    let goals = goal_queue(root)?;
    let Some(goal) = first_growth(&goals) else {
        return Ok(Some(map(vec![
            ("goal", Canon::Null),
            ("suggest", s(SUGGEST)),
            ("lane", Canon::Null),
        ])));
    };
    let lesson = selected_lane(root, &goals, now)?;
    let work = work_file()?;
    let tasks = priorities::load(root)?;
    let areas_of = tasks.iter().map(|t| area_of(t, &work)).collect::<Vec<_>>();
    let waiting = tasks
        .iter()
        .zip(&areas_of)
        .filter(|(t, _)| priorities::is_open(t))
        .map(|(t, a)| (a.clone(), priorities::estimate(t)))
        .collect::<Vec<_>>();
    let Some(order) = ranked() else {
        return Ok(None);
    };
    let place = |t: &Value| {
        let id = text(field(t, "id"));
        order.iter().position(|o| *o == id).unwrap_or(order.len())
    };
    let mut queue = tasks
        .iter()
        .zip(&areas_of)
        // Only ids of the order given: a task added since it was made waits.
        .filter(|(t, _)| priorities::is_open(t) && place(t) < order.len())
        .collect::<Vec<_>>();
    queue.sort_by_key(|(t, _)| place(t));
    let task_row = |t: &Value, area: Option<&String>| {
        let mut row = vec![("id", s(text(field(t, "id"))))];
        if show {
            row.push(("title", s(text(field(t, "title")))));
        }
        if let Some(area) = area {
            row.push(("area", s(area.as_str())));
        }
        map(row)
    };
    let top = queue
        .iter()
        .filter(|(_, a)| a.is_some())
        .take(3)
        .map(|(t, a)| task_row(t, a.as_ref()))
        .collect();
    let in_order = queue
        .iter()
        .take(5)
        .map(|(t, _)| task_row(t, None))
        .collect();
    let since = text(field(goal, "set_at"));
    let zone = crate::zone::local_zone(root);
    let target = target(root, &work, goal, day, &tasks, zone)?;
    let (done_share, open) = (share_now(&tasks, &work, day, zone), share(&waiting));
    let amount = bonus(done_share, target);
    let (areas, state) = areas(root, repo, &tasks, &areas_of)?;
    let why = format!(
        "AI tasks rank {} points higher while your share is {} and the target is {target}%",
        crate::python_g(amount),
        done_share.map_or_else(|| "unknown".to_owned(), |n| format!("{n}%")),
    );
    let minutes = field(goal, "minutes_per_day").and_then(Value::as_i64);
    // The goal's title and topics are the owner's words: shown as task titles are.
    let mut about = Vec::new();
    if show {
        let topics = list(field(goal, "topics"))
            .iter()
            .map(|t| s(text(Some(t))))
            .collect();
        about.push(("title", s(text(field(goal, "title")))));
        about.push(("topics", Canon::List(topics)));
    }
    about.push(("minutes_per_day", optional(minutes)));
    about.push(("set_at", s(since)));
    Ok(Some(map(vec![
        ("goal", map(about)),
        (
            "share",
            map(vec![
                ("now", optional(done_share)),
                (
                    "now_why",
                    done_share.map_or_else(|| s(NOTHING_FINISHED), |_| Canon::Null),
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
        ("order", Canon::List(in_order)),
        ("idea", todays_idea(&tasks, &work, day, show)),
        ("areas", Canon::List(areas)),
        (
            "moves",
            Canon::List(moves(&state, &tasks, &work).iter().map(move_row).collect()),
        ),
        (
            "push",
            map(vec![("bonus", Canon::Float(amount)), ("why", s(why))]),
        ),
        ("lane", lesson),
        ("weeks", weeks(root, day)?),
    ])))
}

/// The report's area rows, and `(area id, lesson confirmed, finished tasks)`.
type Areas = (Vec<Canon>, Vec<(String, bool, usize)>);

fn areas(root: &Path, repo: &Path, tasks: &[Value], areas_of: &[Option<String>]) -> Result<Areas> {
    let (solved, known) = progress(root)?;
    let exercises = exercise_patterns(repo)?;
    let catalog = list(field(&curriculum(repo, "areas.yaml")?, "areas"));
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
            .zip(areas_of)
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
    Ok((areas, state))
}

fn move_row((id, area): &(String, Value)) -> Canon {
    let mut row = vec![("area", s(id.clone()))];
    for key in ["move", "benefit", "first_step", "evidence"] {
        row.push((key, s(text(field(area, key)))));
    }
    map(row)
}

/// An area's moves, first one first: the area itself, then its `more`.
fn offers(area: &Value) -> Vec<Value> {
    std::iter::once(area.clone())
        .chain(list(field(area, "more")))
        .collect()
}

/// The tasks a growth idea added.
fn ideas<'a>(tasks: &'a [Value], work: &Value) -> Vec<&'a Value> {
    let titles = list(field(work, "areas"))
        .iter()
        .flat_map(offers)
        .map(|offer| text(field(&offer, "move")))
        .collect::<BTreeSet<_>>();
    tasks
        .iter()
        .filter(|t| {
            text(field(t, "source")) == "agent" && titles.contains(&text(field(t, "title")))
        })
        .collect()
}

fn proposed(task: &Value) -> bool {
    text(field(task, "status")) == "proposed"
}

fn added_on(task: &Value, day: NaiveDate) -> bool {
    text(field(task, "added_at")).starts_with(&day.format("%Y-%m-%d").to_string())
}

/// Today's real idea, or why there is none.
fn todays_idea(tasks: &[Value], work: &Value, day: NaiveDate, show: bool) -> Canon {
    let mine = ideas(tasks, work);
    let Some(task) = mine.iter().find(|t| added_on(t, day)) else {
        let waiting = mine.iter().filter(|t| proposed(t)).count();
        let state = if waiting >= MAX_WAITING {
            "three are waiting"
        } else {
            "none"
        };
        return map(vec![("state", s(state))]);
    };
    let state = if proposed(task) {
        "proposed today"
    } else {
        "already proposed today"
    };
    let mut row = vec![("state", s(state)), ("id", s(text(field(task, "id"))))];
    if show {
        row.push(("title", s(text(field(task, "title")))));
    }
    if let Some(area) = area_of(task, work) {
        row.push(("area", s(area)));
    }
    map(row)
}

/// The idea tasks that still wait for the owner, so a missing inbox entry can
/// be put back.
pub fn waiting_ideas(root: &Path) -> Result<Vec<Value>> {
    if grow_goal(root)?.is_none() {
        return Ok(Vec::new());
    }
    let (tasks, work) = (priorities::load(root)?, work_file()?);
    Ok(ideas(&tasks, &work)
        .into_iter()
        .filter(|t| proposed(t))
        .cloned()
        .collect())
}

/// The proposed task of today's growth idea, without an id: at most one a day,
/// none while 3 wait, none without a `grow` goal.
pub fn idea(root: &Path, repo: &Path, now: DateTime<FixedOffset>) -> Result<Option<Value>> {
    if grow_goal(root)?.is_none() {
        return Ok(None);
    }
    let work = work_file()?;
    let tasks = priorities::load(root)?;
    let mine = ideas(&tasks, &work);
    if mine.iter().filter(|t| proposed(t)).count() >= MAX_WAITING
        || mine.iter().any(|t| added_on(t, now.date_naive()))
    {
        return Ok(None);
    }
    let areas_of = tasks.iter().map(|t| area_of(t, &work)).collect::<Vec<_>>();
    let (_, state) = areas(root, repo, &tasks, &areas_of)?;
    let terms =
        careerbrew_setup::redaction::terms_for_print(root).map_err(crate::ProjectError::value)?;
    Ok(moves(&state, &tasks, &work).first().map(|(id, area)| {
        let why = format!(
            "{}. First step: {}",
            text(field(area, "benefit")),
            text(field(area, "first_step"))
        );
        json!({
            "title": text(field(area, "move")),
            "impact": 3,
            "urgency": 3,
            "estimate_h": 2.0,
            "competencies": [format!("ai-{id}")],
            "due": null,
            "status": "proposed",
            "source": "agent",
            "added_at": now.to_rfc3339_opts(chrono::SecondsFormat::Secs, false),
            "why": careerbrew_policy::outputs::cut(&why,300,&terms),
            "links": [],
        })
    }))
}

/// Keeps the day's counts (hours and target, no titles) and returns the row. A
/// second end of the day replaces it. None without a `grow` goal.
pub fn record_day(root: &Path, now: DateTime<FixedOffset>) -> Result<Option<Value>> {
    if grow_goal(root)?.is_none() {
        return Ok(None);
    }
    // Held from the read to the save: two evening records keep both days (#3298).
    // The folder itself is the lock, so no new file joins the data.
    let _lock = careerbrew_vault::lock::acquire_parent(&root.join(DAYS))?;
    let Some((row, rows)) = day_counts(root, now)? else {
        return Ok(None);
    };
    crate::context()?
        .store()
        .write_jsonl(&root.join(DAYS), &rows)?;
    Ok(Some(row))
}

/// Today's row and the whole file with it: every read `record_day` makes,
/// and no write. None without a grow goal.
pub fn day_counts(
    root: &Path,
    now: DateTime<FixedOffset>,
) -> Result<Option<(Value, Vec<careerbrew_vault::canon::Canon>)>> {
    let Some(goal) = grow_goal(root)? else {
        return Ok(None);
    };
    let zone = crate::zone::local_zone(root);
    let day = now.with_timezone(&zone).date_naive();
    let today = day.format("%Y-%m-%d").to_string();
    let work = work_file()?;
    let tasks = priorities::load(root)?;
    let finished = tasks
        .iter()
        .filter(|t| text(field(t, "status")) == "done" && done_day(t, &zone) == today)
        .collect::<Vec<_>>();
    let sum = |ai: bool| {
        let total = finished
            .iter()
            .filter(|t| !ai || area_of(t, &work).is_some())
            .map(|t| hours(t))
            .fold(0.0, |a, b| a + b);
        python_round(total, 2)
    };
    let row = json!({
        "day": today,
        "ai_h": sum(true),
        "hours": sum(false),
        "target": target(root, &work, &goal, day, &tasks, zone)?,
    });
    let mut rows = read_jsonl(root, DAYS)?;
    rows.retain(|r| text(field(r, "day")) != today);
    rows.push(row.clone());
    let rows = rows
        .iter()
        .map(careerbrew_setup::value::to_canon)
        .collect::<Vec<_>>();
    Ok(Some((row, rows)))
}

/// `growth.moves`: learned areas with no work first, then the next untaught.
fn moves(state: &[(String, bool, usize)], tasks: &[Value], work: &Value) -> Vec<(String, Value)> {
    let taken = tasks
        .iter()
        .map(|t| words(&text(field(t, "title"))))
        .collect::<BTreeSet<_>>();
    let ready = state
        .iter()
        .filter(|(_, lesson, done)| *lesson && *done == 0);
    let later = state.iter().filter(|(_, lesson, _)| !*lesson);
    let worked = state
        .iter()
        .filter(|(_, lesson, done)| *lesson && *done > 0);
    let catalog = list(field(work, "areas"));
    let mut out = Vec::new();
    for (id, _, _) in ready.chain(later).chain(worked) {
        let Some(area) = catalog.iter().find(|a| text(field(a, "id")) == *id) else {
            continue;
        };
        let free = offers(area)
            .into_iter()
            .find(|offer| !taken.contains(&words(&text(field(offer, "move")))));
        if let Some(offer) = free {
            out.push((id.clone(), offer));
        }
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
        get(goal, "title").map_or_else(
            || "Growing into AI engineering".to_owned(),
            |title| format!("Growing into AI engineering: {}", shown(Some(title))),
        ),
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
    let hours = |week: &Canon, key: &str| match get(week, key) {
        Some(Canon::Float(f)) => crate::python_g(*f),
        _ => "0".to_owned(),
    };
    let by_week = items(r, "weeks")
        .iter()
        .map(|w| format!("{}/{}", hours(w, "ai_h"), hours(w, "hours")))
        .collect::<Vec<_>>();
    lines.push(format!(
        "AI hours of all hours by week, last 4: {}",
        by_week.join(", ")
    ));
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

#[cfg(test)]
mod tests {
    use super::{
        area_of, capped, get, lane, list, moves, ramp, share_now, shown, target, target_under,
        text, yaml_file, AI_TOPIC,
    };
    use serde_json::{json, Value};
    use std::path::{Path, PathBuf};

    fn repo() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    fn file(path: &str) -> String {
        std::fs::read_to_string(repo().join(path)).unwrap_or_else(|_| panic!("{path} is missing"))
    }

    #[test]
    fn the_lane_names_files_and_commands_that_exist() {
        let lane = lane(&json!({"topics": [AI_TOPIC]}), 0);
        let named = |key| shown(get(&lane, key));
        let skill = file(&named("skill"));
        let routes = file("config/native-routes.txt");
        let course = "careerbrew learn next".to_owned();
        for command in [named("start"), named("finish"), course] {
            let words = command.split_whitespace().collect::<Vec<_>>();
            let route = format!("{}.{} ", words[1], words[2]);
            assert!(routes.lines().any(|l| l.starts_with(&route)), "{command}");
        }
        // Every file and command the lane's skill sends the agent to.
        assert!(skill.contains("careerbrew learn next ai-engineering"));
        for path in [
            "skills/careerbrew-best-practices/SKILL.md",
            "skills/careerbrew-learn-project/SKILL.md",
            "knowledge/curricula/ai-engineering/areas.yaml",
            "knowledge/curricula/ai-engineering/concepts.yaml",
        ] {
            file(path);
        }
    }

    #[test]
    fn the_target_starts_above_the_share_you_had() {
        let work = yaml_file(&repo().join("knowledge/curricula/ai-engineering/work.yaml")).unwrap();
        let max = ramp(&work, "max").unwrap();
        let goal = json!({"set_at": "2026-12-23T18:00:00+00:00"});
        // `percent` AI hours of 100, in `count` finished tasks.
        let finished = |percent: i64, count: usize, at: &str| {
            let mut rows = vec![
                json!({"title": "Synthetic", "status": "done", "done_at": at,
                "actual_h": percent, "competencies": ["ai-evals"]}),
            ];
            rows.extend((1..count).map(|_| {
                json!({"title": "Synthetic", "status": "done", "done_at": at,
                    "actual_h": (100 - percent) as f64 / (count - 1) as f64})
            }));
            rows
        };
        let on = |tasks: &[Value], day: &str| {
            let day = day.parse().unwrap();
            target_under(max, &work, &goal, day, tasks, chrono::Utc).unwrap()
        };
        let before = "2026-12-20T12:00:00+00:00";
        for (share, first) in [(0, 10), (17, 27), (25, 35), (45, 50), (80, 50)] {
            let mut tasks = finished(share, 6, before);
            if share == 0 {
                tasks[0] = json!({"title": "Synthetic", "status": "open"});
            }
            assert_eq!(on(&tasks, "2026-12-23"), first, "share {share}");
        }
        let tasks = finished(17, 6, before);
        assert_eq!(on(&tasks, "2027-01-23"), 37);
        assert_eq!(on(&tasks, "2027-12-23"), 50);
        // Too few tasks say nothing, and work after that day moves no target.
        assert_eq!(on(&finished(25, 4, before), "2026-12-23"), 10);
        let later = finished(45, 6, "2026-12-23T12:00:00+00:00");
        assert_eq!(on(&later, "2026-12-24"), 10);
        // Set at 9 pm on the 23rd, five hours behind UTC: that day's work stays out.
        let evening = json!({"set_at": "2026-12-24T02:00:00+00:00"});
        let zone = chrono::FixedOffset::west_opt(5 * 3600).unwrap();
        let day = "2026-12-23".parse().unwrap();
        let first = target_under(max, &work, &evening, day, &later, zone).unwrap();
        assert_eq!(first, 10);
        // No known start day: no known share.
        let unknown = json!({});
        let first = target_under(max, &work, &unknown, day, &tasks, zone).unwrap();
        assert_eq!(first, 10);
    }

    #[test]
    fn each_agent_platform_topic_has_a_lesson_and_a_work_move() {
        let course = repo().join("knowledge/curricula/ai-engineering");
        let concepts = yaml_file(&course.join("concepts.yaml")).unwrap();
        let work = yaml_file(&course.join("work.yaml")).unwrap();
        let deck = yaml_file(&repo().join("knowledge/cards/ai-engineering.yaml")).unwrap();
        // (two daily cards, concept, area, words its work move holds)
        for (cards, concept, area, marker) in [
            (
                ["kb-9e90c2b5a941", "kb-ec9098a653f9"],
                "ag-mcp",
                "agents",
                "MCP server",
            ),
            (
                ["kb-ba3005064a10", "kb-fe1dae29eca6"],
                "cx-memory",
                "context",
                "agent's state",
            ),
            (
                ["kb-734216741da7", "kb-d258de8c7c3c"],
                "pr-gateway",
                "production",
                "gateway",
            ),
            (
                ["kb-0265a6339e2d", "kb-1082d215bf99"],
                "pr-host",
                "production",
                "cloud AI",
            ),
        ] {
            let tag = format!("ai-{area}");
            for id in cards {
                let daily = list(deck.get("cards")).iter().any(|card| {
                    text(card.get("id")) == id
                        && list(card.get("tags")).iter().any(|t| text(Some(t)) == tag)
                });
                assert!(daily, "{id}");
            }
            let sourced = list(concepts.get("concepts")).iter().any(|c| {
                text(c.get("id")) == concept
                    && text(c.get("section")) == area
                    && !list(c.get("cites")).is_empty()
            });
            assert!(sourced, "{concept}");
            // A move shows once the earlier moves of its area are tasks.
            let state = [(area.to_owned(), true, 0)];
            let mut tasks: Vec<Value> = Vec::new();
            loop {
                let offered = moves(&state, &tasks, &work);
                let next = offered.first().map(|(_, offer)| text(offer.get("move")));
                let next = next.unwrap_or_else(|| panic!("no move for {concept}"));
                if next.contains(marker) {
                    break;
                }
                tasks.push(json!({"title": next}));
            }
        }
    }

    #[test]
    fn titles_nobody_tuned_the_words_for_stay_apart() {
        // Written without looking at the word lists.
        let ordinary = [
            "Migrate the settings page to the new design system",
            "Fix flaky checkout test on Safari",
            "Add retry to the webhook sender",
            "Upgrade React Router to version 7",
            "Split the monolith's billing module",
            "Fix the memory leak in the event listener",
            "Add rate limits to the public API gateway",
            "Write a runbook for the database failover",
            "Tune the search box debounce",
            "Improve prompt text in the delete dialog",
            "Agents page: fix sorting of support agents",
            "Evaluate a new date picker library",
            "Train new hires on the release process",
            "Fix token refresh in the login flow",
            "Add an index to speed up order search",
            "Log latency percentiles for the checkout API",
            "Reduce bundle size of the dashboard",
            "Update the model layer after the schema change",
            "Fix context menu position on small screens",
            "Add tracing to the payments service",
            "Clean up unused feature flags",
            "Move the MCP folder to the archive drive",
            "Set up a sandbox account for the tax form",
            "Review the accessibility audit",
            "Fix the claude-monet theme colours",
        ];
        let ai = [
            "Build a RAG prototype over the help articles",
            "Write evals for the summary feature",
            "Add an LLM judge to the nightly test run",
            "Reduce hallucinations in the help assistant",
            "Ship an AI assistant for form filling",
            "Add guardrails against prompt injection",
            "Fine-tune a small model for ticket labels",
            "Expose our API through an MCP server",
            "Compare Claude and Gemini for extraction",
            "Cache LLM answers to cut token cost",
            "Add semantic search to the docs site",
            "Build a multi-agent workflow for refunds",
            "Stream chatbot replies in the web app",
            "Create a golden dataset for the classifier prompts",
            "Add tool calling to the copilot",
        ];
        let work = yaml_file(&repo().join("knowledge/curricula/ai-engineering/work.yaml")).unwrap();
        let found = |titles: &[&str]| {
            titles
                .iter()
                .filter(|title| area_of(&json!({"title": title}), &work).is_some())
                .count()
        };
        assert!(found(&ordinary) <= 1);
        assert!(found(&ai) >= 13);
    }

    #[test]
    fn a_word_can_need_or_refuse_a_neighbour() {
        let work = json!({
            "only_with": {"bedrock": ["aws"]},
            "never_with": {"gpt": ["gpt partition"]},
            "areas": [{"id": "model-calls", "words": ["gpt", "bedrock"]}],
        });
        let area = |title: &str| area_of(&json!({"title": title}), &work);
        assert_eq!(area("Fix GPT partition detection"), None);
        assert_eq!(area("Renew the Bedrock server"), None);
        assert_eq!(area("Call AWS Bedrock").as_deref(), Some("model-calls"));
        assert_eq!(area("Run GPT on drafts").as_deref(), Some("model-calls"));
    }

    #[test]
    fn a_task_due_soon_stays_above_a_boosted_one() {
        let rows = [("t001", 8.22, 8.22, true), ("t002", 6.0, 8.5, false)];
        assert_eq!(capped(&rows), [8.22, 8.21]);
        // Ranked above it already without the bonus: not held back.
        let rows = [("t001", 5.0, 5.0, true), ("t002", 6.0, 8.5, false)];
        assert_eq!(capped(&rows), [5.0, 8.5]);
        // A tie keeps the order the ids gave.
        let rows = [("t001", 6.0, 6.0, true), ("t002", 6.0, 8.5, false)];
        assert_eq!(capped(&rows), [6.0, 6.0]);
        // The goal took its `ai-*` tag, so its score fell: it keeps the goal-off one.
        let rows = [("t001", 7.5, 7.19, true), ("t002", 6.0, 8.5, false)];
        assert_eq!(capped(&rows), [7.5, 7.49]);
    }

    #[test]
    fn engineering_titles_and_ai_titles_stay_apart() {
        let ordinary = [
            "Fix the user agent header in the crawler",
            "Upgrade the build agent image",
            "Restart the monitoring agent on the old hosts",
            "Rename the data model for invoices",
            "Add a model field to the orders table",
            "Refactor the domain model layer",
            "Pass the request context to the logger",
            "Remove the deprecated context provider",
            "Fix a context deadline in the worker",
            "Run the food safety check form",
            "Improve type safety in the payments module",
            "Thread safety review of the cache",
            "Write the performance evaluation for the team",
            "Vendor evaluation for the new queue",
            "Lazy evaluation in the query builder",
            "Fix the search box focus",
            "Add search filters to the admin page",
            "Speed up the product search index",
            "Binary search bug in pagination",
            "Fix the login redirect",
            "Upgrade Node to the next major version",
            "Add retries to the payment webhook",
            "Set a timeout on the database call",
            "Write the onboarding guide",
            "Migrate the cron jobs to the new scheduler",
            "Reduce cost of the storage buckets",
            "Cut latency of the checkout page",
            "Add tracing to the order service",
            "Dashboard for error rates",
            "Compare two database drivers",
            "Benchmark the JSON parser",
            "Design doc for the export feature",
            "Prompt the user before deleting a project",
            "Fix the shell prompt in the dev container",
            "Rotate the access tokens",
            "Token bucket rate limiter for the API",
            "Fine tune the thread pool size",
            "Evaluate feature flags before render",
            "Label the metrics with the region",
            "Answer the support queue backlog",
            "Tool upgrade: new linter",
            "Embedded video player crashes on resize",
            "Embed the chart in the report email",
            "Store vectors of the map tiles",
            "Loop over the retries with backoff",
            "Add structured output to the backup CLI",
            "Fix the CLI prompt template",
            "Label answers in the survey export",
            "Add token cost to the payment gateway report",
            "Fix type inference in the compiler",
            "Resize the context window of the desktop app",
            "Save the agent state in the monitoring daemon",
            "Fix GPT partition detection in the disk formatter",
            "Renew TLS for the Bedrock Minecraft server",
            "Add cost per answer to the paid survey dashboard",
            "Rerank catalog categories by gross margin",
            "Fix embeddings of SVGs in the PDF export",
            "Improve model calls in the ORM serializer",
            "Add fallback DNS resolver",
            "Repair upload progress labels",
            "Rotate the runner certificates",
            "Improve keyboard navigation in the calendar",
            "Stop the build agent after logout",
            "Trim request context before audit logging",
            "Check cache eviction metrics",
            "Write migration notes for the invoicing schema",
            "Update the Java runtime on workers",
            "Add a snapshot test to the date picker",
            "Throttle alert notifications by region",
            "Refactor the policy rules table",
            "Fix webhook signature verification for payments",
            "Move images to cold storage",
            "Document the GraphQL pagination limits",
            "Reduce startup time for the worker",
            "Retry failed receipts after a timeout",
            "Improve error messages in the installer",
            "Pin the package manager in the build image",
        ];
        let ai = [
            ("Write an eval script for the summary feature", "python"),
            ("LLM test cases in Python for the router", "python"),
            ("Add LLM timeouts and retries", "model-calls"),
            (
                "Return structured output from the LLM classifier",
                "model-calls",
            ),
            ("Cap each LLM call at ten seconds", "model-calls"),
            ("Move the system prompt into the repo", "context"),
            ("Version the LLM prompt templates", "context"),
            ("Trim the LLM context window for long threads", "context"),
            ("Try prompt caching on the docs bot", "context"),
            ("Build a RAG pipeline for the help center", "retrieval"),
            ("Add vector search to the docs", "retrieval"),
            ("Pick an embedding model for tickets", "retrieval"),
            ("Add a reranker to search", "retrieval"),
            ("Semantic search over release notes", "retrieval"),
            ("Grow the eval set to fifty rows", "evals"),
            ("Try LLM-as-judge on refunds", "evals"),
            ("Measure hallucinations in answers", "evals"),
            ("Write golden answers for the bot", "evals"),
            ("Give the triage task to an AI agent", "agents"),
            ("Ship an MCP server for the runbooks", "agents"),
            ("Add a step limit to the agent loop", "agents"),
            ("Tool calling for the deploy assistant", "agents"),
            ("Test prompt injection on the support bot", "safety"),
            ("Add LLM guardrails to replies", "safety"),
            ("Put LLM costs on a dashboard", "production"),
            ("Cut the LLM token cost of the summarizer", "production"),
            ("Set up LLM tracing", "production"),
            ("Compare LLMs on the triage cases", "models"),
            ("Try a local LLM for tagging", "models"),
            ("Fine-tune the model on our labels", "models"),
            ("AI system design for the inbox", "system-design"),
            ("Write the AI design doc for drafts", "system-design"),
            ("Integrate OpenAI chat completions", "model-calls"),
            ("Build a chat assistant with GPT", "model-calls"),
            ("Move the summary job to Claude", "model-calls"),
            ("Try Gemini for the ticket digest", "model-calls"),
            ("Put an LLM gateway in front of the services", "model-calls"),
            ("Keep LLM agent state across restarts", "context"),
            ("Add streaming to Azure AI Foundry responses", "model-calls"),
            ("Wire Cohere into the summarizer", "model-calls"),
            ("Move completion requests to Amazon Nova", "model-calls"),
            ("Enable function calling in the support bot", "agents"),
            ("Evaluate LangGraph for ticket triage", "agents"),
            ("Connect OpenAI to the triage service", "model-calls"),
            ("Run GPT against draft summaries", "model-calls"),
            ("Set up a Claude fallback for the inbox", "model-calls"),
            ("Track Gemini timeouts", "model-calls"),
            ("Ship an MCP server for deployment notes", "agents"),
            ("Benchmark a local LLM for transcript tagging", "models"),
            ("Add vector search for internal docs", "retrieval"),
            ("Record LLM tracing for the categorizer", "production"),
            ("Limit the system prompt for long sessions", "context"),
            ("Keep AI agent memory isolated by user", "context"),
        ];
        let work = yaml_file(&repo().join("knowledge/curricula/ai-engineering/work.yaml")).unwrap();
        let area = |title: &str| area_of(&json!({"title": title}), &work);
        for title in ordinary {
            assert_eq!(area(title), None, "{title}");
        }
        for (title, want) in ai {
            assert_eq!(area(title).as_deref(), Some(want), "{title}");
        }
        // The `ai-*` tag of a task wins over its title.
        let task = json!({"title": "Add vector search", "competencies": ["ai-evals"]});
        assert_eq!(area_of(&task, &work).as_deref(), Some("evals"));
        let task = json!({"title": "Rename a table", "competencies": ["ai-nothing"]});
        assert_eq!(area_of(&task, &work), None);
        // The work areas are the taught areas.
        let taught = repo().join("knowledge/curricula/ai-engineering/areas.yaml");
        let taught = yaml_file(&taught).unwrap();
        let ids = |file: &Value| {
            list(file.get("areas"))
                .iter()
                .map(|area| text(area.get("id")))
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(&work), ids(&taught));
    }

    #[test]
    fn the_target_grows_each_month_and_counts_local_days() {
        let work = yaml_file(&repo().join("knowledge/curricula/ai-engineering/work.yaml")).unwrap();
        let home = std::env::temp_dir().join(format!("cb-target-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(home.join(".plaintext"), "").unwrap();
        // The one test here that reads the store, which finds its home by variable.
        std::env::set_var("CAREERBREW_HOME", &home);
        let goal = json!({"set_at": "2026-01-15T09:00:00+00:00"});
        let on = |day: &str| {
            let day = day.parse().unwrap();
            target(&home, &work, &goal, day, &[], chrono::Utc).unwrap()
        };
        // One step for each full month, up to the ceiling.
        let days = ["2026-01-15", "2026-02-14", "2026-02-15", "2027-01-15"];
        assert_eq!(days.map(on), [10, 10, 20, 50]);
        // A saved ceiling out of range is the default one.
        for stored in ["0", "101", "a lot", "20.0"] {
            let setting = format!("growth_share_max: {stored}\n");
            std::fs::write(home.join("settings.yaml"), setting).unwrap();
            assert_eq!(on("2027-01-15"), 50, "{stored}");
        }
        // 00:30 UTC on the 3rd is the evening of the 2nd five hours west.
        let done = json!({"title": "Add vector search", "status": "done", "actual_h": 1.0,
            "done_at": "2026-11-03T00:30:00+00:00"});
        let day = "2026-11-02".parse().unwrap();
        let zone = chrono::FixedOffset::west_opt(5 * 3600).unwrap();
        assert_eq!(share_now(&[done], &work, day, zone), Some(100));
        std::fs::remove_dir_all(home).unwrap();
    }
}
