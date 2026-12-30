//! `GET /api/teach` (#1280, `server.teach_view`): the next step, today's
//! summary and the rules version, from the teacher component. It reads only,
//! and `POST /api/teach/complete`. None forwards
//! the request to the Python handler, always before the first write.
//!
//! `serde_json` sorts object keys, so the answer is written in the order
//! Python keeps: the objects the teacher builds in a fixed order, and a
//! stored record (a card, a mistake, an approval, a job, an exercise's maps)
//! in the order of the file it came from.

use crate::json::J;
use crate::views::Answer;
use careerbrew_exercises::runner::{PythonPractice, NO_PRACTICE_PYTHON};
use careerbrew_teacher::seams::{Planner, Runner, Seams};
use careerbrew_teacher::{interview::KnowledgeLoops, teacher};
use careerbrew_vault::canon::Canon;
use careerbrew_vault::transfer::Context;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

const ANSWER: &[&str] = &["step", "summary", "rules_version"];
const STEP: &[&str] = &[
    "kind",
    "title",
    "why",
    "started",
    "drill",
    "approval",
    "setup",
    "mistake",
    "summary",
    "card",
    "pattern",
    "lesson",
    "prompt",
    "example",
    "guides",
    "exercise",
    "attempts",
    "job",
    "tier",
    "checklist",
    "retry",
];
const DRILL: &[&str] = &["id", "topic", "teach", "prompt", "minutes", "criteria"];
const CRITERION: &[&str] = &["id", "text"];
const SUMMARY: &[&str] = &["steps", "minutes", "by_kind", "mistake_repeat_rate"];
const EXERCISE: &[&str] = &[
    "id",
    "order",
    "pattern",
    "difficulty",
    "title",
    "statement",
    "signature",
    "lesson",
    "starter",
    "hints",
    "worked_example",
    "watch_out",
    "tests",
];
const EXAMPLE: &[&str] = &["title", "statement", "solution"];
const TEST: &[&str] = &["args", "expected", "note"];
/// A public card as `all_cards` builds it, and the keys every card gains.
const COMPLETE: &[&str] = &["message", "result", "next"];
const RESULT: &[&str] = &["grade", "error", "failing", "mistakes", "solution"];
const GRADE: &[&str] = &[
    "passed",
    "total",
    "correct",
    "complexity",
    "style",
    "style_checked",
    "score",
];
const COMPLEXITY: &[&str] = &["expected", "slope", "ok"];
const FAILING: &[&str] = &["i", "ok", "got", "error", "line", "ms", "args", "expected"];
const MISTAKE: &[&str] = &["at", "source", "pattern", "kind", "detail", "tip", "repeat"];
const CARD: &[&str] = &[
    "id",
    "question",
    "answer",
    "topic",
    "tags",
    "deck",
    "mode",
    "explanation",
    "explanation_id",
];

/// Reading a step runs no code and rebuilds no plan.
struct ReadOnly;

impl Runner for ReadOnly {
    fn run(&self, _: &Value, _: &str) -> careerbrew_teacher::Result<Value> {
        Err(refused())
    }
    fn grade(&self, _: &Value, _: &str, _: &Value) -> careerbrew_teacher::Result<Value> {
        Err(refused())
    }
}

impl Planner for ReadOnly {
    fn replan(&self) -> careerbrew_teacher::Result<Value> {
        Err(refused())
    }
}

fn refused() -> careerbrew_teacher::TutorError {
    std::io::Error::other("a read route does not act").into()
}

/// The key order of an object the teacher builds under `name`.
fn built(name: &str) -> Option<&'static [&'static str]> {
    Some(match name {
        "" => ANSWER,
        "step" | "next" => STEP,
        "complete" => COMPLETE,
        "result" => RESULT,
        "grade" => GRADE,
        "complexity" => COMPLEXITY,
        "failing" => FAILING,
        "mistakes" => MISTAKE,
        "summary" => SUMMARY,
        "exercise" => EXERCISE,
        "drill" => DRILL,
        "criteria" => CRITERION,
        "example" | "worked_example" => EXAMPLE,
        "tests" => TEST,
        _ => return None,
    })
}

