//! Native data-changing API routes (rust-28i): `server.post` for the
//! controls whose domain step has merged.
//!
//! Each route answers exactly like its branch of Python's `server.post`, or
//! returns None. None means "not this shape": the front then forwards the
//! request to the Python handler, which answers it as before. Every input a
//! route reads is checked, and every file it writes is built, before the
//! first write, so a forwarded request never follows a partial native write.
//!
//! Served now:
//! - `POST /api/timing`: `time_saved.record_web` and its `web.timing` row.
//! - `POST /api/tasks`: `priorities.add` for a title, whole-number impact
//!   and urgency, hours, string competencies and a `YYYY-MM-DD` due date.
//! - `POST /api/tasks/<id>/done`: `priorities.done` and its
//!   `metrics.jsonl` row, the "already done" and "unknown task" refusals.
//!   Once the task file is written, a failed row answers 500 and never
//!   forwards (`save_done`).
//! - `POST /api/approvals/<id>/decide`: `approvals.decide` through the
//!   shared receipt IO (`careerbrew_vault::receipts`).
//! - `POST /api/teach/draft`: `teacher.save_draft`.
//! - `POST /api/teach/feedback`: `teacher.feedback`.
//! - `POST /api/pm/draft`: `daylog.save_pm_draft`, when no project is ranked,
//!   no plugin is installed and every PR and ticket in the text is a link.
//!   Anything else is Python's, which also words the refusal.
//! - `POST /api/pm/send`: `daylog.send_pm`, in `pm_send.rs`.
//!
//! Rare shapes (rust-29m): a text number, a bool or a float where Python
//! calls `int()` or `float()`, and the `ValueError` or `TypeError` text it
//! answers when that fails; `str()` of an int, bool or null text field.
//!
//! A task file goes through PyYAML's own emitter (`pyyaml.rs`, shared with
//! the native CLI) and must read back to the same text first, so the native
//! write is the text Python would write.

use crate::json::{self, J};
use crate::views::Answer;
use careerbrew_policy::vectors::Out;
use careerbrew_vault::canon::Canon;
use careerbrew_vault::receipts::{ReceiptError, Receipts, Runtime};
use careerbrew_vault::store::Store;
use careerbrew_vault::transfer::Context;
use chrono::{DateTime, FixedOffset, TimeZone, Utc};
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};

#[allow(dead_code)]
#[path = "../../cbcli/src/pyyaml.rs"]
pub(crate) mod pyyaml;

type Body = Map<String, Value>;
type Pairs = Vec<(Canon, Canon)>;

/// `_act_route(path) in telemetry.WEB_ACTS`: only a known control leaves a
/// `web.act` row.
pub fn web_act(route: &str) -> bool {
    careerbrew_reports::allowlists::WEB_ACTS.contains(&route)
}

/// A route Python keeps out of its cache clear (`server.KEEPS_CACHE`).
pub fn keeps_cache(path: &str) -> bool {
    path == "/api/timing"
}

/// `server.post(path, body)` for a served route and shape; None forwards.
pub fn post(ctx: &Context, path: &str, body: &Value) -> Option<Answer> {
    let body = body.as_object()?;
    let parts = path.split('/').collect::<Vec<_>>();
    match parts.as_slice() {
        ["", "api", "timing"] => timing(ctx, body),
        ["", "api", "tasks"] => task_add(ctx, body),
        ["", "api", "tasks", id, "done"] => task_done(ctx, id, body),
        ["", "api", "approvals", id, "decide"] => approval_decide(ctx, &unquote(id)?, body),
        ["", "api", "teach", "draft"] => teach_draft(ctx, body),
        ["", "api", "teach", "feedback"] => teach_feedback(ctx, body),
        ["", "api", "pm", "draft"] => pm_draft(ctx, body),
        ["", "api", "pm", "send"] => crate::pm_send::post(ctx, body),
        _ => None,
    }
}

// ---------- shared helpers ----------

fn text(s: &str) -> Canon {
    Canon::Str(s.to_owned())
}

/// `str(body.get(name, ""))` for a missing field, a string, an integer, a
/// bool or null; None otherwise (a float's `repr`, a list, an object).
pub(crate) fn text_field(body: &Body, name: &str) -> Option<String> {
    Some(match body.get(name) {
        None => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) => "None".into(),
        Some(Value::Bool(b)) => if *b { "True" } else { "False" }.into(),
        // From the value, not the sent text: `json.loads` reads `-0` as 0.
        Some(Value::Number(n)) => match (n.as_i64(), n.as_u64()) {
            (Some(i), _) => i.to_string(),
            (None, Some(u)) => u.to_string(),
            (None, None) => return None,
        },
        Some(_) => return None,
    })
}

