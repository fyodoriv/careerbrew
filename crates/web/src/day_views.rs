//! The day views the native front answers itself (rust-29c, #452).
//!
//! Each view answers exactly like `server.py`, or returns None. None means
//! "not this shape": the front then forwards the request to the Python
//! handler. A view reads every input it needs before it creates a file.
//!
//! Served now:
//! - `GET /api/ping` while no Python handler runs: `{"ok": true, "warm":
//!   "off"}` (no cache warmer runs). With a handler, its warmer state
//!   decides, so the request goes there.
//! - `GET /api/overview`: the machine role, no installed plugin, and the
//!   watcher (`watch.status()`): its stored state and reloads, the lock
//!   probe (it creates `day/watch.lock`, as Python does) and today's result
//!   counts by kind. A plugin lock file, an odd stored shape or a result
//!   row with a kind that is not text keeps Python.
//! - `GET /api/daylog/<YYYY-MM-DD>`: a kept day log, 404 for a day with no
//!   log, 400 for a day Python's `date.fromisoformat` refuses. Other ISO
//!   forms (`20261120`, `2026-W47-5`), an escaped path and the full day log
//!   (`/api/daylog`) keep Python.
//! - `GET /api/inbox`: the open questions in stored order while no item is
//!   dismissed, expired or an open proposal: then every signal weight is
//!   1.0 and nothing needs an explanation, so `groups` and `expired` are
//!   empty.
//! - `POST /api/inbox/<id>/{accept,dismiss,answer,reopen}` and
//!   `POST /api/inbox-group/<id>/{accept,dismiss}`: every refusal (400) of
//!   `day/inbox.py`, with `day/inbox.lock` created exactly when Python
//!   takes that lock. A decision that changes the inbox answers with the
//!   rebuilt day log, so it keeps Python.
use crate::json::{self, J};
use crate::reads::Answer;
use careerbrew_vault::canon::Canon;
use careerbrew_vault::transfer::Context;
use serde_json::Value;
use std::collections::HashSet;
use std::fs::{File, OpenOptions};
use std::os::unix::io::AsRawFd;
use std::path::Path;

type Pairs = Vec<(Canon, Canon)>;

/// Python truthiness of a stored value.
fn falsy(value: &Canon) -> bool {
    match value {
        Canon::Null => true,
        Canon::Bool(b) => !b,
        Canon::Int(n) => n.to_string() == "0",
        Canon::Float(f) => *f == 0.0,
        Canon::Str(s) => s.is_empty(),
        Canon::Date(_) | Canon::DateTime(_) => false,
        Canon::List(items) => items.is_empty(),
        Canon::Map(pairs) => pairs.is_empty(),
    }
}

/// `dict.get(name)` on a JSON object: the last value of a repeated key wins.
fn get<'a>(pairs: &'a [(Canon, Canon)], name: &str) -> Option<&'a Canon> {
    pairs
        .iter()
        .rev()
        .find(|(k, _)| matches!(k, Canon::Str(k) if k == name))
        .map(|(_, v)| v)
}

/// A stored value as response JSON, when Python would print it the same:
/// no float or date, and maps with distinct string keys.
fn plain(value: &Canon) -> Option<J> {
    fn distinct(value: &Canon) -> bool {
        match value {
            Canon::List(items) => items.iter().all(distinct),
            Canon::Map(pairs) => {
                let mut seen = HashSet::new();
                pairs.iter().all(|(k, v)| {
                    matches!(k, Canon::Str(k) if seen.insert(k.clone())) && distinct(v)
                })
            }
            _ => true,
        }
    }
    if !distinct(value) {
        return None;
    }
    crate::views::canon_to_j(value)
}

fn is_str(value: Option<&Canon>, text: &str) -> bool {
    matches!(value, Some(Canon::Str(s)) if s == text)
}

/// `open(path, "a")`: creates the file, as Python's lock and probe do.
fn open_append(path: &Path) -> Option<File> {
    OpenOptions::new()
        .read(true)
        .append(true)
        .create(true)
        .open(path)
        .ok()
}

/// `paths.sub("day", ...)` creates the day folder first.
fn day_dir(ctx: &Context) -> Option<std::path::PathBuf> {
    let dir = ctx.root.join("day");
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir)
}

// ---------- /api/ping ----------

/// `respond` for `/api/ping` with no cache warmer: only while no Python
/// handler runs (its warmer's state is not known here).
pub fn ping_get(no_backend: bool) -> Option<J> {
    no_backend.then(|| json::obj(vec![("ok", J::Bool(true)), ("warm", json::s("off"))]))
}

