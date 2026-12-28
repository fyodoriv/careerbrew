//! The detail rows of the day log and the PM line from `day/log.py`
//! (#1073): `_done_detail`, `_priority_of`, `_plan_detail`, `_why` and
//! `_line`, with `work/priorities.py` `links` and `web_url` as Python
//! reads them. No state: each call reads only its arguments. `ranked` is
//! `project_priority.entries()` and `of` is `projects.task_projects()`.
use crate::{field, log_parts, pm_text, strip, text, truthy, value_error, words, Result};
use careerbrew_career::py::{self, Re};
use careerbrew_career::py_str;
use careerbrew_projects::project_priority;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

pub const NO_IMPACT: &str = "no impact recorded yet (careerbrew work impact)";
const URL_MAX: usize = 300;

/// `is_web(url)`: an http(s) address with a host.
fn is_web(url: &str) -> bool {
    let url = strip(url)
        .trim_start_matches(|c| c <= ' ')
        .replace(['\t', '\r', '\n'], "");
    let Some((scheme, rest)) = url.split_once(':') else {
        return false;
    };
    let Some(rest) = rest.strip_prefix("//") else {
        return false;
    };
    let netloc = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = netloc.rsplit('@').next().unwrap_or_default();
    let host = match host.split_once('[') {
        Some((before, literal)) => {
            let Some((address, _)) = literal.split_once(']') else {
                return false;
            };
            let ip = address.split('%').next().unwrap_or_default();
            if !before.is_empty() || ip.parse::<std::net::Ipv6Addr>().is_err() {
                return false;
            }
            address
        }
        None if host.contains(']') => return false,
        None => host.split(':').next().unwrap_or_default(),
    };
    matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https") && !host.is_empty()
}

/// The url of each link in `links(t)`.
fn link_urls(task: &Value) -> Vec<String> {
    let links = field(task, "links").and_then(Value::as_array);
    links
        .into_iter()
        .flatten()
        .map(|raw| {
            let Some(raw) = raw.as_str() else {
                return py::take(&text(field(raw, "url")), URL_MAX);
            };
            let value = words(raw).join(" ");
            if !is_web(&value) {
                if let Some((label, rest)) = value.split_once('=') {
                    if !strip(label).is_empty() && is_web(rest) {
                        return py::take(strip(rest), URL_MAX);
                    }
                }
            }
            py::take(&value, URL_MAX)
        })
        .filter(|url| !strip(url).is_empty())
        .collect()
}

/// `priorities.web_url(t)`: the task's first web link, or "".
pub fn web_url(task: &Value) -> String {
    link_urls(task)
        .into_iter()
        .find(|url| is_web(url))
        .unwrap_or_default()
}

fn name_of(hit: Option<Value>) -> String {
    hit.map(|entry| text(field(&entry, "name")))
        .unwrap_or_default()
}

/// `_priority_of(t, of, ranked)`: the ranked project of a task, or "".
pub fn priority_of(task: &Value, of: &Map<String, Value>, ranked: &[Value]) -> String {
    let urls = link_urls(task);
    let repo = urls
        .iter()
        .map(|url| project_priority::repo_of("", url))
        .find(|repo| !repo.is_empty())
        .unwrap_or_default();
    let project = text(of.get(&py_str(field(task, "id"))));
    let keys = project_priority::keys(
        &text(field(task, "title")),
        &repo,
        &urls.join(" "),
        &project,
        ranked,
    );
    name_of(project_priority::matching(&keys, ranked))
}

/// `str(row.get(key, default))`.
fn or_default(row: &Value, key: &str, default: &str) -> String {
    field(row, key).map_or_else(|| default.to_owned(), |value| py_str(Some(value)))
}

/// `row.get(key, "")`: the stored value itself.
fn kept(row: &Value, key: &str) -> Value {
    field(row, key).cloned().unwrap_or_else(|| json!(""))
}

