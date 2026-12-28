//! Promise detection, stable identities, lifecycle and closure.

use crate::{asks, field, now, projects, text, today, truthy, ProjectError, Result};
use careerbrew_policy::outputs::{cut, redact_union};
use careerbrew_vault::canon::Canon;
use chrono::{Datelike, Duration, NaiveDate};
use regex::Regex;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::path::Path;

pub const STEPS: &[&str] = &["research", "draft", "status"];
pub const CLOSED: &[&str] = &["done", "dropped"];
const KINDS: &[&str] = &[
    "dm", "message", "mention", "reply", "mail", "comment", "event",
];
const WEEKDAYS: &[&str] = &[
    "monday",
    "tuesday",
    "wednesday",
    "thursday",
    "friday",
    "saturday",
    "sunday",
];

fn plain(value: &str) -> String {
    let links = Regex::new(r"(?i)<(https?://[^|>\s]+)(?:\|([^>]*))?>").expect("Slack link regex");
    let mentions = Regex::new(r"<[@#!][^>]*>").expect("mention regex");
    let value = links.replace_all(value, |found: &regex::Captures<'_>| {
        found
            .get(2)
            .map(|label| label.as_str())
            .unwrap_or_default()
            .to_owned()
    });
    mentions
        .replace_all(&value, "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn due_from(value: &str, said: NaiveDate) -> String {
    let iso = Regex::new(r"\b(20\d\d-\d\d-\d\d)\b").expect("ISO day regex");
    if let Some(found) = iso.captures(value) {
        return NaiveDate::parse_from_str(&found[1], "%Y-%m-%d")
            .map(|day| day.to_string())
            .unwrap_or_default();
    }
    let low = value.to_lowercase();
    let same_day = Regex::new(r"\b(?:today|tonight|this\s+(?:morning|afternoon|evening)|eod|end\s+of\s+(?:the\s+)?day|asap|in\s+(?:an?|a\s+few|\d+)\s+(?:minutes?|mins?|hours?|hrs?))\b").expect("same day regex");
    if same_day.is_match(&low) {
        return said.to_string();
    }
    if Regex::new(r"\btomorrow\b")
        .expect("tomorrow regex")
        .is_match(&low)
    {
        return (said + Duration::days(1)).to_string();
    }
    if let Some(found) = Regex::new(r"\bin\s+(\d{1,2})\s+days?\b")
        .expect("days regex")
        .captures(&low)
    {
        return (said + Duration::days(found[1].parse().unwrap_or(0))).to_string();
    }
    if Regex::new(r"\b(?:this\s+week|end\s+of\s+(?:the\s+)?week|eow)\b")
        .expect("week regex")
        .is_match(&low)
    {
        return (said + Duration::days((4 - said.weekday() as i64).max(0))).to_string();
    }
    if Regex::new(r"\bnext\s+week\b")
        .expect("next week regex")
        .is_match(&low)
    {
        return (said + Duration::days(7 - said.weekday() as i64)).to_string();
    }
    let weekday =
        Regex::new(r"\b(next\s+)?(monday|tuesday|wednesday|thursday|friday|saturday|sunday)\b")
            .expect("weekday regex");
    if let Some(found) = weekday.captures(&low) {
        let target = WEEKDAYS
            .iter()
            .position(|day| *day == &found[2])
            .unwrap_or(0) as i64;
        let ahead = (target - said.weekday() as i64).rem_euclid(7);
        return (said + Duration::days(ahead + if found.get(1).is_some() { 7 } else { 0 }))
            .to_string();
    }
    String::new()
}

pub fn detect(value: &str, said: NaiveDate) -> Option<Value> {
    detect_hidden(value, said, &[])
}

