//! Feed facts, raw replies and original/analysis transactions.

use crate::{
    compact, emit, field, now, now_iso, now_utc, read_json, read_jsonl, read_yaml, text, truthy,
    write_json_if_changed, write_jsonl, ComponentProvider, FeedError, Result,
};
use careerbrew_vault::canon::Canon;
use chrono::{DateTime, Datelike, NaiveTime, TimeDelta, Utc};
use regex::Regex;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};

pub const TRIAGES: &[&str] = &["act", "fyi", "noise", "mine"];
pub const ACTORS: &[&str] = &["me", "other", "bot"];
pub const SET_KEYS: &[&str] = &["triage", "personal", "evidence"];
pub const FACT_KEYS: &[&str] = &[
    "id",
    "source",
    "kind",
    "at",
    "title",
    "actor",
    "actor_id",
    "to_me",
    "channel",
    "from",
    "status",
    "importance",
    "url",
    "thread",
    "tags",
    "project",
];
const WHEN_KEYS: &[&str] = &[
    "actor",
    "to_me",
    "team",
    "text",
    "source",
    "kind",
    "channel",
    "from",
    "status",
    "importance",
    "title",
    "origin",
];
const LINKS_MAX: usize = 20;
type IngestOutcome = (usize, usize, usize, Vec<(Value, String)>);

pub fn feed_dir(root: &Path) -> PathBuf {
    root.join("work/feed")
}

pub fn events_path(root: &Path) -> PathBuf {
    feed_dir(root).join("events.jsonl")
}

pub fn originals_path(root: &Path) -> PathBuf {
    feed_dir(root).join("originals.jsonl")
}

pub fn cycle_path(root: &Path) -> PathBuf {
    feed_dir(root).join("feed-cycle.json")
}

pub fn load(root: &Path) -> Result<Vec<Value>> {
    read_jsonl(root, "work/feed/events.jsonl")
}

pub fn originals(root: &Path) -> Result<BTreeMap<String, Value>> {
    let mut out = BTreeMap::new();
    for row in read_jsonl(root, "work/feed/originals.jsonl")? {
        out.insert(text(field(&row, "id")), row);
    }
    Ok(out)
}

fn valid_source(source: &str) -> bool {
    Regex::new(r"^[a-z0-9][a-z0-9._-]{0,39}$")
        .expect("source regex")
        .is_match(source)
}

pub fn source_name(value: &str) -> Result<String> {
    let source = careerbrew_policy::text::lower(careerbrew_policy::text::strip(value));
    if !valid_source(&source) {
        let terms = careerbrew_setup::redaction::terms_from_env().map_err(FeedError::value)?;
        let shown = careerbrew_policy::outputs::cut(&source, 40, &terms);
        return Err(FeedError::feed(format!(
            "source {} must be a short lowercase name such as slack or jira",
            careerbrew_policy::approvals::py_repr(&shown)
        )));
    }
    Ok(source)
}

/// Python's `str(x or "")`: a false value reads as empty.
fn said(value: Option<&Value>) -> String {
    text(value.filter(|value| truthy(Some(value))))
}

fn short(value: &Value, limit: usize) -> String {
    said(Some(value))
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(limit)
        .collect()
}

const ID_MAX: usize = 200;

/// The whole of an event's id, before it is cut to the stored length.
pub fn whole_id(value: &Value) -> String {
    short(value, usize::MAX)
}

/// An id over 200 characters is stored cut. Where another event holds that cut
/// id, the longer event keeps its whole id, so that neither replaces the other.
/// An id of exactly 200 characters is its own cut id, so a longer event that
/// holds it moves back to its whole id.
/// Returns the whole id behind each cut id, for its row to record.
fn part_shared_ids(
    rows: &mut BTreeMap<String, Value>,
    originals: &mut BTreeMap<String, Value>,
    items: &[Value],
    cleaned: &mut [Value],
) -> BTreeMap<String, String> {
    let wholes = items
        .iter()
        .map(|item| whole_id(item.get("id").unwrap_or(&Value::Null)))
        .collect::<Vec<_>>();
    let exact = wholes
        .iter()
        .filter(|whole| whole.chars().count() == ID_MAX)
        .collect::<BTreeSet<_>>();
    let mut owners = BTreeMap::new();
    for (item, whole) in cleaned.iter_mut().zip(&wholes) {
        let cut = text(field(item, "id"));
        if cut.chars().count() < ID_MAX {
            continue;
        }
        // A row saved before this record holds no whole id: the next event
        // with its cut id is taken for the same one, as before.
        let held = rows.get(&cut).and_then(|row| row.get("full_id"));
        let held = held.and_then(Value::as_str).map(str::to_owned);
        if *whole == cut {
            if let Some(longer) = held.filter(|held| *held != cut) {
                for map in [&mut *rows, &mut *originals] {
                    if let Some(mut row) = map.remove(&cut) {
                        row["id"] = json!(longer);
                        if let Some(row) = row.as_object_mut() {
                            row.remove("full_id");
                        }
                        map.insert(longer.clone(), row);
                    }
                }
            }
            owners.insert(cut, whole.clone());
        } else if rows.contains_key(whole)
            || exact.contains(&cut)
            || held.is_some_and(|held| held != *whole)
            || owners.get(&cut).is_some_and(|owner| owner != whole)
        {
            item["id"] = json!(whole);
        } else {
            owners.insert(cut, whole.clone());
        }
    }
    owners
}

pub fn project_label(value: Option<&Value>) -> String {
    let value = match value {
        Some(Value::Object(project)) => project
            .get("title")
            .filter(|title| truthy(Some(title)))
            .or_else(|| project.get("name")),
        value => value,
    };
    match value {
        Some(Value::String(value)) => value
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(120)
            .collect(),
        _ => String::new(),
    }
}

/// Python `int(text)` in base 10: white space, one sign, and decimal digits
/// of any script with single underscores between them. A number too large for
/// `i64` stays at its end. None where Python raises.
fn python_int(text: &str) -> Option<i64> {
    let text = text.trim();
    let (negative, digits) = match text.as_bytes().first() {
        Some(b'-') => (true, &text[1..]),
        Some(b'+') => (false, &text[1..]),
        _ => (false, text),
    };
    let mut ascii = String::new();
    for part in digits.split('_') {
        if part.is_empty() {
            return None;
        }
        for c in part.chars() {
            let digit = careerbrew_policy::text::decimal_value(c)?;
            ascii.push(char::from_digit(digit, 10)?);
        }
    }
    let value = ascii.parse().unwrap_or(i64::MAX);
    Some(if negative { -value } else { value })
}

/// `int(feed_keep_days)`, 30 days by default. None where `int()` raises.
pub fn keep_days(settings: &Value) -> Option<i64> {
    settings.get("feed_keep_days").map_or(Some(30), day_count)
}

/// Python int() for the saved feed settings.
pub(crate) fn day_count(value: &Value) -> Option<i64> {
    Some(match value {
        Value::Bool(flag) => i64::from(*flag),
        Value::String(text) => python_int(text)?,
        Value::Number(number) => match number.as_i64() {
            Some(days) => days,
            // `int()` drops the fraction.
            None => number.as_f64().filter(|n| !n.is_nan())?.trunc() as i64,
        },
        _ => return None,
    })
}

/// The stamp before which `feed.ingest` drops originals. None where Python
/// raises: no whole number, or a date outside the years 1 to 9999.
pub fn keep_cut(settings: &Value) -> Option<String> {
    let days = keep_days(settings)?;
    let cut = now_utc().checked_sub_signed(TimeDelta::try_days(days)?)?;
    (1..=9999)
        .contains(&cut.year())
        .then(|| cut.format("%Y-%m-%dT%H:%M:%SZ").to_string())
}

pub fn utc(value: &Value) -> Result<String> {
    utc_with_terms(value, None)
}

pub(crate) fn utc_with_terms(value: &Value, terms: Option<&[String]>) -> Result<String> {
    let raw = text(Some(value)).trim().replace("Z", "+00:00");
    // A naive time is local.
    let parsed = careerbrew_vault::clock::parse(&raw)
        .ok()
        .and_then(|(naive, offset)| match offset {
            Some(offset) => naive.and_local_timezone(offset).single(),
            None => careerbrew_memory::memory_sync::local_naive(crate::local_zone(), naive)
                .map(|value| value.fixed_offset()),
        })
        .map(|value| value.with_timezone(&Utc));
    if let Some(value) = parsed {
        return Ok(value.format("%Y-%m-%dT%H:%M:%SZ").to_string());
    }
    let loaded;
    let terms = match terms {
        Some(terms) => terms,
        None => {
            loaded = careerbrew_setup::redaction::terms_from_env().map_err(FeedError::value)?;
            &loaded
        }
    };
    Err(FeedError::feed(format!(
        "at {} is not an ISO time such as 2026-10-21T14:03:00Z",
        careerbrew_policy::approvals::py_repr(&careerbrew_policy::outputs::cut(
            &text(Some(value)),
            40,
            terms
        ))
    )))
}

pub fn clean(item: &Value, where_: &str) -> Result<Value> {
    let terms = careerbrew_setup::redaction::terms_from_env().map_err(FeedError::value)?;
    clean_with_terms(item, where_, &terms)
}