/// `_done_detail(r, title, links, ranked)`: why a Done row is there.
pub fn done_detail(
    row: &Value,
    title: &str,
    links: &BTreeMap<String, String>,
    ranked: &[Value],
) -> Value {
    let rid = or_default(row, "id", "");
    let url = links.get(&rid).cloned().unwrap_or_default();
    let repo = project_priority::repo_of(&rid, &url);
    let keys = project_priority::keys(title, &repo, &url, "", ranked);
    let project = name_of(project_priority::matching(&keys, ranked));
    let kind = or_default(row, "kind", "item");
    let mut why = format!(
        "Found by the {} source as a {kind}",
        or_default(row, "source", "watcher")
    );
    if field(row, "origin").is_some_and(|origin| origin != "user") {
        why.push_str(&format!(" (from {})", py_str(field(row, "origin"))));
    }
    why.push('.');
    let mut out = json!({
        "title": title,
        "kind": kept(row, "kind"),
        "url": url,
        "repo": repo,
        "project": project,
        "why": why,
        "related": log_parts::refs(&[title, &rid]),
        "history": [{"at": or_default(row, "at", ""), "event": format!("{kind} recorded")}],
    });
    if ["draft", "isDraft"]
        .iter()
        .any(|key| field(row, key) == Some(&Value::Bool(true)))
    {
        out["draft"] = json!(true);
    }
    for key in ["state", "merged_at"] {
        if let Some(value) = field(row, key) {
            out[key] = value.clone();
        }
    }
    for key in ["led", "recurring"] {
        if truthy(field(row, key)) {
            out[key] = json!(true);
        }
    }
    out
}

/// `_plan_detail(t, of, reason, ranked)`: why a Plan row is there. An error
/// means Python raises, or the id is not text and Python must answer: it
/// keeps the ids 1 and "1" apart.
pub fn plan_detail(
    task: &Value,
    of: &Map<String, Value>,
    reason: &str,
    ranked: &[Value],
) -> Result<Value> {
    let id = match field(task, "id") {
        None => "",
        Some(Value::String(id)) => id,
        Some(_) => return Err(value_error("a task id that is not text")),
    };
    if ["title", "why"]
        .iter()
        .any(|key| field(task, key).is_some_and(|value| !value.is_string() && truthy(Some(value))))
    {
        return Err(value_error("a title or reason that is not text"));
    }
    let who = or_default(task, "source", "user");
    let mut why = reason.to_owned();
    if who != "user" && truthy(field(task, "why")) {
        why.push_str(&format!(" Added by {who}: {}", py_str(field(task, "why"))));
    }
    let added = format!("added by {who}");
    let history = [
        ("added_at", added.as_str()),
        ("due", "due"),
        ("done_at", "done"),
    ]
    .iter()
    .filter(|(key, _)| truthy(field(task, key)))
    .map(|(key, event)| json!({"at": text(field(task, key)), "event": event}))
    .collect::<Vec<_>>();
    let title = text(field(task, "title"));
    let urls = link_urls(task);
    let note = text(field(task, "why"));
    let mut named = vec![title.as_str()];
    named.extend(urls.iter().map(String::as_str));
    named.push(&note);
    Ok(json!({
        "task": kept(task, "id"),
        "title": kept(task, "title"),
        "url": web_url(task),
        "project": of.get(id).cloned().unwrap_or_else(|| json!("")),
        "priority": priority_of(task, of, ranked),
        "why": why,
        "related": log_parts::refs(&named),
        "history": history,
    }))
}