/// `detect`, with a saved term on a cut hidden whole.
pub fn detect_hidden(value: &str, said: NaiveDate, terms: &[String]) -> Option<Value> {
    let plain = redact_union(&plain(value), terms);
    let lead = Regex::new(concat!(
        r"(?i)(?:^|[\s.!?;,:()])",
        r"((?:I|we)(?:['’]ll| will)|I(?:['’]m| am) (?:going|planning) to|",
        r"we(?:['’]re| are) going to|I plan to|I['’]d like to|let me|I can|will do|on it)",
        r"\b([^.!?\n]*)"
    ))
    .expect("promise lead regex");
    let conditional =
        Regex::new(r"(?i)\b(?:if|unless|provided that|assuming|only when)\b").unwrap();
    let inquiry = Regex::new(r"(?i)\b(?:check|see|verify|confirm|find out) $").unwrap();
    let reported = Regex::new(r"(?i)\b(?:said|says|wrote|asked|quoted)[,: ]*$").unwrap();
    let acknowledgment =
        Regex::new(r"(?i)(?:^|[,;:]|(?:^|\s)(?:ok(?:ay)?|sure|yes|thanks))\s*$").unwrap();
    let not = Regex::new(r"(?i)^(?:not|never|no\b|probably\s+not|be\s+(?:out|off|away|back|ooo|on\s+(?:leave|vacation|holiday|pto))|know|have\s+to\s+check\s+with\s+you|let\s+you\s+decide)\b").expect("promise refusal regex");
    for found in lead.captures_iter(&plain) {
        let short = matches!(found[1].to_lowercase().as_str(), "will do" | "on it");
        let what = if short {
            &plain[found.get(1)?.start()..found.get(0)?.end()]
        } else {
            &found[2]
        }
        .trim_matches(|c: char| matches!(c, ' ' | ',' | ';' | ':' | '-' | '—'))
        .to_owned();
        let lead_text = found[1]
            .to_lowercase()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        let end = found.get(0).map(|matched| matched.end()).unwrap_or(0);
        let prefix = plain[..found.get(1)?.start()]
            .rsplit(['.', '!', '?'])
            .next()?;
        let qualified = conditional.find_iter(&what).any(|word| {
            !word.as_str().eq_ignore_ascii_case("if") || !inquiry.is_match(&what[..word.start()])
        });
        if (!short && !found[2].starts_with(' '))
            || (short && !acknowledgment.is_match(prefix))
            || plain[end..].starts_with('?')
            || conditional.is_match(prefix)
            || qualified
            || reported.is_match(prefix)
            || prefix.trim_start().starts_with('>')
            || prefix.matches('"').count() % 2 == 1
            || prefix.matches('“').count() > prefix.matches('”').count()
            || prefix.matches('‘').count() > prefix.matches('’').count()
            || not.is_match(found[2].trim())
            || what.split_whitespace().count() < 2
        {
            continue;
        }
        let due = due_from(&what, said);
        if (lead_text == "i can" || lead_text.ends_with("like to")) && due.is_empty() {
            continue;
        }
        let title = cut(&what, 120, terms);
        let mut initial = title
            .chars()
            .next()
            .map(|c| c.to_uppercase().collect::<String>())
            .unwrap_or_default();
        initial.push_str(&title.chars().skip(1).collect::<String>());
        return Some(json!({"what": initial, "due": due}));
    }
    None
}

pub fn name_for(event_id: &str) -> String {
    format!("promise-{:x}", Sha256::digest(event_id.as_bytes()))[..16].to_owned()
}

fn said_date(at: &str, zone: Option<&impl chrono::TimeZone>) -> NaiveDate {
    careerbrew_vault::clock::aware_at(&at.replace('Z', "+00:00"))
        .map(|value| match zone {
            Some(tz) => value.with_timezone(tz).date_naive(),
            None => value.date_naive(),
        })
        .unwrap_or_else(today)
}

fn candidate(row: &Value) -> bool {
    text(field(row, "actor")) == "me"
        && KINDS.contains(&text(field(row, "kind")).as_str())
        && !crate::truthy(field(row, "personal"))
        && text(field(row, "source")) != "pagerduty"
}

fn thread_key(row: &Value) -> String {
    text(field(row, "thread"))
}

