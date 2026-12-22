//! `calendar.events_for` for local `.ics` files, as the planner reads it.
//!
//! Only busy events matter to a plan, so only those are kept. Times are local
//! wall-clock microseconds since the epoch, as the planner's are.
//!
//! `load` refuses (None) every calendar this port could read differently
//! from Python: a remote calendar (`graph`, or an `ics` link, which is a
//! `keychain:`, `op:` or `env:` reference), an unreadable file, and the ICS
//! parts the shared parser does not read. A missing file is Python's
//! `ics: FileNotFoundError` note.
use crate::planner::DAY_US;
use careerbrew_sources::calendar;
use careerbrew_vault::canon::Canon;
use careerbrew_vault::store::Store;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The calendar settings file, under the data root.
pub const FILE: &str = "day/calendars.yaml";

const MISSING: &str = "ics: FileNotFoundError";

/// One busy event.
pub struct Meeting {
    pub start: i64,
    pub end: i64,
    pub title: String,
    /// `isoformat(timespec="minutes")`, with the event's own offset.
    pub start_text: String,
    pub end_text: String,
}

#[derive(Default)]
pub struct Calendar {
    /// Any calendar is configured.
    pub connected: bool,
    /// `events_for`'s notes; the same for every day.
    pub errors: Vec<String>,
    days: BTreeMap<i64, Vec<Meeting>>,
}

impl Calendar {
    /// The busy events of one loaded day, by start.
    pub fn day(&self, day: i64) -> &[Meeting] {
        self.days.get(&day).map_or(&[], Vec::as_slice)
    }
}

/// The configured `.ics` paths; None refuses any other source.
fn paths(store: &Store, root: &Path, home: &Path) -> Option<Vec<PathBuf>> {
    let file = root.join(FILE);
    let top = match store.read_yaml(&file, Canon::Null, false).ok()? {
        Canon::Null => return Some(Vec::new()),
        Canon::Map(top) => top,
        _ => return None,
    };
    let rows = match field(&top, "calendars") {
        None => return Some(Vec::new()),
        Some(Canon::List(rows)) => rows,
        Some(_) => return None,
    };
    let mut out = Vec::new();
    for row in rows {
        let Canon::Map(row) = row else {
            return None;
        };
        if !matches!(field(row, "kind"), Some(Canon::Str(k)) if k == "ics") {
            return None;
        }
        // `me` only says who led a meeting, which a plan does not print.
        if field(row, "url").is_some() || field(row, "token").is_some() {
            return None;
        }
        let Some(Canon::Str(path)) = field(row, "path") else {
            return None;
        };
        let path = match path.strip_prefix("~/") {
            Some(rest) => home.join(rest),
            None => PathBuf::from(path),
        };
        // A relative path depends on the folder the command runs in.
        if !path.is_absolute() {
            return None;
        }
        out.push(path);
    }
    Some(out)
}

fn field<'a>(fields: &'a [(Canon, Canon)], name: &str) -> Option<&'a Canon> {
    fields
        .iter()
        .find(|(k, _)| matches!(k, Canon::Str(k) if k == name))
        .map(|(_, v)| v)
}

/// A lower-case property, parameter or component name. Python reads these;
/// the shared parser matches upper case only.
fn lower_name(line: &str) -> bool {
    let (mut quoted, mut naming) = (false, true);
    for c in line.chars() {
        match c {
            '"' => quoted = !quoted,
            ':' if !quoted => break,
            ';' if !quoted => naming = true,
            '=' => naming = false,
            _ if naming && c.is_ascii_lowercase() => return true,
            _ => {}
        }
    }
    let upper = line.to_ascii_uppercase();
    (upper.starts_with("BEGIN:") || upper.starts_with("END:")) && line != upper
}

/// False for the parts the shared parser drops or reads another way.
fn plain_ics(text: &str) -> bool {
    let unfolded = text
        .replace("\r\n ", "")
        .replace("\r\n\t", "")
        .replace("\n ", "")
        .replace("\n\t", "");
    unfolded.starts_with("BEGIN:VCALENDAR")
        && unfolded.lines().all(|line| {
            !["DURATION", "RDATE", "EXRULE"]
                .iter()
                .any(|name| line.starts_with(name))
                && !line.contains(";RANGE=")
                && !lower_name(line)
                // Python unescapes text values.
                && !(line.starts_with("SUMMARY") && line.contains('\\'))
        })
}

fn wall(at: chrono::NaiveDateTime) -> i64 {
    at.and_utc().timestamp_micros()
}

/// `events_for(day)` for each of `days` (days since 1970-01-01), in the zone
/// named `zone`; `home` is where `~/` points.
pub fn load(
    store: &Store,
    root: &Path,
    home: &Path,
    zone: &str,
    days: std::ops::Range<i64>,
) -> Option<Calendar> {
    let paths = paths(store, root, home)?;
    let mut out = Calendar {
        connected: !paths.is_empty(),
        ..Calendar::default()
    };
    if paths.is_empty() {
        return Some(out);
    }
    let zone = calendar::zone(zone).ok()?;
    let mut texts = Vec::new();
    for path in paths {
        match std::fs::read_to_string(path) {
            Ok(text) if plain_ics(&text) => texts.push(text),
            Ok(_) => return None,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                out.errors.push(MISSING.to_string());
            }
            Err(_) => return None,
        }
    }
    let epoch = chrono::NaiveDate::from_ymd_opt(1970, 1, 1)?;
    for day in days {
        let date = epoch.checked_add_signed(chrono::Duration::days(day))?;
        let mut meetings = Vec::new();
        for text in &texts {
            for event in calendar::parse_ics(text, date, zone, &[]).ok()? {
                if !event.busy {
                    continue;
                }
                let (start, end) = (event.start.naive_local(), event.end.naive_local());
                // Python prints and compares wall-clock times only.
                if wall(end) - wall(start) > 366 * DAY_US {
                    return None;
                }
                meetings.push(Meeting {
                    start: wall(start),
                    end: wall(end),
                    title: event.title,
                    start_text: event.start.format("%Y-%m-%dT%H:%M%:z").to_string(),
                    end_text: event.end.format("%Y-%m-%dT%H:%M%:z").to_string(),
                });
            }
        }
        meetings.sort_by_key(|m| m.start);
        out.days.insert(day, meetings);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ics_parts_the_parser_drops_or_changes_are_refused() {
        let with = |line: &str| format!("BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\n{line}\r\n");
        assert!(plain_ics(&with("SUMMARY:Synthetic review")));
        assert!(plain_ics(&with(
            "DTSTART;TZID=America/Toronto:20261130T100000"
        )));
        for line in [
            "DURATION:PT1H",
            "RDATE:20261130T100000Z",
            "EXRULE:FREQ=DAILY",
            "rrule:FREQ=DAILY",
            "DTSTART;tzid=America/Toronto:20261130T100000",
            "BEGIN:vevent",
            "RECURRENCE-ID;RANGE=THISANDFUTURE:20261130T100000Z",
            "SUMMARY:Synthetic\\, review",
            // A folded line is read as one.
            "SUMMARY:Synthetic\r\n \\n review",
        ] {
            assert!(!plain_ics(&with(line)), "{line}");
        }
        assert!(!plain_ics("\u{feff}BEGIN:VCALENDAR"));
    }
}
