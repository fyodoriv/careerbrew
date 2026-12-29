//! The one work-day watch loop (`workday/watch.py`): loop records, the
//! measured interval, input fingerprints, one locked pass and turn-start
//! catch-up.
//!
//! The pass lock `day/.loop.lock` is held for the whole pass and is never
//! waited on: a second pass returns `skipped` at once. Every change of
//! `day/loops.json` reads, changes and writes it under `day/.loops.json.lock`.
//! The plan's steps, the live-feed cycle result, the pass clock and the
//! cycle runner are supplied by the caller (`PassInputs`).

use crate::{
    digest16, emit, end, error, field, gate, iso_day, iso_micros, iso_minutes, iso_seconds, now,
    parse_date, parse_iso, read_json, text, today, write_json, Result,
};
use chrono::{DateTime, Duration, FixedOffset, Timelike};
use regex::Regex;
use serde_json::{json, Map, Value};
use std::fs::{File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};

pub const FACTOR: f64 = 1.2;
pub const WINDOW: usize = 10;
pub const DEFAULT_SECONDS: i64 = 300;
pub const MIN_SECONDS: i64 = 60;
/// The lower limit for a pass an agent re-arms (`work_loop_min_seconds`, #57).
pub const AGENT_MIN_SECONDS: i64 = 600;
pub const MAX_SECONDS: i64 = 3600;
pub const OWNED: &[&str] = &["watch", "live-feed", "day-watcher"];
pub const KINDS: &[&str] = &[
    "watch",
    "live-feed",
    "day-watcher",
    "cron",
    "monitor",
    "agent",
    "session",
];
pub const SELF_ID: &str = "day-loop";
pub const LIVE_ID: &str = "live-feed";
pub const WATCHER_ID: &str = "day-watcher";
pub const SKIP_ENV: &str = "CAREERBREW_WATCH_PHASE";
const STATE: &str = "day/loops.json";
const INVALID: &str = "saved loop records are invalid; repair the loop store before continuing";

fn watch_error(message: impl Into<String>) -> crate::ProjectError {
    error("WatchError", message)
}

pub fn lock_path(root: &Path) -> PathBuf {
    root.join("day/.loop.lock")
}

fn stamp() -> String {
    iso_minutes(&now())
}

fn today_text() -> String {
    iso_day(today())
}

/// Seconds until the next pass: `FACTOR` times the median measured pass.
pub fn interval(seconds: &[f64]) -> i64 {
    if seconds.is_empty() {
        return DEFAULT_SECONDS;
    }
    let window = &seconds[seconds.len().saturating_sub(WINDOW)..];
    let mut sorted = window.to_vec();
    sorted.sort_by(f64::total_cmp);
    let n = sorted.len();
    let median = if n % 2 == 1 {
        sorted[n / 2]
    } else {
        (sorted[n / 2 - 1] + sorted[n / 2]) / 2.0
    };
    ((FACTOR * median).ceil() as i64).clamp(MIN_SECONDS, MAX_SECONDS)
}

fn passes_of(state: &Value) -> Vec<f64> {
    state["passes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_f64)
        .collect()
}

fn ensure_day_dir(root: &Path) -> Result<()> {
    std::fs::create_dir_all(root.join("day"))?;
    Ok(())
}

/// The loop store, validated like Python's `_load`.
pub fn load(root: &Path) -> Result<Value> {
    ensure_day_dir(root)?;
    let mut state = read_json(root, STATE, json!({}))?;
    let Some(object) = state.as_object() else {
        return Err(watch_error(INVALID));
    };
    if !object.get("passes").is_none_or(Value::is_array)
        || !object.get("inputs").is_none_or(Value::is_object)
        || !object.get("loops").is_none_or(Value::is_array)
    {
        return Err(watch_error(INVALID));
    }
    let loops = object
        .get("loops")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if loops.iter().any(|row| invalid_loop_key(row).is_some()) {
        return Err(watch_error(INVALID));
    }
    let object = state.as_object_mut().expect("object");
    object.entry("passes").or_insert_with(|| json!([]));
    object.entry("inputs").or_insert_with(|| json!({}));
    object.entry("loops").or_insert_with(|| json!([]));
    Ok(state)
}

/// The first invalid field, using only schema names in diagnostics.
pub fn invalid_loop_key(row: &Value) -> Option<&'static str> {
    if !row.is_object() {
        return Some("loops");
    }
    if !row["id"].as_str().is_some_and(|id| !id.is_empty()) {
        return Some("id");
    }
    if !row["kind"]
        .as_str()
        .is_some_and(|kind| KINDS.contains(&kind))
    {
        return Some("kind");
    }
    if !row["step"].is_string() {
        return Some("step");
    }
    if row["started"].as_str().and_then(parse_iso).is_none() {
        return Some("started");
    }
    if row["day"].as_str().and_then(parse_date).is_none() {
        return Some("day");
    }
    if !row["stopped"]
        .as_str()
        .is_some_and(|s| s.is_empty() || parse_iso(s).is_some())
    {
        return Some("stopped");
    }
    None
}

fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
    }
}

/// Read, change and write the loop store under its write lock (Python's `_changing`).
/// The store is saved even when `f` returns early with a value, like the context manager.
pub fn changing<T>(root: &Path, f: impl FnOnce(&mut Value) -> Result<T>) -> Result<T> {
    ensure_day_dir(root)?;
    careerbrew_vault::lock::with_lock(&root.join(STATE), || {
        let mut state = load(root)?;
        let out = f(&mut state)?;
        write_json(root, STATE, &state)?;
        Ok(out)
    })?
}

fn loops_mut(state: &mut Value) -> &mut Vec<Value> {
    state["loops"].as_array_mut().expect("validated loops")
}

fn running(state: &Value) -> Vec<Value> {
    state["loops"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|lp| !field(lp, "stopped").is_some_and(truthy))
        .cloned()
        .collect()
}