/// A scope fragment can follow a promise in a later ingest batch. Never
/// infer a thread from a shared channel or attach an unrelated conversation.
pub fn clarification(
    rows: &[Value],
    row: &Value,
    original: &str,
    tracked: impl Fn(&str) -> bool,
) -> Option<String> {
    let key = row["thread"].as_str()?;
    if key.is_empty()
        || (row["kind"] == "dm" && key.matches(':').count() == 1)
        || !candidate(row)
        || original.contains('?')
    {
        return None;
    }
    static DETAIL: std::sync::LazyLock<Regex> = std::sync::LazyLock::new(|| {
        Regex::new(r"(?i)^(?:steps?|phase|specifically|including|to clarify|i mean)[: ,]+\S")
            .unwrap()
    });
    static FINISHED: std::sync::LazyLock<Regex> = std::sync::LazyLock::new(|| {
        Regex::new(r"(?i)\b(?:done|complete|completed|finished|shipped|closed)\b").unwrap()
    });
    if !DETAIL.is_match(original.trim()) || FINISHED.is_match(original) {
        return None;
    }
    let at = careerbrew_vault::clock::aware_at(row["at"].as_str()?)?;
    let (_, previous) = rows
        .iter()
        .filter(|other| {
            candidate(other)
                && other["thread"] == key
                && other["source"] == row["source"]
                && other["channel"] == row["channel"]
        })
        .filter_map(|other| {
            Some((
                careerbrew_vault::clock::aware_at(other["at"].as_str()?)?,
                name_for(other["id"].as_str()?),
            ))
        })
        .filter(|(time, name)| *time < at && tracked(name))
        .max_by_key(|(time, _)| *time)?;
    Some(previous)
}

pub fn clarified_title(project: &Value, original: &str, terms: &[String]) -> Option<String> {
    if project["kind"] != "promise"
        || crate::truthy(project.get("archived_at"))
        || crate::truthy(project["promise"].get("closed"))
    {
        return None;
    }
    let title = project["title"].as_str()?;
    let detail = plain(original);
    let full = redact_union(&format!("{title} — {detail}"), terms);
    let updated = cut(&full, 120, terms);
    (updated != title && !title.contains(&redact_union(&detail, terms))).then_some(updated)
}

fn to_whom(row: &Value, rows: &[Value], terms: &[String]) -> String {
    let key = thread_key(row);
    if !key.is_empty() {
        let mut before = rows
            .iter()
            .filter(|other| {
                text(field(other, "actor")) == "other"
                    && text(field(other, "at")) <= text(field(row, "at"))
                    && text(field(other, "id")) != text(field(row, "id"))
                    && thread_key(other) == key
                    && !text(field(other, "from")).is_empty()
            })
            .collect::<Vec<_>>();
        before.sort_by_key(|other| (text(field(other, "at")), text(field(other, "id"))));
        if let Some(other) = before.last() {
            return cut(&text(field(other, "from")), 80, terms);
        }
    }
    let channel = text(field(row, "channel"));
    if channel.is_empty() {
        String::new()
    } else {
        cut(&format!("#{channel}"), 80, terms)
    }
}

fn parent(label: &str, every: &Value) -> String {
    let want = label.trim().to_lowercase();
    if want.is_empty() {
        return String::new();
    }
    every
        .as_object()
        .into_iter()
        .flat_map(|rows| rows.iter())
        .find_map(|(name, project)| {
            (text(field(project, "kind")) != "promise"
                && [
                    name.to_lowercase(),
                    text(field(project, "title")).trim().to_lowercase(),
                ]
                .contains(&want))
            .then(|| name.clone())
        })
        .unwrap_or_default()
}

pub fn track(root: &Path, rows: &[Value], pairs: &[(Value, String)]) -> Result<Vec<String>> {
    track_in_zone(root, rows, pairs, None::<&chrono::Utc>)
}

/// A feed timestamp can fall on a different day in the owner's time zone.
/// Callers with local timestamps can keep the date in the supplied offset.
pub fn track_in_zone(
    root: &Path,
    rows: &[Value],
    pairs: &[(Value, String)],
    zone: Option<&impl chrono::TimeZone>,
) -> Result<Vec<String>> {
    let add = |name: &str, title: &str, parent: &str, link: &str, kind: &str, promise| {
        projects::add_promise(root, name, title, parent, link, kind, promise)
    };
    Ok(track_with(root, rows, pairs, zone, &[], add)?.made)
}

