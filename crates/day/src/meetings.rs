//! `calendar.events_for` for local ICS files and supported Graph sources.
//!
//! Plans keep busy events as local wall-clock microseconds and display the
//! minutes with the event's offset. The web planner can read Graph with a
//! configured static credential or a device sign-in. A missing local file, a failed
//! sign-in and a failed Graph read have Python's error note. Unsupported remote
//! inputs leave the caller to hand off.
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

/// `msauth.RECONNECT`, the note for a sign-in Microsoft ended.
pub const RECONNECT: &str = "Reconnect Outlook: run `careerbrew connect outlook` in your terminal";

/// One busy event.
#[derive(Clone)]
pub struct Meeting {
    pub start: i64,
    pub end: i64,
    pub title: String,
    /// `isoformat(timespec="minutes")`, with the event's own offset.
    pub start_text: String,
    pub end_text: String,
}

#[derive(Clone, Default)]
pub struct Calendar {
    /// Any calendar is configured.
    pub connected: bool,
    /// The missing local sources, shared by all days.
    pub errors: Vec<String>,
    days: BTreeMap<i64, Vec<Meeting>>,
    day_errors: BTreeMap<i64, Vec<String>>,
}

impl Calendar {
    /// Known reconnect notes are safe to display in web planner views.
    pub(crate) fn only_reconnect_notes(&self) -> bool {
        self.errors
            .iter()
            .chain(self.day_errors.values().flatten())
            .all(|error| error == RECONNECT)
    }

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

/// True when `calendars.yaml` lists a calendar. None for an unreadable shape.
pub fn any_configured(store: &Store, root: &Path) -> Option<bool> {
    Some(!configured(store, root)?.is_empty())
}

fn ics_path(path: &str, home: &Path) -> Option<PathBuf> {
    let path = match path.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None => PathBuf::from(path),
    };
    // A relative path depends on the folder the command runs in.
    path.is_absolute().then_some(path)
}

/// The local file of a calendar, which Python reads before a `url`.
fn path(row: &Fields) -> Option<&str> {
    match field(row, "path") {
        Some(Canon::Str(path)) if !path.is_empty() => Some(path),
        _ => None,
    }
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
        Err(error) => {
            note_missing(reference, &error);
            // Python cannot start the secret tool.
            return Some(Err(match error.class {
                "OSError" => "FileNotFoundError",
                class => class,
            }));
        }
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
    Some(match network.get_calendar(&url, allowed) {
        Ok(bytes) => Ok(String::from_utf8_lossy(&bytes).into_owned()),
        // `urllib` raises URLError for a host it cannot reach.
        Err(error) if error.class == "OSError" => Err("URLError"),
        Err(error) => Err(error.class),
    })
}

enum Source {
    Ics(String),
    /// A source that gives only its note: a missing file or a failed sign-in.
    Note(String),
    Graph(Fields),
}

/// The note `events_for` adds when the sign-in gives no token. `msauth` turns a
/// network or server failure of a device sign-in into `ConnectorError`. A
/// stored token whose tool cannot start is Python's `FileNotFoundError`.
fn token_note(class: &str, device: bool) -> String {
    match class {
        "ReconnectNeeded" => RECONNECT.to_owned(),
        "URLError" | "HTTPError" | "TimeoutError" | "OSError" | "FileNotFoundError" if device => {
            "graph: ConnectorError".to_owned()
        }
        "OSError" => "graph: FileNotFoundError".to_owned(),
        class => format!("graph: {class}"),
    }
}

/// Keeps the store of a reference that did not resolve, for its event.
fn note_missing(reference: &str, error: &careerbrew_sources::SourceError) {
    if error.class != "MissingSecretError" {
        return;
    }
    if let (Ok(kind), Ok(mut store)) = (
        careerbrew_vault::secrets::backend_of(reference),
        MISSING_STORE.lock(),
    ) {
        *store = kind;
    }
}

/// The note of a failed sign-in, after the facts that its events need.
fn token_failure(cfg: &serde_json::Value, error: &careerbrew_sources::SourceError) -> String {
    note_missing(cfg["token"].as_str().unwrap_or_default(), error);
    // A connector without a client ID asks to reconnect, with no event.
    if error.message.contains("the sign-in expired") {
        EXPIRED.store(true, Ordering::Relaxed);
    }
    token_note(error.class, cfg["auth"] == "device")
}

/// The store of the last reference that did not resolve: Python logs it as
/// `secret.missing` beside each calendar note.
static MISSING_STORE: std::sync::Mutex<&str> = std::sync::Mutex::new("env");

