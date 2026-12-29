//! Read-only ICS and Microsoft Graph calendar facts. Recurrence uses the
//! maintained `icalendar` and `rrule` crates behind this small adapter.

use crate::windows_zones::WINDOWS_ZONES;
use crate::{field, resolve, text, Result, SourceError};
use chrono::{DateTime, Duration, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Utc};
use icalendar::parser::{read_calendar, Calendar, Component, Parameter, Property};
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
    let clean = block_name(name);
    zone(clean).or_else(|error| {
        windows_zone(clean)
            .and_then(|id| zone(id).ok())
            .or_else(|| {
                name.starts_with('/')
                    .then(|| {
                        clean
                            .match_indices('/')
                            .find_map(|(at, _)| zone(&clean[at + 1..]).ok())
                    })
                    .flatten()
            })
            .ok_or(error)
    })
}

/// Seconds east of UTC. Older zone definitions can include seconds.
fn utc_offset(text: &str) -> Option<i64> {
    let (sign, digits) = match text.split_at_checked(1)? {
        ("+", digits) => (1, digits),
        ("-", digits) => (-1, digits),
        _ => (1, text),
    };
    if !matches!(digits.len(), 4 | 6) || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let hours = digits[..2].parse::<i64>().ok()?;
    let minutes = digits[2..4].parse::<i64>().ok()?;
    let seconds = digits.get(4..6).unwrap_or("0").parse::<i64>().ok()?;
    Some(sign * (hours * 3600 + minutes * 60 + seconds))
}

/// The recurrence lives on the zone's wall clock. UTC here only gives
/// rrule a clock with no daylight transitions of its own.
struct Onset {
    changes: RRuleSet,
    standard: bool,
    from: i64,
    offset: i64,
}

fn wall_time(raw: &str) -> Option<DateTime<Tz>> {
    let raw = raw.trim_end_matches('Z');
    let time = if raw.len() == 8 {
        NaiveDate::parse_from_str(raw, "%Y%m%d")
            .ok()?
            .and_time(NaiveTime::MIN)
    } else {
        NaiveDateTime::parse_from_str(raw, "%Y%m%dT%H%M%S").ok()?
    };
    Some(Tz::UTC.from_utc_datetime(&time))
}

fn onset(part: &Component) -> Option<Onset> {
    let start = wall_time(&property_text(part, "DTSTART")?)?;
    let from = utc_offset(&property_text(part, "TZOFFSETFROM")?)?;
    let offset = utc_offset(&property_text(part, "TZOFFSETTO")?)?;
    let mut changes = RRuleSet::new(start).rdate(start);
    for property in &part.properties {
        let name = property.name.as_str();
        let value = property.val.as_str();
        match name {
            "RRULE" | "EXRULE" => {
                let rule = value
                    .to_ascii_uppercase()
                    .parse::<RRule<Unvalidated>>()
                    .ok()?;
                let rule = rule.validate(start).ok()?;
                changes = if name == "EXRULE" {
                    changes.exrule(rule)
                } else {
                    changes.rrule(rule)
                };
            }
            "RDATE" | "EXDATE" => {
                for item in value.split(',') {
                    let at = wall_time(item)?;
                    changes = if name == "RDATE" {
                        changes.rdate(at)
                    } else {
                        changes.exdate(at)
                    };
                }
            }
            _ => {}
        }
    }
    Some(Onset {
        changes,
        standard: part.name.as_str() == "STANDARD",
        from,
        offset,
    })
}

fn onsets(block: &Component) -> Option<Vec<Onset>> {
    if block.components.is_empty() {
        return None;
    }
    block.components.iter().map(onset).collect()
}

#[derive(Clone, Copy)]
enum Clock {
    Wall,
    Utc,
}

