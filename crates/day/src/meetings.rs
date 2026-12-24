//! `calendar.events_for` for local ICS files and supported Graph sources.
//!
//! Plans keep busy events as local wall-clock microseconds and display the
//! minutes with the event's offset. The web planner can read Graph with a
//! configured static credential. A missing local file has Python's error
//! note. Unsupported remote inputs or failures leave the caller to hand off.
use crate::planner::DAY_US;
use careerbrew_sources::calendar;
use careerbrew_sources::connectors::GRAPH_API;
use careerbrew_sources::transport::{self, Transport};
use careerbrew_vault::canon::Canon;
use careerbrew_vault::store::Store;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

type Fields = Vec<(Canon, Canon)>;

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
    /// The missing local sources, shared by all days.
    pub errors: Vec<String>,
    days: BTreeMap<i64, Vec<Meeting>>,
    day_errors: BTreeMap<i64, Vec<String>>,
}

impl Calendar {
    /// Notes from the sources for this day, in configuration order.
    pub fn errors_on(&self, day: i64) -> &[String] {
        self.day_errors.get(&day).unwrap_or(&self.errors)
    }

    /// The busy events of one loaded day, by start.
    pub fn day(&self, day: i64) -> &[Meeting] {
        self.days.get(&day).map_or(&[], Vec::as_slice)
    }
}

/// The configured calendars, preserving the order in the settings file.
fn configured(store: &Store, root: &Path) -> Option<Vec<Fields>> {
    let file = root.join(FILE);
    let top = match store.read_yaml(&file, Canon::Null, false).ok()? {
        Canon::Null => return Some(Vec::new()),
        Canon::Map(top) => top,
        _ => return None,
    };
    match field(&top, "calendars") {
        None => Some(Vec::new()),
        Some(Canon::List(rows)) => rows
            .iter()
            .map(|row| match row {
                Canon::Map(fields) => Some(fields.clone()),
                _ => None,
            })
            .collect(),
        _ => None,
    }
}

fn ics_path(row: &Fields, home: &Path) -> Option<PathBuf> {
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
    path.is_absolute().then_some(path)
}

/// The secret link of a subscribed calendar. None for a row with a `path`.
fn link(row: &Fields) -> Option<&str> {
    let empty = |v: &Canon| matches!(v, Canon::Null) || matches!(v, Canon::Str(s) if s.is_empty());
    if field(row, "path").is_some_and(|path| !empty(path)) {
        return None;
    }
    match field(row, "url") {
        Some(Canon::Str(url)) => Some(url),
        _ => None,
    }
}

/// `calendar._ics_text` for a `url`: the text, or the name of the error
/// Python raises. None when only Python can fetch it.
fn subscribed(
    reference: &str,
    network: &Transport,
    allowed: Option<&[String]>,
) -> Option<std::result::Result<String, &'static str>> {
    let url = match transport::secret(reference) {
        Ok(url) => url,
        Err(error) => return Some(Err(error.class)),
    };
    if let Some(path) = url.strip_prefix("file://") {
        return Some(
            std::fs::read_to_string(path).map_err(|error| match error.kind() {
                std::io::ErrorKind::NotFound => "FileNotFoundError",
                std::io::ErrorKind::InvalidData => "UnicodeDecodeError",
                _ => "OSError",
            }),
        );
    }
    let url = url.replacen("webcal://", "https://", 1);
    let host = careerbrew_sources::http::parse_url(&url).ok()?.host;
    if network.proxied(&host) {
        return None;
    }
    Some(match network.get_bytes(&url, allowed) {
        Ok(bytes) => Ok(String::from_utf8_lossy(&bytes).into_owned()),
        // `urllib` raises URLError for a host it cannot reach.
        Err(error) if error.class == "OSError" => Err("URLError"),
        Err(error) => Err(error.class),
    })
}

enum Source {
    Ics(String),
    /// A calendar that could not be read, with its note.
    Failed(String),
    Graph(String),
}