pub fn clean_with_terms(item: &Value, where_: &str, terms: &[String]) -> Result<Value> {
    let Some(object) = item.as_object() else {
        return Err(FeedError::feed(format!(
            "{where_}: an event is a JSON object with id, at, title (and source, kind, actor)"
        )));
    };
    let missing = ["id", "at", "title"]
        .iter()
        .filter(|key| short(object.get(**key).unwrap_or(&Value::Null), 200).is_empty())
        .map(|key| (*key).to_owned())
        .collect::<Vec<_>>();
    if !missing.is_empty() {
        return Err(FeedError::feed(format!(
            "{where_}: missing {} (fix: every event needs id, at, and title)",
            missing.join(", ")
        )));
    }
    let source = careerbrew_policy::text::strip(&said(object.get("source"))).to_lowercase();
    let source = if source.is_empty() {
        "plugin".to_owned()
    } else {
        source
    };
    if !valid_source(&source) {
        return Err(FeedError::feed(format!(
            "{where_}: source {} must be a short lowercase name such as slack or pagerduty",
            careerbrew_policy::approvals::py_repr(&careerbrew_policy::outputs::cut(
                &source, 40, terms
            ))
        )));
    }
    let actor = said(object.get("actor"));
    let actor = if actor.is_empty() { "other" } else { &actor };
    if !ACTORS.contains(&actor) {
        return Err(FeedError::feed(format!(
            "{where_}: actor must be one of me, other, bot"
        )));
    }
    let tags = object
        .get("tags")
        .filter(|tags| truthy(Some(tags)))
        .cloned()
        .unwrap_or_else(|| json!([]));
    let Some(tags) = tags.as_array() else {
        return Err(FeedError::feed(format!(
            "{where_}: tags is a list of words"
        )));
    };
    if tags.iter().any(|tag| !tag.is_string()) {
        return Err(FeedError::feed(format!(
            "{where_}: tags is a list of words"
        )));
    }
    let tags = tags
        .iter()
        .map(|tag| {
            tag.as_str()
                .unwrap_or_default()
                .chars()
                .take(40)
                .collect::<String>()
        })
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();
    let at = utc_with_terms(object.get("at").unwrap_or(&Value::Null), Some(terms))?;
    Ok(json!({
        "id": short(object.get("id").unwrap_or(&Value::Null), 200),
        "source": source,
        "kind": short(object.get("kind").filter(|value| truthy(Some(value))).unwrap_or(&json!("event")), 40).to_lowercase(),
        "at": at,
        "title": careerbrew_policy::outputs::cut(&careerbrew_policy::text::split(&said(object.get("title"))).join(" "), 200, terms),
        "actor": actor,
        "actor_id": short(object.get("actor_id").unwrap_or(&Value::Null), 120),
        "to_me": truthy(object.get("to_me")),
        "url": said(object.get("url")).chars().take(500).collect::<String>(),
        "thread": short(object.get("thread").unwrap_or(&Value::Null), 200),
        "tags": tags,
        "personal": truthy(object.get("personal")),
        "text": careerbrew_policy::outputs::cut(&said(object.get("text")),20000,terms),
        "original": object.get("original").cloned().unwrap_or_else(|| json!({})),
        "channel": short(object.get("channel").unwrap_or(&Value::Null), 120),
        "from": short(object.get("from").unwrap_or(&Value::Null), 120),
        "status": short(object.get("status").unwrap_or(&Value::Null), 120),
        "importance": short(object.get("importance").unwrap_or(&Value::Null), 120),
        "project": project_label(object.get("project")),
    }))
}

const RULES_FIX: &str = "(fix: careerbrew data edit work/feed-rules.yaml; `careerbrew work feed rules` shows the shape)";

/// Python `_check_rule`. `order` holds the keys of `when` as the file writes
/// them, so the first bad one is the one Python names.
fn check_rule(raw: &Value, where_: &str, order: &[String]) -> Result<Value> {
    let refuse = |said: String| Err(FeedError::feed(format!("{where_}: {said} {RULES_FIX}")));
    let Some(rule) = raw.as_object() else {
        return refuse(
            "a rule is a mapping with `when` and at least one of triage, personal, evidence".into(),
        );
    };
    // The map is sorted, as Python sorts these names.
    let unknown = rule
        .keys()
        .filter(|key| !["name", "when", "triage", "personal", "evidence"].contains(&key.as_str()))
        .cloned()
        .collect::<Vec<_>>();
    if !unknown.is_empty() {
        return refuse(format!(
            "unknown key(s) {}; a rule has name, when, triage, personal, evidence",
            unknown.join(", ")
        ));
    }
    let when = rule
        .get("when")
        .filter(|when| truthy(Some(when)))
        .cloned()
        .unwrap_or_else(|| json!({}));
    let Some(when_map) = when.as_object() else {
        return refuse("`when` is a mapping such as {source: slack, channel: 'alerts-*'}".into());
    };
    let written = order.iter().filter(|key| when_map.contains_key(*key));
    let others = when_map.keys().filter(|key| !order.contains(key));
    for key in written.chain(others) {
        let value = &when_map[key];
        if !WHEN_KEYS.contains(&key.as_str()) {
            return refuse(format!(
                "unknown key {key} in when; use {}",
                WHEN_KEYS.join(", ")
            ));
        }
        let word = |value: &Value| value.as_str().is_some_and(|word| !word.is_empty());
        if matches!(key.as_str(), "to_me" | "team") {
            if !value.is_boolean() {
                return refuse(format!("{key} is true or false"));
            }
        } else if !(word(value)
            || value
                .as_array()
                .is_some_and(|list| !list.is_empty() && list.iter().all(word)))
        {
            return refuse(format!("{key} is a word or glob, or a list of them"));
        }
    }
    if !SET_KEYS.iter().any(|key| rule.contains_key(*key)) {
        return refuse("set at least one of triage, personal, evidence".into());
    }
    if rule
        .get("triage")
        .is_some_and(|triage| !triage.as_str().is_some_and(|t| TRIAGES.contains(&t)))
    {
        return refuse(format!("triage is one of {}", TRIAGES.join(", ")));
    }
    for key in ["personal", "evidence"] {
        if rule.get(key).is_some_and(|value| !value.is_boolean()) {
            return refuse(format!("{key} is true or false"));
        }
    }
    let mut checked = raw.clone();
    checked["when"] = when;
    Ok(checked)
}

/// The entry `key` of a stored mapping.
fn entry<'a>(data: &'a Canon, key: &str) -> Option<&'a Canon> {
    let Canon::Map(pairs) = data else { return None };
    pairs
        .iter()
        .find(|(name, _)| matches!(name, Canon::Str(name) if name == key))
        .map(|(_, value)| value)
}

/// `work/feed-rules.yaml` as PyYAML reads it, merge keys too. A form that
/// reader refuses goes to the store reader.
fn saved_rules(root: &Path) -> Result<Canon> {
    let context = crate::context()?;
    let store = context.store();
    let path = root.join("work/feed-rules.yaml");
    if let Ok(Some(bytes)) = store.read_bytes(&path, false) {
        if let Some(value) = std::str::from_utf8(&bytes)
            .ok()
            .and_then(|text| careerbrew_vault::pyyaml_read::read(text).ok())
        {
            return Ok(value);
        }
    }
    Ok(store.read_yaml(&path, Canon::Map(Vec::new()), true)?)
}

/// The owner's rules (checked, in file order), then the built-in rules.
pub fn rules(root: &Path) -> Result<Vec<Value>> {
    let data = saved_rules(root)?;
    let plain = careerbrew_setup::value::from_canon(&data);
    let listed = || {
        FeedError::feed(
            "work/feed-rules.yaml: put the rules in a list under `rules:` (fix: careerbrew data edit work/feed-rules.yaml)",
        )
    };
    // Python's `read_yaml(...) or {}`.
    let own = if !truthy(Some(&plain)) {
        Vec::new()
    } else {
        match plain.as_object().ok_or_else(listed)?.get("rules") {
            None => Vec::new(),
            Some(Value::Array(own)) => own.clone(),
            Some(_) => return Err(listed()),
        }
    };
    let order = match entry(&data, "rules") {
        Some(Canon::List(rows)) => rows
            .iter()
            .map(|row| match entry(row, "when") {
                Some(Canon::Map(pairs)) => pairs
                    .iter()
                    .map(|(key, _)| text(Some(&careerbrew_setup::value::from_canon(key))))
                    .collect(),
                _ => Vec::new(),
            })
            .collect(),
        _ => Vec::new(),
    };
    checked_rules(&own, &order)
}

pub fn rules_from(own: &[Value]) -> Result<Vec<Value>> {
    checked_rules(own, &[])
}

fn checked_rules(own: &[Value], order: &[Vec<String>]) -> Result<Vec<Value>> {
    let mut out = Vec::new();
    for (index, raw) in own.iter().enumerate() {
        let order = order.get(index).map_or(&[][..], Vec::as_slice);
        let mut rule = check_rule(
            raw,
            &format!("work/feed-rules.yaml rule {}", index + 1),
            order,
        )?;
        let name = said(field(&rule, "name"));
        rule["name"] = json!(if name.is_empty() {
            format!("rule-{}", index + 1)
        } else {
            name
        });
        rule["builtin"] = json!(false);
        out.push(rule);
    }
    out.extend([
        json!({"name": "own-action", "when": {"actor": "me"}, "triage": "mine", "builtin": true}),
        json!({"name": "page-handled", "when": {"source": "pagerduty", "actor": "me", "status": ["acknowledged", "resolved"]}, "evidence": true, "builtin": true}),
        json!({"name": "bot", "when": {"actor": "bot"}, "triage": "noise", "builtin": true}),
        json!({"name": "page-for-me", "when": {"source": "pagerduty", "to_me": true, "status": ["triggered", "acknowledged"]}, "triage": "act", "builtin": true}),
        json!({"name": "important-mail", "when": {"kind": "mail", "importance": "high"}, "triage": "act", "builtin": true}),
        json!({"name": "flagged-mail", "when": {"kind": "mail", "status": "flagged"}, "triage": "act", "builtin": true}),
        json!({"name": "asked-me", "when": {"kind": ["dm", "mention"], "to_me": true}, "triage": "act", "builtin": true}),
        json!({"name": "review-for-me", "when": {"kind": ["review", "review-request", "review_request"], "to_me": true}, "triage": "act", "builtin": true}),
        json!({"name": "default", "when": {}, "triage": "fyi", "personal": false, "evidence": false, "builtin": true}),
    ]);
    Ok(out)
}

/// `signals.RULE_AFTER`.
const RULE_AFTER: usize = 3;

/// A feed rule the owner's marks suggest.
pub struct RuleProposal {
    pub kind: &'static str,
    pub source: String,
    /// `channel` or `from`.
    pub field: &'static str,
    pub value: String,
    pub count: usize,
}

