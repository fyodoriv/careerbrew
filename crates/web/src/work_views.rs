//! rust-29d: Work and Dashboard views the native front answers itself.
//!
//! Each view below is `src/careerbrew/server.py`'s view of the same route,
//! for the data shapes it reads the same way here:
//!
//! - `GET /api/work/projects`: saved projects with status and source counts;
//! - `GET /api/promises` (`promises.open_list`);
//! - `GET /api/priority` (`project_priority.summary`: open tasks, the
//!   projects that link them, their links and ticket keys, and today's
//!   work rows with their evidence links);
//! - `GET /api/checklist` (`checklist.build`);
//! - `GET /api/time-saved` (`time_saved.compute`).
//!
//! Any other data shape returns None, and the request goes to the Python
//! handler unchanged.

use crate::json::{self, J};
use crate::views::{canon_to_j, effective_values, Answer};
use careerbrew_projects::{project_priority, projects};
use careerbrew_vault::canon::Canon;
use careerbrew_vault::transfer::Context;
use chrono::DateTime;
use serde_json::Value;
use std::path::Path;

type Pairs = [(Canon, Canon)];

/// The routes this module answers (or forwards when the data needs Python).
pub fn serves(path: &str) -> bool {
    matches!(
        path,
        "/api/promises" | "/api/priority" | "/api/checklist" | "/api/time-saved"
    )
}

/// A route Python's response cache marks (`X-Careerbrew-Cache: miss` on a rebuild).
pub fn cached(path: &str) -> bool {
    path == "/api/priority"
}

/// The view of one served route; None forwards the request.
pub fn get(ctx: &Context, path: &str) -> Option<Answer> {
    match path {
        "/api/promises" => promises(ctx).map(Ok),
        "/api/priority" => priority(ctx).map(Ok),
        "/api/checklist" => checklist(ctx).map(Ok),
        "/api/time-saved" => time_saved(ctx).map(Ok),
        _ => None,
    }
}

/// Projects without coach-specific prep state. All records are read before any
/// response is returned so an unsupported record can keep using Python.
pub(crate) fn work_projects(ctx: &Context) -> Option<J> {
    if !clock_ok(ctx) {
        return None;
    }
    let data = read_stored(ctx, "work/projects.yaml", true)?;
    let projects = map_or_empty(mget(map_or_empty(&data)?, "projects").unwrap_or(&Canon::Null))?;
    let mut ordered: Vec<_> = projects.iter().collect();
    ordered.sort_by(|(a, _), (b, _)| match (a, b) {
        (Canon::Str(a), Canon::Str(b)) => a.cmp(b),
        _ => std::cmp::Ordering::Equal,
    });
    let now = crate::token::local_now(ctx);
    let mut rows = Vec::new();
    for (name, project) in ordered {
        let (Canon::Str(name), Canon::Map(record)) = (name, project) else {
            return None;
        };
        if !unique(record) {
            return None;
        }
        match mget(record, "kind") {
            Some(Canon::Str(kind)) if kind == "promise" => continue,
            Some(Canon::Str(kind)) if kind == "prep" => return None,
            _ => {}
        }
        let status_keys = [
            "created_at",
            "archived_at",
            "status",
            "status_since",
            "status_reason",
        ];
        let mut status_values = serde_json::Map::new();
        for key in status_keys {
            match mget(record, key) {
                Some(Canon::Str(value)) => {
                    status_values.insert(key.into(), Value::String(value.clone()));
                }
                None | Some(Canon::Null) => {}
                _ => return None,
            }
        }
        let archived = status_values
            .get("archived_at")
            .and_then(Value::as_str)
            .is_some_and(|at| !at.is_empty());
        let status = projects::status_fields(&Value::Object(status_values));
        let stale_days = match mget(record, "stale_after_days") {
            Some(Canon::Int(value)) => value.to_string().parse::<i64>().ok()?,
            None => 7,
            _ => return None,
        };
        let Canon::List(sources) = mget(record, "sources")? else {
            return None;
        };
        let mut last_checked = None;
        let mut stale = 0;
        for source in sources {
            let Canon::Map(source) = source else {
                return None;
            };
            if !unique(source) {
                return None;
            }
            let (Some(Canon::Str(kind)), Some(Canon::Str(reference))) =
                (mget(source, "kind"), mget(source, "ref"))
            else {
                return None;
            };
            let reference_only = match mget(source, "reference") {
                Some(Canon::Bool(value)) => *value,
                None | Some(Canon::Null) if kind != "url" && !reference.contains("://") => false,
                _ => return None,
            };
            let checked = match mget(source, "checked_at") {
                None | Some(Canon::Null) => None,
                Some(Canon::Str(stamp)) if stamp.is_empty() => None,
                Some(Canon::Str(stamp)) => {
                    last_checked =
                        Some(last_checked.map_or(stamp.as_str(), |last: &str| last.max(stamp)));
                    Some(DateTime::parse_from_rfc3339(stamp).ok()?)
                }
                _ => return None,
            };
            if !archived
                && !reference_only
                && checked.is_none_or(|checked| {
                    (now - checked).num_microseconds().is_some_and(|age| {
                        i128::from(age) > i128::from(stale_days) * 86_400_000_000
                    })
                })
            {
                stale += 1;
            }
        }
        let latest: &[Canon] = match mget(record, "updates") {
            None | Some(Canon::Null) => &[],
            Some(Canon::List(rows)) => rows,
            _ => return None,
        };
        let last_update = match latest.last() {
            Some(row) => match mget(map_or_empty(row)?, "at") {
                Some(Canon::Str(stamp)) if !stamp.is_empty() => Some(stamp.as_str()),
                None | Some(Canon::Null | Canon::Str(_)) => last_checked,
                _ => return None,
            },
            None => last_checked,
        };
        let field = |key| match mget(record, key) {
            None => Some(json::s("")),
            Some(Canon::Str(value)) => Some(json::s(value)),
            _ => None,
        };
        rows.push(json::obj(vec![
            ("name", json::s(name)),
            ("title", field("title")?),
            ("group", field("group")?),
            ("parent", field("parent")?),
            ("status", json::s(status["status"].as_str()?)),
            ("status_reason", json::s(status["status_reason"].as_str()?)),
            ("status_since", json::s(status["status_since"].as_str()?)),
            ("last_update", last_update.map_or(J::Null, json::s)),
            ("sources", J::Int(sources.len() as i64)),
            ("stale", J::Int(stale)),
        ]));
    }
    make_dirs(ctx, &["work"])?;
    Some(json::obj(vec![("projects", J::List(rows))]))
}