/// `repr(s)` for printable ASCII with no quote or backslash; None else.
pub(crate) fn plain_repr(s: &str) -> Option<String> {
    s.chars()
        .all(|c| (' '..='~').contains(&c) && c != '\'' && c != '\\')
        .then(|| format!("'{s}'"))
}

/// `repr(f)` for a Python float.
fn float_repr(f: f64) -> Option<String> {
    Some(match f {
        f if f.is_nan() => "nan".into(),
        f if f.is_infinite() => if f > 0.0 { "inf" } else { "-inf" }.into(),
        f => careerbrew_vault::json_yaml::json_compact_python(&Canon::Float(f)).ok()?,
    })
}

/// A JSON number serde read as a float though its text may be a Python
/// int (past u64): Python's answer could differ, so such a value forwards.
fn big(n: &serde_json::Number) -> bool {
    !n.is_i64() && !n.is_u64() && n.as_f64().is_none_or(|f| f.abs() >= 9.2e18)
}

fn type_name(value: &Value) -> &'static str {
    match value {
        Value::Null => "NoneType",
        Value::Array(_) => "list",
        Value::Object(_) => "dict",
        Value::Bool(_) => "bool",
        Value::Number(_) => "float",
        Value::String(_) => "str",
    }
}

/// Python's `int(value)`: Ok, Err(Some(message)) for its `ValueError` or
/// `TypeError`, Err(None) to forward.
pub(crate) fn py_int(value: &Value) -> Result<i64, Option<String>> {
    match value {
        Value::Bool(b) => Ok(i64::from(*b)),
        Value::Number(n) if big(n) => Err(None),
        Value::Number(n) => n
            .as_i64()
            .or_else(|| n.as_f64().map(|f| f.trunc() as i64))
            .ok_or(None),
        Value::String(s) if crate::actions_run::undecided(s) => Err(None),
        Value::String(s) if crate::actions_run::int_text(s) => s.parse().map_err(|_| None),
        Value::String(s) => Err(Some(format!(
            "invalid literal for int() with base 10: {}",
            plain_repr(s).ok_or(None)?
        ))),
        other => Err(Some(format!(
            "int() argument must be a string, a bytes-like object or a real number, not '{}'",
            type_name(other)
        ))),
    }
}

/// Python's `float(value)`, as `py_int`.
fn py_float(value: &Value) -> Result<f64, Option<String>> {
    match value {
        Value::Bool(b) => Ok(f64::from(u8::from(*b))),
        Value::Number(n) if big(n) => Err(None),
        Value::Number(n) => n.as_f64().ok_or(None),
        Value::String(s) if crate::actions_run::undecided(s) => Err(None),
        Value::String(s) if crate::actions_run::float_text(s) => s.parse().map_err(|_| None),
        Value::String(s) => Err(Some(format!(
            "could not convert string to float: {}",
            plain_repr(s).ok_or(None)?
        ))),
        other => Err(Some(format!(
            "float() argument must be a string or a real number, not '{}'",
            type_name(other)
        ))),
    }
}

/// `repr(value)` of a JSON value Python read; None for a list or object.
fn value_repr(value: &Value) -> Option<String> {
    match value {
        Value::Null => Some("None".into()),
        Value::Bool(b) => Some(if *b { "True" } else { "False" }.into()),
        Value::Number(n) if big(n) => None,
        Value::Number(n) if n.is_i64() || n.is_u64() => Some(n.to_string()),
        Value::Number(n) => float_repr(n.as_f64()?),
        Value::String(s) => plain_repr(s),
        _ => None,
    }
}

/// A conversion's refusal as the handler's 400, or a forward.
pub(crate) fn refusal(error: Option<String>) -> Option<Answer> {
    error.map(|message| bad_request(&message))
}

/// `priorities.hours(h)`'s range check on a float.
fn in_range(h: f64) -> bool {
    h.is_finite() && (0.05..=MAX_HOURS).contains(&h)
}

/// `f"bad request: {exc}"[:300]`: a `ValueError` the handler turns into 400.
pub(crate) fn bad_request(message: &str) -> Answer {
    Err((
        400,
        format!("bad request: {message}")
            .chars()
            .take(300)
            .collect(),
    ))
}

/// `str(KeyError(m)).strip("'\"")` for a message Python's `repr` quotes
/// with no escapes, so the stripped text is `m` itself.
fn key_error(message: String) -> Option<Answer> {
    message
        .chars()
        .all(|c| (' '..='~').contains(&c) && c != '\'' && c != '"' && c != '\\')
        .then_some(Err((404, message)))
}