fn record(state: &mut Value, kind: &str, loop_id: &str, step: &str) {
    let today = today_text();
    for lp in loops_mut(state).iter_mut() {
        let day = field(lp, "day").map_or_else(|| today.clone(), |d| text(Some(d)));
        if text(field(lp, "id")) == loop_id
            && !field(lp, "stopped").is_some_and(truthy)
            && OWNED.contains(&kind)
            && day < today
        {
            lp["stopped"] = json!(stamp());
        }
    }
    if running(state)
        .iter()
        .any(|lp| text(field(lp, "id")) == loop_id)
    {
        return;
    }
    loops_mut(state).push(json!({
        "kind": kind, "id": loop_id, "step": step, "day": today,
        "started": stamp(), "stopped": "",
    }));
}

/// Date a running loop today: the user added it again, so `day start` leaves
/// it (#57). Apart from `add`, so that `add` keeps the recorded answers.
pub fn renew(root: &Path, loop_id: &str) -> Result<()> {
    changing(root, |state| {
        for lp in loops_mut(state).iter_mut() {
            if text(field(lp, "id")) == loop_id && !field(lp, "stopped").is_some_and(truthy) {
                lp["day"] = json!(today_text());
            }
        }
        Ok(())
    })
}

fn stop_id(state: &mut Value, loop_id: &str) -> i64 {
    let mut n = 0;
    for lp in loops_mut(state).iter_mut() {
        if text(field(lp, "id")) == loop_id && !field(lp, "stopped").is_some_and(truthy) {
            lp["stopped"] = json!(stamp());
            n += 1;
        }
    }
    n
}

fn ensure_session(state: &mut Value, loop_id: &str, session_record: &str) -> Result<()> {
    let same = running(state)
        .into_iter()
        .filter(|lp| text(field(lp, "id")) == loop_id)
        .collect::<Vec<_>>();
    if same.iter().any(|lp| {
        text(field(lp, "kind")) != "session" || text(field(lp, "session_record")) != session_record
    }) {
        return Err(watch_error("session loop id conflicts with another running loop; resolve that loop before continuing"));
    }
    if same.is_empty() {
        loops_mut(state).push(json!({
            "kind": "session", "id": loop_id, "step": "", "day": today_text(),
            "started": stamp(), "stopped": "", "session_record": session_record,
        }));
    }
    Ok(())
}

pub fn loop_id_ok(value: &str) -> bool {
    // Python's regex accepts a final newline after the tool ID.
    let value = value.strip_suffix('\n').unwrap_or(value);
    Regex::new(r"^[A-Za-z0-9][A-Za-z0-9._:-]{0,63}$")
        .expect("loop id")
        .is_match(value)
}

fn py_repr_prefix(value: &str, limit: usize, terms: &[String]) -> String {
    careerbrew_policy::approvals::py_repr(&careerbrew_policy::outputs::cut(value, limit, terms))
}

/// Record a loop the agent started, so end of day can check it stopped.
pub fn add(
    root: &Path,
    kind: &str,
    loop_id: &str,
    step: &str,
    session_record: &str,
) -> Result<Value> {
    let terms = careerbrew_setup::redaction::terms_for_print(root).map_err(watch_error)?;
    if !KINDS.contains(&kind) {
        return Err(watch_error(format!(
            "loop kind {}: use one of {}",
            py_repr_prefix(kind, 20, &terms),
            KINDS.join(", ")
        )));
    }
    if !loop_id_ok(loop_id) {
        return Err(watch_error(format!(
            "loop id {}: use the tool's own id, 1 to 64 letters, digits, . _ : - (no spaces)",
            py_repr_prefix(loop_id, 40, &terms)
        )));
    }
    let step = if step.is_empty() {
        String::new()
    } else {
        careerbrew_workday::steps::normalize(step)?
    };
    changing(root, |state| {
        if session_record.is_empty() {
            record(state, kind, loop_id, &step);
            Ok(())
        } else {
            ensure_session(state, loop_id, session_record)
        }
    })?;
    emit(
        root,
        "workday.loop",
        json!({"status": "added", "kind_owned": OWNED.contains(&kind)}),
    )?;
    Ok(json!({"kind": kind, "id": loop_id, "step": step}))
}

/// Mark a loop stopped after the agent stopped it with its own tool.
pub fn stop(root: &Path, loop_id: &str, session_record: &str, missing_ok: bool) -> Result<Value> {
    let terms = careerbrew_setup::redaction::terms_for_print(root).map_err(watch_error)?;
    let n = changing(root, |state| {
        if session_record.is_empty() {
            return Ok(stop_id(state, loop_id));
        }
        let at = stamp();
        let mut n = 0;
        for lp in loops_mut(state).iter_mut() {
            if !field(lp, "stopped").is_some_and(truthy)
                && text(field(lp, "id")) == loop_id
                && text(field(lp, "kind")) == "session"
                && text(field(lp, "session_record")) == session_record
            {
                lp["stopped"] = json!(at);
                n += 1;
            }
        }
        Ok(n)
    })?;
    if n == 0 && !missing_ok {
        return Err(watch_error(format!(
            "no running loop has id {} (careerbrew day loop status lists them)",
            py_repr_prefix(loop_id, 40, &terms)
        )));
    }
    Ok(json!({"id": loop_id, "stopped": n}))
}

/// The day watcher to stop. An idle one stays locked out until the off record
/// is saved. A live one is told and waited for, as Python's `day_watch.stop` does.
struct Watcher {
    idle: Option<(File, File)>,
    state: Value,
}

fn open_day_file(root: &Path, name: &str) -> Result<File> {
    Ok(OpenOptions::new()
        .read(true)
        .append(true)
        .create(true)
        .open(root.join(name))?)
}

