//! The PM update's plain-words helpers from `day/log.py` (#1073): `_plain`,
//! `_is_draft`, `_state_note`, `_n`, `_few`, `_label`, `_all`,
//! `_done_phrase` and `_link`. Every regex runs on Python's `re` rules. No
//! state: each call reads only its arguments.
use crate::{casefold_full, field, py_str, strip, text, truthy, value_error, words, Result};
use careerbrew_career::py::{self, Re};
use careerbrew_projects::project_priority;
use serde_json::Value;
use std::collections::BTreeSet;

const MAX_NAMED: usize = 8;
const TITLED: [&str; 7] = [
    "PR", "commit", "ticket", "doc", "change", "incident", "item",
];
const COUNTED: [&str; 3] = ["meeting", "hosted meeting", "shout-out in Slack"];

pub(crate) const DRAFT_PREFIX: &str = r"^\s*(?:\[draft\]\s*|draft(?: pr)?[ :–-]+)";

/// `project_priority.ticket_pattern(es, links)`.
pub struct Ticket {
    source: String,
    pattern: Re,
}

impl Ticket {
    /// `ranked` is `project_priority.entries()`.
    pub fn new(ranked: &[Value], links: &[&str]) -> Self {
        let tracker = Re::new(r"/browse/([A-Z][A-Z0-9]+)-\d+\b", false);
        let named = project_priority::ticket_projects(ranked);
        let mut prefixes = named.clone();
        for link in links {
            for (_, mut groups) in tracker.find_iter(link) {
                prefixes.extend(groups.pop().flatten());
            }
        }
        let mut prefixes = prefixes.into_iter().collect::<Vec<_>>();
        prefixes.sort_by_key(|prefix| std::cmp::Reverse(prefix.len()));
        let alt = prefixes.join("|");
        let source = if named.is_empty() {
            let generic = r"(?!(?:AES|ANSI|CVE|CWE|ECMA|IEC|IEEE|ISO|PEP|RFC|RSA|SHA|TLS|UCS|UTF)-)[A-Z][A-Z0-9]+";
            let linked = if alt.is_empty() {
                String::new()
            } else {
                format!("|{alt}")
            };
            format!(r"\b({generic}{linked})-\d+\b")
        } else {
            format!(r"\b({alt})-\d+\b")
        };
        let pattern = Re::new(&source, false);
        Self { source, pattern }
    }

    pub(crate) fn search(&self, value: &str) -> bool {
        self.pattern.search(value)
    }

    /// The first key's prefix, or "".
    fn prefix(&self, value: &str) -> String {
        self.pattern
            .captures(value)
            .and_then(|mut groups| groups.pop().flatten())
            .unwrap_or_default()
    }
}

/// `_plain(title, limit, ticket)`: no commit prefix, task id, ticket key or
/// PR number; a lower-case start.
pub fn plain(title: &str, limit: usize, ticket: &Ticket) -> String {
    plain_hiding(title, limit, ticket, &[])
}

/// `plain`, with a saved term on the cut hidden whole.
pub fn plain_hiding(title: &str, limit: usize, ticket: &Ticket, terms: &[String]) -> String {
    const EDGE: &str = " :-,;.";
    let key = format!(r"(?:#\d+|{})", ticket.source);
    let commit = Re::new(
        r"^(?:feat|fix|docs|chore|refactor|tests?|perf|build|ci|style|revert)(?:\([^)]*\))?!?:\s*",
        true,
    );
    let bracketed = Re::new(
        &format!(r"\s*[(\[](?:[A-Za-z]+\s+)?{key}(?:[,\s]+{key})*[)\]]:?"),
        false,
    );
    let bare = Re::new(&format!(r"{key}:?|\bt\d{{3,}}\b"), false);
    let tail = Re::new(
        r"\s+(?:for|in|on|of|to|from|re|via|and|with|closes|fixes)$",
        true,
    );
    let t = bracketed.sub(&commit.sub(strip(title), ""), " ");
    let t = bare.sub(&t, " ");
    let mut t = py::strip_chars(&words(&t).join(" "), EDGE).to_owned();
    while tail.search(&t) {
        t = py::strip_chars(&tail.sub(&t, ""), EDGE).to_owned();
    }
    if py::len(&t) > limit {
        t = careerbrew_policy::outputs::cut_at_word(&t, limit, EDGE, terms);
    }
    let mut chars = t.chars();
    match (chars.next(), chars.next()) {
        (Some(first), second)
            if first.is_uppercase() && !second.is_some_and(char::is_uppercase) =>
        {
            let rest = &t[first.len_utf8()..];
            format!("{}{rest}", py::lower(&first.to_string()))
        }
        _ => t,
    }
}

