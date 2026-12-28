//! Sent asks that wait for an answer (issue #119).
//!
//! An ask is the other direction of a promise: the same record, with
//! `promise.ask` and, for a chat permalink, `promise.thread` in the feed's
//! thread form (`slack:C1:1700000000.000100`, or `slack:D1` for a DM).
//! `work promise add --ask` makes one. A reply from
//! another person in that thread closes it, and `work promise done` and
//! `dropped` close it by hand.

use crate::{field, projects, text, truthy, Result};
use chrono::NaiveDate;
use regex::Regex;
use serde_json::{json, Value};
use std::path::Path;
use std::sync::LazyLock;

/// The most asks one brief names; the rest are a count.
pub const BRIEF_LIMIT: usize = 5;

/// Where a chat permalink points: the feed thread and the send time.
#[derive(Debug, Default, PartialEq)]
pub struct Place {
    pub thread: String,
    pub sent: Option<i64>,
}

/// Reads a Slack permalink. Any other link gives an empty place: such an
/// ask is closed by hand.
pub fn place(link: &str) -> Place {
    static LINK: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^https?://[^/]+/archives/([CDG][A-Z0-9]+)/p(\d{1,10})(\d{6})(?:\?([^#]*))?")
            .expect("permalink regex")
    });
    static ROOT: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?:^|&)thread_ts=(\d+\.\d+)(?:&|$)").expect("thread regex"));
    let Some(found) = LINK.captures(link) else {
        return Place::default();
    };
    let channel = &found[1];
    let root = found
        .get(4)
        .and_then(|query| ROOT.captures(query.as_str()))
        .map(|root| root[1].to_owned());
    let thread = match root {
        Some(root) => format!("slack:{channel}:{root}"),
        None if channel.starts_with('D') => format!("slack:{channel}"),
        None => format!("slack:{channel}:{}.{}", &found[2], &found[3]),
    };
    Place {
        thread,
        sent: found[2].parse().ok(),
    }
}

fn age_days(made_at: &str, today: NaiveDate) -> Option<i64> {
    let day = NaiveDate::parse_from_str(made_at.get(..10)?, "%Y-%m-%d").ok()?;
    Some((today - day).num_days().max(0))
}

/// `sent today`, `sent 1 day ago`, `sent 9 days ago`.
pub fn age(made_at: &str, today: NaiveDate) -> String {
    match age_days(made_at, today) {
        Some(0) => "sent today".into(),
        Some(1) => "sent 1 day ago".into(),
        Some(days) => format!("sent {days} days ago"),
        None => "sent on an unknown day".into(),
    }
}

/// The brief line of one open ask.
pub fn brief_text(title: &str, to: &str, made_at: &str, today: NaiveDate) -> String {
    let age = age(made_at, today);
    if to.is_empty() {
        format!("{title} ({age})")
    } else {
        format!("{title} (asked {to}, {age})")
    }
}

/// The last brief line when more than `BRIEF_LIMIT` asks are open.
pub fn rest_line(rest: usize) -> String {
    let noun = if rest == 1 { "ask" } else { "asks" };
    format!("{rest} more open {noun}: careerbrew work promise list")
}

fn open_ask(project: &Value) -> bool {
    project["kind"] == "promise"
        && truthy(project["promise"].get("ask"))
        && !truthy(project.get("archived_at"))
}

/// The open asks, the oldest first.
pub fn open(every: &Value) -> Vec<(&String, &Value)> {
    let mut asks = every
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(_, project)| open_ask(project))
        .collect::<Vec<_>>();
    asks.sort_by_key(|(name, project)| (text(field(&project["promise"], "made_at")), *name));
    asks
}

/// The brief's `waiting` items: the oldest open asks, then a count of the
/// rest. A hidden business view holds no text and no link. The caller hides private terms in `text` before it shows it.
pub fn handoff_items(every: &Value, business: bool, today: NaiveDate) -> Vec<Value> {
    let asks = open(every);
    let mut items = asks
        .iter()
        .take(BRIEF_LIMIT)
        .map(|(name, project)| {
            let promise = &project["promise"];
            let mut item = json!({"id": name, "section": "waiting", "live": true});
            if business {
                let link = project["sources"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|source| source["kind"] == "chat" || source["kind"] == "url")
                    .map_or_else(String::new, |source| text(field(source, "ref")));
                if !link.is_empty() {
                    item["link"] = json!(link);
                }
                item["text"] = json!(brief_text(
                    &text(field(project, "title")),
                    &text(field(promise, "to")),
                    &text(field(promise, "made_at")),
                    today,
                ));
            }
            item
        })
        .collect::<Vec<_>>();
    if asks.len() > BRIEF_LIMIT {
        let rest = asks.len() - BRIEF_LIMIT;
        items.push(
            json!({"id": "asks-more", "section": "waiting", "live": true,
            "count": rest, "text": rest_line(rest)}),
        );
    }
    items
}

