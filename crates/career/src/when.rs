//! `datetime.fromisoformat`, `isoformat`, `ZoneInfo` and `strftime` spellings.

use crate::{Error, Result};
use chrono::{
    DateTime, Duration, FixedOffset, LocalResult, NaiveDateTime, Offset, TimeZone, Timelike,
};
use chrono_tz::Tz;

pub use careerbrew_vault::clock::{date, parse};

pub type At = DateTime<FixedOffset>;

/// `ZoneInfo(name)`.
pub fn zone(name: &str) -> Result<Tz> {
    name.parse::<Tz>()
        .map_err(|_| Error::new("ZoneInfoNotFoundError", "unknown time zone"))
}

/// `calendar.system_tz()` with an injected `TZ` (UTC when unset or unknown).
pub fn system_tz() -> Tz {
    let name = std::env::var("TZ").unwrap_or_default();
    name.trim_start_matches(':')
        .parse::<Tz>()
        .unwrap_or(Tz::UTC)
}

/// `calendar.local_tz()`: the `timezone` setting, else the system zone.
pub fn local_tz() -> Result<Tz> {
    let settings = crate::settings()?;
    match settings.get("timezone") {
        Some(serde_json::Value::String(name)) if !name.is_empty() => zone(name),
        _ => Ok(system_tz()),
    }
}

/// Python `replace(tzinfo=tz)` with fold=0.
pub fn attach(naive: NaiveDateTime, tz: Tz) -> At {
    let offset = match tz.offset_from_local_datetime(&naive) {
        LocalResult::Single(o) => o.fix(),
        LocalResult::Ambiguous(a, b) => {
            let (a, b) = (a.fix(), b.fix());
            if a.local_minus_utc() >= b.local_minus_utc() {
                a
            } else {
                b
            }
        }
        LocalResult::None => {
            let around = |d: Duration| tz.offset_from_utc_datetime(&(naive + d)).fix();
            let (a, b) = (around(Duration::days(-1)), around(Duration::days(1)));
            if a.local_minus_utc() <= b.local_minus_utc() {
                a
            } else {
                b
            }
        }
    };
    offset.from_local_datetime(&naive).unwrap()
}

pub fn fixed(naive: NaiveDateTime, offset: FixedOffset) -> At {
    offset.from_local_datetime(&naive).unwrap()
}

/// `dt.astimezone(tz)`.
pub fn into(at: &At, tz: Tz) -> At {
    at.with_timezone(&tz).fixed_offset()
}

fn offset_text(offset: &FixedOffset) -> String {
    let seconds = offset.local_minus_utc();
    let sign = if seconds < 0 { '-' } else { '+' };
    let seconds = seconds.abs();
    format!("{sign}{:02}:{:02}", seconds / 3600, (seconds % 3600) / 60)
}

/// `dt.isoformat()`.
pub fn iso(at: &At) -> String {
    let micros = at.nanosecond() / 1000;
    let clock = if micros > 0 {
        at.format("%Y-%m-%dT%H:%M:%S").to_string() + &format!(".{micros:06}")
    } else {
        at.format("%Y-%m-%dT%H:%M:%S").to_string()
    };
    clock + &offset_text(at.offset())
}

/// `dt.isoformat(timespec="seconds")`.
pub fn iso_seconds(at: &At) -> String {
    at.format("%Y-%m-%dT%H:%M:%S").to_string() + &offset_text(at.offset())
}

/// `strftime(format)` for the ASCII directives the reports use.
pub fn strftime(at: &At, format: &str) -> String {
    at.format(format).to_string()
}

/// The typed datetime the oracle prints.
pub fn typed(at: &At) -> serde_json::Value {
    serde_json::json!({ "datetime": iso(at) })
}