/// The new promise projects, and how many could not be saved.
#[derive(Default)]
pub struct Tracked {
    pub made: Vec<String>,
    pub failed: usize,
}

/// The `work.promise` rows of one tracking pass, as `promises.track_safely`
/// logs them: `ok` with the saved count, then `error` with the failed count.
pub fn log_rows(result: std::result::Result<&Tracked, &str>) -> Vec<Vec<(&'static str, Canon)>> {
    let row = |status: &str, count: Option<usize>, class: Option<&str>| {
        let mut fields = vec![
            ("action", Canon::Str("track".into())),
            ("status", Canon::Str(status.into())),
        ];
        if let Some(count) = count {
            fields.push(("count", Canon::Int(count.into())));
        }
        if let Some(class) = class {
            fields.push(("error", Canon::Str(class.into())));
            fields.push(("story", Canon::Str("us-99".into())));
        }
        fields
    };
    match result {
        Err(class) => vec![row("error", None, Some(class))],
        Ok(tracked) => {
            let mut rows = Vec::new();
            if !tracked.made.is_empty() {
                rows.push(row("ok", Some(tracked.made.len()), None));
            }
            if tracked.failed > 0 {
                rows.push(row("error", Some(tracked.failed), Some("ProjectError")));
            }
            rows
        }
    }
}

/// `track_in_zone` with the save given, so a test can make one save fail.
/// One bad item never drops the rest.
pub fn track_with(
    root: &Path,
    rows: &[Value],
    pairs: &[(Value, String)],
    zone: Option<&impl chrono::TimeZone>,
    terms: &[String],
    mut add: impl FnMut(&str, &str, &str, &str, &str, Value) -> Result<()>,
) -> Result<Tracked> {
    let mut tracked = Tracked::default();
    // Nothing to track reads no file, so a broken one logs no error then.
    if !pairs
        .iter()
        .any(|(row, original)| candidate(row) && !original.is_empty())
    {
        return Ok(tracked);
    }
    let every = projects::load_for_write(root)?;
    let mut details = Vec::new();
    for (row, original) in pairs {
        if !candidate(row) || original.is_empty() {
            continue;
        }
        let name = name_for(&text(field(row, "id")));
        if every.get(&name).is_some() || projects::load(root)?.get(&name).is_some() {
            continue;
        }
        // Python raises TypeError here; adding to a scalar would panic.
        if !every.is_object() {
            return Err(ProjectError::new(
                "TypeError",
                "work/projects.yaml does not hold a list of projects",
            ));
        }
        let said = said_date(&text(field(row, "at")), zone);
        let Some(found) = detect_hidden(original, said, terms) else {
            details.push((row, original));
            continue;
        };
        let url = text(field(row, "url"));
        let link = if url.starts_with("https://") || url.starts_with("http://") {
            url.as_str()
        } else {
            ""
        };
        let promise = json!({
            "event": text(field(row, "id")), "to": to_whom(row, rows, terms), "due": text(field(&found, "due")),
            "made_at": text(field(row, "at")), "steps": {}
        });
        let saved = add(
            &name,
            &text(field(&found, "what")),
            &parent(&text(field(row, "project")), &every),
            link,
            if text(field(row, "source")) == "slack" {
                "chat"
            } else {
                "url"
            },
            promise,
        );
        match saved {
            Ok(()) => tracked.made.push(name),
            // Another session tracking it meanwhile is a skip, not a failure.
            Err(error) if error.class == "ProjectError" => {
                if projects::load(root)?.get(&name).is_none() {
                    tracked.failed += 1;
                }
            }
            Err(error) => return Err(error),
        }
    }
    // The provider can send the newest reply first.
    for (row, original) in details {
        if let Some(prior) = clarification(rows, row, original, |id| {
            every.get(id).is_some() || tracked.made.iter().any(|name| name == id)
        }) {
            projects::with_lock(root, || {
                let mut latest = projects::load_for_write(root)?;
                if let Some(title) = clarified_title(&latest[&prior], original, terms) {
                    latest[&prior]["title"] = json!(title);
                    projects::save(root, &latest)?;
                }
                Ok(())
            })?;
        }
    }
    Ok(tracked)
}

