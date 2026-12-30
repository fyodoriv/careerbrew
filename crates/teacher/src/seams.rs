//! Providers for the teacher component.
//!
//! - [`Runner`]: `exercises.run` and `exercises.grade` (rust-22, PR 236).
//! - [`Loops`]: `interview.loop_for` (rust-19, PR 238).
//! - [`Planner`]: `goals.replan` (the day planner).
//!
//! The workload supplies synthetic execution results, style and loop inputs.
//! Rust-22 computes the grade. The exercise catalog, attempts,
//! status and submit bookkeeping here are the read and record side of
//! `tutor/exercises.py` that the teacher needs; they do not run learner code.

use crate::{err, field, text, truthy, Ctx, Result};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// The exercise runner (rust-22): runs learner code and grades the outcome.
pub trait Runner {
    fn run(&self, exercise: &Value, code: &str) -> Result<Value>;
    fn grade(&self, exercise: &Value, code: &str, outcome: &Value) -> Result<Value>;
}

/// The sourced rounds and the default rounds missing from partial research.
#[derive(Default)]
pub struct InterviewLoop {
    pub steps: Vec<String>,
    pub uncovered: Vec<String>,
    /// A company with saved rounds; false means the shared default.
    pub known: bool,
}

pub trait Loops {
    fn loop_steps(&self, company: &str) -> Result<InterviewLoop>;
}

impl Loops for std::rc::Rc<dyn Loops> {
    fn loop_steps(&self, company: &str) -> Result<InterviewLoop> {
        self.as_ref().loop_steps(company)
    }
}

/// The day planner: rebuild today's plan after a goal change.
pub trait Planner {
    fn replan(&self) -> Result<Value>;
}

pub struct Seams {
    pub runner: Box<dyn Runner>,
    pub loops: Box<dyn Loops>,
    pub planner: Box<dyn Planner>,
    /// Negative control only: count study days in UTC, not the settings zone.
    /// Only the synthetic driver (`synthetic::workspace`) sets it; no
    /// production route builds a `Seams` with it on (issue #349).
    pub plant_utc_day: bool,
}

fn read_fixture(path: &Path) -> Result<Value> {
    let data = std::fs::read_to_string(path)?;
    Ok(serde_json::from_str(&data)?)
}

/// The synthetic runner: outcome and readability findings keyed by the submitted code.
pub struct SyntheticRunner {
    outcomes: Value,
}

impl Runner for SyntheticRunner {
    fn run(&self, _exercise: &Value, code: &str) -> Result<Value> {
        self.outcomes
            .get(code)
            .and_then(|row| row.get("outcome"))
            .cloned()
            .ok_or_else(|| err("KeyError", format!("'{code}'")))
    }

    fn grade(&self, exercise: &Value, code: &str, outcome: &Value) -> Result<Value> {
        let style = careerbrew_tutor::strings(self.outcomes[code].get("style"));
        Ok(careerbrew_exercises::decide::grade(
            exercise, outcome, &style,
        ))
    }
}

pub struct SyntheticLoops {
    loops: Value,
}

impl Loops for SyntheticLoops {
    fn loop_steps(&self, company: &str) -> Result<InterviewLoop> {
        Ok(InterviewLoop {
            steps: careerbrew_tutor::strings(self.loops["loops"].get(company)),
            uncovered: careerbrew_tutor::strings(self.loops["uncovered"].get(company)),
            known: true,
        })
    }
}

pub struct SyntheticPlanner;

impl Planner for SyntheticPlanner {
    fn replan(&self) -> Result<Value> {
        Ok(json!({"synthetic": "replan"}))
    }
}

