//! Read-only ICS and Microsoft Graph calendar facts. Recurrence uses the
//! maintained `icalendar` and `rrule` crates behind this small adapter.

use crate::windows_zones::WINDOWS_ZONES;
use crate::{field, resolve, text, Result, SourceError};
use chrono::{
    DateTime, Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Utc, Weekday,
};
use icalendar::parser::{read_calendar, unfold, Calendar, Component, Parameter, Property};
use rrule::{RRule, RRuleSet, Tz, Unvalidated};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    pub start: DateTime<Tz>,
    pub end: DateTime<Tz>,
    pub title: String,
    pub busy: bool,
    pub personal: bool,
    pub uid: String,
    pub led: bool,
    pub recurring: bool,
}

impl Event {
    pub fn to_json(&self) -> Value {
        json!({
            "start": stamp(self.start),
            "end": stamp(self.end),
            "title": self.title,
            "busy": self.busy,
            "personal": self.personal,
            "uid": self.uid,
            "led": self.led,
            "recurring": self.recurring,
        })
    }
}

fn stamp(at: DateTime<Tz>) -> String {
    at.format("%Y-%m-%dT%H:%M:%S%:z").to_string()
}

pub fn zone(name: &str) -> Result<Tz> {
    name.parse::<chrono_tz::Tz>()
        .map(Tz::Tz)
        .map_err(|_| SourceError::value("unknown time zone"))
}

/// The zone that a Windows name means to Python's reader.
fn windows_zone(name: &str) -> Option<&'static str> {
    let at = WINDOWS_ZONES.binary_search_by_key(&name, |row| row.0);
    Some(WINDOWS_ZONES[at.ok()?].1)
}

/// The zone of a `TZID`: an IANA name, else a Windows zone name.
fn tzid_zone(name: &str) -> Result<Tz> {
    zone(name).or_else(|error| windows_zone(name).map_or(Err(error), zone))
}

/// A yearly change of a `VTIMEZONE`: the month, which weekday of it, and
/// that weekday. A count of -1 is the last one.
type Yearly = (u32, i8, Weekday);

/// One `STANDARD` or `DAYLIGHT` part: from when, how often, and its offset.
struct Onset {
    first: NaiveDateTime,
    yearly: Option<Yearly>,
    offset: i64,
}

fn yearly(rule: &str) -> Option<Yearly> {
    let (mut month, mut day) = (None, None);
    for part in rule.split(';') {
        match part.split_once('=')? {
            ("FREQ", "YEARLY") | ("INTERVAL", "1") | ("WKST", _) => {}
            ("BYMONTH", value) => month = value.parse().ok(),
            ("BYDAY", value) => day = Some(value),
            _ => return None,
        }
    }
    let day = day?;
    let (count, name) = day.split_at_checked(day.len().checked_sub(2)?)?;
    let weekday = match name {
        "MO" => Weekday::Mon,
        "TU" => Weekday::Tue,
        "WE" => Weekday::Wed,
        "TH" => Weekday::Thu,
        "FR" => Weekday::Fri,
        "SA" => Weekday::Sat,
        "SU" => Weekday::Sun,
        _ => return None,
    };
    let count = count.parse().ok().filter(|n| matches!(n, -1 | 1..=4))?;
    Some((month?, count, weekday))
}

/// Seconds east of UTC, from `+hhmm` or `-hhmm`.
fn utc_offset(text: &str) -> Option<i64> {
    let (sign, digits) = match text.split_at_checked(1)? {
        ("+", digits) => (1, digits),
        ("-", digits) => (-1, digits),
        _ => return None,
    };
    if digits.len() != 4 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let number: i64 = digits.parse().ok()?;
    Some(sign * (number / 100 * 3600 + number % 100 * 60))
}

