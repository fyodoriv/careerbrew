//! The Work page's read-only project and task rows (`projects.tree`,
//! `projects.watch_list`, `projects.task_projects`, `server._ranked_first` and
//! `priorities.rank`), as ordered `Canon` mappings in Python's key order.
//!
//! Stored records are read by the caller and only checked here. None means a
//! shape this port does not read as Python does: the caller then asks Python.
//! Nothing here writes a file or an event.

use crate::levels::Level;
use crate::{project_priority, projects, python_round};
use careerbrew_vault::canon::Canon;
use chrono::{DateTime, FixedOffset, NaiveDate};
use serde_json::{Map, Value};
use std::path::PathBuf;

pub type Pairs = [(Canon, Canon)];

/// What a reading of the sources depends on beside the record itself.
pub struct Reading {
    pub data_root: PathBuf,
    pub home: PathBuf,
    /// `calendar.now()`, its offset kept.
    pub now: DateTime<FixedOffset>,
    /// Every installed plugin's `agent_reads`.
    pub agent_reads: Vec<String>,
    /// The merged policy's `allowed_hosts`; None allows every host.
    pub allowed_hosts: Option<Vec<String>>,
}

pub fn get<'a>(pairs: &'a Pairs, key: &str) -> Option<&'a Canon> {
    pairs
        .iter()
        .find(|(k, _)| matches!(k, Canon::Str(k) if k == key))
        .map(|(_, v)| v)
}

/// `{**row, key: value}`: a key that is there keeps its place.
pub fn set(pairs: &mut Vec<(Canon, Canon)>, key: &str, value: Canon) {
    match pairs
        .iter_mut()
        .find(|(k, _)| matches!(k, Canon::Str(k) if k == key))
    {
        Some(slot) => slot.1 = value,
        None => pairs.push((s(key), value)),
    }
}

pub fn truthy(value: Option<&Canon>) -> bool {
    match value {
        None | Some(Canon::Null) => false,
        Some(Canon::Bool(b)) => *b,
        Some(Canon::Int(n)) => n.to_string() != "0",
        Some(Canon::Float(f)) => *f != 0.0,
        Some(Canon::Str(t)) => !t.is_empty(),
        Some(Canon::List(items)) => !items.is_empty(),
        Some(Canon::Map(pairs)) => !pairs.is_empty(),
        Some(Canon::Date(_) | Canon::DateTime(_)) => true,
    }
}

/// A mapping with distinct text keys.
pub fn map(value: &Canon) -> Option<&Pairs> {
    let Canon::Map(pairs) = value else {
        return None;
    };
    pairs
        .iter()
        .enumerate()
        .all(|(i, (key, _))| {
            matches!(key, Canon::Str(_)) && pairs[..i].iter().all(|(other, _)| other != key)
        })
        .then_some(pairs.as_slice())
}

/// `value or {}` read as a dict.
pub fn map_or_empty(value: Option<&Canon>) -> Option<&Pairs> {
    match value {
        Some(value) if truthy(Some(value)) => map(value),
        _ => Some(&[]),
    }
}

/// `value or []` read as a list.
pub fn list_or_empty(value: Option<&Canon>) -> Option<&[Canon]> {
    match value {
        Some(Canon::List(items)) => Some(items),
        other if !truthy(other) => Some(&[]),
        _ => None,
    }
}

fn s(text: &str) -> Canon {
    Canon::Str(text.to_owned())
}

fn int(value: usize) -> Canon {
    Canon::Int((value as u64).into())
}

fn row(items: Vec<(&str, Canon)>) -> Canon {
    Canon::Map(items.into_iter().map(|(k, v)| (s(k), v)).collect())
}

/// A text field: absent reads as "".
fn text<'a>(pairs: &'a Pairs, key: &str) -> Option<&'a str> {
    match get(pairs, key) {
        None => Some(""),
        Some(Canon::Str(t)) => Some(t),
        _ => None,
    }
}

/// `str(value or "")` for a text or a YAML date.
fn stamp_text(pairs: &Pairs, key: &str) -> Option<String> {
    match get(pairs, key) {
        None | Some(Canon::Null) => Some(String::new()),
        Some(Canon::Str(t) | Canon::Date(t)) => Some(t.clone()),
        _ => None,
    }
}

fn texts(items: &[Canon]) -> Option<Vec<String>> {
    items
        .iter()
        .map(|item| match item {
            Canon::Str(t) => Some(t.clone()),
            _ => None,
        })
        .collect()
}