/// dateutil uses the first standard offset before the first transition.
/// Equal transitions keep the first component in file order.
fn offset_at(onsets: &[Onset], at: NaiveDateTime, clock: Clock) -> Option<i64> {
    if let [only] = onsets {
        return Some(only.offset);
    }
    let mut latest = None;
    let mut chosen = onsets
        .iter()
        .find(|part| part.standard)
        .or_else(|| onsets.first())?;
    for part in onsets {
        // Each transition is written on the clock in force before it.
        // Search that clock, then compare candidates on the requested clock.
        let shift = match clock {
            Clock::Wall => Duration::zero(),
            Clock::Utc => Duration::seconds(part.from),
        };
        let changes = part
            .changes
            .clone()
            .before(Tz::UTC.from_utc_datetime(&(at + shift)))
            .all(u16::MAX);
        if changes.limited {
            return None;
        }
        if let Some(last) = changes.dates.last().map(|date| *date - shift) {
            if latest.is_none_or(|previous| last > previous) {
                latest = Some(last);
                chosen = part;
            }
        }
    }
    Some(chosen.offset)
}

/// Python knows a zone block by its name without the outer slashes.
fn block_name(name: &str) -> &str {
    name.trim_matches('/')
}

/// The zone names that events use in this file.
fn used_zones<'a>(calendar: &'a Calendar) -> BTreeSet<&'a str> {
    calendar
        .components
        .iter()
        .filter(|component| component.name.as_str() == "VEVENT")
        .flat_map(|event| &event.properties)
        .flat_map(|property| &property.params)
        .filter(|param| param.key.as_str().eq_ignore_ascii_case("TZID"))
        .filter_map(|param| param.val.as_ref())
        .map(|value| block_name(value.as_str()))
        .collect()
}

/// The first definition of each TZID lasts for one ordered calendar read.
/// A mapped Windows name is cached too if an event used it before any block.
#[derive(Default)]
pub struct ZoneBlocks {
    definitions: BTreeMap<String, Option<Vec<Onset>>>,
}

impl ZoneBlocks {
    fn blocks_hold(&mut self, calendar: &Calendar) -> bool {
        for block in calendar
            .components
            .iter()
            .filter(|c| c.name.as_str() == "VTIMEZONE")
        {
            let Some(text) = property_text(block, "TZID") else {
                // icalendar only registers a component with a TZID.
                continue;
            };
            let name = block_name(&text);
            if zone(name).is_ok() || self.definitions.contains_key(name) {
                continue;
            }
            let Some(parts) = onsets(block) else {
                return false;
            };
            self.definitions.insert(name.to_owned(), Some(parts));
        }
        for name in used_zones(calendar) {
            if windows_zone(name).is_some() {
                self.definitions.entry(name.to_owned()).or_default();
            }
        }
        true
    }

    /// A bad zone definition skips the file even if no event uses the zone.
    /// Other parse failures still stop preflight before any side effect.
    pub fn parse(
        &mut self,
        source: &str,
        day: NaiveDate,
        tz: Tz,
        me: &[String],
    ) -> Result<Option<Vec<Event>>> {
        let unfolded = upper_names(&python_lines(source));
        let mut calendar =
            read_calendar(&unfolded).map_err(|_| SourceError::value("bad calendar"))?;
        in_calendar_zone(&mut calendar);
        let components = std::mem::take(&mut calendar.components);
        walk_calendar(components, &mut calendar.components);
        if !self.blocks_hold(&calendar) {
            return Ok(None);
        }
        let from = midnight(day, tz)?;
        let to = midnight(day + Duration::days(1), tz)?;
        let mut events = calendar
            .components
            .into_iter()
            .filter(|event| event.name.as_str() == "VEVENT")
            .collect::<Vec<_>>();
        if self.definitions.values().all(Option::is_none) {
            return window(events.iter().collect(), from, to, tz, me).map(Some);
        }
        // A series and its overrides expand on the master's clock.
        let mut series = BTreeMap::new();
        for event in &events {
            if prop(event, "RECURRENCE-ID").is_some() {
                continue;
            }
            if let Some(id) = prop(event, "DTSTART").and_then(tzid) {
                if self.block(id).is_some()
                    && ["RRULE", "RDATE", "DURATION", "EXDATE"]
                        .iter()
                        .any(|name| prop(event, name).is_some())
                {
                    series.insert(property_text(event, "UID"), id.to_owned());
                }
            }
        }
        let mut groups = BTreeMap::<Option<&str>, Vec<&Component>>::new();
        for event in &mut events {
            let frame = series.get(&property_text(event, "UID")).map(String::as_str);
            self.keep_elapsed_end(event)?;
            for property in &mut event.properties {
                self.convert_property(property, frame)?;
            }
            groups.entry(frame).or_default().push(event);
        }
        let mut out = Vec::new();
        for (name, group) in groups {
            let Some(parts) = name.and_then(|id| self.block(id)) else {
                out.extend(window(group, from, to, tz, me)?);
                continue;
            };
            let local = |at: DateTime<Tz>| {
                on_clock(parts, at.naive_utc()).map(|wall| Tz::UTC.from_utc_datetime(&wall))
            };
            for mut event in window(group, local(from)?, local(to)?, Tz::UTC, me)? {
                for at in [&mut event.start, &mut event.end] {
                    *at = tz.from_utc_datetime(&to_utc(parts, at.naive_utc())?);
                }
                out.push(event);
            }
        }
        out.sort_by_key(|event| event.start);
        Ok(Some(out))
    }