/// `watch.read_state()`: an older record gets the version 2 fields.
fn watcher_state(root: &Path) -> Result<Value> {
    let mut state = read_json(root, "day/watch.json", json!({}))?;
    if !state.is_object() {
        return Err(error("NotPorted", "invalid watcher state"));
    }
    let version = match state.get("version") {
        None => 1,
        Some(v) => v
            .as_i64()
            .ok_or_else(|| error("NotPorted", "invalid watcher version"))?,
    };
    if version < 2 {
        let fields = state.as_object_mut().expect("checked object");
        fields.entry("reloads").or_insert(json!(0));
        fields.entry("cpu_history").or_insert(json!([]));
        state["version"] = json!(2);
    }
    Ok(state)
}

/// How long `day_watch.stop` waits for a signalled watcher.
const WATCHER_STOP_WAIT: std::time::Duration = std::time::Duration::from_secs(10);

impl Watcher {
    fn prepare(root: &Path) -> Result<Self> {
        if root.join(LOOP_LOCK).is_dir() {
            return Err(error("NotPorted", "the watcher loop file is a folder"));
        }
        let probe = open_day_file(root, "day/watch.lock")?;
        let idle = match probe.try_lock_shared() {
            Ok(()) => {
                let state_lock = open_day_file(root, "day/watch.state.lock")?;
                state_lock.lock()?;
                Some((probe, state_lock))
            }
            Err(std::fs::TryLockError::WouldBlock) => None,
            Err(e) => return Err(error("NotPorted", e.to_string())),
        };
        let state = watcher_state(root)?;
        Ok(Self { idle, state })
    }

    fn stop(mut self, root: &Path) -> Result<()> {
        if self.idle.is_some() {
            self.state["state"] = json!("off");
            return write_json(root, "day/watch.json", &self.state);
        }
        {
            // The live watcher updates its state under this lock too.
            let state_lock = open_day_file(root, "day/watch.state.lock")?;
            state_lock.lock()?;
            let mut state = watcher_state(root)?;
            state["state"] = json!("off");
            write_json(root, "day/watch.json", &state)?;
        }
        signal_loop(root, |pid| {
            // SAFETY: kill only sends a signal; `pid` is positive, so no group.
            let _ = unsafe { libc::kill(pid, libc::SIGTERM) };
        });
        let deadline = std::time::Instant::now() + WATCHER_STOP_WAIT;
        while day_watcher_running(root)? && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        Ok(())
    }
}

/// Refuses, before any write, a state that `end_loops` cannot stop.
pub fn can_end_loops(root: &Path) -> Result<()> {
    let state = load(root)?;
    let owned = |kind: &str| {
        state["loops"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|lp| lp["kind"] == kind && !field(lp, "stopped").is_some_and(truthy))
    };
    if owned("live-feed") && !read_json(root, "work/live/state.json", json!({}))?.is_object() {
        return Err(error("NotPorted", "invalid live state"));
    }
    // A pass records a running watcher itself, so check its record either way.
    if root.join("day/watch.json").exists() {
        watcher_state(root)?;
    }
    if root.join(LOOP_LOCK).is_dir() {
        return Err(error("NotPorted", "the watcher loop file is a folder"));
    }
    Ok(())
}

/// End of day: stop every loop careerbrew owns, and list the ones only the agent can stop.
pub fn end_loops(root: &Path) -> Result<Value> {
    end_loops_checked(root, |_| true)
}

/// Validate the session snapshot under its lock, before changing either store.
pub fn end_loops_checked(root: &Path, validate: impl FnOnce(&Value) -> bool) -> Result<Value> {
    let (owned, left, watcher) = careerbrew_sessions::sessions::changing(root, |sessions| {
        if !validate(sessions) {
            return Err(error("NotPorted", "session records need Python validation"));
        }
        changing(root, |state| {
            let owned = running(state)
                .into_iter()
                .filter(|lp| OWNED.contains(&text(field(lp, "kind")).as_str()))
                .collect::<Vec<_>>();
            // Decide whether this invocation owns shutdown before mutating the records.
            let watcher = if owned.iter().any(|lp| lp["kind"] == "day-watcher") {
                Some(Watcher::prepare(root)?)
            } else {
                None
            };
            if owned.iter().any(|lp| lp["kind"] == "live-feed")
                && !read_json(root, "work/live/state.json", json!({}))?.is_object()
            {
                return Err(error("NotPorted", "invalid live state"));
            }
            state["ended"] = json!(stamp());
            for lp in &owned {
                stop_id(state, &text(field(lp, "id")));
            }
            let mut left = running(state);
            for session in sessions["sessions"].as_array().into_iter().flatten() {
                let record = text(field(session, "record_id"));
                let id = text(field(session, "id"));
                let listed = left.iter().any(|lp| {
                    text(field(lp, "kind")) == "session"
                        && text(field(lp, "id")) == id
                        && text(field(lp, "session_record")) == record
                        && !record.is_empty()
                });
                if !field(session, "ended").is_some_and(truthy) && !listed {
                    left.push(json!({
                        "kind": "session", "id": id, "step": "",
                        "started": text(field(session, "started")), "day": text(field(session, "day")),
                    }));
                }
            }
            // The stopped records as Python returns them: the stored records after the stop.
            let owned_after = owned
                .iter()
                .map(|lp| {
                    let mut lp = lp.clone();
                    lp["stopped"] = json!(stamp());
                    lp
                })
                .collect::<Vec<_>>();
            Ok((owned_after, left, watcher))
        })
    })?;
    if owned.iter().any(|lp| lp["kind"] == "live-feed") {
        careerbrew_live::live::stop(root).map_err(|_| watch_error("could not stop live feed"))?;
    }
    if let Some(watcher) = watcher {
        watcher.stop(root)?;
    }
    emit(
        root,
        "workday.loop",
        json!({"status": "ended", "stopped": owned.len(), "left": left.len()}),
    )?;
    Ok(json!({"stopped": owned, "running": left}))
}

// ---------- inputs ----------

fn expand_user(target: &str) -> PathBuf {
    if target == "~" || target.starts_with("~/") {
        if let Ok(home) = std::env::var("HOME") {
            return PathBuf::from(format!("{home}{}", &target[1..]));
        }
    }
    PathBuf::from(target)
}