impl Seams {
    pub fn synthetic(repo: &Path) -> Result<Self> {
        let fixtures = repo.join("tests/fixtures/rust21");
        let runner = read_fixture(&fixtures.join("runner.json"))?;
        let loops = read_fixture(&fixtures.join("loops.json"))?;
        Ok(Self {
            runner: Box::new(SyntheticRunner {
                outcomes: runner["outcomes"].clone(),
            }),
            loops: Box::new(SyntheticLoops { loops }),
            planner: Box::new(SyntheticPlanner),
            plant_utc_day: false,
        })
    }
}

/// `exercises.PATTERNS`.
pub const PATTERNS: &[&str] = &[
    "arrays and hashing",
    "two pointers",
    "sliding window",
    "stack",
    "binary search",
    "linked list",
    "trees",
    "tries",
    "heap",
    "backtracking",
    "graphs",
    "advanced graphs",
    "1-d dynamic programming",
    "2-d dynamic programming",
    "greedy",
    "intervals",
    "math and geometry",
    "bit manipulation",
];

/// `exercises.AI_TOPIC`.
pub const AI_TOPIC: &str = "ai engineering";

/// `exercises.AI_PATTERNS`, in teaching order.
pub const AI_PATTERNS: &[&str] = &[
    "python for ai work",
    "calling a model",
    "prompts and context",
    "search and retrieval",
    "evals",
    "agents and tools",
    "safety",
    "cost speed and logs",
    "how models work",
];

fn is_ai(exercise: &Value) -> bool {
    AI_PATTERNS.contains(&text(field(exercise, "pattern")).as_str())
}

/// `exercises.track_order`: AI engineering rows first when the focus asks
/// for them, left out when it does not.
pub fn track_order(mut rows: Vec<Value>, focus: &[String]) -> Vec<Value> {
    if focus.iter().any(|p| AI_PATTERNS.contains(&p.as_str())) {
        rows.sort_by_key(|ex| !is_ai(ex));
    } else {
        rows.retain(|ex| !is_ai(ex));
    }
    rows
}

fn exercises_dir(ctx: &Ctx) -> PathBuf {
    std::env::var_os("CAREERBREW_EXERCISES")
        .map(PathBuf::from)
        .unwrap_or_else(|| ctx.repo.join("knowledge/exercises"))
}

fn order(exercise: &Value) -> f64 {
    field(exercise, "order")
        .and_then(Value::as_f64)
        .unwrap_or(0.0)
}

/// `exercises.load`: every catalog file, in curriculum order (stable sort).
pub fn load(ctx: &Ctx) -> Result<Vec<Value>> {
    catalog(&exercises_dir(ctx))
}

/// Load the curriculum without constructing execution or re-plan providers.
pub fn catalog(dir: &Path) -> Result<Vec<Value>> {
    if !dir.is_dir() {
        return Ok(Vec::new());
    }
    let mut files = std::fs::read_dir(dir)?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "yaml"))
        .collect::<Vec<_>>();
    files.sort();
    // One catalog per thread, replaced in file order and dropped at thread exit.
    // Read every file again. Only identical YAML can reuse a parsed exercise.
    thread_local! {
        static PARSED: std::cell::Cell<Vec<(String, Value)>> = const { std::cell::Cell::new(Vec::new()) };
    }
    let mut previous = PARSED.take().into_iter();
    let mut rows = Vec::with_capacity(files.len());
    for file in files {
        let data = std::fs::read_to_string(file)?;
        if let Some(pair) = previous.next().filter(|(source, _)| *source == data) {
            rows.push(pair);
            continue;
        }
        let canon = careerbrew_vault::json_yaml::yaml_read(&data)
            .map_err(|_| err("ValueError", "invalid exercise file"))?;
        rows.push((data, careerbrew_setup::value::from_canon(&canon)));
    }
    let mut out: Vec<_> = rows.iter().map(|(_, row)| row.clone()).collect();
    PARSED.set(rows);
    out.sort_by(|left, right| order(left).total_cmp(&order(right)));
    Ok(out)
}

