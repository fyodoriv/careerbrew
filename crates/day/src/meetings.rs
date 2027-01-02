//! `calendar.events_for` for local ICS files and supported Graph sources.
//!
//! Plans keep busy events as local wall-clock microseconds and display the
//! minutes with the event's offset. The web planner can read Graph with a
//! configured static credential or a device sign-in. A missing local file, a failed
//! sign-in and a failed Graph read have Python's error note. Unsupported remote
//! inputs leave the caller to hand off.
use careerbrew_sources::calendar;
use careerbrew_sources::connectors::GRAPH_API;
use careerbrew_sources::transport::{self, Transport};
use careerbrew_vault::canon::Canon;
use careerbrew_vault::store::Store;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub mod damage;

type Fields = Vec<(Canon, Canon)>;

/// The calendar settings file, under the data root.
pub const FILE: &str = "day/calendars.yaml";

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

/// The watcher checks source shapes before committing to the turn.
/// Only the calendar step needs facts beyond the planner's busy times.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum CalendarRead {
    #[default]
    Plan,
    /// Keep the other calendars when a subscription fails.
    Web,
    Check,
    /// A committed startup or watcher building its plan or log after preflight.
    WatchPlan,
    /// The turn snapshot includes the first day’s organizer and recurrence facts.
    Facts,
}

#[derive(Clone, Default)]
pub struct Calendar {
    pub linked: bool,
    pub events: Vec<calendar::Event>,
    /// Any calendar is configured.
    pub connected: bool,
    /// The local sources Python cannot read, shared by all days.
    pub errors: Vec<String>,
    days: BTreeMap<i64, Vec<Meeting>>,
    day_errors: BTreeMap<i64, Vec<String>>,
    /// At least one feed answered, even if it returned no busy events.
    readable_days: BTreeSet<i64>,
}

impl Calendar {
    pub fn readable_on(&self, day: i64) -> bool {
        self.readable_days.contains(&day)
    }

    /// Only the first day supplies watcher results. Keep its errors in source order.
    pub fn into_facts(self) -> (Vec<calendar::Event>, Vec<String>) {
        (
            self.events,
            self.day_errors.into_values().next().unwrap_or(self.errors),
        )
    }

    /// These notes have a repair the planner can show without handing over.
    pub(crate) fn only_repair_notes(&self) -> bool {
        self.errors
            .iter()
            .chain(self.day_errors.values().flatten())
            .all(|error| error == RECONNECT || damage::is_subscription_note(error))
    }

