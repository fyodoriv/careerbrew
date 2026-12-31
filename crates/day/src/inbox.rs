//! The day inbox (`day/inbox.py`, #1255), shared by the native CLI and web
//! server.
//!
//! Items are `Canon` values, so a stored file keeps its key order. The read
//! side is `view` and its parts. The write side is `decide` (accept, dismiss,
//! reopen, answer) and `decide_group`: each builds every new file in memory
//! first. So a refusal never follows a write. A group is written one member at
//! a time, as Python saves it.
//!
//! `Stop::Refuse` names an input this port cannot read like Python does.

use crate::signals;
use careerbrew_policy::outputs::{cut, redact, splits_term};
use careerbrew_projects::{priorities, project_priority};
use careerbrew_vault::atomic::StoreError;
use careerbrew_vault::canon::Canon;
use careerbrew_vault::helpers::digest;
use careerbrew_vault::store::Store;
use chrono::{DateTime, Utc};
use regex::Regex;
use std::collections::{BTreeMap, BTreeSet};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

#[path = "inbox_candidates.rs"]
pub mod candidates;

#[allow(dead_code)]
#[path = "../../cbcli/src/pyyaml.rs"]
mod pyyaml;

/// `inbox.EXPIRED_SHOWN`.
pub const EXPIRED_SHOWN: usize = 100;
const GOAL: &str = "goal";
const TEXT_MAX: usize = 500;

#[derive(Debug, Clone, PartialEq)]
pub enum Stop {
    /// An input this port cannot read like Python: Python runs it.
    Refuse(&'static str),
    /// Python raises this class with this message. No record is written; a
    /// gone project's research log is, as in Python.
    Raise {
        class: &'static str,
        message: String,
    },
}

pub type R<T> = Result<T, Stop>;
pub type Pairs = Vec<(Canon, Canon)>;

fn inbox_error<T>(message: String) -> R<T> {
    Err(Stop::Raise {
        class: "InboxError",
        message,
    })
}

fn store_error(_: StoreError) -> Stop {
    Stop::Refuse("a stored file this reader cannot open")
}

// ---------- values ----------

pub fn get<'a>(value: &'a Canon, key: &str) -> Option<&'a Canon> {
    match value {
        Canon::Map(pairs) => pairs
            .iter()
            .rev()
            .find(|(k, _)| matches!(k, Canon::Str(k) if k == key))
            .map(|(_, v)| v),
        _ => None,
    }
}

pub fn cstr<'a>(value: &'a Canon, key: &str) -> Option<&'a str> {
    match get(value, key) {
        Some(Canon::Str(text)) => Some(text),
        _ => None,
    }
}

pub fn ctext(text: impl Into<String>) -> Canon {
    Canon::Str(text.into())
}

pub fn truthy(value: &Canon) -> bool {
    match value {
        Canon::Null => false,
        Canon::Bool(b) => *b,
        Canon::Str(s) | Canon::Date(s) | Canon::DateTime(s) => !s.is_empty(),
        Canon::Int(n) => n.to_string() != "0",
        Canon::Float(f) => *f != 0.0,
        Canon::List(items) => !items.is_empty(),
        Canon::Map(pairs) => !pairs.is_empty(),
    }
}

/// `str(value)` for a scalar, or `default` when the key is absent.
pub fn py_str(value: Option<&Canon>, default: &str) -> R<String> {
    Ok(match value {
        None => default.to_owned(),
        Some(Canon::Null) => "None".to_owned(),
        Some(Canon::Bool(true)) => "True".to_owned(),
        Some(Canon::Bool(false)) => "False".to_owned(),
        Some(Canon::Str(s)) => s.clone(),
        Some(Canon::Int(n)) => n.to_string(),
        Some(_) => return Err(Stop::Refuse("an inbox field that is not plain text")),
    })
}

/// `str(value or "")`.
fn or_empty(value: Option<&Canon>) -> R<String> {
    match value {
        Some(v) if truthy(v) => py_str(Some(v), ""),
        _ => Ok(String::new()),
    }
}

/// `d[key] = value`: an existing key keeps its place, a new one goes last.
pub fn set_key(pairs: &mut Pairs, key: &str, value: Canon) {
    match pairs
        .iter_mut()
        .find(|(k, _)| matches!(k, Canon::Str(k) if k == key))
    {
        Some((_, slot)) => *slot = value,
        None => pairs.push((ctext(key), value)),
    }
}

fn set(item: &mut Canon, key: &str, value: Canon) -> R<()> {
    let Canon::Map(pairs) = item else {
        return Err(Stop::Refuse("a stored row that is not a map"));
    };
    set_key(pairs, key, value);
    Ok(())
}

fn remove(item: &mut Canon, key: &str) {
    if let Canon::Map(pairs) = item {
        pairs.retain(|(k, _)| !matches!(k, Canon::Str(k) if k == key));
    }
}

fn map(rows: Vec<(&str, Canon)>) -> Canon {
    Canon::Map(rows.into_iter().map(|(k, v)| (ctext(k), v)).collect())
}

/// `" ".join(str(text).split())`.
fn join_words(text: &str) -> String {
    crate::words(text).join(" ")
}

fn head(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

/// Read a task's legacy single link the way Python loads it.
pub fn migrate_task_link(task: &mut Pairs, root: &Path) -> R<()> {
    let Some(index) = task
        .iter()
        .position(|(key, _)| matches!(key, Canon::Str(key) if key == "link"))
    else {
        return Ok(());
    };
    let previous = task.remove(index).1;
    let previous = join_words(&or_empty(Some(&previous))?);
    let links = match task
        .iter()
        .find(|(key, _)| matches!(key, Canon::Str(key) if key == "links"))
    {
        Some((_, Canon::List(links))) => links.as_slice(),
        Some((_, value)) if truthy(value) => {
            return Err(Stop::Refuse("a task's links are not a list"));
        }
        _ => &[],
    };
    let linked = links.iter().any(|link| {
        let url = if matches!(link, Canon::Map(_)) {
            cstr(link, "url")
        } else if let Canon::Str(link) = link {
            Some(link.as_str())
        } else {
            None
        };
        url == Some(previous.as_str())
    });
    if !previous.is_empty() && !linked {
        // A cut address opens another page: keep it whole. A long one hides
        // the term that the old cut at 300 would have split, as it did.
        let url = if previous.chars().count() > 300 {
            let terms = careerbrew_setup::redaction::terms_for_print(root).map_err(|message| {
                Stop::Raise {
                    class: "ValueError",
                    message,
                }
            })?;
            if splits_term(&previous, 300, &terms) {
                redact(&previous, &terms)
            } else {
                previous.clone()
            }
        } else {
            previous.clone()
        };
        let legacy = map(vec![("label", ctext("")), ("url", ctext(url))]);
        let links = std::iter::once(legacy)
            .chain(links.iter().cloned())
            .collect();
        set_key(task, "links", Canon::List(links));
    }
    Ok(())
}

// ---------- the stored inbox ----------

/// True when every value `json.loads` gives reads the same here: text keys
/// that never repeat, integers within i64, no float.
fn plain(value: &Canon) -> bool {
    match value {
        Canon::Null | Canon::Bool(_) | Canon::Str(_) => true,
        Canon::Int(n) => n.to_string().parse::<i64>().is_ok(),
        Canon::Float(_) | Canon::Date(_) | Canon::DateTime(_) => false,
        Canon::List(items) => items.iter().all(plain),
        Canon::Map(pairs) => {
            let mut seen: Vec<&str> = Vec::new();
            pairs.iter().all(|(k, v)| match k {
                Canon::Str(key) if !seen.contains(&key.as_str()) => {
                    seen.push(key);
                    plain(v)
                }
                _ => false,
            })
        }
    }
}

/// `value or {}` that Python then reads with `.get`: absent, falsy, or a map.
fn map_or_falsy(value: Option<&Canon>) -> bool {
    match value {
        None | Some(Canon::Map(_)) => true,
        Some(other) => !truthy(other),
    }
}

/// The text of `inbox.json` and `inbox.load()`'s items.
pub type InboxFile = (Option<String>, Vec<Canon>);

/// `inbox.load()`, with the shape checks every reader of the items relies on.
pub fn load(store: &Store, root: &Path) -> R<InboxFile> {
    let path = root.join("day/inbox.json");
    if std::fs::symlink_metadata(&path).is_ok_and(|meta| !meta.is_file()) {
        return Err(Stop::Refuse("an inbox that is not a plain file"));
    }
    let text = store.read_text(&path, None, true).map_err(store_error)?;
    let shape = Stop::Refuse("an inbox file of another shape");
    let items = match &text {
        None => Vec::new(),
        Some(body) => {
            let data = careerbrew_vault::json_yaml::json_read(body).map_err(|_| shape.clone())?;
            if !plain(&data) {
                return Err(shape);
            }
            match &data {
                Canon::Map(_) => match get(&data, "items") {
                    None => Vec::new(),
                    Some(Canon::List(items)) => items.clone(),
                    Some(_) => return Err(shape),
                },
                other if !truthy(other) => Vec::new(),
                _ => return Err(shape),
            }
        }
    };
    let mut ids = BTreeSet::new();
    for item in &items {
        let (Some(id), Some(status)) = (cstr(item, "id"), cstr(item, "status")) else {
            return Err(shape);
        };
        // `{i["id"]: i for i in load()}` keeps one item per id.
        if !ids.insert(id.to_owned())
            || !matches!(get(item, "kind"), None | Some(Canon::Str(_)))
            || !map_or_falsy(get(item, "data"))
            || (status == "expired" && !map_or_falsy(get(item, "expired")))
        {
            return Err(shape);
        }
    }
    Ok((text, items))
}

/// The text `store.write_json` writes for these items.
pub fn inbox_json(items: &[Canon]) -> R<String> {
    careerbrew_vault::json_yaml::json_write(&map(vec![("items", Canon::List(items.to_vec()))]))
        .map_err(|_| Stop::Refuse("an inbox this writer cannot encode"))
}

fn item_id(kind: &str, reference: &str) -> R<String> {
    let hex = digest(&[ctext(kind), ctext(reference)]).map_err(store_error)?;
    Ok(format!("{kind}-{}", head(&hex, 8)))
}

/// `inbox._offer(item)` on `items`: the new items and the status, with
/// `created_at` on a new item.
pub fn offer(
    items: &[Canon],
    item: &[(Canon, Canon)],
    id: &str,
    at: String,
) -> R<(Vec<Canon>, &'static str)> {
    let mut items = items.to_vec();
    let Some(pos) = items.iter().position(|i| cstr(i, "id") == Some(id)) else {
        let mut new = item.to_vec();
        new.push((ctext("status"), ctext("open")));
        new.push((ctext("created_at"), Canon::Str(at)));
        items.push(Canon::Map(new));
        return Ok((items, "new"));
    };
    if cstr(&items[pos], "status") != Some("open") {
        return Ok((items, "decided"));
    }
    for (key, value) in item {
        let Canon::Str(key) = key else {
            return Err(Stop::Refuse("a stored row that is not a map"));
        };
        set(&mut items[pos], key, value.clone())?;
    }
    Ok((items, "updated"))
}

/// A reviewed feed event that still needs the owner; `ask` as
/// `feed::open_asks` gives it.
pub fn feed_task_item(ask: &serde_json::Value) -> R<(String, Pairs)> {
    let word = |name: &str| ask[name].as_str().unwrap_or("");
    let id = item_id("feed-task", word("id"))?;
    let item = vec![
        (ctext("id"), ctext(&id)),
        (ctext("type"), ctext("proposal")),
        (ctext("kind"), ctext("feed-task")),
        (ctext("text"), ctext(word("title"))),
        (
            ctext("why"),
            ctext("The feed review marked this event as needing your attention."),
        ),
        (
            ctext("data"),
            map(vec![
                ("title", ctext(word("title"))),
                ("project", ctext(word("project"))),
                ("event", ctext(word("id"))),
            ]),
        ),
    ];
    Ok((id, item))
}

/// `inbox._feed_rule_item`: accept writes the rule to the feed rules.
pub fn feed_rule_item(found: &careerbrew_feed::feed::RuleProposal) -> R<(String, Pairs)> {
    let careerbrew_feed::feed::RuleProposal {
        kind,
        source,
        field,
        value,
        count,
    } = found;
    let id = item_id("feed-rule", &format!("{kind}:{source}:{field}:{value}"))?;
    let place = if *field == "channel" {
        format!("#{value}")
    } else {
        value.clone()
    };
    let (does, marked, sets) = if *kind == "not-ask" {
        ("as fyi, not asks", "not an ask", ("triage", ctext("fyi")))
    } else {
        ("as personal", "personal", ("personal", Canon::Bool(true)))
    };
    // `[`, `]`, `*` and `?` match only themselves.
    let mut pattern = String::new();
    for ch in value.chars() {
        if "[]*?".contains(ch) {
            pattern.extend(['[', ch, ']']);
        } else {
            pattern.push(ch);
        }
    }
    // `re.sub(r"[^a-z0-9-]+", "-", value.lower())`
    let mut slug = String::new();
    let mut gap = false;
    for ch in value.to_lowercase().chars() {
        if ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-' {
            slug.push(ch);
            gap = false;
        } else if !gap {
            slug.push('-');
            gap = true;
        }
    }
    let name: String = format!("{kind}-{field}-{slug}").chars().take(60).collect();
    let when = map(vec![("source", ctext(source)), (field, ctext(pattern))]);
    let item = vec![
        (ctext("id"), ctext(&id)),
        (ctext("type"), ctext("proposal")),
        (ctext("kind"), ctext("feed-rule")),
        (
            ctext("text"),
            ctext(format!("Treat {source} messages from {place} {does}")),
        ),
        (
            ctext("why"),
            ctext(format!("you marked {count} of them {marked}")),
        ),
        (
            ctext("data"),
            map(vec![
                (
                    "rule",
                    map(vec![("name", ctext(name)), ("when", when), sets]),
                ),
                ("where", ctext(&place)),
                ("source", ctext(source)),
            ]),
        ),
    ];
    Ok((id, item))
}