/// `urllib.parse.unquote` for an ASCII path part whose escapes decode to
/// UTF-8; None for anything else (Python would put U+FFFD in it).
pub fn unquote(part: &str) -> Option<String> {
    if !part.is_ascii() {
        return None;
    }
    let bytes = part.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| char::from(b).to_digit(16);
        if bytes[i] == b'%' {
            if let (Some(hi), Some(lo)) = (
                bytes.get(i + 1).copied().and_then(hex),
                bytes.get(i + 2).copied().and_then(hex),
            ) {
                out.push((hi * 16 + lo) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).ok()
}

/// `calendar.now()`: a pinned clock keeps its own offset; a naive pin and
/// the wall clock take the settings zone.
fn now_local(root: &Path) -> Option<DateTime<FixedOffset>> {
    let zone = careerbrew_memory::memory_sync::local_zone(root);
    let Ok(value) = std::env::var("CAREERBREW_NOW") else {
        return Some(Utc::now().with_timezone(&zone).fixed_offset());
    };
    if let Ok(at) = DateTime::parse_from_rfc3339(&value) {
        return Some(at);
    }
    let naive = chrono::NaiveDateTime::parse_from_str(&value, "%Y-%m-%dT%H:%M:%S%.f")
        .or_else(|_| chrono::NaiveDateTime::parse_from_str(&value, "%Y-%m-%dT%H:%M"))
        .ok()?;
    zone.from_local_datetime(&naive)
        .earliest()
        .map(|at| at.fixed_offset())
}

/// `dt.isoformat(timespec="seconds")` for an aware time.
fn iso_seconds(at: DateTime<FixedOffset>) -> String {
    at.format("%Y-%m-%dT%H:%M:%S%:z").to_string()
}

/// `calendar.now_utc().isoformat(timespec="seconds")`.
fn now_utc_iso(root: &Path) -> Option<String> {
    Some(iso_seconds(
        now_local(root)?.with_timezone(&Utc).fixed_offset(),
    ))
}

/// A stored value as response JSON in its stored key order. A float is
/// Python's `repr` (a non-finite one is `null`, as `server._finite` sends);
/// a date, a datetime or a non-string key returns None.
pub fn canon_j(value: &Canon) -> Option<J> {
    Some(match value {
        Canon::Null => J::Null,
        Canon::Bool(b) => J::Bool(*b),
        Canon::Int(n) => J::Num(n.to_string()),
        Canon::Float(f) if !f.is_finite() => J::Null,
        Canon::Float(f) => {
            J::Num(careerbrew_vault::json_yaml::json_compact_python(&Canon::Float(*f)).ok()?)
        }
        Canon::Str(s) => J::Str(s.clone()),
        Canon::List(items) => J::List(items.iter().map(canon_j).collect::<Option<_>>()?),
        Canon::Map(pairs) => J::Obj(
            pairs
                .iter()
                .map(|(k, v)| match k {
                    Canon::Str(k) => Some((k.clone(), canon_j(v)?)),
                    _ => None,
                })
                .collect::<Option<_>>()?,
        ),
        Canon::Date(_) | Canon::DateTime(_) => return None,
    })
}

/// A receipt value as response JSON, in its stored order.
fn out_j(value: &Out) -> J {
    match value {
        Out::Null => J::Null,
        Out::Bool(b) => J::Bool(*b),
        Out::Int(n) => J::Int(*n),
        Out::Num(n) => J::Num(n.clone()),
        Out::Str(s) => J::Str(s.clone()),
        Out::List(items) => J::List(items.iter().map(out_j).collect()),
        Out::Dict(pairs) => J::Obj(pairs.iter().map(|(k, v)| (k.clone(), out_j(v))).collect()),
    }
}

fn get<'a>(pairs: &'a [(Canon, Canon)], key: &str) -> Option<&'a Canon> {
    pairs
        .iter()
        .find(|(k, _)| matches!(k, Canon::Str(k) if k == key))
        .map(|(_, v)| v)
}

/// `d[key] = value`: in place when the key is there, else at the end.
fn set(pairs: &mut Pairs, key: &str, value: Canon) {
    match pairs
        .iter_mut()
        .find(|(k, _)| matches!(k, Canon::Str(k) if k == key))
    {
        Some(slot) => slot.1 = value,
        None => pairs.push((text(key), value)),
    }
}

/// Every key a string and none twice (a Python dict could not hold it).
fn keys_unique(pairs: &[(Canon, Canon)]) -> bool {
    let mut seen = Vec::new();
    for (k, _) in pairs {
        let Canon::Str(k) = k else {
            return false;
        };
        if seen.contains(&k) {
            return false;
        }
        seen.push(k);
    }
    true
}

/// `paths.sub(...)`: the file's folder exists before Python opens it.
fn sub(root: &Path, rel: &str) -> Option<PathBuf> {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent()?).ok()?;
    Some(path)
}