// ---------- /api/overview ----------

/// `watch.read_state()`: the state and reloads the overview shows.
fn watch_state(ctx: &Context) -> Option<(J, J)> {
    let path = ctx.root.join("day").join("watch.json");
    let off = || Some((json::s("off"), J::Int(0)));
    if !path.exists() {
        return off();
    }
    let value = ctx.store().read_json(&path, Canon::Null, true).ok()?;
    if falsy(&value) {
        return off();
    }
    let Canon::Map(pairs) = &value else {
        return None;
    };
    // `int(st.get("version", 1))` must not raise.
    if !matches!(
        get(pairs, "version"),
        None | Some(Canon::Int(_) | Canon::Bool(_))
    ) {
        return None;
    }
    let state = match get(pairs, "state") {
        None => J::Null,
        Some(v) => plain(v)?,
    };
    let reloads = match get(pairs, "reloads") {
        None => J::Int(0),
        Some(v) => plain(v)?,
    };
    Some((state, reloads))
}

/// `results.summary()`: today's result rows counted by kind, in first-seen order.
fn result_counts(ctx: &Context) -> Option<J> {
    let today = crate::token::local_now(ctx).date_naive();
    let path = ctx.root.join("day").join(format!("{today}.jsonl"));
    let rows = ctx.store().read_jsonl(&path, true).ok()?;
    let mut counts: Vec<(String, i64)> = Vec::new();
    for row in &rows {
        let Canon::Map(pairs) = row else {
            return None;
        };
        let kind = match get(pairs, "kind") {
            None => "other".to_owned(),
            Some(Canon::Str(s)) => s.clone(),
            Some(_) => return None,
        };
        match counts.iter_mut().find(|(k, _)| *k == kind) {
            Some((_, n)) => *n += 1,
            None => counts.push((kind, 1)),
        }
    }
    Some(J::Obj(
        counts.into_iter().map(|(k, n)| (k, J::Int(n))).collect(),
    ))
}

/// `machine.role()`: `info().get("role", "personal")`.
fn role(ctx: &Context) -> Option<J> {
    let info = ctx
        .store()
        .read_yaml(&ctx.root.join("machine.yaml"), Canon::Null, true)
        .ok()?;
    if falsy(&info) {
        return Some(json::s("personal"));
    }
    let Canon::Map(pairs) = &info else {
        return None;
    };
    match get(pairs, "role") {
        None => Some(json::s("personal")),
        Some(v) => plain(v),
    }
}

/// `watch.running()`: a shared, non-blocking probe of the watcher's lock.
fn watcher_running(ctx: &Context) -> Option<bool> {
    let file = open_append(&day_dir(ctx)?.join("watch.lock"))?;
    let fd = file.as_raw_fd();
    // SAFETY: `fd` is an open descriptor owned by `file` for this whole call.
    if unsafe { libc::flock(fd, libc::LOCK_SH | libc::LOCK_NB) } == 0 {
        // SAFETY: as above; this releases the probe's own shared lock.
        unsafe { libc::flock(fd, libc::LOCK_UN) };
        return Some(false);
    }
    let error = std::io::Error::last_os_error();
    (error.raw_os_error() == Some(libc::EWOULDBLOCK)).then_some(true)
}

/// `server.overview()`.
pub fn overview_get(ctx: &Context) -> Option<J> {
    if ctx.root.join("plugins.lock.json").exists() {
        return None;
    }
    let (state, reloads) = watch_state(ctx)?;
    let today = result_counts(ctx)?;
    let cursors = ctx.root.join("day").join("cursors.json");
    if cursors.exists() {
        ctx.store().read_json(&cursors, Canon::Null, true).ok()?;
    }
    let role = role(ctx)?;
    let running = watcher_running(ctx)?;
    Some(json::obj(vec![
        ("role", role),
        ("plugins", J::List(Vec::new())),
        (
            "watcher",
            json::obj(vec![
                ("state", state),
                ("running", J::Bool(running)),
                ("reloads", reloads),
                ("today", today),
            ]),
        ),
    ]))
}

// ---------- /api/daylog/<day> ----------

const BAD_DAY: &str = "use a date like 2026-10-20";

