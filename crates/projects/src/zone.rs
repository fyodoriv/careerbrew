//! The time zone of this home: its `timezone` setting, else the machine's.
use serde_json::json;
use std::path::Path;

/// The process timezone, without a settings.yaml override. This matches
/// datetime.astimezone() used by card statistics.
pub fn system_zone() -> chrono_tz::Tz {
    let system = std::env::var("TZ").unwrap_or_default();
    resolve_system_zone(&system, || {
        std::fs::canonicalize("/etc/localtime")
            .ok()
            .and_then(|path| {
                path.to_string_lossy()
                    .split("/zoneinfo/")
                    .nth(1)
                    .map(str::to_owned)
            })
            .unwrap_or_default()
    })
}

fn resolve_system_zone(system: &str, machine: impl FnOnce() -> String) -> chrono_tz::Tz {
    let system = system.trim_start_matches(':');
    let name = if system.is_empty() {
        machine()
    } else {
        system.to_owned()
    };
    name.parse().unwrap_or_else(|_| zone_fallback())
}

// Python warns once per process, even when both the clock and the
// result formatter need the same unavailable zone.
fn zone_fallback() -> chrono_tz::Tz {
    static WARN: std::sync::Once = std::sync::Once::new();
    WARN.call_once(|| {
        eprintln!("careerbrew: cannot read this machine's time zone, so times use UTC; fix: careerbrew config set timezone <IANA name, for example Etc/UTC>");
    });
    chrono_tz::UTC
}

pub fn local_zone(root: &Path) -> chrono_tz::Tz {
    let settings = crate::read_yaml(root, "settings.yaml", json!({})).unwrap_or_else(|_| json!({}));
    let configured = crate::text(crate::field(&settings, "timezone"));
    if configured.is_empty() {
        system_zone()
    } else {
        configured.parse().unwrap_or_else(|_| zone_fallback())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::DateTime;

    #[test]
    fn colon_only_tz_uses_the_machine_zone_even_on_a_utc_runner() {
        let zone = resolve_system_zone(":", || "America/Toronto".to_owned());
        let at = DateTime::parse_from_rfc3339("2026-11-20T08:00:00Z").unwrap();
        assert_eq!(at.with_timezone(&zone).format("%H:%M").to_string(), "03:00");
    }
}