/// A Jira issue assigned to the owner that has no task in the plan.
/// `said` is the summary in the text, `titled` the one in the title.
pub fn assigned_ticket_item(
    key: &str,
    said: &str,
    titled: &str,
    terms: &[String],
) -> R<(String, Pairs)> {
    let id = item_id("new-task", key)?;
    let text = format!(
        "Add a task for {key}, assigned to you: {}",
        cut(&join_words(said), TEXT_MAX, terms)
    );
    let title = cut(&join_words(&format!("{key}: {titled}")), TEXT_MAX, terms);
    let why =
        format!("{key} is assigned to you in Jira and still open, but no task in Week tracks it");
    Ok((
        id.clone(),
        vec![
            (ctext("id"), ctext(id)),
            (ctext("type"), ctext("proposal")),
            (ctext("kind"), ctext("new-task")),
            (ctext("text"), ctext(text)),
            (ctext("why"), ctext(why)),
            (
                ctext("data"),
                map(vec![("title", ctext(title)), ("key", ctext(key))]),
            ),
        ],
    ))
}

/// `inbox._agent_task_item` for a task an agent added: its id and fields.
pub fn agent_task_item(tid: &str, title: &str, why: &str, terms: &[String]) -> R<(String, Pairs)> {
    proposed_task_item(tid, title, "agent", why, terms)
}

/// A saved plan proposal keeps the source that added it.
pub fn proposed_task_item(
    tid: &str,
    title: &str,
    source: &str,
    why: &str,
    terms: &[String],
) -> R<(String, Pairs)> {
    let who = if source == "agent" {
        "an agent"
    } else {
        source
    };
    let full = |text: &str| cut(&join_words(text), TEXT_MAX, terms);
    let why_full = match full(why) {
        why if why.is_empty() => "no reason given".to_owned(),
        why => why,
    };
    let id = item_id("agent-task", tid)?;
    let item = vec![
        (ctext("id"), ctext(&id)),
        (ctext("type"), ctext("proposal")),
        (ctext("kind"), ctext("agent-task")),
        (
            ctext("text"),
            ctext(format!(
                "Plan {tid}: {} (added by {source}: {why_full})",
                full(title)
            )),
        ),
        (ctext("why"), ctext(format!("{who} added it: {why_full}"))),
        (
            ctext("data"),
            map(vec![
                ("task", ctext(tid)),
                ("title", ctext(full(title))),
                ("source", ctext(source)),
                ("why", ctext(&why_full)),
            ]),
        ),
    ];
    Ok((id, item))
}

/// `inbox.suggest`'s row, and the id and fields of its inbox item
/// (`inbox._plugin_item`).
pub struct Suggestion {
    pub row: Canon,
    pub id: String,
    pub item: Pairs,
}

/// `inbox.suggest(plugin, what, why, accept, ref, task, link)` for an
/// installed plugin. `given` is in that order. Err holds the missing flags.
pub fn suggestion(
    plugin: &str,
    given: [&str; 6],
    at: &str,
    terms: &[String],
) -> R<std::result::Result<Suggestion, String>> {
    let [what, why, accept, reference, task, link] = given.map(join_words);
    let missing: Vec<&str> = [("--what", &what), ("--why", &why), ("--accept", &accept)]
        .into_iter()
        .filter(|(_, value)| value.is_empty())
        .map(|(name, _)| name)
        .collect();
    if !missing.is_empty() {
        return Ok(Err(missing.join(", ")));
    }
    let reference = cut(
        if reference.is_empty() {
            &what
        } else {
            &reference
        },
        120,
        terms,
    );
    let hidden = |text: &str, max| cut(text, max, terms);
    let (what, why, accept) = (hidden(&what, 200), hidden(&why, 300), hidden(&accept, 300));
    let (task, link) = (
        hidden(&task, 200),
        careerbrew_policy::outputs::uncut(&link, 300, terms),
    );
    let origin = format!("plugin:{plugin}");
    let data = vec![
        ("plugin", ctext(plugin)),
        ("ref", ctext(&reference)),
        ("what", ctext(&what)),
        ("accept", ctext(&accept)),
        ("task", ctext(&task)),
        ("link", ctext(&link)),
    ];
    let mut row = data.clone();
    row.extend([
        ("origin", ctext(&origin)),
        ("why", ctext(&why)),
        ("at", ctext(at)),
    ]);
    let row = map(row);
    let (id, item) = stored_plugin_item(&row)?;
    Ok(Ok(Suggestion { row, id, item }))
}

/// Rebuild the inbox item from the saved suggestion without altering its text.
pub fn stored_plugin_item(row: &Canon) -> R<(String, Pairs)> {
    let word = |name| cstr(row, name).ok_or(Stop::Refuse("invalid saved plugin suggestion"));
    let plugin = word("plugin")?;
    let reference = word("ref")?;
    let what = word("what")?;
    let origin = word("origin")?;
    let why = word("why")?;
    let data = ["plugin", "ref", "what", "accept", "task", "link"]
        .into_iter()
        .map(|key| (key, get(row, key).cloned().unwrap_or_else(|| ctext(""))))
        .collect();
    let id = item_id("plugin", &format!("{plugin}:{reference}"))?;
    let fields = vec![
        (ctext("id"), ctext(&id)),
        (ctext("type"), ctext("proposal")),
        (ctext("kind"), ctext("plugin")),
        (ctext("origin"), ctext(origin)),
        (
            ctext("text"),
            ctext(format!("{what} (suggested by plugin {plugin})")),
        ),
        (ctext("why"), ctext(why)),
        (ctext("data"), map(data)),
    ];
    Ok((id, fields))
}

// ---------- the read side ----------

/// Python passes these values through or prints them as they are, so only
/// text reads the same here.
fn plain_texts(item: &Canon) -> R<()> {
    let other = |value: Option<&Canon>| value.is_some_and(|v| !matches!(v, Canon::Str(_)));
    let data = get(item, "data");
    let field = |name: &str| data.and_then(|d| get(d, name));
    if other(get(item, "text")) || other(field("title")) || other(field("link")) {
        return Err(Stop::Refuse(
            "an inbox text, title or link that is not text",
        ));
    }
    Ok(())
}

/// `inbox.explain`: what a proposal is, why, and what each button changes.
pub fn explain(item: &Canon) -> R<Pairs> {
    plain_texts(item)?;
    let empty = Canon::Map(Vec::new());
    let d = get(item, "data").filter(|d| truthy(d)).unwrap_or(&empty);
    let opt = |name: &str| get(d, name);
    let has = |name: &str| opt(name).is_some_and(truthy);
    let show = |name: &str, default: &str| py_str(opt(name), default);
    let task = if has("title") && has("task") {
        format!("{} ({})", show("task", "")?, show("title", "")?)
    } else if has("task") {
        show("task", "")?
    } else {
        or_empty(opt("title"))?
    };
    let keep = "Nothing changes; this suggestion is hidden and does not come back.";
    let text = or_empty(get(item, "text"))?;
    let kind = cstr(item, "kind").unwrap_or("");
    let (what, accept, dismiss) = match kind {
        "task-done" => (
            format!("Mark task {task} done"),
            format!("Marks task {} done in Week without logging hours.", show("task", "None")?),
            format!("{keep} The task stays open."),
        ),
        "new-task" => (
            format!("New task: {}", show("title", "")?),
            "Adds this task to Week (priority 3, value 3, 1 hour, source: proposal), so the planner can schedule it.".to_owned(),
            format!("{keep} No task is added."),
        ),
        "agent-task" => (
            format!("Plan task {task}"),
            "Moves the task from proposed to open, so it shows in Week and the planner can schedule it.".to_owned(),
            "Sets the task to dismissed; it is never planned.".to_owned(),
        ),
        "source" => {
            let what = format!(
                "Add {} {} to project {}",
                show("kind", "None")?,
                show("ref", "None")?,
                show("project", "None")?
            );
            (
                if has("title") {
                    format!("{what}: {}", show("title", "")?)
                } else {
                    what
                },
                format!(
                    "Adds {} to the sources of project {}; its work then counts for that project.",
                    show("ref", "None")?,
                    show("project", "None")?
                ),
                format!("{keep} The project stays as it is."),
            )
        }
        GOAL => (
            format!("New goal: {} by {}", show("title", "")?, show("date", "")?),
            format!(
                "Adds it to your upcoming goals (Goals view), with {} minutes a day of practice.",
                show("minutes_per_day", "30")?
            ),
            format!("{keep} Your goals stay as they are."),
        ),
        "feed-task" => (
            show("title", "")?,
            "Adds this follow-up to Week as a task.".to_owned(),
            keep.to_owned(),
        ),
        "feed-rule" => {
            let rule = opt("rule").filter(|r| truthy(r));
            let effect = if rule.and_then(|r| cstr(r, "triage")) == Some("fyi") {
                "stop being asks"
            } else {
                "stay out of evidence, the day log, and the PM update"
            };
            (
                py_str(get(item, "text"), "")?,
                format!(
                    "Adds a rule to work/feed-rules.yaml (`careerbrew work feed rules` lists it) and triages the feed again: {} messages from {} {effect}.",
                    show("source", "None")?,
                    show("where", "None")?
                ),
                format!("{keep} Your feed rules stay as they are."),
            )
        }
        "plugin" => {
            let accept = show("accept", "")?;
            let does = if has("task") {
                format!(
                    "adds task \"{}\" to Week (priority 3, value 3, 1 hour), so the planner can schedule it.",
                    show("task", "")?
                )
            } else {
                format!(
                    "changes nothing else; plugin {} reads that you accepted it (`careerbrew day suggestions`).",
                    show("plugin", "None")?
                )
            };
            (
                show("what", "")?,
                format!("{}. careerbrew {does}", accept.trim_end_matches('.')),
                format!(
                    "{keep} Plugin {} reads that you dismissed it.",
                    show("plugin", "None")?
                ),
            )
        }
        _ => (
            text.clone(),
            "Applies the suggestion.".to_owned(),
            keep.to_owned(),
        ),
    };
    let why = get(item, "why")
        .filter(|v| truthy(v))
        .cloned()
        .unwrap_or_else(|| ctext(text));
    Ok(vec![
        (ctext("what"), ctext(what)),
        (ctext("why"), why),
        (ctext("accept"), ctext(accept)),
        (ctext("dismiss"), ctext(dismiss)),
    ])
}

/// `inbox.Context`: what `describe` reads once per list.
struct Context {
    ranked: Vec<serde_json::Value>,
    tasks: BTreeMap<String, Canon>,
    task_projects: BTreeMap<String, String>,
    jira: String,
    github: String,
    group_min: usize,
}