/// `signals.feed_rule_proposals`: `RULE_AFTER` not-ask marks (or dismissed
/// ask notices) or personal marks from one channel or sender, less the places
/// a rule of the owner covers.
pub fn rule_proposals(rows: &[Value], notices: &[Value], rules: &[Value]) -> Vec<RuleProposal> {
    let word = |row: &Value, name: &str| text(field(row, name));
    // Python's `str(x or "")`: a false value reads as empty.
    let said = |row: &Value, name: &str| {
        let value = field(row, name);
        if truthy(value) {
            text(value)
        } else {
            String::new()
        }
    };
    let group = |row: &Value| {
        let channel = said(row, "channel");
        let (name, value) = if channel.is_empty() {
            ("from", said(row, "from"))
        } else {
            ("channel", channel)
        };
        (said(row, "source"), name, value)
    };
    let not_marked = |row: &&Value| word(row, "ask_mark") != "not-ask";
    let by_id = rows
        .iter()
        .map(|row| (word(row, "id"), row))
        .collect::<BTreeMap<_, _>>();
    let mut not_ask = BTreeMap::new();
    let mut personal = BTreeMap::new();
    for row in rows {
        let place = group(row);
        if place.2.is_empty() {
            continue;
        }
        if !not_marked(&row) {
            *not_ask.entry(place.clone()).or_insert(0) += 1;
        }
        if field(row, "marked") == Some(&Value::Bool(true)) {
            *personal.entry(place).or_insert(0) += 1;
        }
    }
    for notice in notices {
        if word(notice, "status") != "dismissed" || !word(notice, "key").starts_with("feed:") {
            continue;
        }
        let refs = match field(notice, "refs").and_then(Value::as_array) {
            Some(refs) if !refs.is_empty() => refs.iter().collect(),
            _ => field(notice, "ref").into_iter().collect::<Vec<_>>(),
        };
        // An event already marked not-ask counted above.
        let event = refs
            .into_iter()
            .filter_map(|id| by_id.get(&text(Some(id))).copied())
            .find(not_marked);
        if let Some(place) = event.map(group).filter(|place| !place.2.is_empty()) {
            *not_ask.entry(place).or_insert(0) += 1;
        }
    }
    let covers = |want: &Value, have: &str, fold: bool| {
        let patterns = match want.as_array() {
            Some(list) => list.iter().collect(),
            None => vec![want],
        };
        patterns.into_iter().any(|pattern| {
            let pattern = text(Some(pattern));
            let pattern = if fold {
                pattern.to_lowercase()
            } else {
                pattern
            };
            glob_matches(have, &pattern)
        })
    };
    let mut out = Vec::new();
    for (kind, counts) in [("not-ask", not_ask), ("personal", personal)] {
        for ((source, name, value), count) in counts {
            let lower = value.to_lowercase();
            let covered = rules.iter().any(|rule| {
                let sets = if kind == "not-ask" {
                    word(rule, "triage") == "fyi"
                } else {
                    field(rule, "personal") == Some(&Value::Bool(true))
                };
                let when = field(rule, "when").unwrap_or(&Value::Null);
                sets && field(when, name).is_some_and(|want| covers(want, &lower, true))
                    && field(when, "source").is_none_or(|want| covers(want, &source, false))
            });
            if count >= RULE_AFTER && !covered {
                out.push(RuleProposal {
                    kind,
                    source,
                    field: name,
                    value,
                    count,
                });
            }
        }
    }
    out
}

fn glob_matches(value: &str, pattern: &str) -> bool {
    // fnmatchcase treats a run of stars as one wildcard. The glob
    // crate reserves two stars for a recursive path component.
    let mut previous_star = false;
    let pattern = pattern
        .chars()
        .filter(|&ch| {
            let repeat = previous_star && ch == '*';
            previous_star = ch == '*';
            !repeat
        })
        .collect::<String>();
    // fnmatchcase keeps an unmatched opening bracket as text. Escape
    // only the tail so earlier character classes keep their meaning.
    let (prefix, tail) = pattern.split_at(pattern.rfind(']').map_or(0, |i| i + 1));
    let escaped;
    let pattern = if tail.contains('[') {
        escaped = format!("{prefix}{}", tail.replace('[', "[[]"));
        &escaped
    } else {
        &pattern
    };
    glob::Pattern::new(pattern)
        .map(|pattern| pattern.matches(value))
        .unwrap_or(false)
}

fn matches(when: &Value, facts: &Value) -> bool {
    let Some(when) = when.as_object() else {
        return false;
    };
    for (key, want) in when {
        let have = field(facts, key).unwrap_or(&Value::Null);
        if let Some(want) = want.as_bool() {
            if truthy(Some(have)) != want {
                return false;
            }
            continue;
        }
        let patterns = if let Some(want) = want.as_str() {
            vec![want.to_owned()]
        } else {
            want.as_array()
                .map(|items| items.iter().map(|item| text(Some(item))).collect())
                .unwrap_or_default()
        };
        let value = text(Some(have)).to_lowercase();
        let matched = if key == "text" {
            patterns
                .iter()
                .any(|pattern| value.contains(&pattern.to_lowercase()))
        } else {
            patterns
                .iter()
                .any(|pattern| glob_matches(&value, &pattern.to_lowercase()))
        };
        if !matched {
            return false;
        }
    }
    true
}