/// The saved project limit, including an older YAML number stored as text.
pub fn stale_days(value: Option<&Canon>) -> Option<i64> {
    match value {
        None => Some(7),
        Some(Canon::Int(days)) => days.to_string().parse().ok(),
        Some(Canon::Str(days)) => int_text(days),
        _ => None,
    }
}

/// Python's `int(text)`: outer spaces, one sign, the decimal digits of any
/// script and single underscores between digits.
pub fn int_text(text: &str) -> Option<i64> {
    use careerbrew_policy::text::is_decimal;
    // Each run of decimal digits starts at a zero and holds tens.
    let ascii = |c: char| {
        if !is_decimal(c) {
            return c;
        }
        let before = (1..)
            .map_while(|back| char::from_u32(c as u32 - back))
            .take_while(|&c| is_decimal(c))
            .count();
        char::from(b'0' + (before % 10) as u8)
    };
    let text: String = text.trim().chars().map(ascii).collect();
    let text = text.as_str();
    let digits = text.strip_prefix(['+', '-']).unwrap_or(text);
    if digits.split('_').any(str::is_empty) {
        return None;
    }
    text.replace('_', "").parse().ok()
}

/// `date.fromisoformat` for the one spelling this port reads.
fn day(value: &str) -> Option<NaiveDate> {
    (value.len() == 10)
        .then(|| NaiveDate::parse_from_str(value, "%Y-%m-%d").ok())
        .flatten()
}

/// One saved source.
struct Source<'a> {
    kind: &'a str,
    reference: &'a str,
    checked_at: Canon,
    /// `checked_at` as a time; None when it was never checked.
    checked: Option<DateTime<FixedOffset>>,
    /// Never read, never stale (`bool(reference_reason(s))`).
    is_reference: bool,
    reader: &'static str,
    status: Canon,
}

/// The characters whose NFKC form holds `/`, `?`, `#`, `@` or `:`. `urlsplit`
/// raises on one anywhere in the netloc (`_checknetloc`).
const HIDES_A_SEPARATOR: &str = "\u{2047}\u{2048}\u{2049}\u{2100}\u{2101}\u{2105}\u{2106}\u{2a74}\
    \u{fe13}\u{fe16}\u{fe55}\u{fe56}\u{fe5f}\u{fe6b}\u{ff03}\u{ff0f}\u{ff1a}\u{ff1f}\u{ff20}";