/// True after Microsoft ended a sign-in: Python logs `connector.reconnect`.
static EXPIRED: AtomicBool = AtomicBool::new(false);

pub fn sign_in_expired() -> bool {
    EXPIRED.load(Ordering::Relaxed)
}

pub fn missing_secret_store() -> &'static str {
    MISSING_STORE.lock().map_or("env", |store| *store)
}

fn graph_config(row: &Fields, network: &Transport, allowed: Option<&[String]>) -> Option<()> {
    match field(row, "api") {
        None => {}
        Some(Canon::Str(api)) if api.trim_end_matches('/') == GRAPH_API => {}
        _ => return None,
    }
    let Some(Canon::Str(_)) = field(row, "token") else {
        return None;
    };
    if !device(row) {
        return Some(());
    }
    if network.proxied("login.microsoftonline.com") {
        return None;
    }
    careerbrew_sources::http::check_host("login.microsoftonline.com", allowed).ok()
}

fn device(row: &Fields) -> bool {
    matches!(field(row, "auth"), Some(Canon::Str(method)) if method == "device")
}

fn field<'a>(fields: &'a [(Canon, Canon)], name: &str) -> Option<&'a Canon> {
    fields
        .iter()
        .find(|(k, _)| matches!(k, Canon::Str(k) if k == name))
        .map(|(_, v)| v)
}

/// False for the parts the shared parser drops or reads another way.
fn plain_ics(text: &str) -> bool {
    let unfolded = text
        .replace("\r\n ", "")
        .replace("\r\n\t", "")
        .replace("\n ", "")
        .replace("\n\t", "");
    calendar::upper_names(&unfolded).starts_with("BEGIN:VCALENDAR")
}

/// Python's `str(m).strip().lower()` for one `me` item. None for a float or a
/// nested value.
fn me_item(item: &Canon) -> Option<String> {
    let text = match item {
        Canon::Str(address) => address.clone(),
        Canon::Int(n) => n.to_string(),
        Canon::Bool(true) => "True".into(),
        Canon::Bool(false) => "False".into(),
        Canon::Null => "None".into(),
        _ => return None,
    };
    // Python's `strip` also takes the separators U+001C to U+001F.
    let space = |c: char| c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c);
    Some(text.trim_matches(space).to_lowercase())
}

/// The addresses of `me`, as `parse_ics` walks it: list items, the keys of a
/// map, or each letter of a text. None where Python stops with a TypeError or
/// writes an item this does not.
fn me_addresses(value: Option<&Canon>) -> Option<Vec<String>> {
    let all: Vec<String> = match value {
        None | Some(Canon::Null | Canon::Bool(false)) => Vec::new(),
        Some(Canon::Int(n)) if n.to_string() == "0" => Vec::new(),
        Some(Canon::Str(text)) => text
            .chars()
            .map(|c| me_item(&Canon::Str(c.to_string())))
            .collect::<Option<_>>()?,
        Some(Canon::List(rows)) => rows.iter().map(me_item).collect::<Option<_>>()?,
        Some(Canon::Map(rows)) => rows
            .iter()
            .map(|(key, _)| me_item(key))
            .collect::<Option<_>>()?,
        Some(_) => return None,
    };
    Some(all.into_iter().filter(|a| !a.is_empty()).collect())
}

/// True for a text `icalendar` refuses with a ValueError: a byte-order mark,
/// no line at all, a first line with no `:`, a calendar with no end, or a
/// second calendar after the first.
fn refused_ics(text: &str) -> bool {
    if text.starts_with('\u{feff}') {
        return true;
    }
    let text = text.replace("\r\n", "\n");
    let mut lines = text.lines().skip_while(|line| line.is_empty());
    let Some(first) = lines.next() else {
        return true;
    };
    let folded = lines.next().is_some_and(|l| l.starts_with([' ', '\t']));
    if !first.contains(':') && !folded {
        return true;
    }
    let unfolded = calendar::upper_names(&text.replace("\n ", "").replace("\n\t", ""));
    let mut lines = unfolded.lines().skip_while(|line| line.is_empty());
    if lines.next() != Some("BEGIN:VCALENDAR") {
        return false;
    }
    let mut ends = lines.skip_while(|line| *line != "END:VCALENDAR");
    ends.next().is_none() || ends.any(|line| line == "BEGIN:VCALENDAR")
}

/// The file a `path` names. A relative one starts at the command's folder, as
/// in Python. None for `~user`.
fn local_file(path: &str, home: &Path) -> Option<PathBuf> {
    match path.strip_prefix('~') {
        None => Some(PathBuf::from(path)),
        Some("") => Some(home.to_path_buf()),
        Some(rest) => rest.strip_prefix('/').map(|rest| home.join(rest)),
    }
}

