//! `GET /api/teach` (#1280, `server.teach_view`): the next step, today's
//! summary and the rules version, from the teacher component. It reads only,
//! so None forwards the request to the Python handler.
//!
//! `serde_json` sorts object keys, so the objects the teacher builds are
//! written in the order Python builds them. A stored record (a card, a
//! mistake, an approval, a job) keeps the sorted order: the page reads it by
//! key.

use crate::json::J;
use crate::views::Answer;
use careerbrew_teacher::seams::{Planner, Runner, Seams};
use careerbrew_teacher::{interview::KnowledgeLoops, teacher};
use careerbrew_vault::transfer::Context;
use serde_json::{json, Value};
use std::path::PathBuf;

const ANSWER: &[&str] = &["step", "summary", "rules_version"];
const STEP: &[&str] = &[
    "kind",
    "title",
    "why",
    "started",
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
];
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

/// The key order of the object under `name`.
fn order(name: &str) -> &'static [&'static str] {
    match name {
        "step" => STEP,
        "summary" => SUMMARY,
        "exercise" => EXERCISE,
        "example" | "worked_example" => EXAMPLE,
        "tests" => TEST,
        _ => &[],
    }
}

fn out(value: &Value, keys: &[&str]) -> J {
    match value {
        Value::Null => J::Null,
        Value::Bool(flag) => J::Bool(*flag),
        Value::Number(number) => J::Num(number.to_string()),
        Value::String(text) => J::Str(text.clone()),
        Value::Array(items) => J::List(items.iter().map(|item| out(item, keys)).collect()),
        Value::Object(map) => {
            let place = |key: &str| keys.iter().position(|k| *k == key).unwrap_or(keys.len());
            let mut fields: Vec<(&String, &Value)> = map.iter().collect();
            fields.sort_by_key(|(key, _)| place(key));
            J::Obj(
                fields
                    .into_iter()
                    .map(|(key, value)| (key.clone(), out(value, order(key))))
                    .collect(),
            )
        }
    }
}

/// `repo` is the checkout Python reads, `public` its card folder.
pub fn read(ctx: &Context, repo: PathBuf, public: PathBuf) -> Option<Answer> {
    // Python reads an empty override as unset.
    if std::env::var_os("CAREERBREW_EXERCISES").is_some_and(|dir| dir.is_empty()) {
        return None;
    }
    let ctx = careerbrew_teacher::Ctx {
        root: ctx.root.clone(),
        public,
        seams: Seams {
            runner: Box::new(ReadOnly),
            loops: Box::new(KnowledgeLoops {
                base: repo.join("knowledge"),
            }),
            planner: Box::new(ReadOnly),
            plant_utc_day: false,
        },
        repo,
    };
    let view = json!({
        "step": teacher::next_step(&ctx).ok()?,
        "summary": teacher::summary(&ctx).ok()?,
        "rules_version": teacher::rules_version(&ctx).ok()?,
    });
    Some(Ok(out(&view, ANSWER)))
}