/// The oldest open ask in the thread a draft target names
/// (`C1/1700000000.000100`, `D1` or `D1/1700000000.000100`).
pub fn in_thread<'a>(every: &'a Value, target: &str) -> Option<(&'a String, &'a Value)> {
    let thread = format!("slack:{}", target.trim().replace('/', ":"));
    // A DM reply target names one message; the DM itself is the thread.
    let dm = thread
        .rsplit_once(':')
        .map(|(channel, _)| channel)
        .filter(|channel| channel.starts_with("slack:D"));
    open(every).into_iter().find(|(_, project)| {
        let held = text(field(&project["promise"], "thread"));
        !held.is_empty() && (held == thread || Some(held.as_str()) == dm)
    })
}

/// The open asks that another person answered in their thread after they
/// were sent. A reaction is not a feed row, so it does not close one.
pub fn answered_in(every: &Value, rows: &[Value]) -> Vec<String> {
    let after = |row: &Value, sent: &str| {
        let at = |value: &str| careerbrew_vault::clock::aware_at(&value.replace('Z', "+00:00"));
        matches!((row["at"].as_str().and_then(at), at(sent)), (Some(at), Some(sent)) if at > sent)
    };
    open(every)
        .into_iter()
        .filter(|(_, project)| {
            let promise = &project["promise"];
            let thread = text(field(promise, "thread"));
            let sent = text(field(promise, "made_at"));
            !thread.is_empty()
                && rows.iter().any(|row| {
                    row["actor"] == "other" && row["thread"] == *thread && after(row, &sent)
                })
        })
        .map(|(name, _)| name.clone())
        .collect()
}

/// Closes each answered ask as `done`, and says how many it closed. One ask
/// that does not close stays open and does not stop the others.
pub fn close_answered(root: &Path, rows: &[Value]) -> Result<usize> {
    if !rows.iter().any(|row| row["actor"] == "other") {
        return Ok(0);
    }
    let names = answered_in(&projects::load(root)?, rows);
    Ok(names
        .iter()
        .filter(|name| projects::close_promise(root, name, "done").is_ok())
        .count())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_permalink_names_its_thread_and_send_time() {
        let at = |link: &str| place(link).thread;
        let base = "https://x.example.com/archives";
        assert_eq!(
            at(&format!("{base}/C1/p1700000000000100")),
            "slack:C1:1700000000.000100"
        );
        assert_eq!(
            at(&format!(
                "{base}/C1/p1700000009000000?thread_ts=1700000000.000100&cid=C1"
            )),
            "slack:C1:1700000000.000100"
        );
        assert_eq!(at(&format!("{base}/D1/p1700000000000100")), "slack:D1");
        assert_eq!(at("https://docs.example.com/d/1"), "");
        assert_eq!(
            place(&format!("{base}/C1/p1700000000000100")).sent,
            Some(1_700_000_000)
        );
    }

    #[test]
    fn a_damaged_ask_does_not_hide_an_answered_one() {
        let ask = |thread: Value, made: &str| {
            json!({"kind": "promise",
                "promise": {"ask": true, "thread": thread, "made_at": made}})
        };
        let every = json!({
            "bad-time": ask(json!("slack:C1:1.2"), "not a time"),
            "bad-thread": ask(json!(7), "2026-11-01T00:00:00+00:00"),
            "good": ask(json!("slack:C1:1.2"), "2026-11-01T00:00:00+00:00"),
        });
        let rows = [json!({"actor": "other", "thread": "slack:C1:1.2",
            "at": "2026-11-02T00:00:00Z"})];
        assert_eq!(answered_in(&every, &rows), ["good"]);
    }

    #[test]
    fn a_draft_target_finds_the_oldest_open_ask() {
        let ask = |thread: &str, made: &str| {
            json!({"kind": "promise",
                "promise": {"ask": true, "thread": thread, "made_at": made}})
        };
        let every = json!({
            "new": ask("slack:C1:1.2", "2026-11-02T00:00:00+00:00"),
            "old": ask("slack:C1:1.2", "2026-11-01T00:00:00+00:00"),
            "dm": ask("slack:D1", "2026-11-01T00:00:00+00:00"),
        });
        let name = |target: &str| in_thread(&every, target).map(|(name, _)| name.as_str());
        assert_eq!(name("C1/1.2"), Some("old"));
        assert_eq!(name("D1"), Some("dm"));
        assert_eq!(name("D1/9.9"), Some("dm"));
        assert_eq!(name("C1/9.9"), None);
    }
}