/// The text of a calendar file, or the name of the error Python notes. None
/// for a failure this cannot name as Python does.
fn file_text(path: &Path) -> Option<std::result::Result<String, &'static str>> {
    use std::io::ErrorKind;
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) => {
            return Some(Err(match error.kind() {
                ErrorKind::NotFound => "FileNotFoundError",
                ErrorKind::IsADirectory => "IsADirectoryError",
                ErrorKind::PermissionDenied => "PermissionError",
                _ => return None,
            }))
        }
    };
    Some(String::from_utf8(bytes).map_err(|_| "UnicodeDecodeError"))
}

/// `calendar.events_for(day)` with every fact of each event, for calendars
/// that are local `.ics` files: the events by start, and the note of each
/// file Python cannot read. None for any other calendar or a shape Python
/// alone reads.
pub fn local_events(
    store: &Store,
    root: &Path,
    home: &Path,
    zone: &str,
    day: chrono::NaiveDate,
) -> Option<(Vec<calendar::Event>, Vec<String>)> {
    let rows = configured(store, root)?;
    if rows.is_empty() {
        return Some((Vec::new(), Vec::new()));
    }
    let zone = calendar::zone(zone).ok()?;
    let mut events = Vec::new();
    let mut notes = Vec::new();
    for row in rows {
        if !matches!(field(&row, "kind"), Some(Canon::Str(kind)) if kind == "ics") {
            return None;
        }
        let file = local_file(path(&row)?, home)?;
        let error = match file_text(&file)? {
            Ok(text) if refused_ics(&text) => "ValueError",
            Ok(text) if plain_ics(&text) => {
                let me = me_addresses(field(&row, "me"))?;
                events.extend(calendar::parse_ics(&text, day, zone, &me).ok()?);
                continue;
            }
            Ok(_) => return None,
            Err(error) => error,
        };
        notes.push(format!("ics: {error}"));
    }
    events.sort_by_key(|event| event.start);
    Some((events, notes))
}

fn wall(at: chrono::NaiveDateTime) -> i64 {
    at.and_utc().timestamp_micros()
}