/// `_is_draft(row)`.
pub fn is_draft(row: &Value) -> bool {
    let flag = |key| field(row, key) == Some(&Value::Bool(true));
    flag("draft")
        || flag("isDraft")
        || Re::new(DRAFT_PREFIX, true).search(&text(field(row, "title")))
}

/// `_state_note(row)`.
pub fn state_note(row: &Value) -> &'static str {
    if is_draft(row) {
        return "In draft";
    }
    if matches!(text(field(row, "kind")).as_str(), "pr" | "github") {
        let state = casefold_full(&text(field(row, "state")));
        if state == "open" {
            return "Open PR";
        }
        if state == "closed" && !truthy(field(row, "merged_at")) {
            return "Closed PR; merge not confirmed";
        }
    }
    ""
}

/// `_n(count, noun)`.
pub fn n(count: i64, noun: &str) -> String {
    match noun {
        _ if count == 1 => format!("{count} {noun}"),
        "shout-out in Slack" => format!("{count} shout-outs in Slack"),
        _ => format!("{count} {noun}s"),
    }
}

/// `_few(items)`: two names at most.
pub fn few(items: &[String]) -> String {
    match items {
        [first, second, _, ..] => {
            format!("{first}, {second}, and {} more", items.len() - 2)
        }
        _ => items.join(" and "),
    }
}

/// `_label(x, title, ticket)`: the line a row goes on.
pub fn label(x: &Value, title: &str, ticket: &Ticket) -> String {
    for key in ["priority", "project"] {
        if truthy(field(x, key)) {
            return text(field(x, key));
        }
    }
    let mut repo = text(field(x, "repo"));
    if repo.is_empty() {
        repo = project_priority::repo_of("", &text(field(x, "url")));
    }
    if repo.is_empty() {
        return ticket.prefix(title);
    }
    repo.rsplit('/').next().unwrap_or_default().to_owned()
}

/// `_all(items)`: each name, up to eight.
pub fn all(items: &[String]) -> String {
    if items.len() > MAX_NAMED {
        let shown = items[..MAX_NAMED].join(", ");
        return format!("{shown}, and {} more", items.len() - MAX_NAMED);
    }
    match items {
        [head @ .., last] if items.len() > 2 => format!("{}, and {last}", head.join(", ")),
        _ => items.join(" and "),
    }
}

/// `_link(label, url)`: a markdown link for a web address.
pub fn link(label: &str, url: &str) -> String {
    if url.starts_with("https://") || url.starts_with("http://") {
        format!("[{label}]({url})")
    } else {
        label.to_owned()
    }
}

/// Each value once, in its first order.
fn once(values: impl Iterator<Item = String>) -> Vec<String> {
    let mut seen = BTreeSet::new();
    values.filter(|v| seen.insert(v.clone())).collect()
}

/// `item[key]`; Python raises on a missing key or a row that is no object.
fn need<'a>(item: &'a Value, key: &str) -> Result<&'a Value> {
    field(item, key).ok_or_else(|| value_error(format!("KeyError: '{key}'")))
}

/// `item[key]` where Python calls a string method on it.
fn need_str<'a>(item: &'a Value, key: &str) -> Result<&'a str> {
    need(item, key)?
        .as_str()
        .ok_or_else(|| value_error(format!("'{key}' is not text")))
}

/// `str(value)`, or an error that hands the input to Python.
fn shown(value: &Value) -> Result<String> {
    py_str(value).ok_or_else(|| value_error("a value only Python can print"))
}