// ---------- shared readers ----------

/// `paths.sub` makes each folder; a non-folder there goes to Python.
pub(crate) fn make_dirs(ctx: &Context, dirs: &[&str]) -> Option<()> {
    for dir in dirs {
        let path = ctx.root.join(dir);
        if path.is_dir() {
            continue;
        }
        if std::fs::symlink_metadata(&path).is_ok() {
            return None;
        }
        std::fs::create_dir_all(&path).ok()?;
    }
    Some(())
}

/// A stored file as a value: Null when absent; None for a non-file or an error.
pub(crate) fn read_stored(ctx: &Context, rel: &str, yaml: bool) -> Option<Canon> {
    let path = ctx.root.join(rel);
    match std::fs::symlink_metadata(&path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Some(Canon::Null),
        Err(_) => return None,
        Ok(meta) if !meta.is_file() => return None,
        Ok(_) => {}
    }
    let store = ctx.store();
    if yaml {
        store.read_yaml(&path, Canon::Null, true).ok()
    } else {
        store.read_json(&path, Canon::Null, true).ok()
    }
}

pub(crate) fn truthy(value: &Canon) -> bool {
    match value {
        Canon::Null => false,
        Canon::Bool(b) => *b,
        Canon::Int(n) => n.to_string() != "0",
        Canon::Float(f) => *f != 0.0,
        Canon::Str(s) => !s.is_empty(),
        Canon::List(items) => !items.is_empty(),
        Canon::Map(pairs) => !pairs.is_empty(),
        Canon::Date(_) | Canon::DateTime(_) => true,
    }
}

fn value_truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|f| f != 0.0),
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(items)) => !items.is_empty(),
        Some(Value::Object(map)) => !map.is_empty(),
    }
}

/// A map whose keys are distinct strings.
pub(crate) fn unique(pairs: &Pairs) -> bool {
    pairs.iter().enumerate().all(|(i, (key, _))| {
        matches!(key, Canon::Str(_)) && pairs[..i].iter().all(|(other, _)| other != key)
    })
}

/// `value or {}` used as a dict: a falsy value is empty; a truthy non-map
/// (or a map with repeated or non-string keys) goes to Python.
fn map_or_empty(value: &Canon) -> Option<&Pairs> {
    match value {
        Canon::Map(pairs) if unique(pairs) => Some(pairs),
        other if !truthy(other) => Some(&[]),
        _ => None,
    }
}

pub(crate) fn mget<'a>(pairs: &'a Pairs, key: &str) -> Option<&'a Canon> {
    pairs
        .iter()
        .find(|(k, _)| matches!(k, Canon::Str(k) if k == key))
        .map(|(_, v)| v)
}

fn value_of<'a>(values: &'a [(String, Value)], key: &str) -> Option<&'a Value> {
    values.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

/// Printable ASCII only: Python's and Rust's case and order rules agree.
fn plain(text: &str) -> bool {
    text.bytes().all(|b| (0x20..0x7f).contains(&b))
}

/// `calendar.now()` cannot raise: a pinned clock `parse_iso` reads, and a
/// `timezone` setting that is empty or a zone name chrono-tz knows.
pub(crate) fn clock_ok(ctx: &Context) -> bool {
    if let Ok(pinned) = std::env::var("CAREERBREW_NOW") {
        if !pinned.is_empty() && crate::token::parse_iso(&pinned).is_none() {
            return false;
        }
    }
    let saved = crate::token::settings(ctx);
    match crate::token::setting(&saved, "timezone") {
        None | Some(Canon::Null) => true,
        Some(Canon::Str(zone)) if zone.is_empty() => true,
        Some(Canon::Str(zone)) => zone.parse::<chrono_tz::Tz>().is_ok(),
        Some(_) => false,
    }
}

