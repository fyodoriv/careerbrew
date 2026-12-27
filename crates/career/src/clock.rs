//! `calendar.now()` and the zone it uses, for the CLI and the web server.
use crate::when;
use serde_json::Value;
use std::path::Path;

type Map = serde_json::Map<String, Value>;

/// `store.read_yaml(path, {}) or {}` as a mapping, or None when Python would
/// crash on `.get` (a truthy value that is not a mapping) or the read fails.
pub fn read_map_yaml(path: &Path) -> Option<Map> {
    let value = crate::read_yaml(path, Map::new().into()).ok()?;
    as_map(&value)
}

/// `value or {}` as a mapping (None for a truthy non-mapping).
pub fn as_map(value: &Value) -> Option<Map> {
    if let Some(map) = value.as_object() {
        Some(map.clone())
    } else if !crate::truthy(Some(value)) {
        Some(Map::new())
    } else {
        None
    }
}

fn localtime_zone(path: &Path) -> Option<String> {
    let link = std::fs::canonicalize(path).ok()?;
    Some(
        link.to_str()?
            .split_once("/zoneinfo/")
            .map_or("UTC", |(_, zone)| zone)
            .to_owned(),
    )
}

/// The zone name `calendar.local_tz()` uses: the `timezone` setting, else
/// `TZ`, else the `/etc/localtime` link. A copied zone file gives no
/// IANA name, so `system_tz()` uses UTC. Reject unknown saved names.
pub fn zone_name(root: &Path) -> Option<String> {
    let settings = read_map_yaml(&root.join("settings.yaml"))?;
    let setting = settings.get("timezone");
    let name = if crate::truthy(setting) {
        setting?.as_str()?.to_owned()
    } else {
        let env = std::env::var("TZ").unwrap_or_default();
        let env = env.trim_start_matches(':').to_owned();
        if env.is_empty() {
            // Only a pinned clock can substitute a synthetic localtime file.
            let path = careerbrew_vault::clock::text()
                .and_then(|_| std::env::var_os("CAREERBREW_TEST_LOCALTIME"))
                .unwrap_or_else(|| "/etc/localtime".into());
            localtime_zone(Path::new(&path))?
        } else {
            return Some(careerbrew_projects::zone::system_zone().name().to_owned());
        }
    };
    if name.is_empty() || when::zone(&name).is_err() {
        return None;
    }
    Some(name)
}

/// `calendar.now()`. An unpinned clock keeps its microseconds, so a caller
/// that prints `isoformat()` or compares times agrees with Python.
pub fn py_now(root: &Path) -> Option<when::At> {
    if let Some(pinned) = careerbrew_vault::clock::text() {
        let (naive, offset) = when::parse(&pinned).ok()?;
        return Some(match offset {
            Some(offset) => when::fixed(naive, offset),
            None => when::attach(naive, when::zone(&zone_name(root)?).ok()?),
        });
    }
    let since = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?;
    let (naive, offset) = when::parse(&format!("{}+00:00", utc_stamp(since)?)).ok()?;
    let utc = when::fixed(naive, offset?);
    Some(when::into(&utc, when::zone(&zone_name(root)?).ok()?))
}

fn utc_stamp(since: std::time::Duration) -> Option<String> {
    let secs = i64::try_from(since.as_secs()).ok()?;
    let at = chrono::DateTime::from_timestamp(secs, since.subsec_nanos())?;
    Some(at.format("%Y-%m-%dT%H:%M:%S%.6f").to_string())
}

/// `calendar.now_utc()`.
pub fn py_now_utc(root: &Path) -> Option<when::At> {
    Some(when::into(&py_now(root)?, when::zone("UTC").ok()?))
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_copied_localtime_file_without_a_zone_name_means_utc() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("localtime");
        std::fs::write(&path, b"regular file").unwrap();
        assert_eq!(super::localtime_zone(&path).as_deref(), Some("UTC"));
    }

    #[test]
    fn the_unpinned_clock_keeps_microseconds() {
        let since = std::time::Duration::new(1_795_168_800, 123_456_789);
        assert_eq!(
            super::utc_stamp(since).as_deref(),
            Some("2026-11-20T10:00:00.123456")
        );
    }
}