fn emit(root: &Path, event: &str, fields: Vec<(&str, Canon)>) {
    crate::server::emit(root, event, fields);
}

// ---------- /api/timing ----------

fn timing(ctx: &Context, body: &Body) -> Option<Answer> {
    let field = |name: &str| body.get(name).cloned().unwrap_or(Value::Null);
    let (saves, step, seconds) = (field("saves"), field("step"), field("seconds"));
    if let Err(message) = careerbrew_reports::time_saved::record_web(&saves, &step, &seconds) {
        return Some(Err((400, message)));
    }
    let value = seconds.as_f64()?;
    emit(
        &ctx.root,
        "web.timing",
        vec![
            ("saves", text(saves.as_str()?)),
            ("step", text(step.as_str()?)),
            (
                "seconds",
                Canon::Float(careerbrew_reports::py_round(value, 1)),
            ),
        ],
    );
    Some(Ok(json::obj(vec![("logged", J::Bool(true))])))
}

// ---------- /api/pm/draft ----------

/// `daylog.save_pm_draft`: keep the owner's PM update for one day (an empty
/// text drops it), then learn from the edit. Every check comes before the
/// first write.
fn pm_draft(ctx: &Context, body: &Body) -> Option<Answer> {
    let day = text_field(body, "day")?;
    let note = text_field(body, "text")?;
    // Python reads more date forms, and `str.strip` more spaces.
    if !iso_date(&day) || note.chars().any(|c| ('\u{1c}'..='\u{1f}').contains(&c)) {
        return None;
    }
    // A ranked project (or a plugin's) changes which words are ticket keys.
    if ctx.root.join("plugins.lock.json").exists() {
        return None;
    }
    let settings = crate::views::effective_values(ctx)?;
    let (_, ranked) = settings.iter().find(|(key, _)| key == "project_priority")?;
    if ranked.as_array().is_none_or(|rows| !rows.is_empty()) {
        return None;
    }
    if !reads_like_python(&note) || careerbrew_day::pm_checks::unlinked_refs(&note) > 0 {
        return None;
    }
    // The lesson reads these files: a shape it cannot read is Python's.
    careerbrew_day::pm_learn::rules(&ctx.root, None).ok()?;
    let path = sub(&ctx.root, &format!("day/pm-{day}.md"))?;
    let edited = !note.trim().is_empty();
    if edited {
        ctx.store().write_text(&path, &note).ok()?;
    } else if path.exists() {
        careerbrew_vault::write_mark::mark();
        std::fs::remove_file(&path).ok()?;
    }
    // The lesson is extra: a failure here never fails the save (issue #185).
    if careerbrew_day::pm_learn::record(&ctx.root, &day, &note, "web").is_err() {
        emit(
            &ctx.root,
            "day.pm.learned",
            vec![("status", text("error")), ("error", text("OSError"))],
        );
    }
    emit(
        &ctx.root,
        "day.pm.draft",
        vec![("status", text("ok")), ("edited", Canon::Bool(edited))],
    );
    Some(Ok(json::obj(vec![
        ("saved", J::Bool(true)),
        ("edited", J::Bool(edited)),
    ])))
}

/// False when Python's reference check can see a line or a number that
/// `unlinked_refs` cannot: `splitlines` breaks at more characters than
/// `lines`, and `\d` matches digits outside ASCII.
pub(crate) fn reads_like_python(text: &str) -> bool {
    let line_break = |c| matches!(c, '\u{b}' | '\u{c}' | '\u{85}' | '\u{2028}' | '\u{2029}');
    !text.contains(line_break)
        && !text.replace("\r\n", "").contains('\r')
        && !text
            .split('#')
            .skip(1)
            .any(|rest| rest.starts_with(|c: char| !c.is_ascii() && c.is_numeric()))
}

// ---------- /api/tasks ----------

const TASKS: &str = "work/tasks.yaml";
const MAX_HOURS: f64 = 200.0;
const MAX_RATIO: f64 = 10.0;

/// A `YYYY-MM-DD` text `date.fromisoformat` reads as the same date.
fn iso_date(value: &str) -> bool {
    let b = value.as_bytes();
    b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b.iter()
            .enumerate()
            .all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
        && &value[..4] != "0000"
        && chrono::NaiveDate::parse_from_str(value, "%Y-%m-%d").is_ok()
}

/// A text Python 3.12's `date.fromisoformat` surely refuses: ASCII with no
/// `W` (no ISO week form), and either a length no form has or the
/// `YYYY-MM-DD` shape with a date that does not exist.
fn bad_date(value: &str) -> bool {
    let b = value.as_bytes();
    // Only an upper-case `W` starts the week form.
    if !value.is_ascii() || value.contains('W') {
        return false;
    }
    if ![7, 8, 10].contains(&b.len()) {
        return true;
    }
    b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b.iter()
            .enumerate()
            .all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
        && !iso_date(value)
}