/// `exercises.get`.
pub fn get(ctx: &Ctx, id: &str) -> Result<Value> {
    load(ctx)?
        .into_iter()
        .find(|exercise| text(field(exercise, "id")) == id)
        .ok_or_else(|| err("KeyError", format!("'unknown exercise {id}'")))
}

const ATTEMPTS: &str = "tutor/exercise-attempts.jsonl";

/// `exercises.attempts`.
pub fn attempts(ctx: &Ctx, id: Option<&str>) -> Result<Vec<Value>> {
    Ok(crate::read_jsonl(&ctx.root, ATTEMPTS)?
        .into_iter()
        .filter(|row| id.is_none_or(|id| text(field(row, "exercise")) == id))
        .collect())
}

/// `exercises.status`: per exercise, solved, best score, attempts, best time.
pub fn status(ctx: &Ctx) -> Result<serde_json::Map<String, Value>> {
    let mut out = serde_json::Map::new();
    let synced = crate::read_json(&ctx.root, "tutor/synced-solved.json", json!({}))?;
    for row in attempts(ctx, None)? {
        let id = text(field(&row, "exercise"));
        let entry = out.entry(id).or_insert_with(
            || json!({"attempts": 0, "solved": false, "best": 0.0, "best_seconds": null}),
        );
        entry["attempts"] = json!(entry["attempts"].as_i64().unwrap_or(0) + 1);
        let score = field(&row, "score").and_then(Value::as_f64).unwrap_or(0.0);
        let best = entry["best"].as_f64().unwrap_or(0.0);
        if score > best {
            entry["best"] = field(&row, "score").cloned().unwrap_or(json!(0.0));
        }
        if truthy(field(&row, "correct")) {
            entry["solved"] = json!(true);
            let seconds = field(&row, "seconds").filter(|value| truthy(Some(value)));
            if let Some(seconds) = seconds {
                let better = entry["best_seconds"]
                    .as_f64()
                    .is_none_or(|best| seconds.as_f64().unwrap_or(f64::MAX) < best);
                if better {
                    entry["best_seconds"] = seconds.clone();
                }
            }
        }
    }
    for id in careerbrew_tutor::strings(field(&synced, "exercises")) {
        let entry = out.entry(id).or_insert_with(
            || json!({"attempts": 0, "solved": false, "best": 0.0, "best_seconds": null}),
        );
        entry["synced"] = json!(true);
    }
    Ok(out)
}

pub fn solved(status: &serde_json::Map<String, Value>, id: &str) -> bool {
    status
        .get(id)
        .is_some_and(|row| truthy(field(row, "solved")))
}

/// Only catalog fields suitable for a fresh attempt. Never load a saved draft.
pub fn numbered_prompt(dir: &Path, number: &str) -> Option<String> {
    let order = number.parse::<u32>().ok()?;
    let ex = catalog(dir)
        .ok()?
        .into_iter()
        .find(|ex| ex["order"].as_u64() == Some(order.into()))?;
    Some(format!(
        "{order:03}  {} ({})\n\n{}\n\n{}",
        ex["title"].as_str()?,
        ex["id"].as_str()?,
        ex["statement"].as_str()?.trim(),
        ex["starter"]
            .as_str()
            .or_else(|| ex["signature"].as_str())?
            .trim_end()
    ))
}

/// The sync file holds one import time, not a local grade. Only use it
/// to resolve a pending retry when it is newer than the last failed try.
/// Never write these rows to the learner's attempt log.
pub(crate) fn review_attempts(ctx: &Ctx, retries: &[String]) -> Result<Vec<Value>> {
    let mut rows = attempts(ctx, None)?;
    if retries.is_empty() {
        return Ok(rows);
    }
    let sync = crate::read_json(&ctx.root, "tutor/synced-solved.json", json!({}))?;
    let instant = |row: &Value| {
        row["at"]
            .as_str()
            .and_then(careerbrew_vault::clock::aware_at)
    };
    if let Some(at) = instant(&sync) {
        for id in careerbrew_tutor::strings(field(&sync, "exercises")) {
            if retries.contains(&id)
                && rows
                    .iter()
                    .rev()
                    .find(|row| row["exercise"] == id)
                    .is_some_and(|last| {
                        !truthy(field(last, "correct"))
                            && instant(last).is_some_and(|failed| failed < at)
                    })
            {
                rows.push(json!({"exercise":id,"correct":true,"at":sync["at"]}));
            }
        }
    }
    Ok(rows)
}