fn live_state(root: &Path) -> Result<Value> {
    std::fs::create_dir_all(root.join("work/live"))?;
    let mut state = read_json(root, "work/live/state.json", json!({}))?;
    if !state.is_object() {
        state = json!({});
    }
    let object = state.as_object_mut().expect("object");
    object.entry("running").or_insert(json!(false));
    object.entry("cursors").or_insert(json!({}));
    object.entry("seen").or_insert(json!({}));
    Ok(state)
}

fn python_str(value: Option<&Value>) -> String {
    match value {
        None => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Bool(true)) => "True".into(),
        Some(Value::Bool(false)) => "False".into(),
        Some(Value::Null) => "None".into(),
        Some(other) => other.to_string(),
    }
}

fn git_output(repo: &Path, args: &[&str]) -> Option<(bool, String)> {
    use std::process::{Command, Stdio};
    let mut child = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let done = careerbrew_vault::capture::read_within(&mut child, deadline).ok()??;
    let text = String::from_utf8(done.stdout).unwrap_or_default();
    Some((done.status.success(), text))
}

fn input_digest(root: &Path, item: &str) -> Result<String> {
    let (kind, target) = item.split_once(':').unwrap_or((item, ""));
    if kind == "file" {
        return Ok(match std::fs::metadata(expand_user(target)) {
            Ok(meta) => {
                use std::os::unix::fs::MetadataExt;
                let ns = meta.mtime() as i128 * 1_000_000_000 + meta.mtime_nsec() as i128;
                format!("{}:{ns}", meta.len())
            }
            Err(_) => "missing".into(),
        });
    }
    if kind == "repo" {
        let repo = expand_user(target);
        let refs = git_output(
            &repo,
            &[
                "for-each-ref",
                "--format=%(refname) %(objectname)",
                "refs/heads",
                "refs/remotes",
            ],
        );
        let head = git_output(&repo, &["rev-parse", "HEAD"]);
        return Ok(match (refs, head) {
            (Some((true, refs)), Some((_, head))) => digest16(&(refs + &head)),
            (Some(_), Some(_)) => "unreadable".into(),
            _ => "unreadable".into(),
        });
    }
    let live = live_state(root)?;
    Ok(format!(
        "{}|{}",
        python_str(live["cursors"].get(target)),
        python_str(live["seen"].get(target))
    ))
}

/// One digest of a step's watch inputs (ids and sizes only, never content).
pub fn fingerprint(root: &Path, inputs: &[String]) -> Result<String> {
    let mut lines = Vec::new();
    for item in inputs {
        lines.push(format!("{item}={}", input_digest(root, item)?));
    }
    Ok(digest16(&lines.join("\n")))
}

// ---------- the pass lock ----------

/// The pass lock: `Some(handle)` when this pass holds it, `None` at once when another pass runs.
pub fn try_pass_lock(root: &Path) -> Result<Option<File>> {
    ensure_day_dir(root)?;
    let handle = OpenOptions::new()
        .read(true)
        .append(true)
        .create(true)
        .open(lock_path(root))?;
    match handle.try_lock() {
        Ok(()) => Ok(Some(handle)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(e)) => Err(e.into()),
    }
}

/// The watcher loop's pid, in a file that only the loop keeps locked: no
/// child gets it, so it is free once the loop is dead (#1498).
pub const LOOP_LOCK: &str = "day/watch.loop.lock";

/// A `day loop run` holds this file shared for its life. It is not the `day`
/// folder: day records are saved under an exclusive lock on that (#3298).
const RUN_LOCK: &str = "day/watch.run.lock";

/// `LOOP_LOCK`, `RUN_LOCK`, or the `watch.loop.<pid>.lock` it is made from, which a
/// crash can leave behind. Neither holds user data.
pub fn is_loop_file(rel: &str) -> bool {
    rel == LOOP_LOCK
        || rel == RUN_LOCK
        || rel
            .strip_prefix("day/watch.loop.")
            .and_then(|rest| rest.strip_suffix(".lock"))
            .is_some_and(|pid| !pid.is_empty() && pid.bytes().all(|b| b.is_ascii_digit()))
}

/// Some process holds `path` with an exclusive lock. Creates nothing.
fn held(file: &File) -> bool {
    matches!(file.try_lock_shared(), Err(TryLockError::WouldBlock))
}

/// `watch._signal`: give `send` the pid in `LOOP_LOCK`, only while the loop
/// holds that file. A watcher without the file reads `watch.json` each pass,
/// so it gets no signal (#1498). The probe is the last step before `send`:
/// macOS has no pidfd, so a loop that dies between the two could in theory
/// leave its pid to another process.
pub fn signal_loop(root: &Path, send: impl FnOnce(i32)) {
    let Ok(mut file) = File::open(root.join(LOOP_LOCK)) else {
        return;
    };
    let mut text = String::new();
    if std::io::Read::read_to_string(&mut file, &mut text).is_err() {
        return;
    }
    let Some(pid) = text.trim().parse().ok().filter(|pid| *pid > 0) else {
        return;
    };
    if held(&file) {
        send(pid);
    }
}

/// True while a `day loop run` holds its shared lock. A loop that an earlier
/// version started holds the `day` folder instead.
fn run_loop_alive(root: &Path) -> Result<bool> {
    ensure_day_dir(root)?;
    for rel in [RUN_LOCK, "day"] {
        let file = match File::open(root.join(rel)) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            file => file?,
        };
        match file.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Ok(true),
            Err(TryLockError::Error(e)) => return Err(e.into()),
        }
    }
    Ok(false)
}

/// True when the background day watcher holds its lock (a shared-lock probe, like Python).
pub fn day_watcher_running(root: &Path) -> Result<bool> {
    ensure_day_dir(root)?;
    let handle = OpenOptions::new()
        .read(true)
        .append(true)
        .create(true)
        .open(root.join("day/watch.lock"))?;
    Ok(match handle.try_lock_shared() {
        Ok(()) => false,
        Err(TryLockError::WouldBlock) => true,
        Err(TryLockError::Error(e)) => return Err(e.into()),
    })
}