/// `urlsplit(ref).hostname` for a plain address; None for another spelling.
fn hostname(reference: &str) -> Option<String> {
    let (scheme, rest) = reference.split_once("://")?;
    let mut letters = scheme.bytes();
    if !letters.next()?.is_ascii_alphabetic()
        || !letters.all(|b| b.is_ascii_alphanumeric() || b"+.-".contains(&b))
        || reference.chars().any(char::is_control)
    {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next()?;
    // Before the user name goes: Python checks the whole netloc.
    if authority.chars().any(|c| HIDES_A_SEPARATOR.contains(c)) {
        return None;
    }
    // `urlsplit(..).hostname` leaves a user name out.
    let authority = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    let (host, port) = authority.split_once(':').unwrap_or((authority, ""));
    (port.bytes().all(|b| b.is_ascii_digit())
        && host
            .chars()
            // `|` stands for a character outside host names (`checkable`).
            .all(|c| c.is_alphanumeric() || "._-|%".contains(c)))
    .then(|| match host.split_once('%') {
        // `hostname` keeps the case after a `%`: it reads it as a zone.
        Some((head, zone)) => format!("{}%{zone}", head.to_lowercase()),
        None => host.to_lowercase(),
    })
}

impl Reading {
    /// Why this reference has no reader in the effective plugin policy.
    pub fn unreadable_reason(&self, reference: &str, kind: &str) -> Option<String> {
        if !reference.contains("://") {
            return Some(String::new());
        }
        Some(self.host_reason(&hostname(reference)?, kind))
    }

    /// [`Self::unreadable_reason`] of a link with this host, which the caller
    /// read as `urlsplit` does.
    pub fn host_reason(&self, host: &str, kind: &str) -> String {
        let on = |known: &str| host == known || host.ends_with(&format!(".{known}"));
        if projects::SIGN_IN_HOSTS.iter().any(|known| on(known)) {
            return format!("careerbrew has no reader for {host} links (they open a sign-in page)");
        }
        let allowed = ["127.0.0.1", "localhost", "::1"].contains(&host)
            || self
                .allowed_hosts
                .as_ref()
                .is_none_or(|hosts| hosts.iter().any(|known| on(known)));
        if kind == "url" && !allowed && !self.agent_reads(kind) {
            return format!("careerbrew may not read {host} links (not in the plugin policy allowed_hosts; a plugin with agent_reads: [url] hands them to the agent)");
        }
        String::new()
    }

    fn agent_reads(&self, kind: &str) -> bool {
        let connector = match kind {
            "tracker" => "jira",
            "repo" => "github",
            "doc" => "gdocs",
            "chat" => "slack",
            "url" => "url",
            _ => return false,
        };
        self.agent_reads.iter().any(|read| read == connector)
    }

    /// `local_file(kind, ref)`.
    fn local_file(&self, kind: &str, reference: &str) -> Option<bool> {
        if kind != "doc" || reference.is_empty() {
            return Some(false);
        }
        let path = if reference == "~" {
            self.home.clone()
        } else if let Some(rest) = reference.strip_prefix("~/") {
            self.home.join(rest)
        } else if reference.starts_with('~') {
            return None;
        } else {
            self.data_root.join(reference)
        };
        Some(path.is_file())
    }

    /// The reader label shown by project lists and individual project views.
    pub fn reader(&self, kind: &str, reference: &str) -> Option<&'static str> {
        let reason = self.unreadable_reason(reference, kind)?;
        self.reader_after(&reason, kind, reference)
    }

    /// [`Self::reader`] of a link with this host.
    pub fn host_reader(&self, host: &str, kind: &str, reference: &str) -> Option<&'static str> {
        self.reader_after(&self.host_reason(host, kind), kind, reference)
    }

    fn reader_after(&self, reason: &str, kind: &str, reference: &str) -> Option<&'static str> {
        Some(if !reason.is_empty() {
            "you"
        } else if self.agent_reads(kind) && !self.local_file(kind, reference)? {
            "agent"
        } else if ["memory", "url", "tracker", "repo", "doc", "chat"].contains(&kind) {
            "careerbrew"
        } else {
            "you"
        })
    }

    fn source<'a>(&self, value: &'a Canon) -> Option<Source<'a>> {
        let pairs = map(value)?;
        let (Some(Canon::Str(kind)), Some(Canon::Str(reference))) =
            (get(pairs, "kind"), get(pairs, "ref"))
        else {
            return None;
        };
        let checked_at = get(pairs, "checked_at").cloned().unwrap_or(Canon::Null);
        let checked = match &checked_at {
            Canon::Null => None,
            Canon::Str(t) if t.is_empty() => None,
            Canon::Str(t) => Some(careerbrew_vault::clock::aware_at(t)?),
            _ => return None,
        };
        let unreadable = !self.unreadable_reason(reference, kind)?.is_empty();
        let is_reference = match get(pairs, "reference") {
            Some(Canon::Bool(marked)) => *marked,
            None | Some(Canon::Null) => unreadable,
            _ => return None,
        };
        let reader = self.reader(kind, reference)?;
        Some(Source {
            kind,
            reference,
            checked_at,
            checked,
            is_reference,
            reader,
            status: get(pairs, "status").cloned().unwrap_or_else(|| s("")),
        })
    }

    fn stale(&self, source: &Source<'_>, limit: i64) -> bool {
        !source.is_reference
            && source.checked.is_none_or(|checked| {
                (self.now - checked)
                    .num_microseconds()
                    .is_some_and(|age| i128::from(age) > i128::from(limit) * 86_400_000_000)
            })
    }
}

/// One project record, with what every row about it needs.
struct Project<'a> {
    name: &'a str,
    pairs: &'a Pairs,
    promise: bool,
    archived: bool,
    limit: i64,
    sources: Vec<Source<'a>>,
    quiet: bool,
    prep: Option<Canon>,
}

/// The stored projects, every one readable.
pub struct Projects<'a> {
    every: Vec<Project<'a>>,
}

/// The keys of an object `readiness` built, in Python's order.
fn ordered(value: &Value, keys: &[&str]) -> Option<Vec<(Canon, Canon)>> {
    keys.iter()
        .map(|key| Some((s(key), careerbrew_setup::value::to_canon(value.get(*key)?))))
        .collect()
}