/// The key orders of the stored records a step can hold.
#[derive(Default)]
struct Stored {
    /// By the whole record, for one the step holds unchanged.
    whole: HashMap<String, Vec<String>>,
    /// By id, for a card, which gains keys on the way out.
    cards: HashMap<String, Vec<String>>,
}

fn key_text(key: &Canon) -> Option<String> {
    match key {
        Canon::Str(text) => Some(text.clone()),
        Canon::Int(n) => Some(n.to_string()),
        _ => None,
    }
}

impl Stored {
    fn add(&mut self, value: &Canon) {
        match value {
            Canon::List(items) => items.iter().for_each(|item| self.add(item)),
            Canon::Map(pairs) => {
                let keys: Vec<String> = pairs.iter().filter_map(|(k, _)| key_text(k)).collect();
                let whole = careerbrew_setup::value::from_canon(value).to_string();
                self.whole.entry(whole).or_insert(keys);
                pairs.iter().for_each(|(_, v)| self.add(v));
            }
            _ => {}
        }
    }

    fn add_cards(&mut self, deck: &Canon) {
        let Canon::Map(pairs) = deck else {
            return;
        };
        let cards = pairs
            .iter()
            .find(|(k, _)| key_text(k).as_deref() == Some("cards"));
        let Some((_, Canon::List(cards))) = cards else {
            return;
        };
        for card in cards {
            let Canon::Map(fields) = card else {
                continue;
            };
            let id = fields
                .iter()
                .find(|(k, _)| key_text(k).as_deref() == Some("id"))
                .and_then(|(_, id)| key_text(id));
            if let Some(id) = id {
                let keys = fields.iter().filter_map(|(k, _)| key_text(k)).collect();
                // A later deck wins, as in `all_cards`.
                self.cards.insert(id, keys);
            }
            self.add(card);
        }
    }

    /// The orders of the file the step of this `kind` reads its record from.
    /// A file that cannot be read adds nothing: the teacher has read it.
    fn load(ctx: &careerbrew_teacher::Ctx, vault: &Context, kind: &str) -> Self {
        let mut stored = Self::default();
        let store = vault.store();
        let empty = || Canon::Map(Vec::new());
        match kind {
            "approve" => {
                if let Ok(v) = store.read_json(&ctx.root.join("approvals.json"), empty(), false) {
                    stored.add(&v);
                }
            }
            "mistake" => {
                if let Ok(rows) = store.read_jsonl(&ctx.root.join("tutor/mistakes.jsonl"), false) {
                    rows.iter().for_each(|row| stored.add(row));
                }
            }
            "resume" => {
                if let Ok(v) = store.read_json(&ctx.root.join("jobs/strategy.json"), empty(), false)
                {
                    stored.add(&v);
                }
            }
            "card" | "validate" => {
                for path in yaml_in(&ctx.root.join("tutor/decks")) {
                    if let Ok(deck) = store.read_yaml(&path, empty(), false) {
                        stored.add_cards(&deck);
                    }
                }
            }
            "lesson" | "exercise" => {
                let folder = std::env::var_os("CAREERBREW_EXERCISES")
                    .map_or_else(|| ctx.repo.join("knowledge/exercises"), PathBuf::from);
                for path in yaml_in(&folder) {
                    let read = std::fs::read_to_string(path).ok();
                    if let Some(v) =
                        read.and_then(|t| careerbrew_vault::json_yaml::yaml_read(&t).ok())
                    {
                        stored.add(&v);
                    }
                }
            }
            _ => {}
        }
        stored
    }

    /// The order of the keys of `value`, the object under `name`.
    fn order(&self, value: &Value, name: &str) -> Vec<String> {
        let fixed = |keys: &[&str]| keys.iter().map(|k| (*k).to_owned()).collect::<Vec<_>>();
        if let Some(keys) = built(name) {
            return fixed(keys);
        }
        if name == "card" {
            let id = value["id"]
                .as_str()
                .map_or_else(|| value["id"].to_string(), str::to_owned);
            let mut keys = self.cards.get(&id).cloned().unwrap_or_default();
            keys.extend(fixed(CARD));
            return keys;
        }
        self.whole
            .get(&value.to_string())
            .cloned()
            .unwrap_or_default()
    }
}