// ---------- one pass ----------

/// Runs one step's review-ask cycle within its seconds.
pub type ReviewRunner<'a> = &'a mut dyn FnMut(&Value, f64) -> bool;

/// The supplied facts of one pass: the plan's steps and the live-feed cycle's result.
#[derive(Clone)]
pub struct PassInputs<'a> {
    pub steps: &'a [Value],
    pub live: Value,
}

pub type Clock<'a> = &'a mut dyn FnMut() -> f64;
pub type Runner<'a> = &'a mut dyn FnMut(&str, f64) -> (bool, String);

/// A cycle child skips the watch phase to avoid recursively starting another pass.
pub fn run_cycle(command: &str, seconds: f64) -> (bool, String) {
    gate::run_command(command, seconds, true)
}

/// Clear the old end marker once per invocation. Every subsequent pass checks for
/// a concurrent shutdown under the pass lock, including the pass after a wait.
pub fn run<'a>(
    root: &Path,
    mut inputs: impl FnMut() -> Result<PassInputs<'a>>,
    clock: Clock,
    sleep: impl FnMut(u64) -> Result<()>,
    max_passes: Option<usize>,
) -> Result<usize> {
    run_with(
        root,
        |_| run_pass_inner(root, &mut inputs, clock, &mut run_cycle, false, false),
        sleep,
        max_passes,
    )
}

/// Start a new loop using fresh inputs at each dispatch.
pub fn run_with(
    root: &Path,
    pass: impl FnMut(usize) -> Result<Value>,
    sleep: impl FnMut(u64) -> Result<()>,
    max_passes: Option<usize>,
) -> Result<usize> {
    run_from(root, None, pass, sleep, max_passes)
}

/// Re-arm a pass using fresh inputs at each dispatch. A resumed loop keeps
/// both its completed pass count and any saved shutdown marker.
pub fn run_from(
    root: &Path,
    resumed: Option<usize>,
    mut pass: impl FnMut(usize) -> Result<Value>,
    mut sleep: impl FnMut(u64) -> Result<()>,
    max_passes: Option<usize>,
) -> Result<usize> {
    // Held for the loop's life, so `day start` leaves its record.
    ensure_day_dir(root)?;
    let alive = OpenOptions::new()
        .append(true)
        .create(true)
        .open(root.join(RUN_LOCK))?;
    alive.lock_shared()?;
    let mut count = if let Some(count) = resumed {
        count
    } else {
        changing(root, |state| {
            state.as_object_mut().expect("loop store").remove("ended");
            Ok(())
        })?;
        0
    };
    while max_passes.is_none_or(|limit| count < limit) {
        let pass = pass(count)?;
        match pass["status"].as_str() {
            Some("ended") => break,
            Some("ok" | "failed") => count += 1,
            _ => {}
        }
        let mut remaining = match pass["interval"].as_u64() {
            Some(seconds) if seconds > 0 => seconds,
            _ => interval(&passes_of(&load(root)?)) as u64,
        };
        while remaining > 0 && !load(root)?.get("ended").is_some_and(truthy) {
            let slice = remaining.min(5);
            sleep(slice)?;
            remaining -= slice;
        }
    }
    Ok(count)
}

fn rearm_at(seconds: i64, schedule: end::Schedule) -> Result<String> {
    let mut at = schedule.at.naive_local() + Duration::seconds(seconds);
    if at.second() != 0 || at.nanosecond() != 0 {
        at = at
            .with_second(0)
            .and_then(|a| a.with_nanosecond(0))
            .expect("minute")
            + Duration::minutes(1);
    }
    Ok(iso_minutes(&schedule.resolve(at)?))
}

fn round3(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

fn round1(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
}

fn stale_at(state: &Value, today: String) -> Vec<Value> {
    running(state)
        .into_iter()
        .filter(|lp| field(lp, "day").map_or_else(|| today.clone(), |d| text(Some(d))) < today)
        .collect()
}

pub fn skipped_pass(root: &Path) -> Result<Value> {
    emit(root, "workday.loop", json!({"status": "skipped"}))?;
    Ok(json!({"status": "skipped", "reason": "previous cycle running"}))
}

/// One pass: lock, the live cycle, each watch-capable step's cycle, then measure and re-arm.
pub fn run_pass(
    root: &Path,
    inputs: &PassInputs,
    clock: Clock,
    runner: Runner,
    restart: bool,
) -> Result<Value> {
    run_pass_inner(root, || Ok(inputs.clone()), clock, runner, restart, false)
}

/// Read the pass inputs under the pass lock, after recording the active loop.
pub fn run_pass_with<'a>(
    root: &Path,
    inputs: impl FnOnce() -> Result<PassInputs<'a>>,
    clock: Clock,
    runner: Runner,
    restart: bool,
    finish: PassFinish<'_>,
) -> Result<Value> {
    execute_pass(root, inputs, clock, runner, restart, false, finish)
}

/// The production clock can advance during a cycle. The tick runs under
/// the same pass lock and can finish a clock transition without replaying work.
pub struct PassFinish<'a> {
    pub wall: &'a mut dyn FnMut() -> end::Schedule,
    pub tick: &'a mut dyn FnMut() -> Result<Value>,
    /// The review-ask cycle of one step: False when its inventory fails.
    pub review: Option<ReviewRunner<'a>>,
    /// The shortest time to the next pass: `MIN_SECONDS` for a loop that
    /// waits by itself, more for one an agent wakes up for.
    pub min_seconds: i64,
}