/// `readiness(name, p)` for a prep project whose gate records are plain.
pub fn prep(name: &str, pairs: &Pairs) -> Option<Canon> {
    let marks = map_or_empty(get(pairs, "gates"))?;
    for (key, value) in marks {
        let plain = |v: &Canon| matches!(v, Canon::Str(_));
        match key {
            Canon::Str(key) if key == "links" => {
                if !map_or_empty(Some(value))?.iter().all(|(_, at)| plain(at)) {
                    return None;
                }
            }
            _ if !plain(value) => return None,
            _ => {}
        }
    }
    for source in list_or_empty(get(pairs, "sources"))? {
        let source = map(source)?;
        for key in ["kind", "ref"] {
            if !matches!(get(source, key), Some(Canon::Str(_))) {
                return None;
            }
        }
    }
    for quiz in list_or_empty(get(pairs, "quizzes"))? {
        let quiz = map(quiz)?;
        let (Some(Canon::Int(asked)), Some(Canon::Int(missed)), Some(Canon::Str(_))) =
            (get(quiz, "asked"), get(quiz, "missed"), get(quiz, "at"))
        else {
            return None;
        };
        let asked: u32 = asked.to_string().parse().ok()?;
        let _: u32 = missed.to_string().parse().ok()?;
        if asked == 0 {
            return None;
        }
    }
    text(pairs, "event_on")?;
    let value = careerbrew_setup::value::from_canon(&Canon::Map(pairs.to_vec()));
    let ready = projects::readiness(name, &value);
    let mut out = ordered(
        &ready,
        &[
            "event_on", "done", "total", "ready", "gates", "quiz", "quizzes",
        ],
    )?;
    let gates = ready["gates"]
        .as_array()?
        .iter()
        .map(|gate| ordered(gate, &["gate", "text", "done", "at", "note", "fix"]).map(Canon::Map))
        .collect::<Option<Vec<_>>>()?;
    set(&mut out, "gates", Canon::List(gates));
    if !ready["quiz"].is_null() {
        let quiz = ordered(&ready["quiz"], &["at", "asked", "missed", "score"])?;
        set(&mut out, "quiz", Canon::Map(quiz));
    }
    Some(Canon::Map(out))
}

impl<'a> Projects<'a> {
    /// `records` is the `projects` mapping of `work/projects.yaml`.
    pub fn read(records: &'a Pairs, reading: &Reading) -> Option<Self> {
        Self::read_records(records, reading, true)
    }

    /// Watch lists skip promises before reading their details.
    pub fn read_watched(records: &'a Pairs, reading: &Reading) -> Option<Self> {
        Self::read_records(records, reading, false)
    }

    fn read_records(records: &'a Pairs, reading: &Reading, include_promises: bool) -> Option<Self> {
        let today = reading.now.date_naive();
        let mut every = Vec::new();
        for (name, record) in records {
            let Canon::Str(name) = name else {
                return None;
            };
            let pairs = map(record)?;
            let kind = text(pairs, "kind")?;
            if !include_promises && kind == "promise" {
                continue;
            }
            for key in ["title", "group", "parent"] {
                if !matches!(get(pairs, key), None | Some(Canon::Null | Canon::Str(_))) {
                    return None;
                }
            }
            for key in [
                "archived_at",
                "created_at",
                "status",
                "status_since",
                "status_reason",
            ] {
                stamp_text(pairs, key)?;
            }
            let limit = stale_days(get(pairs, "stale_after_days"))?;
            let Canon::List(sources) = get(pairs, "sources")? else {
                return None;
            };
            let quiet = match get(pairs, "quiet_until") {
                Some(Canon::Str(until)) if !until.is_empty() => today < day(until)?,
                other if !truthy(other) => false,
                _ => return None,
            };
            every.push(Project {
                name,
                pairs,
                promise: kind == "promise",
                archived: truthy(get(pairs, "archived_at")),
                limit,
                sources: sources
                    .iter()
                    .map(|source| reading.source(source))
                    .collect::<Option<_>>()?,
                quiet,
                prep: if kind == "prep" {
                    Some(prep(name, pairs)?)
                } else {
                    None
                },
            });
        }
        Some(Self { every })
    }

    /// `task_projects()`: task id -> the first project, in file order, that
    /// links it.
    pub fn task_projects(&self) -> Option<Map<String, Value>> {
        let mut out = Map::new();
        for project in &self.every {
            let tasks = match get(project.pairs, "tasks") {
                None => &[][..],
                Some(Canon::List(items)) => items,
                _ => return None,
            };
            for task in texts(tasks)? {
                out.entry(task)
                    .or_insert_with(|| Value::String(project.name.to_owned()));
            }
        }
        Some(out)
    }