fn yaml_in(folder: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "yaml"))
        .collect();
    files.sort();
    files
}

fn out(value: &Value, name: &str, stored: &Stored) -> Option<J> {
    Some(match value {
        Value::Null => J::Null,
        Value::Bool(flag) => J::Bool(*flag),
        Value::Number(number) => {
            let text = number.to_string();
            if text.contains(['.', 'e', 'E']) {
                // Python's `repr`: `1e-05` and `1e+16`.
                J::Num(
                    careerbrew_vault::json_yaml::json_compact_python(&Canon::Float(
                        number.as_f64().filter(|f| f.is_finite())?,
                    ))
                    .ok()?,
                )
            } else {
                J::Num(text)
            }
        }
        Value::String(text) => J::Str(text.clone()),
        Value::Array(items) => J::List(
            items
                .iter()
                .map(|item| out(item, name, stored))
                .collect::<Option<_>>()?,
        ),
        Value::Object(map) => {
            let keys = stored.order(value, name);
            let place = |key: &str| keys.iter().position(|k| k == key).unwrap_or(keys.len());
            let mut fields: Vec<(&String, &Value)> = map.iter().collect();
            fields.sort_by_key(|(key, _)| place(key));
            J::Obj(
                fields
                    .into_iter()
                    .map(|(key, value)| Some((key.clone(), out(value, key, stored)?)))
                    .collect::<Option<_>>()?,
            )
        }
    })
}

/// Python's `BAD_INPUT` classes: a refused act, not a failure.
const BAD_INPUT: &[&str] = &[
    "ValueError",
    "TypeError",
    "KeyError",
    "AttributeError",
    "OverflowError",
    "RecursionError",
];

/// The answer and, for a real failure, the `web.api` row `do_POST` writes.
/// The teacher may have written by now, so the request never goes to Python.
fn failed(root: &Path, class: &str, message: &str, since: Instant) -> (u16, String) {
    let terms = match careerbrew_setup::redaction::terms_for_print(root) {
        Ok(terms) => terms,
        Err(reason) => return (500, reason),
    };
    let cut = |text: String| careerbrew_policy::outputs::cut(&text, 300, &terms);
    if BAD_INPUT.contains(&class) {
        return (400, cut(format!("bad request: {message}")));
    }
    // A log that cannot be written does not change the answer.
    let _ = careerbrew_tutor::emit(
        root,
        "web.api",
        vec![
            ("status", Canon::Str("error".into())),
            ("route", Canon::Str("teach.complete".into())),
            ("error", Canon::Str(class.to_ascii_lowercase())),
            (
                "ms",
                Canon::Int((since.elapsed().as_millis() as i64).into()),
            ),
        ],
    );
    (500, cut(format!("server error: {message}")))
}

/// `datetime.fromisoformat` with an offset.
fn python_reads_time(text: &str) -> bool {
    careerbrew_vault::clock::aware_at(text).is_some()
}

/// The teacher over the data home, with `runner` for learner code.
fn teacher_ctx(
    vault: &Context,
    repo: PathBuf,
    public: PathBuf,
    runner: Box<dyn Runner>,
) -> careerbrew_teacher::Ctx {
    careerbrew_teacher::Ctx {
        root: vault.root.clone(),
        public,
        seams: Seams {
            runner,
            loops: Box::new(KnowledgeLoops {
                base: repo.join("knowledge"),
            }),
            planner: Box::new(ReadOnly),
            plant_utc_day: false,
        },
        repo,
    }
}

/// The Python that runs learner and reference code: see [`PythonPractice::find`].
pub fn practice_runner(repo: &Path) -> Option<PythonPractice> {
    PythonPractice::find(repo)
}

/// Only a submitted solution needs an interpreter. The command also checks
/// this before reading the solution from a file or standard input.
pub fn needs_practice(step: &Value, result: &Value) -> bool {
    step["kind"] == "exercise" && result["skip"] != true && result["code"].is_string()
}

/// A server-instance hook for a fixture runner. The route owns each runner
/// for just one request.
pub type PracticeRunnerFactory = fn() -> Box<dyn Runner>;