fn today(ctx: &Context) -> String {
    crate::token::local_now(ctx)
        .date_naive()
        .format("%Y-%m-%d")
        .to_string()
}

/// A JSON object in `keys` order from an object with exactly those keys.
fn order(value: J, keys: &[&str]) -> Option<J> {
    let J::Obj(mut fields) = value else {
        return None;
    };
    if fields.len() != keys.len() {
        return None;
    }
    let mut out = Vec::with_capacity(keys.len());
    for key in keys {
        let at = fields.iter().position(|(k, _)| k == key)?;
        out.push(fields.remove(at));
    }
    Some(J::Obj(out))
}

// ---------- /api/promises ----------

/// `promises.STEPS` and `STEP_TEXT`.
const STEP_TEXT: [(&str, &str); 3] = [
    (
        "research",
        "research what the promise needs (the thread, the links, the code)",
    ),
    (
        "draft",
        "draft the follow-up message (a draft only; the owner sends it)",
    ),
    ("status", "report status to the owner"),
];

/// One open promise row (`promises.view` with `business=True`, then the
/// http(s) link rule of `promises_view`), with its sort key.
struct Row {
    due: String,
    made_at: String,
    name: String,
    body: J,
}

fn promise_row(name: &str, p: &Pairs, today: &str) -> Option<Row> {
    let pr = map_or_empty(mget(p, "promise").unwrap_or(&Canon::Null))?;
    let sources: &[Canon] = match mget(p, "sources") {
        Some(Canon::List(items)) => items,
        Some(other) if truthy(other) => return None,
        _ => &[],
    };
    let mut link = String::new();
    for source in sources {
        let Canon::Map(s) = source else { return None };
        if !unique(s) {
            return None;
        }
        if matches!(mget(s, "kind"), Some(Canon::Str(k)) if k == "chat" || k == "url") {
            let Some(Canon::Str(r)) = mget(s, "ref") else {
                return None;
            };
            link.clone_from(r);
            break;
        }
    }
    let url = if link.starts_with("https://") || link.starts_with("http://") {
        link
    } else {
        String::new()
    };
    let due = match mget(pr, "due") {
        Some(Canon::Str(s)) => s.clone(),
        Some(other) if truthy(other) => return None,
        _ => String::new(),
    };
    let made_at = match mget(pr, "made_at") {
        None => String::new(),
        Some(Canon::Str(s)) => s.clone(),
        Some(_) => return None,
    };
    let field = |pairs: &Pairs, key: &str| -> Option<J> {
        match mget(pairs, key) {
            None => Some(json::s("")),
            Some(value) => canon_to_j(value),
        }
    };
    let steps = match mget(pr, "steps") {
        Some(Canon::Map(pairs)) if unique(pairs) => pairs.as_slice(),
        Some(other) if truthy(other) => return None,
        _ => &[],
    };
    let next = STEP_TEXT
        .iter()
        .map(|(step, _)| *step)
        .find(|step| mget(steps, step).is_none())
        .unwrap_or("status");
    let overdue = !due.is_empty() && due.as_str() < today;
    let body = J::Obj(vec![
        ("name".into(), json::s(name)),
        ("due".into(), json::s(due.clone())),
        ("overdue".into(), J::Bool(overdue)),
        ("made_at".into(), json::s(made_at.clone())),
        ("event".into(), field(pr, "event")?),
        ("url".into(), json::s(url)),
        ("parent".into(), field(p, "parent")?),
        ("steps".into(), canon_to_j(&Canon::Map(steps.to_vec()))?),
        ("next".into(), json::s(next)),
        ("closed".into(), json::s("")),
        ("title".into(), field(p, "title")?),
        ("to".into(), field(pr, "to")?),
    ]);
    Some(Row {
        due,
        made_at,
        name: name.to_owned(),
        body,
    })
}

pub(crate) fn promises(ctx: &Context) -> Option<J> {
    if !clock_ok(ctx) {
        return None;
    }
    let top = read_stored(ctx, "work/projects.yaml", true)?;
    let top = map_or_empty(&top)?;
    let projects = map_or_empty(mget(top, "projects").unwrap_or(&Canon::Null))?;
    let today = today(ctx);
    let mut rows = Vec::new();
    for (name, record) in projects {
        let Canon::Str(name) = name else { return None };
        let Canon::Map(p) = record else { return None };
        if !unique(p) {
            return None;
        }
        if !matches!(mget(p, "kind"), Some(Canon::Str(k)) if k == "promise") {
            continue;
        }
        if mget(p, "archived_at").is_some_and(truthy) {
            continue;
        }
        rows.push(promise_row(name, p, &today)?);
    }
    rows.sort_by(|a, b| {
        (a.due.is_empty(), &a.due, &a.made_at, &a.name).cmp(&(
            b.due.is_empty(),
            &b.due,
            &b.made_at,
            &b.name,
        ))
    });
    make_dirs(ctx, &["work"])?;
    Some(json::obj(vec![
        (
            "promises",
            J::List(rows.into_iter().map(|r| r.body).collect()),
        ),
        (
            "steps",
            J::Obj(
                STEP_TEXT
                    .iter()
                    .map(|(k, v)| ((*k).to_owned(), json::s(*v)))
                    .collect(),
            ),
        ),
    ]))
}