pub(crate) fn run_pass_inner<'a>(
    root: &Path,
    inputs: impl FnOnce() -> Result<PassInputs<'a>>,
    clock: Clock,
    runner: Runner,
    restart: bool,
    repeat_dispatch: bool,
) -> Result<Value> {
    execute_pass(
        root,
        inputs,
        clock,
        runner,
        restart,
        repeat_dispatch,
        PassFinish {
            wall: &mut || now().into(),
            tick: &mut || end::tick(root, now(), true),
            review: None,
            min_seconds: MIN_SECONDS,
        },
    )
}

fn execute_pass<'a>(
    root: &Path,
    inputs: impl FnOnce() -> Result<PassInputs<'a>>,
    clock: Clock,
    runner: Runner,
    restart: bool,
    repeat_dispatch: bool,
    mut finish: PassFinish<'_>,
) -> Result<Value> {
    let Some(held) = try_pass_lock(root)? else {
        return skipped_pass(root);
    };
    let start = clock();
    let today = today_text();
    let began = changing(root, |state| {
        if python_str(state.get("ended")).starts_with(&today) && !restart {
            return Ok(None);
        }
        if let Some(object) = state.as_object_mut() {
            object.remove("ended");
        }
        record(state, "watch", SELF_ID, "");
        if day_watcher_running(root)? {
            record(state, "day-watcher", WATCHER_ID, "");
        }
        Ok(Some(state["inputs"].clone()))
    })?;
    let Some(digests) = began else {
        return Ok(json!({"status": "ended"}));
    };
    let inputs = inputs()?;
    let result_live = inputs.live;
    if live_state(root)?["running"].as_bool().unwrap_or(false) {
        changing(root, |state| {
            record(state, "live-feed", LIVE_ID, "");
            Ok(())
        })?;
    }
    let mut results: Vec<Value> = Vec::new();
    let mut fresh = Map::new();
    for s in inputs.steps {
        let cycle = text(field(s, "cycle"));
        let review = text(field(s, "review_ask_cycle"));
        if cycle.is_empty() && review.is_empty() {
            continue;
        }
        let step = text(field(s, "step"));
        let origin = text(field(s, "from"));
        let watched = field(s, "watch")
            .and_then(Value::as_array)
            .map(|items| items.iter().map(|i| text(Some(i))).collect::<Vec<_>>())
            .unwrap_or_default();
        let mut row = json!({"step": step, "result": "", "why": ""});
        let fp = if watched.is_empty() {
            String::new()
        } else {
            fingerprint(root, &watched)?
        };
        if !gate::may_run(root, &origin)? {
            row["result"] = json!("blocked");
            row["why"] = json!(format!("the cycle of {step} comes from {origin}, which may not run commands: careerbrew plugin add <src> --allow-exec"));
        } else {
            let timeout = field(s, "timeout").and_then(Value::as_i64).unwrap_or(0);
            let minutes = if timeout == 0 { 30 } else { timeout };
            if !cycle.is_empty() {
                if !fp.is_empty() && digests.get(&step) == Some(&json!(fp)) {
                    row["result"] = json!("unchanged");
                } else {
                    if repeat_dispatch {
                        runner(&cycle, (minutes * 60) as f64);
                    }
                    let (ok, why) = runner(&cycle, (minutes * 60) as f64);
                    row["result"] = json!(if ok { "ok" } else { "failed" });
                    row["why"] = json!(why);
                    if ok && !fp.is_empty() {
                        fresh.insert(step.clone(), json!(fp));
                    }
                }
            }
            if !review.is_empty() {
                let Some(ask) = finish.review.as_mut() else {
                    return Err(error(
                        "NotPorted",
                        "the review-ask cycle is not part of the rust-16 component",
                    ));
                };
                let ok = ask(s, (minutes * 60) as f64);
                if !ok && row["result"] != "failed" {
                    row["result"] = json!("failed");
                    row["why"] = json!("review inventory unavailable or incomplete");
                } else if ok && row["result"] == "" {
                    row["result"] = json!("ok");
                }
            }
        }
        results.push(row);
    }
    let seconds = (clock() - start).max(0.0);
    let (every, floored, next_at, stale_now) = changing(root, |state| {
        let schedule = (finish.wall)();
        let at = schedule.at;
        if let Some(stored) = state["inputs"].as_object_mut() {
            for (k, v) in &fresh {
                stored.insert(k.clone(), v.clone());
            }
        }
        let mut passes = state["passes"].as_array().cloned().unwrap_or_default();
        passes.push(json!(round3(seconds)));
        let passes = passes[passes.len().saturating_sub(WINDOW)..].to_vec();
        state["passes"] = Value::Array(passes);
        let measured = interval(&passes_of(state));
        let every = measured.max(finish.min_seconds.clamp(MIN_SECONDS, MAX_SECONDS));
        state["interval"] = json!(every);
        state["next_at"] = json!(rearm_at(every, schedule)?);
        let mut last_results = Map::new();
        for r in &results {
            last_results.insert(text(field(r, "step")), r["result"].clone());
        }
        state["last"] = json!({
            "at": iso_minutes(&at), "seconds": round3(seconds),
            "live": result_live["status"], "results": last_results,
        });
        Ok((
            every,
            every > measured,
            text(field(state, "next_at")),
            stale_at(state, iso_day(at.date_naive())),
        ))
    })?;
    let clock_check = (finish.tick)()?;
    drop(held);
    let failed = results.iter().filter(|r| r["result"] == "failed").count()
        + usize::from(result_live["status"] == "failed");
    emit(
        root,
        "workday.loop",
        json!({
            "status": if failed > 0 { "failed" } else { "ok" }, "steps": results.len(),
            "failed": failed, "seconds": round1(seconds), "interval": every,
        }),
    )?;
    let mut pass = json!({
        "status": if failed > 0 { "failed" } else { "ok" }, "seconds": round3(seconds),
        "interval": every, "next_at": next_at, "live": result_live, "steps": results,
        "stale": stale_now, "phase": clock_check["phase"], "wrap_up": clock_check,
    });
    // Only a raised wait adds the field, so other results keep their shape.
    if floored {
        pass["floored"] = json!(true);
    }
    Ok(pass)
}