    /// Even one failed source makes the gaps between known events provisional.
    pub fn incomplete_on(&self, day: i64) -> bool {
        !self.errors_on(day).is_empty()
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

/// One planner request owns this snapshot until it has its lock back.
/// Compare the inputs themselves, even for a same-size settings edit.
#[derive(PartialEq)]
pub struct SubscriptionSettings(Vec<Option<Vec<u8>>>);

impl SubscriptionSettings {
    pub fn capture(store: &Store, root: &Path) -> Option<Option<Self>> {
        if !configured(store, root)?.iter().any(|row| {
            matches!(field(row, "kind"), Some(Canon::Str(kind)) if kind == "ics")
                && link(row).is_some()
        }) {
            return Some(None);
        }
        Self::read(store, root).map(Some)
    }

    fn read(store: &Store, root: &Path) -> Option<Self> {
        [
            FILE,
            "settings.yaml",
            "work/sources.yaml",
            "work/connectors.yaml",
            "plugins.lock.json",
        ]
        .iter()
        .map(|path| store.read_bytes(&root.join(path), false).ok())
        .collect::<Option<Vec<_>>>()
        .map(Self)
    }

    pub fn unchanged(&self, store: &Store, root: &Path) -> Option<()> {
        if Self::read(store, root)? != *self {
            LINK_READ.set(LinkRead::SettingsChanged);
            return None;
        }
        Some(())
    }
}

/// The text of a calendar, or the name of the error Python's reader raises.
type Read = std::result::Result<String, &'static str>;

/// `Path(file).read_text`. None for a failure whose name is not recorded.
fn file_text(file: &Path) -> Option<Read> {
    let class = match std::fs::read(file) {
        Ok(bytes) => {
            return Some(
                String::from_utf8(bytes)
                    .map(|text| calendar::universal_newlines(&text))
                    .map_err(|_| "UnicodeDecodeError"),
            )
        }
        Err(error) => match error.kind() {
            std::io::ErrorKind::NotFound => "FileNotFoundError",
            std::io::ErrorKind::IsADirectory => "IsADirectoryError",
            std::io::ErrorKind::PermissionDenied => "PermissionError",
            _ => return None,
        },
    };
    Some(Err(class))
}

/// The `path` of a calendar, with `~` and `~user` expanded. A relative path
/// is read from the folder the command runs in, as Python reads it.
fn path_text(path: &str, home: &Path) -> Option<Read> {
    match careerbrew_vault::keyfile::expand_user(path, home) {
        Ok(file) => file_text(&file),
        // `Path.expanduser` of an account this machine does not have.
        Err(_) => Some(Err("RuntimeError")),
    }
}

/// What Python's parser makes of a text: the calendar, or `ValueError` for a
/// text with a byte-order mark, with no whole component, or cut before the
/// calendar closes. None for a shape only Python reads.
fn calendar_text(text: String) -> Option<Read> {
    let text = calendar::python_lines(&closed(text));
    if calendar::bare_line(&text) {
        return Some(Err("ValueError"));
    }
    let bad_start = text.starts_with('\u{feff}') || !begins(&text, "BEGIN:");
    if bad_start || !begins(&text, "END:") || cut(&text) {
        return Some(Err("ValueError"));
    }
    match shape(&text) {
        Shape::Refused => Some(Err("ValueError")),
        // A contact card has no event: Python reads an empty calendar.
        Shape::One if card(&text) => Some(Ok("BEGIN:VCALENDAR\r\nEND:VCALENDAR\r\n".into())),
        Shape::One if plain_ics(&text) => Some(Ok(text)),
        Shape::One => lone_event(&text).map(Ok),
        Shape::Python => None,
    }
}

/// A file that is one event with no calendar around it, inside one: Python's
/// `walk` reads that event, and a feed is already downloaded here, so handing
/// it over would fetch it twice. None for any other first component.
fn lone_event(text: &str) -> Option<String> {
    unfold(text)
        .split(['\r', '\n'])
        .find(|line| !line.is_empty())?
        .eq_ignore_ascii_case("BEGIN:VEVENT")
        .then(|| {
            let event = text.trim_end_matches(['\r', '\n']);
            format!("BEGIN:VCALENDAR\r\n{event}\r\nEND:VCALENDAR\r\n")
        })
}

/// A whole vCard of plain property lines.
fn card(text: &str) -> bool {
    let unfolded = unfold(text);
    let mut lines = unfolded.split(['\r', '\n']).filter(|line| !line.is_empty());
    let first = lines
        .next()
        .is_some_and(|line| line.eq_ignore_ascii_case("BEGIN:VCARD"));
    first
        && lines.all(|line| {
            line.eq_ignore_ascii_case("END:VCARD")
                || line.split_once(':').is_some_and(|(head, _)| {
                    let name = head.split(';').next().unwrap_or_default();
                    !name.eq_ignore_ascii_case("BEGIN")
                        && !name.is_empty()
                        && name
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"-._".contains(&b))
                })
        })
}

/// What follows the first whole component of a calendar text.
#[derive(Debug, PartialEq)]
enum Shape {
    /// Nothing that changes what Python reads.
    One,
    /// A second top-level component closes: `icalendar` refuses the file.
    Refused,
    /// Other lines after the first component, so Python reads these.
    Python,
}

fn shape(text: &str) -> Shape {
    let unfolded = unfold(text);
    let (mut depth, mut closed, mut other) = (0usize, 0, false);
    for line in unfolded.split(['\r', '\n']).filter(|line| !line.is_empty()) {
        let begins = |word: &str| {
            line.get(..word.len())
                .is_some_and(|start| start.eq_ignore_ascii_case(word))
        };
        if begins("BEGIN:") {
            other |= depth == 0 && closed > 0;
            depth += 1;
        } else if begins("END:") && depth > 0 {
            depth -= 1;
            if depth == 0 {
                closed += 1;
                if closed == 2 {
                    return Shape::Refused;
                }
            }
        } else {
            other |= depth == 0 && closed > 0;
        }
    }
    if other {
        Shape::Python
    } else {
        Shape::One
    }
}

fn begins(text: &str, word: &str) -> bool {
    text.split(['\r', '\n']).any(|line| {
        line.get(..word.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(word))
    })
}

/// Python closes a calendar on any `END:` line, so a download cut inside the
/// last `END:VCALENDAR` line is a whole calendar. This gives it that line.
fn closed(text: String) -> String {
    const LAST: &str = "END:VCALENDAR";
    let tail = text.rsplit(['\r', '\n']).next().unwrap_or_default();
    let part = tail.len() >= "END:".len()
        && tail.len() < LAST.len()
        && LAST
            .get(..tail.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(tail));
    let lines = |word: &str| {
        text.split(['\r', '\n'])
            .filter(|line| {
                line.get(..word.len())
                    .is_some_and(|start| start.eq_ignore_ascii_case(word))
            })
            .count()
    };
    if part && lines("BEGIN:") == lines("END:") {
        return text[..text.len() - tail.len()].to_owned() + LAST + "\r\n";
    }
    text
}

/// A download cut before the calendar closes: more components open than
/// close, and no line closes the calendar.
fn cut(text: &str) -> bool {
    let unfolded = unfold(text);
    let lines = || unfolded.split(['\r', '\n']);
    let count = |word: &str| {
        lines()
            .filter(|line| {
                line.get(..word.len())
                    .is_some_and(|start| start.eq_ignore_ascii_case(word))
            })
            .count()
    };
    count("BEGIN:") > count("END:")
        && !lines().any(|line| line.trim_end().eq_ignore_ascii_case("END:VCALENDAR"))
}

/// The text with its folded lines joined.
fn unfold(text: &str) -> String {
    text.replace("\r\n ", "")
        .replace("\r\n\t", "")
        .replace("\n ", "")
        .replace("\n\t", "")
}

/// Python compares the saved kind directly to the supported names. An
/// empty or non-text value matches neither and does not read the path.
pub fn ignored_kind(kind: Option<&Canon>) -> bool {
    kind.is_some_and(|k| !matches!(k, Canon::Str(s) if !s.is_empty()))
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
    if careerbrew_projects::views::truthy(field(row, "path")) {
        return None;
    }
    match field(row, "url") {
        Some(Canon::Str(url)) => Some(url),
        _ => None,
    }
}

/// A false path falls through to cfg["url"]. A missing key is a
/// per-calendar error, so the other sources can still contribute meetings.
fn local_ics(row: &Fields, home: &Path) -> Option<Read> {
    if !careerbrew_projects::views::truthy(field(row, "path")) && field(row, "url").is_none() {
        return Some(Err("KeyError"));
    }
    match path_text(path(row)?, home)? {
        Ok(text) => calendar_text(text),
        Err(class) => Some(Err(class)),
    }
}

/// The secret links of one run's subscribed calendars, each looked up once.
/// Lifecycle: one run of the caller (a `day end`, or one watcher pass). Every
/// load of that run shares it, and it is dropped with the run.
pub type Links = Arc<Mutex<BTreeMap<String, std::result::Result<String, &'static str>>>>;

/// The link behind `reference`, or the name of the error Python raises.
fn looked_up(reference: &str, links: &Links) -> Option<std::result::Result<String, &'static str>> {
    let mut links = links.lock().ok()?;
    if let Some(known) = links.get(reference) {
        return Some(known.clone());
    }
    let found = transport::secret(reference).map_err(|error| {
        note_missing(reference, &error);
        // Python cannot start the secret tool.
        match error.class {
            "OSError" => "FileNotFoundError",
            class => class,
        }
    });
    links.insert(reference.to_owned(), found.clone());
    Some(found)
}

