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
        _ => None,
    }
}

// ---------- shared helpers ----------

fn text(s: &str) -> Canon {
    Canon::Str(s.to_owned())
}

/// `str(body.get(name, ""))` for a missing or string field; None otherwise.
fn text_field<'a>(body: &'a Body, name: &str) -> Option<&'a str> {
    match body.get(name) {
        None => Some(""),
        Some(Value::String(s)) => Some(s.as_str()),
        Some(_) => None,
    }
}

/// `f"bad request: {exc}"[:300]`: a `ValueError` the handler turns into 400.
fn bad_request(message: &str) -> Answer {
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
fn unquote(part: &str) -> Option<String> {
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
fn canon_j(value: &Canon) -> Option<J> {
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

// ---------- /api/tasks ----------

const TASKS: &str = "work/tasks.yaml";
const MAX_HOURS: f64 = 200.0;
const MAX_RATIO: f64 = 10.0;

/// `int(body.get(name, default))` for a missing field or a JSON integer.
fn int_field(body: &Body, name: &str, default: i64) -> Option<i64> {
    match body.get(name) {
        None => Some(default),
        Some(value @ Value::Number(_)) => value.as_i64(),
        Some(_) => None,
    }
}

/// `priorities.hours(value)` for a JSON number in range; None otherwise.
fn hours_of(value: &Value) -> Option<f64> {
    let Value::Number(_) = value else {
        return None;
    };
    let h = value.as_f64()?;
    (h.is_finite() && (0.05..=MAX_HOURS).contains(&h)).then_some(h)
}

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

/// `priorities.load()` for a task file PyYAML wrote: each task a map with
/// an `id` and no legacy `link`. Any other shape returns None, and so does
/// text PyYAML would not write back the same way.
pub(crate) fn task_list(store: &Store, path: &Path) -> Option<Vec<Pairs>> {
    match std::fs::symlink_metadata(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Some(Vec::new()),
        Err(_) => return None,
        Ok(meta) if !meta.is_file() => return None,
        Ok(_) => {}
    }
    let raw = store.read_text(path, None, true).ok()??;
    let value = careerbrew_vault::json_yaml::yaml_read(&raw).ok()?;
    if pyyaml::safe_dump(&value)? != raw {
        return None;
    }
    let Canon::Map(top) = value else {
        return None;
    };
    if !keys_unique(&top) {
        return None;
    }
    match get(&top, "tasks") {
        None => Some(Vec::new()),
        Some(Canon::List(items)) => items
            .iter()
            .map(|item| match item {
                Canon::Map(t)
                    if keys_unique(t) && get(t, "id").is_some() && get(t, "link").is_none() =>
                {
                    Some(t.clone())
                }
                _ => None,
            })
            .collect(),
        Some(_) => None,
    }
}

/// `priorities.save(tasks)`: the text `store.write_yaml` writes.
fn tasks_text(tasks: &[Pairs]) -> Option<String> {
    pyyaml::safe_dump(&Canon::Map(vec![(
        text("tasks"),
        Canon::List(tasks.iter().cloned().map(Canon::Map).collect()),
    )]))
}

fn task_add(ctx: &Context, body: &Body) -> Option<Answer> {
    let Some(Value::String(title)) = body.get("title") else {
        return None;
    };
    let title = title.chars().take(200).collect::<String>();
    let impact = int_field(body, "impact", 3)?;
    let urgency = int_field(body, "urgency", 3)?;
    let hours = match body.get("hours") {
        None => 1.0,
        Some(value) => hours_of(value)?,
    };
    let competencies = match body.get("competencies") {
        None => Vec::new(),
        Some(Value::Array(items)) => items
            .iter()
            .map(|c| c.as_str().map(text))
            .collect::<Option<Vec<_>>>()?
            .into_iter()
            .take(10)
            .collect(),
        Some(_) => return None,
    };
    let due = match body.get("due") {
        None | Some(Value::Null) => Canon::Null,
        Some(Value::String(s)) if s.is_empty() || iso_date(s) => text(s),
        Some(_) => return None,
    };
    let store = ctx.store();
    let path = sub(&ctx.root, TASKS)?;
    let mut tasks = task_list(&store, &path)?;
    let task: Pairs = vec![
        (text("id"), text(&format!("t{:03}", tasks.len() + 1))),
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
    let hours = hours_of(body.get("hours")?)?;
    let store = ctx.store();
    let path = sub(&ctx.root, TASKS)?;
    let mut tasks = task_list(&store, &path)?;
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
    match Receipts::new(&store, &runtime).decide(id, decision, note) {
        Ok(decided) => Some(Ok(json::obj(vec![("approval", out_j(&decided))]))),
        Err(ReceiptError::Policy(error)) => match error.class {
            "KeyError" => key_error(error.message.trim_matches(['\'', '"']).to_owned()),
            "ValueError" | "ApprovalRecordError" => Some(bad_request(&error.message)),
            _ => None,
        },
        Err(ReceiptError::Store(_)) => None,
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
    set(&mut drafts, id, text(code));
    store.write_json(&path, &Canon::Map(drafts)).ok()?;
    Some(Ok(json::obj(vec![("saved", J::Bool(true))])))
}

fn teach_feedback(ctx: &Context, body: &Body) -> Option<Answer> {
    let words = text_field(body, "text")?;
    let step = text_field(body, "step")?;
    let rating = match body.get("rating") {
        None | Some(Value::Null) => Canon::Null,
        Some(value @ Value::Number(_)) => Canon::Int(value.as_i64()?.into()),
        Some(_) => return None,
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
