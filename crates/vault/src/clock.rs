//! The pinned clock: the one place that reads `CAREERBREW_NOW`.
//!
//! Python's `calendar.now()` reads the variable with `datetime.fromisoformat`.
//! An aware time keeps its own offset, a naive one is in the settings zone,
//! and an empty value is no pin. Every Rust reader starts here, so a story can
//! pin its clock without seconds and still get one answer (#1935).

use chrono::{
    DateTime, Datelike, FixedOffset, NaiveDate, NaiveDateTime, NaiveTime, Offset, TimeZone, Utc,
};
use std::env::VarError;

/// The variable that pins the clock. Tests set it, and a command sets it for
/// itself so that all its parts read one instant (`rust16::pin_clock`).
pub const VAR: &str = "CAREERBREW_NOW";

/// The variable's text, for a caller that refuses an empty or a non-text pin.
/// A final `Z` reads as `+00:00`, as Python writes that time back (#2081).
/// A `T` time to the minute reads with `:00` seconds, for the same reason (#2144).
pub fn read() -> Result<String, VarError> {
    std::env::var(VAR).map(numeric_utc).map(with_seconds)
}

fn with_seconds(mut text: String) -> String {
    let b = text.as_bytes();
    let to_the_minute = b.len() >= 16
        && b[10] == b'T'
        && b[13] == b':'
        && [11, 12, 14, 15].iter().all(|&i| b[i].is_ascii_digit())
        && matches!(b.get(16), None | Some(b'+' | b'-'));
    if to_the_minute {
        text.insert_str(16, ":00");
    }
    text
}

/// Several readers check the pin's length and offset, so `Z` changes here once.
fn numeric_utc(text: String) -> String {
    match text.strip_suffix('Z') {
        Some(rest) => format!("{rest}+00:00"),
        None => text,
    }
}

/// The variable's exact bytes, to hand on to a child process.
pub fn raw() -> Option<std::ffi::OsString> {
    std::env::var_os(VAR)
}

/// The pin's text; None when it is unset or empty.
pub fn text() -> Option<String> {
    read().ok().filter(|value| !value.is_empty())
}

/// The pin as a wall time and its own offset, if it has one. None when there
/// is no pin or Python would refuse it.
pub fn pinned() -> Option<(NaiveDateTime, Option<FixedOffset>)> {
    parse(&text()?).ok()
}

/// The pin as an instant. None also for a naive pin: its zone is a setting.
pub fn aware() -> Option<DateTime<FixedOffset>> {
    aware_at(&text()?)
}

/// `fromisoformat` for a time with an offset.
pub fn aware_at(text: &str) -> Option<DateTime<FixedOffset>> {
    let (naive, offset) = parse(text).ok()?;
    offset?.from_local_datetime(&naive).single()
}

/// `datetime.fromisoformat` for `YYYY-MM-DD`, then optionally `T` or a space,
/// `HH[:MM[:SS]]` with an optional `.f+` or `,f+` fraction, cut to microseconds
/// as Python does (the wall clock on Linux has nine digits), and an
/// offset `Z`, `+HH`, `+HH:MM` or `+HHMM`. Other forms Python accepts (week
/// dates, compact forms, offsets with seconds) are refused: a known gap.
pub fn parse(text: &str) -> std::result::Result<(NaiveDateTime, Option<FixedOffset>), String> {
    let bad = || format!("Invalid isoformat string: {text:?}");
    if !text.is_ascii() || text.len() < 10 {
        return Err(bad());
    }
    let day = date(&text[..10]).map_err(|_| bad())?;
    if text.len() == 10 {
        return Ok((day.and_time(NaiveTime::MIN), None));
    }
    if !matches!(&text[10..11], "T" | " ") {
        return Err(bad());
    }
    let rest = &text[11..];
    let split = rest.find(['Z', '+', '-']).unwrap_or(rest.len());
    let (clock, zone) = rest.split_at(split);
    let (hms, fraction) = match clock.split_once(['.', ',']) {
        Some((hms, fraction)) => (hms, Some(fraction)),
        None => (clock, None),
    };
    let parts: Vec<&str> = hms.split(':').collect();
    if parts.is_empty() || parts.len() > 3 || parts.iter().any(|p| !two_digits(p)) {
        return Err(bad());
    }
    let field = |i: usize| parts.get(i).map_or(0, |p| p.parse::<u32>().unwrap());
    let micros = match fraction {
        None => 0,
        Some(f) if !f.is_empty() && f.bytes().all(|b| b.is_ascii_digit()) => {
            format!("{:0<6}", &f[..f.len().min(6)])
                .parse::<u32>()
                .unwrap()
        }
        Some(_) => return Err(bad()),
    };
    let time =
        NaiveTime::from_hms_micro_opt(field(0), field(1), field(2), micros).ok_or_else(bad)?;
    let offset = match zone {
        "" => None,
        "Z" => Some(Utc.fix()),
        _ => {
            let sign = if zone.starts_with('-') { -1 } else { 1 };
            let digits = zone[1..].replace(':', "");
            let digits = if zone.len() == 3 {
                format!("{digits}00")
            } else {
                digits
            };
            let shape = matches!(zone.len(), 3 | 5 | 6)
                && (zone.len() != 6 || &zone[3..4] == ":")
                && digits.len() == 4
                && digits.bytes().all(|b| b.is_ascii_digit());
            if !shape {
                return Err(bad());
            }
            let (h, m): (i32, i32) = (digits[..2].parse().unwrap(), digits[2..].parse().unwrap());
            if h > 23 || m > 59 {
                return Err(bad());
            }
            Some(FixedOffset::east_opt(sign * (h * 3600 + m * 60)).ok_or_else(bad)?)
        }
    };
    Ok((day.and_time(time), offset))
}