pub fn links(value: &str) -> Vec<String> {
    let slack = Regex::new(r"(?i)<(https?://[^|>\s]+)(?:\|[^>]*)?>").expect("Slack link regex");
    let bare = Regex::new(r#"(?i)https?://[^\s<>|\"'`,*]+"#).expect("bare link regex");
    let mut found = slack
        .captures_iter(value)
        .filter_map(|capture| capture.get(1).map(|item| item.as_str().to_owned()))
        .collect::<Vec<_>>();
    let remainder = slack.replace_all(value, " ");
    found.extend(
        bare.find_iter(&remainder)
            .filter(|item| {
                remainder[..item.start()]
                    .chars()
                    .next_back()
                    .is_none_or(|previous| {
                        !matches!(previous, '<' | '|')
                            && !(previous.is_alphanumeric() || previous == '_')
                    })
            })
            .map(|item| item.as_str().to_owned()),
    );
    let mut out = Vec::new();
    for mut url in found {
        url = url
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&amp;", "&");
        url = url
            .trim_end_matches(['.', ',', ';', ':', '!', '?', ']', '}'])
            .to_owned();
        while url.ends_with(')') && url.matches(')').count() > url.matches('(').count() {
            url.pop();
            url = url
                .trim_end_matches(['.', ',', ';', ':', '!', '?'])
                .to_owned();
        }
        url = url.chars().take(500).collect();
        if !out.contains(&url) {
            out.push(url);
        }
    }
    out.truncate(LINKS_MAX);
    out
}

pub fn signal(item: &Value) -> String {
    if text(field(item, "actor")) != "me"
        || text(field(item, "channel")).is_empty()
        || matches!(
            text(field(item, "kind")).as_str(),
            "dm" | "mail" | "meeting" | "meeting-notes"
        )
    {
        return String::new();
    }
    let pinned = field(item, "original")
        .and_then(|original| field(original, "pinned_to"))
        .is_some_and(|value| truthy(Some(value)));
    let launch = Regex::new(r"(?i)\b(?:launch(?:ed|ing)|announc(?:ing|ed|ement)|(?:now|is|went|are) live|rolled out|released)\b")
        .expect("launch regex")
        .is_match(&text(field(item, "text")));
    if pinned || launch {
        "launch".into()
    } else if !text(field(item, "thread")).is_empty() && field(item, "thread") != field(item, "id")
    {
        "check-in".into()
    } else {
        String::new()
    }
}

pub fn analyze(
    item: &Value,
    rules: &[Value],
    origin: &str,
    mark: Option<bool>,
    team_rows: &[Value],
) -> Value {
    let mut facts = Map::new();
    for key in FACT_KEYS {
        facts.insert(
            (*key).into(),
            field(item, key).cloned().unwrap_or(Value::Null),
        );
    }
    let original_text = text(field(item, "text"));
    let match_text = if text(field(item, "actor")) == "bot" {
        ""
    } else {
        &original_text
    };
    let mates = careerbrew_projects::team::matches(
        team_rows,
        &text(field(item, "actor_id")),
        &text(field(item, "from")),
        match_text,
    );
    let mut decided = BTreeMap::<String, Value>::new();
    let mut by = BTreeMap::<String, String>::new();
    let mut named_team = BTreeMap::<String, bool>::new();
    for rule in rules {
        let when = field(rule, "when").cloned().unwrap_or_else(|| json!({}));
        let mut inputs = facts.clone();
        inputs.insert("origin".into(), json!(origin));
        inputs.insert("text".into(), json!(original_text));
        inputs.insert("team".into(), json!(mates));
        if matches(&when, &Value::Object(inputs)) {
            for key in SET_KEYS {
                if let Some(value) = field(rule, key) {
                    if !decided.contains_key(*key) {
                        decided.insert((*key).into(), value.clone());
                        by.insert((*key).into(), text(field(rule, "name")));
                        named_team.insert((*key).into(), field(&when, "team").is_some());
                    }
                }
            }
        }
    }
    if !mates.is_empty()
        && decided.get("triage") == Some(&json!("noise"))
        && !named_team.get("triage").copied().unwrap_or(false)
    {
        decided.insert("triage".into(), json!("fyi"));
        by.insert("triage".into(), "teammate".into());
    }
    let (personal, personal_by) = if let Some(mark) = mark {
        (mark, "owner".to_owned())
    } else if truthy(field(item, "personal")) {
        (true, "source".to_owned())
    } else {
        (
            truthy(decided.get("personal")),
            if truthy(decided.get("personal")) {
                format!("rule:{}", by.get("personal").cloned().unwrap_or_default())
            } else {
                String::new()
            },
        )
    };
    let mut row = facts;
    row.insert("origin".into(), json!(origin));
    row.insert(
        "triage".into(),
        decided.get("triage").cloned().unwrap_or(Value::Null),
    );
    row.insert(
        "rule".into(),
        json!(by.get("triage").cloned().unwrap_or_default()),
    );
    row.insert("personal".into(), json!(personal));
    row.insert("personal_by".into(), json!(personal_by));
    row.insert("team".into(), json!(mates));
    row.insert("links".into(), json!(links(&original_text)));
    row.insert("signal".into(), json!(signal(item)));
    let evidence_rule = if truthy(decided.get("evidence")) {
        by.get("evidence").cloned().unwrap_or_default()
    } else {
        String::new()
    };
    row.insert("evidence_rule".into(), json!(evidence_rule));
    row.insert(
        "evidence".into(),
        json!(
            !text(row.get("evidence_rule")).is_empty()
                && row.get("triage") == Some(&json!("mine"))
                && !personal
        ),
    );
    if let Some(mark) = mark {
        row.insert("marked".into(), json!(mark));
    }
    Value::Object(row)
}

fn keep_old(row: &mut Value, old: Option<&Value>) {
    if let Some(old) = old {
        if let Some(whole) = old.get("full_id") {
            row["full_id"] = whole.clone();
        }
        if let Some(research) = old.get("research").and_then(Value::as_array) {
            let links = row
                .get("links")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let kept = research
                .iter()
                .filter(|entry| links.contains(field(entry, "url").unwrap_or(&Value::Null)))
                .cloned()
                .collect::<Vec<_>>();
            if !kept.is_empty() {
                row["research"] = json!(kept);
            }
        }
        if let Some(review) = old.get("agent_analysis") {
            row["agent_analysis"] = review.clone();
        }
        if old
            .get("ask_mark")
            .is_some_and(|value| !text(Some(value)).is_empty())
        {
            row["ask_mark"] = old["ask_mark"].clone();
            if old
                .get("ask_marked_at")
                .is_some_and(|value| !text(Some(value)).is_empty())
            {
                row["ask_marked_at"] = old["ask_marked_at"].clone();
            }
        }
    }
}

/// The caller holds the feed lock. The top level remains the unnamed batch
/// so old records and callers need no migration. Named batches live until
/// completion or 24 hours after the last store or failure for that ID.
fn edit_batch<T>(root: &Path, edit: impl FnOnce(&mut Value) -> Result<T>) -> Result<T> {
    const FILE: &str = "work/feed/feed-cycle.json";
    let damaged = || {
        FeedError::feed(format!(
        "Invalid feed cycle record. Run `careerbrew data edit {FILE}`. Restore the record and its cycles as JSON objects. Each named batch needs an updated timestamp with a time zone."
    ))
    };
    let id = match std::env::var("CAREERBREW_FEED_CYCLE_ID") {
        Ok(id) => id,
        Err(std::env::VarError::NotPresent) => String::new(),
        Err(_) => return Err(FeedError::feed("feed cycle ID must be UTF-8")),
    };
    let mut record = read_json(root, FILE, json!({}))?;
    let fields = record.as_object_mut().ok_or_else(damaged)?;
    let saved = match fields.remove("cycles") {
        None => Map::new(),
        Some(Value::Object(map)) => map,
        _ => return Err(damaged()),
    };
    let had_record = !fields.is_empty() || !saved.is_empty();
    let cutoff = now_utc() - TimeDelta::days(1);
    let mut named = Map::new();
    for (key, batch) in saved {
        // Only a valid timestamp can establish that a batch expired.
        let updated = batch["updated"]
            .as_str()
            .and_then(careerbrew_vault::clock::aware_at)
            .ok_or_else(damaged)?;
        if updated > cutoff {
            named.insert(key, batch);
        }
    }
    let result = if id.is_empty() {
        let result = edit(&mut record)?;
        if record.is_null() && !had_record {
            return Ok(result);
        }
        if record.is_null() {
            record = json!({"stored":[]});
        }
        result
    } else {
        let mut batch = named.remove(&id).unwrap_or_else(|| json!({}));
        batch.as_object_mut().ok_or_else(damaged)?.remove("updated");
        let result = edit(&mut batch)?;
        if !batch.is_null() {
            batch["updated"] = json!(crate::now_utc_iso());
            named.insert(id, batch);
        }
        result
    };
    if !named.is_empty() {
        record["cycles"] = Value::Object(named);
    }
    if had_record || !record.as_object().is_some_and(Map::is_empty) {
        write_json_if_changed(root, FILE, &record)?;
    }
    Ok(result)
}

fn note_stored(
    root: &Path,
    sources: &BTreeSet<String>,
    ids: &[String],
    components: &dyn ComponentProvider,
) -> Result<()> {
    let declaration = components.declaration(root)?;
    edit_batch(root, |batch| {
        if text(field(batch, "identity")) != declaration.identity {
            *batch = json!({});
        }
        let mut have = field(batch, "stored")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|value| text(Some(value)))
            .collect::<BTreeSet<_>>();
        have.extend(sources.iter().cloned());
        let mut acquired = field(batch, "acquired")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        for source in sources {
            acquired.insert(source.clone(), json!(crate::now_utc_iso()));
        }
        let mut known_ids = field(batch, "ids")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|value| text(Some(value)))
            .collect::<BTreeSet<_>>();
        known_ids.extend(ids.iter().cloned());
        let failed = field(batch, "failed_sources")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|value| text(Some(value)))
            .filter(|source| !sources.contains(source))
            .collect::<BTreeSet<_>>();
        batch["identity"] = json!(declaration.identity);
        batch["stored"] = json!(have.into_iter().collect::<Vec<_>>());
        batch["acquired"] = Value::Object(acquired);
        batch["ids"] = json!(known_ids.into_iter().collect::<Vec<_>>());
        batch["failed_sources"] = json!(failed.into_iter().collect::<Vec<_>>());
        Ok(())
    })
}

fn save(
    root: &Path,
    rows: &BTreeMap<String, Value>,
    originals: &BTreeMap<String, Value>,
) -> Result<()> {
    let mut rows = rows.values().cloned().collect::<Vec<_>>();
    rows.sort_by_key(|row| (text(field(row, "at")), text(field(row, "id"))));
    write_jsonl(root, "work/feed/events.jsonl", &rows)?;
    let mut originals = originals.values().cloned().collect::<Vec<_>>();
    originals.sort_by_key(|row| (text(field(row, "at")), text(field(row, "id"))));
    write_jsonl(root, "work/feed/originals.jsonl", &originals)
}

/// The owner's rows take precedence over installed plugin roster rows.
pub fn roster(root: &Path) -> Result<Vec<Value>> {
    let mut rows = careerbrew_projects::team::load(root)?;
    let mut names = rows
        .iter()
        .map(|row| text(field(row, "name")).to_lowercase())
        .collect::<BTreeSet<_>>();
    let context = crate::context()?;
    for plugin in careerbrew_setup::plugins::installed()? {
        let Some(relative) = field(&plugin.manifest, "live")
            .and_then(|live| field(live, "team"))
            .and_then(Value::as_str)
        else {
            continue;
        };
        let roster =
            context
                .store()
                .read_yaml(&plugin.root.join(relative), Canon::Map(Vec::new()), false);
        let data = match roster {
            Ok(roster) => careerbrew_setup::value::from_canon(&roster),
            Err(_) => {
                emit(
                    root,
                    "work.team",
                    vec![
                        ("status", Canon::Str("error".into())),
                        ("action", Canon::Str("plugin-roster".into())),
                        ("count", Canon::Int(rows.len().into())),
                    ],
                )?;
                continue;
            }
        };
        for row in field(&data, "team")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let name = text(field(row, "name"));
            if !name.is_empty() && names.insert(name.to_lowercase()) {
                rows.push(json!({
                    "name": name,
                    "chat": text(field(row, "chat")),
                    "email": text(field(row, "email")),
                    "login": text(field(row, "login")),
                }));
            }
        }
    }
    Ok(rows)
}

pub fn ingest(
    root: &Path,
    items: &[Value],
    origin: &str,
    source_kind: &str,
    sources: &[String],
    components: &dyn ComponentProvider,
) -> Result<Value> {
    let terms = careerbrew_setup::redaction::terms_for_print(root).map_err(FeedError::value)?;
    ingest_with_terms(
        root,
        items,
        origin,
        source_kind,
        sources,
        components,
        &terms,
    )
}

/// Reuse the terms already loaded for a transcript or live cycle.
pub fn ingest_with_terms(
    root: &Path,
    items: &[Value],
    origin: &str,
    source_kind: &str,
    sources: &[String],
    components: &dyn ComponentProvider,
    terms: &[String],
) -> Result<Value> {
    let rule_list = rules(root)?;
    let team_rows = roster(root)?;
    let mut cleaned = items
        .iter()
        .enumerate()
        .map(|(index, item)| clean_with_terms(item, &format!("event {}", index + 1), terms))
        .collect::<Result<Vec<_>>>()?;
    let mut stored_now = cleaned
        .iter()
        .map(|item| text(field(item, "source")))
        .collect::<BTreeSet<_>>();
    for source in sources {
        stored_now.insert(source_name(source)?);
    }
    let (new, updated, pruned, fresh) = careerbrew_vault::lock::with_exact_lock(
        &feed_dir(root).join(".lock"),
        || -> Result<IngestOutcome> {
            let mut rows = load(root)?
                .into_iter()
                .map(|row| (text(field(&row, "id")), row))
                .collect::<BTreeMap<_, _>>();
            let mut originals = originals(root)?;
            let cut_ids = part_shared_ids(&mut rows, &mut originals, items, &mut cleaned);
            if !stored_now.is_empty() {
                let ids = cleaned
                    .iter()
                    .map(|item| text(field(item, "id")))
                    .collect::<Vec<_>>();
                note_stored(root, &stored_now, &ids, components)?;
            }
            let mut new = 0usize;
            let mut updated = 0usize;
            let mut fresh = Vec::new();
            for item in &cleaned {
                let id = text(field(item, "id"));
                let old = rows.get(&id).cloned();
                let mark = old
                    .as_ref()
                    .and_then(|row| row.get("marked"))
                    .and_then(Value::as_bool);
                let mut row = analyze(item, &rule_list, origin, mark, &team_rows);
                keep_old(&mut row, old.as_ref());
                if let Some(whole) = cut_ids.get(&id) {
                    row["full_id"] = json!(whole);
                }
                let original = json!({"id": id, "origin": origin, "at": text(field(item, "at")), "text": text(field(item, "text")), "original": field(item, "original").cloned().unwrap_or_else(|| json!({}))});
                if old.as_ref() == Some(&row) && originals.get(&id) == Some(&original) {
                    continue;
                }
                if old.is_none() {
                    fresh.push((row.clone(), text(field(item, "text"))));
                    new += 1;
                } else {
                    updated += 1;
                }
                rows.insert(id.clone(), row);
                originals.insert(id, original);
            }
            let settings = read_yaml(root, "settings.yaml", json!({}))?;
            let cut = keep_cut(&settings)
                .ok_or_else(|| FeedError::value("feed_keep_days is not a whole number of days"))?;
            let old = originals
                .keys()
                .filter(|id| {
                    originals
                        .get(*id)
                        .is_some_and(|row| text(field(row, "at")) < cut)
                })
                .cloned()
                .collect::<Vec<_>>();
            for id in &old {
                originals.remove(id);
            }
            let pruned = old.len();
            if new > 0 || updated > 0 || pruned > 0 {
                save(root, &rows, &originals)?;
            }
            Ok((new, updated, pruned, fresh))
        },
    )??;
    emit(
        root,
        "work.feed.ingest",
        vec![
            ("status", Canon::Str("ok".into())),
            ("source_kind", Canon::Str(source_kind.into())),
            ("new", Canon::Int(new.into())),
            ("updated", Canon::Int(updated.into())),
            ("pruned", Canon::Int(pruned.into())),
        ],
    )?;
    components.track_fresh(&fresh)?;
    Ok(json!({"new": new, "updated": updated, "pruned": pruned}))
}