fn yaml(store: &Store, root: &Path, relative: &str) -> R<Canon> {
    let value = if relative == "work/projects.yaml" {
        careerbrew_projects::projects::read_document(store, root, true)
    } else {
        store.read_yaml(&root.join(relative), Canon::Null, true)
    }
    .map_err(store_error)?;
    Ok(if truthy(&value) {
        value
    } else {
        Canon::Map(Vec::new())
    })
}

fn list<'a>(value: &'a Canon, key: &str) -> R<&'a [Canon]> {
    match get(value, key) {
        None => Ok(&[]),
        Some(Canon::List(items)) => Ok(items),
        Some(other) if !truthy(other) => Ok(&[]),
        Some(_) => Err(Stop::Refuse("a data file of another shape")),
    }
}

/// `projects._load()`: the projects in their stored order.
fn projects_of(file: &Canon) -> R<Pairs> {
    match get(file, "projects") {
        Some(Canon::Map(pairs)) => Ok(pairs.clone()),
        Some(other) if truthy(other) => Err(Stop::Refuse("a projects file of another shape")),
        _ => Ok(Vec::new()),
    }
}

/// `priorities.is_web`: an http(s) address whose host `urlsplit` can name.
pub(crate) fn web(url: &str) -> R<bool> {
    // `urlsplit` drops these anywhere in the text.
    let url = url.trim().replace(['\t', '\r', '\n'], "");
    let Some((scheme, rest)) = url.split_once("://") else {
        return Ok(false);
    };
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return Ok(false);
    }
    let netloc = rest.split(['/', '?', '#']).next().unwrap_or("");
    // A character that reads as one of these after `NFKC` is a `ValueError`.
    let lookalike = |c: char| "／？＃＠：﹕﹖﹟﹫︓︖⁇⁈⁉℀℁℅℆︰⩴".contains(c);
    if netloc.chars().any(lookalike) || netloc.contains('[') != netloc.contains(']') {
        return Ok(false);
    }
    let host = netloc.rsplit_once('@').map_or(netloc, |(_, host)| host);
    let Some((before, bracketed)) = host.split_once('[') else {
        return Ok(!host.split(':').next().unwrap_or("").is_empty());
    };
    let Some((inside, after)) = bracketed.split_once(']') else {
        return Ok(false);
    };
    let address = inside.split('%').next().unwrap_or("");
    Ok(before.is_empty()
        && (after.is_empty() || after.starts_with(':'))
        && address.parse::<std::net::Ipv6Addr>().is_ok())
}

fn web_bases(store: &Store, root: &Path) -> R<(String, String)> {
    let mut rows = Vec::new();
    for (file, key) in [
        ("work/sources.yaml", "sources"),
        ("work/connectors.yaml", "connectors"),
    ] {
        rows.extend_from_slice(list(&yaml(store, root, file)?, key)?);
    }
    if careerbrew_setup::plugins::lock_path(root).exists() {
        rows = careerbrew_feed::sources::inventory(root)
            .map_err(|_| Stop::Refuse("an installed plugin source this reader cannot read"))?
            .iter()
            .map(careerbrew_setup::value::to_canon)
            .collect();
    }
    let (mut jira, mut github) = (String::new(), String::new());
    for c in &rows {
        match cstr(c, "kind") {
            Some("jira") if jira.is_empty() => {
                let base = or_empty(get(c, "base_url"))?;
                let base = base.trim_end_matches('/');
                jira = if base.contains("api.atlassian.com") {
                    String::new()
                } else {
                    base.to_owned()
                };
            }
            Some("github") if github.is_empty() => {
                let api = match or_empty(get(c, "api"))? {
                    api if api.is_empty() => "https://api.github.com".to_owned(),
                    api => api,
                };
                let api = api.trim_end_matches('/');
                github = if api == "https://api.github.com" {
                    "https://github.com".to_owned()
                } else {
                    api.strip_suffix("/api/v3").unwrap_or(api).to_owned()
                };
            }
            Some("gh") if github.is_empty() => {
                github = match or_empty(get(c, "host"))? {
                    host if host.is_empty() => "https://github.com".to_owned(),
                    host => format!("https://{host}"),
                };
            }
            _ => {}
        }
    }
    let keep = |base: String| -> R<String> { Ok(if web(&base)? { base } else { String::new() }) };
    Ok((keep(jira)?, keep(github)?))
}

fn group_min(store: &Store, root: &Path) -> R<usize> {
    match get(&yaml(store, root, "settings.yaml")?, "inbox_group_min") {
        None => Ok(3),
        Some(Canon::Int(n)) => n
            .to_string()
            .parse()
            .map_err(|_| Stop::Refuse("an inbox_group_min that is not a count")),
        Some(_) => Err(Stop::Refuse("an inbox_group_min that is not a count")),
    }
}

impl Context {
    fn new(store: &Store, root: &Path, staged: Option<&[Canon]>) -> R<Self> {
        let rank_error = Stop::Refuse("a project_priority setting this reader cannot read");
        let ranked = project_priority::entries(root).map_err(|_| rank_error.clone())?;
        if !project_priority::patterns_supported(&ranked) {
            return Err(rank_error);
        }
        let mut tasks = BTreeMap::new();
        let saved;
        let task_rows = match staged {
            Some(rows) => rows,
            None => {
                saved = yaml(store, root, "work/tasks.yaml")?;
                list(&saved, "tasks")?
            }
        };
        for task in task_rows {
            let id = cstr(task, "id").ok_or(Stop::Refuse("a task with no text id"))?;
            let Canon::Map(mut task) = task.clone() else {
                return Err(Stop::Refuse("a stored task that is not a map"));
            };
            migrate_task_link(&mut task, root)?;
            tasks.insert(id.to_owned(), Canon::Map(task));
        }
        let mut task_projects = BTreeMap::new();
        for (name, project) in projects_of(&yaml(store, root, "work/projects.yaml")?)? {
            let Canon::Str(name) = name else {
                return Err(Stop::Refuse("a projects file of another shape"));
            };
            for task in list(&project, "tasks")? {
                task_projects
                    .entry(py_str(Some(task), "")?)
                    .or_insert_with(|| name.clone());
            }
        }
        let (jira, github) = web_bases(store, root)?;
        Ok(Self {
            ranked,
            tasks,
            task_projects,
            jira,
            github,
            group_min: group_min(store, root)?,
        })
    }
}

/// `priorities.links`: (label, url) pairs.
fn links_of(task: &Canon) -> Vec<(String, String)> {
    let task = careerbrew_setup::value::from_canon(task);
    priorities::links(&task)
        .iter()
        .map(|x| {
            (
                careerbrew_setup::value::text(x.get("label")),
                careerbrew_setup::value::text(x.get("url")),
            )
        })
        .collect()
}

/// `inbox.describe`: where a proposal came from, its links, where Accept
/// lands it, and its project and rank.
fn describe(item: &Canon, ctx: &Context) -> R<Pairs> {
    let empty = Canon::Map(Vec::new());
    let d = get(item, "data").filter(|d| truthy(d)).unwrap_or(&empty);
    let kind = cstr(item, "kind").unwrap_or("");
    let mut links: Vec<(String, String)> = Vec::new();
    let add = |links: &mut Vec<(String, String)>, label: &str, url: &str| -> R<()> {
        if web(url)? && links.iter().all(|x| x.1 != url) {
            let label = if label.is_empty() { url } else { label };
            links.push((label.to_owned(), url.to_owned()));
        }
        Ok(())
    };
    let task_id = or_empty(get(d, "task"))?;
    let task = ctx.tasks.get(&task_id).unwrap_or(&empty);
    let mut repo = String::new();
    let (title, added_by) = match kind {
        "source" => {
            let reference = or_empty(get(d, "ref"))?;
            let rkind = cstr(d, "kind");
            if rkind == Some("tracker") && !ctx.jira.is_empty() {
                add(
                    &mut links,
                    &reference,
                    &format!("{}/browse/{reference}", ctx.jira),
                )?;
                if let Some(parent) = get(d, "parent").filter(|p| truthy(p)) {
                    let parent = py_str(Some(parent), "")?;
                    add(
                        &mut links,
                        &format!("{parent} (parent)"),
                        &format!("{}/browse/{parent}", ctx.jira),
                    )?;
                }
            } else if rkind == Some("repo") && !ctx.github.is_empty() && is_repo(&reference) {
                add(
                    &mut links,
                    &reference,
                    &format!("{}/{reference}", ctx.github),
                )?;
                repo = reference.clone();
            } else {
                add(&mut links, &reference, &reference)?;
            }
            let project = py_str(get(d, "project"), "None")?;
            (
                format!("{reference} {}", or_empty(get(d, "title"))?),
                if cstr(d, "via") == Some("memory") {
                    format!("careerbrew: project {project}'s memory file")
                } else {
                    format!("careerbrew: research on project {project}")
                },
            )
        }
        "new-task" => {
            let title = or_empty(get(d, "title"))?;
            let key = match or_empty(get(d, "key"))? {
                key if key.is_empty() => title.split(':').next().unwrap_or("").to_owned(),
                key => key,
            };
            if !ctx.jira.is_empty() && is_ticket(&key) {
                add(&mut links, &key, &format!("{}/browse/{key}", ctx.jira))?;
            }
            (
                title,
                "careerbrew: Jira, a ticket assigned to you".to_owned(),
            )
        }
        "agent-task" | "task-done" => {
            for (label, url) in links_of(task) {
                add(&mut links, &label, &url)?;
            }
            let title = match or_empty(get(task, "title"))? {
                t if t.is_empty() => or_empty(get(d, "title"))?,
                t => t,
            };
            let by = if kind == "task-done" {
                "careerbrew: work you shipped today".to_owned()
            } else {
                match py_str(get(d, "source"), "agent")? {
                    s if s == "agent" => "an agent".to_owned(),
                    s => s,
                }
            };
            (title, by)
        }
        "plugin" => {
            if let Some(link) = get(d, "link").filter(|l| truthy(l)) {
                for (label, url) in links_of(&map(vec![("links", Canon::List(vec![link.clone()]))]))
                {
                    add(&mut links, &label, &url)?;
                }
            }
            (
                or_empty(get(d, "what"))?,
                format!("plugin {}", py_str(get(d, "plugin"), "None")?),
            )
        }
        GOAL => (
            or_empty(get(d, "title"))?,
            "careerbrew: your promotion gaps".to_owned(),
        ),
        _ => (or_empty(get(item, "text"))?, "careerbrew".to_owned()),
    };
    if repo.is_empty() {
        repo = links
            .iter()
            .map(|x| project_priority::repo_of("", &x.1))
            .find(|r| !r.is_empty())
            .unwrap_or_default();
    }
    let project = match or_empty(get(d, "project"))? {
        p if p.is_empty() => ctx.task_projects.get(&task_id).cloned().unwrap_or_default(),
        p => p,
    };
    let ranked = if ctx.ranked.is_empty() {
        None
    } else {
        let urls = links
            .iter()
            .map(|x| x.1.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        let keys = project_priority::keys(&title, &repo, &urls, &project, &ctx.ranked);
        project_priority::matching(&keys, &ctx.ranked)
    };
    let lands = match kind {
        "feed-task" | "task-done" | "new-task" | "agent-task" => Some(("Week", "#/week")),
        "source" => Some(("Work: Projects", "#/work")),
        GOAL => Some(("Goals", "#/goals")),
        "plugin" if get(d, "task").is_some_and(truthy) => Some(("Week", "#/week")),
        _ => None,
    };
    let entry = |name: &str| ranked.as_ref().and_then(|r| r.get(name));
    let project = if project.is_empty() {
        careerbrew_setup::value::text(entry("name"))
    } else {
        project
    };
    Ok(vec![
        (ctext("added_by"), ctext(added_by)),
        (
            ctext("links"),
            Canon::List(
                links
                    .into_iter()
                    .map(|(label, url)| map(vec![("label", ctext(label)), ("url", ctext(url))]))
                    .collect(),
            ),
        ),
        (
            ctext("lands"),
            lands.map_or(Canon::Null, |(label, url)| {
                map(vec![("label", ctext(label)), ("url", ctext(url))])
            }),
        ),
        (ctext("project"), ctext(project)),
        (
            ctext("priority"),
            entry("rank")
                .and_then(serde_json::Value::as_i64)
                .map_or(Canon::Null, |n| Canon::Int(n.into())),
        ),
    ])
}

fn is_repo(value: &str) -> bool {
    let word = |part: &str| {
        !part.is_empty()
            && part
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | '-'))
    };
    value
        .split_once('/')
        .is_some_and(|(a, b)| word(a) && word(b))
}

