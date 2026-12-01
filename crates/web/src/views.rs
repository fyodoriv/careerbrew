//! Native API views: routes whose domain step has merged, answered here
//! instead of by the Python handler.
//!
//! Each view answers exactly like its Python view, or returns None. None
//! means "not this shape": the front then forwards the request to the Python
//! handler, which answers it as before. A view checks every input it reads
//! before it writes anything, so a refusal never leaves a partial write.
//!
//! Served now (rust-02, the settings rows of `crates/purevec`):
//! - `GET /api/config`: `{"settings": config.effective()}`.
//! - `POST /api/config`: `config.set_value(key, value)`, then the same
//!   answer. A validator that calls other modules (`refused: delegated`), a
//!   key or value that is not a JSON string, a stored setting that is not a
//!   plain value, and a value Python would print differently all refuse.
use crate::json::J;
use careerbrew_vault::canon::Canon;
use careerbrew_vault::transfer::Context;
use serde_json::{json, Value};

/// A view's answer: the body, or an API error (status and message).
pub type Answer = Result<J, (u16, String)>;

/// A stored value as response JSON: null, booleans, integers, strings, lists
/// and maps with string keys. Floats and dates return None.
pub fn canon_to_j(value: &Canon) -> Option<J> {
    Some(match value {
        Canon::Null => J::Null,
        Canon::Bool(b) => J::Bool(*b),
        Canon::Int(n) => J::Num(n.to_string()),
        Canon::Str(s) => J::Str(s.clone()),
        Canon::List(items) => J::List(items.iter().map(canon_to_j).collect::<Option<_>>()?),
        Canon::Map(pairs) => J::Obj(
            pairs
                .iter()
                .map(|(k, v)| match k {
                    Canon::Str(k) => Some((k.clone(), canon_to_j(v)?)),
                    _ => None,
                })
                .collect::<Option<_>>()?,
        ),
        _ => return None,
    })
}

/// The stored settings, when they are a map of distinct string keys.
fn stored_settings(ctx: &Context) -> Option<Canon> {
    let data = careerbrew_vault::settings::read_settings(&ctx.store()).ok()?;
    let Canon::Map(items) = &data else {
        return None;
    };
    let mut names: Vec<&str> = Vec::new();
    for (k, _) in items {
        let Canon::Str(k) = k else {
            return None;
        };
        if names.contains(&k.as_str()) {
            return None;
        }
        names.push(k);
    }
    Some(data)
}

/// One answer of the rust-02 `settings` vector set for `op`.
fn settings_op(op: &str, settings: &Canon, key: Option<(&str, &str)>) -> Option<Value> {
    let mut input = json!({"settings": settings.to_json()});
    if let Some((key, raw)) = key {
        input["key"] = json!(key);
        input["raw"] = json!(raw);
    }
    let fixture = json!({"vectors": [{"id": "native", "op": op, "input": input}]});
    let answer = careerbrew_purevec::run("settings", &fixture).ok()?;
    let output = answer["results"][0]["output"].get("ok")?.clone();
    Some(output)
}

/// `{"settings": config.effective()}` for a settings map.
fn effective(settings: &Canon) -> Option<J> {
    let Value::Array(rows) = settings_op("effective", settings, None)? else {
        return None;
    };
    let rows = rows
        .iter()
        .map(|row| canon_to_j(&Canon::from_json(row).ok()?))
        .collect::<Option<Vec<_>>>()?;
    Some(J::Obj(vec![("settings".into(), J::List(rows))]))
}

/// `GET /api/config`.
pub fn config_get(ctx: &Context) -> Option<J> {
    effective(&stored_settings(ctx)?)
}

/// A string Python's `repr` quotes with `'` and no escapes, so
/// `str(KeyError(m)).strip("'\"")` gives `m` back.
fn plain_text(text: &str) -> bool {
    text.chars()
        .all(|c| (' '..='~').contains(&c) && c != '\'' && c != '"' && c != '\\')
}