fn graph_token(
    row: &Fields,
    network: &Transport,
    allowed: Option<&[String]>,
    refresh_started: Option<&AtomicBool>,
) -> Option<String> {
    match field(row, "api") {
        None => {}
        Some(Canon::Str(api)) if api.trim_end_matches('/') == GRAPH_API => {}
        _ => return None,
    }
    let Canon::Str(reference) = field(row, "token")? else {
        return None;
    };
    if matches!(field(row, "auth"), Some(Canon::Str(method)) if method == "device") {
        if network.proxied("login.microsoftonline.com")
            || careerbrew_sources::http::check_host("login.microsoftonline.com", allowed).is_err()
        {
            return None;
        }
        refresh_started?.store(true, Ordering::Relaxed);
        return transport::outlook_bearer(
            network,
            &careerbrew_setup::value::from_canon(&Canon::Map(row.clone())),
            allowed,
        )
        .ok();
    }
    transport::secret(reference).ok()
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
    outlook: Option<Vec<Fields>>,
    refresh_started: Option<&AtomicBool>,
) -> Option<Calendar> {
    let mut rows = configured(store, root)?;
    let remote = outlook.is_some();
    if let Some(outlook) = outlook.filter(|rows| !rows.is_empty()) {
        let policy = careerbrew_setup::plugins::effective_policy().ok()?;
        let allowed = match &policy["allowed_connectors"] {
            serde_json::Value::Null => true,
            serde_json::Value::Array(kinds) => kinds.iter().any(|kind| kind == "outlook"),
            _ => return None,
        };
        if allowed {
            let seen = rows
                .iter()
                .filter(|row| matches!(field(row, "kind"), Some(Canon::Str(k)) if k == "graph"))
                .filter_map(|row| field(row, "token").cloned())
                .collect::<Vec<_>>();
            for mut row in outlook {
                let Some(token) = field(&row, "token") else {
                    continue;
                };
                if matches!(token, Canon::Null) || matches!(token, Canon::Str(t) if t.is_empty()) {
                    continue;
                }
                if !seen.contains(token) {
                    let kind = row
                        .iter_mut()
                        .find(|(key, _)| matches!(key, Canon::Str(k) if k == "kind"))?;
                    kind.1 = Canon::Str("graph".into());
                    rows.push(row);
                }
            }
        }
    }
    let mut out = Calendar {
        connected: !rows.is_empty(),
        ..Calendar::default()
    };
    if rows.is_empty() {
        return Some(out);
    }
    let zone = calendar::zone(zone).ok()?;
    let network = Transport::from_env().within(Duration::from_secs(30));
    let mut sources = Vec::new();
    let mut allowed_hosts = None;
    for row in rows {
        let Canon::Str(kind) = field(&row, "kind")? else {
            return None;
        };
        match kind.as_str() {
            "ics" if remote && link(&row).is_some() => {
                if allowed_hosts.is_none() {
                    allowed_hosts = Some(careerbrew_sources::allowed_hosts().ok()?);
                }
                let allowed = allowed_hosts.as_ref()?.as_deref();
                match subscribed(link(&row)?, &network, allowed)? {
                    Ok(text) if plain_ics(&text) => sources.push(Source::Ics(text)),
                    Ok(_) => return None,
                    Err(class) => sources.push(Source::Failed(format!("ics: {class}"))),
                }
            }
            "ics" => match std::fs::read_to_string(ics_path(&row, home)?) {
                Ok(text) if plain_ics(&text) => sources.push(Source::Ics(text)),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    out.errors.push(MISSING.to_string());
                    sources.push(Source::Failed(MISSING.to_string()));
                }
                _ => return None,
            },
            "graph" if remote => {
                if allowed_hosts.is_none() {
                    let allowed = careerbrew_sources::allowed_hosts().ok()?;
                    careerbrew_sources::http::check_host(GRAPH_API, allowed.as_deref()).ok()?;
                    if network.proxied("graph.microsoft.com") {
                        return None;
                    }
                    allowed_hosts = Some(allowed);
                }
                sources.push(Source::Graph(graph_token(
                    &row,
                    &network,
                    allowed_hosts.as_ref()?.as_deref(),
                    refresh_started,
                )?));
            }
            _ => return None,
        }
    }
    let epoch = chrono::NaiveDate::from_ymd_opt(1970, 1, 1)?;
    for day in days {
        let date = epoch.checked_add_signed(chrono::Duration::days(day))?;
        let mut meetings = Vec::new();
        let mut errors = Vec::new();
        for source in &sources {
            let events = match source {
                Source::Ics(text) => calendar::parse_ics(text, date, zone, &[]).ok()?,
                Source::Failed(note) => {
                    errors.push(note.clone());
                    continue;
                }
                Source::Graph(token) => {
                    let headers = [
                        ("Authorization", format!("Bearer {token}")),
                        ("Prefer", "outlook.timezone=\"UTC\"".to_owned()),
                    ];
                    let allowed = allowed_hosts.as_ref()?.as_deref();
                    let mut fetch = |url: &str| network.get_json(url, &headers, allowed);
                    match calendar::graph_calendar(date, zone, GRAPH_API, &mut fetch) {
                        Ok(events) => events,
                        Err(error) if refresh_started.is_some() => {
                            errors.push(format!("graph: {}", error.class));
                            continue;
                        }
                        Err(_) => return None,
                    }
                }
            };
            for event in events {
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
        out.day_errors.insert(day, errors);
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
