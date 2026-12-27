//! The step around each save of `telemetry_consent` (#2106), as
//! `telemetry.consent_saving` and `consent_saved`. The CLI and the settings
//! page both take it, under the settings lock.

use careerbrew_vault::canon::Canon;
use careerbrew_vault::store::Store;
use std::path::Path;

const STAMP: &str = "telemetry_consent_time";

/// Which part of `around` failed.
#[derive(Debug)]
pub enum Failed {
    /// Before the save, so nothing is saved. Names the file.
    Before(&'static str),
    /// `save` itself.
    Save,
    /// The answer is saved, the consent time is not.
    After,
}

impl Failed {
    /// The message for the person. None: the caller's own save error.
    pub fn text(&self) -> Option<String> {
        match self {
            Failed::Before(file) => Some(format!(
                "could not save the answer; check {file}, then retry"
            )),
            Failed::Save => None,
            Failed::After => Some(
                "saved the answer, but not the consent time; check telemetry.json, then retry"
                    .to_owned(),
            ),
        }
    }
}

/// A saved no, as `telemetry.saved_no`: `no` in any case, YAML false (a bare
/// `no` or `off` typed by hand), or `telemetry: false` with no yes.
pub fn says_no(settings: &[(Canon, Canon)]) -> bool {
    match value(settings, "telemetry_consent") {
        Some(Canon::Bool(false)) => true,
        Some(Canon::Str(answer)) if answer.eq_ignore_ascii_case("no") => true,
        Some(Canon::Str(answer)) if answer == "yes" => false,
        _ => value(settings, "telemetry") == Some(&Canon::Bool(false)),
    }
}

/// The saved answer, empty for none. Each saved no is `no`.
pub fn answer(settings: &[(Canon, Canon)]) -> &str {
    if says_no(settings) {
        return "no";
    }
    match value(settings, "telemetry_consent") {
        Some(Canon::Str(answer)) => answer,
        _ => "",
    }
}

/// A yes covers only what is recorded after it. `was` and `now` are the
/// answers, empty for none; `save` writes `now`. A repeated yes keeps its
/// time. A new answer other than no forgets the last time and, after a no,
/// restarts the company sink's cursor before the save, so a step that fails
/// leaves no old time with a new yes. After the save a new yes starts its
/// time, and a no forgets the last one. `open` is false where PostHog may not
/// be used: then a yes gets its time at the first read that may.
pub fn around(
    store: &Store,
    root: &Path,
    was: &str,
    now: &str,
    open: bool,
    save: impl FnOnce() -> bool,
) -> Result<(), Failed> {
    let new = !(was == "yes" && now == "yes" && stamped(store, root));
    if new && now != "no" {
        if was == "no" {
            restart_company(store, root).ok_or(Failed::Before("telemetry-hec.json"))?;
        }
        forget(store, root).ok_or(Failed::Before("telemetry.json"))?;
    }
    if !save() {
        return Err(Failed::Save);
    }
    if new && now == "yes" && open {
        start(store, root).ok_or(Failed::After)?;
    } else if now == "no" {
        forget(store, root).ok_or(Failed::After)?;
    }
    Ok(())
}

/// Where a send stands: the consent time (`since` for a company sink) and
/// the offset.
pub type Cursor = (Option<Canon>, Option<Canon>);

pub fn cursor(state: &[(Canon, Canon)], time: &str) -> Cursor {
    let get = |name: &str| {
        let found = state.iter().find(|(key, _)| is(key, name));
        found.map(|(_, value)| value.clone())
    };
    (get(time), get("offset"))
}

/// Save a send's offset in `path` only if no new yes moved the cursor while
/// the send ran. False: it moved, and nothing is written.
pub fn move_cursor(
    store: &Store,
    root: &Path,
    path: &Path,
    time: &str,
    seen: &Cursor,
    offset: u64,
) -> Option<bool> {
    let lock = root.join("settings.yaml");
    careerbrew_vault::lock::with_lock(&lock, || {
        let mut pairs = read(store, path)?;
        if cursor(&pairs, time) != *seen {
            return Some(false);
        }
        put(&mut pairs, "offset", Canon::Int(offset.into()));
        store.write_json_if_changed(path, &Canon::Map(pairs)).ok()?;
        Some(true)
    })
    .ok()?
}

/// Start the time of a saved yes and move the cursor to the end of the log.
pub fn start(store: &Store, root: &Path) -> Option<()> {
    let path = root.join("telemetry.json");
    let mut pairs = state(store, &path)?;
    put(&mut pairs, STAMP, Canon::Str(stamp()));
    put(&mut pairs, "offset", end_of_log(root)?);
    store
        .write_json_if_changed(&path, &Canon::Map(pairs))
        .ok()?;
    Some(())
}

fn stamped(store: &Store, root: &Path) -> bool {
    state(store, &root.join("telemetry.json")).is_some_and(|pairs| {
        pairs
            .iter()
            .any(|(key, value)| is(key, STAMP) && matches!(value, Canon::Str(v) if !v.is_empty()))
    })
}

fn forget(store: &Store, root: &Path) -> Option<()> {
    let path = root.join("telemetry.json");
    let mut pairs = state(store, &path)?;
    let before = pairs.len();
    pairs.retain(|(key, value)| !is(key, STAMP) || *value == Canon::Null);
    if pairs.len() != before {
        store
            .write_json_if_changed(&path, &Canon::Map(pairs))
            .ok()?;
    }
    Some(())
}

fn restart_company(store: &Store, root: &Path) -> Option<()> {
    let path = root.join("telemetry-hec.json");
    let mut pairs = read(store, &path)?;
    let end = end_of_log(root)?;
    // With no new row there is nothing to move.
    if value(&pairs, "destination").is_some() && value(&pairs, "offset") != Some(&end) {
        put(&mut pairs, "since", Canon::Str(stamp()));
        put(&mut pairs, "offset", end);
        store
            .write_json_if_changed(&path, &Canon::Map(pairs))
            .ok()?;
    }
    Some(())
}

fn value<'a>(pairs: &'a [(Canon, Canon)], name: &str) -> Option<&'a Canon> {
    let found = pairs.iter().find(|(key, _)| is(key, name));
    found.map(|(_, value)| value)
}