    /// `_ranked_first(tree(), rank)`; `rank` is each ranked project's place,
    /// rank 1 first.
    pub fn tree(&self, reading: &Reading, rank: &[String]) -> Option<Vec<Canon>> {
        let shown: Vec<&Project<'_>> = self.every.iter().filter(|p| !p.promise).collect();
        let find = |name: &str| shown.iter().position(|p| p.name == name);
        let parent = |i: usize| text_or_blank(shown[i].pairs, "parent");
        let mut kids = vec![Vec::new(); shown.len()];
        let mut roots = Vec::new();
        for (i, project) in shown.iter().enumerate() {
            let own = find(parent(i)).filter(|_| parent(i) != project.name);
            match own {
                Some(p) => kids[p].push(i),
                None => roots.push(i),
            }
        }
        // Projects with no group come last.
        let order = |i: &usize| {
            let group = text_or_blank(shown[*i].pairs, "group");
            let group = if group.is_empty() { "\u{ffff}" } else { group };
            (group, shown[*i].name)
        };
        roots.sort_by_key(order);
        for list in &mut kids {
            list.sort_by_key(order);
        }
        let mut walked = Vec::new();
        let mut seen = vec![false; shown.len()];
        let mut all: Vec<usize> = (0..shown.len()).collect();
        all.sort_by_key(order);
        for start in roots.into_iter().chain(all) {
            let mut stack = vec![(start, 0usize)];
            while let Some((i, depth)) = stack.pop() {
                if std::mem::replace(&mut seen[i], true) {
                    continue;
                }
                walked.push((i, depth));
                stack.extend(kids[i].iter().rev().map(|child| (*child, depth + 1)));
            }
        }
        // A later duplicate in the ranking wins, as in a dict comprehension.
        let place = |i: usize| {
            rank.iter()
                .rposition(|name| name == shown[i].name)
                .map(|at| at + 1)
        };
        let ranked_above = |i: usize| {
            let mut name = parent(i);
            let mut passed: Vec<&str> = Vec::new();
            while !name.is_empty() && !passed.contains(&name) {
                passed.push(name);
                if rank.iter().any(|ranked| ranked == name) {
                    return true;
                }
                name = find(name).map_or("", parent);
            }
            false
        };
        let mut blocks: Vec<(usize, Vec<(usize, usize)>)> = Vec::new();
        let mut taken = vec![false; walked.len()];
        for (at, (i, depth)) in walked.iter().enumerate() {
            let Some(place) = place(*i).filter(|_| !ranked_above(*i)) else {
                continue;
            };
            let mut end = at + 1;
            while end < walked.len() && walked[end].1 > *depth {
                end += 1;
            }
            blocks.push((
                place,
                walked[at..end]
                    .iter()
                    .map(|(x, d)| (*x, d - depth))
                    .collect(),
            ));
            taken[at..end].fill(true);
        }
        blocks.sort_by_key(|(place, _)| *place);
        let rest = walked
            .iter()
            .zip(&taken)
            .filter(|(_, taken)| !**taken)
            .map(|(row, _)| *row);
        blocks
            .into_iter()
            .flat_map(|(_, rows)| rows)
            .chain(rest)
            .map(|(i, depth)| {
                let p = shown[i];
                let field = |key: &str| get(p.pairs, key).cloned().unwrap_or_else(|| s(""));
                let stale = if p.archived {
                    0
                } else {
                    p.sources
                        .iter()
                        .filter(|source| reading.stale(source, p.limit))
                        .count()
                };
                let mut items = vec![
                    ("name", s(p.name)),
                    ("title", field("title")),
                    ("group", field("group")),
                    ("parent", field("parent")),
                    (
                        "links",
                        Canon::List(list_or_empty(get(p.pairs, "links"))?.to_vec()),
                    ),
                    ("children", int(kids[i].len())),
                    ("depth", int(depth)),
                    ("sources", int(p.sources.len())),
                    ("stale", int(stale)),
                    ("archived", Canon::Bool(p.archived)),
                    ("rank", place(i).map_or(Canon::Null, int)),
                ];
                if level(p.pairs) != Level::Unset {
                    items.push(("focus", field("focus")));
                }
                Some(row(items))
            })
            .collect()
    }

    /// `watch_list(active=True, business=True)`.
    pub fn watched(&self, reading: &Reading) -> Option<Vec<Canon>> {
        self.watch_rows(reading, false)
    }

