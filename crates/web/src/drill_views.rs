//! The voice drill routes (#1280): `GET /api/drill` (`server.drill_view`)
//! and `POST /api/drill/voice` (`server._drill_voice`), over the tutor engine
//! and the voice grader the CLI uses.
//!
//! None forwards the request to the Python handler. It comes only before the
//! first write or speech-to-text run, so nothing is recorded or run twice.
//! The body is Python's, byte for byte. Python does not redact these routes,
//! so they do not either.

use crate::json::{self, J};
use crate::tutor_views::cj;
use crate::views::Answer;
use base64::Engine as _;
use careerbrew_vault::canon::Canon;
use careerbrew_vault::transfer::Context;
use careerbrew_voice::voice::{self, Practice as _, TutorPractice};
use careerbrew_voice::Error;
use serde_json::{Map, Value};
use std::panic::{catch_unwind, AssertUnwindSafe};

/// The key order of Python's dicts: `voice.answer`'s proposal, then
/// `voice.confirm` and the row `engine.record` returns.
const PROPOSAL_KEYS: &[&str] = &[
    "transcript",
    "source",
    "item",
    "met",
    "missed",
    "seconds",
    "recorded",
    "feedback",
];
const CONFIRMED_KEYS: &[&str] = &[
    "row",
    "item",
    "topic",
    "round",
    "met",
    "missed",
    "score",
    "rating",
    "seconds",
    "graded_by",
    "at",
    "due",
    "origin",
    "feedback",
];

/// A value as response JSON.
fn out(value: &Value) -> J {
    match value {
        Value::Null => J::Null,
        Value::Bool(flag) => J::Bool(*flag),
        Value::Number(number) => J::Num(number.to_string()),
        Value::String(text) => J::Str(text.clone()),
        Value::Array(items) => J::List(items.iter().map(out).collect()),
        Value::Object(map) => J::Obj(
            map.iter()
                .map(|(key, value)| (key.clone(), out(value)))
                .collect(),
        ),
    }
}

/// Whether a value holds a map: `Value` sorts its keys, so such a value is
/// written from the item's file, in its order.
fn holds_map(value: &Value) -> bool {
    match value {
        Value::Object(_) => true,
        Value::Array(items) => items.iter().any(holds_map),
        _ => false,
    }
}

/// The item with the file's keys first, then the two Python adds.
fn ordered(item: &Value, row: &[(Canon, Canon)]) -> Option<J> {
    let mut keys: Vec<&str> = row
        .iter()
        .filter_map(|(key, _)| match key {
            Canon::Str(key) => Some(key.as_str()),
            _ => None,
        })
        .collect();
    keys.extend(["origin", "mode"]);
    let mut shown = json::keys_first(out(item), &keys);
    let J::Obj(pairs) = &mut shown else {
        return Some(shown);
    };
    for (key, value) in pairs {
        if !item.get(&*key).is_some_and(holds_map) {
            continue;
        }
        let (_, written) = row
            .iter()
            .find(|(name, _)| matches!(name, Canon::Str(name) if name == key))?;
        *value = cj(written)?;
    }
    Some(shown)
}

/// The tutor's data root must be the one this server serves.
fn practice(ctx: &Context) -> Option<TutorPractice> {
    (careerbrew_voice::data_root().ok()? == ctx.root).then_some(())?;
    careerbrew_tutor::pin_event_version(careerbrew_vault::events::project_version());
    TutorPractice::open().ok()
}

/// `GET /api/drill`.
pub fn read(ctx: &Context) -> Option<Answer> {
    catch_unwind(AssertUnwindSafe(|| view(ctx)))
        .ok()
        .flatten()
        .map(Ok)
}

fn view(ctx: &Context) -> Option<J> {
    let practice = practice(ctx)?;
    let values = crate::views::effective_values(ctx)?;
    let level = values
        .iter()
        .find(|(key, _)| key == "target_level")?
        .1
        .as_str()?;
    let (item, criteria) = match practice.next_drill(level).ok()? {
        Some(found) => found,
        None => (Value::Null, Vec::new()),
    };
    let stt = match voice::stt_command() {
        Ok(command) => !command.is_empty(),
        Err(error) if error.class == "VoiceError" => false,
        Err(_) => return None,
    };
    let row = match item.get("id") {
        Some(Value::String(id)) => practice.item_row(id).ok()?,
        Some(id) => practice.item_row(&id.to_string()).ok()?,
        None => Vec::new(),
    };
    Some(json::obj(vec![
        ("item", ordered(&item, &row)?),
        ("criteria", out(&Value::Array(criteria))),
        ("stt", J::Bool(stt)),
    ]))
}

/// `POST /api/drill/voice`.
pub fn voice(ctx: &Context, body: &Value) -> Option<Answer> {
    catch_unwind(AssertUnwindSafe(|| act(ctx, body.as_object()?)))
        .ok()
        .flatten()
}

/// `str(body.get(key, ""))` for a text or absent value.
fn text<'a>(body: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    match body.get(key) {
        None => Some(""),
        Some(value) => value.as_str(),
    }
}

/// An item id whose Python `KeyError` text needs no escapes.
fn plain_id(item: &str) -> bool {
    item.chars()
        .all(|c| c.is_ascii_alphanumeric() || " _.-".contains(c))
}

/// `server.BAD_INPUT` and its subclasses, as the answer path raises them.
const BAD_INPUT: &[&str] = &[
    "ValueError",
    "UnicodeDecodeError",
    "TypeError",
    "AttributeError",
    "OverflowError",
    "RecursionError",
];