/// The teacher that runs a submitted solution.
pub fn practice_ctx(
    vault: &Context,
    repo: PathBuf,
    public: PathBuf,
) -> Option<careerbrew_teacher::Ctx> {
    let runner = Box::new(practice_runner(&repo)?);
    Some(teacher_ctx(vault, repo, public, runner))
}

// An empty override and an unset override have different native meanings.
fn empty_exercise_override() -> bool {
    std::env::var_os("CAREERBREW_EXERCISES").is_some_and(|dir| dir.is_empty())
}

/// `repo` is the checkout Python reads (`knowledge/`), `public` its card decks.
pub fn read(vault: &Context, repo: PathBuf, public: PathBuf) -> Option<Answer> {
    if empty_exercise_override() {
        return None;
    }
    let ctx = teacher_ctx(vault, repo, public, Box::new(ReadOnly));
    let (mut step, id) = next_with_id(&ctx)?;
    set_step_id(&mut step, id, false);
    let view = json!({
        "step": step,
        "summary": teacher::summary(&ctx).ok()?,
        "rules_version": teacher::rules_version(&ctx).ok()?,
    });
    let stored = Stored::load(&ctx, vault, view["step"]["kind"].as_str()?);
    Some(Ok(out(&view, "", &stored)?))
}

/// Read the log before choosing the step. If a finish appends a row while
/// we choose, refresh both once. Never attach a later id to an older step.
fn next_with_id(ctx: &careerbrew_teacher::Ctx) -> Option<(Value, String)> {
    let mut rows = teacher::log(ctx).ok()?;
    let mut step = teacher::next_step(ctx).ok()?;
    let latest = teacher::log(ctx).ok()?;
    if latest.len() != rows.len() {
        rows = latest;
        step = teacher::next_step(ctx).ok()?;
    }
    let id = teacher::occurrence(&rows, &step);
    Some((step, id))
}

/// The current step, its stable id and its JSON in Python's key order.
pub struct Current {
    pub step: Value,
    pub id: String,
    pub json: J,
}

/// `teach next` for the CLI: the next step, read only.
pub fn current(vault: &Context, repo: PathBuf, public: PathBuf) -> Option<Current> {
    if empty_exercise_override() {
        return None;
    }
    let ctx = teacher_ctx(vault, repo, public, Box::new(ReadOnly));
    let (step, id) = next_with_id(&ctx)?;
    let stored = Stored::load(&ctx, vault, step["kind"].as_str()?);
    let mut json = out(&step, "step", &stored)?;
    if let J::Obj(fields) = &mut json {
        fields.push(("id".into(), J::Str(id.clone())));
    }
    Some(Current { step, id, json })
}

/// Daily lessons never execute submitted code.
pub fn daily_context(vault: &Context, repo: PathBuf, public: PathBuf) -> careerbrew_teacher::Ctx {
    teacher_ctx(vault, repo, public, Box::new(ReadOnly))
}

/// Today's lesson for the CLI, the watcher and the Today page (#279). None
/// inside when the setting is off or nothing is due.
pub fn daily_lesson(vault: &Context, repo: PathBuf, public: PathBuf) -> Option<Option<Value>> {
    let ctx = daily_context(vault, repo, public);
    careerbrew_teacher::daily::lesson(&ctx, &|text| {
        !careerbrew_reports::plan_checks::work_words(text).is_empty()
    })
    .ok()
}

/// Use the same study goal as Teach me, including a work growth goal.
pub fn practice_topics(vault: &Context, repo: PathBuf, public: PathBuf) -> Option<Vec<String>> {
    let ctx = teacher_ctx(vault, repo, public, Box::new(ReadOnly));
    let goal = careerbrew_teacher::goals::study_goal(&ctx, None).ok()?;
    let focus = careerbrew_teacher::goals::focus(&ctx, goal.as_ref()).ok()?;
    Some(careerbrew_tutor::strings(focus.get("card_topics")))
}

/// `goals.focus(goal)` with the tracked interview loops.
pub(crate) fn goal_focus(vault: &Context, repo: PathBuf, goal: &Canon) -> Option<Value> {
    let public = repo.join("knowledge/cards");
    let ctx = teacher_ctx(vault, repo, public, Box::new(ReadOnly));
    let goal = careerbrew_setup::value::from_canon(goal);
    careerbrew_teacher::goals::focus(&ctx, Some(&goal)).ok()
}