// ---------- /api/priority ----------

/// One `name=glob|glob` text as `project_priority.entries()` reads it.
fn entry_of(text: &str) -> (String, Vec<String>) {
    let (name, pats) = text.split_once('=').unwrap_or((text, ""));
    let mut globs: Vec<String> = pats
        .split('|')
        .filter(|p| !p.is_empty())
        .map(str::to_owned)
        .collect();
    if globs.is_empty() {
        globs.push(name.to_owned());
    }
    (name.to_owned(), globs)
}

/// `str(value)` for a scalar Python prints the same way here.
fn py_str(value: &Canon) -> Option<String> {
    match value {
        Canon::Null => Some("None".to_owned()),
        Canon::Bool(true) => Some("True".to_owned()),
        Canon::Bool(false) => Some("False".to_owned()),
        Canon::Int(n) => Some(n.to_string()),
        Canon::Str(s) => Some(s.clone()),
        _ => None,
    }
}

/// `str(value or "")`.
fn str_or_empty(value: Option<&Canon>) -> Option<String> {
    match value {
        None => Some(String::new()),
        Some(v) if !truthy(v) => Some(String::new()),
        Some(v) => py_str(v),
    }
}

/// `projects.task_projects()`: task id to the first project that links it.
fn task_projects(ctx: &Context) -> Option<Vec<(String, String)>> {
    let top = read_stored(ctx, "work/projects.yaml", true)?;
    let top = map_or_empty(&top)?;
    let projects = map_or_empty(mget(top, "projects").unwrap_or(&Canon::Null))?;
    let mut linked: Vec<(String, String)> = Vec::new();
    for (name, record) in projects {
        let Canon::Str(name) = name else { return None };
        let Canon::Map(p) = record else { return None };
        if !unique(p) {
            return None;
        }
        let ids: &[Canon] = match mget(p, "tasks") {
            None => &[],
            Some(Canon::List(items)) => items,
            Some(_) => return None,
        };
        for id in ids {
            let Canon::Str(id) = id else { return None };
            if !linked.iter().any(|(k, _)| k == id) {
                linked.push((id.clone(), name.clone()));
            }
        }
    }
    Some(linked)
}

/// `[x["url"] for x in priorities.links(t)]` for links stored as maps.
fn task_urls(t: &Pairs) -> Option<Vec<String>> {
    let links: &[Canon] = match mget(t, "links") {
        None => &[],
        Some(Canon::List(items)) => items,
        Some(other) if !truthy(other) => &[],
        Some(_) => return None,
    };
    let mut urls = Vec::new();
    for raw in links {
        // A plain text link goes through `parse_link`, which this port does not make.
        let Canon::Map(x) = raw else { return None };
        if !unique(x) {
            return None;
        }
        let url = str_or_empty(mget(x, "url"))?;
        // `[:URL_MAX]`, and `strip()`'s whitespace Rust's `trim` reads another way.
        if url.chars().count() > 300 || url.contains(|c: char| ('\u{1c}'..='\u{1f}').contains(&c)) {
            return None;
        }
        if !url.trim().is_empty() {
            urls.push(url);
        }
    }
    Some(urls)
}

/// `{str(e["id"]): str(e.get("url") or "") for e in evidence.load()}`, empty
/// when a row has no id (Python's `except` keeps the counts).
fn evidence_urls(ctx: &Context) -> Option<Vec<(String, String)>> {
    let path = ctx.root.join("work/evidence.jsonl");
    match std::fs::symlink_metadata(&path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Some(Vec::new()),
        Err(_) => return None,
        Ok(meta) if !meta.is_file() => return None,
        Ok(_) => {}
    }
    let rows = ctx.store().read_jsonl(&path, true).ok()?;
    let mut urls: Vec<(String, String)> = Vec::new();
    for row in &rows {
        let Canon::Map(e) = row else {
            return Some(Vec::new());
        };
        if !unique(e) {
            return None;
        }
        let Some(id) = mget(e, "id") else {
            return Some(Vec::new());
        };
        let id = py_str(id)?;
        let url = str_or_empty(mget(e, "url"))?;
        match urls.iter_mut().find(|(k, _)| *k == id) {
            Some(slot) => slot.1 = url,
            None => urls.push((id, url)),
        }
    }
    Some(urls)
}

/// `results.load()` for today: each row a map.
fn today_rows(ctx: &Context) -> Option<Vec<Canon>> {
    let path = ctx.root.join(format!("day/{}.jsonl", today(ctx)));
    match std::fs::symlink_metadata(&path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Some(Vec::new()),
        Err(_) => return None,
        Ok(meta) if !meta.is_file() => return None,
        Ok(_) => {}
    }
    let text = String::from_utf8(std::fs::read(&path).ok()?).ok();
    // Plain text the two line splitters split alike; a sealed file reads below.
    if let Some(text) = text {
        if text.contains([
            '\r', '\u{b}', '\u{c}', '\u{1c}', '\u{1d}', '\u{1e}', '\u{85}', '\u{2028}', '\u{2029}',
        ]) {
            return None;
        }
    }
    let rows = ctx.store().read_jsonl(&path, true).ok()?;
    for row in &rows {
        match row {
            Canon::Map(pairs) if unique(pairs) => {}
            _ => return None,
        }
    }
    Some(rows)
}