    pub fn watch_rows(&self, reading: &Reading, include_archived: bool) -> Option<Vec<Canon>> {
        let mut shown: Vec<&Project<'_>> = self
            .every
            .iter()
            .filter(|p| (include_archived || !p.archived) && !p.promise)
            .collect();
        shown.sort_by_key(|p| (level(p.pairs), p.name));
        shown
            .into_iter()
            .map(|p| {
                let field = |key: &str| get(p.pairs, key).cloned().unwrap_or_else(|| s(""));
                let sources: Vec<(bool, Canon)> = p
                    .sources
                    .iter()
                    .map(|source| {
                        let stale = !p.archived && reading.stale(source, p.limit);
                        (
                            stale,
                            row(vec![
                                ("kind", s(source.kind)),
                                ("ref", s(source.reference)),
                                ("checked_at", source.checked_at.clone()),
                                ("stale", Canon::Bool(stale)),
                                ("reference", Canon::Bool(source.is_reference)),
                                ("reader", s(source.reader)),
                                ("status", source.status.clone()),
                            ]),
                        )
                    })
                    .collect();
                let last_checked = p
                    .sources
                    .iter()
                    .filter_map(|source| match &source.checked_at {
                        Canon::Str(at) if !at.is_empty() => Some(at),
                        _ => None,
                    })
                    .max();
                let latest = match list_or_empty(get(p.pairs, "updates"))?.last() {
                    Some(update) if truthy(Some(update)) => Canon::Map(map(update)?.to_vec()),
                    _ => Canon::Null,
                };
                let status = projects::status_fields(&careerbrew_setup::value::from_canon(
                    &Canon::Map(p.pairs.to_vec()),
                ));
                let status = |key: &str| Some(s(status[key].as_str()?));
                let mut items = vec![
                    ("name", s(p.name)),
                    ("title", field("title")),
                    ("group", field("group")),
                    ("parent", field("parent")),
                    ("archived", Canon::Bool(p.archived)),
                    ("status", status("status")?),
                    ("status_reason", status("status_reason")?),
                    ("status_since", status("status_since")?),
                    ("quiet_until", field("quiet_until")),
                    ("quiet", Canon::Bool(p.quiet)),
                    ("stale_after_days", Canon::Int(p.limit.into())),
                    (
                        "stale",
                        int(sources.iter().filter(|(stale, _)| *stale).count()),
                    ),
                    (
                        "last_checked_at",
                        last_checked.map_or(Canon::Null, |at| s(at)),
                    ),
                    ("latest_update", latest),
                    (
                        "sources",
                        Canon::List(sources.into_iter().map(|(_, source)| source).collect()),
                    ),
                ];
                if let Some(prep) = &p.prep {
                    items.push(("prep", prep.clone()));
                }
                if level(p.pairs) != Level::Unset {
                    items.push(("focus", field("focus")));
                }
                Some(row(items))
            })
            .collect()
    }

    /// The populated CLI list, ordered by staleness, oldest check and name.
    pub fn list_text(&self, reading: &Reading, scope: &str, business: bool) -> Option<String> {
        let mut rows = Vec::new();
        let mut background = Vec::new();
        for p in &self.every {
            let status = projects::status_fields(&careerbrew_setup::value::from_canon(
                &Canon::Map(p.pairs.to_vec()),
            ));
            if scope != "all" && status["status"].as_str()? != scope {
                continue;
            }
            let tracked: Vec<_> = p.sources.iter().filter(|s| !s.is_reference).collect();
            let oldest = tracked
                .iter()
                .map(|s| match &s.checked_at {
                    Canon::Str(at) => Some(at.as_str()),
                    _ => None,
                })
                .collect::<Option<Vec<_>>>()
                .and_then(|stamps| stamps.into_iter().min());
            let stale = tracked
                .iter()
                .filter(|source| !p.archived && reading.stale(source, p.limit))
                .count();
            let related = [
                ("group", text_or_blank(p.pairs, "group").to_owned()),
                ("parent", text_or_blank(p.pairs, "parent").to_owned()),
                (
                    "links",
                    texts(list_or_empty(get(p.pairs, "links"))?)?.join(","),
                ),
            ];
            let mut line = format!("{:<24} sources {}  stale {stale}", p.name, p.sources.len());
            let references = p.sources.len() - tracked.len();
            if references > 0 {
                line.push_str(&format!("  references {references}"));
            }
            line.push_str(&format!(
                "  oldest check {}",
                oldest.filter(|at| !at.is_empty()).unwrap_or("never")
            ));
            for (key, text) in related {
                if !text.is_empty() {
                    line.push_str(&format!("  {key} {text}"));
                }
            }
            if let Some(prep) = &p.prep {
                let prep = careerbrew_setup::value::from_canon(prep);
                line.push_str(&format!("  prep ready {}/{}", prep["done"], prep["total"]));
            }
            if p.archived {
                line.push_str("  archived");
            }
            if p.quiet {
                line.push_str(&format!(
                    "  quiet until {}",
                    text_or_blank(p.pairs, "quiet_until")
                ));
            }
            for key in ["status", "status_since", "status_reason"] {
                let value = status[key].as_str()?;
                if !value.is_empty() && (key != "status_reason" || business || value == "archived")
                {
                    line.push_str("  ");
                    line.push_str(value);
                }
            }
            line.push('\n');
            let level = level(p.pairs);
            if level == Level::Background {
                background.push(p.name);
                continue;
            }
            rows.push((
                level,
                std::cmp::Reverse(stale),
                oldest.unwrap_or(""),
                p.name,
                line,
            ));
        }
        rows.sort_unstable_by(|a, b| (a.0, &a.1, a.2, a.3).cmp(&(b.0, &b.1, b.2, b.3)));
        if rows.is_empty() && background.is_empty() {
            let text = match scope {
                "inactive" => "no inactive projects\n",
                "active" if self.every.iter().any(|p| p.archived) => {
                    "no active projects: careerbrew work project add <name>, or see the archived ones: careerbrew work project list --all\n"
                }
                _ => "no projects yet: careerbrew work project add <name>\n",
            };
            return Some(text.into());
        }
        let mut text: String = rows.into_iter().map(|row| row.4).collect();
        if !background.is_empty() {
            background.sort_unstable();
            text.push_str(&format!(
                "background ({}): {}\n",
                background.len(),
                background.join(", ")
            ));
        }
        Some(text)
    }
}