/// Keep first occurrences compatible with the original web response. A
/// repeated item needs its occurrence number so an old tab cannot save it.
fn set_step_id(step: &mut Value, id: String, command: bool) {
    if command || id != teacher::first_id(step) {
        step["id"] = json!(id);
    }
}

/// A web view supplies a timer or an occurrence id. Older bare forms
/// may submit only the current step.
fn named_step(
    ctx: &careerbrew_teacher::Ctx,
    sid: &str,
    rows: &[Value],
    opened: Option<chrono::DateTime<chrono::FixedOffset>>,
) -> Option<Result<Value, String>> {
    if opened.is_some() {
        if let Some(step) = teacher::opened_item(ctx, sid, rows).ok()? {
            return Some(Ok(step));
        }
    }
    let current = teacher::next_step(ctx).ok()?;
    let id = teacher::occurrence(rows, &current);
    if id == sid {
        return Some(Ok(current));
    }
    // Only scheduled items depend on what was due at the start.
    // Keep the current log so a second submission cannot reuse an id.
    if let Some(began) = opened {
        if !matches!(
            sid.split(':').next()?,
            "lesson" | "exercise" | "approve" | "mistake"
        ) {
            let then = careerbrew_tutor::as_of(began, || teacher::next_step(ctx)).ok()?;
            if teacher::occurrence(rows, &then) == sid {
                return Some(Ok(then));
            }
        }
    }
    Some(Err(format!(
        "{sid} is not the current step; it is {id}. Run `careerbrew teach next --json`."
    )))
}

/// Refuse invalid flags before the command opens a file or waits on stdin.
pub fn preflight(
    vault: &Context,
    repo: &Path,
    public: &Path,
    sid: &str,
    seconds: i64,
) -> Option<Result<Value, String>> {
    if empty_exercise_override() {
        return None;
    }
    let ctx = teacher_ctx(vault, repo.into(), public.into(), Box::new(ReadOnly));
    let rows = teacher::log(&ctx).ok()?;
    let (began, _) = careerbrew_teacher::study::started(&ctx, &rows, seconds);
    named_step(&ctx, sid, &rows, Some(began))
}

/// A field that is missing or text.
fn optional_text(value: &Value) -> bool {
    value.is_null() || value.is_string()
}

/// A field that is missing or a flag.
fn optional_flag(value: &Value) -> bool {
    value.is_null() || value.is_boolean()
}