/// `project_priority.summary()`.
fn priority(ctx: &Context) -> Option<J> {
    let values = effective_values(ctx)?;
    let raw: &[Value] = match value_of(&values, "project_priority") {
        None | Some(Value::Null) => &[],
        Some(Value::Array(items)) => items,
        Some(Value::String(s)) if s.is_empty() => &[],
        Some(_) => return None,
    };
    let mut entries = Vec::new();
    for item in raw {
        let Value::String(text) = item else {
            return None;
        };
        if !plain(text) {
            return None;
        }
        entries.push(entry_of(text));
    }
    // `fnmatch` reads `[` and `**` another way than the glob crate.
    if entries
        .iter()
        .any(|(_, globs)| globs.iter().any(|g| g.contains('[') || g.contains("**")))
    {
        return None;
    }
    if !clock_ok(ctx) {
        return None;
    }
    let es: Vec<Value> = entries
        .iter()
        .enumerate()
        .map(|(i, (name, globs))| serde_json::json!({"name": name, "rank": i + 1, "match": globs}))
        .collect();
    let index = |keys: &[String]| -> Option<usize> {
        let hit = project_priority::matching(keys, &es)?;
        let name = hit.get("name")?.as_str()?.to_owned();
        entries.iter().position(|(n, _)| *n == name)
    };
    let linked = task_projects(ctx)?;
    let tasks = crate::acts::task_list(&ctx.store(), &ctx.root.join("work/tasks.yaml"))?;
    let mut counts = vec![0_i64; entries.len()];
    for t in &tasks {
        let open = match mget(t, "status") {
            None => true,
            Some(Canon::Str(s)) => s == "open",
            Some(_) => false,
        };
        if !open {
            continue;
        }
        let urls = task_urls(t)?;
        let title = str_or_empty(mget(t, "title"))?;
        let id = py_str(mget(t, "id")?)?;
        if es.is_empty() {
            continue;
        }
        let repo = urls
            .iter()
            .map(|u| project_priority::repo_of("", u))
            .find(|r| !r.is_empty())
            .unwrap_or_default();
        let project = linked
            .iter()
            .find(|(k, _)| *k == id)
            .map(|(_, v)| v.clone())
            .unwrap_or_default();
        let keys = project_priority::keys(&title, &repo, &urls.join(" "), &project, &es);
        if let Some(at) = index(&keys) {
            counts[at] += 1;
        }
    }
    let urls = evidence_urls(ctx)?;
    let rows = today_rows(ctx)?;
    let mut today_counts = vec![0_i64; entries.len()];
    for row in &rows {
        let Canon::Map(r) = row else { return None };
        let rid = match mget(r, "id") {
            None => String::new(),
            Some(id) => py_str(id)?,
        };
        let title = str_or_empty(mget(r, "title"))?;
        let url = urls
            .iter()
            .find(|(k, _)| *k == rid)
            .map(|(_, v)| v.clone())
            .unwrap_or_default();
        let keys = project_priority::keys(
            &title,
            &project_priority::repo_of(&rid, &url),
            &url,
            "",
            &es,
        );
        if let Some(at) = index(&keys) {
            today_counts[at] += 1;
        }
    }
    make_dirs(ctx, &["work", "day"])?;
    let rows = entries
        .into_iter()
        .zip(counts.into_iter().zip(today_counts))
        .enumerate()
        .map(|(i, ((name, globs), (open, today)))| {
            json::obj(vec![
                ("name", json::s(name)),
                ("rank", J::Int(i as i64 + 1)),
                ("match", J::List(globs.into_iter().map(json::s).collect())),
                ("open_tasks", J::Int(open)),
                ("today", J::Int(today)),
            ])
        })
        .collect();
    Some(json::obj(vec![("projects", J::List(rows))]))
}

// ---------- /api/checklist ----------

/// `checklist.STEPS`: id, title, why, view, command.
const STEPS: [(&str, &str, &str, &str, &str); 6] = [
    ("connect", "Connect a work tool", "careerbrew reads your commits, PRs, tickets, and messages from it, so the log and the suggestions fill in", "#/setup", "careerbrew connect"),
    ("watch", "Turn on the day watcher", "it keeps Today, the day log, and the suggestions fresh while you work", "#/setup", "careerbrew day watch on"),
    ("task", "Add your first task", "the planner fits it into your day and Next step names it", "#/week", "careerbrew work task \"<title>\" --hours 1"),
    ("goal", "Set a goal", "Teach me and the plan work toward it", "#/goals", "careerbrew goals set \"<title>\" --date <YYYY-MM-DD>"),
    ("decide", "Accept or dismiss one suggestion", "a suggestion changes nothing until you decide; Today explains each one", "#/today", "careerbrew day inbox"),
    ("pm", "Say where your PM update goes", "Copy update and Send use it", "#/setup", "careerbrew config set pm_slack <#channel>"),
];

