//! Read-only ICS and Microsoft Graph calendar facts. Recurrence uses the
//! maintained `icalendar` and `rrule` crates behind this small adapter.

use crate::{field, resolve, text, Result, SourceError};
use chrono::{DateTime, Duration, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Utc};
use icalendar::parser::{read_calendar, unfold, Component, Property};
use rrule::{RRule, RRuleSet, Tz, Unvalidated};
use serde_json::{json, Value};
use std::collections::BTreeMap;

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

fn property_text(event: &Component, name: &str) -> Option<String> {
    prop(event, name).map(|property| property.val.as_str().to_owned())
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
                Some(name) => zone(name)?,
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

fn occurrences(
    event: &Component,
    tz: Tz,
    from: DateTime<Tz>,
    to: DateTime<Tz>,
    me: &[String],
    exceptions: &BTreeMap<DateTime<Tz>, &Component>,
) -> Result<Vec<Event>> {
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
    let length = end - start;
    let rule = property_text(event, "RRULE");
    let recurring = rule.is_some() || prop(event, "RECURRENCE-ID").is_some();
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
    for property in event
        .properties
        .iter()
        .filter(|p| p.name.as_str().eq_ignore_ascii_case("RDATE"))
    {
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
    let found = set.before(to).all(u16::MAX);
    if found.limited {
        return Err(SourceError::value("recurrence limit reached"));
    }
    let starts = found.dates;
    let transparent = property_text(event, "TRANSP")
        .is_some_and(|value| value.eq_ignore_ascii_case("TRANSPARENT"));
    let personal =
        property_text(event, "CLASS").is_some_and(|value| value.eq_ignore_ascii_case("PRIVATE"));
    let organizer = property_text(event, "ORGANIZER")
        .unwrap_or_default()
        .to_lowercase();
    let organizer = organizer.strip_prefix("mailto:").unwrap_or(&organizer);
    let led = !me.is_empty() && me.iter().any(|address| address == organizer);
    let title = property_text(event, "SUMMARY").unwrap_or_default();
    let mut found = Vec::new();
    for start in starts {
        // RECURRENCE-ID replaces this exact instant, including across a DST
        // transition. The exception component renders itself once separately.
        if exceptions.contains_key(&start) {
            continue;
        }
        let end = match wall {
            Some(wall) => start
                .timezone()
                .from_local_datetime(&(start.naive_local() + wall))
                .earliest()
                .ok_or_else(|| SourceError::value("no such local calendar time"))?,
            None => start + length,
        };
        if start < to && (end > from || (start == end && start >= from)) {
            found.push(occurrence(
                start,
                end,
                &title,
                !all_day && !transparent,
                personal,
                led,
                recurring,
            ));
        }
    }
    Ok(found)
}

pub fn ics_text(
    cfg: &Value,
    fixture_root: &std::path::Path,
    allowed: Option<&[String]>,
) -> Result<String> {
    let path = text(field(cfg, "path"));
    if !path.is_empty() {
        return Ok(std::fs::read_to_string(path)?);
    }
    let url = resolve(&text(field(cfg, "url")))?;
    if let Some(path) = url.strip_prefix("file://") {
        return Ok(std::fs::read_to_string(path)?);
    }
    let url = url.replacen("webcal://", "https://", 1);
    let bytes = crate::http::get_bytes(fixture_root, &url, allowed)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

pub fn parse_ics(source: &str, day: NaiveDate, tz: Tz, me: &[String]) -> Result<Vec<Event>> {
    let from = midnight(day, tz)?;
    let to = midnight(day + Duration::days(1), tz)?;
    let unfolded = unfold(source);
    let calendar = read_calendar(&unfolded).map_err(|_| SourceError::value("bad calendar"))?;
    let events = calendar
        .components
        .iter()
        .filter(|component| component.name.as_str() == "VEVENT")
        .collect::<Vec<_>>();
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
    let empty = BTreeMap::new();
    let mut out = Vec::new();
    for event in events {
        let uid = property_text(event, "UID").unwrap_or_default();
        let replacements = if prop(event, "RECURRENCE-ID").is_some() {
            &empty
        } else {
            exceptions.get(&uid).unwrap_or(&empty)
        };
        out.extend(occurrences(event, tz, from, to, me, replacements)?);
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

    #[test]
    fn a_series_past_the_expansion_limit_is_an_error_not_a_short_list() {
        let text = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:synthetic\r\n\
                    DTSTART:20150101T000000Z\r\nDTEND:20150101T001000Z\r\n\
                    RRULE:FREQ=HOURLY\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
        let day = NaiveDate::from_ymd_opt(2026, 11, 30).unwrap();
        assert!(parse_ics(text, day, zone("UTC").unwrap(), &[]).is_err());
    }
}