fn is_ticket(value: &str) -> bool {
    Regex::new(r"^[A-Z][A-Z0-9]+-[0-9]+$").is_ok_and(|re| re.is_match(value))
}

/// `inbox._group_key`: alike proposals share it; None never groups.
fn group_key(row: &Canon) -> R<Option<Vec<Canon>>> {
    let empty = Canon::Map(Vec::new());
    let d = get(row, "data").filter(|d| truthy(d)).unwrap_or(&empty);
    let field = |name: &str| get(d, name).cloned().unwrap_or(Canon::Null);
    let kind = cstr(row, "kind").unwrap_or("");
    let first = |names: [&str; 2]| {
        get(d, names[0])
            .filter(|v| truthy(v))
            .or_else(|| get(d, names[1]))
    };
    let mut key = match kind {
        "source" => vec![ctext(kind), field("project"), field("kind")],
        "new-task" => {
            let value = or_empty(first(["key", "title"]))?;
            vec![ctext(kind), ctext(value.split('-').next().unwrap_or(""))]
        }
        "agent-task" => vec![
            ctext(kind),
            get(d, "source")
                .filter(|v| truthy(v))
                .cloned()
                .unwrap_or_else(|| ctext("agent")),
            get(d, "why")
                .filter(|v| truthy(v))
                .or_else(|| get(row, "why"))
                .cloned()
                .unwrap_or(Canon::Null),
        ],
        "plugin" => vec![ctext(kind), field("plugin"), field("accept")],
        _ => return Ok(None),
    };
    for name in ["project", "priority"] {
        key.push(get(row, name).cloned().unwrap_or(Canon::Null));
    }
    Ok(Some(key))
}

/// `signals._resets`: the decisions the owner had forgotten, by signal. An
/// empty file value is no reset.
pub fn signal_resets(store: &Store, root: &Path) -> R<Option<Canon>> {
    let text = store
        .read_text(&root.join("day/signal-resets.json"), None, true)
        .map_err(store_error)?;
    let Some(text) = text else { return Ok(None) };
    let data = careerbrew_vault::json_yaml::json_read(&text)
        .map_err(|_| Stop::Refuse("a signal-resets file that is not JSON"))?;
    let shape = Stop::Refuse("a signal-resets file of another shape");
    if !truthy(&data) {
        return Ok(None);
    }
    if !matches!(data, Canon::Map(_)) {
        return Err(shape);
    }
    match get(&data, "resets") {
        None => Ok(None),
        Some(resets @ Canon::Map(_)) => Ok(Some(resets.clone())),
        Some(_) => Err(shape),
    }
}

/// `inbox.open_items()` over the loaded items.
fn open_of(
    store: &Store,
    root: &Path,
    every: &[Canon],
    now: DateTime<Utc>,
    tasks: Option<&[Canon]>,
) -> R<Vec<Canon>> {
    let counts = signals::inbox_counts(every, signal_resets(store, root)?.as_ref(), now)?;
    let mut items = Vec::new();
    for item in every.iter().filter(|i| cstr(i, "status") == Some("open")) {
        let weight = signals::weight_of(counts.get(&signals::key(item)?));
        items.push((weight, item.clone()));
    }
    // Stable: with no decisions the order is unchanged.
    items.sort_by(|a, b| b.0.total_cmp(&a.0));
    let items: Vec<Canon> = items.into_iter().map(|(_, item)| item).collect();
    if items.iter().any(|i| cstr(i, "type").is_none()) {
        return Err(Stop::Refuse("an open inbox item with no type"));
    }
    if !items.iter().any(|i| cstr(i, "type") == Some("proposal")) {
        return Ok(items);
    }
    let ctx = Context::new(store, root, tasks)?;
    let mut out = Vec::new();
    let mut by_key: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for item in items {
        if cstr(&item, "type") != Some("proposal") {
            out.push(item);
            continue;
        }
        let extra: Pairs = explain(&item)?
            .into_iter()
            .chain(describe(&item, &ctx)?)
            .collect();
        let mut row = item;
        for (key, value) in extra {
            let Canon::Str(key) = key else { continue };
            set(&mut row, &key, value)?;
        }
        if let Some(key) = group_key(&row)? {
            let hex = digest(&key).map_err(store_error)?;
            by_key
                .entry(format!("grp-{}", head(&hex, 10)))
                .or_default()
                .push(out.len());
        }
        out.push(row);
    }
    for (id, rows) in by_key {
        if rows.len() >= ctx.group_min {
            for at in rows {
                set(&mut out[at], "group", ctext(&id))?;
            }
        }
    }
    Ok(out)
}

/// `inbox.open_items()`.
pub fn open_items(store: &Store, root: &Path, now: DateTime<Utc>) -> R<Vec<Canon>> {
    open_of(store, root, &load(store, root)?.1, now, None)
}

/// `inbox._group_row`.
fn group_row(id: &str, rows: &[&Canon]) -> R<Canon> {
    let first = rows[0];
    let n = rows.len();
    let empty = Canon::Map(Vec::new());
    let data = |row: &'_ Canon| get(row, "data").filter(|d| truthy(d)).cloned();
    let d = data(first).unwrap_or_else(|| empty.clone());
    let show = |name: &str| py_str(get(&d, name), "None");
    let kind = cstr(first, "kind").unwrap_or("");
    let (label, why, accept, dismiss) = match kind {
        "source" => {
            let project = show("project")?;
            let mut parents = BTreeSet::new();
            for row in rows {
                let parent = data(row);
                parents.insert(or_empty(parent.as_ref().and_then(|p| get(p, "parent")))?);
            }
            let why = match parents.iter().next() {
                Some(parent) if parents.len() == 1 && !parent.is_empty() => {
                    format!("each is a child of {parent}, which project {project} already follows")
                }
                _ => format!("research on project {project} found each one linked to its sources"),
            };
            (
                format!("Add {n} {}s to project {project}", show("kind")?),
                why,
                format!("Adds all {n} to the sources of project {project}; their work then counts for {project}."),
                format!("Hides all {n}; they do not come back. Project {project} stays as it is."),
            )
        }
        "new-task" => {
            let value = or_empty(
                get(&d, "key")
                    .filter(|v| truthy(v))
                    .or_else(|| get(&d, "title")),
            )?;
            let prefix = value.split('-').next().unwrap_or("").to_owned();
            (
                format!("Add {n} tasks for {prefix} tickets assigned to you"),
                "each ticket is assigned to you in Jira and still open, but no task in Week tracks it".to_owned(),
                format!("Adds {n} tasks to Week (priority 3, value 3, 1 hour each, source: proposal), so the planner can schedule them."),
                format!("Hides all {n}; they do not come back. No task is added."),
            )
        }
        "agent-task" => {
            let who = match py_str(get(&d, "source"), "agent")? {
                s if s == "agent" => "an agent".to_owned(),
                s => s,
            };
            let why = match get(&d, "why").filter(|v| truthy(v)) {
                Some(why) => py_str(Some(why), "")?,
                None => "no reason given".to_owned(),
            };
            (
                format!("Plan {n} tasks {who} added"),
                format!("{who} added them: {why}"),
                format!("Moves all {n} tasks from proposed to open, so they show in Week and the planner can schedule them."),
                format!("Sets all {n} tasks to dismissed; they are never planned."),
            )
        }
        _ => {
            let plugin = show("plugin")?;
            let tasks = rows
                .iter()
                .filter(|r| data(r).is_some_and(|d| get(&d, "task").is_some_and(truthy)))
                .count();
            let accepted = or_empty(get(&d, "accept"))?;
            let does = if tasks > 0 {
                format!(" careerbrew adds {tasks} task(s) to Week (priority 3, value 3, 1 hour).")
            } else {
                format!(" careerbrew changes nothing else; plugin {plugin} reads that you accepted them.")
            };
            (
                format!("{n} suggestions from plugin {plugin}"),
                format!("plugin {plugin} suggests each one; Review each shows each one's reason"),
                format!("For each of the {n}: {}.{does}", accepted.trim_end_matches('.')),
                format!("Hides all {n}; they do not come back. Plugin {plugin} reads that you dismissed them."),
            )
        }
    };
    // `_common_links`: the first row's links that every row holds.
    let urls = |row: &Canon| -> R<BTreeSet<String>> {
        Ok(list(row, "links")?
            .iter()
            .filter_map(|x| cstr(x, "url").map(str::to_owned))
            .collect())
    };
    let mut common = urls(first)?;
    for row in &rows[1..] {
        let other = urls(row)?;
        common.retain(|url| other.contains(url));
    }
    let links = list(first, "links")?
        .iter()
        .filter(|x| cstr(x, "url").is_some_and(|url| common.contains(url)))
        .cloned()
        .collect();
    let mut created = Vec::new();
    for row in rows {
        created.push(or_empty(get(row, "created_at"))?);
    }
    let of = |name: &str, default: Canon| get(first, name).cloned().unwrap_or(default);
    Ok(map(vec![
        ("id", ctext(id)),
        ("kind", ctext(kind)),
        ("count", Canon::Int((n as i64).into())),
        ("label", ctext(label)),
        ("why", ctext(why)),
        ("accept", ctext(accept)),
        ("dismiss", ctext(dismiss)),
        ("added_by", of("added_by", ctext(""))),
        ("links", Canon::List(links)),
        ("lands", of("lands", Canon::Null)),
        ("project", of("project", ctext(""))),
        ("priority", of("priority", Canon::Null)),
        (
            "created_at",
            ctext(created.into_iter().min().unwrap_or_default()),
        ),
        ("ids", Canon::List(rows.iter().map(|r| of_id(r)).collect())),
    ]))
}

fn of_id(row: &Canon) -> Canon {
    get(row, "id").cloned().unwrap_or(Canon::Null)
}

/// `inbox.groups(items)`: one row per group, in the items' order.
pub fn groups(items: &[Canon]) -> R<Vec<Canon>> {
    let mut by: Vec<(&str, Vec<&Canon>)> = Vec::new();
    for item in items {
        let Some(group) = cstr(item, "group").filter(|g| !g.is_empty()) else {
            continue;
        };
        match by.iter_mut().find(|(id, _)| *id == group) {
            Some((_, rows)) => rows.push(item),
            None => by.push((group, vec![item])),
        }
    }
    by.iter().map(|(id, rows)| group_row(id, rows)).collect()
}

/// `inbox.expired_items()`: newest first, at most `EXPIRED_SHOWN`.
pub fn expired_items(items: &[Canon]) -> R<Vec<Canon>> {
    let mut rows = Vec::new();
    for item in items
        .iter()
        .filter(|i| cstr(i, "status") == Some("expired"))
    {
        let at = match get(item, "expired") {
            Some(expired) => or_empty(get(expired, "at"))?,
            None => String::new(),
        };
        rows.push((at, item));
    }
    rows.sort_by(|a, b| b.0.cmp(&a.0));
    rows.into_iter()
        .take(EXPIRED_SHOWN)
        .map(|(_, item)| {
            let mut row = item.clone();
            for (key, value) in explain(item)? {
                let Canon::Str(key) = key else { continue };
                set(&mut row, &key, value)?;
            }
            Ok(row)
        })
        .collect()
}

/// The open items and their groups over `every`, so a caller can build the
/// view before it saves them.
pub fn open_view(
    store: &Store,
    root: &Path,
    every: &[Canon],
    now: DateTime<Utc>,
) -> R<(Vec<Canon>, Vec<Canon>)> {
    let items = open_of(store, root, every, now, None)?;
    let grouped = groups(&items)?;
    Ok((items, grouped))
}

/// `inbox.view()`: open items, their groups, and the expired suggestions.
pub fn view(store: &Store, root: &Path, now: DateTime<Utc>) -> R<Canon> {
    let every = load(store, root)?.1;
    view_rows(store, root, &every, now)
}

/// Build the same inbox view from rows a caller has already loaded or changed.
pub fn view_rows(store: &Store, root: &Path, every: &[Canon], now: DateTime<Utc>) -> R<Canon> {
    let (items, grouped) = open_view(store, root, every, now)?;
    Ok(map(vec![
        ("inbox", Canon::List(items)),
        ("groups", Canon::List(grouped)),
        ("expired", Canon::List(expired_items(every)?)),
    ]))
}

// ---------- the write side ----------

/// One event field, as `events.clean` keeps it.
#[derive(Debug, Clone, PartialEq)]
pub enum Field {
    Text(String),
    Int(usize),
}