    fn block(&self, id: &str) -> Option<&[Onset]> {
        self.definitions.get(block_name(id))?.as_deref()
    }

    /// Python adds the real duration of a mixed-zone event to the start
    /// on its own clock. During a repeated hour this can give a later end
    /// than converting the original UTC end directly to local time.
    fn keep_elapsed_end(&self, event: &mut Component) -> Result<()> {
        let Some(start) = event
            .properties
            .iter()
            .find(|p| p.name.as_str() == "DTSTART")
        else {
            return Ok(());
        };
        let Some(zone) = start
            .params
            .iter()
            .find(|p| p.key.as_str().eq_ignore_ascii_case("TZID"))
        else {
            return Ok(());
        };
        let Some(id) = zone.val.as_ref().map(|v| block_name(v.as_str())) else {
            return Ok(());
        };
        let Some(index) = event
            .properties
            .iter()
            .position(|p| p.name.as_str() == "DTEND")
        else {
            return Ok(());
        };
        let end = &event.properties[index];
        let Some(parts) = self.block(id) else {
            return Ok(());
        };
        let start_value = start.val.as_str();
        let end_value = end.val.as_str();
        if start_value.ends_with('Z')
            || !start_value.contains('T')
            || !end_value.contains('T')
            || (!end_value.ends_with('Z') && tzid(end).is_none_or(|name| name == id))
        {
            return Ok(());
        }

        let wall = wall_time(start_value)
            .ok_or_else(|| SourceError::value("bad calendar start"))?
            .naive_utc();
        let began = to_utc(parts, wall)?;
        let mut endpoint = end.clone();
        self.convert_property(&mut endpoint, None)?;
        let ended = when(&endpoint, Tz::UTC)?
            .first()
            .ok_or_else(|| SourceError::value("bad calendar end"))?
            .0
            .naive_utc();
        let local_end = wall + (ended - began);
        let zone = zone.clone();
        let end = &mut event.properties[index];
        end.val = local_end.format("%Y%m%dT%H%M%S").to_string().into();
        end.params
            .retain(|p| !p.key.as_str().eq_ignore_ascii_case("TZID"));
        end.params.push(zone);
        Ok(())
    }