fn level(pairs: &Pairs) -> Level {
    Level::saved(self::text(pairs, "focus"))
}

fn text_or_blank<'a>(pairs: &'a Pairs, key: &str) -> &'a str {
    match get(pairs, key) {
        Some(Canon::Str(t)) => t,
        _ => "",
    }
}

/// `_num(t.get(key, 3), 3.0)` for the values Python's `float` reads here.
fn number(value: Option<&Canon>) -> Option<f64> {
    let number = match value {
        None | Some(Canon::Null) => 3.0,
        Some(Canon::Bool(b)) => f64::from(u8::from(*b)),
        Some(Canon::Int(n)) => n.to_string().parse().ok()?,
        Some(Canon::Float(f)) => *f,
        _ => return None,
    };
    Some(if number.is_finite() { number } else { 3.0 })
}

/// `estimate(t)`.
fn estimate(value: Option<&Canon>) -> Option<f64> {
    let hours = match value {
        None | Some(Canon::Null) => 1.0,
        Some(Canon::Bool(b)) => f64::from(u8::from(*b)),
        Some(Canon::Int(n)) => n.to_string().parse().ok()?,
        Some(Canon::Float(f)) => *f,
        _ => return None,
    };
    Some(
        if hours.is_finite() && hours > 0.0 && hours <= crate::priorities::MAX_HOURS {
            hours
        } else {
            1.0
        },
    )
}

/// The task's links, when `priorities.links` reads each as Rust does.
fn plain_links(value: Option<&Canon>) -> Option<()> {
    for link in list_or_empty(value)? {
        match link {
            Canon::Str(_) => {}
            other => {
                let link = map(other)?;
                for key in ["label", "url"] {
                    if !matches!(get(link, key), None | Some(Canon::Null | Canon::Str(_))) {
                        return None;
                    }
                }
            }
        }
    }
    Some(())
}

