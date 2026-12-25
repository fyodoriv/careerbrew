//! The `inbox.candidates` items that come from today's results, the saved
//! projects and dismissed feed asks. None and `Stop::Refuse` name a saved
//! shape this reader does not read as Python does.

use super::{ctext, head, item_id, join_words, map, Pairs, Stop, R, TEXT_MAX};
use careerbrew_vault::canon::Canon;
use regex::Regex;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// An item's id and fields.
pub type Item = (String, Pairs);

const DAMAGED: Stop = Stop::Refuse("a saved row of a shape this reader cannot read");
/// `signals.RULE_AFTER`.
const RULE_AFTER: usize = 3;

fn full(text: &str) -> String {
    head(&join_words(text), TEXT_MAX)
}

fn item(
    (kind, reference): (&str, &str),
    sort: &str,
    text: String,
    why: Option<String>,
    data: Canon,
) -> R<Item> {
    let id = item_id(kind, reference)?;
    let mut fields = vec![
        (ctext("id"), ctext(&id)),
        (ctext("type"), ctext(sort)),
        (ctext("kind"), ctext(kind)),
        (ctext("text"), ctext(text)),
    ];
    if let Some(why) = why {
        fields.push((ctext("why"), ctext(why)));
    }
    fields.push((ctext("data"), data));
    Ok((id, fields))
}

/// A text value of a row. Absent, null and other false values give "".
fn word<'a>(row: &'a Value, key: &str) -> R<&'a str> {
    match row.get(key) {
        None | Some(Value::Null | Value::Bool(false)) => Ok(""),
        Some(Value::String(text)) => Ok(text),
        Some(_) => Err(DAMAGED),
    }
}

/// One result of today.
pub struct Done {
    id: String,
    kind: String,
    title: String,
    link: String,
}

impl Done {
    fn shipped(&self) -> bool {
        matches!(self.kind.as_str(), "commit" | "pr" | "github" | "jira")
    }
}

/// The rows of `day/{today}.jsonl` with an id and a title.
pub fn done_today(rows: &[Value]) -> R<Vec<Done>> {
    let mut out = Vec::new();
    for row in rows {
        if !row.is_object() {
            return Err(DAMAGED);
        }
        let (id, title) = (word(row, "id")?, word(row, "title")?);
        let link = match word(row, "url")? {
            "" => word(row, "ref")?,
            url => url,
        };
        if !id.is_empty() && !title.trim().is_empty() {
            out.push(Done {
                id: id.to_owned(),
                kind: word(row, "kind")?.to_owned(),
                title: title.to_owned(),
                link: link.to_owned(),
            });
        }
    }
    Ok(out)
}

fn long_words(text: &str) -> BTreeSet<String> {
    let lower = text.to_lowercase();
    lower
        .split(|c: char| !(c.is_ascii_lowercase() || c.is_ascii_digit()))
        .filter(|w| w.len() >= 4)
        .filter(|w| !["with", "from", "that", "this", "into", "feat", "chore"].contains(w))
        .map(str::to_owned)
        .collect()
}

/// `task-done` for one open task, from the first result that matches it.
pub fn task_done(tid: &str, title: &str, rows: &[Done]) -> R<Option<Item>> {
    let wanted = long_words(title);
    let found = rows
        .iter()
        .filter(|r| r.shipped() || r.kind == "note")
        .find(|r| {
            let both = wanted.intersection(&long_words(&r.title)).count();
            r.title.contains(tid) || (!wanted.is_empty() && both * 5 >= wanted.len() * 3)
        });
    let Some(row) = found else { return Ok(None) };
    let (row, title) = (full(&row.title), full(title));
    item(
        ("task-done", tid),
        "proposal",
        format!("Mark {tid} done: matching work shipped today ({row})"),
        Some(format!(
            "today you shipped \"{row}\", which matches task {tid} ({title})"
        )),
        map(vec![("task", ctext(tid)), ("title", ctext(&title))]),
    )
    .map(Some)
}

/// The text of the notes in evidence: a result they name is answered.
pub fn note_text(evidence: &[Value]) -> R<String> {
    let mut notes = Vec::new();
    for row in evidence.iter().filter(|row| row["kind"] == "note") {
        let impact = match row.get("impact") {
            None => "",
            Some(Value::Null) => "None",
            Some(Value::String(text)) => text,
            Some(_) => return Err(DAMAGED),
        };
        notes.push(format!("{} {impact}", word(row, "title")?));
    }
    Ok(notes.join(" "))
}

/// The impact and project questions of the shipped results. `notes` is
/// `note_text`; `recorded(title, link)` says a task holds the impact. `refs`
/// are the refs of every project source; `projects` is whether one is saved.
pub fn result_questions(
    rows: &[Done],
    notes: &str,
    recorded: impl Fn(&str, &str) -> Option<bool>,
    refs: &BTreeSet<String>,
    projects: bool,
) -> R<Vec<Item>> {
    let tickets = Regex::new(r"\b[A-Z][A-Z0-9]+-\d+\b").map_err(|_| DAMAGED)?;
    let mut out = Vec::new();
    for row in rows.iter().filter(|r| r.shipped()) {
        let start = head(&row.title, 40);
        let answered = notes.contains(&start) || recorded(&row.title, &row.link).ok_or(DAMAGED)?;
        if row.kind != "commit" && !answered {
            out.push(item(
                ("impact", &row.id),
                "question",
                format!(
                    "What was the impact of: {}? (a number if you have one)",
                    full(&row.title)
                ),
                None,
                map(vec![
                    ("title", ctext(head(&row.title, 200))),
                    ("source", ctext(&row.kind)),
                ]),
            )?);
        }
        if projects {
            for found in tickets.find_iter(&row.title) {
                let key = found.as_str();
                if !refs.contains(key) {
                    out.push(item(
                        ("project", key),
                        "question",
                        format!("Which project is {key} part of? (answer with a project name)"),
                        None,
                        map(vec![("kind", ctext("tracker")), ("ref", ctext(key))]),
                    )?);
                }
            }
        }
    }
    Ok(out)
}