    /// A series expands in its start zone. Express other instants on that
    /// clock before rrule compares them with the generated occurrences.
    fn convert_property(&self, property: &mut Property, frame: Option<&str>) -> Result<()> {
        let target = frame.and_then(|id| self.block(id));
        let value = property.val.as_str();
        match property.name.as_str() {
            "RRULE" => {
                if let Some(parts) = target {
                    property.val = until_on_clock(value, parts)?.into();
                }
                return Ok(());
            }
            "DTSTART" | "DTEND" | "RECURRENCE-ID" | "RDATE" | "EXDATE" => {}
            _ => return Ok(()),
        }
        let id = tzid(property);
        let origin = id.and_then(|name| self.block(name));
        if origin.is_none() && target.is_none() {
            return Ok(());
        }
        let convert = |item: &str| -> Result<String> {
            let utc = item.ends_with('Z');
            if (!utc && id.is_none()) || !item.contains('T') || item.starts_with('P') {
                return Ok(item.to_owned());
            }
            let at = wall_time(item)
                .ok_or_else(|| SourceError::value("bad calendar time"))?
                .naive_utc();
            let moved = if !utc && id == frame {
                at
            } else {
                let instant = match (utc, origin, id) {
                    (true, _, _) => at,
                    (_, Some(parts), _) => to_utc(parts, at)?,
                    (_, _, Some(name)) => tzid_zone(name)?
                        .from_local_datetime(&at)
                        .earliest()
                        .ok_or_else(|| SourceError::value("no such local calendar time"))?
                        .naive_utc(),
                    _ => return Ok(item.to_owned()),
                };
                match target {
                    Some(parts) => on_clock(parts, instant)?,
                    None => instant,
                }
            };
            Ok(moved.format("%Y%m%dT%H%M%SZ").to_string())
        };
        let moved = value
            .split(',')
            .map(|item| {
                item.split('/')
                    .map(convert)
                    .collect::<Result<Vec<_>>>()
                    .map(|times| times.join("/"))
            })
            .collect::<Result<Vec<_>>>()?
            .join(",");
        property.val = moved.into();
        property
            .params
            .retain(|p| !p.key.as_str().eq_ignore_ascii_case("TZID"));
        Ok(())
    }
}

fn tzid<'a>(property: &'a Property) -> Option<&'a str> {
    let param = property
        .params
        .iter()
        .find(|p| p.key.as_str().eq_ignore_ascii_case("TZID"))?;
    Some(block_name(param.val.as_ref()?.as_str()))
}

fn to_utc(parts: &[Onset], wall: NaiveDateTime) -> Result<NaiveDateTime> {
    let seconds = offset_at(parts, wall, Clock::Wall)
        .ok_or_else(|| SourceError::value("no offset in the zone block"))?;
    Ok(wall - Duration::seconds(seconds))
}

fn on_clock(parts: &[Onset], utc: NaiveDateTime) -> Result<NaiveDateTime> {
    let seconds = offset_at(parts, utc, Clock::Utc)
        .ok_or_else(|| SourceError::value("no offset in the zone block"))?;
    Ok(utc + Duration::seconds(seconds))
}