fn nonempty(value: &Value) -> bool {
    !value.is_null()
        && !matches!(value, Value::String(value) if value.is_empty())
        && !matches!(value, Value::Array(value) if value.is_empty())
        && !matches!(value, Value::Object(value) if value.is_empty())
}

fn first_field(object: &Value, keys: &[&str]) -> Value {
    let fields = field(object, "fields").and_then(Value::as_object);
    for key in keys {
        for value in [object.get(*key), fields.and_then(|fields| fields.get(*key))]
            .into_iter()
            .flatten()
        {
            if nonempty(value) {
                return value.clone();
            }
        }
    }
    Value::Null
}

fn name(value: &Value) -> String {
    match value {
        Value::Object(_) => {
            let inner = field(value, "emailAddress")
                .filter(|value| value.is_object())
                .unwrap_or(value);
            ["name", "address", "email"]
                .iter()
                .map(|key| text(field(inner, key)))
                .find(|value| !value.is_empty())
                .unwrap_or_default()
                .trim()
                .to_owned()
        }
        Value::String(value) => value.trim().to_owned(),
        _ => String::new(),
    }
}

fn epoch_or_value(value: &Value) -> Value {
    let seconds = match value {
        Value::Number(value) => value.as_f64(),
        Value::String(value) => value.parse::<f64>().ok(),
        _ => None,
    };
    match seconds
        .filter(|seconds| seconds.is_finite())
        .and_then(|seconds| DateTime::from_timestamp(seconds as i64, 0))
    {
        Some(value) => json!(value.format("%Y-%m-%dT%H:%M:%SZ").to_string()),
        None => value.clone(),
    }
}

fn ticket(object: &Value, source: &str) -> Value {
    let key = first_field(object, &["key", "id"]);
    let updated = first_field(object, &["updated", "updated_at", "updatedAt"]);
    let status = name(&first_field(object, &["status"]));
    let summary = first_field(object, &["summary", "title"]);
    let description = first_field(object, &["description", "text"]);
    let key_text = text(Some(&key));
    let updated_text = text(Some(&updated));
    let id = if !key_text.is_empty() && !updated_text.is_empty() {
        format!(
            "{source}:{}",
            [key_text.clone(), updated_text, status.clone()]
                .into_iter()
                .filter(|value| !value.is_empty())
                .collect::<Vec<_>>()
                .join(":")
        )
    } else {
        String::new()
    };
    json!({
        "id": id, "source": source, "kind": "ticket", "at": updated,
        "title": if !key_text.is_empty() && !text(Some(&summary)).is_empty() { format!("{key_text} {}", text(Some(&summary))) } else { text(Some(&summary)) },
        "status": status, "url": first_field(object, &["url", "browse_url", "link"]),
        "thread": if key_text.is_empty() { String::new() } else { format!("{source}:{key_text}") },
        "project": first_field(object, &["project"]), "to_me": truthy(field(object, "to_me")),
        "text": if description.is_string() { description } else { Value::Null }, "original": object,
    })
}

fn message(object: &Value, source: &str) -> Value {
    let ident = first_field(
        object,
        &[
            "id",
            "messageId",
            "message_id",
            "internetMessageId",
            "key",
            "uuid",
            "ts",
        ],
    );
    let body = field(object, "body");
    let body_text = match body {
        Some(Value::Object(body)) => body.get("content").cloned().unwrap_or(Value::Null),
        Some(value) => value.clone(),
        None => Value::Null,
    };
    let candidates = [
        field(object, "text").cloned().unwrap_or(Value::Null),
        body_text,
        field(object, "bodyPreview").cloned().unwrap_or(Value::Null),
        field(object, "snippet").cloned().unwrap_or(Value::Null),
    ];
    let body_text = candidates
        .iter()
        .find(|value| matches!(value, Value::String(value) if !value.trim().is_empty()))
        .cloned()
        .unwrap_or_else(|| json!(""));
    let mut title = first_field(object, &["title", "subject", "summary"]);
    if !nonempty(&title) {
        title = if text(Some(&body_text)).trim().is_empty() {
            json!("(no subject)")
        } else {
            json!(text(Some(&body_text))
                .trim()
                .lines()
                .next()
                .unwrap_or_default())
        };
    }
    let flag = field(object, "flag").cloned().unwrap_or_else(|| json!({}));
    let status = if text(field(&flag, "flagStatus")) == "flagged"
        || field(object, "flagged") == Some(&Value::Bool(true))
    {
        "flagged".to_owned()
    } else {
        name(field(object, "status").unwrap_or(&Value::Null))
    };
    let mut item = Map::new();
    for key in [
        "kind",
        "actor",
        "actor_id",
        "to_me",
        "channel",
        "importance",
        "personal",
        "tags",
        "project",
    ] {
        if let Some(value) = object.get(key) {
            item.insert(key.into(), value.clone());
        }
    }
    if !text(item.get("actor")).is_empty() && !ACTORS.contains(&text(item.get("actor")).as_str()) {
        item.remove("actor");
    }
    item.insert(
        "id".into(),
        json!(if nonempty(&ident) {
            format!("{source}:{}", text(Some(&ident)))
        } else {
            String::new()
        }),
    );
    item.insert("source".into(), json!(source));
    if text(item.get("kind")).is_empty() {
        item.insert("kind".into(), json!("mail"));
    }
    item.insert(
        "at".into(),
        epoch_or_value(&first_field(
            object,
            &[
                "at",
                "receivedDateTime",
                "received",
                "sentDateTime",
                "date",
                "timestamp",
                "created_at",
                "createdAt",
                "created",
                "time",
                "ts",
            ],
        )),
    );
    item.insert(
        "title".into(),
        json!(text(Some(&title)).lines().next().unwrap_or_default()),
    );
    item.insert(
        "url".into(),
        first_field(object, &["url", "webLink", "link", "permalink"]),
    );
    item.insert(
        "thread".into(),
        first_field(object, &["thread", "conversationId", "threadId"]),
    );
    item.insert("status".into(), json!(status));
    item.insert("text".into(), json!(body_text));
    item.insert("original".into(), object.clone());
    item.insert(
        "from".into(),
        json!(name(field(object, "from").unwrap_or(&Value::Null))),
    );
    Value::Object(item)
}

fn meeting(object: &Value, source: &str) -> Value {
    let start = field(object, "start").cloned().unwrap_or(Value::Null);
    let at = if start.is_object() {
        first_field(&start, &["dateTime", "date"])
    } else {
        start
    };
    let ident = first_field(object, &["id", "eventId", "iCalUID"]);
    let id = if nonempty(&ident) && nonempty(&at) {
        format!("{source}:{}:{}", text(Some(&ident)), text(Some(&at)))
    } else {
        String::new()
    };
    let title = first_field(object, &["summary", "title", "subject"]);
    json!({
        "id": id, "source": source, "kind": "meeting", "at": at,
        "title": if nonempty(&title) { text(Some(&title)).lines().next().unwrap_or_default().to_owned() } else { "(no title)".into() },
        "url": first_field(object, &["htmlLink", "url", "webLink"]),
        "text": field(object, "description").filter(|value| value.is_string()).cloned().unwrap_or_else(|| json!("")),
        "original": object,
    })
}

/// Convert a raw ticket, mail or calendar reply without exposing its payload.
pub fn raw_events(data: &Value, source: &str) -> Result<Option<(Vec<Value>, usize, String)>> {
    if !data.is_object()
        || ["id", "at", "title"]
            .iter()
            .all(|key| truthy(data.get(*key)))
    {
        return Ok(None);
    }
    for (key, default) in [
        ("tickets", "jira"),
        ("messages", "mail"),
        ("events", "calendar"),
    ] {
        let Some(items) = data.get(key).and_then(Value::as_array) else {
            continue;
        };
        if key == "events"
            && !items.is_empty()
            && !items
                .iter()
                .any(|item| item.is_object() && item.get("start").is_some())
        {
            continue;
        }
        let source = source_name(if source.is_empty() { default } else { source })?;
        let mut out = Vec::new();
        let mut skipped = 0usize;
        for object in items {
            let event = if !object.is_object() {
                Value::Null
            } else {
                match key {
                    "tickets" => ticket(object, &source),
                    "events" => meeting(object, &source),
                    _ => message(object, &source),
                }
            };
            // Validation discards the cleaned copy. Ingest cuts the original with terms.
            let valid = !text(field(&event, "id")).is_empty()
                && clean_with_terms(&event, "event", &[]).is_ok();
            if valid {
                out.push(event);
            } else {
                skipped += 1;
            }
        }
        return Ok(Some((out, skipped, source)));
    }
    Ok(None)
}