/// `_why(label, tasks, rank)`: the owner's note on one PM line. `rank` maps
/// each ranked project to its rank. An error means a task has no text id:
/// Python raises, or keeps the ids 1 and "1" apart.
pub fn why(label: &str, tasks: &[Option<&Value>], rank: &BTreeMap<String, i64>) -> Result<String> {
    // Python's dict: the first place of each id, with its last row.
    let mut seen: Vec<(&str, &Value)> = Vec::new();
    for task in tasks.iter().flatten().filter(|task| truthy(Some(task))) {
        let id = field(task, "id")
            .and_then(Value::as_str)
            .ok_or_else(|| value_error("a task with no text id"))?;
        match seen.iter_mut().find(|(known, _)| *known == id) {
            Some(row) => row.1 = task,
            None => seen.push((id, task)),
        }
    }
    // `t.get("expected_impact") or {}` has no `get` unless it is a map.
    if seen.iter().any(|(_, task)| {
        field(task, "expected_impact").is_some_and(|plan| truthy(Some(plan)) && !plan.is_object())
    }) {
        return Err(crate::pm_report::impact_raises());
    }
    let planned = |key: &'static str| {
        seen.iter().filter_map(move |(_, task)| {
            let value = field(task, "expected_impact").and_then(|plan| field(plan, key));
            truthy(value).then(|| py_str(value))
        })
    };
    let mut who: Vec<String> = Vec::new();
    for name in planned("who") {
        if !who.contains(&name) {
            who.push(name);
        }
    }
    let checked = seen.iter().find_map(|(_, task)| {
        let measured = field(task, "measured_impact")?;
        let (result, evidence) = (field(measured, "result"), field(measured, "evidence"));
        if !truthy(result) || !truthy(evidence) || py_str(result).starts_with("Not sure:") {
            return None;
        }
        // `len(...)`: None stops Python, for the first checked result only.
        let links = match evidence? {
            Value::Array(links) => Some(links.len()),
            Value::Object(links) => Some(links.len()),
            Value::String(text) => Some(text.chars().count()),
            _ => None,
        };
        Some((py_str(result), links))
    });
    let checked = match checked {
        Some((_, None)) => return Err(crate::pm_report::impact_raises()),
        other => other.map(|(result, links)| (result, links.unwrap_or(0) as i64)),
    };
    let mut parts = Vec::new();
    if !who.is_empty() {
        who.truncate(2);
        parts.push(format!("helps {}", who.join(" and ")));
    }
    if let Some(hope) = planned("hypothesis").next() {
        parts.push(format!("expected: {hope}"));
    }
    if let Some((result, links)) = &checked {
        let links = pm_text::n(*links, "evidence link");
        parts.push(format!("checked: {result} ({links})"));
    } else if let Some(metric) = planned("metric").next() {
        parts.push(format!("measured by {metric}"));
    }
    if let Some(place) = rank.get(label) {
        parts.push(format!(
            "project {place} of {} in your priority",
            rank.len()
        ));
    }
    let joined = parts
        .iter()
        .map(|part| part.trim_end_matches(['.', ' ']))
        .collect::<Vec<_>>()
        .join("; ");
    if checked.is_none() {
        let joined = if joined.is_empty() {
            NO_IMPACT
        } else {
            &joined
        };
        return Ok(format!("Not sure: {joined}."));
    }
    let mut chars = joined.chars();
    let first = chars.next().map(|c| py::upper(&c.to_string()));
    Ok(format!("{}{}.", first.unwrap_or_default(), chars.as_str()))
}

/// What one PM line holds: Python's `group` dict without its tasks.
#[derive(Debug, Default)]
pub struct Group {
    pub done: Vec<Value>,
    pub next: Vec<String>,
    pub late: Vec<String>,
    pub impact: Vec<String>,
}

/// `_line(label, g, ticket)`: done, next and overdue; "" with nothing to say.
pub fn line(
    label: &str,
    group: &Group,
    ticket: &pm_text::Ticket,
    terms: &[String],
) -> Result<String> {
    let review = Re::new(r"^review\b", true);
    let mut next = group.next.clone();
    next.sort_by_key(|title| review.search(title));
    let mut parts = vec![pm_text::done_phrase(&group.done, label, ticket, terms)?];
    if !next.is_empty() {
        parts.push(format!("next: {}", pm_text::few(&next)));
    }
    if !group.late.is_empty() {
        parts.push(format!("overdue: {}", pm_text::few(&group.late)));
    }
    if !group.impact.is_empty() {
        parts.push(format!("impact: {}", group.impact.join("; ")));
    }
    parts.retain(|part| !part.is_empty());
    if parts.is_empty() {
        return Ok(String::new());
    }
    let mut states: Vec<String> = Vec::new();
    for item in &group.done {
        let note = text(field(item, "state_note"));
        if !note.is_empty() && !states.contains(&note) {
            states.push(note);
        }
    }
    states.sort_by_key(|note| note == "In draft");
    let state = if states.is_empty() {
        String::new()
    } else {
        format!(" {}", states.join(". "))
    };
    let label = if label.is_empty() { "Other" } else { label };
    Ok(format!("{label}: {}.{state}", parts.join("; ")))
}