pub fn scan(root: &Path, rows: &[Value], originals: &Map<String, Value>) -> Result<Value> {
    let selected = rows
        .iter()
        .filter(|row| candidate(row) && originals.contains_key(&text(field(row, "id"))))
        .cloned()
        .collect::<Vec<_>>();
    let pairs = selected
        .iter()
        .map(|row| {
            let original = originals
                .get(&text(field(row, "id")))
                .map(|value| text(field(value, "text")))
                .unwrap_or_default();
            (row.clone(), original)
        })
        .collect::<Vec<_>>();
    let made = track(root, rows, &pairs)?;
    Ok(json!({"events": selected.len(), "new": made.len()}))
}

pub fn add(
    root: &Path,
    title: &str,
    to: &str,
    due: &str,
    link: &str,
    parent_name: &str,
) -> Result<String> {
    let due = if due.is_empty() {
        String::new()
    } else {
        NaiveDate::parse_from_str(due.trim(), "%Y-%m-%d")
            .map(|day| day.to_string())
            .map_err(|_| ProjectError::project("the due day looks like 2026-11-03"))?
    };
    if !link.is_empty() && !link.starts_with("https://") && !link.starts_with("http://") {
        return Err(ProjectError::project("a promise's link is an http(s) link"));
    }
    let made_at = now().to_rfc3339_opts(chrono::SecondsFormat::Secs, false);
    let every = projects::load(root)?;
    let mut number = 0;
    let name = loop {
        let name = name_for(&format!("manual:{made_at}:{title}:{number}"));
        if every.get(&name).is_none() {
            break name;
        }
        number += 1;
    };
    projects::add_promise(
        root,
        &name,
        title,
        parent_name,
        link,
        "url",
        json!({"event": "", "to": to.split_whitespace().collect::<Vec<_>>().join(" "), "due": due, "made_at": made_at, "steps": {}}),
    )?;
    Ok(name)
}

pub fn next_step(project: &Value) -> String {
    let done = field(&project["promise"], "steps")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    STEPS
        .iter()
        .find(|step| !done.contains_key(**step))
        .unwrap_or(&"status")
        .to_string()
}

pub fn view(name: &str, project: &Value, business: bool) -> Value {
    let promise = field(project, "promise")
        .cloned()
        .unwrap_or_else(|| json!({}));
    let link = project["sources"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|source| ["chat", "url"].contains(&text(field(source, "kind")).as_str()))
        .map(|source| text(field(source, "ref")))
        .unwrap_or_default();
    let due = text(field(&promise, "due"));
    let archived = !text(field(project, "archived_at")).is_empty();
    let mut row = json!({
        "name": name, "due": due, "overdue": !due.is_empty() && due < today().to_string(),
        "made_at": text(field(&promise, "made_at")), "event": text(field(&promise, "event")),
        "url": link, "parent": text(field(project, "parent")), "steps": field(&promise, "steps").cloned().unwrap_or_else(|| json!({})),
        "next": next_step(project), "closed": if archived { text(field(&promise, "closed")) } else { String::new() }
    });
    if business {
        row["title"] = json!(text(field(project, "title")));
        row["to"] = json!(text(field(&promise, "to")));
    }
    if truthy(promise.get("ask")) {
        row["ask"] = json!(true);
    }
    row
}