/// `priorities.load()` for a task file PyYAML wrote: each task a map with
/// an `id` and no legacy `link`. Any other shape returns None, and so does
/// text PyYAML would not write back the same way.
pub(crate) fn task_list(store: &Store, path: &Path) -> Option<Vec<Pairs>> {
    read_tasks(store, path, false).ok()
}

const TASKS_UNAVAILABLE: (u16, &str) = (
    409,
    "the task list is unavailable; check the saved tasks before you retry",
);

fn read_tasks(store: &Store, path: &Path, edit: bool) -> Result<Vec<Pairs>, (u16, String)> {
    let unavailable = || (TASKS_UNAVAILABLE.0, TASKS_UNAVAILABLE.1.to_owned());
    match std::fs::symlink_metadata(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(_) => return Err(unavailable()),
        Ok(meta) if !meta.is_file() => return Err(unavailable()),
        Ok(_) => {}
    }
    let raw = store
        .read_text(path, None, true)
        .ok()
        .flatten()
        .ok_or_else(unavailable)?;
    let value = careerbrew_vault::json_yaml::yaml_read(&raw).map_err(|_| unavailable())?;
    if !edit && pyyaml::safe_dump(&value).as_deref() != Some(raw.as_str()) {
        return Err(unavailable());
    }
    let Canon::Map(top) = value else {
        return if edit && !truthy(&value) {
            Ok(Vec::new())
        } else {
            Err(unavailable())
        };
    };
    if !keys_unique(&top) {
        return Err(unavailable());
    }
    let rows = match get(&top, "tasks") {
        None => return Ok(Vec::new()),
        Some(Canon::List(rows)) => rows,
        Some(_) => return Err(unavailable()),
    };
    rows.iter()
        .map(|row| {
            let Canon::Map(task) = row else {
                return Err(unavailable());
            };
            if !keys_unique(task) || get(task, "id").is_none() {
                return Err(unavailable());
            }
            let mut task = task.clone();
            if let Some(index) = task.iter().position(|(key, _)| *key == text("link")) {
                if !edit {
                    return Err(unavailable());
                }
                let old = task.remove(index).1;
                let old =
                    careerbrew_day::inbox::py_str(Some(&old).filter(|value| truthy(value)), "")
                        .map_err(|_| unavailable())?;
                let old = old
                    .split(careerbrew_policy::text::is_space)
                    .filter(|word| !word.is_empty())
                    .collect::<Vec<_>>()
                    .join(" ");
                let links = match get(&task, "links") {
                    Some(Canon::List(links)) => links.as_slice(),
                    Some(value) if truthy(value) => return Err(unavailable()),
                    _ => &[],
                };
                let linked = links.iter().any(|link| match link {
                    Canon::Map(pairs) => get(pairs, "url") == Some(&text(&old)),
                    other => other == &text(&old),
                });
                if !old.is_empty() && !linked {
                    let url = old.chars().take(300).collect::<String>();
                    let legacy =
                        Canon::Map(vec![(text("label"), text("")), (text("url"), text(&url))]);
                    let links = std::iter::once(legacy)
                        .chain(links.iter().cloned())
                        .collect();
                    set(&mut task, "links", Canon::List(links));
                }
            }
            Ok(task)
        })
        .collect()
}

/// `priorities.save(tasks)`: the text `store.write_yaml` writes.
fn tasks_text(tasks: &[Pairs]) -> Option<String> {
    pyyaml::safe_dump(&Canon::Map(vec![(
        text("tasks"),
        Canon::List(tasks.iter().cloned().map(Canon::Map).collect()),
    )]))
}