/// The kind of a failed store write.
fn write_kind(error: StoreError) -> ErrorKind {
    match error {
        StoreError::Io(error) => error.kind(),
        _ => ErrorKind::Other,
    }
}

/// A changed record file: its path, new text and event name.
type Record = (PathBuf, String, &'static str);

/// An event `Plan::commit` emits.
#[derive(Debug, Clone)]
pub struct Event {
    pub name: &'static str,
    pub fields: Vec<(&'static str, Field)>,
}

fn event(name: &'static str, fields: Vec<(&'static str, &str)>) -> Event {
    Event {
        name,
        fields: fields
            .into_iter()
            .map(|(k, v)| (k, Field::Text(v.to_owned())))
            .collect(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Action<'a> {
    Accept,
    AcceptNotification,
    AcceptWeb,
    Dismiss,
    Reopen,
    Answer(&'a str),
}

/// `projects.add_source` for an accepted source, from a caller that reads
/// references as Python does. It changes the projects map or raises.
pub type AddSource = fn(&mut Pairs, &str, &str, &str) -> R<()>;

struct FeedEdit {
    rules: String,
    rows: Vec<Canon>,
    texts: Option<(String, String)>,
}

const FEED_RULES: &str = "work/feed-rules.yaml";

/// The store reader, or PyYAML's reader for YAML it refuses, such as a merge
/// key. None leaves the file to Python.
fn rules_yaml(text: &str) -> Option<Canon> {
    careerbrew_vault::json_yaml::yaml_read(text)
        .ok()
        .or_else(|| careerbrew_vault::pyyaml_read::read_json_like(text))
}

fn prepend_feed_rule(rule: &Canon, old: &str, original: Vec<Canon>) -> Option<String> {
    let mut rules = Vec::with_capacity(original.len() + 1);
    rules.push(rule.clone());
    rules.extend(original);
    let candidate = |lines: &[&str], index: usize| {
        let next = lines[index + 1..]
            .iter()
            .find(|line| line.trim_start().starts_with("- "))?;
        let padding = &next[..next.len() - next.trim_start().len()];
        // Python writes this file with `allow_unicode` off.
        let new = pyyaml::safe_dump_ascii_width(&Canon::List(vec![rule.clone()]), 80)?;
        let inserted = new
            .split_inclusive('\n')
            .map(|line| format!("{padding}{line}"))
            .collect::<String>();
        let proposed = [
            lines[..=index].concat(),
            inserted,
            lines[index + 1..].concat(),
        ]
        .concat();
        let parsed = rules_yaml(&proposed)?;
        let Canon::List(values) = get(&parsed, "rules")? else {
            return None;
        };
        (values.len() == rules.len() && values.first() == Some(rule)).then_some(proposed)
    };
    let lines = old.split_inclusive('\n').collect::<Vec<_>>();
    if let Some(kept) = lines
        .iter()
        .position(|line| line.trim_end() == "rules:")
        .and_then(|index| candidate(&lines, index))
    {
        return Some(kept);
    }
    // Python writes anchors when it dumps a file with shared values, so only
    // Python rewrites a whole file that the store reader refuses.
    careerbrew_vault::json_yaml::yaml_read(old).ok()?;
    pyyaml::safe_dump_ascii_width(&map(vec![("rules", Canon::List(rules))]), 80)
}

/// The new state of one decision, built under the data locks.
pub struct Plan<'s> {
    store: &'s Store<'s>,
    root: PathBuf,
    /// `calendar.now()` as `isoformat(timespec="seconds")`.
    now: String,
    items: Vec<Canon>,
    tasks: Option<Vec<Canon>>,
    projects: Option<Pairs>,
    evidence: Vec<Canon>,
    feed_edit: Option<FeedEdit>,
    goal: Option<Canon>,
    pub events: Vec<Event>,
    locks: Vec<(PathBuf, careerbrew_vault::lock::Held)>,
    tasks_changed: bool,
    projects_changed: bool,
    /// A new text file the decision creates before it saves a record.
    note: Option<(PathBuf, String)>,
    source_rule: Option<AddSource>,
}

impl<'s> Plan<'s> {
    fn open(store: &'s Store<'s>, root: &Path) -> R<Self> {
        let mut plan = Plan {
            store,
            root: root.to_path_buf(),
            now: String::new(),
            items: Vec::new(),
            tasks: None,
            projects: None,
            evidence: Vec::new(),
            feed_edit: None,
            goal: None,
            events: Vec::new(),
            locks: Vec::new(),
            tasks_changed: false,
            projects_changed: false,
            note: None,
            source_rule: None,
        };
        plan.lock(root.join("day/inbox.lock"))?;
        plan.items = load(store, root)?.1;
        Ok(plan)
    }

    fn lock(&mut self, path: PathBuf) -> R<()> {
        if self.locks.iter().any(|(held, _)| *held == path) {
            return Ok(());
        }
        if std::fs::symlink_metadata(&path).is_ok_and(|meta| !meta.is_file()) {
            return Err(Stop::Refuse("a lock path that is not a plain file"));
        }
        let file = careerbrew_vault::lock::hold_exact(&path)
            .map_err(|_| Stop::Refuse("a data lock this process cannot take"))?;
        self.locks.push((path, file));
        Ok(())
    }

    /// `priorities.load()` under the tasks lock.
    fn tasks(&mut self) -> R<&mut Vec<Canon>> {
        self.load_tasks(false)
    }

    fn load_tasks(&mut self, allow_inline: bool) -> R<&mut Vec<Canon>> {
        if self.tasks.is_none() {
            let path = self.root.join("work/tasks.yaml");
            self.lock(careerbrew_vault::lock::lock_path(&path))?;
            let shape = Stop::Refuse("a tasks file that careerbrew did not write as it is");
            let tasks = match self
                .store
                .read_text(&path, None, true)
                .map_err(store_error)?
            {
                None => Vec::new(),
                Some(raw) => {
                    let value =
                        careerbrew_vault::json_yaml::yaml_read(&raw).map_err(|_| shape.clone())?;
                    let dumped = pyyaml::safe_dump(&value).ok_or_else(|| shape.clone())?;
                    if dumped != raw {
                        // Competency answers also accept inline task maps when
                        // normalization preserves the complete task document.
                        let read = careerbrew_vault::pyyaml_read::read;
                        if !allow_inline
                            || !raw.starts_with("tasks:\n- {")
                            || raw.contains('#')
                            || !careerbrew_vault::json_yaml::plain_document(&raw, &value)
                            || !matches!(&value, Canon::Map(fields) if fields.len() == 1)
                            || read(&raw).ok().as_ref() != Some(&value)
                            || read(&dumped).ok().as_ref() != Some(&value)
                        {
                            return Err(shape);
                        }
                    }
                    if let Some(message) = priorities::wrong_shape(&value, &raw) {
                        return Err(Stop::Raise {
                            class: "ValueError",
                            message,
                        });
                    }
                    let mut tasks = list(&value, "tasks")?.to_vec();
                    for task in &mut tasks {
                        if cstr(task, "id").is_none() {
                            return Err(shape);
                        }
                        let Canon::Map(task) = task else {
                            return Err(shape);
                        };
                        migrate_task_link(task, &self.root)?;
                    }
                    tasks
                }
            };
            self.tasks = Some(tasks);
        }
        Ok(self.tasks.as_mut().expect("loaded tasks"))
    }

    fn projects(&mut self) -> R<&mut Pairs> {
        if self.projects.is_none() {
            let path = self.root.join("work/projects.yaml");
            self.lock(careerbrew_vault::lock::lock_path(&path))?;
            let every = projects_of(&yaml(self.store, &self.root, "work/projects.yaml")?)?;
            self.projects = Some(every);
        }
        Ok(self.projects.as_mut().expect("loaded projects"))
    }

    /// `_find`: the position of an open item.
    fn find(&self, id: &str) -> R<usize> {
        match self.items.iter().position(|i| cstr(i, "id") == Some(id)) {
            Some(at) => match cstr(&self.items[at], "status") {
                Some("open") => plain_texts(&self.items[at]).map(|()| at),
                status => inbox_error(format!("{id} is already {}", status.unwrap_or(""))),
            },
            None => inbox_error(format!("unknown item {id} (see `careerbrew day inbox`)")),
        }
    }

    /// `priorities.add` as the inbox calls it (priority 3, value 3, 1 hour).
    fn add_task(&mut self, title: Canon, why: &str, link: Option<String>) -> R<()> {
        let now = self.now.clone();
        let terms = self.terms()?;
        let links: Vec<(String, String)> = match link {
            Some(link) => {
                let link = priorities::parse_link_with_terms(&link, &terms);
                let field = |k: &str| careerbrew_setup::value::text(link.get(k));
                vec![(field("label"), field("url"))]
            }
            None => Vec::new(),
        };
        let links: Vec<_> = links.into_iter().filter(|x| !x.1.is_empty()).collect();
        let mut web_links = 0;
        for (_, url) in &links {
            web_links += usize::from(web(url)?);
        }
        let tasks = self.tasks()?;
        let ids = tasks.iter().filter_map(|t| cstr(t, "id"));
        let id = priorities::next_id(ids).ok_or(Stop::Refuse("a task number too large"))?;
        tasks.push(map(vec![
            ("id", ctext(id)),
            ("title", title),
            ("impact", Canon::Int(3i64.into())),
            ("urgency", Canon::Int(3i64.into())),
            ("estimate_h", Canon::Float(1.0)),
            ("competencies", Canon::List(Vec::new())),
            ("due", Canon::Null),
            ("status", ctext("open")),
            ("source", ctext("proposal")),
            ("added_at", ctext(now)),
            ("why", ctext(cut(why.trim(), 300, &terms))),
            (
                "links",
                Canon::List(
                    links
                        .iter()
                        .map(|(label, url)| map(vec![("label", ctext(label)), ("url", ctext(url))]))
                        .collect(),
                ),
            ),
        ]));
        self.tasks_changed = true;
        self.events.push(Event {
            name: "work.task",
            fields: vec![
                ("links", Field::Int(links.len())),
                ("source_kind", Field::Text("proposal".into())),
                ("status", Field::Text("open".into())),
                ("story", Field::Text("us-70".into())),
                ("web_links", Field::Int(web_links)),
            ],
        });
        Ok(())
    }

    /// `_set_task_status`: only a proposed task moves; the file is saved
    /// either way.
    fn set_task_status(&mut self, id: &str, status: &str) -> R<()> {
        for task in self.tasks()? {
            if cstr(task, "id") == Some(id) && cstr(task, "status") == Some("proposed") {
                set(task, "status", ctext(status))?;
            }
        }
        self.tasks_changed = true;
        Ok(())
    }

    /// The title of a task before this decision waits for the tasks lock.
    fn title_on_disk(&self, id: &str) -> R<Option<String>> {
        let path = self.root.join("work/tasks.yaml");
        let Some(raw) = self
            .store
            .read_text(&path, None, true)
            .map_err(store_error)?
        else {
            return Ok(None);
        };
        // A file this cannot read is refused under the lock.
        let Ok(value) = careerbrew_vault::json_yaml::yaml_read(&raw) else {
            return Ok(None);
        };
        Ok(list(&value, "tasks")
            .ok()
            .and_then(|tasks| tasks.iter().find(|t| cstr(t, "id") == Some(id)))
            .and_then(|task| cstr(task, "title"))
            .map(str::to_owned))
    }

    /// `priorities.done(id, None)`.
    fn task_done(&mut self, id: &str, seen_title: Option<&str>) -> R<()> {
        let now = self.now.clone();
        let task = self
            .tasks()?
            .iter_mut()
            .find(|t| cstr(t, "id") == Some(id))
            // Python's `KeyError`, printed with its quotes.
            .ok_or_else(|| Stop::Raise {
                class: "KeyError",
                message: format!("'unknown task {id} (see `careerbrew work plan`)'"),
            })?;
        if seen_title.is_some_and(|seen| cstr(task, "title") != Some(seen)) {
            return Err(Stop::Raise {
                class: "InboxChanged",
                message: "the task changed while this request waited; reload Today and review the suggestion again".into(),
            });
        }
        if cstr(task, "status") == Some("done") {
            return Err(Stop::Raise {
                class: "ValueError",
                message: format!("task {id} is already done"),
            });
        }
        set(task, "status", ctext("done"))?;
        remove(task, "actual_h");
        set(task, "done_at", ctext(now))?;
        self.tasks_changed = true;
        Ok(())
    }

    /// `projects.add_source`, for references `_source_ref` leaves as they
    /// are, in a file `normalize_sources` leaves as it is. `skip_known` is the
    /// accept path, which does nothing for a source added by hand meanwhile.
    fn add_source(&mut self, name: &str, kind: &str, reference: &str, skip_known: bool) -> R<()> {
        const KINDS: [&str; 6] = ["doc", "tracker", "repo", "chat", "memory", "url"];
        if let Some(add) = self.source_rule {
            // Python looks for the saved source before it locks the file.
            let peeked;
            let saved = match &self.projects {
                Some(every) => every,
                None => {
                    peeked = projects_of(&yaml(self.store, &self.root, "work/projects.yaml")?)?;
                    &peeked
                }
            };
            let known = saved
                .iter()
                .find(|(k, _)| matches!(k, Canon::Str(k) if k == name))
                .map(|(_, project)| list(project, "sources"))
                .transpose()?
                .is_some_and(|sources| {
                    sources.iter().any(|source| {
                        cstr(source, "kind") == Some(kind) && cstr(source, "ref") == Some(reference)
                    })
                });
            if !known || !skip_known {
                add(self.projects()?, name, kind, reference)?;
                self.projects_changed = true;
                self.events.push(event(
                    "work.project",
                    vec![("action", "source"), ("status", "ok")],
                ));
            }
            return Ok(());
        }
        let unusual = Stop::Refuse("a project source that Python rewrites first");
        // A link of one kind given as another: Python rejects it by name.
        let wrong = wrong_kind(kind, reference);
        if !KINDS.contains(&kind) || !(wrong.is_some() || stable_ref(kind, reference)) {
            return Err(unusual);
        }
        let every = self.projects()?;
        for (_, project) in every.iter() {
            let mut seen = BTreeSet::new();
            for source in list(project, "sources")? {
                let (Some(k), Some(r)) = (cstr(source, "kind"), cstr(source, "ref")) else {
                    return Err(unusual);
                };
                let kept =
                    matches!(get(source, "reference"), Some(Canon::Bool(true))) && k != "tracker";
                if !(kept || stable_ref(k, r)) || !seen.insert((k, r)) {
                    return Err(unusual);
                }
            }
        }
        let same =
            |row: &Canon| cstr(row, "kind") == Some(kind) && cstr(row, "ref") == Some(reference);
        let at = every
            .iter()
            .position(|(k, _)| matches!(k, Canon::Str(k) if k == name));
        let known = match at {
            Some(at) => list(&every[at].1, "sources")?.iter().any(same),
            None => false,
        };
        if known && skip_known {
            return Ok(());
        }
        if let Some(detected) = wrong {
            return Err(Stop::Raise {
                class: "ProjectError",
                message: format!(
                    "source link has kind {detected}, not {kind}; use work project source <name> {detected} <ref>"
                ),
            });
        }
        if known {
            return Err(Stop::Raise {
                class: "ProjectError",
                message: format!("{kind} {reference} is already a source of {name}"),
            });
        }
        let Some(at) = at else {
            let mut have: Vec<&str> = every
                .iter()
                .filter_map(|(k, _)| match k {
                    Canon::Str(k) => Some(k.as_str()),
                    _ => None,
                })
                .collect();
            have.sort_unstable();
            let have = if have.is_empty() {
                "none yet".to_owned()
            } else {
                have.join(", ")
            };
            return Err(Stop::Raise {
                class: "ProjectError",
                message: format!(
                    "unknown project {name} (fix: `careerbrew work project add {name}`; have: {have})"
                ),
            });
        };
        let project = &mut every[at].1;
        let mut sources = list(project, "sources")?.to_vec();
        if get(project, "sources").is_none() {
            return Err(unusual);
        }
        sources.push(map(vec![
            ("kind", ctext(kind)),
            ("ref", ctext(reference)),
            ("checked_at", Canon::Null),
            ("status", ctext("")),
        ]));
        let proposed = list(project, "proposed")?
            .iter()
            .filter(|x| !same(x))
            .cloned()
            .collect();
        set(project, "sources", Canon::List(sources))?;
        set(project, "proposed", Canon::List(proposed))?;
        self.projects_changed = true;
        self.events.push(event(
            "work.project",
            vec![("action", "source"), ("status", "ok")],
        ));
        Ok(())
    }

    fn data(&self, at: usize) -> R<Canon> {
        match get(&self.items[at], "data") {
            Some(data @ Canon::Map(_)) => Ok(data.clone()),
            _ => Err(Stop::Refuse("an inbox item with no data")),
        }
    }

    /// The proposal names the rendered ask, not just its source event.
    fn accept_feed_task(&mut self, data: &Canon, why: &str) -> R<()> {
        let unsupported = Stop::Refuse("a feed task with no saved event, title, project or reason");
        let (Some(event), Some(title), Some(project)) = (
            cstr(data, "event"),
            cstr(data, "title"),
            cstr(data, "project"),
        ) else {
            return Err(unsupported);
        };
        if crate::strip(why).is_empty() || crate::strip(why) != why.trim() {
            return Err(unsupported);
        }
        use careerbrew_feed::feed;
        let root = self.root.clone();
        let current = || -> R<()> {
            let asks = feed::open_asks(&root, None, false)
                .map_err(|_| Stop::Refuse("the current feed asks cannot be read"))?;
            let ask = asks
                .iter()
                .find(|row| row["id"] == event && row.get("agent_analysis").is_some());
            if ask.is_none_or(|row| row["title"] != title || row["project"] != project) {
                return inbox_error(
                    "feed analysis changed; refresh suggestions before accepting".to_owned(),
                );
            }
            Ok(())
        };
        // Python takes no lock here, so a refusal leaves no new lock file.
        // Under the lock the ask is read again, before the task is added.
        current()?;
        // The first feed write makes the lock file, and Python's accept
        // makes none, so hold it only when a writer has made it.
        let lock = feed::feed_dir(&root).join(".lock");
        if std::fs::symlink_metadata(&lock).is_ok() {
            self.lock(lock)?;
            current()?;
        }
        self.add_task(ctext(title), why, None)
    }

    fn accept_feed_rule(&mut self, data: &Canon) -> R<()> {
        use careerbrew_feed::feed;
        let refused = || Stop::Refuse("the feed rule or its saved feed cannot be read");
        let rule = get(data, "rule")
            .filter(|value| matches!(value, Canon::Map(_)))
            .ok_or_else(refused)?;
        let path = self.root.join(FEED_RULES);
        // The Inbox lock already keeps a second rule writer out.
        let old = self
            .store
            .read_text(&path, Some(""), false)
            .map_err(store_error)?
            .ok_or_else(refused)?;
        let initial = rules_yaml(&old).ok_or_else(refused)?;
        let own = list(&initial, "rules")?;
        let value = careerbrew_setup::value::from_canon;
        let validated =
            feed::rules_from(&own.iter().map(value).collect::<Vec<_>>()).map_err(|_| refused())?;
        // Keep the owner's field order: a JSON value would sort the keys.
        let mut normalized = own.to_vec();
        for (stored, checked) in normalized.iter_mut().zip(&validated) {
            if get(stored, "when").is_none() {
                set(stored, "when", map(Vec::new()))?;
            }
            let name = checked["name"].as_str().ok_or_else(refused)?;
            set(stored, "name", ctext(name))?;
        }
        let rules = prepend_feed_rule(rule, &old, normalized).ok_or_else(refused)?;
        let parsed = rules_yaml(&rules).ok_or_else(refused)?;
        let effective = feed::rules_from(
            &list(&parsed, "rules")?
                .iter()
                .map(value)
                .collect::<Vec<_>>(),
        )
        .map_err(|_| refused())?;
        // Taken only now: a rules file that goes to Python leaves no new lock.
        self.lock(feed::feed_dir(&self.root).join(".lock"))?;
        self.lock(careerbrew_vault::lock::lock_path(&feed::events_path(
            &self.root,
        )))?;
        let retriage = feed::prepare_retriage(&self.root, &effective).map_err(|_| refused())?;
        let canon = careerbrew_setup::value::to_canon;
        let rows = retriage.rows().iter().map(canon).collect::<Vec<_>>();
        let encode = |rows: &[Canon]| {
            rows.iter()
                .map(careerbrew_vault::json_yaml::json_line)
                .collect::<Result<String, _>>()
                .map_err(|_| refused())
        };
        let texts = if retriage.changed == 0 {
            None
        } else {
            let originals = retriage.originals().iter().map(canon).collect::<Vec<_>>();
            Some((encode(&rows)?, encode(&originals)?))
        };
        self.feed_edit = Some(FeedEdit { rules, rows, texts });
        self.events.push(Event {
            name: "work.feed.retriage",
            fields: vec![
                ("status", Field::Text("ok".into())),
                ("count", Field::Int(retriage.seen)),
                ("changed", Field::Int(retriage.changed)),
            ],
        });
        Ok(())
    }

    fn accept(&mut self, id: &str, action: Action<'_>) -> R<()> {
        let web = action == Action::AcceptWeb;
        let at = self.find(id)?;
        if cstr(&self.items[at], "type") != Some("proposal") {
            return inbox_error(format!(
                "{id} is a question: answer it with `careerbrew day answer {id} \"...\"`"
            ));
        }
        let d = self.data(at)?;
        let need = |name: &str| {
            cstr(&d, name)
                .map(str::to_owned)
                .ok_or(Stop::Refuse("an inbox item with a missing field"))
        };
        let kind = cstr(&self.items[at], "kind").unwrap_or("").to_owned();
        match kind.as_str() {
            GOAL if web => self.goal = Some(d),
            GOAL => {
                return inbox_error(
                    "goal suggestions are approved in the web app only (careerbrew, then the Today view)"
                        .to_owned(),
                )
            }
            "feed-task" => {
                let why = py_str(get(&self.items[at], "why"), "")?;
                self.accept_feed_task(&d, &why)?;
            }
            "feed-rule" => self.accept_feed_rule(&d)?,
            "task-done" => {
                let id = need("task")?;
                let seen = self.title_on_disk(&id)?;
                self.task_done(&id, seen.as_deref())?;
            }
            "new-task" => self.add_task(ctext(need("title")?), "a ticket assigned to you", None)?,
            "agent-task" => self.set_task_status(&need("task")?, "open")?,
            "source" => {
                let (name, kind, reference) = (need("project")?, need("kind")?, need("ref")?);
                self.add_source(&name, &kind, &reference, true)?;
            }
            "plugin" if get(&d, "task").is_some_and(truthy) => {
                let why = format!(
                    "plugin {}: {}",
                    need("plugin")?,
                    py_str(get(&self.items[at], "why"), "")?
                );
                let link = match or_empty(get(&d, "link"))? {
                    link if link.is_empty() => None,
                    link => Some(link),
                };
                self.add_task(ctext(need("task")?), &why, link)?;
            }
            _ => {}
        }
        self.decided(at, "accepted")?;
        self.events
            .push(event("day.inbox.accept", vec![("status", "ok")]));
        Ok(())
    }

    fn dismiss(&mut self, id: &str) -> R<()> {
        let at = self.find(id)?;
        if cstr(&self.items[at], "kind") == Some("agent-task") {
            let d = self.data(at)?;
            let task =
                cstr(&d, "task").ok_or(Stop::Refuse("an inbox item with a missing field"))?;
            self.set_task_status(task, "dismissed")?;
        }
        self.decided(at, "dismissed")
    }

    fn decided(&mut self, at: usize, status: &str) -> R<()> {
        let now = self.now.clone();
        set(&mut self.items[at], "status", ctext(status))?;
        set(&mut self.items[at], "decided_at", ctext(now))
    }

    fn reopen(&mut self, id: &str) -> R<()> {
        let Some(at) = self.items.iter().position(|i| cstr(i, "id") == Some(id)) else {
            return inbox_error(format!("unknown item {id} (see `careerbrew day inbox`)"));
        };
        let status = cstr(&self.items[at], "status").unwrap_or("");
        if status != "expired" {
            return inbox_error(format!(
                "{id} is {status}: only a suggestion careerbrew hid as done elsewhere comes back"
            ));
        }
        set(&mut self.items[at], "status", ctext("open"))?;
        set(&mut self.items[at], "keep", Canon::Bool(true))?;
        remove(&mut self.items[at], "expired");
        remove(&mut self.items[at], "maybe_done");
        self.events.push(event(
            "day.inbox.reopen",
            vec![("status", "ok"), ("story", "us-74")],
        ));
        Ok(())
    }

    fn answer(&mut self, id: &str, text: &str) -> R<()> {
        let text = join_words(text);
        let at = self.find(id)?;
        if cstr(&self.items[at], "type") != Some("question") {
            return inbox_error(format!("{id} is a proposal: accept or dismiss it"));
        }
        let d = self.data(at)?;
        let need = |name: &str| {
            cstr(&d, name)
                .map(str::to_owned)
                .ok_or(Stop::Refuse("an inbox item with a missing field"))
        };
        let kind = cstr(&self.items[at], "kind").unwrap_or("").to_owned();
        match kind.as_str() {
            "impact" => self.note(&need("title")?, &cut(&text, 300, &self.terms()?))?,
            "project" => self.add_source(&text, &need("kind")?, &need("ref")?, false)?,
            "competency" => self.competencies(&need("task")?, &text)?,
            "memory" => self.set_memory(&need("project")?, &text)?,
            _ => {}
        }
        self.decided(at, "answered")?;
        self.events
            .push(event("day.inbox.answer", vec![("status", "ok")]));
        Ok(())
    }

    /// `evidence.note(title, [], impact=...)`.
    /// The private terms a saved text is cut with.
    fn terms(&self) -> R<Vec<String>> {
        careerbrew_setup::redaction::terms_for_print(&self.root).map_err(|message| Stop::Raise {
            class: "ValueError",
            message,
        })
    }

    fn note(&mut self, title: &str, impact: &str) -> R<()> {
        let id = digest(&[ctext(title), ctext(&self.now)]).map_err(store_error)?;
        let tags: BTreeSet<String> = careerbrew_career::evidence::tags_for(title)
            .into_iter()
            .collect();
        self.evidence.push(map(vec![
            ("id", ctext(format!("note:{id}"))),
            ("kind", ctext("note")),
            ("title", ctext(title)),
            ("impact", ctext(impact)),
            ("at", ctext(&self.now)),
            ("tags", Canon::List(tags.into_iter().map(ctext).collect())),
            ("origin", ctext("user")),
        ]));
        self.events.push(event("work.note", vec![("status", "ok")]));
        Ok(())
    }

    fn competencies(&mut self, task: &str, text: &str) -> R<()> {
        let ids: Vec<&str> = text
            .split(',')
            .map(crate::strip)
            .filter(|c| !c.is_empty())
            .collect();
        let settings = yaml(self.store, &self.root, "settings.yaml")?;
        let mut settings = careerbrew_setup::value::from_canon(&settings);
        careerbrew_setup::team_settings::under_saved(&self.root, &mut settings)
            .map_err(|_| Stop::Refuse("unreadable team settings"))?;
        let ladder = match settings.get("ladder") {
            None => "generic-swe".to_owned(),
            Some(serde_json::Value::String(ladder)) => ladder.clone(),
            Some(_) => return Err(Stop::Refuse("a ladder setting that is not text")),
        };
        let ladders = careerbrew_career::promo::ladders()
            .map_err(|_| Stop::Refuse("a ladder file this reader cannot read"))?;
        let known: BTreeSet<&str> = ladders
            .get(&ladder)
            .and_then(|l| l.get("competencies"))
            .and_then(serde_json::Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|c| c.get("id").and_then(serde_json::Value::as_str))
            .collect();
        let bad: Vec<&str> = ids
            .iter()
            .filter(|c| !known.contains(**c))
            .copied()
            .collect();
        if !bad.is_empty() {
            // Python prints the list's `repr`.
            let bad: Vec<String> = bad.iter().map(|c| (*c).to_owned()).collect();
            return inbox_error(format!(
                "unknown competencies {}; use {}",
                careerbrew_career::py::list_repr(&bad),
                known.into_iter().collect::<Vec<_>>().join(", ")
            ));
        }
        let ids = Canon::List(ids.into_iter().map(ctext).collect());
        for row in self.load_tasks(true)? {
            if cstr(row, "id") == Some(task) {
                set(row, "competencies", ids.clone())?;
            }
        }
        self.tasks_changed = true;
        Ok(())
    }

    /// `projects.set_memory`: a folder gets a research log inside it, and an
    /// agent memory index is refused.
    fn set_memory(&mut self, name: &str, memory: &str) -> R<()> {
        // Python loads the projects, checks the path, then looks up the name.
        self.projects()?;
        let under_home = match memory.strip_prefix('~') {
            Some(rest) if rest.is_empty() || rest.starts_with('/') => {
                let home = std::env::var("HOME")
                    .map_err(|_| Stop::Refuse("a `~` answer with no home folder"))?;
                Some(format!("{home}{rest}"))
            }
            Some(_) => return Err(Stop::Refuse("another account's `~` folder")),
            None => None,
        };
        // `Path(...)` drops `./` and doubled slashes.
        let path: PathBuf = Path::new(under_home.as_deref().unwrap_or(memory))
            .components()
            .filter(|part| !matches!(part, std::path::Component::CurDir))
            .collect();
        let log_name = format!("{name}-research-log.md");
        let shown = |path: PathBuf| {
            path.to_str()
                .map(str::to_owned)
                .ok_or(Stop::Refuse("a memory path that is not text"))
        };
        if path.file_name().is_some_and(|n| n == "MEMORY.md") {
            let log = path.parent().unwrap_or(Path::new("")).join(&log_name);
            let log = shown(log)?;
            return Err(Stop::Raise {
                class: "ProjectError",
                message: format!(
                    "{memory} is an agent memory index; notes would bloat it (fix: use {log}, and add this one line to the index: - [{name} research log]({log_name}) \u{2014} dated notes from careerbrew)"
                ),
            });
        }
        let stored = if memory.ends_with('/') || path.is_dir() {
            let log = path.join(&log_name);
            if !log.exists() {
                let text = format!(
                    "# {name} research log\n\nDated notes written by careerbrew (work project absorb and checkup).\n"
                );
                self.note = Some((log.clone(), text));
            }
            shown(log)?
        } else {
            memory.to_owned()
        };
        let every = self.projects()?;
        if let Some(project) = every
            .iter_mut()
            .find(|(k, _)| matches!(k, Canon::Str(k) if k == name))
        {
            set(&mut project.1, "memory", ctext(stored))?;
            self.projects_changed = true;
            return Ok(());
        }
        let mut have = every
            .iter()
            .filter_map(|(k, _)| match k {
                Canon::Str(k) => Some(k.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>();
        have.sort_unstable();
        let have = if have.is_empty() {
            "none yet".to_owned()
        } else {
            have.join(", ")
        };
        // Python has made the research log by the time it misses the project.
        if let Some((path, text)) = self.note.take() {
            path.parent()
                .map_or(Ok(()), std::fs::create_dir_all)
                .ok()
                .and_then(|()| self.store.write_text(&path, &text).ok())
                .ok_or_else(|| Stop::Raise {
                    class: "OSError",
                    message: format!("cannot write the research log {}", path.display()),
                })?;
        }
        Err(Stop::Raise {
            class: "ProjectError",
            message: format!(
                "unknown project {name} (fix: `careerbrew work project add {name}`; have: {have})"
            ),
        })
    }

    /// Every changed file's new text, then the inbox's.
    #[allow(clippy::type_complexity)]
    fn texts(&self) -> R<(Vec<Record>, String)> {
        let dump = |value: Canon| {
            pyyaml::safe_dump(&value).ok_or(Stop::Refuse("a value this YAML writer cannot write"))
        };
        let mut files = Vec::new();
        if let Some((path, text)) = &self.note {
            files.push((path.clone(), text.clone(), ""));
        }
        if let Some(tasks) = self.tasks.as_ref().filter(|_| self.tasks_changed) {
            let text = dump(map(vec![("tasks", Canon::List(tasks.clone()))]))?;
            files.push((self.root.join("work/tasks.yaml"), text, "work.task"));
        }
        if let Some(every) = self.projects.as_ref().filter(|_| self.projects_changed) {
            let text = dump(map(vec![("projects", Canon::Map(every.clone()))]))?;
            files.push((self.root.join("work/projects.yaml"), text, "work.project"));
        }
        Ok((files, inbox_json(&self.items)?))
    }

    /// Writes every changed file, the inbox last, and hands each event to
    /// `emit` as Python orders them: a record's own event before the inbox is
    /// saved, the decision's after. Every new text is built before the first
    /// write. An error after this starts must not go to Python.
    pub fn commit(&mut self, emit: &mut dyn FnMut(&Event)) -> R<Result<(), ErrorKind>> {
        let (files, inbox) = self.texts()?;
        Ok(self.write(&files, &inbox, emit))
    }

    fn write(
        &mut self,
        files: &[Record],
        inbox: &str,
        emit: &mut dyn FnMut(&Event),
    ) -> Result<(), ErrorKind> {
        let (after, mut before): (Vec<_>, Vec<_>) = std::mem::take(&mut self.events)
            .into_iter()
            .partition(|event| event.name.starts_with("day.inbox."));
        let mut saved = |name: &str, emit: &mut dyn FnMut(&Event)| {
            before.retain(|event| {
                if event.name == name {
                    emit(event);
                }
                event.name != name
            });
        };
        for (path, text, name) in files {
            if let Some(folder) = path.parent() {
                std::fs::create_dir_all(folder).map_err(|error| error.kind())?;
            }
            self.store.write_text(path, text).map_err(write_kind)?;
            saved(name, emit);
        }
        if let Some(feed) = &self.feed_edit {
            use careerbrew_feed::feed::{events_path, originals_path};
            let rules_path = self.root.join(FEED_RULES);
            if let Some((events, originals)) = &feed.texts {
                self.store
                    .write_text_pair(
                        (&rules_path, &feed.rules),
                        (&events_path(&self.root), events),
                    )
                    .map_err(write_kind)?;
                self.store
                    .write_text_if_changed(&originals_path(&self.root), originals)
                    .map_err(write_kind)?;
            } else {
                self.store
                    .write_text(&rules_path, &feed.rules)
                    .map_err(write_kind)?;
            }
            saved("work.feed.retriage", emit);
        }
        if !self.evidence.is_empty() {
            self.store
                .append_jsonl(&self.root.join("work/evidence.jsonl"), &self.evidence)
                .map_err(write_kind)?;
            saved("work.note", emit);
        }
        before.iter().for_each(&mut *emit);
        self.store
            .write_text(&self.root.join("day/inbox.json"), inbox)
            .map_err(write_kind)?;
        after.iter().for_each(emit);
        self.forget_changes();
        Ok(())
    }

    fn forget_changes(&mut self) {
        self.tasks_changed = false;
        self.projects_changed = false;
        self.note = None;
        self.evidence.clear();
        self.feed_edit = None;
        self.goal = None;
        self.events.clear();
    }

    /// Drops every change in memory and reads the inbox again; the locks stay.
    fn restart(&mut self) -> R<()> {
        self.forget_changes();
        self.tasks = None;
        self.projects = None;
        self.items = load(self.store, &self.root)?.1;
        Ok(())
    }

    fn mark_group(&mut self, group: &str, members: &[String]) -> R<()> {
        let stamp = format!("{group}@{}", self.decision_stamp());
        for item in &mut self.items {
            let member = cstr(item, "id").is_some_and(|id| members.iter().any(|m| m == id));
            if member && matches!(cstr(item, "status"), Some("accepted" | "dismissed")) {
                set(item, "decided_group", ctext(&stamp))?;
            }
        }
        Ok(())
    }

    /// One member of a group: what failed for it, or `None` when it was
    /// decided.
    fn member(&mut self, id: &str, accept: bool) -> R<Option<String>> {
        let done = if accept {
            self.accept(id, Action::Accept)
        } else {
            self.dismiss(id)
        };
        match done {
            Ok(()) => Ok(None),
            Err(Stop::Raise { message, .. }) => Ok(Some(message)),
            Err(refusal) => Err(refusal),
        }
    }

    /// The decided item.
    /// All inbox rows after the decision, before commit.
    pub fn items(&self) -> &[Canon] {
        &self.items
    }

    /// Task records in the pending decision, still under the task lock.
    pub fn updated_tasks(&self) -> Option<&[Canon]> {
        self.tasks.as_deref().filter(|_| self.tasks_changed)
    }

    /// The goal proposal to save under the Goals queue lock before commit.
    pub fn accepted_goal(&self) -> Option<&Canon> {
        self.goal.as_ref()
    }

    /// The feed rows after applying a staged rule.
    pub fn updated_feed(&self) -> Option<&[Canon]> {
        self.feed_edit.as_ref().map(|edit| edit.rows.as_slice())
    }

    /// Build the Inbox view from the staged decisions and tasks under their locks.
    pub fn preview(&self, now: DateTime<Utc>) -> R<Canon> {
        let items = open_of(
            self.store,
            &self.root,
            &self.items,
            now,
            self.updated_tasks(),
        )?;
        Ok(map(vec![
            ("groups", Canon::List(groups(&items)?)),
            ("inbox", Canon::List(items)),
            ("expired", Canon::List(expired_items(&self.items)?)),
        ]))
    }

    /// The project file this decision would write, while its lock is held.
    pub fn updated_projects(&self) -> Option<Canon> {
        self.projects
            .as_ref()
            .filter(|_| self.projects_changed)
            .map(|projects| map(vec![("projects", Canon::Map(projects.clone()))]))
    }

    pub fn decision_stamp(&self) -> &str {
        &self.now
    }

    pub fn item(&self, id: &str) -> Option<&Canon> {
        self.items.iter().find(|i| cstr(i, "id") == Some(id))
    }
}

/// The kind `research.detect` reads in a plain `https` link, when the link
/// cannot be a source of `kind`: a `/browse/KEY-1` path is a tracker on any
/// host, else `github.com/owner/name` is a repository.
fn wrong_kind(kind: &str, reference: &str) -> Option<&'static str> {
    let link = Regex::new(r"^https://([A-Za-z0-9.-]+)(/[A-Za-z0-9_./-]*)$").ok()?;
    let found = link.captures(reference)?;
    let (host, path) = (found.get(1)?.as_str(), found.get(2)?.as_str());
    if path.starts_with("/pages/") {
        return None;
    }
    let detected = if Regex::new(r"/browse/[A-Z][A-Z0-9]+-[0-9]+")
        .ok()?
        .is_match(path)
    {
        "tracker"
    } else if host == "github.com" && path[1..].split('/').filter(|p| !p.is_empty()).count() == 2 {
        "repo"
    } else {
        return None;
    };
    (matches!(kind, "tracker" | "repo" | "chat" | "doc") && kind != detected).then_some(detected)
}

/// True when `projects._source_ref(kind, ref)` surely returns `ref`.
fn stable_ref(kind: &str, reference: &str) -> bool {
    if reference != reference.trim() {
        return false;
    }
    if kind == "memory" {
        return true;
    }
    if reference.contains("://") {
        // Only a plain web address outside the hosts `detect` rewrites.
        return kind == "url" && !reference.contains("github") && !reference.contains("/browse/");
    }
    match kind {
        "chat" => !Regex::new(r"^#[CGD][A-Z0-9]+$").is_ok_and(|re| re.is_match(reference)),
        "doc" => !reference.starts_with('~') && !Path::new(reference).is_file(),
        _ => true,
    }
}

/// `inbox.accept`, `dismiss`, `reopen` or `answer` (the owner in a terminal,
/// not the web app). The returned plan is not written yet: see `commit`.
pub fn decide<'s>(
    store: &'s Store<'s>,
    root: &Path,
    now: &str,
    id: &str,
    action: Action<'_>,
) -> R<Plan<'s>> {
    decide_checked(store, root, || Ok(now.to_owned()), id, action, |_| Ok(()))
}

/// Decide against the locked inbox after the caller checks the current item.
pub fn decide_checked<'s>(
    store: &'s Store<'s>,
    root: &Path,
    clock: impl FnOnce() -> R<String>,
    id: &str,
    action: Action<'_>,
    check: impl FnOnce(Option<&Canon>) -> R<()>,
) -> R<Plan<'s>> {
    decide_with_sources(store, root, clock, id, action, check, None)
}

/// `decide_checked` that adds an accepted source with the caller's rule.
pub fn decide_with_sources<'s>(
    store: &'s Store<'s>,
    root: &Path,
    clock: impl FnOnce() -> R<String>,
    id: &str,
    action: Action<'_>,
    check: impl FnOnce(Option<&Canon>) -> R<()>,
    source_rule: Option<AddSource>,
) -> R<Plan<'s>> {
    // Python checks an empty answer before it takes the inbox lock.
    if matches!(action, Action::Answer(text) if join_words(text).is_empty()) {
        return inbox_error("give an answer".to_owned());
    }
    let mut plan = Plan::open(store, root)?;
    plan.source_rule = source_rule;
    check(plan.item(id))?;
    plan.now = clock()?;
    match action {
        Action::Accept | Action::AcceptNotification | Action::AcceptWeb => {
            plan.accept(id, action)?
        }
        Action::Dismiss => plan.dismiss(id)?,
        Action::Reopen => plan.reopen(id)?,
        Action::Answer(text) => plan.answer(id, text)?,
    }
    Ok(plan)
}