/// `events_for(day)` for each of `days` (days since 1970-01-01), in the zone
/// named `zone`; `home` is where `~/` points.
#[allow(clippy::too_many_arguments)]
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
                    Err(class) => sources.push(Source::Note(format!("ics: {class}"))),
                }
            }
            "ics" => match std::fs::read_to_string(ics_path(path(&row)?, home)?) {
                Ok(text) if plain_ics(&text) => sources.push(Source::Ics(text)),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    out.errors.push(MISSING.to_string());
                    sources.push(Source::Note(MISSING.to_string()));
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
                graph_config(&row, &network, allowed_hosts.as_ref()?.as_deref())?;
                sources.push(Source::Graph(row));
            }
            _ => return None,
        }
    }
    // A feed the parser refuses hands over before a token refresh writes.
    for source in &sources {
        if let Source::Ics(text) = source {
            for day in days.clone() {
                let date = date_of(day)?;
                calendar::parse_ics(text, date, zone, &[]).ok()?;
            }
        }
    }
    enum CalendarFeed {
        Ics(String),
        Note(String),
        Graph { token: String, device: bool },
    }
    let mut calendars = Vec::new();
    for source in sources {
        match source {
            Source::Ics(text) => calendars.push(CalendarFeed::Ics(text)),
            Source::Note(note) => calendars.push(CalendarFeed::Note(note)),
            Source::Graph(row) => {
                let device = device(&row);
                if device {
                    // A refresh can rotate the credential before the calendar
                    // responds.
                    match refresh_started {
                        Some(started) => started.store(true, Ordering::Relaxed),
                        None => careerbrew_vault::write_mark::mark(),
                    }
                }
                let cfg = careerbrew_setup::value::from_canon(&Canon::Map(row));
                let allowed = allowed_hosts.as_ref()?.as_deref();
                match transport::outlook_bearer(&network, &cfg, allowed) {
                    Ok(token) => calendars.push(CalendarFeed::Graph { token, device }),
                    Err(error) => {
                        let note = token_failure(&cfg, &error);
                        out.errors.push(note.clone());
                        calendars.push(CalendarFeed::Note(note));
                    }
                }
            }
        }
    }
    for day in days {
        let date = date_of(day)?;
        let mut meetings = Vec::new();
        let mut errors = Vec::new();
        for source in &calendars {
            let events = match source {
                CalendarFeed::Ics(text) => calendar::parse_ics(text, date, zone, &[]).ok()?,
                CalendarFeed::Note(note) => {
                    errors.push(note.clone());
                    continue;
                }
                CalendarFeed::Graph { token, device } => {
                    let headers = [
                        ("Authorization", format!("Bearer {token}")),
                        ("Prefer", "outlook.timezone=\"UTC\"".to_owned()),
                    ];
                    let allowed = allowed_hosts.as_ref()?.as_deref();
                    let mut fetch = |url: &str| network.get_json(url, &headers, allowed);
                    match calendar::graph_calendar(date, zone, GRAPH_API, &mut fetch) {
                        Ok(events) => events,
                        Err(error) => {
                            let error = graph_error(error);
                            if *device && !out.errors.contains(&error) {
                                out.errors.push(error.clone());
                            }
                            errors.push(error);
                            continue;
                        }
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

/// The date `day` days after 1970-01-01.
fn date_of(day: i64) -> Option<chrono::NaiveDate> {
    chrono::NaiveDate::from_ymd_opt(1970, 1, 1)?.checked_add_signed(chrono::Duration::days(day))
}

fn graph_error(error: careerbrew_sources::SourceError) -> String {
    if error.class == "ReconnectNeeded" {
        RECONNECT.into()
    } else {
        format!("graph: {}", error.class)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_python_refuses_is_named_without_parsing_it() {
        for text in [
            "",
            "\n\n",
            "\u{feff}BEGIN:VCALENDAR\nEND:VCALENDAR\n",
            "<html></html>\n",
            "BEGIN:VCALENDAR\nVERSION:2.0\n",
            "BEGIN:VCALENDAR\nEND:VCALENDAR\nBEGIN:VCALENDAR\nEND:VCALENDAR\n",
        ] {
            assert!(refused_ics(text), "{text:?}");
        }
        for text in [
            "BEGIN:VCALENDAR\nEND:VCALENDAR\n",
            "\r\nbegin:vcalendar\r\nend:vcalendar\r\n",
            "BEGIN\n :VCALENDAR\nEND:VCALENDAR\n",
            "BEGIN:VEVENT\nEND:VEVENT\n",
        ] {
            assert!(!refused_ics(text), "{text:?}");
        }
    }

    #[test]
    fn me_is_walked_as_python_walks_it() {
        let text = |t: &str| Canon::Str(t.into());
        assert_eq!(me_addresses(Some(&text("A b"))).unwrap(), ["a", "b"]);
        let map = Canon::Map(vec![(text(" Me@Example.invalid "), Canon::Null)]);
        assert_eq!(me_addresses(Some(&map)).unwrap(), ["me@example.invalid"]);
        let list = Canon::List(vec![Canon::Bool(true), Canon::Null, text("")]);
        assert_eq!(me_addresses(Some(&list)).unwrap(), ["true", "none"]);
        assert!(me_addresses(None).unwrap().is_empty());
        assert!(me_addresses(Some(&Canon::Bool(true))).is_none());
        assert!(me_addresses(Some(&Canon::List(vec![list]))).is_none());
    }

    #[test]
    fn a_file_python_cannot_read_has_its_error_name() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let closed = dir.path().join("closed.ics");
        std::fs::write(&closed, "BEGIN:VCALENDAR\n").unwrap();
        std::fs::set_permissions(&closed, std::fs::Permissions::from_mode(0o0)).unwrap();
        assert_eq!(file_text(&closed), Some(Err("PermissionError")));
        assert_eq!(file_text(dir.path()), Some(Err("IsADirectoryError")));
    }

    #[test]
    fn only_a_calendar_that_starts_with_its_marker_is_read() {
        let with = |line: &str| format!("BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\n{line}\r\n");
        for line in [
            "SUMMARY:Synthetic review",
            "DTSTART;TZID=America/Toronto:20261130T100000",
            "EXRULE:FREQ=DAILY",
            "BEGIN:vevent",
            "RECURRENCE-ID;RANGE=THISANDFUTURE:20261130T100000Z",
            "SUMMARY:Synthetic\\x review",
            "SUMMARY;VALUE=URI:Synthetic\\, review",
        ] {
            assert!(plain_ics(&with(line)), "{line}");
        }
        assert!(plain_ics("begin:vcalendar\r\n"));
        assert!(!plain_ics("BEGIN:VEVENT\r\n"));
        assert!(plain_ics(&with("SUMMARY:Synthetic\\, review")));
        assert!(plain_ics(&with("SUMMARY:Synthetic\r\n \\n review")));
        assert!(!plain_ics("\u{feff}BEGIN:VCALENDAR"));
    }
}
