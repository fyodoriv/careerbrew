//! The day views the native front answers itself (rust-29c, #452).
//!
//! Each view answers exactly like `server.py`, or returns None. None means
//! "not this shape": the front then forwards the request to the Python
//! handler. A view reads every input it needs before it creates a file.
//!
//! Served now:
//! - `GET /api/overview`: the machine role, no installed plugin, and the
//!   watcher (`watch.status()`): its stored state and reloads, the lock
//!   probe (it creates `day/watch.lock`, as Python does) and today's result
//!   counts by kind. A plugin lock file, an odd stored shape or a result
//!   row with a kind that is not text keeps Python.
//! - `GET /api/daylog/<YYYY-MM-DD>`: a kept day log, 404 for a day with no
//!   log, 400 for a day Python's `date.fromisoformat` refuses. Other ISO
//!   forms (`20261120`, `2026-W47-5`) and an escaped path keep Python.
//! - `GET /api/daylog` (#1368): see `daylog_get`.
//!
//! - `GET /api/inbox` (#1255): `inbox.view()` from `careerbrew_day::inbox`,
//!   with no installed plugin.
//!
//! Still Python: `/api/ping` (the warmer state lives in the Python cache),
//! `/api/today`, `/api/week` and every inbox decision (it
//! answers with the rebuilt day log).
use crate::json::{self, J};
use crate::reads::Answer;
use careerbrew_vault::canon::Canon;
use careerbrew_vault::transfer::Context;
use std::collections::HashSet;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::os::unix::io::AsRawFd;
use std::path::Path;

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

/// `server.inbox_view()`.
pub fn inbox_get(ctx: &Context) -> Option<J> {
    if ctx.root.join("plugins.lock.json").exists() {
        return None;
    }
    let now = crate::token::local_now(ctx).with_timezone(&chrono::Utc);
    let view = careerbrew_day::inbox::view(&ctx.store(), &ctx.root, now).ok()?;
    crate::views::canon_to_j(&view)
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

// ---------- /api/daylog ----------

/// `daylog_view()`, today's log rebuilt. The planner loader is in the CLI, so
/// the `careerbrew-native` beside this binary builds it. None (no such binary,
/// or it refuses) hands the request to Python.
pub(crate) fn daylog_get(ctx: &Context) -> Option<Vec<u8>> {
    let native = std::env::current_exe()
        .ok()?
        .with_file_name("careerbrew-native");
    let out = std::process::Command::new(native)
        .arg("__web-daylog")
        .env("CAREERBREW_HOME", &ctx.root)
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    out.status.success().then_some(out.stdout)
}

/// `POST /api/inbox/*` and `/api/inbox-group/*`, by the `careerbrew-native`
/// beside this binary. None (no such binary, or it refuses) hands the request
/// to Python. Any other failure may have written, so it answers 500.
pub(crate) fn inbox_post(ctx: &Context, path: &str, body: &str) -> Option<Answer> {
    let native = std::env::current_exe()
        .ok()?
        .with_file_name("careerbrew-native");
    let mut child = std::process::Command::new(native)
        .args(["__web-inbox", path])
        .env("CAREERBREW_HOME", &ctx.root)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .ok()?;
    // The text goes through stdin, so `ps` never shows it. The child reads all
    // of it before anything else: a failed write means nothing was decided.
    let sent = child
        .stdin
        .take()
        .is_some_and(|mut pipe| pipe.write_all(body.as_bytes()).is_ok());
    if !sent {
        let _ = child.kill();
        let _ = child.wait();
        return None;
    }
    inbox_answer(child.wait_with_output())
}

/// What the finished child says. It read the whole body, so it may have
/// written: only its own refusal forwards, and a lost answer is an error.
pub fn inbox_answer(out: std::io::Result<std::process::Output>) -> Option<Answer> {
    let lost = || {
        Some(Err((
            500,
            "the inbox command failed; check it before you repeat it".into(),
        )))
    };
    let Ok(out) = out else {
        return lost();
    };
    // `careerbrew_cli::UNSUPPORTED`: refused before any write.
    if out.status.code() == Some(64) {
        return None;
    }
    let answer = out
        .status
        .success()
        .then(|| String::from_utf8(out.stdout).ok())
        .flatten()
        .and_then(|text| {
            let (status, rest) = text.split_once('\n')?;
            Some((status.parse::<u16>().ok()?, rest.to_owned()))
        });
    Some(match answer {
        Some((200, body)) => Ok(J::Raw(body)),
        Some(error) => Err(error),
        None => return lost(),
    })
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