fn two_digits(part: &str) -> bool {
    part.len() == 2 && part.bytes().all(|b| b.is_ascii_digit())
}

/// `date.fromisoformat` for `YYYY-MM-DD`.
pub fn date(text: &str) -> std::result::Result<NaiveDate, String> {
    let b = text.as_bytes();
    let shape = b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && [0, 1, 2, 3, 5, 6, 8, 9]
            .iter()
            .all(|&i| b[i].is_ascii_digit());
    if !shape {
        return Err("not an ISO date".into());
    }
    // Python's years start at 1.
    NaiveDate::parse_from_str(text, "%Y-%m-%d")
        .ok()
        .filter(|day| day.year() > 0)
        .ok_or_else(|| "not a calendar date".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_final_z_reads_as_a_numeric_offset() {
        let read = |text: &str| numeric_utc(text.to_owned());
        assert_eq!(read("2026-11-20T09:00:00Z"), "2026-11-20T09:00:00+00:00");
        assert_eq!(
            read("2026-11-20T09:00:00-04:00"),
            "2026-11-20T09:00:00-04:00"
        );
        assert!(parse(&read("2026-11-20Z")).is_err());
    }

    #[test]
    fn a_time_to_the_minute_reads_with_seconds() {
        let read = |text: &str| with_seconds(text.to_owned());
        for (text, want) in [
            ("2026-10-19T09:00", "2026-10-19T09:00:00"),
            ("2026-10-19T09:00-04:00", "2026-10-19T09:00:00-04:00"),
            ("2026-10-19T09:00:30", "2026-10-19T09:00:30"),
            ("2026-10-19 09:00", "2026-10-19 09:00"),
            ("2026-10-19", "2026-10-19"),
            ("2026-10-19T09", "2026-10-19T09"),
            ("2026-10-19T9:00:00", "2026-10-19T9:00:00"),
        ] {
            assert_eq!(read(text), want);
        }
    }

    #[test]
    fn an_offset_needs_no_seconds() {
        for text in [
            "2026-10-19T23:30-05:00",
            "2026-10-19T23:30:00-05:00",
            "2026-10-19 23:30:00-05:00",
            "2026-10-19T23:30:00.000000-0500",
        ] {
            let at = aware_at(text).unwrap();
            assert_eq!(at.to_rfc3339(), "2026-10-19T23:30:00-05:00", "{text}");
        }
        let utc = aware_at("2026-10-19T09:00Z").unwrap();
        assert_eq!(utc.to_rfc3339(), "2026-10-19T09:00:00+00:00");
    }

    /// A command pins the wall clock with `to_rfc3339`, which prints nine
    /// digits on Linux. Every part must read that pin back.
    #[test]
    fn a_fraction_is_cut_to_microseconds() {
        for text in [
            "2026-10-19T23:30:00.123456789-05:00",
            "2026-10-19T23:30:00.123456-05:00",
        ] {
            let at = aware_at(text).unwrap();
            assert_eq!(
                at.to_rfc3339(),
                "2026-10-19T23:30:00.123456-05:00",
                "{text}"
            );
        }
        assert!(parse("2026-10-19T23:30:00.-05:00").is_err());
    }

    #[test]
    fn a_naive_time_has_no_instant() {
        for text in ["2026-10-19T09:00", "2026-10-19T09:00:00", "2026-10-19"] {
            let (_, offset) = parse(text).unwrap();
            assert_eq!(offset, None, "{text}");
            assert_eq!(aware_at(text), None, "{text}");
        }
    }

    #[test]
    fn a_text_python_refuses_is_refused() {
        for text in [
            "",
            "today",
            "0000-01-01T09:00",
            "2026-13-01T09:00",
            "2026-10-19T9:00",
            "2026-10-19T09:00+5",
        ] {
            assert!(parse(text).is_err(), "{text}");
        }
    }
}