/// `_done_phrase(items, label, ticket)`: the done work of one line. An error
/// means Python raises for this input, or only Python can print it.
pub fn done_phrase(
    items: &[Value],
    line_label: &str,
    ticket: &Ticket,
    terms: &[String],
) -> Result<String> {
    let nouns = items
        .iter()
        .map(|item| Ok((need(item, "noun")?.as_str().unwrap_or_default(), item)))
        .collect::<Result<Vec<_>>>()?;
    let of = |name: &'static str| {
        nouns
            .iter()
            .filter(move |(noun, _)| *noun == name)
            .map(|(_, item)| *item)
    };
    let low = Re::new(
        r"^(?:ci|chore|build|style)(?:\([^)]*\))?!?:|\b(?:bump|lint|config|ci)\b",
        true,
    );
    let mut work = nouns
        .iter()
        .filter(|(noun, _)| TITLED.contains(noun))
        .map(|(noun, item)| {
            let title = need_str(item, "title")?;
            let repo = shown(need(item, "repo")?)?;
            Ok((*noun, *item, title, repo))
        })
        .collect::<Result<Vec<_>>>()?;
    work.sort_by_cached_key(|(_, item, title, _)| {
        (!truthy(field(item, "promise_done")), low.search(title))
    });
    let counts = TITLED
        .iter()
        .filter_map(|name| {
            let k = work.iter().filter(|(noun, ..)| noun == name).count();
            (k > 0).then(|| n(k as i64, name))
        })
        .collect::<Vec<_>>()
        .join(" and ");
    let repos = work
        .iter()
        .filter_map(|(.., repo)| {
            let short = repo.rsplit('/').next().unwrap_or_default();
            (!short.is_empty() && short != line_label).then(|| short.to_owned())
        })
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();
    let place = match repos.len() {
        0 => String::new(),
        1 => format!(" in {}", repos[0]),
        total => format!(
            " in {total} repos ({}{})",
            repos[..total.min(3)].join(", "),
            if total > 3 { ", and more" } else { "" }
        ),
    };
    let named = once(
        work.iter()
            .map(|(_, _, title, _)| plain_hiding(title, 70, ticket, terms))
            .filter(|p| !p.is_empty()),
    );
    let mut parts = of("launch")
        .map(|item| {
            let announced = format!("announced in #{}", shown(need(item, "title")?)?);
            let url = need_str(item, "url")?;
            Ok(format!("launched ({})", link(&announced, url)))
        })
        .collect::<Result<Vec<_>>>()?;
    for item in of("led meeting") {
        let name = plain_hiding(need_str(item, "title")?, 70, ticket, terms);
        if name.is_empty() {
            continue;
        }
        let summary = match field(item, "meeting_summary").filter(|v| truthy(Some(v))) {
            Some(value) => format!(" ({})", shown(value)?),
            None => String::new(),
        };
        parts.push(format!("led {name}{summary}"));
    }
    if !work.is_empty() {
        parts.push(if named.is_empty() {
            format!("{counts}{place}")
        } else {
            format!("{} ({counts}{place})", all(&named))
        });
    }
    for name in COUNTED {
        let k = of(name).count();
        if k > 0 {
            parts.push(n(k as i64, name));
        }
    }
    let checks = of("check-in")
        .map(|item| {
            let channel = format!("#{}", shown(need(item, "title")?)?);
            Ok(link(&channel, need_str(item, "url")?))
        })
        .collect::<Result<Vec<_>>>()?;
    let checks = once(checks.into_iter());
    if !checks.is_empty() {
        parts.push(format!("checked in on {}", few(&checks)));
    }
    let mut reviewed: i64 = 0;
    for item in items {
        let count = match need(item, "reviews")? {
            Value::Bool(flag) => Some(i64::from(*flag)),
            other => other.as_i64(),
        };
        reviewed = count
            .and_then(|count| reviewed.checked_add(count))
            .ok_or_else(|| value_error("'reviews' is not a whole number"))?;
    }
    if reviewed != 0 {
        parts.push(format!("reviewed {}", n(reviewed, "PR")));
    }
    Ok(parts.join(", "))
}