/// A UTC recurrence cutoff is inclusive on the series clock.
fn until_on_clock(rule: &str, parts: &[Onset]) -> Result<String> {
    let Some((head, rest)) = rule.split_once("UNTIL=") else {
        return Ok(rule.to_owned());
    };
    let (value, tail) = rest.split_at(rest.find(';').unwrap_or(rest.len()));
    let Some(utc) = value.strip_suffix('Z') else {
        return Ok(rule.to_owned());
    };
    let at = NaiveDateTime::parse_from_str(utc, "%Y%m%dT%H%M%S")
        .map_err(|_| SourceError::value("bad recurrence cutoff"))?;
    let local = on_clock(parts, at)?;
    Ok(format!(
        "{head}UNTIL={}Z{tail}",
        local.format("%Y%m%dT%H%M%S")
    ))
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
/// it. The reader skips a bare line inside an event.
pub fn python_lines(source: &str) -> String {
    let mut out = String::with_capacity(source.len() + 2);
    let mut open = Vec::new();
    for (_, line) in numbered_lines(source) {
        if !line.contains(':') && open.last().is_some_and(|name| name == "VEVENT") {
            continue;
        }
        track(&mut open, &line);
        out.push_str(&line);
        out.push_str("\r\n");
    }
    out
}

/// Keep physical line numbers for damage reports before parsing the event.
pub fn numbered_lines(source: &str) -> impl Iterator<Item = (usize, String)> {
    let mut lines: Vec<(usize, String)> = Vec::new();
    for (i, raw) in source.split_inclusive('\n').enumerate() {
        let line = raw
            .strip_suffix('\n')
            .map_or(raw, |line| line.strip_suffix('\r').unwrap_or(line))
            .replace('\r', "\u{fdd0}");
        if line.is_empty() {
            continue;
        }
        match (line.strip_prefix([' ', '\t']), lines.last_mut()) {
            (Some(rest), Some((_, last))) => last.push_str(rest),
            (Some(rest), None) => lines.push((i + 1, rest.into())),
            (None, _) => lines.push((i + 1, line)),
        }
    }
    lines.into_iter().map(|(n, line)| (n, content_line(line)))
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
            // Preserve the instant, including the second occurrence of a
            // repeated hour. Mark explicit UTC values before changing TZID.
            if utc {
                let values = property
                    .val
                    .as_str()
                    .split_inclusive([',', '/'])
                    .map(|part| {
                        let (time, mark) = part.split_at(part.trim_end_matches([',', '/']).len());
                        if time.contains('T') && !time.starts_with('P') && !time.ends_with('Z') {
                            format!("{time}Z{mark}")
                        } else {
                            part.to_owned()
                        }
                    });
                property.val = values.collect::<String>().into();
            }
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
                // X-WR-TIMEZONE supplies the recurrence clock, not a new instant.
                let clock = tzid
                    .as_deref()
                    .and_then(|name| tzid_zone(name).ok())
                    .unwrap_or(Tz::UTC);
                return Ok((clock.from_utc_datetime(&naive), false));
            }
            let naive = NaiveDateTime::parse_from_str(raw, "%Y%m%dT%H%M%S")
                .map_err(|_| SourceError::value("bad calendar time"))?;
            let zone = match tzid.as_deref() {
                // An unregistered TZID is a floating value.
                Some(name) => tzid_zone(name).unwrap_or(tz),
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
            if all_day {
                clock_add(start, duration)?
            } else {
                elapsed_end(start, duration)?
            }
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
    blocks_day: bool,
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
        // Outlook marks even tentative days opaque. Its status is more specific.
        blocks_day: match property_text(event, "X-MICROSOFT-CDO-BUSYSTATUS") {
            Some(status) => {
                status.eq_ignore_ascii_case("BUSY") || status.eq_ignore_ascii_case("OOF")
            }
            None => {
                property_text(event, "TRANSP").is_some_and(|v| v.eq_ignore_ascii_case("OPAQUE"))
            }
        },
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

fn elapsed_end(at: DateTime<Tz>, by: Duration) -> Result<DateTime<Tz>> {
    at.checked_add_signed(by)
        .ok_or_else(|| SourceError::value("calendar duration ends out of range"))
}

fn clock_add(at: DateTime<Tz>, by: Duration) -> Result<DateTime<Tz>> {
    let local = at
        .naive_local()
        .checked_add_signed(by)
        .ok_or_else(|| SourceError::value("calendar time out of range"))?;
    // Prefer the same occurrence of an ambiguous wall time. A whole
    // calendar day still ends at local midnight across an offset change.
    if let Some(end) = at
        .checked_add_signed(by)
        .filter(|end| end.naive_local() == local)
    {
        return Ok(end);
    }
    at.timezone()
        .from_local_datetime(&local)
        .earliest()
        .ok_or_else(|| SourceError::value("no such local calendar time"))
}

/// A timed duration measures elapsed time. Date spans and recurring
/// wall-clock endpoints follow the calendar across clock changes.
#[derive(Clone, Copy)]
enum Length {
    Elapsed(Duration),
    Wall(Duration),
}

impl Length {
    fn between(event: &Component, start: DateTime<Tz>, end: DateTime<Tz>, all_day: bool) -> Self {
        if all_day
            || (prop(event, "DURATION").is_none()
                && (prop(event, "RRULE").is_some() || prop(event, "RECURRENCE-ID").is_some()))
        {
            Self::Wall(clock_between(end, start))
        } else {
            Self::Elapsed(end - start)
        }
    }

    fn end(self, start: DateTime<Tz>) -> Result<DateTime<Tz>> {
        match self {
            Self::Elapsed(by) => elapsed_end(start, by),
            Self::Wall(by) => clock_add(start, by),
        }
    }
}

/// A `RECURRENCE-ID;RANGE=THISANDFUTURE` change: later instances move by the
/// same clock time and take its length and text.
struct Onward {
    after: DateTime<Tz>,
    shift: Duration,
    length: Length,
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
                length: Length::between(event, start, end, all_day),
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
                one(last)?.0 - start
            };
            if length < Duration::zero() {
                return Err(SourceError::value("event ends before it starts"));
            }
            Ok((start, length))
        })
        .collect()
}