pub fn note_failure(root: &Path, source: &str) -> Result<()> {
    if !valid_source(source) {
        return Ok(());
    }
    careerbrew_vault::lock::with_exact_lock(&feed_dir(root).join(".lock"), || -> Result<()> {
        edit_batch(root, |batch| {
            let mut failed = field(batch, "failed_sources")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .map(|value| text(Some(value)))
                .collect::<BTreeSet<_>>();
            failed.insert(source.to_owned());
            batch["failed_sources"] = json!(failed.into_iter().collect::<Vec<_>>());
            Ok(())
        })
    })?
}

pub fn add_lines(
    root: &Path,
    input: &str,
    plugin: &str,
    source: &str,
    components: &dyn ComponentProvider,
) -> Result<Value> {
    let terms = careerbrew_setup::redaction::terms_for_print(root).map_err(FeedError::value)?;
    add_lines_with_terms(root, input, plugin, source, components, &terms)
}

/// Reuse the terms that the CLI read before validating the input lines.
pub fn add_lines_with_terms(
    root: &Path,
    input: &str,
    plugin: &str,
    source: &str,
    components: &dyn ComponentProvider,
    terms: &[String],
) -> Result<Value> {
    match add_lines_inner(root, input, plugin, source, components, terms) {
        Err(error) => {
            note_failure(root, source)?;
            Err(error)
        }
        answer => answer,
    }
}

fn add_lines_inner(
    root: &Path,
    input: &str,
    plugin: &str,
    source: &str,
    components: &dyn ComponentProvider,
    terms: &[String],
) -> Result<Value> {
    let origin = if plugin.is_empty() {
        "user".to_owned()
    } else {
        let installed = careerbrew_setup::plugins::installed()?;
        if !installed.iter().any(|item| item.name == plugin) {
            return Err(FeedError::feed(format!(
                "plugin {plugin} is not installed (see `careerbrew plugin list`)"
            )));
        }
        format!("plugin:{plugin}")
    };
    // A bad source name is refused here, not read as JSON lines.
    let raw = match serde_json::from_str::<Value>(input) {
        Ok(data) => raw_events(&data, source)?,
        Err(_) => None,
    };
    if let Some((mut events, skipped, source)) = raw {
        if !plugin.is_empty() {
            for event in &mut events {
                let id = text(field(event, "id"));
                if !id.starts_with(&format!("{plugin}:")) {
                    event["id"] = json!(format!("{plugin}:{id}"));
                }
            }
        }
        let mut result = ingest_with_terms(
            root,
            &events,
            &origin,
            if plugin.is_empty() { "user" } else { "plugin" },
            &[source],
            components,
            terms,
        )?;
        result["skipped"] = json!(skipped);
        return Ok(result);
    }
    let mut items = Vec::new();
    for (index, line) in input.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let mut item: Value = serde_json::from_str(line).map_err(|_| {
            FeedError::feed(format!(
                "line {}: not JSON (fix: one JSON object per line with id, at, and title)",
                index + 1
            ))
        })?;
        let cleaned = clean_with_terms(&item, &format!("line {}", index + 1), terms)?;
        if !plugin.is_empty() && !text(field(&cleaned, "id")).starts_with(&format!("{plugin}:")) {
            let whole = whole_id(item.get("id").unwrap_or(&Value::Null));
            item["id"] = json!(format!("{plugin}:{whole}"));
        }
        if item.get("original").is_none() {
            let mut original = item.as_object().cloned().unwrap_or_default();
            original.remove("original");
            item["original"] = Value::Object(original);
        }
        items.push(item);
    }
    if items.is_empty() {
        return Err(FeedError::feed(
            "no events in the input (fix: one JSON object per line with id, at, and title)",
        ));
    }
    let mut result = ingest_with_terms(
        root,
        &items,
        &origin,
        if plugin.is_empty() { "user" } else { "plugin" },
        &[],
        components,
        terms,
    )?;
    result["skipped"] = json!(0);
    Ok(result)
}

pub struct Retriage {
    rows: BTreeMap<String, Value>,
    originals: BTreeMap<String, Value>,
    pub seen: usize,
    pub changed: usize,
}

impl Retriage {
    pub fn rows(&self) -> Vec<Value> {
        ordered_rows(&self.rows)
    }

    pub fn originals(&self) -> Vec<Value> {
        ordered_rows(&self.originals)
    }
}

fn ordered_rows(values: &BTreeMap<String, Value>) -> Vec<Value> {
    let mut rows = values.values().cloned().collect::<Vec<_>>();
    rows.sort_by_key(|row| (text(field(row, "at")), text(field(row, "id"))));
    rows
}

/// Compute the feed under the caller's feed lock, without replacing its files.
pub fn prepare_retriage(root: &Path, rule_list: &[Value]) -> Result<Retriage> {
    let team_rows = roster(root)?;
    let mut rows = load(root)?
        .into_iter()
        .map(|row| (text(field(&row, "id")), row))
        .collect::<BTreeMap<_, _>>();
    let originals = originals(root)?;
    let mut seen = 0usize;
    let mut changed = 0usize;
    for (id, original) in &originals {
        let Some(old) = rows.get(id).cloned() else {
            continue;
        };
        seen += 1;
        let mut item = Map::new();
        for key in FACT_KEYS {
            item.insert((*key).into(), old.get(*key).cloned().unwrap_or(Value::Null));
        }
        item.insert("text".into(), json!(text(field(original, "text"))));
        item.insert(
            "personal".into(),
            json!(text(field(&old, "personal_by")) == "source"),
        );
        let mut row = analyze(
            &Value::Object(item),
            rule_list,
            old.get("origin").and_then(Value::as_str).unwrap_or("user"),
            old.get("marked").and_then(Value::as_bool),
            &team_rows,
        );
        keep_old(&mut row, Some(&old));
        if row != old {
            rows.insert(id.clone(), row);
            changed += 1;
        }
    }
    Ok(Retriage {
        rows,
        originals,
        seen,
        changed,
    })
}

pub fn retriage(root: &Path) -> Result<Value> {
    let rule_list = rules(root)?;
    let (seen, changed) = careerbrew_vault::lock::with_exact_lock(
        &feed_dir(root).join(".lock"),
        || -> Result<(usize, usize)> {
            let plan = prepare_retriage(root, &rule_list)?;
            if plan.changed > 0 {
                save(root, &plan.rows, &plan.originals)?;
            }
            Ok((plan.seen, plan.changed))
        },
    )??;
    emit(
        root,
        "work.feed.retriage",
        vec![
            ("status", Canon::Str("ok".into())),
            ("count", Canon::Int(seen.into())),
            ("changed", Canon::Int(changed.into())),
        ],
    )?;
    Ok(json!({"events": seen, "changed": changed}))
}

pub fn needs_research(row: &Value) -> Vec<String> {
    if text(field(row, "triage")) == "noise" || truthy(field(row, "personal")) {
        return Vec::new();
    }
    let done = field(row, "research")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|entry| {
            !(text(field(entry, "by")) == "cycle"
                && field(entry, "opened") == Some(&Value::Bool(false)))
        })
        .map(|entry| text(field(entry, "url")))
        .collect::<BTreeSet<_>>();
    field(row, "links")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|value| text(Some(value)))
        .filter(|url| !done.contains(url))
        .collect()
}

pub fn research(root: &Path, event_id: &str, entries: &Value) -> Result<Value> {
    let Some(entries) = entries.as_array().filter(|entries| !entries.is_empty()) else {
        return Err(FeedError::feed(
            "research is a JSON list: one {url, summary} or {url, opened: false, reason} per link",
        ));
    };
    careerbrew_vault::lock::with_exact_lock(&feed_dir(root).join(".lock"), || -> Result<Value> {
        let mut rows = load(root)?
            .into_iter()
            .map(|row| (text(field(&row, "id")), row))
            .collect::<BTreeMap<_, _>>();
        let Some(mut row) = rows.get(event_id).cloned() else {
            return Err(FeedError::feed(format!(
                "no feed event {event_id} (see: careerbrew work feed links)"
            )));
        };
        if text(field(&row, "triage")) == "noise" || truthy(field(&row, "personal")) {
            return Err(FeedError::feed(format!(
                "{event_id} is {}: only kept events are researched",
                if truthy(field(&row, "personal")) {
                    "personal"
                } else {
                    "noise"
                }
            )));
        }
        let have = field(&row, "links")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut out = Vec::new();
        for (index, entry) in entries.iter().enumerate() {
            let url = text(field(entry, "url"));
            if !have.iter().any(|known| text(Some(known)) == url) {
                return Err(FeedError::feed(format!(
                    "entry {}: url must be one of this event's links",
                    index + 1
                )));
            }
            if out.iter().any(|old| text(field(old, "url")) == url) {
                return Err(FeedError::feed(format!(
                    "entry {}: the same link twice; one entry per link",
                    index + 1
                )));
            }
            if field(entry, "opened") == Some(&Value::Bool(false)) {
                let reason = text(field(entry, "reason"))
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ");
                if reason.is_empty() || reason.chars().count() > 120 {
                    return Err(FeedError::feed(format!(
                        "entry {}: opened: false needs a reason",
                        index + 1
                    )));
                }
                out.push(json!({"url": url, "opened": false, "reason": reason}));
            } else {
                let summary = text(field(entry, "summary"));
                if summary.trim().is_empty()
                    || summary.trim().contains('\n')
                    || summary.chars().count() > 200
                {
                    return Err(FeedError::feed(format!(
                        "entry {}: summary is one line",
                        index + 1
                    )));
                }
                out.push(json!({"url": url, "opened": true, "summary": summary.split_whitespace().collect::<Vec<_>>().join(" ")}));
            }
        }
        let missing = have
            .iter()
            .enumerate()
            .filter(|(_, url)| {
                !out.iter()
                    .any(|entry| text(field(entry, "url")) == text(Some(url)))
            })
            .map(|(index, _)| index + 1)
            .collect::<Vec<_>>();
        if !missing.is_empty() {
            return Err(FeedError::feed(format!(
                "refused: {} link(s) not researched (link {} of {})",
                missing.len(),
                missing
                    .iter()
                    .map(usize::to_string)
                    .collect::<Vec<_>>()
                    .join(", "),
                have.len()
            )));
        }
        row["research"] = json!(out);
        rows.insert(event_id.into(), row.clone());
        let mut values = rows.values().cloned().collect::<Vec<_>>();
        values.sort_by_key(|row| (text(field(row, "at")), text(field(row, "id"))));
        write_jsonl(root, "work/feed/events.jsonl", &values)?;
        Ok(row)
    })?
}