fn is(key: &Canon, name: &str) -> bool {
    matches!(key, Canon::Str(key) if key == name)
}

fn put(pairs: &mut Vec<(Canon, Canon)>, name: &str, value: Canon) {
    match pairs.iter_mut().find(|(key, _)| is(key, name)) {
        Some(pair) => pair.1 = value,
        None => pairs.push((Canon::Str(name.into()), value)),
    }
}

fn read(store: &Store, path: &Path) -> Option<Vec<(Canon, Canon)>> {
    if std::fs::symlink_metadata(path).is_ok_and(|meta| !meta.is_file()) {
        return None;
    }
    match store.read_json(path, Canon::Map(Vec::new()), false).ok()? {
        Canon::Map(pairs) => Some(pairs),
        Canon::Null => Some(Vec::new()),
        _ => None,
    }
}

/// `telemetry._state()`: Python takes `telemetry.json` as empty when it holds
/// something other than a map.
fn state(store: &Store, path: &Path) -> Option<Vec<(Canon, Canon)>> {
    if std::fs::symlink_metadata(path).is_ok_and(|meta| !meta.is_file()) {
        return None;
    }
    match store.read_json(path, Canon::Map(Vec::new()), false).ok()? {
        Canon::Map(pairs) => Some(pairs),
        _ => Some(Vec::new()),
    }
}

fn stamp() -> String {
    chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

fn end_of_log(root: &Path) -> Option<Canon> {
    let length = match std::fs::metadata(root.join("logs/events.jsonl")) {
        Ok(meta) => meta.len(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => 0,
        Err(_) => return None,
    };
    Some(Canon::Int(length.into()))
}
