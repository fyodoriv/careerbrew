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
//!   and urgency, hours, string competencies and any API-supported due date.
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
use chrono::{DateTime, FixedOffset, Utc};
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
    let terms = careerbrew_setup::redaction::terms_from_env().map_err(|reason| (500, reason))?;
    Err((
        400,
        careerbrew_policy::outputs::cut(&format!("bad request: {message}"), 300, &terms),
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
    match careerbrew_vault::clock::text() {
        Some(value) => careerbrew_tutor::pinned(&value, zone),
        None => Some(Utc::now().with_timezone(&zone).fixed_offset()),
    }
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
    if crate::day_views::iso_day(&day).is_none() {
        return Some(Err((400, "send {day: YYYY-MM-DD, text: ...}".into())));
    }
    let settings = crate::views::effective_values(ctx)?;
    let (_, ranked) = settings.iter().find(|(key, _)| key == "project_priority")?;
    if let Some(refusal) = crate::pm_send::check_refs(&note, ranked, Some(ctx))? {
        return Some(Err((400, refusal)));
    }
    // The lesson reads these files: a shape it cannot read is Python's.
    careerbrew_day::pm_learn::rules(&ctx.root, None).ok()?;
    let relative = format!("day/pm-{day}.md");
    let edited = !careerbrew_day::strip(&note).is_empty();
    if edited {
        use careerbrew_vault::atomic::StoreError;
        match ctx.store().write_text(&ctx.root.join(&relative), &note) {
            Ok(()) => {}
            Err(StoreError::Vault | StoreError::Utf8) if ctx.key_file.exists() => {
                return Some(Err((
                    500,
                    "Could not encrypt the PM draft. Check the vault key and try again.".into(),
                )));
            }
            Err(_) => return None,
        }
    } else {
        let path = sub(&ctx.root, &relative)?;
        if path.exists() {
            careerbrew_vault::write_mark::mark();
            std::fs::remove_file(&path).ok()?;
        }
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

// ---------- /api/tasks ----------

const TASKS: &str = "work/tasks.yaml";
const MAX_HOURS: f64 = 200.0;
const MAX_RATIO: f64 = 10.0;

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
        .read_text(path, None, false)
        .ok()
        .flatten()
        .ok_or_else(unavailable)?;
    let value = careerbrew_vault::json_yaml::yaml_read(&raw).map_err(|_| unavailable())?;
    if !edit
        && pyyaml::safe_dump(&value).as_deref() != Some(raw.as_str())
        && !careerbrew_vault::json_yaml::plain_document(&raw, &value)
    {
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
            if !edit && get(&task, "link").is_some() {
                return Err(unavailable());
            }
            let root = path.ancestors().nth(2).unwrap_or(path);
            careerbrew_day::inbox::migrate_task_link(&mut task, root).map_err(|_| unavailable())?;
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
    if ["link", "links"]
        .iter()
        .filter_map(|key| body.get(*key))
        .any(|value| {
            !matches!(value, Value::Null)
                && value != ""
                && !value.as_array().is_some_and(Vec::is_empty)
        })
    {
        return Some(bad_request(
            "this form accepts no task links. Use careerbrew work task with --link",
        ));
    }
    // Python reads the fields in this order; the first failure answers.
    let title = match body.get("title") {
        None => return Some(bad_request("'title'")),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Bool(b)) => if *b { "True" } else { "False" }.into(),
        Some(Value::Number(n)) if n.is_i64() || n.is_u64() => n.to_string(),
        Some(_) => return None,
    };
    // Read before the lock: unread terms stop the save.
    let terms = match careerbrew_setup::redaction::terms_for_print(&ctx.root) {
        Ok(terms) => terms,
        Err(message) => return Some(Err((500, message))),
    };
    let title = careerbrew_policy::outputs::uncut(&title, 200, &terms);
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
        None => Canon::Null,
        // Do not turn an overflowing number into an absent deadline.
        Some(Value::Number(n)) if big(n) => {
            return Some(bad_request("due must be a date like 2026-10-21"))
        }
        Some(value) => careerbrew_setup::value::to_canon(value),
    };
    if !careerbrew_day::planner::api_due(&due) {
        if let Canon::Str(s) = &due {
            return Some(bad_request(&format!(
                "due must be a date like 2026-10-21, not {}",
                careerbrew_career::py::repr(s)
            )));
        }
        return None;
    }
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
/// A saved numeric text estimate uses the same float parser as the request.
fn estimate(task: &[(Canon, Canon)]) -> Option<f64> {
    let h = match get(task, "estimate_h") {
        None => 1.0,
        Some(Canon::Int(n)) => n.to_string().parse::<f64>().ok()?,
        Some(Canon::Float(f)) => *f,
        Some(Canon::Bool(b)) => f64::from(u8::from(*b)),
        Some(Canon::Str(value)) => {
            let value = Value::String(careerbrew_day::strip(value).to_owned());
            match py_float(&value) {
                Ok(hours) => hours,
                Err(Some(_)) => 1.0,
                Err(None) => return None,
            }
        }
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
    let task_index = |tasks: &[Pairs]| {
        tasks
            .iter()
            .position(|task| matches!(get(task, "id"), Some(Canon::Str(seen)) if seen == id))
    };
    let submitted = match read_tasks(&store, &path, true) {
        Ok(tasks) => task_index(&tasks).map(|at| tasks[at].clone()),
        Err(error) => return Some(Err(error)),
    };
    let Ok(_lock) = careerbrew_projects::priorities::lock_tasks(&ctx.root) else {
        return Some(Err((TASKS_UNAVAILABLE.0, TASKS_UNAVAILABLE.1.into())));
    };
    let mut tasks = match read_tasks(&store, &path, true) {
        Ok(tasks) => tasks,
        Err(error) => return Some(Err(error)),
    };
    let Some(index) = task_index(&tasks) else {
        return key_error(format!("unknown task {id} (see `careerbrew work plan`)"));
    };
    if matches!(get(&tasks[index], "status"), Some(Canon::Str(s)) if s == "done") {
        return Some(bad_request(&format!("task {id} is already done")));
    }
    if submitted.as_ref() != Some(&tasks[index]) {
        return Some(Err((
            409,
            "the task changed while this request waited; reload Today and review it".into(),
        )));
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
    // Both maps cover every exercise. Hold one lock across both replacements.
    let Ok(_lock) = careerbrew_vault::lock::acquire_parent(&path) else {
        return Some(Err((
            500,
            "the draft folder could not be locked: keep your code and save again".into(),
        )));
    };
    let mut drafts = match store.read_json(&path, Canon::Map(Vec::new()), true).ok()? {
        Canon::Map(pairs) if keys_unique(&pairs) => pairs,
        other if !truthy(&other) => Vec::new(),
        _ => return None,
    };
    set(&mut drafts, &id, text(&code));
    // A review shows a draft only when it is newer than the last pass.
    // Read both files before the first write.
    let times_path = sub(&ctx.root, careerbrew_teacher::teacher::DRAFT_TIMES)?;
    let mut times = match store.read_json(&times_path, Canon::Map(Vec::new()), true) {
        Ok(Canon::Map(pairs)) if keys_unique(&pairs) => pairs,
        Ok(other) if !truthy(&other) => Vec::new(),
        _ => {
            return Some(Err((
                500,
                "the code is not saved: teach/draft-times.json cannot be read (fix: repair or remove that file, then save again)".into(),
            )));
        }
    };
    set(&mut times, &id, text(&careerbrew_teacher::stamp(&ctx.root)));
    // A failed write may have published its file: never hand over from here.
    if store.write_json(&path, &Canon::Map(drafts)).is_err() {
        return Some(Err((
            500,
            "the draft save did not finish: keep your code and save again".into(),
        )));
    }
    if store.write_json(&times_path, &Canon::Map(times)).is_err() {
        return Some(Err((
            500,
            "the code is saved and only its time is missing: a review may show the starter code, so save again".into(),
        )));
    }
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
    let terms = match careerbrew_setup::redaction::terms_for_print(&ctx.root) {
        Ok(terms) => terms,
        Err(message) => return Some(Err((500, message))),
    };
    let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
    let words = careerbrew_policy::outputs::uncut(&words, 2000, &terms);
    let step = careerbrew_policy::outputs::cut(&step, 30, &terms);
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
    fn routes_log_their_action_and_keep_their_cache() {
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
