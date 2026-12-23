//! `GET` and `POST /api/jobs/profession` (`server.profession_switch`, US-131),
//! over `careerbrew_career::profession`.
//!
//! Native: the view, the `label` action and the answer to an unknown action.
//! `check` reads job boards, O*NET and exchange rates, so it forwards to
//! Python, as does any file or body Python would read another way. Every
//! forward comes before the first write or event.

use crate::json::{self, J};
use crate::views::Answer;
use careerbrew_career::profession::{self, Marked};
use careerbrew_vault::canon::Canon;
use careerbrew_vault::transfer::Context;
use serde_json::Value;
use std::collections::BTreeMap;
use std::panic::AssertUnwindSafe;
use std::sync::{Mutex, PoisonError};

/// The served view, or None to forward.
pub fn read(ctx: &Context) -> Option<Answer> {
    let view = std::panic::catch_unwind(AssertUnwindSafe(|| profession::view(&ctx.root, ctx)))
        .ok()
        .flatten()?;
    Some(Ok(answer(&view)?))
}

/// The server runs one thread for each connection, and a mark reads the
/// report and writes it back: one at a time, or a mark is lost. Python takes no
/// lock, so a mark it saves at the same moment can still be lost.
static MARKS: Mutex<()> = Mutex::new(());

/// The `profession.act` branch of `server.post`; None forwards.
pub fn post(ctx: &Context, body: &Value) -> Option<Answer> {
    let body = body.as_object()?;
    match body.get("action").and_then(Value::as_str) {
        Some("check") => return None,
        Some("label") => {}
        _ => return Some(refusal("send action check or label".to_owned())),
    }
    let text = |key: &str, default: &'static str| match body.get(key) {
        Some(value) if truthy(value) => value.as_str().map(str::to_owned),
        _ => Some(default.to_owned()),
    };
    let reference = text("id", "latest")?;
    let rule = text("rule", "")?;
    let marks = match body.get("marks") {
        Some(value) if truthy(value) => value
            .as_object()?
            .iter()
            .map(|(id, mark)| Some((id.clone(), mark.as_str()?.to_owned())))
            .collect::<Option<BTreeMap<_, _>>>()?,
        _ => BTreeMap::new(),
    };
    // A panic leaves no state behind the lock.
    let _one = MARKS.lock().unwrap_or_else(PoisonError::into_inner);
    match profession::mark(&ctx.root, ctx, &reference, &rule, &marks)? {
        Marked::Refused(message) => Some(refusal(message)),
        Marked::Saved {
            view,
            rows,
            meanings,
            checked,
            rules,
        } => {
            let number = |n: usize| Canon::Int(n.into());
            crate::server::emit(
                &ctx.root,
                "jobs.profession",
                vec![
                    ("action", Canon::Str("save".into())),
                    ("rows", number(rows)),
                    ("meanings", number(meanings)),
                    ("checked", number(checked)),
                    ("rules", number(rules)),
                ],
            );
            // The report is written, so a value with no JSON form is an error.
            Some(answer(&view).ok_or_else(|| (500, "server error: the mark is saved".to_owned())))
        }
    }
}

/// A `ProfessionError`: Python answers 400 with its text alone.
fn refusal(message: String) -> Answer {
    Err((400, message))
}

fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
        Value::Number(n) => n.as_f64().is_none_or(|f| f != 0.0),
    }
}

/// The view as Python's `_encode` writes it.
fn answer(value: &Canon) -> Option<J> {
    Some(match value {
        Canon::Null => J::Null,
        Canon::Bool(b) => J::Bool(*b),
        Canon::Int(n) => J::Num(n.to_string()),
        Canon::Float(f) if f.is_finite() => J::Num(careerbrew_career::py::float_repr(*f)),
        // Python's `_finite` sends null.
        Canon::Float(_) => J::Null,
        Canon::Str(s) => json::s(s.clone()),
        Canon::List(items) => J::List(items.iter().map(answer).collect::<Option<_>>()?),
        Canon::Map(items) => J::Obj(
            items
                .iter()
                .map(|(key, item)| match key {
                    Canon::Str(key) => Some((key.clone(), answer(item)?)),
                    _ => None,
                })
                .collect::<Option<_>>()?,
        ),
        _ => return None,
    })
}