/// `daylog_view(day)` for one kept day.
pub fn daylog_day_get(ctx: &Context, day: &str) -> Option<Answer> {
    if day.is_empty() || day.contains('%') {
        return None;
    }
    let bad = || Some(Err((400, BAD_DAY.to_owned())));
    // `date.fromisoformat` reads only digits, `W` and `-`.
    if !day
        .chars()
        .all(|c| c.is_ascii_digit() || c == 'W' || c == '-')
    {
        return bad();
    }
    let b = day.as_bytes();
    let shaped = b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b.iter()
            .enumerate()
            .all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit());
    if !shaped {
        return None;
    }
    match chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d") {
        Ok(d) if chrono::Datelike::year(&d) >= 1 => {}
        _ => return bad(),
    }
    let path = day_dir(ctx)?.join(format!("log-{day}.md"));
    match ctx.store().read_text(&path, None, true).ok()? {
        None => Some(Err((404, format!("no log kept for {day}")))),
        Some(text) => Some(Ok(json::obj(vec![
            ("day", json::s(day)),
            ("markdown", json::s(text)),
        ]))),
    }
}

// ---------- /api/inbox ----------

/// `inbox.load()`: the stored items, each a JSON object.
fn load_items(ctx: &Context) -> Option<Vec<Pairs>> {
    let value = ctx
        .store()
        .read_json(&ctx.root.join("day").join("inbox.json"), Canon::Null, true)
        .ok()?;
    if falsy(&value) {
        return Some(Vec::new());
    }
    let Canon::Map(pairs) = &value else {
        return None;
    };
    let items = match get(pairs, "items") {
        None => return Some(Vec::new()),
        Some(Canon::List(items)) => items,
        Some(_) => return None,
    };
    items
        .iter()
        .map(|item| match item {
            Canon::Map(pairs) => Some(pairs.clone()),
            _ => None,
        })
        .collect()
}

/// `inbox.open_items()` while every weight is 1.0 and no open item is a
/// proposal: the open questions in stored order. None for any item shape
/// that would weigh, group, explain or fail differently.
fn open_questions(ctx: &Context, items: &[Pairs]) -> Option<Vec<Pairs>> {
    if ctx.root.join("day").join("signal-resets.json").exists() {
        return None;
    }
    let mut out = Vec::new();
    for item in items {
        let status = get(item, "status")?;
        if is_str(Some(status), "dismissed") || is_str(Some(status), "expired") {
            return None;
        }
        // `signals.source` reads `data` as a mapping.
        if !matches!(get(item, "data"), None | Some(Canon::Map(_))) && !falsy(get(item, "data")?) {
            return None;
        }
        if !is_str(Some(status), "open") {
            continue;
        }
        if !matches!(get(item, "type"), Some(Canon::Str(t)) if t != "proposal") {
            return None;
        }
        if get(item, "group").is_some_and(|g| !falsy(g)) {
            return None;
        }
        out.push(item.clone());
    }
    Some(out)
}

/// `inbox.view()` with no proposal, expired item or dismissal.
pub fn inbox_get(ctx: &Context) -> Option<J> {
    let items = load_items(ctx)?;
    let open = open_questions(ctx, &items)?;
    let inbox = open
        .iter()
        .map(|pairs| plain(&Canon::Map(pairs.clone())))
        .collect::<Option<Vec<_>>>()?;
    Some(json::obj(vec![
        ("inbox", J::List(inbox)),
        ("groups", J::List(Vec::new())),
        ("expired", J::List(Vec::new())),
    ]))
}

// ---------- POST /api/inbox/... and /api/inbox-group/... ----------

fn refuse(message: String) -> Option<Answer> {
    Some(Err((400, message)))
}

/// `inbox._locked()`: `day/inbox.lock`, held while `read` runs.
fn locked<T>(ctx: &Context, read: impl FnOnce() -> Option<T>) -> Option<T> {
    let file = open_append(&day_dir(ctx)?.join("inbox.lock"))?;
    let fd = file.as_raw_fd();
    // SAFETY: `fd` is an open descriptor owned by `file` for this whole call.
    if unsafe { libc::flock(fd, libc::LOCK_EX) } != 0 {
        return None;
    }
    let out = read();
    // SAFETY: as above; this releases the lock taken just before.
    unsafe { libc::flock(fd, libc::LOCK_UN) };
    out
}