/// True for a link that only a secret tool can give.
fn runs_a_tool(reference: &str) -> bool {
    ["keychain:", "op://"]
        .iter()
        .any(|prefix| reference.starts_with(prefix))
}

/// The name of the error Python raises for a link that this program cannot
/// parse: `check_host` first, then `urllib`.
fn refused_link(url: &str, allowed: Option<&[String]>) -> &'static str {
    let host = url.split_once("://").map_or(url, |(_, rest)| {
        let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
        let host = authority.rsplit('@').next().unwrap_or_default();
        host.split(':').next().unwrap_or_default()
    });
    if !careerbrew_sources::http::host_allowed(&host.to_ascii_lowercase(), allowed) {
        "ConnectorError"
    } else if !url.contains(':') {
        "ValueError"
    } else {
        "URLError"
    }
}

/// What the `url` of a calendar names, before any request.
enum Located {
    /// A link that this program can fetch.
    Link(String),
    /// An answer that needs no request: a `file://` path, or the error.
    Read(Read),
}

/// Python reads a literal file:// path directly. Other spellings go through
/// check_host and urllib, which removes fragments and decodes the path.
fn file_link(url: &str, rest: &str, allowed: Option<&[String]>) -> Option<Read> {
    let direct = url.starts_with("file:///");
    let rest = if direct {
        rest
    } else {
        rest.split('#').next()?
    };
    let (host, path) = match rest.strip_prefix("//") {
        Some(address) => address.split_at(address.find('/').unwrap_or(address.len())),
        None => ("", rest),
    };
    let host = host.to_ascii_lowercase();
    if !matches!(host.as_str(), "" | "localhost" | "127.0.0.1" | "[::1]") {
        return Some(Err("URLError"));
    }
    if direct {
        return file_text(Path::new(path));
    }
    let policy_host = if rest.starts_with("//") { &host } else { url };
    if !careerbrew_sources::http::host_allowed(policy_host, allowed) {
        return Some(Err("ConnectorError"));
    }
    let path = transport::unquoted(path);
    file_text(Path::new(&path)).map(|result| result.map_err(|_| "URLError"))
}

/// The `url` of a row, resolved. None when only Python can fetch it. With
/// `kept`, an unreadable subscription is a source error after a watcher
/// preflight, a secret command or a day-end claim.
fn located(
    reference: &str,
    network: &Transport,
    allowed: Option<&[String]>,
    links: &Links,
    kept: bool,
) -> Option<Located> {
    // With a proxy set, the link's host can still hand over. Decide before a
    // secret tool starts.
    if runs_a_tool(reference) && network.public_page_requires_handoff() {
        return None;
    }
    let url = match looked_up(reference, links)? {
        Ok(url) => url,
        Err(class) => return Some(Located::Read(Err(class))),
    };
    if let Some((scheme, rest)) = url.split_once(':') {
        if scheme.eq_ignore_ascii_case("file") {
            return file_link(&url, rest, allowed)
                .or(kept.then_some(Err("OSError")))
                .map(Located::Read);
        }
    }
    // Neither the policy check nor the request sees the part after `#`.
    let url = url
        .split_once('#')
        .map_or(url.as_str(), |(before, _)| before);
    let url = url.replacen("webcal://", "https://", 1);
    // urllib validates bracketed addresses before opening a connection.
    if let Some((_, rest)) = url.split_once("://") {
        let authority = rest.split(['/', '?']).next().unwrap_or_default();
        if authority.contains(['[', ']'])
            && !authority
                .strip_prefix('[')
                .and_then(|s| s.split_once(']'))
                .is_some_and(|(address, _)| address.parse::<std::net::Ipv6Addr>().is_ok())
        {
            return Some(Located::Read(Err("ValueError")));
        }
    }
    let Ok(parsed) = careerbrew_sources::http::parse_url(&url) else {
        let class = refused_link(&url, allowed);
        return (kept || class == "ValueError").then_some(Located::Read(Err(class)));
    };
    if network.proxied(&parsed.host) {
        return None;
    }
    Some(Located::Link(url))
}