/// The checkout this binary was built from has no base sources folder
/// (`knowledge/evidence_sources`), and Python reads the same checkout.
fn no_base_sources() -> bool {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../knowledge/evidence_sources");
    let same_repo = match std::env::var_os("CAREERBREW_NATIVE_REPO") {
        None => true,
        Some(repo) => {
            let built = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
            matches!(
                (Path::new(&repo).canonicalize(), built.canonicalize()),
                (Ok(a), Ok(b)) if a == b
            )
        }
    };
    same_repo && std::fs::symlink_metadata(base).is_err()
}

/// `bool(evidence.sources_list())`: the user's sources and connectors
/// lists, then each installed plugin's `evidence_sources` files.
fn connected(ctx: &Context) -> Option<bool> {
    if !no_base_sources() {
        return None;
    }
    let mut any = false;
    for (rel, key) in [
        ("work/sources.yaml", "sources"),
        ("work/connectors.yaml", "connectors"),
    ] {
        let data = read_stored(ctx, rel, true)?;
        any |= has_source(map_or_empty(&data)?, key)?;
    }
    let plugins = careerbrew_setup::plugins::installed_in(ctx, true).ok()?;
    for (_, path) in careerbrew_setup::redaction::plugin_resources(&plugins, "evidence_sources")? {
        let data = ctx.store().read_yaml(&path, Canon::Null, false).ok()?;
        let data = map_or_empty(&data)?;
        for key in ["sources", "connectors"] {
            any |= has_source(data, key)?;
        }
    }
    Some(any)
}

/// True when the list under `key` has a source; None for a list or a source
/// Python would raise on.
fn has_source(data: &[(Canon, Canon)], key: &str) -> Option<bool> {
    match mget(data, key) {
        None => Some(false),
        Some(Canon::List(items)) => {
            for item in items {
                match item {
                    Canon::Map(pairs) if unique(pairs) => {}
                    _ => return None,
                }
            }
            Some(!items.is_empty())
        }
        Some(_) => None,
    }
}

/// `bool(g["queue"] or g["long_term"])` for `goals.load()`, with the
/// legacy `upcoming` goal and the `_current` pick it runs.
fn has_goal(ctx: &Context) -> Option<bool> {
    let data = read_stored(ctx, "goals.yaml", true)?;
    let data = map_or_empty(&data)?;
    let queue: Vec<Canon> = match mget(data, "queue") {
        None | Some(Canon::Null) => match mget(data, "upcoming") {
            Some(goal) if truthy(goal) => vec![goal.clone()],
            _ => Vec::new(),
        },
        Some(Canon::List(items)) => items.clone(),
        Some(Canon::Str(s)) if s.is_empty() => Vec::new(),
        Some(Canon::Map(pairs)) if pairs.is_empty() => Vec::new(),
        Some(_) => return None,
    };
    for goal in &queue {
        let Canon::Map(g) = goal else { return None };
        if !unique(g) {
            return None;
        }
        match mget(g, "date") {
            None | Some(Canon::Str(_)) => {}
            Some(other) if !truthy(other) => {}
            Some(_) => return None,
        }
    }
    let long_term = mget(data, "long_term").is_some_and(truthy);
    Some(!queue.is_empty() || long_term)
}

/// `watch.read_state().get("state") in ("on", "paused")`.
fn watching(ctx: &Context) -> Option<bool> {
    let st = read_stored(ctx, "day/watch.json", false)?;
    let st = map_or_empty(&st)?;
    match mget(st, "version") {
        None | Some(Canon::Int(_)) => {}
        Some(_) => return None,
    }
    Some(matches!(mget(st, "state"), Some(Canon::Str(s)) if s == "on" || s == "paused"))
}

/// `any(i.get("status") in (...) for i in inbox.load())`.
fn decided(ctx: &Context) -> Option<bool> {
    let data = read_stored(ctx, "day/inbox.json", false)?;
    let data = map_or_empty(&data)?;
    let items: &[Canon] = match mget(data, "items") {
        None => &[],
        Some(Canon::List(items)) => items,
        Some(_) => return None,
    };
    let mut any = false;
    for item in items {
        let Canon::Map(i) = item else { return None };
        if matches!(mget(i, "status"), Some(Canon::Str(s)) if ["accepted", "dismissed", "answered"].contains(&s.as_str()))
        {
            any = true;
        }
    }
    Some(any)
}

