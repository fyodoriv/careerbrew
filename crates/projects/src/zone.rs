//! The time zone of this home: its `timezone` setting, else the machine's.
use serde_json::json;
use std::path::Path;

/// The process timezone, without a settings.yaml override. This matches
/// datetime.astimezone() used by card statistics.
pub fn system_zone() -> chrono_tz::Tz {
    let system = std::env::var("TZ").unwrap_or_default();
    let name = if !system.is_empty() {
        system.trim_start_matches(':').to_owned()
    } else {
        std::fs::canonicalize("/etc/localtime")
            .ok()
            .and_then(|path| {
                path.to_string_lossy()
                    .split("/zoneinfo/")
                    .nth(1)
                    .map(str::to_owned)
            })
            .unwrap_or_default()
    };
    name.parse().unwrap_or_else(|_| {
        eprintln!("careerbrew: cannot read this machine's time zone, so times use UTC; fix: careerbrew config set timezone <IANA name, for example Etc/UTC>");
        chrono_tz::UTC
    })
}

pub fn local_zone(root: &Path) -> chrono_tz::Tz {
    let settings = crate::read_yaml(root, "settings.yaml", json!({})).unwrap_or_else(|_| json!({}));
    let configured = crate::text(crate::field(&settings, "timezone"));
    if configured.is_empty() {
        system_zone()
    } else {
        // Match Python's explicit warning when no valid zone can be resolved.
        configured.parse().unwrap_or_else(|_| {
            eprintln!("careerbrew: cannot read this machine's time zone, so times use UTC; fix: careerbrew config set timezone <IANA name, for example Etc/UTC>");
            chrono_tz::UTC
        })
    }
}