/// The loop's status: measured passes, interval, next pass, running and stale loops.
pub fn status(root: &Path) -> Result<Value> {
    let state = load(root)?;
    Ok(json!({
        "passes": state["passes"], "interval": interval(&passes_of(&state)),
        "next_at": state.get("next_at").cloned().unwrap_or(json!("")),
        "last": state.get("last").filter(|v| truthy(v)).cloned().unwrap_or(json!({})),
        "ended": state.get("ended").cloned().unwrap_or(json!("")),
        "running": running(&state), "stale": stale_at(&state, today_text()),
    }))
}

// ---------- turn-start catch-up ----------

/// What `day start` did with the loops of earlier days.
#[derive(Debug, Default)]
pub struct Earlier {
    /// careerbrew's own loops: the record is stopped, nothing was running.
    pub ended: Vec<String>,
    /// Loops careerbrew did not start: the record is put away, no process
    /// gets a signal.
    pub archived: Vec<String>,
}

/// End the records of careerbrew's own loops from earlier days, and archive
/// the others (#57). A loop stays when something of today still owns it: an
/// open session, a running agent run, a live feed or a day watcher that runs.
pub fn close_earlier(root: &Path) -> Result<Earlier> {
    let mut done = Earlier::default();
    if !root.join(STATE).exists() || stale_at(&load(root)?, today_text()).is_empty() {
        return Ok(done);
    }
    let sessions = careerbrew_sessions::sessions::load(root)?;
    let open = sessions["sessions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|session| !field(session, "ended").is_some_and(truthy))
        .map(|session| text(field(session, "record_id")))
        .collect::<Vec<_>>();
    let agents = careerbrew_sessions::agents::runs(root)?
        .iter()
        .filter(|run| matches!(text(field(run, "status")).as_str(), "running" | "quiet"))
        .map(|run| text(field(run, "run")))
        .collect::<Vec<_>>();
    let feed = live_state(root)?["running"].as_bool().unwrap_or(false);
    let watcher = stale_at(&load(root)?, today_text())
        .iter()
        .any(|lp| lp["kind"] == "day-watcher")
        && day_watcher_running(root)?;
    let runner = run_loop_alive(root)?;
    changing(root, |state| {
        let stale = stale_at(state, today_text());
        for lp in loops_mut(state).iter_mut() {
            if !stale.contains(lp) {
                continue;
            }
            let (kind, id) = (text(field(lp, "kind")), text(field(lp, "id")));
            let owned = OWNED.contains(&kind.as_str());
            let kept = match kind.as_str() {
                "live-feed" => feed,
                "day-watcher" => watcher,
                "session" => open.contains(&text(field(lp, "session_record"))),
                "watch" => runner,
                _ => agents.contains(&id),
            };
            // A session loop added by hand has no session record to check.
            let kept = kept
                || (kind == "session"
                    && text(field(lp, "session_record")).is_empty()
                    && sessions["sessions"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .any(|row| {
                            text(field(row, "id")) == id && !field(row, "ended").is_some_and(truthy)
                        }));
            if kept {
                continue;
            }
            lp["stopped"] = json!(stamp());
            if owned {
                done.ended.push(id);
            } else {
                done.archived.push(format!("{kind}:{id}"));
            }
        }
        Ok(())
    })?;
    if !done.ended.is_empty() || !done.archived.is_empty() {
        emit(
            root,
            "workday.loop",
            json!({"status": "ended", "stopped": done.ended.len(), "left": done.archived.len()}),
        )?;
    }
    Ok(done)
}

/// The late due events at `at`: a missed re-arm and a missed wrap-up, each more than 5 minutes late.
pub fn catchup_due(
    root: &Path,
    state: &Value,
    schedule: impl Into<end::Schedule>,
) -> Result<String> {
    let schedule = schedule.into();
    let at = schedule.at;
    let mut due = Vec::new();
    let next = text(field(state, "next_at"));
    if let Some(next) = parse_iso(&next) {
        let (next_at, late) = match next {
            crate::Stamp::Aware(next) => (next, at > next + Duration::minutes(5)),
            crate::Stamp::Naive(next) => (
                schedule.resolve(next)?,
                at.naive_local() > next + Duration::minutes(5),
            ),
        };
        if next_at.date_naive() == at.date_naive() && late {
            due.push(format!("loop:{}", crate::iso_auto(&next_at)));
        }
    }
    let (wrap_at, _) = end::times(root, schedule)?;
    let phase = end::phase(root, schedule)?;
    let wrapped = field(&crate::day_data(root, at.date_naive())?, "wrapup").is_some_and(truthy);
    if phase != "ended"
        && phase != "held"
        && !wrapped
        && at.naive_local() > wrap_at.naive_local() + Duration::minutes(5)
    {
        due.push(format!("wrap:{}", crate::iso_auto(&wrap_at)));
    }
    let ended_today = python_str(state.get("ended")).starts_with(&iso_day(at.date_naive()));
    Ok(if ended_today {
        String::new()
    } else {
        due.join("|")
    })
}

fn process_alive(pid: &Value) -> bool {
    let Some(pid) = pid.as_i64().filter(|_| pid.is_i64()) else {
        return false;
    };
    if pid <= 0 || pid > i64::from(i32::MAX) {
        return false;
    }
    // SAFETY: kill with signal 0 only checks that the process exists.
    unsafe { libc::kill(pid as libc::pid_t, 0) == 0 }
}

/// A running claim holds only for a pass that can still run: of today, and
/// no older than one hour (the watcher ends a turn after 45 minutes). Another
/// program can have the saved process id by then (#3058).
fn claim_is_fresh(claim: &Value, at: DateTime<FixedOffset>) -> bool {
    match parse_iso(&text(claim.get("at"))) {
        Some(crate::Stamp::Aware(claimed)) => {
            claimed.with_timezone(&at.timezone()).date_naive() == at.date_naive()
                && at - claimed <= Duration::hours(1)
        }
        _ => false,
    }
}

fn claim_still_current(state: &Value, due: &str, at: DateTime<FixedOffset>) -> bool {
    let claim = &state["catchup"];
    due.is_empty()
        || (claim["status"] == "running"
            && claim_is_fresh(claim, at)
            && process_alive(claim.get("pid").unwrap_or(&Value::Null)))
        || (claim["due"] == due && claim["status"] == "done")
}

/// A live claimant of any age holds while a pass holds the pass lock: a
/// catch-up started by hand has no watcher limit (#3058). Not for a caller
/// that holds the pass lock itself.
fn claim_has_a_pass(root: &Path, state: &Value) -> bool {
    let claim = &state["catchup"];
    claim["status"] == "running"
        && process_alive(claim.get("pid").unwrap_or(&Value::Null))
        && File::open(lock_path(root)).is_ok_and(|file| held(&file))
}

/// Recheck a late but already claimed catch-up under the loop store lock.
/// Leave a runnable claim for the full pass to handle, without writing it back.
pub fn keep_current_claim(root: &Path, schedule: impl Into<end::Schedule>) -> Result<bool> {
    let schedule: end::Schedule = schedule.into();
    careerbrew_vault::lock::with_lock(&root.join(STATE), || {
        let state = load(root)?;
        let at = schedule.at;
        if !claim_still_current(&state, &catchup_due(root, &state, schedule)?, at) {
            return Ok(false);
        }
        write_json(root, STATE, &state)?;
        Ok(true)
    })?
}

/// At turn start, claim a more-than-5-minute-late due event once, then run the normal locked pass.
pub fn catch_up(root: &Path, inputs: &PassInputs, clock: Clock, runner: Runner) -> Result<Value> {
    catch_up_with(root, || run_pass(root, inputs, clock, runner, false))
}

/// Own the catch-up claim while dispatching one production pass.
pub fn catch_up_with(root: &Path, pass: impl FnOnce() -> Result<Value>) -> Result<Value> {
    catch_up_at(root, now().into(), pass)
}

pub fn catch_up_at(
    root: &Path,
    schedule: end::Schedule,
    pass: impl FnOnce() -> Result<Value>,
) -> Result<Value> {
    if catchup_due(root, &load(root)?, schedule)?.is_empty() {
        return Ok(json!({"status": "current"}));
    }
    let owned = changing(root, |state| {
        let due = catchup_due(root, state, schedule)?;
        if claim_still_current(state, &due, schedule.at) || claim_has_a_pass(root, state) {
            return Ok(None);
        }
        let owned = json!({"due": due, "pid": std::process::id(), "at": iso_micros(&schedule.at)});
        let mut claimed = owned.clone();
        claimed["status"] = json!("running");
        state["catchup"] = claimed;
        Ok(Some(owned))
    })?;
    let Some(owned) = owned else {
        return Ok(json!({"status": "current"}));
    };
    let matches = |state: &Value| {
        owned
            .as_object()
            .expect("owned")
            .iter()
            .all(|(k, v)| state.get("catchup").and_then(|c| c.get(k)) == Some(v))
    };
    let result = match pass() {
        Ok(result) => result,
        Err(failure) => {
            changing(root, |state| {
                if matches(state) {
                    state["catchup"]["status"] = json!("failed");
                }
                Ok(())
            })?;
            return Err(failure);
        }
    };
    changing(root, |state| {
        if matches(state) {
            state["catchup"]["status"] = json!(if result["status"] == "skipped" {
                "retry"
            } else {
                "done"
            });
            state["catchup"]["finished_at"] = json!(iso_seconds(&now()));
        }
        Ok(())
    })?;
    let shown = if result["status"] == "ok" {
        json!("ran")
    } else {
        result["status"].clone()
    };
    Ok(json!({"status": shown, "due": owned["due"], "pass": result}))
}

#[cfg(test)]
mod tests {
    use super::run_cycle;

    #[test]
    fn cycle_reports_only_the_outcome() {
        assert_eq!(
            run_cycle("/bin/sh -c 'exec /bin/sleep 10'", 0.05),
            (false, "timed out after 0.05 s".into())
        );
        assert_eq!(
            run_cycle("/bin/sh -c 'kill -TERM $$'", 10.0),
            (false, "exit -15".into())
        );
        assert_eq!(
            run_cycle("/no-such-synthetic-directory/tool", 10.0),
            (false, "could not start (FileNotFoundError)".into())
        );
        assert_eq!(
            run_cycle("/bin/echo 'unclosed", 10.0),
            (false, "could not start (ValueError)".into())
        );
    }
}

#[cfg(test)]
mod loop_file_tests {
    use super::{is_loop_file, signal_loop, LOOP_LOCK};
    use std::fs::File;

    #[test]
    fn the_loop_files_are_known_and_nothing_else_is() {
        assert!(is_loop_file(LOOP_LOCK));
        assert!(is_loop_file("day/watch.loop.4321.lock"));
        for other in [
            "day/watch.loop..lock",
            "day/watch.loop.x.lock",
            "day/watch.loop.1",
        ] {
            assert!(!is_loop_file(other), "{other}");
        }
    }

    #[test]
    fn only_a_held_loop_file_names_a_signal_target() {
        let home = tempfile::tempdir().unwrap();
        let day = home.path().join("day");
        std::fs::create_dir(&day).unwrap();
        let sent = || {
            let mut got = None;
            signal_loop(home.path(), |pid| got = Some(pid));
            got
        };
        // An older watcher, or a killed loop's child, holds the watcher lock.
        let watcher = File::create(day.join("watch.lock")).unwrap();
        watcher.lock().unwrap();
        assert_eq!(sent(), None);
        std::fs::write(home.path().join(LOOP_LOCK), "7").unwrap();
        assert_eq!(sent(), None);
        let loop_file = File::open(home.path().join(LOOP_LOCK)).unwrap();
        loop_file.lock().unwrap();
        assert_eq!(sent(), Some(7));
    }
}