/// What `decide_group` did.
#[derive(Debug, Default)]
pub struct Group {
    pub decided: usize,
    /// The kind of the group's rows.
    pub kind: String,
    /// (id, error).
    pub failed: Vec<(String, String)>,
    pub left: usize,
}

/// Compare membership, ignoring display order. Only ids reach the CLI.
pub fn group_change(shown: &[String], members: &[String]) -> Option<String> {
    let before: BTreeSet<_> = shown.iter().map(String::as_str).collect();
    let after: BTreeSet<_> = members.iter().map(String::as_str).collect();
    if before == after && shown.len() == members.len() {
        return None;
    }
    let added = after.difference(&before).copied().collect::<Vec<_>>();
    let removed = before.difference(&after).copied().collect::<Vec<_>>();
    Some(format!(
        " (added [{}], removed [{}])",
        added.join(", "),
        removed.join(", ")
    ))
}

/// `inbox.decide_group(group, action, ids=shown)`, written: each decided
/// member is saved, and its events handed to `emit`, before the next.
#[allow(clippy::too_many_arguments)]
pub fn decide_group<'s>(
    store: &'s Store<'s>,
    root: &Path,
    now: &str,
    utc: DateTime<Utc>,
    group: &str,
    accept: bool,
    shown: &[String],
    emit: &mut dyn FnMut(&Event),
    source_rule: Option<AddSource>,
) -> R<(Group, Result<(), ErrorKind>)> {
    decide_group_checked(
        store,
        root,
        || Ok((now.to_owned(), utc)),
        group,
        accept,
        shown,
        |members| {
            if let Some(change) = group_change(shown, members) {
                let action = if accept { "accept" } else { "dismiss" };
                return Err(Stop::Raise {
                    class: "GroupChanged",
                    message: format!(
                        "not done: group {group} changed{change}; look again (careerbrew day {action}-all {group})"
                    ),
                });
            }
            Ok(())
        },
        |_| Ok(()),
        |_| Ok(()),
        emit,
        source_rule,
    )
}