fn task_add(ctx: &Context, body: &Body) -> Option<Answer> {
    // Python reads the fields in this order; the first failure answers.
    let title = match body.get("title") {
        None => return Some(bad_request("'title'")),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Bool(b)) => if *b { "True" } else { "False" }.into(),
        Some(Value::Number(n)) if n.is_i64() || n.is_u64() => n.to_string(),
        Some(_) => return None,
    };
    let title = title.chars().take(200).collect::<String>();
    let int_of = |name: &str| match body.get(name) {
        None => Ok(3),
        Some(value) => py_int(value),
    };
    let impact = match int_of("impact") {
        Ok(n) => n,
        Err(error) => return refusal(error),
    };
    let urgency = match int_of("urgency") {
        Ok(n) => n,
        Err(error) => return refusal(error),
    };
    let hours = match body.get("hours").map_or(Ok(1.0), py_float) {
        Ok(h) => h,
        Err(error) => return refusal(error),
    };
    let competencies = match body.get("competencies") {
        None => Vec::new(),
        Some(Value::Array(items)) => items
            .iter()
            .map(|c| match c {
                Value::String(s) => Some(text(s)),
                Value::Number(n) if n.is_i64() || n.is_u64() => Some(text(&n.to_string())),
                _ => None,
            })
            .collect::<Option<Vec<_>>>()?
            .into_iter()
            .take(10)
            .collect(),
        // Iterating a text gives its characters.
        Some(Value::String(s)) => s.chars().take(10).map(|c| text(&c.to_string())).collect(),
        Some(_) => return None,
    };
    let due = match body.get("due") {
        None | Some(Value::Null) => Canon::Null,
        Some(Value::String(s)) if s.is_empty() || iso_date(s) => text(s),
        Some(Value::String(s)) if bad_date(s) => {
            return Some(bad_request(&format!(
                "due must be a date like 2026-10-21, not {}",
                plain_repr(s)?
            )))
        }
        Some(_) => return None,
    };
    if !in_range(hours) {
        return Some(bad_request(&format!(
            "hours must be a number from 0.05 to 200, not {}",
            float_repr(hours)?
        )));
    }
    let store = ctx.store();
    let path = sub(&ctx.root, TASKS)?;
    let Ok(_lock) = careerbrew_projects::priorities::lock_tasks(&ctx.root) else {
        return Some(Err((TASKS_UNAVAILABLE.0, TASKS_UNAVAILABLE.1.into())));
    };
    let mut tasks = match read_tasks(&store, &path, true) {
        Ok(tasks) => tasks,
        Err(error) => return Some(Err(error)),
    };
    let id = careerbrew_projects::priorities::next_id(tasks.iter().filter_map(|task| {
        match get(task, "id") {
            Some(Canon::Str(id)) => Some(id.as_str()),
            _ => None,
        }
    }))?;
    let task: Pairs = vec![
        (text("id"), text(&id)),
        (text("title"), Canon::Str(title)),
        (text("impact"), Canon::Int(impact.into())),
        (text("urgency"), Canon::Int(urgency.into())),
        (text("estimate_h"), Canon::Float(hours)),
        (text("competencies"), Canon::List(competencies)),
        (text("due"), due),
        (text("status"), text("open")),
        (text("source"), text("user")),
        (
            text("added_at"),
            Canon::Str(iso_seconds(now_local(&ctx.root)?)),
        ),
        (text("why"), text("")),
        (text("links"), Canon::List(Vec::new())),
    ];
    let answer = canon_j(&Canon::Map(task.clone()))?;
    tasks.push(task);
    let written = tasks_text(&tasks)?;
    store.write_text(&path, &written).ok()?;
    emit(
        &ctx.root,
        "work.task",
        vec![
            ("status", text("open")),
            ("source_kind", text("user")),
            ("links", Canon::Int(0.into())),
            ("web_links", Canon::Int(0.into())),
            ("story", text("us-70")),
        ],
    );
    Some(Ok(json::obj(vec![("task", answer)])))
}

/// `priorities.estimate(t)`: a bad or missing estimate plans as one hour.
/// A text estimate (Python's `float` parses it) returns None.
fn estimate(task: &[(Canon, Canon)]) -> Option<f64> {
    let h = match get(task, "estimate_h") {
        None => 1.0,
        Some(Canon::Int(n)) => n.to_string().parse::<f64>().ok()?,
        Some(Canon::Float(f)) => *f,
        Some(Canon::Bool(b)) => f64::from(u8::from(*b)),
        Some(Canon::Str(_)) => return None,
        Some(_) => return Some(1.0),
    };
    Some(if h.is_finite() && h > 0.0 && h <= MAX_HOURS {
        h
    } else {
        1.0
    })
}

/// `str(t.get("source") or "user")` for a text or missing source.
fn source_of(task: &[(Canon, Canon)]) -> Option<String> {
    Some(match get(task, "source") {
        None | Some(Canon::Null) | Some(Canon::Bool(false)) => "user".into(),
        Some(Canon::Str(s)) if s.is_empty() => "user".into(),
        Some(Canon::Str(s)) => s.clone(),
        Some(_) => return None,
    })
}