/// The source that the text of a subscribed calendar gives. None when only
/// Python can read it. With `kept` it is an error row instead.
/// `web_row` identifies a remote subscription in the original configuration.
fn feed(
    text: String,
    me: Vec<String>,
    kept: bool,
    web_row: Option<usize>,
    others: &[&str],
    days: &std::ops::Range<i64>,
    parses: impl Fn(&mut calendar::ZoneBlocks, &str, chrono::NaiveDate) -> bool,
) -> Option<Source> {
    if let Some(note) = web_row.and_then(|row| damage::web_problem(&text, row)) {
        return Some(Source::Note(note));
    }
    let read = match calendar_text(text) {
        Some(Ok(text)) => {
            let mut texts = others.to_vec();
            texts.push(&text);
            match kept && readable(&texts, days, parses).is_none() {
                true => Err("ValueError"),
                false => Ok(text),
            }
        }
        Some(Err(class)) => Err(class),
        None if kept => Err("ValueError"),
        None => return None,
    };
    Some(match read {
        Ok(text) => Source::Ics(text, me),
        Err(class) => Source::Note(web_row.map_or_else(
            || format!("ics: {class}"),
            |row| damage::unreadable(row, class),
        )),
    })
}

/// `calendar._ics_text` for a link: the text, or the name of the error
/// Python raises.
fn fetched(
    url: &str,
    network: &Transport,
    allowed: Option<&[String]>,
) -> std::result::Result<String, &'static str> {
    match network.get_calendar(url, allowed) {
        Ok(bytes) => Ok(String::from_utf8_lossy(&bytes).into_owned()),
        // `urllib` raises URLError for a host it cannot reach.
        Err(error) if error.class == "OSError" => Err("URLError"),
        Err(error) => Err(error.class),
    }
}

#[derive(Clone, Copy)]
enum LinkRead {
    Pending,
    Fetched,
    SettingsChanged,
}

thread_local! {
    static LINK_READ: std::cell::Cell<LinkRead> = const { std::cell::Cell::new(LinkRead::Pending) };
    static PROXY_STOP: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// This thread's calendar check stopped before resolving a secret link.
/// The command or request clears this flag with the link state.
pub fn proxy_stopped_check() -> bool {
    PROXY_STOP.get()
}

/// What a command says when it fetched a link and cannot go on: a hand-over
/// would make Python fetch the private address a second time.
pub const LINK_STOP: &str = "could not use a subscribed calendar after reading it, so this stopped and did not fetch it again";

pub fn link_stop(mode: CalendarRead) -> &'static str {
    match (LINK_READ.get(), mode) {
        (LinkRead::SettingsChanged, CalendarRead::Web) => {
            "The settings changed during the calendar read. Reload the page."
        }
        (LinkRead::SettingsChanged, _) => {
            "The settings changed during the calendar read. Run the command again."
        }
        _ => LINK_STOP,
    }
}

/// Forget earlier fetches on this thread. The owner of this flag is this
/// module, with thread scope: a server calls this before each request.
pub fn forget_link() {
    damage::take_problem();
    PROXY_STOP.set(false);
    LINK_READ.set(LinkRead::Pending);
}

/// Whether this thread fetched a calendar link since `forget_link`. A caller
/// that may hand over asks this first.
pub fn link_was_read() -> bool {
    !matches!(LINK_READ.get(), LinkRead::Pending)
}

/// True when the parser reads every text on every planned day.
fn readable(
    texts: &[&str],
    days: &std::ops::Range<i64>,
    parses: impl Fn(&mut calendar::ZoneBlocks, &str, chrono::NaiveDate) -> bool,
) -> Option<()> {
    for day in days.clone() {
        let date = date_of(day)?;
        let mut zones = calendar::ZoneBlocks::default();
        for text in texts {
            if !parses(&mut zones, text, date) {
                return None;
            }
        }
    }
    Some(())
}

/// The note of a fetched text that cannot be read here.
const UNREAD: &str = "ics: ValueError";

/// Makes each fetched text that the parser cannot take, alone or beside the
/// ones before it, a failed source.
fn drop_unread(
    sources: &mut [Source],
    linked: &BTreeMap<usize, usize>,
    web: bool,
    days: &std::ops::Range<i64>,
    parses: impl Fn(&mut calendar::ZoneBlocks, &str, chrono::NaiveDate) -> bool,
) {
    for (&index, &row) in linked {
        let taken = sources.iter().enumerate().filter_map(|(at, source)| {
            let counts = !linked.contains_key(&at) || at <= index;
            match source {
                Source::Ics(text, _) if counts => Some(text.as_str()),
                _ => None,
            }
        });
        if readable(&taken.collect::<Vec<_>>(), days, &parses).is_none() {
            sources[index] = Source::Note(if web {
                damage::unreadable(row, "ValueError")
            } else {
                UNREAD.into()
            });
        }
    }
}