fn onsets(block: &Component) -> Option<Vec<Onset>> {
    let onsets = block
        .components
        .iter()
        .map(|part| {
            if prop(part, "RDATE").is_some() {
                return None;
            }
            let value = |name| property_text(part, name);
            Some(Onset {
                first: NaiveDateTime::parse_from_str(&value("DTSTART")?, "%Y%m%dT%H%M%S").ok()?,
                yearly: match value("RRULE") {
                    Some(rule) => Some(yearly(&rule)?),
                    None => None,
                },
                offset: utc_offset(&value("TZOFFSETTO")?)?,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    // Parts with no rule are read only when the zone has one offset.
    let ruled = onsets.iter().all(|onset| onset.yearly.is_some());
    let fixed = onsets.iter().all(|onset| onset.offset == onsets[0].offset);
    (ruled || fixed).then_some(onsets)
}

/// The offset of the latest change at or before a wall-clock time.
fn offset_at(onsets: &[Onset], at: NaiveDateTime) -> Option<i64> {
    onsets
        .iter()
        .flat_map(|onset| {
            let changes = match onset.yearly {
                None => vec![onset.first],
                Some((month, count, weekday)) => [at.year() - 1, at.year()]
                    .into_iter()
                    .filter_map(|year| {
                        let nth = |n| NaiveDate::from_weekday_of_month_opt(year, month, weekday, n);
                        let date = match u8::try_from(count) {
                            Ok(n) => nth(n),
                            Err(_) => nth(5).or_else(|| nth(4)),
                        };
                        Some(date?.and_time(onset.first.time()))
                    })
                    .collect(),
            };
            changes
                .into_iter()
                .filter(move |change| *change >= onset.first && *change <= at)
                .map(|change| (change, onset.offset))
        })
        .max_by_key(|change| change.0)
        .map(|change| change.1)
}

/// Python reads a Windows zone name by the file's own `VTIMEZONE` block when
/// there is one. Such a block is read here only when each hour of the month
/// around `day` has the offset of the mapped zone.
fn block_agrees(block: &Component, mapped: Tz, day: NaiveDate) -> bool {
    let Some(onsets) = onsets(block) else {
        return false;
    };
    (-31..=31).all(|days| {
        let date = day + Duration::days(days);
        (0..24).all(|hour| {
            let Some(at) = date.and_hms_opt(hour, 0, 0) else {
                return false;
            };
            // A skipped hour has no time in the mapped zone.
            let Some(there) = mapped.from_local_datetime(&at).earliest() else {
                return true;
            };
            let expected = (at - there.naive_utc()).num_seconds();
            offset_at(&onsets, at) == Some(expected)
        })
    })
}

/// Python knows a zone block by its name without the outer slashes.
fn block_name(name: &str) -> &str {
    name.trim_matches('/')
}

/// The names that the events of these calendars give their times.
fn used_zones<'a>(calendars: &'a [Calendar<'a>]) -> BTreeSet<&'a str> {
    calendars
        .iter()
        .flat_map(|calendar| &calendar.components)
        .filter(|component| component.name.as_str() == "VEVENT")
        .flat_map(|event| &event.properties)
        .flat_map(|property| &property.params)
        .filter(|param| param.key.as_str().eq_ignore_ascii_case("TZID"))
        .filter_map(|param| param.val.as_ref())
        .map(|value| block_name(value.as_str()))
        .collect()
}

/// Python builds a zone from each block it does not know by name, used or
/// not, and raises for a block with a part missing.
fn whole_block(block: &Component) -> bool {
    !block.components.is_empty()
        && block.components.iter().all(|part| {
            ["DTSTART", "TZOFFSETFROM", "TZOFFSETTO"]
                .iter()
                .all(|name| prop(part, name).is_some())
        })
}

fn blocks_hold(calendars: &[Calendar], day: NaiveDate) -> bool {
    // Python keeps a block's zone for every later calendar of the run.
    let used = used_zones(calendars);
    calendars
        .iter()
        .flat_map(|calendar| &calendar.components)
        .filter(|component| component.name.as_str() == "VTIMEZONE")
        .all(|block| {
            let text = property_text(block, "TZID").unwrap_or_default();
            let name = block_name(&text);
            if zone(name).is_ok() {
                return true;
            }
            if !whole_block(block) {
                return false;
            }
            match windows_zone(name) {
                // A block that differs from its zone is read by its own
                // offsets (`window`), when each calendar that uses it has it.
                Some(mapped) if used.contains(name) => zone(mapped).is_ok_and(|mapped| {
                    block_agrees(block, mapped, day)
                        || (onsets(block).is_some() && each_user_has(calendars, name))
                }),
                _ => true,
            }
        })
}

fn each_user_has(calendars: &[Calendar], name: &str) -> bool {
    calendars.iter().all(|calendar| {
        !used_zones(std::slice::from_ref(calendar)).contains(name)
            || calendar.components.iter().any(|component| {
                component.name.as_str() == "VTIMEZONE"
                    && property_text(component, "TZID")
                        .is_some_and(|text| block_name(&text) == name)
            })
    })
}

/// A used Windows block that differs from its zone: its name and changes.
fn own_block(calendar: &Calendar, day: NaiveDate) -> Option<(String, Vec<Onset>)> {
    let used = used_zones(std::slice::from_ref(calendar));
    calendar
        .components
        .iter()
        .filter(|component| component.name.as_str() == "VTIMEZONE")
        .find_map(|block| {
            let text = property_text(block, "TZID")?;
            let name = block_name(&text);
            if zone(name).is_ok() || !used.contains(name) {
                return None;
            }
            let mapped = zone(windows_zone(name)?).ok()?;
            if block_agrees(block, mapped, day) {
                return None;
            }
            Some((name.to_owned(), onsets(block)?))
        })
}

/// Python gives a missing `TZOFFSETFROM` of a zone block as `ValueError`,
/// whether or not an event uses the block.
pub fn refused_block(source: &str) -> bool {
    let unfolded = upper_names(&unfold(source));
    read_calendar(&unfolded).is_ok_and(|calendar| {
        calendar.components.iter().any(|block| {
            let text = property_text(block, "TZID").unwrap_or_default();
            let has = |name| {
                block
                    .components
                    .iter()
                    .all(|part| prop(part, name).is_some())
            };
            block.name.as_str() == "VTIMEZONE"
                && zone(block_name(&text)).is_err()
                && !block.components.is_empty()
                && has("DTSTART")
                && has("TZOFFSETTO")
                && !has("TZOFFSETFROM")
        })
    })
}

/// The zone that a property line names, and the line without that name.
fn line_zone(line: &str) -> Option<(&str, String)> {
    let (head, value) = line.split_once(':')?;
    let mut name = None;
    let kept = head
        .split(';')
        .filter(|part| match part.split_once('=') {
            Some((key, zone)) if key.eq_ignore_ascii_case("TZID") => {
                name = Some(block_name(zone.trim_matches('"')));
                false
            }
            _ => true,
        })
        .collect::<Vec<_>>()
        .join(";");
    Some((name?, format!("{kept}:{value}")))
}

/// A clock time of a block's zone, written as the same clock time in UTC.
fn as_utc_clock(value: &str) -> String {
    value
        .split(',')
        .map(|item| {
            item.split('/')
                .map(|at| match at.len() == 15 && at.contains('T') {
                    true => format!("{at}Z"),
                    false => at.to_owned(),
                })
                .collect::<Vec<_>>()
                .join("/")
        })
        .collect::<Vec<_>>()
        .join(",")
}

/// The end of a series is a UTC instant: the same, on the block's clock.
fn until_on_clock(line: &str, onsets: &[Onset]) -> String {
    let Some(at) = line.find("UNTIL=") else {
        return line.to_owned();
    };
    let (head, rest) = line.split_at(at + "UNTIL=".len());
    let (value, tail) = rest.split_at(rest.find(';').unwrap_or(rest.len()));
    let moved = value
        .strip_suffix('Z')
        .and_then(|utc| NaiveDateTime::parse_from_str(utc, "%Y%m%dT%H%M%S").ok())
        .and_then(|utc| Some(utc + Duration::seconds(offset_at(onsets, utc)?)));
    match moved {
        Some(at) => format!("{head}{}Z{tail}", at.format("%Y%m%dT%H%M%S")),
        None => line.to_owned(),
    }
}

/// The calendar without the events of one block's zone and without the block,
/// and a calendar of only those events on the block's clock, read as UTC.
fn split_zone(unfolded: &str, zone_name: &str, onsets: &[Onset]) -> (String, String) {
    let mut rest = String::new();
    let mut theirs = String::from("BEGIN:VCALENDAR\r\n");
    let mut held: Vec<&str> = Vec::new();
    let mut open = "";
    for line in unfolded.split(['\r', '\n']).filter(|line| !line.is_empty()) {
        if open.is_empty() && matches!(line, "BEGIN:VEVENT" | "BEGIN:VTIMEZONE") {
            open = &line["BEGIN:".len()..];
        }
        if open.is_empty() {
            rest.push_str(line);
            rest.push_str("\r\n");
            continue;
        }
        held.push(line);
        if line.strip_prefix("END:") != Some(open) {
            continue;
        }
        let block = open == "VTIMEZONE"
            && held.iter().any(|line| {
                line.split_once(':')
                    .is_some_and(|(key, value)| key == "TZID" && block_name(value) == zone_name)
            });
        let used = open == "VEVENT"
            && held.iter().any(|line| {
                line.starts_with("DTSTART")
                    && line_zone(line).is_some_and(|(name, _)| name == zone_name)
            });
        if used {
            for line in &held {
                match line_zone(line) {
                    Some((name, plain)) if name == zone_name => {
                        let (head, value) = plain.split_once(':').unwrap_or((&plain, ""));
                        theirs.push_str(&format!("{head}:{}", as_utc_clock(value)));
                    }
                    _ if line.starts_with("RRULE") => {
                        theirs.push_str(&until_on_clock(line, onsets));
                    }
                    _ => theirs.push_str(line),
                }
                theirs.push_str("\r\n");
            }
        } else if !block {
            for line in &held {
                rest.push_str(line);
                rest.push_str("\r\n");
            }
        }
        held.clear();
        open = "";
    }
    theirs.push_str("END:VCALENDAR\r\n");
    (rest, theirs)
}

/// False when the `VTIMEZONE` blocks of these calendars are Python's alone to
/// read around `day`. A text that does not parse is left to `parse_ics`.
pub fn zone_blocks_hold(sources: &[&str], day: NaiveDate) -> bool {
    let unfolded: Vec<String> = sources
        .iter()
        .map(|source| upper_names(&unfold(source)))
        .collect();
    let calendars: Vec<Calendar> = unfolded
        .iter()
        .filter_map(|source| read_calendar(source).ok())
        .collect();
    blocks_hold(&calendars, day)
}

fn midnight(day: NaiveDate, tz: Tz) -> Result<DateTime<Tz>> {
    tz.from_local_datetime(&day.and_time(NaiveTime::MIN))
        .earliest()
        .ok_or_else(|| SourceError::value("no local midnight"))
}

fn prop<'a>(event: &'a Component, name: &str) -> Option<&'a Property<'a>> {
    event
        .properties
        .iter()
        .find(|property| property.name.as_str().eq_ignore_ascii_case(name))
}

/// A lone CR, which stays in its value, as `python_lines` holds it.
const LONE_CR: char = '\u{fdd0}';

fn property_text(event: &Component, name: &str) -> Option<String> {
    prop(event, name).map(|property| property.val.as_str().replace(LONE_CR, "\r"))
}

/// Python's text mode, which reads every calendar file: CR LF and a lone CR
/// each end a line.
pub fn universal_newlines(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// The lines as `icalendar` reads them, joined with CR LF. A line ends at LF
/// or CR LF only, and a blank one counts for nothing, so a fold joins across
/// it. An `END` closes the open component whatever it names. A line that
/// cannot be split is left out of an event and refuses the file elsewhere.
pub fn python_lines(source: &str) -> String {
    let mut lines: Vec<String> = Vec::new();
    for raw in source.split_inclusive('\n') {
        let line = raw
            .strip_suffix('\n')
            .map_or(raw, |line| line.strip_suffix('\r').unwrap_or(line))
            .replace('\r', "\u{fdd0}");
        if line.is_empty() {
            continue;
        }
        match (line.strip_prefix([' ', '\t']), lines.last_mut()) {
            (Some(rest), Some(last)) => last.push_str(rest),
            (Some(rest), None) => lines.push(rest.into()),
            (None, _) => lines.push(line),
        }
    }
    let mut out = String::with_capacity(source.len() + 2);
    let mut open = Vec::new();
    for line in lines {
        let mut line = content_line(line);
        if let (true, Some(name)) = (line.starts_with("END:"), open.last()) {
            line = format!("END:{name}");
        }
        if !line.contains(':') && open.last().is_some_and(|name| name == "VEVENT") {
            continue;
        }
        track(&mut open, &line);
        out.push_str(&line);
        out.push_str("\r\n");
    }
    out
}

/// The components open after `line`.
fn track(open: &mut Vec<String>, line: &str) {
    if let Some((word, name)) = line.split_once(':') {
        if word.eq_ignore_ascii_case("BEGIN") {
            open.push(name.to_ascii_uppercase());
        } else if word.eq_ignore_ascii_case("END") {
            open.pop();
        }
    }
}

/// A line with no `:` outside the parts of a calendar, which `icalendar`
/// refuses. `lines` come from `python_lines`.
pub fn bare_line(lines: &str) -> bool {
    let mut open = Vec::new();
    lines.lines().any(|line| {
        track(&mut open, line);
        !line.contains(':') && open.last().is_none_or(|name| name == "VCALENDAR")
    })
}

/// The line as `icalendar` splits it: `BEGIN:VALUE` for an opening or closing
/// line, `name;a=1:` for a property with parameters and no value, and a line
/// with no `:` for one it refuses.
fn content_line(line: String) -> String {
    let (cuts, colon) = unquoted(&line, ';', Some(':'));
    let head = &line[..colon.unwrap_or(line.len())];
    let name = &head[..cuts.first().copied().unwrap_or(head.len())];
    let word = name.trim_end().to_ascii_uppercase();
    let marker = matches!(word.as_str(), "BEGIN" | "END");
    let valid = !name.is_empty()
        && cuts.iter().enumerate().all(|(n, &cut)| {
            let end = cuts.get(n + 1).copied().unwrap_or(head.len());
            is_parameter(&head[cut + 1..end])
        });
    match colon {
        Some(colon) if marker && valid => format!("{word}:{}", &line[colon + 1..]),
        Some(_) if marker => "REFUSED".into(),
        None if valid && !marker && !cuts.is_empty() => line + ":",
        _ => line,
    }
}

/// The places of `mark` outside quotes and escapes, up to the first `stop`.
fn unquoted(text: &str, mark: char, stop: Option<char>) -> (Vec<usize>, Option<usize>) {
    let (mut marks, mut quoted, mut escaped) = (Vec::new(), false, false);
    for (at, c) in text.char_indices() {
        if escaped {
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if c == '"' {
            quoted = !quoted;
        } else if !quoted && Some(c) == stop {
            return (marks, Some(at));
        } else if !quoted && c == mark {
            marks.push(at);
        }
    }
    (marks, None)
}

/// `key=value`, where a quote may only hold a whole item of the value.
fn is_parameter(text: &str) -> bool {
    let Some((key, value)) = text.split_once('=') else {
        return false;
    };
    let key = key.trim();
    let mut start = 0;
    let mut ends = unquoted(value, ',', None).0;
    ends.push(value.len());
    !key.is_empty()
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
        && ends.into_iter().all(|end| {
            let item = &value[start..end];
            start = end + 1;
            !item.contains('"')
                || item
                    .strip_prefix('"')
                    .and_then(|item| item.strip_suffix('"'))
                    .is_some_and(|inner| !inner.contains('"'))
        })
}

fn when(property: &Property, tz: Tz) -> Result<Vec<(DateTime<Tz>, bool)>> {
    let tzid = property
        .params
        .iter()
        .find(|param| param.key.as_str().eq_ignore_ascii_case("TZID"))
        .and_then(|param| param.val.as_ref().map(|value| value.as_str().to_owned()));
    property
        .val
        .as_str()
        .split(',')
        .map(|raw| {
            if raw.len() == 8 {
                let date = NaiveDate::parse_from_str(raw, "%Y%m%d")
                    .map_err(|_| SourceError::value("bad calendar date"))?;
                return Ok((midnight(date, tz)?, true));
            }
            if let Some(utc) = raw.strip_suffix('Z') {
                let naive = NaiveDateTime::parse_from_str(utc, "%Y%m%dT%H%M%S")
                    .map_err(|_| SourceError::value("bad calendar time"))?;
                return Ok((Tz::UTC.from_utc_datetime(&naive), false));
            }
            let naive = NaiveDateTime::parse_from_str(raw, "%Y%m%dT%H%M%S")
                .map_err(|_| SourceError::value("bad calendar time"))?;
            let zone = match tzid.as_deref() {
                Some(name) => tzid_zone(name)?,
                None => tz,
            };
            zone.from_local_datetime(&naive)
                .earliest()
                .map(|at| (at, false))
                .ok_or_else(|| SourceError::value("no such local calendar time"))
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn occurrence(
    start: DateTime<Tz>,
    end: DateTime<Tz>,
    title: &str,
    busy: bool,
    personal: bool,
    led: bool,
    recurring: bool,
) -> Event {
    Event {
        start,
        end,
        title: title.to_owned(),
        busy,
        personal,
        uid: String::new(),
        led,
        recurring,
    }
}

/// RFC 5545 durations allow weeks or whole days, hours, minutes and seconds.
fn ics_duration(text: &str) -> Result<Duration> {
    let invalid = || SourceError::value("bad calendar duration");
    let text = text.strip_prefix('+').unwrap_or(text);
    if !text
        .bytes()
        .all(|byte| byte.is_ascii_digit() || b"PWDTHMS".contains(&byte))
        || !text.bytes().any(|byte| byte.is_ascii_digit())
        || text.ends_with('T')
    {
        return Err(invalid());
    }
    let (remainder, parsed) =
        iso8601::parsers::parse_duration(text.as_bytes()).map_err(|_| invalid())?;
    if !remainder.is_empty() {
        return Err(invalid());
    }
    match parsed {
        iso8601::Duration::Weeks(_)
        | iso8601::Duration::YMDHMS {
            year: 0,
            month: 0,
            millisecond: 0,
            ..
        } => {}
        _ => return Err(invalid()),
    }
    Duration::from_std(parsed.into()).map_err(|_| invalid())
}

/// The first start and end of one component, and whether it is a whole day.
fn span(event: &Component, tz: Tz) -> Result<(DateTime<Tz>, DateTime<Tz>, bool)> {
    let start_property =
        prop(event, "DTSTART").ok_or_else(|| SourceError::value("event has no start"))?;
    let (start, all_day) = *when(start_property, tz)?
        .first()
        .ok_or_else(|| SourceError::value("event has no start"))?;
    let end = match prop(event, "DTEND") {
        Some(property) => {
            when(property, tz)?
                .first()
                .ok_or_else(|| SourceError::value("bad event end"))?
                .0
        }
        None => {
            let duration = property_text(event, "DURATION")
                .map(|text| ics_duration(&text))
                .transpose()?
                .unwrap_or_else(|| {
                    if all_day {
                        Duration::days(1)
                    } else {
                        Duration::zero()
                    }
                });
            let end = start
                .naive_local()
                .checked_add_signed(duration)
                .ok_or_else(|| SourceError::value("calendar duration ends out of range"))?;
            start
                .timezone()
                .from_local_datetime(&end)
                .earliest()
                .ok_or_else(|| SourceError::value("no such local calendar time"))?
        }
    };
    // Python swaps reversed ends.
    if end < start {
        return Err(SourceError::value("event ends before it starts"));
    }
    Ok((start, end, all_day))
}

struct Facts {
    title: String,
    transparent: bool,
    personal: bool,
    led: bool,
}

fn facts(event: &Component, me: &[String]) -> Facts {
    let organizer = property_text(event, "ORGANIZER")
        .unwrap_or_default()
        .to_lowercase();
    let organizer = organizer.strip_prefix("mailto:").unwrap_or(&organizer);
    Facts {
        title: property_text(event, "SUMMARY").unwrap_or_default(),
        transparent: property_text(event, "TRANSP")
            .is_some_and(|value| value.eq_ignore_ascii_case("TRANSPARENT")),
        personal: property_text(event, "CLASS")
            .is_some_and(|value| value.eq_ignore_ascii_case("PRIVATE")),
        led: !me.is_empty() && me.iter().any(|address| address == organizer),
    }
}

/// The clock time between two instants, as Python subtracts them: in one zone
/// a clock change does not count.
fn clock_between(later: DateTime<Tz>, earlier: DateTime<Tz>) -> Duration {
    if later.timezone() == earlier.timezone() {
        later.naive_local() - earlier.naive_local()
    } else {
        later - earlier
    }
}

fn clock_add(at: DateTime<Tz>, by: Duration) -> Result<DateTime<Tz>> {
    let local = at
        .naive_local()
        .checked_add_signed(by)
        .ok_or_else(|| SourceError::value("calendar time out of range"))?;
    at.timezone()
        .from_local_datetime(&local)
        .earliest()
        .ok_or_else(|| SourceError::value("no such local calendar time"))
}

/// A `RECURRENCE-ID;RANGE=THISANDFUTURE` change: later instances move by the
/// same clock time and take its length and text.
struct Onward {
    after: DateTime<Tz>,
    shift: Duration,
    length: Duration,
    all_day: bool,
    facts: Facts,
}

fn onward(
    exceptions: &BTreeMap<DateTime<Tz>, &Component>,
    tz: Tz,
    me: &[String],
) -> Result<Vec<Onward>> {
    let mut out = Vec::new();
    for (after, event) in exceptions {
        let ranged = prop(event, "RECURRENCE-ID").is_some_and(|property| {
            property.params.iter().any(|param| {
                param.key.as_str().eq_ignore_ascii_case("RANGE")
                    && param
                        .val
                        .as_ref()
                        .is_some_and(|value| value.as_str() == "THISANDFUTURE")
            })
        });
        if ranged {
            let (start, end, all_day) = span(event, tz)?;
            out.push(Onward {
                after: *after,
                shift: clock_between(start, *after),
                length: clock_between(end, start),
                all_day,
                facts: facts(event, me),
            });
        }
    }
    Ok(out)
}

/// `RDATE` values written as `start/end` or `start/duration`.
fn periods(property: &Property, tz: Tz) -> Result<Vec<(DateTime<Tz>, Duration)>> {
    let one = |value: &str| {
        let property = Property {
            name: property.name.clone(),
            val: value.to_owned().into(),
            params: property.params.clone(),
        };
        when(&property, tz)?
            .first()
            .copied()
            .ok_or_else(|| SourceError::value("bad calendar period"))
    };
    property
        .val
        .as_str()
        .split(',')
        .map(|raw| {
            let (first, last) = raw
                .split_once('/')
                .ok_or_else(|| SourceError::value("bad calendar period"))?;
            let start = one(first)?.0;
            let length = if last.starts_with(['P', '+']) {
                ics_duration(last)?
            } else {
                clock_between(one(last)?.0, start)
            };
            if length < Duration::zero() {
                return Err(SourceError::value("event ends before it starts"));
            }
            Ok((start, length))
        })
        .collect()
}

fn occurrences(
    event: &Component,
    tz: Tz,
    from: DateTime<Tz>,
    to: DateTime<Tz>,
    me: &[String],
    exceptions: &BTreeMap<DateTime<Tz>, &Component>,
    recurring: bool,
) -> Result<Vec<Event>> {
    let (start, end, all_day) = span(event, tz)?;
    let length = end - start;
    let rule = property_text(event, "RRULE");
    // A series keeps the wall-clock end across a clock change, as Python does.
    // Ends in two zones have no one wall clock.
    if rule.is_some() && start.timezone() != end.timezone() {
        return Err(SourceError::value("series ends in another time zone"));
    }
    let wall = (rule.is_some() || all_day || prop(event, "DURATION").is_some())
        .then(|| end.naive_local() - start.naive_local());
    let mut set = match rule {
        Some(rule) => rule
            .parse::<RRule<Unvalidated>>()
            .map_err(|_| SourceError::value("bad recurrence rule"))?
            .build(start)
            .map_err(|_| SourceError::value("bad recurrence rule"))?,
        None => RRuleSet::new(start).rdate(start),
    };
    let mut lengths = BTreeMap::new();
    for property in event
        .properties
        .iter()
        .filter(|p| p.name.as_str().eq_ignore_ascii_case("RDATE"))
    {
        if property.val.as_str().contains('/') {
            for (date, length) in periods(property, tz)? {
                let date = date.with_timezone(&start.timezone());
                lengths.insert(date, length);
                set = set.rdate(date);
            }
            continue;
        }
        for (date, date_only) in when(property, tz)? {
            if date_only != all_day || date.timezone() != start.timezone() {
                return Err(SourceError::value(
                    "recurrence date has another type or time zone",
                ));
            }
            set = set.rdate(date);
        }
    }
    for property in event
        .properties
        .iter()
        .filter(|p| p.name.as_str().eq_ignore_ascii_case("EXDATE"))
    {
        for (date, date_only) in when(property, tz)? {
            // Python drops the whole day for a date on a timed series.
            if date_only != all_day {
                return Err(SourceError::value("excluded date of another type"));
            }
            set = set.exdate(date);
        }
    }
    let changes = if prop(event, "RECURRENCE-ID").is_some() {
        Vec::new()
    } else {
        onward(exceptions, tz, me)?
    };
    // An instance moved earlier can start past the window's end.
    let reach = changes
        .iter()
        .map(|change| -change.shift)
        .fold(Duration::zero(), Duration::max);
    let found = set.before(clock_add(to, reach)?).all(u16::MAX);
    if found.limited {
        return Err(SourceError::value("recurrence limit reached"));
    }
    let own = facts(event, me);
    let mut out = Vec::new();
    for instant in found.dates {
        // RECURRENCE-ID replaces this exact instant, including across a DST
        // transition. The exception component renders itself once separately.
        if exceptions.contains_key(&instant) {
            continue;
        }
        let change = changes.iter().rev().find(|change| change.after < instant);
        let (start, whole_day, text) = match change {
            Some(change) => (
                clock_add(instant, change.shift)?,
                change.all_day,
                &change.facts,
            ),
            None => (instant, all_day, &own),
        };
        let by_clock = lengths
            .get(&instant)
            .copied()
            .or_else(|| change.map(|change| change.length))
            .or(wall);
        let end = match by_clock {
            Some(by) => clock_add(start, by)?,
            None => start + length,
        };
        if start < to && (end > from || (start == end && start >= from)) {
            out.push(occurrence(
                start,
                end,
                &text.title,
                !whole_day && !text.transparent,
                text.personal,
                text.led,
                recurring,
            ));
        }
    }
    Ok(out)
}

pub fn ics_text(
    cfg: &Value,
    fixture_root: &std::path::Path,
    allowed: Option<&[String]>,
) -> Result<String> {
    let path = text(field(cfg, "path"));
    if !path.is_empty() {
        return Ok(universal_newlines(&std::fs::read_to_string(path)?));
    }
    let url = resolve(&text(field(cfg, "url")))?;
    if let Some(path) = url.strip_prefix("file://") {
        return Ok(universal_newlines(&std::fs::read_to_string(path)?));
    }
    let url = url.replacen("webcal://", "https://", 1);
    let bytes = crate::http::get_bytes(fixture_root, &url, allowed)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// Python reads property names in any case, and `begin:vevent` as
/// `BEGIN:VEVENT`. The parser here unescapes text only under upper-case names.
pub fn upper_names(unfolded: &str) -> String {
    unfolded
        .split_inclusive('\n')
        .map(|line| {
            let end = line.find([';', ':']).unwrap_or(line.len());
            let (name, rest) = line.split_at(end);
            let name = name.to_ascii_uppercase();
            if matches!(name.as_str(), "BEGIN" | "END") {
                line.to_ascii_uppercase()
            } else {
                name + rest
            }
        })
        .collect()
}

/// `source` is a calendar that both readers parse. Python walks a calendar's
/// `me` only after this; an empty, HTML or broken file is an error it catches.
pub fn is_calendar(source: &str) -> bool {
    let unfolded = upper_names(&python_lines(source));
    unfolded.starts_with("BEGIN:VCALENDAR") && read_calendar(&unfolded).is_ok()
}

/// Every `VEVENT` at any depth, in file order, as Python walks a calendar.
fn walk<'c, 'a>(components: &'c [Component<'a>], out: &mut Vec<&'c Component<'a>>) {
    for component in components {
        if component.name.as_str() == "VEVENT" {
            out.push(component);
        }
        walk(&component.components, out);
    }
}

/// With `X-WR-TIMEZONE`, Python reads the UTC and zone-less times of the
/// calendar's own events in that zone. Nested events keep theirs.
fn in_calendar_zone(calendar: &mut Calendar) {
    let Some(zone) = calendar
        .properties
        .iter()
        .find(|property| property.name.as_str() == "X-WR-TIMEZONE")
        .and_then(|property| property.val.as_str().parse::<chrono_tz::Tz>().ok())
    else {
        return;
    };
    let local = |time: &str| {
        let naive = NaiveDateTime::parse_from_str(time, "%Y%m%dT%H%M%S").ok()?;
        let at = Utc.from_utc_datetime(&naive).with_timezone(&zone);
        Some(at.format("%Y%m%dT%H%M%S").to_string())
    };
    let events = calendar.components.iter_mut();
    for event in events.filter(|component| component.name.as_str() == "VEVENT") {
        for property in &mut event.properties {
            let timed = ["DTSTART", "DTEND", "RDATE", "EXDATE", "RECURRENCE-ID"]
                .contains(&property.name.as_str());
            let tzid = property
                .params
                .iter()
                .find(|param| param.key.as_str().eq_ignore_ascii_case("TZID"))
                .map(|param| param.val.as_ref().map_or("", |value| value.as_str()));
            let utc = matches!(tzid, Some("UTC" | "Etc/UTC"));
            if !timed || (tzid.is_some() && !utc) {
                continue;
            }
            let value = property
                .val
                .as_str()
                .split_inclusive([',', '/'])
                .map(|part| {
                    let (time, mark) = part.split_at(part.trim_end_matches([',', '/']).len());
                    let time_utc = time.strip_suffix('Z').or(utc.then_some(time));
                    let moved = time_utc.and_then(&local);
                    moved.unwrap_or_else(|| time.to_owned()) + mark
                });
            property.val = value.collect::<String>().into();
            property
                .params
                .retain(|param| !param.key.as_str().eq_ignore_ascii_case("TZID"));
            property.params.push(Parameter {
                key: "TZID".into(),
                val: Some(zone.name().to_owned().into()),
            });
        }
    }
}

/// The zone `icalendar` finds for a `TZID`: the name without outer slashes,
/// a Windows name, or the end of a "globally unique" name.
fn known_zone(id: &str) -> Option<&str> {
    let clean = id.trim_matches('/');
    let suffixes = clean.match_indices('/').filter(|_| id.starts_with('/'));
    [Some(clean), windows_zone(clean)]
        .into_iter()
        .flatten()
        .chain(suffixes.map(|(at, _)| &clean[at + 1..]))
        .find(|name| zone(name).is_ok())
}

/// Rename each event's `TZID` to the zone Python uses. A name that means
/// nothing is read as local time, as in Python. A zone that only the file
/// defines stays, and the expansion refuses it.
fn name_zones(components: &mut [Component], own: &[String]) {
    for component in components {
        name_zones(&mut component.components, own);
        if component.name.as_str() != "VEVENT" {
            continue;
        }
        for property in &mut component.properties {
            property.params.retain_mut(|param| {
                if !param.key.as_str().eq_ignore_ascii_case("TZID") {
                    return true;
                }
                let Some(id) = param.val.as_ref().map(|value| value.as_str().to_owned()) else {
                    return true;
                };
                match known_zone(&id) {
                    Some(name) => param.val = Some(name.to_owned().into()),
                    None => return own.iter().any(|zone| zone == id.trim_matches('/')),
                }
                true
            });
        }
    }
}

/// The `TZID` of every `VTIMEZONE`.
fn own_zones(components: &[Component], out: &mut Vec<String>) {
    for component in components {
        if component.name.as_str() == "VTIMEZONE" {
            let id = component
                .properties
                .iter()
                .find(|p| p.name.as_str() == "TZID");
            out.extend(id.map(|p| p.val.as_str().trim_matches('/').to_owned()));
        }
        own_zones(&component.components, out);
    }
}

pub fn parse_ics(source: &str, day: NaiveDate, tz: Tz, me: &[String]) -> Result<Vec<Event>> {
    let from = midnight(day, tz)?;
    let to = midnight(day + Duration::days(1), tz)?;
    window(&upper_names(&python_lines(source)), day, from, to, tz, me)
}

/// The events of an unfolded calendar between two instants.
fn window(
    unfolded: &str,
    day: NaiveDate,
    from: DateTime<Tz>,
    to: DateTime<Tz>,
    tz: Tz,
    me: &[String],
) -> Result<Vec<Event>> {
    let mut calendar = read_calendar(unfolded).map_err(|_| SourceError::value("bad calendar"))?;
    if !blocks_hold(std::slice::from_ref(&calendar), day) {
        return Err(SourceError::value("a zone block that Python alone reads"));
    }
    if let Some((name, onsets)) = own_block(&calendar, day) {
        let (rest, theirs) = split_zone(unfolded, &name, &onsets);
        let shift = |at: NaiveDateTime, sign: i64| {
            let seconds = offset_at(&onsets, at)
                .ok_or_else(|| SourceError::value("no offset in the zone block"))?;
            Ok::<_, SourceError>(at + Duration::seconds(sign * seconds))
        };
        let clock = |at: DateTime<Tz>| {
            let at = shift(at.naive_utc(), 1)?;
            Ok::<_, SourceError>(Tz::UTC.from_utc_datetime(&at))
        };
        let mut out = window(&rest, day, from, to, tz, me)?;
        for mut event in window(&theirs, day, clock(from)?, clock(to)?, Tz::UTC, me)? {
            for at in [&mut event.start, &mut event.end] {
                let utc = shift(at.naive_utc(), -1)?;
                *at = tz.from_utc_datetime(&utc);
            }
            out.push(event);
        }
        out.sort_by_key(|event| event.start);
        return Ok(out);
    }
    let mut own = Vec::new();
    own_zones(&calendar.components, &mut own);
    name_zones(&mut calendar.components, &own);
    in_calendar_zone(&mut calendar);
    let mut events = Vec::new();
    walk(&calendar.components, &mut events);
    let mut exceptions = BTreeMap::<String, BTreeMap<DateTime<Tz>, &Component>>::new();
    for event in events
        .iter()
        .copied()
        .filter(|event| prop(event, "RECURRENCE-ID").is_some())
    {
        let uid = property_text(event, "UID").unwrap_or_default();
        let original = prop(event, "RECURRENCE-ID").expect("filtered recurrence id");
        for (instant, _) in when(original, tz)? {
            exceptions
                .entry(uid.clone())
                .or_default()
                .insert(instant, event);
        }
    }
    // Python knows a series by its UID; events with no UID share one name.
    let name = |event: &Component| property_text(event, "UID").unwrap_or_else(|| "None".into());
    let series = events
        .iter()
        .filter(|event| prop(event, "RRULE").is_some() || prop(event, "RECURRENCE-ID").is_some())
        .map(|event| name(event))
        .collect::<std::collections::BTreeSet<_>>();
    let empty = BTreeMap::new();
    let mut out = Vec::new();
    for event in events {
        let uid = property_text(event, "UID").unwrap_or_default();
        let replacements = if prop(event, "RECURRENCE-ID").is_some() {
            &empty
        } else {
            exceptions.get(&uid).unwrap_or(&empty)
        };
        let recurring = series.contains(&name(event));
        out.extend(occurrences(
            event,
            tz,
            from,
            to,
            me,
            replacements,
            recurring,
        )?);
    }
    for event in &mut out {
        event.start = event.start.with_timezone(&tz);
        event.end = event.end.with_timezone(&tz);
    }
    Ok(out)
}

fn graph_time(value: &Value, tz: Tz) -> Result<DateTime<Tz>> {
    let raw = text(field(value, "dateTime"));
    let naive = NaiveDateTime::parse_from_str(raw.trim_end_matches('Z'), "%Y-%m-%dT%H:%M:%S%.f")
        .map_err(|_| SourceError::value("bad Graph calendar time"))?;
    Ok(Utc.from_utc_datetime(&naive).with_timezone(&tz))
}

pub fn graph_events(
    cfg: &Value,
    day: NaiveDate,
    tz: Tz,
    fetch: crate::connectors::Fetch,
) -> Result<Vec<Event>> {
    let _token = resolve(&text(field(cfg, "token")))?;
    let api = text(field(cfg, "api"));
    let api = if api.is_empty() {
        crate::connectors::GRAPH_API
    } else {
        api.trim_end_matches('/')
    };
    graph_calendar(day, tz, api, fetch)
}

/// Read one Graph calendar day. The supplied transport owns authentication.
pub fn graph_calendar(
    day: NaiveDate,
    tz: Tz,
    api: &str,
    fetch: crate::connectors::Fetch,
) -> Result<Vec<Event>> {
    let start = midnight(day, tz)?
        .with_timezone(&Utc)
        .format("%Y-%m-%dT%H:%M:%SZ");
    let end = midnight(day + Duration::days(1), tz)?
        .with_timezone(&Utc)
        .format("%Y-%m-%dT%H:%M:%SZ");
    let data = fetch(&format!("{api}/me/calendarView?startDateTime={start}&endDateTime={end}&$select=id,subject,start,end,showAs,isAllDay,sensitivity,isOrganizer,type&$top=100"))?;
    let mut out = Vec::new();
    for event in field(&data, "value")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
    {
        let show = text(field(event, "showAs"));
        let busy = !matches!(show.as_str(), "free" | "workingElsewhere")
            && field(event, "isAllDay") != Some(&Value::Bool(true));
        let id = text(field(event, "id"));
        out.push(Event {
            start: graph_time(object_field(event, "start"), tz)?,
            end: graph_time(object_field(event, "end"), tz)?,
            title: text(field(event, "subject")),
            busy,
            personal: matches!(
                text(field(event, "sensitivity")).as_str(),
                "personal" | "private"
            ),
            uid: if id.is_empty() {
                String::new()
            } else {
                format!("outlook:{id}")
            },
            led: field(event, "isOrganizer") == Some(&Value::Bool(true)),
            recurring: matches!(
                text(field(event, "type")).as_str(),
                "occurrence" | "exception"
            ),
        });
    }
    Ok(out)
}

fn object_field<'a>(value: &'a Value, key: &str) -> &'a Value {
    field(value, key).unwrap_or(&Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recurrence_exdate_and_private_organizer_survive() {
        let source = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:s\r\nDTSTART;TZID=America/New_York:20261019T090000\r\nRRULE:FREQ=DAILY;COUNT=3\r\nEXDATE;TZID=America/New_York:20261020T090000\r\nSUMMARY:Review\r\nCLASS:PRIVATE\r\nORGANIZER:mailto:me@example.com\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
        let day = NaiveDate::from_ymd_opt(2026, 10, 21).unwrap();
        let rows = parse_ics(
            source,
            day,
            zone("America/New_York").unwrap(),
            &["me@example.com".into()],
        )
        .unwrap();
        assert_eq!(rows.len(), 1);
        assert!(rows[0].personal && rows[0].led && rows[0].recurring);
        assert_eq!(rows[0].start, rows[0].end);
    }

    #[test]
    fn recurrence_exceptions_replace_master_instants_once_across_dst() {
        let source = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:s\r\nDTSTART;TZID=America/New_York:20261030T090000\r\nDTEND;TZID=America/New_York:20261030T100000\r\nRRULE:FREQ=DAILY;COUNT=4\r\nSUMMARY:Original\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nUID:s\r\nRECURRENCE-ID;TZID=America/New_York:20261101T090000\r\nDTSTART;TZID=America/New_York:20261101T103000\r\nDTEND;TZID=America/New_York:20261101T113000\r\nSUMMARY:Moved\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nUID:s\r\nRECURRENCE-ID;TZID=America/New_York:20261102T090000\r\nDTSTART;TZID=America/New_York:20261102T090000\r\nSUMMARY:Cancelled\r\nSTATUS:CANCELLED\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
        let moved = parse_ics(
            source,
            NaiveDate::from_ymd_opt(2026, 11, 1).unwrap(),
            zone("America/New_York").unwrap(),
            &[],
        )
        .unwrap();
        let cancelled = parse_ics(
            source,
            NaiveDate::from_ymd_opt(2026, 11, 2).unwrap(),
            zone("America/New_York").unwrap(),
            &[],
        )
        .unwrap();
        assert_eq!(
            moved
                .iter()
                .map(|event| event.title.as_str())
                .collect::<Vec<_>>(),
            ["Moved"]
        );
        assert_eq!(
            moved[0].start.format("%Y-%m-%dT%H:%M:%S%:z").to_string(),
            "2026-11-01T10:30:00-05:00"
        );
        assert_eq!(
            cancelled
                .iter()
                .map(|event| event.title.as_str())
                .collect::<Vec<_>>(),
            ["Cancelled"]
        );
    }

    /// Outlook's block of a zone, in summer and after the clocks go back.
    #[test]
    fn a_windows_zone_block_is_read_on_both_sides_of_a_clock_change() {
        let part = |name: &str, from: &str, to: &str, rule: &str| {
            format!("BEGIN:{name}\r\nDTSTART:16010101T030000\r\nTZOFFSETFROM:{from}\r\nTZOFFSETTO:{to}\r\nRRULE:FREQ=YEARLY;{rule}\r\nEND:{name}\r\n")
        };
        let file = |zone: &str, parts: String, date: &str| {
            format!("BEGIN:VCALENDAR\r\nBEGIN:VTIMEZONE\r\nTZID:{zone}\r\n{parts}END:VTIMEZONE\r\nBEGIN:VEVENT\r\nUID:a\r\nDTSTART;TZID={zone}:{date}T143000\r\nSUMMARY:Synthetic\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n")
        };
        let utc = |source: &str, month, day| {
            let day = NaiveDate::from_ymd_opt(2026, month, day).unwrap();
            let events = parse_ics(source, day, zone("UTC").unwrap(), &[]).unwrap();
            events[0].start.format("%H:%M").to_string()
        };
        let eastern = part("STANDARD", "-0400", "-0500", "BYDAY=1SU;BYMONTH=11")
            + &part("DAYLIGHT", "-0500", "-0400", "BYDAY=2SU;BYMONTH=3");
        let summer = file("Eastern Standard Time", eastern, "20260715");
        assert_eq!(utc(&summer, 7, 15), "18:30");
        // The last Sunday of October 2026 is the 25th.
        let europe = part("STANDARD", "+0200", "+0100", "BYDAY=-1SU;BYMONTH=10")
            + &part("DAYLIGHT", "+0100", "+0200", "BYDAY=-1SU;BYMONTH=3");
        let autumn = file("W. Europe Standard Time", europe, "20261026");
        assert_eq!(utc(&autumn, 10, 26), "13:30");
    }

    #[test]
    fn a_series_past_the_expansion_limit_is_an_error_not_a_short_list() {
        let text = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:synthetic\r\n\
                    DTSTART:20150101T000000Z\r\nDTEND:20150101T001000Z\r\n\
                    RRULE:FREQ=HOURLY\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
        let day = NaiveDate::from_ymd_opt(2026, 11, 30).unwrap();
        assert!(parse_ics(text, day, zone("UTC").unwrap(), &[]).is_err());
    }
}