/// The rule iterator constructs local times from midnight, so it would
/// discard a second-hour DTSTART as earlier than the supplied instant.
/// Count from the first wall occurrence, restore the exact start, then
/// apply explicit inclusion and exclusion dates to the resulting instants.
fn series_set(rule: &str, start: DateTime<Tz>, limit: DateTime<Tz>) -> Result<RRuleSet> {
    let seed = start
        .timezone()
        .from_local_datetime(&start.naive_local())
        .earliest()
        .unwrap_or(start);
    let set = rule
        .parse::<RRule<Unvalidated>>()
        .map_err(|_| SourceError::value("bad recurrence rule"))?
        .build(seed)
        .map_err(|_| SourceError::value("bad recurrence rule"))?;
    if seed == start {
        return Ok(set);
    }
    let until = set
        .get_rrule()
        .first()
        .and_then(|rule| rule.get_until())
        .copied();
    let mut found = set.before(limit).all(u16::MAX);
    if found.limited {
        return Err(SourceError::value("recurrence limit reached"));
    }
    if found.dates.first() == Some(&seed) {
        found.dates[0] = start;
    }
    found
        .dates
        .retain(|date| *date >= start && until.is_none_or(|last| *date <= last));
    Ok(RRuleSet::new(start).set_rdates(found.dates))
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
    let length = Length::between(event, start, end, all_day);
    let rule = property_text(event, "RRULE");
    // A series keeps the wall-clock end across a clock change, as Python does.
    // Ends in two zones have no one wall clock.
    if rule.is_some() && start.timezone() != end.timezone() {
        return Err(SourceError::value("series ends in another time zone"));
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
    let limit = clock_add(to, reach)?;
    let mut set = match rule {
        Some(rule) => series_set(&rule, start, limit)?,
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
                lengths.insert(date, Length::Elapsed(length));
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
    let found = set.before(limit).all(u16::MAX);
    if found.limited {
        return Err(SourceError::value("recurrence limit reached"));
    }
    let set_start = start;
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
        let end = if let Some(by) = lengths.get(&instant) {
            by.end(start)?
        } else if let Some(change) = change {
            change.length.end(start)?
        } else if instant == set_start {
            end
        } else {
            length.end(start)?
        };
        if start < to && (end > from || (start == end && start >= from)) {
            out.push(occurrence(
                start,
                end,
                &text.title,
                if whole_day {
                    text.blocks_day
                } else {
                    !text.transparent
                },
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

/// Collect events and their zone definitions in file order, including nested
/// calendars. Keep the observances inside each zone for the ordered cache.
fn walk_calendar<'a>(components: Vec<Component<'a>>, found: &mut Vec<Component<'a>>) {
    for mut component in components {
        if component.name.as_str() == "VTIMEZONE" {
            found.push(component);
            continue;
        }
        let children = std::mem::take(&mut component.components);
        if component.name.as_str() == "VEVENT" {
            found.push(component);
        }
        walk_calendar(children, found);
    }
}

pub fn parse_ics(source: &str, day: NaiveDate, tz: Tz, me: &[String]) -> Result<Vec<Event>> {
    ZoneBlocks::default()
        .parse(source, day, tz, me)?
        .ok_or_else(|| SourceError::value("bad calendar zone"))
}

/// Expand events that share a clock, including overrides of their series.
fn window(
    events: Vec<&Component>,
    from: DateTime<Tz>,
    to: DateTime<Tz>,
    tz: Tz,
    me: &[String],
) -> Result<Vec<Event>> {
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
    Ok(graph_calendar_window(day, day + Duration::days(1), tz, api, fetch)?.events)
}

/// Graph reads one window, but a malformed time only invalidates the
/// corresponding local day. An undated error must not erase any day's rows.
#[derive(Default)]
pub struct GraphWindow {
    pub events: Vec<Event>,
    pub invalid_days: BTreeSet<NaiveDate>,
    pub undated_error: bool,
}

/// One calendarView for the half-open planning window, in local dates.
pub fn graph_calendar_window(
    day: NaiveDate,
    until: NaiveDate,
    tz: Tz,
    api: &str,
    fetch: crate::connectors::Fetch,
) -> Result<GraphWindow> {
    let top = if (until - day).num_days() == 1 {
        100
    } else {
        1000
    };
    let start = midnight(day, tz)?
        .with_timezone(&Utc)
        .format("%Y-%m-%dT%H:%M:%SZ");
    let end = midnight(until, tz)?
        .with_timezone(&Utc)
        .format("%Y-%m-%dT%H:%M:%SZ");
    let data = fetch(&format!("{api}/me/calendarView?startDateTime={start}&endDateTime={end}&$select=id,subject,start,end,showAs,isAllDay,sensitivity,isOrganizer,type&$top={top}"))?;
    let mut pages = vec![data];
    while let Some(next) = pages.last().and_then(|p| p["@odata.nextLink"].as_str()) {
        if pages.len() >= 10 || !crate::http::same_origin(next, api) {
            return Err(SourceError::value("incomplete Graph calendar"));
        }
        pages.push(fetch(next)?);
    }
    let mut out = GraphWindow::default();
    for event in pages.iter().filter_map(|p| p["value"].as_array()).flatten() {
        let show = text(field(event, "showAs"));
        let busy = if field(event, "isAllDay") == Some(&Value::Bool(true)) {
            matches!(show.as_str(), "oof" | "busy")
        } else {
            !matches!(show.as_str(), "free" | "workingElsewhere")
        };
        let id = text(field(event, "id"));
        let start = graph_time(object_field(event, "start"), tz);
        let end = graph_time(object_field(event, "end"), tz);
        let (start, end) = match (start, end) {
            (Ok(start), Ok(end)) => (start, end),
            (start, end) => {
                if day.succ_opt() == Some(until) {
                    return Err(SourceError::value("bad Graph calendar time"));
                }
                // Graph's end is exclusive. Midnight belongs to the preceding day.
                let affected = start.ok().map(|at| at.date_naive()).or_else(|| {
                    end.ok()?
                        .checked_sub_signed(Duration::nanoseconds(1))
                        .map(|at| at.date_naive())
                });
                if let Some(date) = affected {
                    out.invalid_days.insert(date);
                } else {
                    out.undated_error = true;
                }
                continue;
            }
        };
        out.events.push(Event {
            start,
            end,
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
    fn a_calendar_zone_applies_to_floating_times_but_keeps_utc_instants() {
        let text = "BEGIN:VCALENDAR\r\nX-WR-TIMEZONE:America/Toronto\r\nBEGIN:VEVENT\r\nUID:local\r\nDTSTART:20261130T100000\r\nDTEND:20261130T160000Z\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
        let day = NaiveDate::from_ymd_opt(2026, 11, 30).unwrap();
        let events = parse_ics(text, day, Tz::UTC, &[]).unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].start.format("%H:%M").to_string(), "15:00");
        assert_eq!(events[0].end.format("%H:%M").to_string(), "16:00");
    }

    #[test]
    fn duration_and_exceptions_distinguish_both_toronto_hours() {
        let day = NaiveDate::from_ymd_opt(2026, 11, 1).unwrap();
        let events = |body: &str| {
            let text = format!("BEGIN:VCALENDAR\r\nX-WR-TIMEZONE:America/Toronto\r\nBEGIN:VEVENT\r\nUID:a\r\n{body}\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n");
            parse_ics(&text, day, Tz::UTC, &[])
                .unwrap()
                .into_iter()
                .map(|e| {
                    (
                        e.start.format("%H:%M").to_string(),
                        e.end.format("%H:%M").to_string(),
                    )
                })
                .collect::<Vec<_>>()
        };
        let second = "DTSTART:20261101T063000Z\r\nDURATION:PT15M\r\nRRULE:FREQ=DAILY;COUNT=1";
        let expected = [("06:30".to_owned(), "06:45".to_owned())];
        assert_eq!(
            events(&format!("{second}\r\nEXDATE:20261101T053000Z")),
            expected
        );
        assert!(events(&format!("{second}\r\nEXDATE:20261101T063000Z")).is_empty());
        let first = "DTSTART:20261031T053000Z\r\nDURATION:PT15M";
        for date in [
            "RDATE:20261101T063000Z",
            "RDATE;VALUE=PERIOD:20261101T063000Z/PT15M",
        ] {
            assert_eq!(events(&format!("{first}\r\n{date}")), expected);
        }
        let moved = format!("{second}\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nUID:a\r\nRECURRENCE-ID:20261101T063000Z\r\nDTSTART:20261101T063500Z\r\nDURATION:PT15M");
        assert_eq!(events(&moved), [("06:35".to_owned(), "06:50".to_owned())]);
    }

    #[test]
    fn outlook_status_takes_precedence_for_each_day_of_an_opaque_event() {
        let tz = zone("UTC").unwrap();
        for (status, busy) in [
            ("TENTATIVE", false),
            ("FREE", false),
            ("BUSY", true),
            ("OOF", true),
            ("", true),
        ] {
            let property = if status.is_empty() {
                String::new()
            } else {
                format!("X-MICROSOFT-CDO-BUSYSTATUS:{status}\r\n")
            };
            let source = format!("BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:a\r\nDTSTART;VALUE=DATE:20261127\r\nDTEND;VALUE=DATE:20261201\r\nTRANSP:OPAQUE\r\n{property}END:VEVENT\r\nEND:VCALENDAR\r\n");
            for date in 27..=30 {
                let day = NaiveDate::from_ymd_opt(2026, 11, date).unwrap();
                let rows = parse_ics(&source, day, tz, &[]).unwrap();
                assert_eq!(rows[0].busy, busy, "{status} on {day}");
            }
        }
    }

    #[test]
    fn graph_all_day_availability_differs_from_python_for_oof_and_busy() {
        let day = NaiveDate::from_ymd_opt(2026, 11, 30).unwrap();
        for (show, busy) in [
            ("oof", true),
            ("busy", true),
            ("free", false),
            ("tentative", false),
        ] {
            let rows = graph_calendar(day, zone("UTC").unwrap(), "", &mut |_| {
                Ok(serde_json::json!({"value":[{
                    "id":"a","subject":"Away","isAllDay":true,"showAs":show,
                    "start":{"dateTime":"2026-11-30T00:00:00","timeZone":"UTC"},
                    "end":{"dateTime":"2026-12-01T00:00:00","timeZone":"UTC"}
                }]}))
            })
            .unwrap();
            assert_eq!(rows[0].busy, busy);
        }
    }

    #[test]
    fn all_day_ends_at_local_midnight_after_the_repeated_hour() {
        let day = NaiveDate::from_ymd_opt(2026, 11, 1).unwrap();
        let text = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:a\r\nDTSTART;VALUE=DATE:20261031\r\nDURATION:P1D\r\nRRULE:FREQ=DAILY;COUNT=2\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
        let tz = zone("America/Toronto").unwrap();
        let events = parse_ics(text, day, tz, &[]).unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].end - events[0].start, Duration::hours(25));
        assert_eq!(events[0].end.time(), NaiveTime::MIN);
    }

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

        // Fixed dates instead of ordinal weekdays. A reader that ignores
        // BYMONTHDAY or uses the Windows mapping misses the change.
        let custom = part("STANDARD", "+0230", "+0130", "BYMONTH=11;BYMONTHDAY=15")
            + &part("DAYLIGHT", "+0130", "+0230", "BYMONTH=3;BYMONTHDAY=15");
        let before = file("Eastern Standard Time", custom.clone(), "20261114");
        let after = file("Eastern Standard Time", custom, "20261115");
        assert_eq!(utc(&before, 11, 14), "12:00");
        assert_eq!(utc(&after, 11, 15), "13:00");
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