/// The texts of the sources that are read by now.
fn read_texts(sources: &[Source]) -> Vec<&str> {
    sources
        .iter()
        .filter_map(|source| match source {
            Source::Ics(text, _) => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

enum Source {
    Ics(String, Vec<String>),
    /// A link that is checked and not fetched yet, and whether it may still
    /// hand over (`false`) or must end as an error row (`true`).
    /// Keep the configured row number even when earlier rows were ignored.
    Link(String, bool, Vec<String>, usize),
    /// A source that gives only its note: a missing file or a failed sign-in.
    Note(String),
    Graph(Fields, String),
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

fn graph_api(row: &Fields) -> Option<(String, String)> {
    let api = match field(row, "api") {
        None => GRAPH_API,
        // Python and the native transport can map a Unicode host differently.
        Some(Canon::Str(api)) if api.is_ascii() => api.trim_end_matches('/'),
        _ => return None,
    };
    let parsed = careerbrew_sources::http::parse_url(api).ok()?;
    if api.contains(['?', '#'])
        || careerbrew_sources::http::rewritten(api)
        || (parsed.scheme != "https"
            && !matches!(
                careerbrew_sources::http::policy_host(&parsed.host),
                "127.0.0.1" | "localhost" | "::1"
            ))
    {
        return None;
    }
    Some((api.to_owned(), parsed.host))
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
    calendar::upper_names(&unfold(text)).starts_with("BEGIN:VCALENDAR")
}

/// Python's `str(m).strip().lower()` for one entry of an iterable owner field.
fn me_item(item: &Canon) -> Option<String> {
    let text = crate::impact::said(item)?;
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
        Some(Canon::Float(n)) if *n == 0.0 => Vec::new(),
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

/// `calendar.events_for(day)` with every fact of each event, for calendars
/// that are local `.ics` files: the events by start, and the note of each
/// file that gives none. None for any other calendar or a shape Python alone reads.
pub fn local_events(
    store: &Store,
    root: &Path,
    home: &Path,
    zone: &str,
    day: chrono::NaiveDate,
) -> Option<(Vec<calendar::Event>, Vec<String>)> {
    damage::check(damage::local_problem(store, root, home))?;
    let rows = configured(store, root)?;
    if rows.is_empty() {
        return Some((Vec::new(), Vec::new()));
    }
    let zone = calendar::zone(zone).ok()?;
    let mut events = Vec::new();
    let mut zones = calendar::ZoneBlocks::default();
    let mut notes = Vec::new();
    for row in rows {
        if ignored_kind(field(&row, "kind")) {
            continue;
        }
        if !matches!(field(&row, "kind"), Some(Canon::Str(kind)) if kind == "ics") {
            return None;
        }
        let me = me_addresses(field(&row, "me"))?;
        match local_ics(&row, home)? {
            Ok(text) => match zones.parse(&text, day, zone, &me).ok()? {
                Some(loaded) => events.extend(loaded),
                None => notes.push("ics: ValueError".into()),
            },
            Err(class) => notes.push(format!("ics: {class}")),
        }
    }
    events.sort_by_key(|event| event.start);
    Some((events, notes))
}

fn wall(at: chrono::NaiveDateTime) -> i64 {
    at.and_utc().timestamp_micros()
}

/// `events_for(day)` for each of `days` (days since 1970-01-01), in the zone
/// named `zone`; `home` is where `~/` points.
/// What `load` does with a subscription and a Microsoft calendar.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Fetch {
    /// Read them. None for a text that only Python reads.
    #[default]
    Strict,
    /// Read none of them: every reason to hand over that needs no request.
    Skip,
    /// Read them. A source that cannot be read here is a failed source, as one
    /// that raises is in Python: nothing may hand over after a request.
    Tolerant,
}

#[allow(clippy::too_many_arguments)]
pub fn load(
    store: &Store,
    root: &Path,
    home: &Path,
    zone: &str,
    days: std::ops::Range<i64>,
    outlook: Option<Vec<Fields>>,
    refresh_started: Option<&AtomicBool>,
    fetch: Fetch,
    checks_only: bool,
    links: &Links,
    mode: CalendarRead,
) -> Option<Calendar> {
    damage::check(damage::local_problem(store, root, home))?;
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
    // Even a proxy check can start a command. Validate the entire list,
    // including plugin calendars, before processing the first source.
    let rows = rows
        .into_iter()
        .map(|row| {
            let address = match field(&row, "kind") {
                Some(Canon::Str(kind)) if kind == "graph" => Some(graph_api(&row)?),
                _ => None,
            };
            Some((row, address))
        })
        .collect::<Option<Vec<_>>>()?;
    let mut network = Transport::from_env().within(Duration::from_secs(30));
    let parses = |zones: &mut calendar::ZoneBlocks, text: &str, date| {
        zones.parse(text, date, zone, &[]).is_ok()
    };
    let mut sources = Vec::new();
    let mut allowed_hosts = None;
    let committed = matches!(mode, CalendarRead::Facts | CalendarRead::WatchPlan);
    let facts = matches!(mode, CalendarRead::Check | CalendarRead::Facts);
    for (index, (row, address)) in rows.into_iter().enumerate() {
        if ignored_kind(field(&row, "kind")) {
            continue;
        }
        let Canon::Str(kind) = field(&row, "kind")? else {
            return None;
        };
        match kind.as_str() {
            "ics" if remote && link(&row).is_some() => {
                out.linked = true;
                let me = if facts {
                    me_addresses(field(&row, "me"))?
                } else {
                    vec![]
                };
                if mode == CalendarRead::Check {
                    // The host is part of the secret. Only a blanket proxy
                    // exemption can be established without resolving it.
                    if network.proxied("") {
                        PROXY_STOP.set(true);
                        return None;
                    }
                    continue;
                }
                if allowed_hosts.is_none() {
                    allowed_hosts = Some(careerbrew_sources::allowed_hosts().ok()?);
                }
                let allowed = allowed_hosts.as_ref()?.as_deref();
                let link = link(&row)?;
                // After preflight the watcher must keep the other calendars,
                // even when the link came from an environment variable.
                let kept = committed
                    || mode == CalendarRead::Web
                    || runs_a_tool(link)
                    || refresh_started.is_some();
                let located = located(link, &network, allowed, links, kept)
                    .or_else(|| committed.then_some(Located::Read(Err("ValueError"))))?;
                sources.push(match located {
                    Located::Link(url) => Source::Link(url, kept, me, index),
                    Located::Read(Ok(text))
                        if committed && damage::component_problem(&text, FILE).is_some() =>
                    {
                        Source::Note(UNREAD.into())
                    }
                    Located::Read(Ok(text)) => {
                        damage::subscription(&text, index, kept && mode != CalendarRead::Web)?;
                        feed(text, me, kept, None, &read_texts(&sources), &days, parses)?
                    }
                    Located::Read(Err(class)) if mode == CalendarRead::Web => {
                        Source::Note(damage::unreadable(index, class))
                    }
                    Located::Read(Err(class)) => Source::Note(format!("ics: {class}")),
                });
            }
            "ics" => match local_ics(&row, home)? {
                Ok(text) => {
                    let me = if facts {
                        me_addresses(field(&row, "me"))?
                    } else {
                        vec![]
                    };
                    sources.push(Source::Ics(text, me));
                }
                Err(class) => {
                    let note = format!("ics: {class}");
                    out.errors.push(note.clone());
                    sources.push(Source::Note(note));
                }
            },
            "graph" if remote => {
                let (api, host) = address?;
                if allowed_hosts.is_none() {
                    allowed_hosts = Some(careerbrew_sources::allowed_hosts().ok()?);
                }
                out.linked = true;
                // Cache the policy, but check each source before resolving its token.
                let allowed = allowed_hosts.as_ref()?.as_deref();
                let mut hosts = std::iter::once(api.as_str())
                    .chain(device(&row).then_some("login.microsoftonline.com"));
                if let Err(error) =
                    hosts.try_for_each(|host| careerbrew_sources::http::check_host(host, allowed))
                {
                    let note = graph_error(error);
                    out.errors.push(note.clone());
                    sources.push(Source::Note(note));
                    continue;
                }
                if !matches!(field(&row, "token"), Some(Canon::Str(_)))
                    || network.proxied(&host)
                    || (device(&row) && network.proxied("login.microsoftonline.com"))
                {
                    return None;
                }
                if mode != CalendarRead::Check {
                    sources.push(Source::Graph(row, api));
                }
            }
            _ => return None,
        }
    }
    // Each reason to hand over is checked before the first fetch of a link.
    if !committed {
        readable(&read_texts(&sources), &days, parses)?;
    }
    if checks_only {
        return Some(out);
    }
    if fetch == Fetch::Skip {
        sources.retain(|source| !matches!(source, Source::Link(..) | Source::Graph(..)));
    }
    let mut linked = BTreeMap::new();
    for index in 0..sources.len() {
        let Source::Link(url, kept, me, row) = &sources[index] else {
            continue;
        };
        linked.insert(index, *row);
        LINK_READ.set(LinkRead::Fetched);
        if let Some(started) = refresh_started {
            started.store(true, Ordering::Relaxed);
        }
        let allowed = allowed_hosts.as_ref()?.as_deref();
        // From here None ends the command: see `LINK_STOP`.
        let source = match fetched(url, &network, allowed) {
            Ok(text) if committed && damage::component_problem(&text, FILE).is_some() => {
                Source::Note(UNREAD.into())
            }
            Ok(text) => {
                damage::subscription(&text, *row, *kept)?;
                feed(
                    text,
                    me.clone(),
                    *kept || fetch == Fetch::Tolerant,
                    (mode == CalendarRead::Web).then_some(*row),
                    &read_texts(&sources[..index]),
                    &days,
                    parses,
                )?
            }
            Err(class) if mode == CalendarRead::Web => {
                Source::Note(damage::unreadable(*row, class))
            }
            Err(class) => Source::Note(format!("ics: {class}")),
        };
        sources[index] = source;
    }
    if !linked.is_empty() {
        // The time a link took is not the sign-in's.
        network = Transport::from_env().within(Duration::from_secs(30));
        if fetch == Fetch::Tolerant || mode == CalendarRead::Web {
            drop_unread(
                &mut sources,
                &linked,
                mode == CalendarRead::Web,
                &days,
                parses,
            );
        }
        // A feed the parser refuses stops before a token refresh writes.
        if !committed {
            readable(&read_texts(&sources), &days, parses)?;
        }
    }
    enum CalendarFeed {
        Ics(String, Vec<String>),
        Note(String),
        Graph {
            token: String,
            device: bool,
            api: String,
        },
        Window(calendar::GraphWindow),
    }
    let mut calendars = Vec::new();
    // Only this calendar read shares a failure across its token requests.
    let mut reconnect_needed = false;
    for source in sources {
        match source {
            Source::Ics(text, me) => calendars.push(CalendarFeed::Ics(text, me)),
            Source::Link(..) => return None,
            Source::Note(note) => calendars.push(CalendarFeed::Note(note)),
            Source::Graph(row, api) => {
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
                match transport::outlook_bearer_in_read(&network, &cfg, allowed, reconnect_needed) {
                    Ok(token) if committed => {
                        let headers = graph_headers(&token);
                        let mut request = |url: &str| network.get_json(url, &headers, allowed);
                        match calendar::graph_calendar_window(
                            date_of(days.start)?,
                            date_of(days.end)?,
                            zone,
                            &api,
                            &mut request,
                        ) {
                            Ok(events) => calendars.push(CalendarFeed::Window(events)),
                            Err(error) => {
                                let note = graph_error(error);
                                if device && !out.errors.contains(&note) {
                                    out.errors.push(note.clone());
                                }
                                calendars.push(CalendarFeed::Note(note));
                            }
                        }
                    }
                    Ok(token) => calendars.push(CalendarFeed::Graph { token, device, api }),
                    Err(error) => {
                        reconnect_needed |= error.class == "ReconnectNeeded";
                        let note = token_failure(&cfg, &error);
                        out.errors.push(note.clone());
                        calendars.push(CalendarFeed::Note(note));
                    }
                }
            }
        }
    }
    let first_day = days.start;
    for day in days {
        let date = date_of(day)?;
        let mut zones = calendar::ZoneBlocks::default();
        let mut meetings = Vec::new();
        let mut errors = Vec::new();
        for (index, source) in calendars.iter().enumerate() {
            let events = match source {
                CalendarFeed::Ics(text, me) => match zones.parse(text, date, zone, me) {
                    Ok(Some(events)) => events,
                    Err(_) if !committed => return None,
                    Ok(None) | Err(_) => {
                        let note = linked
                            .get(&index)
                            .filter(|_| mode == CalendarRead::Web)
                            .map_or_else(
                                || UNREAD.to_owned(),
                                |row| damage::unreadable(*row, "ValueError"),
                            );
                        if day == first_day {
                            out.errors.push(note.clone());
                        }
                        errors.push(note);
                        continue;
                    }
                },
                CalendarFeed::Note(note) => {
                    errors.push(note.clone());
                    continue;
                }
                CalendarFeed::Window(window) => {
                    if window.invalid_days.contains(&date) {
                        errors.push("graph: ValueError".to_owned());
                        continue;
                    }
                    if day == first_day && window.undated_error {
                        errors.push("graph: ValueError".to_owned());
                    }
                    // The API returns overlaps, including events that began yesterday.
                    let start = date.and_hms_opt(0, 0, 0)?;
                    let end = date.succ_opt()?.and_hms_opt(0, 0, 0)?;
                    window
                        .events
                        .iter()
                        .filter(|e| e.start.naive_local() < end && e.end.naive_local() > start)
                        .filter(|e| e.busy)
                        .cloned()
                        .collect()
                }
                CalendarFeed::Graph { token, device, api } => {
                    let headers = graph_headers(token);
                    let allowed = allowed_hosts.as_ref()?.as_deref();
                    let mut fetch = |url: &str| network.get_json(url, &headers, allowed);
                    match calendar::graph_calendar(date, zone, api, &mut fetch) {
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
            out.readable_days.insert(day);
            for event in events {
                if !event.busy {
                    continue;
                }
                if facts && day == first_day {
                    out.events.push(event.clone());
                }
                let (start, end) = (event.start.naive_local(), event.end.naive_local());
                // Python prints and compares wall-clock times only.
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
    out.events.sort_by_key(|event| event.start);
    Some(out)
}

/// The date `day` days after 1970-01-01.
fn date_of(day: i64) -> Option<chrono::NaiveDate> {
    chrono::NaiveDate::from_ymd_opt(1970, 1, 1)?.checked_add_signed(chrono::Duration::days(day))
}

fn graph_headers(token: &str) -> [(&'static str, String); 2] {
    [
        ("Authorization", format!("Bearer {token}")),
        ("Prefer", r#"outlook.timezone="UTC""#.to_owned()),
    ]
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
    fn a_lone_event_is_read_as_pythons_walk_reads_it() {
        let lone =
            "BEGIN:VEVENT\r\nUID:a\r\nDTSTART:20261007T130000Z\r\nSUMMARY:S\r\nEND:VEVENT\r\n";
        let text = calendar_text(lone.to_owned()).unwrap().unwrap();
        let day = chrono::NaiveDate::from_ymd_opt(2026, 10, 7).unwrap();
        let zone = calendar::zone("Etc/UTC").unwrap();
        let events = calendar::parse_ics(&text, day, zone, &[]).unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].title, "S");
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

    #[test]
    fn me_is_walked_as_python_walks_it() {
        let text = |t: &str| Canon::Str(t.into());
        assert_eq!(me_addresses(Some(&text("A b"))).unwrap(), ["a", "b"]);
        let map = Canon::Map(vec![(text(" Me@Example.invalid "), Canon::Null)]);
        assert_eq!(me_addresses(Some(&map)).unwrap(), ["me@example.invalid"]);
        let seven = Canon::Int("7".parse().unwrap());
        let list = Canon::List(vec![seven, Canon::Bool(true), Canon::Null, text("")]);
        assert_eq!(me_addresses(Some(&list)).unwrap(), ["7", "true", "none"]);
        assert!(me_addresses(Some(&Canon::Float(-0.0))).unwrap().is_empty());
        assert!(me_addresses(None).unwrap().is_empty());
        assert!(me_addresses(Some(&Canon::Bool(true))).is_none());
        assert_eq!(
            me_addresses(Some(&Canon::List(vec![list]))).unwrap(),
            ["[7, true, none, '']"]
        );
        assert!(me_addresses(Some(&Canon::Int("7".parse().unwrap()))).is_none());
    }

    #[test]
    fn odd_line_forms_read_as_python_reads_them() {
        let plain = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
        for (old, new) in [
            ("BEGIN:VEVENT", "BEGIN;X-P=\"a:b\":VEVENT"),
            ("BEGIN:VEVENT", "BEGIN :VEVENT"),
            ("END:VEVENT", "END ;X-P=1:VEVENT"),
            ("BEGIN:VEVENT", "BEGIN:VE\r\n\r\n VENT"),
        ] {
            let text = plain.replace(old, new);
            assert_eq!(calendar::python_lines(&text), plain, "{text:?}");
            assert_eq!(calendar_text(text), Some(Ok(plain.to_owned())));
        }
        let only_cr = plain.replace("\r\n", "\r");
        assert_eq!(calendar_text(only_cr.clone()), Some(Err("ValueError")));
        assert_eq!(
            calendar::universal_newlines(&only_cr),
            plain.replace('\r', "")
        );
        let bare = plain.replace("BEGIN:VEVENT\r\n", "BEGIN:VEVENT\r\nsync\r\n");
        assert_eq!(calendar::python_lines(&bare), plain);
        let outside = plain.replace("BEGIN:VEVENT", "sync\r\nBEGIN:VEVENT");
        assert_eq!(calendar_text(outside), Some(Err("ValueError")));
        assert_eq!(calendar::python_lines(&format!("\n {plain}")), plain);
        let empty = plain.replace("BEGIN:VEVENT", "X-NOTE;LANGUAGE=en\r\nBEGIN:VEVENT");
        // `icalendar` ends a line of parameters and no value with a colon.
        let ended = empty.replace("LANGUAGE=en", "LANGUAGE=en:");
        assert_eq!(calendar_text(empty), Some(Ok(ended)));
        let bogus = plain.replace("END:VEVENT", "END;BOGUS:VCALENDAR\r\nEND:VEVENT");
        assert_eq!(calendar::python_lines(&bogus), plain);
        for (value, held) in [("VEVENT\r", "VEVENT\u{fdd0}"), ("VEVENT ", "VEVENT ")] {
            let text = plain.replace("BEGIN:VEVENT", &format!("BEGIN:{value}"));
            let want = plain.replace("BEGIN:VEVENT", &format!("BEGIN:{held}"));
            assert_eq!(calendar::python_lines(&text), want, "{value:?}");
        }
    }

    #[test]
    fn a_second_calendar_is_refused() {
        let event = "BEGIN:VEVENT\r\nUID:a\r\nEND:VEVENT\r\n";
        let (open, end) = ("BEGIN:VCALENDAR\r\n", "END:VCALENDAR\r\n");
        let one = format!("{open}{event}{end}");
        for (tail, want) in [
            ("".to_string(), Shape::One),
            ("\r\n\r\n".to_string(), Shape::One),
            (one.clone(), Shape::Refused),
            (one.to_lowercase(), Shape::Refused),
            (event.to_string(), Shape::Refused),
            (format!("{open}{event}"), Shape::Python),
            (open.to_string(), Shape::Python),
            ("BEGIN:VEVENT\r\n".to_string(), Shape::Python),
        ] {
            assert_eq!(shape(&format!("{one}{tail}")), want, "{tail}");
        }
        // A calendar inside a calendar is read here, as Python walks it.
        assert_eq!(shape(&format!("{open}{one}{one}{end}")), Shape::One);
        let timed = "BEGIN:VEVENT\r\nUID:a\r\nDTSTART:20261130T130000Z\r\nEND:VEVENT\r\n";
        let nested = format!("{open}{open}{timed}{end}{end}");
        let zone = calendar::zone("Etc/UTC").unwrap();
        let day = chrono::NaiveDate::from_ymd_opt(2026, 11, 30).unwrap();
        let events = calendar::parse_ics(&nested, day, zone, &[]).unwrap();
        assert_eq!(events.len(), 1);
    }
}
