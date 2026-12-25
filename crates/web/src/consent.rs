//! The one step after each save of `telemetry_consent` (#2106), as
//! `telemetry.consent_saved`. The CLI and the settings page both take it.

use careerbrew_vault::canon::Canon;
use careerbrew_vault::store::Store;
use std::path::Path;

const STAMP: &str = "telemetry_consent_time";

/// A yes covers only what is recorded after it. `was` and `now` are the saved
/// answers, empty for none. A new yes starts its time and moves the cursor to
/// the end of the log; a repeated yes keeps both; every other answer forgets
/// the last time. `open` is false where PostHog may not be used: then a yes
/// gets its time at the first read that may. Leaving a no also restarts the
/// company sink's cursor. None: a state or the log cannot be read or written.
pub fn saved(store: &Store, root: &Path, was: &str, now: &str, open: bool) -> Option<()> {
    let path = root.join("telemetry.json");
    let mut pairs = read(store, &path)?;
    let stamped = pairs
        .iter()
        .any(|(key, value)| is(key, STAMP) && matches!(value, Canon::Str(v) if !v.is_empty()));
    if !(was == "yes" && now == "yes" && stamped) {
        if now == "yes" && open {
            put(&mut pairs, STAMP, Canon::Str(stamp()));
            put(&mut pairs, "offset", end_of_log(root)?);
            store
                .write_json_if_changed(&path, &Canon::Map(pairs))
                .ok()?;
        } else if stamped {
            pairs.retain(|(key, _)| !is(key, STAMP));
            store
                .write_json_if_changed(&path, &Canon::Map(pairs))
                .ok()?;
        }
    }
    if was == "no" && now != "no" {
        let path = root.join("telemetry-hec.json");
        let mut pairs = read(store, &path)?;
        if pairs.iter().any(|(key, _)| is(key, "destination")) {
            put(&mut pairs, "since", Canon::Str(stamp()));
            put(&mut pairs, "offset", end_of_log(root)?);
            store
                .write_json_if_changed(&path, &Canon::Map(pairs))
                .ok()?;
        }
    }
    Some(())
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