/// The open asks an agent's review keeps, each as a task to accept.
pub fn reviewed_asks(asks: &[Value]) -> R<Vec<Item>> {
    asks.iter()
        .filter(|ask| ask.get("agent_analysis").is_some())
        .map(|ask| {
            let (event, title) = (word(ask, "id")?, word(ask, "title")?);
            let data = map(vec![
                ("title", ctext(title)),
                ("project", ctext(word(ask, "project")?)),
                ("event", ctext(event)),
            ]);
            let why = "The feed review marked this event as needing your attention.";
            item(
                ("feed-task", event),
                "proposal",
                title.to_owned(),
                Some(why.to_owned()),
                data,
            )
        })
        .collect()
}

/// `_source_item`: a source a refresh found for project `name`.
pub fn source_item(name: &str, found: &Value) -> R<Item> {
    let kind = found["kind"].as_str().ok_or(DAMAGED)?;
    let reference = found["ref"].as_str().ok_or(DAMAGED)?;
    let (title, parent) = (full(word(found, "title")?), word(found, "parent")?);
    let via = word(found, "via")?;
    let why = if !parent.is_empty() {
        format!("{reference} is a child of {parent}, which project {name} already follows; adding it makes its work count for {name}")
    } else if via == "memory" {
        format!("project {name}'s memory file names {reference}, but it is not one of the project's sources yet")
    } else {
        format!("a refresh of project {name} found {reference} linked to one of its sources")
    };
    let mut text = format!("Add {kind} {reference} to project {name}");
    if !title.is_empty() {
        text = format!("{text}: {title}");
    }
    item(
        ("source", &format!("{name}:{reference}")),
        "proposal",
        text,
        Some(why),
        map(vec![
            ("project", ctext(name)),
            ("kind", ctext(kind)),
            ("ref", ctext(reference)),
            ("title", ctext(title)),
            ("parent", ctext(parent)),
            ("via", ctext(via)),
        ]),
    )
}

/// `signals.feed_rule_proposals` for a feed with no owner mark and no owner
/// rule: only the dismissed notifications of asks count.
pub fn feed_rules(feed: &[Value], notices: &[Value]) -> R<Vec<Item>> {
    let by_id: BTreeMap<&str, &Value> = feed
        .iter()
        .filter_map(|row| Some((row["id"].as_str()?, row)))
        .collect();
    let mut counts: BTreeMap<(&str, &str, &str), usize> = BTreeMap::new();
    for notice in notices {
        if notice["status"] != "dismissed" || !word(notice, "key")?.starts_with("feed:") {
            continue;
        }
        let refs = match notice.get("refs") {
            Some(Value::Array(refs)) if !refs.is_empty() => refs.iter().collect(),
            Some(Value::Array(_) | Value::Null) | None => vec![&notice["ref"]],
            Some(_) => return Err(DAMAGED),
        };
        let mut first = None;
        for reference in refs {
            match reference {
                Value::String(id) => first = first.or_else(|| by_id.get(id.as_str()).copied()),
                Value::Null => {}
                _ => return Err(DAMAGED),
            }
        }
        let Some(row) = first else { continue };
        let channel = word(row, "channel")?;
        let (field, value) = match channel {
            "" => ("from", word(row, "from")?),
            channel => ("channel", channel),
        };
        if !value.is_empty() {
            *counts
                .entry((word(row, "source")?, field, value))
                .or_default() += 1;
        }
    }
    let glob = Regex::new(r"([\[\]*?])").map_err(|_| DAMAGED)?;
    let odd = Regex::new(r"[^a-z0-9-]+").map_err(|_| DAMAGED)?;
    let mut out = Vec::new();
    for ((source, field, value), count) in counts {
        if count < RULE_AFTER {
            continue;
        }
        let lower = value.to_lowercase();
        let name = head(
            &format!("not-ask-{field}-{}", odd.replace_all(&lower, "-")),
            60,
        );
        let place = if field == "channel" {
            format!("#{value}")
        } else {
            value.to_owned()
        };
        let pattern = glob.replace_all(value, "[$1]").into_owned();
        let rule = map(vec![
            ("name", ctext(name)),
            (
                "when",
                map(vec![("source", ctext(source)), (field, ctext(pattern))]),
            ),
            ("triage", ctext("fyi")),
        ]);
        out.push(item(
            ("feed-rule", &format!("not-ask:{source}:{field}:{value}")),
            "proposal",
            format!("Treat {source} messages from {place} as fyi, not asks"),
            Some(format!("you marked {count} of them not an ask")),
            map(vec![
                ("rule", rule),
                ("where", ctext(&place)),
                ("source", ctext(source)),
            ]),
        )?);
    }
    Ok(out)
}