pub fn open_list(root: &Path, business: bool, include_closed: bool) -> Result<Vec<Value>> {
    let every = projects::load(root)?;
    let mut rows = every
        .as_object()
        .into_iter()
        .flat_map(|records| records.iter())
        .filter(|(_, project)| {
            text(field(project, "kind")) == "promise"
                && (include_closed || text(field(project, "archived_at")).is_empty())
        })
        .map(|(name, project)| view(name, project, business))
        .collect::<Vec<_>>();
    rows.sort_by_key(|row| {
        (
            crate::truthy(field(row, "closed")),
            text(field(row, "due")).is_empty(),
            text(field(row, "due")),
            text(field(row, "made_at")),
            text(field(row, "name")),
        )
    });
    Ok(rows)
}

fn get_promise(root: &Path, name: &str) -> Result<Value> {
    let every = projects::load(root)?;
    let project = every
        .get(name)
        .cloned()
        .ok_or_else(|| ProjectError::project(format!("no promise {name}")))?;
    if text(field(&project, "kind")) != "promise" {
        return Err(ProjectError::project(format!("no promise {name}")));
    }
    Ok(project)
}

pub fn close(root: &Path, name: &str, how: &str) -> Result<()> {
    if !CLOSED.contains(&how) {
        return Err(ProjectError::project("a promise closes as done or dropped"));
    }
    get_promise(root, name)?;
    projects::close_promise(root, name, how)
}

pub fn step(root: &Path, name: &str, which: &str, value: &str) -> Result<Value> {
    if !STEPS.contains(&which) {
        return Err(ProjectError::project(
            "a promise step is one of research, draft, status",
        ));
    }
    if !text(field(&get_promise(root, name)?, "archived_at")).is_empty() {
        return Err(ProjectError::project("promise is closed"));
    }
    projects::promise_step(root, name, which, value)
}

pub struct DueChat {
    pub name: String,
    pub date: String,
    pub parent: String,
}

pub fn due_chat(root: &Path, day: NaiveDate) -> Result<Vec<DueChat>> {
    let end = day
        .checked_add_signed(Duration::days(
            6 - i64::from(day.weekday().num_days_from_monday()),
        ))
        .unwrap_or(day);
    let every = projects::load(root)?;
    let mut due = Vec::new();
    for (name, project) in every.as_object().into_iter().flatten() {
        let promise = &project["promise"];
        let Some(event) = promise["event"].as_str() else {
            continue;
        };
        let chat = event.starts_with("slack:")
            || project["sources"]
                .as_array()
                .is_some_and(|sources| sources.iter().any(|source| source["kind"] == "chat"));
        if !chat
            || event.is_empty()
            || project["kind"] != "promise"
            || promise["source"] == "pm-update"
            || crate::truthy(project.get("archived_at"))
            || crate::truthy(promise.get("closed"))
            || name_for(event) != *name
        {
            continue;
        }
        let Some(date) = promise["due"]
            .as_str()
            .and_then(|s| s.parse::<NaiveDate>().ok())
        else {
            continue;
        };
        if date <= end {
            due.push(DueChat {
                name: name.clone(),
                date: date.to_string(),
                parent: text(project.get("parent")),
            });
        }
    }
    due.sort_by(|a, b| (&a.date, &a.name).cmp(&(&b.date, &b.name)));
    Ok(due)
}

/// Each open promise, then the open asks as `waiting` items.
pub fn handoff_items(root: &Path, business: bool) -> Result<Vec<Value>> {
    let mut items = open_list(root, true, false)?
        .into_iter()
        .filter(|row| !truthy(row.get("ask")))
        .map(|row| {
            let mut item =
                json!({"id": text(field(&row, "name")), "section": "promises", "live": true});
            if !text(field(&row, "url")).is_empty() {
                item["link"] = row["url"].clone();
            }
            if business {
                let mut value = text(field(&row, "title"));
                if !text(field(&row, "to")).is_empty() {
                    value += &format!(" (to {})", text(field(&row, "to")));
                }
                if !text(field(&row, "due")).is_empty() {
                    value += &format!(", due {}", text(field(&row, "due")));
                }
                item["text"] = json!(value);
            }
            item
        })
        .collect::<Vec<_>>();
    items.extend(asks::handoff_items(
        &projects::load(root)?,
        business,
        today(),
    ));
    Ok(items)
}