pub fn mark_ask(root: &Path, event_id: &str, value: &str) -> Result<Value> {
    if !["not-ask", "done", "ask"].contains(&value) {
        return Err(FeedError::feed(
            "an ask is marked not-ask, done, or ask to open it again",
        ));
    }
    update_mark(root, event_id, |row| {
        if value == "ask" {
            if let Some(row) = row.as_object_mut() {
                row.remove("ask_mark");
                row.remove("ask_marked_at");
            }
        } else {
            row["ask_mark"] = json!(value);
            row["ask_marked_at"] = json!(utc(&json!(now_iso()))?);
        }
        Ok(())
    })
}

/// The owner's decision overrides the classification until the next edit.
pub fn mark_personal(root: &Path, event_id: &str, personal: bool) -> Result<Value> {
    update_mark(root, event_id, |row| {
        row["marked"] = json!(personal);
        row["personal"] = json!(personal);
        row["personal_by"] = json!("owner");
        row["evidence"] =
            json!(truthy(row.get("evidence_rule")) && row["triage"] == "mine" && !personal);
        Ok(())
    })
}

fn update_mark(
    root: &Path,
    event_id: &str,
    update: impl FnOnce(&mut Value) -> Result<()>,
) -> Result<Value> {
    careerbrew_vault::lock::with_exact_lock(&feed_dir(root).join(".lock"), || -> Result<Value> {
        let mut rows = load(root)?
            .into_iter()
            .map(|row| (text(field(&row, "id")), row))
            .collect::<BTreeMap<_, _>>();
        let Some(mut row) = rows.get(event_id).cloned() else {
            return Err(FeedError::feed(format!(
                "no feed event {event_id} (see: careerbrew work feed show --show)"
            )));
        };
        update(&mut row)?;
        rows.insert(event_id.into(), row.clone());
        let mut values = rows.values().cloned().collect::<Vec<_>>();
        values.sort_by_key(|row| (text(field(row, "at")), text(field(row, "id"))));
        write_jsonl(root, "work/feed/events.jsonl", &values)?;
        Ok(row)
    })?
}

pub fn thread_key(row: &Value, entries: &[Value]) -> String {
    let thread = text(field(row, "thread"));
    if !thread.is_empty() {
        return thread;
    }
    let url = text(field(row, "url"));
    // Match urlsplit for grouping only. The HTTP transport still validates
    // the whole URL before sending a request.
    let url = url
        .trim_start_matches(|c: char| c <= ' ')
        .replace(['\t', '\n', '\r'], "");
    let Some((scheme, host_and_path)) = url.split_once("://") else {
        return String::new();
    };
    let authority_end = host_and_path
        .find(['/', '?', '#'])
        .unwrap_or(host_and_path.len());
    let origin_end = scheme.len() + "://".len() + authority_end;
    let Ok(parsed) = careerbrew_sources::http::parse_url(&url[..origin_end]) else {
        return String::new();
    };
    let path = url[origin_end..]
        .split(['?', '#'])
        .next()
        .unwrap_or_default();
    let item = Regex::new(r"^(/.+?/(?:pulls?|pull-requests|merge_requests|issues)/\d+)")
        .expect("item regex")
        .captures(path)
        .and_then(|capture| capture.get(1).map(|value| value.as_str()))
        .filter(|item| {
            path[item.len()..]
                .chars()
                .next()
                .is_none_or(|next| !next.is_ascii_digit())
        })
        .map(str::to_owned);
    if let Some(item) = item {
        return format!("link:{}{}", parsed.host, item);
    }
    let named = careerbrew_projects::project_priority::ticket_projects(entries);
    // A tracker link's own prefix counts, configured or not.
    let linked = careerbrew_projects::project_priority::tracker_prefixes(&url);
    let standards = [
        "AES", "ANSI", "CVE", "CWE", "ECMA", "IEC", "IEEE", "ISO", "PEP", "RFC", "RSA", "SHA",
        "TLS", "UCS", "UTF",
    ];
    let ticket = Regex::new(r"^([A-Z][A-Z0-9]+)-\d+$").expect("ticket regex");
    for part in path.split('/') {
        if let Some(capture) = ticket.captures(part) {
            let prefix = capture
                .get(1)
                .map(|value| value.as_str())
                .unwrap_or_default();
            if (named.is_empty() && !standards.contains(&prefix))
                || named.contains(prefix)
                || linked.contains(prefix)
            {
                return format!("ticket:{}:{part}", parsed.host);
            }
        }
    }
    String::new()
}

pub fn open_asks(
    root: &Path,
    rows: Option<&[Value]>,
    include_personal: bool,
) -> Result<Vec<Value>> {
    std::fs::create_dir_all(feed_dir(root))?;
    let owned;
    let rows = match rows {
        Some(rows) => rows,
        None => {
            owned = load(root)?;
            &owned
        }
    };
    open_asks_in(root, rows, include_personal)
}

/// Select the open asks in a snapshot without creating the feed directory.
pub fn open_asks_in(root: &Path, rows: &[Value], include_personal: bool) -> Result<Vec<Value>> {
    let entries = careerbrew_projects::project_priority::entries(root)?;
    Ok(open_asks_ranked(rows, include_personal, &entries))
}

/// Select the open asks with the caller's effective project priority.
pub fn open_asks_ranked(rows: &[Value], include_personal: bool, entries: &[Value]) -> Vec<Value> {
    let rows = rows
        .iter()
        .filter(|row| field(row, "at").is_some_and(Value::is_string))
        .cloned()
        .collect::<Vec<_>>();
    let keys = rows
        .iter()
        .map(|row| (text(field(row, "id")), thread_key(row, entries)))
        .collect::<BTreeMap<_, _>>();
    let mut answered = BTreeMap::<String, String>::new();
    for row in &rows {
        let key = keys
            .get(&text(field(row, "id")))
            .cloned()
            .unwrap_or_default();
        if text(field(row, "actor")) == "me" && !key.is_empty() {
            let at = text(field(row, "at"));
            answered
                .entry(key)
                .and_modify(|old| *old = old.clone().max(at.clone()))
                .or_insert(at);
        }
    }
    rows.into_iter()
        .filter(|row| {
            let id = text(field(row, "id"));
            let key = keys.get(&id).cloned().unwrap_or_default();
            let at = text(field(row, "at"));
            needs_user(row)
                && !truthy(field(row, "ask_mark"))
                && (include_personal || !truthy(field(row, "personal")))
                && !(!key.is_empty() && answered.get(&key).is_some_and(|answered| answered >= &at))
        })
        .map(as_reviewed)
        .collect()
}

/// An agent's stored review decides; the triage decides only without one.
fn needs_user(row: &Value) -> bool {
    match field(row, "agent_analysis") {
        Some(review) => truthy(field(review, "needs_user")),
        None => text(field(row, "triage")) == "act",
    }
}

/// A reviewed ask shows the review's summary and project.
fn as_reviewed(mut row: Value) -> Value {
    if let Some(review) = field(&row, "agent_analysis").cloned() {
        row["title"] = review["summary"].clone();
        row["project"] = review["project"].clone();
    }
    row
}

/// Count asks whose first qualifying closure is on the current local date.
pub fn closed_today(
    root: &Path,
    rows: &[Value],
    at: DateTime<chrono::FixedOffset>,
) -> Result<usize> {
    let entries = careerbrew_projects::project_priority::entries(root)?;
    let zone = crate::local_zone();
    let today = at.with_timezone(&zone).date_naive();
    let date = |row: &Value, name| careerbrew_vault::clock::aware_at(row.get(name)?.as_str()?);
    let mut replies = BTreeMap::<String, Vec<_>>::new();
    for row in rows.iter().filter(|row| {
        row.get("actor").and_then(Value::as_str) == Some("me") && !truthy(field(row, "personal"))
    }) {
        let key = thread_key(row, &entries);
        if let (Some(reply), Some(id)) = (date(row, "at"), row.get("id").and_then(Value::as_str)) {
            if !key.is_empty() && reply <= at {
                replies.entry(key).or_default().push((reply, id));
            }
        }
    }
    for thread in replies.values_mut() {
        thread.sort_unstable();
    }
    let mut counted = BTreeSet::new();
    for row in rows
        .iter()
        .filter(|row| needs_user(row) && !truthy(field(row, "personal")))
    {
        let mark = row.get("ask_mark").and_then(Value::as_str);
        let (Some(asked), Some(id)) = (date(row, "at"), row.get("id").and_then(Value::as_str))
        else {
            continue;
        };
        if asked > at || mark == Some("not-ask") {
            continue;
        }
        let done = (mark == Some("done"))
            .then(|| date(row, "ask_marked_at"))
            .flatten()
            .filter(|done| asked <= *done && *done <= at);
        let reply = replies
            .get(&thread_key(row, &entries))
            .and_then(|thread| {
                let start = thread.partition_point(|(stamp, _)| *stamp < asked);
                thread[start..].iter().find(|(_, reply_id)| *reply_id != id)
            })
            .map(|(stamp, _)| *stamp);
        if done
            .into_iter()
            .chain(reply)
            .min()
            .is_some_and(|stamp| stamp.with_timezone(&zone).date_naive() == today)
        {
            counted.insert(id);
        }
    }
    Ok(counted.len())
}