/// True when every record and value this step needs is there, so Python would
/// accept it and nothing can stop the teacher between two writes.
fn ready(ctx: &careerbrew_teacher::Ctx, step: &Value, result: &Value) -> Option<bool> {
    let named = |value: &Value| value.as_str().is_some_and(|text| !text.is_empty());
    let has_card = |id: &str| {
        Some(
            teacher::ordered_cards(ctx)
                .ok()?
                .iter()
                .any(|card| card["id"] == id),
        )
    };
    Some(match step["kind"].as_str()? {
        _ if result["skip"] == true => {
            step["kind"] != "resume" || named(&step["job"]["posting_id"])
        }
        "goal" | "done" => true,
        "drill" => {
            let id = step["drill"]["id"].as_str()?;
            let met = result["met"].as_array()?;
            let known = step["drill"]["criteria"].as_array()?;
            // A blank answer is refused by the teacher before any write.
            (result["answer"].is_null() || result["answer"].is_string())
                && met
                    .iter()
                    .all(|m| known.iter().any(|c| m.is_string() && c["id"] == *m))
                && (result["answer"]
                    .as_str()
                    .is_none_or(|a| a.trim().is_empty())
                    || teacher::item_exists(ctx, id).ok()?)
        }
        "approve" => {
            let id = step["approval"]["id"].as_str()?;
            matches!(result["decision"].as_str(), Some("approved" | "rejected"))
                && result.get("note").is_none_or(Value::is_string)
                // Another tab can have decided it: the teacher then refuses
                // before any write.
                && careerbrew_teacher::read_json(&ctx.root, "approvals.json", json!([]))
                    .ok()?
                    .as_array()?
                    .iter()
                    .any(|row| row["id"] == id)
        }
        "mistake" => named(&step["mistake"]["at"]) && named(&step["mistake"]["tip"]),
        "card" => {
            matches!(
                result["rating"].as_str(),
                Some("again" | "hard" | "good" | "easy")
            ) && has_card(step["card"]["id"].as_str()?)?
        }
        "lesson" => {
            named(&step["pattern"])
                && optional_flag(&result["confirmed"])
                && optional_text(&result["explanation"])
        }
        "exercise" => {
            let id = step["exercise"]["id"].as_str()?;
            result["code"].is_string()
                && optional_flag(&step["retry"])
                // `len(None)` raises in Python; a missing list is empty.
                && step["exercise"].get("hints").is_none_or(Value::is_array)
                && careerbrew_teacher::seams::get(ctx, id).is_ok()
        }
        "validate" => {
            matches!(
                result["decision"].as_str(),
                None | Some("keep" | "fix" | "drop")
            ) && result.get("decision").is_none_or(Value::is_string)
                && optional_text(&result["answer"])
                && has_card(step["card"]["id"].as_str()?)?
        }
        "resume" => {
            named(&step["job"]["company"])
                && named(&step["job"]["posting_id"])
                && optional_flag(&result["sent"])
                && (result["sent"] != true
                    || matches!(step["tier"].as_str(), Some("dream" | "target" | "practice")))
        }
        _ => false,
    })
}

pub fn complete(
    vault: &Context,
    repo: PathBuf,
    public: PathBuf,
    sid: &str,
    seconds: i64,
    given: &teacher::Given,
    skip: bool,
) -> Option<Answer> {
    let input = Input::Command(given, skip);
    checked(vault, repo, public, sid, seconds, input, None)
}

enum Input<'a> {
    Command(&'a teacher::Given, bool),
    Web(&'a Value, &'a Value, bool),
}

const STALE: &str = "This is no longer the current step. Refresh Teach me and try again.";

pub(crate) fn complete_with_practice(
    vault: &Context,
    repo: PathBuf,
    public: PathBuf,
    body: &Value,
    practice: Option<PracticeRunnerFactory>,
    owner_grade: bool,
) -> Option<Answer> {
    let (step, result) = (&body["step"], &body["result"]);
    if !step.is_object() || !result.is_object() {
        return None;
    }
    let started = &step["started"];
    if !started.is_null() && !python_reads_time(started.as_str()?) {
        return None;
    }
    let first = teacher::first_id(step);
    let sid = step["id"].as_str().unwrap_or(&first);
    let seconds = teacher::started_seconds(step).min(86_400);
    checked(
        vault,
        repo,
        public,
        sid,
        seconds,
        Input::Web(step, result, owner_grade),
        practice,
    )
}

fn checked(
    vault: &Context,
    repo: PathBuf,
    public: PathBuf,
    sid: &str,
    seconds: i64,
    input: Input<'_>,
    practice: Option<PracticeRunnerFactory>,
) -> Option<Answer> {
    if empty_exercise_override() {
        return None;
    }
    let ctx = teacher_ctx(vault, repo.clone(), public.clone(), Box::new(ReadOnly));
    with_step_lock(vault, || {
        let rows = teacher::log(&ctx).ok()?;
        let opened = match input {
            Input::Command(..) => true,
            Input::Web(sent, ..) => sent["started"].is_string() || sent["id"].is_string(),
        };
        let (began, paid) = careerbrew_teacher::study::started(&ctx, &rows, seconds);
        let step = match named_step(&ctx, sid, &rows, opened.then_some(began))? {
            Ok(found) => found,
            Err(message) => {
                return Some(Err((
                    400,
                    match input {
                        Input::Command(..) => message,
                        Input::Web(..) => STALE.into(),
                    },
                )))
            }
        };
        let result = match input {
            Input::Command(given, skip) => match teacher::result_for(&step, given, skip) {
                Ok(result) => result,
                Err(error) => return Some(Err((400, error.message))),
            },
            Input::Web(sent, result, _) => {
                if teacher::first_id(sent) != teacher::first_id(&step) {
                    return Some(Err((400, STALE.into())));
                }
                if step["kind"] == "exercise"
                    && result["skip"] == true
                    && result.get("code").is_some()
                {
                    return Some(Err((
                        400,
                        "Skip the exercise or submit code, not both.".into(),
                    )));
                }
                result.clone()
            }
        };
        let runner: Box<dyn Runner> = match practice {
            _ if !needs_practice(&step, &result) => Box::new(ReadOnly),
            Some(make_runner) => make_runner(),
            None => match practice_runner(&repo) {
                Some(runner) => Box::new(runner),
                None => {
                    let message = match input {
                        Input::Command(..) => NO_PRACTICE_PYTHON.to_owned(),
                        Input::Web(..) => format!("bad request: {NO_PRACTICE_PYTHON}"),
                    };
                    return Some(Err((400, message)));
                }
            },
        };
        let writable = teacher_ctx(vault, repo.clone(), public.clone(), runner);
        save(vault, &writable, &step, &result, paid, &input)
    })
}