fn task_done(ctx: &Context, id: &str, body: &Body) -> Option<Answer> {
    let Some(value) = body.get("hours") else {
        return Some(bad_request("'hours'"));
    };
    let hours = match py_float(value) {
        Ok(h) => h,
        Err(error) => return refusal(error),
    };
    if !in_range(hours) {
        return Some(bad_request(&format!(
            "hours must be a number from 0.05 to 200, not {}",
            value_repr(value)?
        )));
    }
    let store = ctx.store();
    let path = sub(&ctx.root, TASKS)?;
    let Ok(_lock) = careerbrew_projects::priorities::lock_tasks(&ctx.root) else {
        return Some(Err((TASKS_UNAVAILABLE.0, TASKS_UNAVAILABLE.1.into())));
    };
    let mut tasks = match read_tasks(&store, &path, true) {
        Ok(tasks) => tasks,
        Err(error) => return Some(Err(error)),
    };
    let Some(index) = tasks
        .iter()
        .position(|t| matches!(get(t, "id"), Some(Canon::Str(t)) if t == id))
    else {
        return key_error(format!("unknown task {id} (see `careerbrew work plan`)"));
    };
    if matches!(get(&tasks[index], "status"), Some(Canon::Str(s)) if s == "done") {
        return Some(bad_request(&format!("task {id} is already done")));
    }
    let done_at = iso_seconds(now_local(&ctx.root)?);
    let task = &mut tasks[index];
    set(task, "status", text("done"));
    set(task, "actual_h", Canon::Float(hours));
    set(task, "done_at", text(&done_at));
    let ratio = MAX_RATIO.min(hours / estimate(task)?.max(0.25));
    let row = Canon::Map(vec![
        (text("metric"), text("estimate_ratio")),
        (
            text("value"),
            Canon::Float(careerbrew_reports::py_round(ratio, 3)),
        ),
        (text("at"), text(&done_at)),
        (text("task"), text(id)),
        (text("source"), Canon::Str(source_of(task)?)),
    ]);
    let answer = canon_j(&Canon::Map(task.clone()))?;
    let written = tasks_text(&tasks)?;
    let metrics = sub(&ctx.root, "metrics.jsonl")?;
    save_done(&store, &path, &written, &metrics, row, answer)
}

/// `priorities.save(tasks)`, then the `estimate_ratio` row. None (forward)
/// only when the task file write fails, before anything changed. Once the
/// task is saved as done the request never forwards: Python would then
/// refuse it as "already done" and lose the row. A failed row answers 500,
/// where Python's unhandled `OSError` would fail the request after saving.
fn save_done(
    store: &Store,
    tasks: &Path,
    written: &str,
    metrics: &Path,
    row: Canon,
    answer: J,
) -> Option<Answer> {
    store.write_text(tasks, written).ok()?;
    if store.append_jsonl(metrics, &[row]).is_err() {
        return Some(Err((
            500,
            "the task is done, but its estimate ratio was not saved".into(),
        )));
    }
    Some(Ok(json::obj(vec![("task", answer)])))
}

// ---------- /api/approvals/<id>/decide ----------

struct DecideRuntime<'a> {
    root: &'a Path,
    stamp: String,
}

impl Runtime for DecideRuntime<'_> {
    fn now(&self) -> String {
        self.stamp.clone()
    }
    fn new_id(&self) -> String {
        String::new()
    }
    fn emit(&self, event: &str, status: &str) -> Result<(), ReceiptError> {
        emit(self.root, event, vec![("status", text(status))]);
        Ok(())
    }
}

fn approval_decide(ctx: &Context, id: &str, body: &Body) -> Option<Answer> {
    let decision = text_field(body, "decision")?;
    let note = text_field(body, "note")?;
    let store = ctx.store();
    let runtime = DecideRuntime {
        root: &ctx.root,
        stamp: now_utc_iso(&ctx.root)?,
    };
    match Receipts::new(&store, &runtime).decide(id, &decision, &note) {
        Ok(decided) => Some(Ok(json::obj(vec![("approval", out_j(&decided))]))),
        Err(ReceiptError::Policy(error)) => match error.class {
            "KeyError" => key_error(error.message.trim_matches(['\'', '"']).to_owned()),
            "ValueError" | "ApprovalRecordError" => Some(bad_request(&error.message)),
            _ => None,
        },
        Err(ReceiptError::Store(_)) if careerbrew_vault::write_mark::started() => Some(Err((
            500,
            "the receipt update did not finish; check the saved approval before you retry".into(),
        ))),
        Err(ReceiptError::Store(_)) => Some(Err((
            409,
            "the approval receipt is unavailable; check the saved approval before you retry".into(),
        ))),
    }
}

// ---------- /api/teach/draft and /api/teach/feedback ----------

fn truthy(value: &Canon) -> bool {
    match value {
        Canon::Null => false,
        Canon::Bool(b) => *b,
        Canon::Int(n) => n.to_string() != "0",
        Canon::Float(f) => *f != 0.0,
        Canon::Str(s) => !s.is_empty(),
        Canon::Date(_) | Canon::DateTime(_) => true,
        Canon::List(items) => !items.is_empty(),
        Canon::Map(pairs) => !pairs.is_empty(),
    }
}