fn checklist(ctx: &Context) -> Option<J> {
    if !clock_ok(ctx) {
        return None;
    }
    let values = effective_values(ctx)?;
    let connect = connected(ctx)?;
    let watch = watching(ctx)?;
    let task = !crate::acts::task_list(&ctx.store(), &ctx.root.join("work/tasks.yaml"))?.is_empty();
    let goal = has_goal(ctx)?;
    let decide = decided(ctx)?;
    let pm =
        value_truthy(value_of(&values, "pm_slack")) || value_truthy(value_of(&values, "pm_email"));
    let hidden = !value_truthy(value_of(&values, "first_run_checklist"));
    make_dirs(ctx, &["work", "day"])?;
    let marks = [connect, watch, task, goal, decide, pm];
    let done = marks.iter().filter(|d| **d).count() as i64;
    let steps = STEPS
        .iter()
        .zip(marks)
        .map(|((id, title, why, view, command), done)| {
            json::obj(vec![
                ("id", json::s(*id)),
                ("title", json::s(*title)),
                ("why", json::s(*why)),
                ("view", json::s(*view)),
                ("command", json::s(*command)),
                ("done", J::Bool(done)),
            ])
        })
        .collect();
    let total = STEPS.len() as i64;
    Some(json::obj(vec![
        ("steps", J::List(steps)),
        ("done", J::Int(done)),
        ("total", J::Int(total)),
        ("hidden", J::Bool(hidden)),
        ("show", J::Bool(!hidden && done < total)),
    ]))
}

// ---------- /api/time-saved (guards copied from rust24) ----------

pub const BAD_CHECKLIST: &str = "The checklist cannot be built, so check settings.yaml, goals.yaml, work/tasks.yaml, day/inbox.json and day/watch.json with careerbrew data show.";
pub const BAD_TIMING: &str = "Time saved cannot be counted, so check settings.yaml and logs/events.jsonl with careerbrew data show.";

/// An int that converts to a float exactly (|n| < 2^53).
fn small_int(value: &Canon) -> Option<i64> {
    let Canon::Int(n) = value else {
        return None;
    };
    let n: i64 = n.to_string().parse().ok()?;
    (n.abs() < (1_i64 << 53)).then_some(n)
}

/// A plain decimal (`-12`, `7.5`) Python's `float()` and Rust read alike.
fn plain_decimal(text: &str) -> bool {
    let body = text.strip_prefix('-').unwrap_or(text);
    let (whole, frac) = match body.split_once('.') {
        Some((whole, frac)) => (whole, Some(frac)),
        None => (body, None),
    };
    let digits = |part: &str| {
        !part.is_empty() && part.len() <= 15 && part.bytes().all(|b| b.is_ascii_digit())
    };
    digits(whole) && frac.is_none_or(digits)
}

/// A `time_baseline_*` value `time_saved.baseline` reads the same way here.
fn baseline_ok(value: Option<&Canon>) -> bool {
    match value {
        None | Some(Canon::Null | Canon::Bool(_)) => true,
        Some(int @ Canon::Int(_)) => small_int(int).is_some(),
        Some(Canon::Float(f)) => f.is_finite(),
        Some(Canon::Str(text)) => text.is_empty() || plain_decimal(text),
        Some(_) => false,
    }
}

fn leap(year: u32) -> bool {
    year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400))
}

/// `%Y-%m-%dT%H:%M:%SZ` with a real date and time.
fn utc_stamp(text: &str) -> bool {
    let b = text.as_bytes();
    if b.len() != 20
        || b[4] != b'-'
        || b[7] != b'-'
        || b[10] != b'T'
        || b[13] != b':'
        || b[16] != b':'
        || b[19] != b'Z'
    {
        return false;
    }
    let num = |range: std::ops::Range<usize>| -> Option<u32> {
        let part = &text[range];
        if part.bytes().all(|b| b.is_ascii_digit()) {
            part.parse().ok()
        } else {
            None
        }
    };
    let (Some(year), Some(month), Some(day), Some(hour), Some(minute), Some(second)) = (
        num(0..4),
        num(5..7),
        num(8..10),
        num(11..13),
        num(14..16),
        num(17..19),
    ) else {
        return false;
    };
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap(year) => 29,
        2 => 28,
        _ => return false,
    };
    (1971..=9000).contains(&year)
        && (1..=days).contains(&day)
        && hour < 24
        && minute < 60
        && second < 60
}

fn nonfinite_inside(value: &Canon) -> bool {
    match value {
        Canon::Float(f) => !f.is_finite(),
        Canon::List(items) => items.iter().any(nonfinite_inside),
        Canon::Map(pairs) => pairs
            .iter()
            .any(|(k, v)| nonfinite_inside(k) || nonfinite_inside(v)),
        _ => false,
    }
}

fn negative_zero_inside(value: &Canon) -> bool {
    match value {
        Canon::Float(f) => *f == 0.0 && f.is_sign_negative(),
        Canon::List(items) => items.iter().any(negative_zero_inside),
        Canon::Map(pairs) => pairs.iter().any(|(_, v)| negative_zero_inside(v)),
        _ => false,
    }
}

/// One `cli.run` or `web.timing` line both readers read the same way.
fn timed_row_ok(line: &str) -> bool {
    let Ok(row) = careerbrew_vault::json_yaml::json_read(line) else {
        return false;
    };
    let Canon::Map(pairs) = &row else {
        return false;
    };
    if !unique(pairs) || nonfinite_inside(&row) {
        return false;
    }
    let event = match mget(pairs, "event") {
        Some(Canon::Str(event)) => event.as_str(),
        _ => return true,
    };
    if event != "cli.run" && event != "web.timing" {
        return true;
    }
    for key in ["saves", "step"] {
        if matches!(mget(pairs, key), Some(Canon::List(_) | Canon::Map(_))) {
            return false;
        }
    }
    for key in ["ms", "seconds"] {
        if let Some(int @ Canon::Int(_)) = mget(pairs, key) {
            if small_int(int).is_none() {
                return false;
            }
        }
    }
    matches!(mget(pairs, "ts"), Some(Canon::Str(ts)) if utc_stamp(ts))
}