pub fn summary(root: &Path, rows: &[Value]) -> Result<Value> {
    let work = rows
        .iter()
        .filter(|row| !truthy(field(row, "personal")))
        .collect::<Vec<_>>();
    let triage = TRIAGES
        .iter()
        .map(|triage| {
            (
                (*triage).to_owned(),
                work.iter()
                    .filter(|row| text(field(row, "triage")) == *triage)
                    .count(),
            )
        })
        .collect::<BTreeMap<_, _>>();
    let mut sources = BTreeMap::<String, usize>::new();
    for row in &work {
        *sources.entry(text(field(row, "source"))).or_default() += 1;
    }
    let asks = open_asks(root, Some(rows), false)?;
    let mut settings = read_yaml(root, "settings.yaml", json!({}))?;
    careerbrew_setup::team_settings::under_saved(root, &mut settings)
        .map_err(|_| FeedError::value("cannot read the team settings"))?;
    let hours = field(&settings, "feed_ask_overdue_hours")
        .and_then(Value::as_i64)
        .unwrap_or(8);
    let at = now();
    let overdue = asks
        .iter()
        .filter(|row| work_minutes(row, at, &settings) > hours * 60)
        .count();
    let mut summary = json!({
        "events": rows.len(), "personal": rows.len() - work.len(), "triage": triage,
        "sources": sources, "open_asks": asks.len(), "open_asks_overdue": overdue,
        "overdue_hours": hours, "evidence": work.iter().filter(|row| truthy(field(row, "evidence"))).count(),
    });
    let wrong = HOURS
        .into_iter()
        .filter(|hour| work_hour(&settings, *hour).1)
        .map(|(key, default)| json!([key, default]))
        .collect::<Vec<_>>();
    if !wrong.is_empty() {
        summary["wrong_hours"] = Value::Array(wrong);
    }
    Ok(summary)
}

pub fn work_minutes(row: &Value, at: DateTime<chrono::FixedOffset>, settings: &Value) -> i64 {
    let Some(lo) =
        careerbrew_vault::clock::aware_at(&text(field(row, "at")).replace("Z", "+00:00"))
    else {
        return 0;
    };
    let zone = text(field(settings, "timezone"))
        .parse::<chrono_tz::Tz>()
        .unwrap_or_else(|_| crate::local_zone());
    let lo = lo.with_timezone(&zone);
    let hi = at.with_timezone(&zone);
    let [start, end] = HOURS.map(|hour| work_hour(settings, hour).0);
    let days = field(settings, "work_days")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_else(|| vec![json!(0), json!(1), json!(2), json!(3), json!(4)]);
    let days = days
        .iter()
        .filter_map(Value::as_i64)
        .collect::<BTreeSet<_>>();
    let mut seconds = 0i64;
    let mut day = lo.date_naive();
    while day <= hi.date_naive() {
        // A day with an hour that the zone skips counts nothing.
        let at = |time: NaiveTime| {
            careerbrew_memory::memory_sync::local_naive(zone, day.and_time(time))
                .map(|at| at.with_timezone(&zone))
        };
        if days.contains(&(day.weekday().number_from_monday() as i64 - 1)) {
            if let (Some(a), Some(b)) = (at(start), at(end)) {
                seconds += (hi.min(b) - lo.max(a)).num_seconds().max(0);
            }
        }
        day += TimeDelta::days(1);
    }
    seconds / 60
}

/// The work hour settings, with the hour used when one is not `HH:MM`.
const HOURS: [(&str, &str); 2] = [("work_start", "09:00"), ("work_end", "17:30")];

/// The hour a setting gives, and the default it replaces when the saved
/// value is not `HH:MM`. No value has the default too, which is no fault.
fn work_hour(settings: &Value, (key, default): (&str, &str)) -> (NaiveTime, bool) {
    let parse = |value: &str| NaiveTime::parse_from_str(value, "%H:%M").ok();
    let value = text(field(settings, key));
    match parse(&value) {
        Some(hour) => (hour, false),
        None => (parse(default).unwrap_or(NaiveTime::MIN), !value.is_empty()),
    }
}

pub struct CycleLock {
    file: File,
}

impl CycleLock {
    pub fn new(root: &Path) -> Result<Self> {
        let path = root.join("work/live/.cycle.lock");
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let file = OpenOptions::new().append(true).create(true).open(path)?;
        file.try_lock().map_err(|_| {
            FeedError::new(
                "LiveError",
                "another live cycle is running (wait for it to finish, then run the next one)",
            )
        })?;
        Ok(Self { file })
    }
}

impl Drop for CycleLock {
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}

pub fn mark_cycle(
    root: &Path,
    required: Option<&[String]>,
    components: &dyn ComponentProvider,
) -> Result<Value> {
    let declaration = components.declaration(root)?;
    let wanted = declaration
        .required
        .iter()
        .cloned()
        .chain(required.unwrap_or(&[]).iter().cloned())
        .collect::<Vec<_>>();
    let mut seen = BTreeSet::new();
    let required = wanted
        .into_iter()
        .map(|source| source_name(&source))
        .collect::<Result<Vec<_>>>()?;
    let required = required
        .into_iter()
        .filter(|source| seen.insert(source.clone()))
        .collect::<Vec<_>>();
    if required.is_empty() {
        return Err(FeedError::feed("no required sources (fix: --require slack,jira,mail, or careerbrew config set feed_tool_sources)"));
    }
    let _lock = CycleLock::new(root)?;
    let batch = careerbrew_vault::lock::with_exact_lock(&feed_dir(root).join(".lock"), || {
        edit_batch(root, |batch| Ok(batch.take()))
    })??;
    components.complete(root, &required, &batch)?;
    let gaps = components
        .required_gaps(root)?
        .into_iter()
        .collect::<BTreeSet<_>>();
    let stored = field(&batch, "stored")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|value| text(Some(value)))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();
    let failed = field(&batch, "failed_sources")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|value| text(Some(value)))
        .collect::<BTreeSet<_>>();
    let errors = field(&batch, "errors").is_some_and(|value| {
        truthy(Some(value))
            || value.as_object().is_some_and(|value| !value.is_empty())
            || value.as_array().is_some_and(|value| !value.is_empty())
    });
    let not_stored = required
        .iter()
        .filter(|source| {
            !stored.contains(source)
                || failed.contains(*source)
                || (!declaration.required.is_empty() && (errors || gaps.contains(*source)))
        })
        .cloned()
        .collect::<Vec<_>>();
    emit(
        root,
        "work.feed.cycle",
        vec![
            (
                "status",
                Canon::Str(if not_stored.is_empty() {
                    "ok".into()
                } else {
                    "gap".into()
                }),
            ),
            ("required", Canon::Int(required.len().into())),
            ("stored", Canon::Int(stored.len().into())),
            ("not_stored", Canon::Int(not_stored.len().into())),
            ("story", Canon::Str("us-61".into())),
        ],
    )?;
    Ok(json!({"required": required, "stored": stored, "not_stored": not_stored}))
}

pub fn cycle_json(result: &Value) -> Result<String> {
    Ok(format!(
        "{{\"required\": {}, \"stored\": {}, \"not_stored\": {}}}",
        compact(field(result, "required").unwrap_or(&json!([])))?,
        compact(field(result, "stored").unwrap_or(&json!([])))?,
        compact(field(result, "not_stored").unwrap_or(&json!([])))?,
    ))
}

#[cfg(test)]
mod cycle_tests {
    use super::*;

    struct Provider;
    impl ComponentProvider for Provider {
        fn declaration(&self, _: &Path) -> Result<crate::Declaration> {
            Ok(crate::Declaration::default())
        }
        fn complete(&self, _: &Path, required: &[String], batch: &Value) -> Result<()> {
            let id = if required[0] == "mail" {
                "old"
            } else {
                required[0].as_str()
            };
            assert_eq!(batch["ids"], json!([id]));
            assert!(batch.get("cycles").is_none());
            Ok(())
        }
        fn required_gaps(&self, _: &Path) -> Result<Vec<String>> {
            Ok(vec![])
        }
        fn track_fresh(&self, _: &[(Value, String)]) -> Result<()> {
            Ok(())
        }
    }

    #[test]
    fn overlapping_cycles_preserve_the_legacy_batch() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(feed_dir(root)).unwrap();
        std::fs::write(root.join(".plaintext"), "").unwrap();
        std::fs::write(cycle_path(root), r#"{"stored":["mail"],"ids":["old"]}"#).unwrap();
        for (id, action) in [
            ("a", "add"),
            ("b", "add"),
            ("b", "failure"),
            ("a", "finish"),
            ("", "finish"),
            ("b", "finish"),
        ] {
            let out = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "feed::cycle_tests::cycle_child",
                    "--ignored",
                    "--nocapture",
                ])
                .env_clear()
                .env("HOME", root)
                .env("CAREERBREW_HOME", root)
                .env("CAREERBREW_FEED_CYCLE_ID", id)
                .env("ACTION", action)
                .output()
                .unwrap();
            assert!(
                out.status.success() && String::from_utf8_lossy(&out.stdout).contains("1 passed"),
                "{id} {action}: {out:?}"
            );
        }
        let left: Value =
            serde_json::from_slice(&std::fs::read(cycle_path(root)).unwrap()).unwrap();
        assert_eq!(left, json!({"stored":[]}));
    }

    #[test]
    #[ignore = "the parent supplies an isolated synthetic home"]
    fn cycle_child() {
        let root = crate::root().unwrap();
        let id = std::env::var("CAREERBREW_FEED_CYCLE_ID").unwrap();
        let source = if id.is_empty() { "mail" } else { &id }.to_owned();
        let action = std::env::var("ACTION").unwrap();
        if action == "failure" {
            note_failure(&root, &source).unwrap();
        } else if action == "add" {
            note_stored(&root, &BTreeSet::from([source]), &[id], &Provider).unwrap();
        } else {
            let result = mark_cycle(&root, Some(std::slice::from_ref(&source)), &Provider).unwrap();
            assert_eq!(result["stored"], json!([source]));
            assert_eq!(
                result["not_stored"],
                if id == "b" { json!(["b"]) } else { json!([]) }
            );
        }
    }
}
