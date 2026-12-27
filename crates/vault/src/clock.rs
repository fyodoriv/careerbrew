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
/// A text that `parse` refuses stays as it is: without its `Z`, the date
/// `2026-11-20+00:00` would read as a time.
fn numeric_utc(text: String) -> String {
    match text.strip_suffix('Z') {
        Some(rest) if parse(&text).is_ok() => format!("{rest}+00:00"),
        _ => text,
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

/// `datetime.fromisoformat` of Python 3.12, the one reader of saved times.
///
/// A date (`2026-09-01`, `20260901`, `2026-W36-2`), then optionally any one
/// character, `HH[:MM[:SS]]` (or `HHMMSS`) with an optional `.f+` or `,f+`
/// fraction, cut to microseconds as Python does (the wall clock on Linux has
/// nine digits), and an offset `Z`, `+HH`, `+HHMM`, `+HH:MM` or `+HH:MM:SS`.
/// As Python 3.12, some text may stand before an offset (see `fields`).
/// Refused, unlike Python: a fraction of a second in an offset that is not
/// zero, and a NUL character at the end of the time or of the offset: Python
/// stops reading there and takes the text (`12\0`, `12:00\0+00:00`).
pub fn parse(text: &str) -> std::result::Result<(NaiveDateTime, Option<FixedOffset>), String> {
    iso(text, false).ok_or_else(|| format!("Invalid isoformat string: {text:?}"))
}

/// For comparisons only: account for a fractional UTC offset by moving
/// its microseconds into the clock. Never use this to reformat saved text.
pub fn comparison_time(text: &str) -> Option<(NaiveDateTime, Option<FixedOffset>)> {
    iso(text, true)
}

fn iso(text: &str, comparison: bool) -> Option<(NaiveDateTime, Option<FixedOffset>)> {
    let bytes = text.as_bytes();
    if bytes.len() < 7 {
        return None;
    }
    let split = date_length(bytes);
    let day = iso_day(text.get(..split)?)?;
    let mut rest = text[split..].chars();
    if rest.next().is_none() {
        return Some((day.and_time(NaiveTime::MIN), None));
    }
    let rest = rest.as_str();
    let at = rest.find(['Z', '+', '-']).unwrap_or(rest.len());
    let (clock, zone) = rest.split_at(at);
    let trimmed = |s: &str| {
        if comparison {
            s.strip_suffix('\0').unwrap_or(s).len()
        } else {
            s.len()
        }
    };
    let ([hour, minute, second, micros], follows) = fields(&clock.as_bytes()[..trimmed(clock)])?;
    if follows && zone.is_empty() {
        return None;
    }
    let time = NaiveTime::from_hms_micro_opt(hour, minute, second, micros)?;
    let mut local = day.and_time(time);
    let offset = match zone {
        "" => None,
        "Z" => Some(Utc.fix()),
        _ if zone.starts_with('Z') => return None,
        _ => {
            let ([hour, minute, second, micros], follows) =
                fields(&zone.as_bytes()[1..trimmed(zone)])?;
            let seconds = i32::try_from(hour * 3600 + minute * 60 + second).ok()?;
            // Python reads an offset of zero seconds as UTC, fraction or not.
            if follows || (!comparison && micros != 0 && seconds != 0) {
                return None;
            }
            let sign = if zone.starts_with('-') { -1 } else { 1 };
            if seconds != 0 && micros != 0 {
                local = local.checked_sub_signed(chrono::Duration::microseconds(
                    i64::from(sign) * i64::from(micros),
                ))?;
            }
            Some(FixedOffset::east_opt(sign * seconds)?)
        }
    };
    Some((local, offset))
}

/// Where Python ends the date and looks for the separator.
fn date_length(text: &[u8]) -> usize {
    let digit = |at: usize| text.get(at).is_some_and(u8::is_ascii_digit);
    match (text.len(), text[4], text.get(5)) {
        (7, _, _) => 7,
        (length, b'-', Some(b'W')) if length > 8 && text[8] == b'-' => {
            if length > 10 && digit(10) {
                8
            } else {
                10
            }
        }
        (_, b'-', Some(b'W')) => 8,
        (_, b'-', _) => 10,
        (_, b'W', _) => {
            let end = (7..).find(|&at| !digit(at)).unwrap_or(7);
            match end {
                0..9 => end,
                _ if end % 2 == 0 => 7,
                _ => 8,
            }
        }
        _ => 8,
    }
}

/// The date part: a calendar date or an ISO week date, with or without dashes.
fn iso_day(text: &str) -> Option<NaiveDate> {
    let number = |from: usize, to: usize| -> Option<u32> {
        let part = text.get(from..to)?;
        part.bytes()
            .all(|b| b.is_ascii_digit())
            .then(|| part.parse().ok())?
    };
    let year = i32::try_from(number(0, 4)?).ok()?;
    let dashed = text.as_bytes().get(4) == Some(&b'-');
    let mut at = 4 + usize::from(dashed);
    let day = if text.as_bytes().get(at) == Some(&b'W') {
        let week = number(at + 1, at + 3)?;
        at += 3;
        let weekday = if text.len() == at {
            1
        } else {
            if (text.as_bytes()[at] == b'-') != dashed {
                return None;
            }
            at += usize::from(dashed);
            if text.len() != at + 1 {
                return None;
            }
            number(at, at + 1)?
        };
        let weekday =
            chrono::Weekday::try_from(u8::try_from(weekday.checked_sub(1)?).ok()?).ok()?;
        NaiveDate::from_isoywd_opt(year, week, weekday)?
    } else {
        let month = number(at, at + 2)?;
        at += 2;
        if (text.as_bytes().get(at) == Some(&b'-')) != dashed {
            return None;
        }
        at += usize::from(dashed);
        if text.len() != at + 2 {
            return None;
        }
        NaiveDate::from_ymd_opt(year, month, number(at, at + 2)?)?
    };
    // Python's years are 1 to 9999.
    (year > 0 && (1..=9999).contains(&day.year())).then_some(day)
}

/// CPython 3.12's `parse_hh_mm_ss_ff`, over the time or over the offset:
/// `[hour, minute, second, micros]`, and whether something follows them.
/// The time may have such a rest only before an offset. It is one character
/// after a whole field (`12:00x`, `12:00.`), or anything after a fraction of
/// six digits.
fn fields(text: &[u8]) -> Option<([u32; 4], bool)> {
    let digit = |at: usize| {
        text.get(at)
            .filter(|b| b.is_ascii_digit())
            .map(|b| u32::from(b - b'0'))
    };
    let mut out = [0u32; 4];
    let mut at = 0;
    let mut colons = false;
    for index in 0..3 {
        out[index] = digit(at)? * 10 + digit(at + 1)?;
        let next = text.get(at + 2);
        at += 3;
        if index == 0 {
            colons = next == Some(&b':');
        }
        if at >= text.len() {
            return Some((out, next.is_some()));
        }
        match next {
            Some(b':') if colons => {}
            Some(b'.' | b',') => break,
            _ if !colons => at -= 1,
            _ => return None,
        }
    }
    let rest = &text[at..];
    let mut scale = 100_000;
    for place in 0..rest.len().min(6) {
        out[3] += digit(at + place)? * scale;
        scale /= 10;
    }
    let follows = rest.iter().any(|b| !b.is_ascii_digit());
    Some((out, follows))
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
        // Python takes a dot with no digits before an offset, and nowhere else.
        let at = aware_at("2026-10-19T23:30:00.-05:00").unwrap();
        assert_eq!(at.to_rfc3339(), "2026-10-19T23:30:00-05:00");
        assert!(parse("2026-10-19T23:30:00.").is_err());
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