/// Replay successful attempts through the card scheduler without random
/// jitter. A full solve graduates immediately, with a four-week first gap.
pub fn review_due(
    ctx: &Ctx,
    history: &[Value],
    focus: &[String],
    skip: &[String],
    allowed: impl Fn(&Value) -> bool,
) -> Result<Option<Value>> {
    use careerbrew_tutor::fsrs;
    use chrono::Duration;
    let mut states = std::collections::BTreeMap::<String, fsrs::CardState>::new();
    let now = crate::now_utc(&ctx.root);
    let zone = careerbrew_tutor::local_zone(&ctx.root);
    let today = now.with_timezone(&zone).date_naive();
    let mut active = None;
    for row in history {
        let Some(at) = row["at"]
            .as_str()
            .and_then(careerbrew_vault::clock::aware_at)
        else {
            continue;
        };
        let id = text(field(row, "exercise"));
        let old = states.get(&id);
        // One distinct review per local day. A failed try keeps its exercise open.
        let passed = truthy(field(row, "correct"));
        if old.is_some_and(|state| state.due <= at) && at.with_timezone(&zone).date_naive() == today
        {
            if passed {
                return Ok(None);
            }
            active = Some(id.clone());
        }
        if !passed {
            continue;
        }
        let mut next = fsrs::next_state(old, fsrs::rating_of("easy")?, at)?;
        let minimum = old
            .and_then(|s| s.last_review.map(|last| (s.due - last).num_days() + 1))
            .unwrap_or(28);
        next.due = next
            .due
            .max(at + Duration::days(minimum.min(fsrs::MAXIMUM_INTERVAL)));
        states.insert(id, next);
    }
    states.retain(|id, state| {
        state.due <= now
            && !skip.contains(id)
            && active.as_ref().is_none_or(|current| current == id)
    });
    if states.is_empty() {
        return Ok(None);
    }
    if crate::teacher::today_rows(ctx)?.iter().any(|row| {
        row["kind"] == "exercise"
            && row["outcome"] == "skipped"
            && states.contains_key(&text(field(row, "ref")))
    }) {
        return Ok(None);
    }
    // AI goals can also list the general curriculum as a fallback for new work.
    let ai = focus
        .iter()
        .any(|pattern| AI_PATTERNS.contains(&pattern.as_str()));
    Ok(load(ctx)?
        .into_iter()
        .filter(|ex| {
            allowed(ex)
                && is_ai(ex) == ai
                && focus.contains(&text(field(ex, "pattern")))
                && states.contains_key(&text(field(ex, "id")))
        })
        .min_by_key(|ex| {
            let rank = match ex["difficulty"].as_str() {
                Some("hard") => 0,
                Some("medium") => 1,
                _ => 2,
            };
            (rank, states[&text(field(ex, "id"))].due)
        }))
}

/// `exercises.next_exercise`.
pub fn next_exercise(ctx: &Ctx, focus: &[String], skip: &[String]) -> Result<Option<Value>> {
    let st = status(ctx)?;
    let todo = load(ctx)?
        .into_iter()
        .filter(|exercise| {
            let id = text(field(exercise, "id"));
            !skip.contains(&id)
                && !st
                    .get(&id)
                    .is_some_and(|row| truthy(field(row, "solved")) || truthy(field(row, "synced")))
        })
        .collect::<Vec<_>>();
    let todo = track_order(todo, focus);
    Ok(preferred(&todo, focus).cloned())
}

