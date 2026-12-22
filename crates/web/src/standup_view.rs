//! `GET /api/standup` (#1280, `server.standup_view`): the report of
//! `careerbrew work standup` and the feed health. It reads only, so None
//! forwards the request to the Python handler.
//!
//! Every text passes `privacy.redact` for the profile, home and plugin terms.
//! Python's view does not, so the two differ only when an answer holds one.

use crate::json::J;
use crate::views::Answer;
use careerbrew_vault::transfer::Context;
use serde_json::Value;

/// A value as response JSON, its text redacted. `ids` tell copies apart.
fn out(value: &Value, terms: &[String]) -> J {
    match value {
        Value::Null => J::Null,
        Value::Bool(flag) => J::Bool(*flag),
        Value::Number(number) => J::Num(number.to_string()),
        Value::String(text) => J::Str(careerbrew_policy::outputs::redact(text, terms)),
        Value::Array(items) => J::List(items.iter().map(|item| out(item, terms)).collect()),
        Value::Object(map) => J::Obj(
            map.iter()
                .map(|(key, value)| {
                    let terms = if key == "ids" { &[] } else { terms };
                    (key.clone(), out(value, terms))
                })
                .collect(),
        ),
    }
}

pub fn read(ctx: &Context) -> Option<Answer> {
    let plugins = careerbrew_setup::redaction::installed()?;
    let terms = careerbrew_setup::redaction::sensitive_terms(&ctx.root, &plugins)?;
    let view = careerbrew_day::standup::view(&ctx.root)?;
    let J::Obj(mut fields) = out(&view, &terms) else {
        return None;
    };
    fields.push(("feed_health".into(), crate::views::feed_health_get(ctx)?));
    Some(Ok(J::Obj(fields)))
}
