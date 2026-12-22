//! The clock and settings reads `standup` and the CLI steps share
//! (`calendar.now`, `calendar.local_tz`). None means Python has to answer.

use careerbrew_career::when;
use serde_json::{Map, Value};
use std::path::Path;

/// `store.read_yaml(path, {}) or {}` as a mapping, or None when Python would
/// crash on `.get` (a truthy value that is not a mapping) or the read fails.
pub fn read_map_yaml(path: &Path) -> Option<Map<String, Value>> {
    let value = careerbrew_career::read_yaml(path, Map::new().into()).ok()?;
    as_map(&value)
}

/// `value or {}` as a mapping (None for a truthy non-mapping).
pub fn as_map(value: &Value) -> Option<Map<String, Value>> {
    if let Some(map) = value.as_object() {
        Some(map.clone())
    } else if !careerbrew_career::truthy(Some(value)) {
        Some(Map::new())
    } else {
        None
    }
}

/// The zone name `calendar.local_tz()` uses: the `timezone` setting, else
/// `TZ`, else the `/etc/localtime` link. None when Python would raise or fall
/// back to UTC with a warning, or when the name is not one the Rust zone
/// table holds.
pub fn zone_name(root: &Path) -> Option<String> {
    let settings = read_map_yaml(&root.join("settings.yaml"))?;
    let setting = settings.get("timezone");
    let name = if careerbrew_career::truthy(setting) {
        setting?.as_str()?.to_owned()
    } else {
        let env = std::env::var("TZ").unwrap_or_default();
        let env = env.trim_start_matches(':').to_owned();
        if env.is_empty() {
            let link = std::fs::canonicalize("/etc/localtime").ok()?;
            let link = link.to_str()?.to_owned();
            link.split_once("/zoneinfo/")?.1.to_owned()
        } else {
            env
        }
    };
    if name.is_empty() || when::zone(&name).is_err() {
        return None;
    }
    Some(name)
}

/// `calendar.now()`, truncated to whole seconds (every caller here prints
/// `isoformat(timespec="seconds")` or a date).
pub fn py_now(root: &Path) -> Option<when::At> {
    let pinned = std::env::var("CAREERBREW_NOW")
        .ok()
        .filter(|value| !value.is_empty());
    if let Some(pinned) = pinned {
        let (naive, offset) = when::parse(&pinned).ok()?;
        return Some(match offset {
            Some(offset) => when::fixed(naive, offset),
            None => when::attach(naive, when::zone(&zone_name(root)?).ok()?),
        });
    }
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs();
    let (naive, offset) = when::parse(&format!("{}+00:00", utc_stamp(secs)?)).ok()?;
    let utc = when::fixed(naive, offset?);
    Some(when::into(&utc, when::zone(&zone_name(root)?).ok()?))
}

fn utc_stamp(secs: u64) -> Option<String> {
    let at = chrono::DateTime::from_timestamp(i64::try_from(secs).ok()?, 0)?;
    Some(at.format("%Y-%m-%dT%H:%M:%S").to_string())
}