/// Keep curriculum order, falling back to the first item if no topic matches.
pub fn preferred<'a>(todo: &'a [Value], focus: &[String]) -> Option<&'a Value> {
    todo.iter()
        .find(|ex| focus.contains(&text(field(ex, "pattern"))))
        .or_else(|| todo.first())
}

/// `exercises.submit`: run and grade through the runner seam, store the
/// attempt and log mistakes. Returns everything the teacher needs.
pub fn submit(
    ctx: &Ctx,
    id: &str,
    code: &str,
    seconds: Option<i64>,
    hints_used: usize,
) -> Result<Value> {
    let exercise = get(ctx, id)?;
    let outcome = ctx.seams.runner.run(&exercise, code)?;
    let grade = ctx.seams.runner.grade(&exercise, code, &outcome)?;
    let first = attempts(ctx, Some(id))?.is_empty();
    let complexity_ok = match field(&grade, "complexity") {
        None | Some(Value::Null) => Value::Null,
        Some(complexity) => complexity.get("ok").cloned().unwrap_or(Value::Null),
    };
    let mut row = json!({
        "exercise": id,
        "at": crate::stamp(&ctx.root),
        "seconds": seconds,
        "hints": hints_used,
        "correct": field(&grade, "correct").cloned().unwrap_or(Value::Null),
        "score": field(&grade, "score").cloned().unwrap_or(Value::Null),
        "passed": field(&grade, "passed").cloned().unwrap_or(Value::Null),
        "total": field(&grade, "total").cloned().unwrap_or(Value::Null),
        "first": first,
        "complexity_ok": complexity_ok,
        "code": code,
    });
    if grade["style_checked"] == false {
        row["style_checked"] = json!(false);
    }
    careerbrew_tutor::append_jsonl(&ctx.root, ATTEMPTS, std::slice::from_ref(&row))?;
    let found = careerbrew_tutor::mistakes::from_exercise(
        &ctx.root,
        &ctx.public,
        &exercise,
        &outcome,
        &grade,
    )?;
    let correct = truthy(field(&grade, "correct"));
    careerbrew_tutor::emit(
        &ctx.root,
        "exercise.submit",
        vec![
            (
                "status",
                careerbrew_vault::canon::Canon::Str(if correct { "pass" } else { "fail" }.into()),
            ),
            (
                "seconds",
                careerbrew_vault::canon::Canon::Int(seconds.unwrap_or(0).into()),
            ),
        ],
    )?;
    let tests = field(&exercise, "tests")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let shown = field(&outcome, "results")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|row| !truthy(field(row, "ok")))
        .take(3)
        .map(|row| {
            let index = field(row, "i").and_then(Value::as_u64).unwrap_or(0) as usize;
            let test = tests.get(index).cloned().unwrap_or(json!({}));
            let mut row = row.clone();
            row["args"] = match test.get("args") {
                Some(args) => args.clone(),
                None => test.get("ops").cloned().unwrap_or(Value::Null),
            };
            row["expected"] = test.get("expected").cloned().unwrap_or(Value::Null);
            row
        })
        .collect::<Vec<_>>();
    Ok(json!({
        "grade": grade,
        "error": field(&outcome, "error").cloned().unwrap_or(Value::Null),
        "failing": shown,
        "mistakes": found,
        "solution": if correct { field(&exercise, "solution").cloned().unwrap_or(Value::Null) } else { Value::Null },
    }))
}

/// Use the isolated Python child only for explicit Python practice.
impl Runner for careerbrew_exercises::runner::PythonPractice {
    fn run(&self, exercise: &Value, code: &str) -> Result<Value> {
        self.run(exercise, code).map_err(|e| err("RuntimeError", e))
    }
    fn grade(&self, exercise: &Value, code: &str, outcome: &Value) -> Result<Value> {
        Ok(self.grade(exercise, code, outcome))
    }
}