fn teach_draft(ctx: &Context, body: &Body) -> Option<Answer> {
    let id = text_field(body, "id")?;
    let code = text_field(body, "code")?;
    if id.is_empty() || code.chars().count() > 100_000 {
        return Some(Err((
            400,
            "send an exercise id and at most 100000 characters of code".into(),
        )));
    }
    let store = ctx.store();
    let path = sub(&ctx.root, "teach/drafts.json")?;
    let mut drafts = match store.read_json(&path, Canon::Map(Vec::new()), true).ok()? {
        Canon::Map(pairs) if keys_unique(&pairs) => pairs,
        other if !truthy(&other) => Vec::new(),
        _ => return None,
    };
    set(&mut drafts, &id, text(&code));
    store.write_json(&path, &Canon::Map(drafts)).ok()?;
    Some(Ok(json::obj(vec![("saved", J::Bool(true))])))
}

fn teach_feedback(ctx: &Context, body: &Body) -> Option<Answer> {
    let words = text_field(body, "text")?;
    let step = text_field(body, "step")?;
    let rating = match body.get("rating") {
        None | Some(Value::Null) => Canon::Null,
        Some(value) => match py_int(value) {
            Ok(n) => Canon::Int(n.into()),
            Err(error) => return refusal(error),
        },
    };
    // `str.split()` also splits at U+001C..U+001F, which Rust does not.
    if words.chars().any(|c| ('\u{1c}'..='\u{1f}').contains(&c)) {
        return None;
    }
    let words = words
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(2000)
        .collect::<String>();
    let step = step.chars().take(30).collect::<String>();
    let row = vec![
        (text("at"), Canon::Str(now_utc_iso(&ctx.root)?)),
        (text("text"), Canon::Str(words)),
        (text("step"), Canon::Str(step)),
        (text("rating"), rating),
    ];
    let answer = canon_j(&Canon::Map(row.clone()))?;
    let store = ctx.store();
    store
        .append_jsonl(&sub(&ctx.root, "teach/feedback.jsonl")?, &[Canon::Map(row)])
        .ok()?;
    emit(
        &ctx.root,
        "teach.feedback",
        vec![("status", text("written"))],
    );
    Some(Ok(json::obj(vec![("feedback", answer)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unquote_follows_python() {
        assert_eq!(unquote("a1").as_deref(), Some("a1"));
        assert_eq!(unquote("a%201").as_deref(), Some("a 1"));
        assert_eq!(unquote("a%zz").as_deref(), Some("a%zz"));
        assert_eq!(unquote("a%2").as_deref(), Some("a%2"));
        assert_eq!(unquote("%C3%A9").as_deref(), Some("\u{e9}"));
        assert_eq!(unquote("%FF"), None);
    }

    #[test]
    fn dates_and_routes() {
        assert!(iso_date("2026-11-25"));
        assert!(!iso_date("2026-02-30"));
        assert!(!iso_date("20261125"));
        assert!(!iso_date("0000-01-01"));
        assert!(web_act("tasks.done") && web_act("config") && !web_act("timing"));
        assert!(keeps_cache("/api/timing") && !keeps_cache("/api/tasks"));
    }

    #[test]
    fn a_failed_ratio_row_after_the_task_write_answers_and_never_forwards() {
        let tmp = tempfile::tempdir().unwrap();
        let keys = |_: bool| -> Result<String, careerbrew_vault::atomic::StoreError> {
            Err(careerbrew_vault::atomic::StoreError::NoKey)
        };
        let store = Store::new(tmp.path(), false, &keys);
        let tasks = tmp.path().join("work/tasks.yaml");
        std::fs::create_dir_all(tasks.parent().unwrap()).unwrap();
        // A folder where the metrics file belongs: the append must fail.
        let metrics = tmp.path().join("metrics.jsonl");
        std::fs::create_dir_all(&metrics).unwrap();
        let row = Canon::Map(vec![(text("metric"), text("estimate_ratio"))]);
        let answer = save_done(&store, &tasks, "tasks: []\n", &metrics, row, J::Null);
        assert_eq!(
            answer,
            Some(Err((
                500,
                "the task is done, but its estimate ratio was not saved".into()
            )))
        );
        assert_eq!(std::fs::read_to_string(&tasks).unwrap(), "tasks: []\n");
    }

    #[test]
    fn floats_answer_like_python_json() {
        assert_eq!(canon_j(&Canon::Float(2.0)), Some(J::Num("2.0".into())));
        assert_eq!(canon_j(&Canon::Float(f64::NAN)), Some(J::Null));
        assert_eq!(canon_j(&Canon::Date("2026-11-20".into())), None);
    }
}