/// `priorities.rank(gap_priorities)` over the stored task list. `dims` is
/// `ladder_grade.dims_of` for a task with no competency of its own.
pub fn rank(
    tasks: &[Canon],
    gaps: &[(String, f64)],
    today: NaiveDate,
    entries: &[Value],
    linked: &Map<String, Value>,
    dims: &dyn Fn(&str) -> Option<Vec<String>>,
) -> Option<Vec<Canon>> {
    if !crate::project_priority::patterns_supported(entries) {
        return None;
    }
    let top = gaps.iter().map(|(_, p)| *p).reduce(f64::max).unwrap_or(0.0);
    let top = if top == 0.0 { 1.0 } else { top };
    let mut out = Vec::new();
    for task in tasks {
        let pairs = map(task)?;
        if get(pairs, "status").is_some() && text(pairs, "status") != Some("open") {
            continue;
        }
        let migrated;
        let task = if get(pairs, "link").is_some() {
            migrated = Canon::Map(migrate_rank_link(pairs)?);
            &migrated
        } else {
            task
        };
        let pairs = map(task)?;
        let Some(Canon::Str(id)) = get(pairs, "id") else {
            return None;
        };
        let title = text(pairs, "title")?;
        plain_links(get(pairs, "links"))?;
        let mut urgency = number(get(pairs, "urgency"))?;
        let mut due_days = Canon::Null;
        if truthy(get(pairs, "due")) {
            let Some(Canon::Str(due) | Canon::Date(due)) = get(pairs, "due") else {
                return None;
            };
            let shape = due.len() == 10
                && due.bytes().enumerate().all(|(i, b)| match i {
                    4 | 7 => b == b'-',
                    _ => b.is_ascii_digit(),
                });
            if !shape {
                return None;
            }
            // A day that does not exist reads as no due date.
            if let Some(due) = day(due) {
                let days = (due - today).num_days();
                due_days = Canon::Int(days.into());
                if days <= 2 {
                    urgency += 3.0;
                }
            }
        }
        let (dims, listed) = match get(pairs, "competencies") {
            Some(Canon::List(items)) if !items.is_empty() => (texts(items)?, items.clone()),
            other if !truthy(other) => {
                let found = dims(title)?;
                let listed = found.iter().map(|d| s(d)).collect();
                (found, listed)
            }
            _ => return None,
        };
        let best = dims
            .iter()
            .map(|dim| {
                gaps.iter()
                    .rev()
                    .find(|(id, _)| id == dim)
                    .map_or(0.0, |(_, p)| *p)
            })
            .reduce(f64::max)
            .unwrap_or(0.0);
        let bonus = 3.0 * best / top;
        let impact = number(get(pairs, "impact"))?;
        let size = estimate(get(pairs, "estimate_h"))?.max(0.25);
        let value = careerbrew_setup::value::from_canon(task);
        let project = project_priority::of_task(&value, linked, entries);
        let place = project
            .as_ref()
            .and_then(|entry| entry.get("rank"))
            .and_then(Value::as_u64);
        let project_bonus = place.map_or(0.0, |place| {
            project_priority::bonus(place as usize, entries.len())
        });
        let score = (impact + urgency + bonus + project_bonus) / size.sqrt();
        if !score.is_finite() || !bonus.is_finite() || !urgency.is_finite() {
            return None;
        }
        let score = python_round(score, 2);
        let bonus = python_round(bonus, 2);
        let name = project
            .as_ref()
            .and_then(|entry| entry.get("name"))
            .and_then(Value::as_str)
            .map_or(Canon::Null, s);
        let parts = row(vec![
            ("impact", Canon::Float(impact)),
            ("urgency", Canon::Float(urgency)),
            ("due_days", due_days),
            ("bonus", Canon::Float(bonus)),
            ("size_h", Canon::Float(size)),
            ("ladder_dims", Canon::List(listed)),
            ("project", name),
            (
                "project_rank",
                place.map_or(Canon::Null, |place| Canon::Int(place.into())),
            ),
            ("projects", int(entries.len())),
            ("project_bonus", Canon::Float(project_bonus)),
        ]);
        let mut ranked = pairs.to_vec();
        set(&mut ranked, "score", Canon::Float(score));
        set(&mut ranked, "promo_bonus", Canon::Float(bonus));
        set(&mut ranked, "parts", parts);
        out.push((score, id.clone(), ranked));
    }
    out.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    // `{**t, "project": of.get(t["id"])}`.
    Some(
        out.into_iter()
            .map(|(_, id, mut ranked)| {
                let project = linked
                    .get(&id)
                    .and_then(Value::as_str)
                    .map_or(Canon::Null, s);
                set(&mut ranked, "project", project);
                Canon::Map(ranked)
            })
            .collect(),
    )
}

/// Read the old single task link in the order used by `priorities._migrate`.
fn migrate_rank_link(pairs: &[(Canon, Canon)]) -> Option<Vec<(Canon, Canon)>> {
    let mut task = pairs.to_vec();
    let old = match get(pairs, "link")? {
        Canon::Null => String::new(),
        Canon::Str(old) => old.split_whitespace().collect::<Vec<_>>().join(" "),
        _ => return None,
    };
    task.retain(|(key, _)| key != &s("link"));
    if old.is_empty() {
        return Some(task);
    }
    let links = match get(pairs, "links") {
        None | Some(Canon::Null) => &[][..],
        Some(Canon::List(links)) => links.as_slice(),
        _ => return None,
    };
    let duplicate = links.iter().any(|link| match link {
        Canon::Str(url) => *url == old,
        Canon::Map(fields) => text(fields, "url") == Some(old.as_str()),
        _ => false,
    });
    if !duplicate {
        let first = row(vec![("label", s("")), ("url", s(&crate::chars(&old, 300)))]);
        let kept = std::iter::once(first)
            .chain(links.iter().cloned())
            .collect();
        set(&mut task, "links", Canon::List(kept));
    }
    Some(task)
}

#[cfg(test)]
mod hostname_tests {
    #[test]
    fn a_character_that_hides_a_separator_stops_in_the_user_name_too() {
        assert_eq!(
            super::hostname("https://me@Example.net/x").as_deref(),
            Some("example.net")
        );
        assert_eq!(super::hostname("https://a\u{ff0f}b@example.net/x"), None);
    }
}
