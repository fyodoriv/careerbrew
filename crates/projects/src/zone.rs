//! The time zone of this home: its `timezone` setting, else the machine's.
use serde_json::json;
use std::path::Path;

/// The process timezone, without a settings.yaml override. This matches
/// datetime.astimezone() used by card statistics.
pub fn system_zone() -> chrono_tz::Tz {
    let system = std::env::var("TZ").unwrap_or_default();
    resolve_system_zone(&system, localtime_file)
}

/// The zone of Python's `astimezone()`: as `system_zone`, but a `TZ` that
/// names the machine's zone file reads that file. `ZoneInfo` takes no path,
/// so `system_zone`, like Python's `system_tz()`, uses UTC for it.
pub fn astimezone_zone() -> chrono_tz::Tz {
    let system = std::env::var("TZ").unwrap_or_default();
    if system.trim_start_matches(':') == "/etc/localtime" {
        machine_zone()
    } else {
        system_zone()
    }
}

fn machine_zone() -> chrono_tz::Tz {
    resolve_system_zone("", localtime_file)
}

fn localtime_file() -> String {
    // A test may choose the localtime link only with a pinned clock.
    let path = careerbrew_vault::clock::text()
        .and_then(|_| std::env::var_os("CAREERBREW_TEST_LOCALTIME"))
        .unwrap_or_else(|| "/etc/localtime".into());
    localtime_name(Path::new(&path))
}

fn localtime_name(path: &Path) -> String {
    std::fs::canonicalize(path)
        .ok()
        .map(|path| {
            // An empty name takes the same warning path as an unknown name.
            path.to_string_lossy()
                .split_once("/zoneinfo/")
                .map_or("", |(_, name)| name)
                .to_owned()
        })
        .unwrap_or_default()
}

fn resolve_system_zone(system: &str, machine: impl FnOnce() -> String) -> chrono_tz::Tz {
    let system = system.trim_start_matches(':');
    let name = if system.is_empty() {
        machine()
    } else {
        system.to_owned()
    };
    // The macOS posixrules file carries the New York transitions.
    if name.eq_ignore_ascii_case("posixrules") {
        return chrono_tz::America::New_York;
    }
    name.parse()
        .ok()
        .or_else(|| {
            chrono_tz::TZ_VARIANTS
                .iter()
                .copied()
                .find(|zone| zone.name().eq_ignore_ascii_case(&name))
        })
        .unwrap_or_else(zone_fallback)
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

/// A setting in the wrong case, where the disk ignores case: `ZoneInfo`
/// opens the zone file there, so this resolves it too.
fn zone_on_disk(zones: &Path, name: &str) -> Option<chrono_tz::Tz> {
    let found = zones.join(name).is_file();
    chrono_tz::TZ_VARIANTS
        .iter()
        .copied()
        .find(|zone| found && zone.name().eq_ignore_ascii_case(name))
}

pub fn local_zone(root: &Path) -> chrono_tz::Tz {
    let settings = crate::read_yaml(root, "settings.yaml", json!({})).unwrap_or_else(|_| json!({}));
    let configured = crate::text(crate::field(&settings, "timezone"));
    if configured.is_empty() {
        system_zone()
    } else {
        configured
            .parse()
            .ok()
            .or_else(|| zone_on_disk(Path::new("/usr/share/zoneinfo"), &configured))
            .unwrap_or_else(zone_fallback)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_copied_localtime_file_without_a_zone_name_means_utc() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        assert_eq!(localtime_name(&path), "");
        assert_eq!(
            resolve_system_zone("", || localtime_name(&path)),
            chrono_tz::UTC
        );
    }

    #[test]
    fn machine_aliases_follow_winter_and_summer_transitions() {
        for name in ["america/toronto", ":AMERICA/TORONTO", "posixrules"] {
            for zone in [
                resolve_system_zone(name, String::new),
                resolve_system_zone("", || name.trim_start_matches(':').into()),
            ] {
                for (at, hour) in [
                    ("2026-01-20T08:00:00Z", "03:00"),
                    ("2026-07-20T08:00:00Z", "04:00"),
                ] {
                    let at = careerbrew_vault::clock::aware_at(at).unwrap();
                    assert_eq!(
                        at.with_timezone(&zone).format("%H:%M").to_string(),
                        hour,
                        "{name}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_wrong_case_zone_resolves_only_where_the_disk_has_that_file() {
        // The file stands for a disk that ignores case, on any host.
        let zones = std::env::temp_dir().join(format!("careerbrew-zones-{}", std::process::id()));
        std::fs::create_dir_all(zones.join("europe")).unwrap();
        std::fs::write(zones.join("europe/berlin"), "").unwrap();
        std::fs::write(zones.join("europe/nowhere"), "").unwrap();
        let found = zone_on_disk(&zones, "europe/berlin");
        let no_file = zone_on_disk(&zones, "asia/tokyo");
        let no_zone = zone_on_disk(&zones, "europe/nowhere");
        std::fs::remove_dir_all(&zones).unwrap();
        assert_eq!(found, Some(chrono_tz::Europe::Berlin));
        assert_eq!(no_file, None);
        assert_eq!(no_zone, None);
    }

    #[test]
    fn colon_only_tz_uses_the_machine_zone_even_on_a_utc_runner() {
        let zone = resolve_system_zone(":", || "America/Toronto".to_owned());
        let at = careerbrew_vault::clock::aware_at("2026-11-20T08:00:00Z").unwrap();
        assert_eq!(at.with_timezone(&zone).format("%H:%M").to_string(), "03:00");
    }
}