/// Run a call that may write or start the speech engine: it always answers,
/// so the request is never forwarded after it. `confirmed` picks the confirm
/// path, where Python answers a ValueError with its bare message.
fn finish(terms: &[String], run: impl FnOnce() -> Result<Value, Error>, confirmed: bool) -> Answer {
    let error = match catch_unwind(AssertUnwindSafe(run)) {
        Ok(Ok(value)) => {
            let order = if confirmed {
                CONFIRMED_KEYS
            } else {
                PROPOSAL_KEYS
            };
            return Ok(json::keys_first(out(&value), order));
        }
        Ok(Err(error)) => error,
        Err(_) => return Err((500, "server error: the drill did not finish".to_owned())),
    };
    let message = error.message;
    // `f"{prefix}: {exc}"[:300]` of `do_POST`.
    let worded = |prefix: &str| -> String {
        careerbrew_policy::outputs::cut(&format!("{prefix}: {message}"), 300, terms)
    };
    let class = error.class.as_str();
    Err(match class {
        "VoiceError" => (400, message),
        "KeyError" => (404, message.trim_matches(['\'', '"']).to_owned()),
        "ValueError" | "UnicodeDecodeError" if confirmed => (400, message),
        _ if BAD_INPUT.contains(&class) => (400, worded("bad request")),
        _ => (500, worded("server error")),
    })
}

/// `seconds` of a confirmed attempt: None forwards, Err is Python's refusal.
fn seconds(value: Option<&Value>) -> Option<Result<Option<i64>, ()>> {
    match value {
        None | Some(Value::Null) => Some(Ok(None)),
        Some(Value::Number(number)) => match number.as_i64() {
            Some(n) if n >= 0 => Some(Ok(Some(n))),
            Some(_) => Some(Err(())),
            // A float is refused; a whole number too large for i64 is Python's.
            None if number.to_string().contains(['.', 'e', 'E']) => Some(Err(())),
            None => None,
        },
        Some(_) => Some(Err(())),
    }
}

const NOT_BASE64: &str = "Only base64 data is allowed";

/// True when Python's strict decoder stops at a character outside base64:
/// plain ASCII, and no `=` before that character.
fn foreign_character(audio: &str) -> bool {
    let inside = |c: char| c.is_ascii_alphanumeric() || matches!(c, '+' | '/');
    audio.is_ascii()
        && audio
            .chars()
            .find(|c| !inside(*c))
            .is_some_and(|c| c != '=')
}

fn act(ctx: &Context, body: &Map<String, Value>) -> Option<Answer> {
    let item = text(body, "item")?;
    let terms = match careerbrew_setup::redaction::terms_for_print(&ctx.root) {
        Ok(terms) => terms,
        Err(reason) => return Some(Err((500, reason))),
    };
    let practice = practice(ctx)?;
    // Unreadable decks or rubrics are Python's to report, before any write.
    let known = practice.items().ok()?.contains_key(item);
    practice.rubrics().ok()?;
    if !known && !plain_id(item) {
        return None;
    }
    if body.get("confirm") == Some(&Value::Bool(true)) {
        let met = body.get("met").and_then(|met| {
            met.as_array()?
                .iter()
                .map(|id| id.as_str().map(str::to_owned))
                .collect::<Option<Vec<_>>>()
        });
        let Some(met) = met else {
            return Some(Err((400, "met must be a list of criterion ids".to_owned())));
        };
        let Ok(seconds) = seconds(body.get("seconds"))? else {
            return Some(Err((400, "seconds must be a whole number".to_owned())));
        };
        let source = text(body, "source")?;
        return Some(finish(
            &terms,
            || voice::confirm(&practice, item, &met, source, seconds),
            true,
        ));
    }
    let audio = body
        .get("audio")
        .and_then(Value::as_str)
        .filter(|audio| !audio.is_empty());
    if let Some(audio) = audio {
        let extension = match text(body, "mime")?.split(';').next()? {
            "audio/wav" => ".wav",
            "audio/ogg" => ".ogg",
            "audio/mp4" => ".m4a",
            _ => ".webm",
        };
        let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(audio) else {
            // Python words its other base64 refusals.
            return foreign_character(audio).then(|| Err((400, NOT_BASE64.to_owned())));
        };
        let folder = tempfile::Builder::new()
            .prefix("careerbrew-voice-")
            .tempdir()
            .ok()?;
        let file = folder.path().join(format!("answer{extension}"));
        std::fs::write(&file, bytes).ok()?;
        return Some(finish(
            &terms,
            || voice::answer(&practice, item, None, Some(&file), None),
            false,
        ));
    }
    let typed = match body.get("text") {
        None | Some(Value::Null) => "",
        Some(value) => value.as_str()?,
    };
    Some(finish(
        &terms,
        || voice::answer(&practice, item, Some(typed), None, None),
        false,
    ))
}

#[cfg(test)]
mod tests {
    use super::{holds_map, json, ordered, Canon};
    use serde_json::json;

    #[test]
    fn a_nested_map_keeps_the_order_of_its_file() {
        assert!(!holds_map(&json!(["b"])));
        assert!(holds_map(&json!([[{"url": "x"}]])));
        let text = |value: &str| Canon::Str(value.to_owned());
        let source = Canon::Map(vec![(text("z"), text("1")), (text("a"), text("2"))]);
        let row = [(text("id"), text("a")), (text("source"), source)];
        let item = json!({"id": "a", "source": {"a": "2", "z": "1"}, "mode": "learn"});
        let shown = ordered(&item, &row).map(|shown| json::dumps(&shown));
        let want = r#"{"id": "a", "source": {"z": "1", "a": "2"}, "mode": "learn"}"#;
        assert_eq!(shown.as_deref(), Some(want));
    }
}