/// `str(body.get(name, ""))` for a missing or string field; None otherwise.
fn text_field<'a>(body: &'a Value, name: &str) -> Option<&'a str> {
    match body.get(name) {
        None => Some(""),
        Some(Value::String(s)) => Some(s),
        Some(_) => None,
    }
}

enum Plan {
    Raised(&'static str, String),
    Write(Canon),
}

fn set_plan(settings: &Canon, key: &str, raw: &str) -> Option<Plan> {
    let answer = settings_op("set", settings, Some((key, raw)))?;
    if let Some(class) = answer.get("raised").and_then(Value::as_str) {
        let class = match class {
            "KeyError" => "KeyError",
            "ValueError" => "ValueError",
            _ => return None,
        };
        let message = answer.get("message")?.as_str()?.to_owned();
        return Some(Plan::Raised(class, message));
    }
    // `refused: delegated` and any other shape go to Python.
    let written = Canon::from_json(answer.get("written")?).ok()?;
    Some(Plan::Write(written))
}

/// `POST /api/config` with a parsed JSON object body.
pub fn config_post(ctx: &Context, body: &Value) -> Option<Answer> {
    if !body.is_object() {
        return None;
    }
    let key = text_field(body, "key")?;
    let raw = text_field(body, "value")?;
    if !plain_text(key) || !raw.chars().all(|c| (' '..='~').contains(&c)) {
        return None;
    }
    // Python validates before it takes the lock or reads the file.
    match set_plan(&Canon::Map(Vec::new()), key, raw)? {
        Plan::Raised("KeyError", message) => {
            return plain_text(&message).then_some(Err((400, message)));
        }
        Plan::Raised(_, message) => {
            // A ValueError is a bad request: `f"bad request: {exc}"[:300]`.
            let text = format!("bad request: {message}");
            return Some(Err((400, text.chars().take(300).collect())));
        }
        Plan::Write(_) => {}
    }
    // Plan once before the lock, so a refusal writes nothing; then again under it.
    let plan = || -> Option<(Canon, J)> {
        let Plan::Write(written) = set_plan(&stored_settings(ctx)?, key, raw)? else {
            return None;
        };
        let answer = effective(&written)?;
        Some((written, answer))
    };
    plan()?;
    let lock = ctx.root.join(".settings.yaml.lock");
    let answer = careerbrew_vault::lock::with_exact_lock(&lock, || -> Option<J> {
        let (written, answer) = plan()?;
        careerbrew_vault::settings::write_settings(&ctx.store(), &written).ok()?;
        Some(answer)
    })
    .ok()??;
    crate::server::emit(
        &ctx.root,
        "config.set",
        vec![("status", Canon::Str("ok".into()))],
    );
    Some(Ok(answer))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::dumps;

    #[test]
    fn stored_values_become_python_json() {
        let value = Canon::Map(vec![
            (Canon::Str("n".into()), Canon::Int(7.into())),
            (
                Canon::Str("l".into()),
                Canon::List(vec![Canon::Str("a".into()), Canon::Null]),
            ),
        ]);
        assert_eq!(
            dumps(&canon_to_j(&value).unwrap()),
            r#"{"n": 7, "l": ["a", null]}"#
        );
        assert!(canon_to_j(&Canon::Float(0.5)).is_none());
        assert!(canon_to_j(&Canon::Map(vec![(Canon::Int(1.into()), Canon::Null)])).is_none());
    }

    #[test]
    fn effective_rows_follow_the_settings_vectors() {
        let J::Obj(top) = effective(&Canon::Map(Vec::new())).unwrap() else {
            panic!("not an object");
        };
        let J::List(rows) = &top[0].1 else {
            panic!("no rows");
        };
        let J::Obj(first) = &rows[0] else {
            panic!("a row is not an object");
        };
        let keys: Vec<&str> = first.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(keys, ["key", "value", "source", "default", "help"]);
    }

    #[test]
    fn a_non_string_field_refuses() {
        assert_eq!(text_field(&json!({}), "key"), Some(""));
        assert_eq!(text_field(&json!({"key": 5}), "key"), None);
        assert!(!plain_text("it's"));
    }
}