/// Only writers need the per-folder lock.
fn with_step_lock(vault: &Context, operation: impl Fn() -> Option<Answer>) -> Option<Answer> {
    let since = Instant::now();
    let path = vault.root.join(".teach-complete.lock");
    loop {
        match careerbrew_vault::lock::try_with_exact_lock(&path, &operation) {
            Ok(Some(answer)) => return answer,
            Ok(None) if since.elapsed() < std::time::Duration::from_secs(5) => {
                std::thread::sleep(std::time::Duration::from_millis(25))
            }
            Ok(None) => {
                return Some(Err((
                    409,
                    "Another step is saving. Wait a moment and try again.".into(),
                )))
            }
            Err(_) => {
                return Some(Err((
                    500,
                    "Cannot lock the study log. Check the data folder permissions and try again."
                        .into(),
                )))
            }
        }
    }
}

fn save(
    vault: &Context,
    ctx: &careerbrew_teacher::Ctx,
    step: &Value,
    result: &Value,
    paid: i64,
    input: &Input<'_>,
) -> Option<Answer> {
    let command = matches!(input, Input::Command(..));
    let since = Instant::now();
    if !ready(ctx, step, result)? {
        return None;
    }
    let mut done = match teacher::complete_with_credit(
        ctx,
        step,
        result,
        Some(paid),
        matches!(input, Input::Web(_, _, true)),
    ) {
        Ok(done) => done,
        // The runner fails before the first write.
        Err(error) if error.class == "RuntimeError" => return None,
        Err(error) => {
            let message = error.message;
            return Some(Err(failed(&ctx.root, error.class, &message, since)));
        }
    };
    let rows = match teacher::log(ctx) {
        Ok(rows) => rows,
        Err(error) => return Some(Err(failed(&ctx.root, error.class, &error.message, since))),
    };
    let id = teacher::occurrence(&rows, &done["next"]);
    set_step_id(&mut done["next"], id, command);
    let kind = done["next"]["kind"].as_str().unwrap_or_default().to_owned();
    let stored = Stored::load(ctx, vault, &kind);
    Some(
        out(&done, "complete", &stored)
            .ok_or_else(|| failed(&ctx.root, "OSError", "the answer cannot be written", since)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refused_act_is_400_and_a_failure_is_500_with_its_row() {
        let root = std::env::temp_dir().join(format!("cb-teach-failed-{}", std::process::id()));
        let since = Instant::now();
        assert_eq!(
            failed(&root, "ValueError", "already approved", since),
            (400, "bad request: already approved".into())
        );
        assert_eq!(
            failed(&root, "OSError", "disk", since),
            (500, "server error: disk".into())
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_start_time_python_refuses_is_refused() {
        assert!(python_reads_time("2026-11-20T08:00:00+00:00"));
        assert!(python_reads_time("2026-11-20T08:00:00Z"));
        for text in [
            "2026-11-20T08:00:60Z",
            "2026-11-20T08:00:00z",
            "2026-11-20T08:00:00",
        ] {
            assert!(!python_reads_time(text), "{text}");
        }
    }
}