/// The event log, when both readers split it into the same lines and every
/// timed row is safe.
fn event_log_ok(log: &Path) -> Option<()> {
    let meta = match std::fs::symlink_metadata(log) {
        Ok(meta) => meta,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Some(()),
        Err(_) => return None,
    };
    if !meta.is_file() {
        return None;
    }
    let text = String::from_utf8(std::fs::read(log).ok()?).ok()?;
    if text.contains([
        '\r', '\u{b}', '\u{c}', '\u{1c}', '\u{1d}', '\u{1e}', '\u{85}', '\u{2028}', '\u{2029}',
    ]) {
        return None;
    }
    for line in text.split('\n') {
        let timed = line.contains("\"cli.run\"") || line.contains("\"web.timing\"");
        if timed && !timed_row_ok(line) {
            return None;
        }
    }
    Some(())
}

/// A computed value as response JSON; a float prints as Python's `repr`.
fn number_j(value: &Canon) -> Option<J> {
    Some(match value {
        Canon::Null => J::Null,
        Canon::Bool(b) => J::Bool(*b),
        Canon::Int(n) => J::Num(n.to_string()),
        Canon::Float(f) => J::Num(careerbrew_reports::py_repr(*f)),
        Canon::Str(s) => J::Str(s.clone()),
        Canon::List(items) => J::List(items.iter().map(number_j).collect::<Option<_>>()?),
        Canon::Map(pairs) => J::Obj(
            pairs
                .iter()
                .map(|(k, v)| match k {
                    Canon::Str(k) => Some((k.clone(), number_j(v)?)),
                    _ => None,
                })
                .collect::<Option<_>>()?,
        ),
        _ => return None,
    })
}

const CELL: [&str; 7] = [
    "runs",
    "runs_web",
    "runs_cli",
    "opened",
    "minutes_saved",
    "minutes_spent",
    "time",
];

/// `time_saved.compute()`'s dict, in Python's key order.
fn time_saved_order(value: J) -> Option<J> {
    let J::Obj(fields) = order(
        value,
        &[
            "computed",
            "this_week",
            "measured_baselines",
            "baselines",
            "weeks",
            "minutes_saved_total",
            "runs_total",
        ],
    )?
    else {
        return None;
    };
    let mut out = Vec::new();
    for (key, field) in fields {
        let field = match key.as_str() {
            "baselines" => {
                let names: Vec<&str> = careerbrew_reports::time_saved::ACTIONS
                    .iter()
                    .map(|(name, _, _)| *name)
                    .collect();
                let J::Obj(rows) = order(field, &names)? else {
                    return None;
                };
                J::Obj(
                    rows.into_iter()
                        .map(|(k, v)| Some((k, order(v, &["minutes", "kind"])?)))
                        .collect::<Option<_>>()?,
                )
            }
            "weeks" => {
                let J::List(weeks) = field else { return None };
                let mut list = Vec::new();
                for week in weeks {
                    let J::Obj(parts) =
                        order(week, &["week", "start", "runs", "minutes_saved", "actions"])?
                    else {
                        return None;
                    };
                    let mut row = Vec::new();
                    for (k, v) in parts {
                        let v = if k == "actions" {
                            let J::Obj(cells) = v else { return None };
                            J::Obj(
                                cells
                                    .into_iter()
                                    .map(|(a, c)| Some((a, order(c, &CELL)?)))
                                    .collect::<Option<_>>()?,
                            )
                        } else {
                            v
                        };
                        row.push((k, v));
                    }
                    list.push(J::Obj(row));
                }
                J::List(list)
            }
            _ => field,
        };
        out.push((key, field));
    }
    Some(J::Obj(out))
}

fn time_saved(ctx: &Context) -> Option<J> {
    let vault = Context::from_env().ok()?;
    if vault.root != ctx.root {
        return None;
    }
    let settings = careerbrew_vault::settings::read_settings(&ctx.store()).ok()?;
    let settings = match &settings {
        Canon::Map(pairs) if unique(pairs) => pairs.as_slice(),
        Canon::Null => &[],
        _ => return None,
    };
    for (action, _, _) in careerbrew_reports::time_saved::ACTIONS {
        if !baseline_ok(mget(settings, &format!("time_baseline_{action}"))) {
            return None;
        }
    }
    let log = careerbrew_vault::events::log_path(&ctx.root);
    event_log_ok(&log)?;
    make_dirs(ctx, &["logs"])?;
    let value = careerbrew_reports::time_saved::compute(&log).ok()?;
    let data = careerbrew_reports::canon(&value);
    if negative_zero_inside(&data) || nonfinite_inside(&data) {
        return None;
    }
    time_saved_order(number_j(&data)?)
}