/// Python whitespace for `str.split()`.
fn py_space(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

/// `server.post` for the inbox routes: a refusal, or None to forward.
pub fn inbox_post(ctx: &Context, path: &str, body: &Value) -> Option<Answer> {
    let body = body.as_object()?;
    let action = path.rsplit('/').next()?;
    let raw = path.split('/').nth(3)?;
    // `unquote` and a byte outside ASCII keep Python's own decoding.
    if raw.contains('%') || !raw.is_ascii() {
        return None;
    }
    let id = raw.to_owned();
    if path.starts_with("/api/inbox/")
        && matches!(action, "accept" | "dismiss" | "answer" | "reopen")
    {
        return item_post(ctx, &id, action, body);
    }
    if path.starts_with("/api/inbox-group/") && matches!(action, "accept" | "dismiss") {
        return group_post(ctx, &id, action, body);
    }
    None
}

fn unknown(id: &str) -> Option<Answer> {
    refuse(format!("unknown item {id} (see `careerbrew day inbox`)"))
}

fn item_post(
    ctx: &Context,
    id: &str,
    action: &str,
    body: &serde_json::Map<String, Value>,
) -> Option<Answer> {
    if action == "answer" {
        // `" ".join(str(body.get("text", "")).split())` must not be empty.
        let empty = match body.get("text") {
            None => true,
            Some(Value::String(text)) => text.chars().all(py_space),
            Some(_) => false,
        };
        if empty {
            return refuse("give an answer".to_owned());
        }
    }
    let items = locked(ctx, || load_items(ctx))?;
    // `_find` and `reopen` read `i["id"]` of each item up to the match.
    let mut found = None;
    for item in &items {
        let item_id = get(item, "id")?;
        if is_str(Some(item_id), id) {
            found = Some(item);
            break;
        }
    }
    let Some(item) = found else {
        return unknown(id);
    };
    let Some(Canon::Str(status)) = get(item, "status") else {
        return None;
    };
    if action == "reopen" {
        if status == "expired" {
            return None;
        }
        return refuse(format!(
            "{id} is {status}: only a suggestion careerbrew hid as done elsewhere comes back"
        ));
    }
    if status != "open" {
        return refuse(format!("{id} is already {status}"));
    }
    let Some(Canon::Str(kind)) = get(item, "type") else {
        return None;
    };
    match action {
        "accept" if kind != "proposal" => refuse(format!(
            "{id} is a question: answer it with `careerbrew day answer {id} \"...\"`"
        )),
        "answer" if kind != "question" => {
            refuse(format!("{id} is a proposal: accept or dismiss it"))
        }
        // A decision that changes the inbox: Python answers it.
        _ => None,
    }
}

fn group_post(
    ctx: &Context,
    id: &str,
    action: &str,
    body: &serde_json::Map<String, Value>,
) -> Option<Answer> {
    if body.get("yes") != Some(&Value::Bool(true)) {
        return refuse(format!(
            "{action} all decides every suggestion of the group: confirm it (send yes: true)"
        ));
    }
    let ids_ok = matches!(
        body.get("ids"),
        Some(Value::Array(ids)) if !ids.is_empty() && ids.iter().all(Value::is_string)
    );
    if !ids_ok {
        return refuse(format!(
            "{action} all decides the suggestions you confirmed: send their ids (the group's ids)"
        ));
    }
    // With no open proposal no item carries a group, so the group is unknown.
    locked(ctx, || open_questions(ctx, &load_items(ctx)?))?;
    refuse(format!("unknown group {id} (see `careerbrew day inbox`)"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn python_truthiness() {
        assert!(falsy(&Canon::Null));
        assert!(falsy(&Canon::Map(Vec::new())));
        assert!(falsy(&Canon::Str(String::new())));
        assert!(!falsy(&Canon::Str("x".into())));
        assert!(!falsy(&Canon::Bool(true)));
    }

    #[test]
    fn repeated_keys_are_not_plain() {
        let k = || Canon::Str("a".into());
        let twice = Canon::Map(vec![(k(), Canon::Null), (k(), Canon::Null)]);
        assert!(plain(&twice).is_none());
        assert!(plain(&Canon::Map(vec![(k(), Canon::Null)])).is_some());
        assert!(plain(&Canon::Float(1.5)).is_none());
    }

    #[test]
    fn ping_answers_only_with_no_handler() {
        assert!(ping_get(false).is_none());
        assert_eq!(
            json::dumps(&ping_get(true).unwrap()),
            "{\"ok\": true, \"warm\": \"off\"}"
        );
    }

    #[test]
    fn python_whitespace() {
        assert!(" \t\u{1f}\u{a0}".chars().all(py_space));
        assert!(!"a".chars().all(py_space));
    }
}