/// Decide the confirmed group members after the caller checks them under the lock.
#[allow(clippy::too_many_arguments)]
pub fn decide_group_checked<'s>(
    store: &'s Store<'s>,
    root: &Path,
    clock: impl FnOnce() -> R<(String, DateTime<Utc>)>,
    group: &str,
    accept: bool,
    shown: &[String],
    check_members: impl FnOnce(&[String]) -> R<()>,
    check: impl FnOnce(&[&Canon]) -> R<()>,
    validate: impl FnOnce(&Plan<'_>) -> R<()>,
    emit: &mut dyn FnMut(&Event),
    source_rule: Option<AddSource>,
) -> R<(Group, Result<(), ErrorKind>)> {
    let mut plan = Plan::open(store, root)?;
    plan.source_rule = source_rule;
    let (now, utc) = clock()?;
    plan.now = now;
    let mut members = Vec::new();
    let mut kinds = Vec::new();
    for item in open_of(store, root, &plan.items, utc, None)? {
        if cstr(&item, "group") != Some(group) {
            continue;
        }
        let id = cstr(&item, "id").unwrap_or("").to_owned();
        kinds.push((id.clone(), cstr(&item, "kind").unwrap_or("").to_owned()));
        members.push(id);
    }
    check_members(&members)?;
    if members.is_empty() {
        return inbox_error(format!(
            "unknown group {group} (see `careerbrew day inbox`)"
        ));
    }
    let mut result = Group {
        left: members.iter().filter(|id| !shown.contains(id)).count(),
        ..Group::default()
    };
    members.retain(|id| shown.contains(id));
    let kind = kinds
        .into_iter()
        .find_map(|(id, kind)| members.contains(&id).then_some(kind))
        .unwrap_or_default();
    result.kind.clone_from(&kind);
    if members.is_empty() {
        let count = shown.iter().collect::<BTreeSet<_>>().len();
        return inbox_error(format!(
            "none of the {count} suggestions you confirmed is still open in group {group}: look again (careerbrew day inbox)"
        ));
    }
    // A decided row no longer needs a check. Still check open rows the owner
    // confirmed, including ones that now belong to another group.
    let current = shown
        .iter()
        .filter_map(|id| plan.item(id))
        .filter(|item| cstr(item, "status") == Some("open"))
        .collect::<Vec<_>>();
    check(&current)?;
    // A first pass in memory, so that every refusal comes before any write.
    for id in &members {
        plan.member(id, accept)?;
    }
    plan.mark_group(group, &members)?;
    validate(&plan)?;
    plan.texts()?;
    plan.restart()?;
    // Then one member at a time, saved before the next, as Python does.
    for id in &members {
        match plan.member(id, accept)? {
            Some(error) => result.failed.push((id.clone(), error)),
            None => {
                result.decided += 1;
                if let Err(kind) = plan.commit(emit)? {
                    return Ok((result, Err(kind)));
                }
            }
        }
    }
    plan.mark_group(group, &members)?;
    plan.events.push(Event {
        name: "day.inbox.group",
        fields: vec![
            (
                "action",
                Field::Text(if accept { "accept" } else { "dismiss" }.into()),
            ),
            ("failed", Field::Int(result.failed.len())),
            ("items", Field::Int(result.decided)),
            ("source_kind", Field::Text(kind)),
            (
                "status",
                Field::Text(
                    if result.failed.is_empty() {
                        "ok"
                    } else {
                        "partial"
                    }
                    .into(),
                ),
            ),
            ("story", Field::Text("us-74".into())),
        ],
    });
    let saved = plan.commit(emit)?;
    Ok((result, saved))
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINK: &str = "https://example.com/browse/SYN-1";

    #[test]
    fn a_browse_link_is_a_tracker_on_any_host() {
        let github = "https://github.com/browse/SYN-1";
        for reference in [LINK, github] {
            for kind in ["doc", "chat", "repo"] {
                assert_eq!(wrong_kind(kind, reference), Some("tracker"), "{kind}");
            }
            for kind in ["tracker", "url", "memory"] {
                assert_eq!(wrong_kind(kind, reference), None, "{kind}");
            }
        }
        let repo = "https://github.com/acme/tool";
        assert_eq!(wrong_kind("tracker", repo), Some("repo"));
        assert_eq!(wrong_kind("repo", repo), None);
        assert_eq!(wrong_kind("doc", "https://github.com/pages/tool"), None);
    }

    /// The error of answering a project question for a `doc` link that the
    /// project already keeps.
    #[test]
    fn the_wrong_kind_is_named_before_a_known_source() {
        let home = tempfile::tempdir().unwrap();
        let root = home.path();
        std::fs::create_dir_all(root.join("work")).unwrap();
        std::fs::create_dir_all(root.join("day")).unwrap();
        std::fs::write(
            root.join("work/projects.yaml"),
            format!("projects:\n  synth:\n    sources:\n    - kind: doc\n      ref: {LINK}\n      reference: true\n"),
        )
        .unwrap();
        std::fs::write(
            root.join("day/inbox.json"),
            format!(r#"{{"items": [{{"id": "q", "type": "question", "kind": "project", "status": "open", "data": {{"kind": "doc", "ref": "{LINK}"}}}}]}}"#),
        )
        .unwrap();
        let keys = |_: bool| -> Result<String, StoreError> { panic!("no key is read") };
        let store = Store::new(root, false, &keys);
        let stop = decide(
            &store,
            root,
            "2026-11-20T09:00:00+00:00",
            "q",
            Action::Answer("synth"),
        )
        .map(|_| ())
        .unwrap_err();
        let Stop::Raise { message, .. } = stop else {
            panic!("refused: {stop:?}");
        };
        assert_eq!(
            message,
            "source link has kind tracker, not doc; use work project source <name> tracker <ref>"
        );
    }
}
