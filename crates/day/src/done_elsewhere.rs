//! Match one invocation's completion evidence to the action requested.
//! Only the latest CI run for each reference can close a CI task.
use crate::text;
use chrono::{DateTime, FixedOffset, Offset, TimeDelta, TimeZone};
use chrono_tz::Tz;
use regex::Regex;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

static PR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[\w.-]+/[\w.-]+#\d+$").unwrap());
static REFS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:^|[^\w/.-])([\w.-]+/[\w.-]+#\d+)\b").unwrap());
static LINKS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"https?://[^\s<>"'\x60]+"#).unwrap());
static PULL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^/([\w.-]+/[\w.-]+)/pulls?/(\d+)").unwrap());
static KEY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b[A-Z][A-Z0-9]+-\d+\b").unwrap());
static REVIEW: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\breview").unwrap());
static CI: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\b(ci|builds?|pipelines?|checks|flaky|failing)\b").unwrap());
static MERGE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(merge|land|ship)\b").unwrap());

type Refs = BTreeSet<String>;

/// `_sig` keeps a link only when it is a web address.
fn link(url: String) -> String {
    match crate::inbox::web(&url) {
        Ok(true) => url,
        _ => String::new(),
    }
}

fn url_refs(raw: &str, found: &mut Refs) -> Option<()> {
    if raw.is_empty() {
        return Some(());
    }
    let raw = raw.trim_end_matches(|c| ".,;:!?)]}".contains(c));
    // As `urlsplit`: these are dropped anywhere in the text.
    let raw = raw.trim().replace(['\t', '\r', '\n'], "");
    // Not a web address, or one `urlsplit` cannot read: no refs.
    if !matches!(crate::inbox::web(&raw), Ok(true)) {
        return Some(());
    }
    let (_, rest) = raw.split_once("://")?;
    let url = rest.split(['?', '#']).next()?;
    let netloc = url.split('/').next()?;
    let path = url[netloc.len()..].trim_end_matches('/');
    // `hostname`: no user name, port or brackets.
    let host = netloc.rsplit_once('@').map_or(netloc, |(_, host)| host);
    let host = match host.split_once('[') {
        Some((_, inside)) => inside.split(']').next()?,
        None => host.split(':').next()?,
    };
    found.insert(format!("url:{}{path}", host.to_lowercase()));
    if let Some(c) = PULL.captures(path) {
        found.insert(format!("pr:{}#{}", c[1].to_lowercase(), &c[2]));
    }
    if let Some((_, key)) = path.split_once("/browse/") {
        if let Some(m) = KEY.find(key).filter(|m| m.start() == 0) {
            found.insert(format!("key:{}", m.as_str()));
        }
    }
    Some(())
}

fn refs(value: &str) -> Option<Refs> {
    let mut found = REFS
        .captures_iter(value)
        .map(|c| format!("pr:{}", c[1].to_lowercase()))
        .collect::<Refs>();
    for url in LINKS.find_iter(value) {
        url_refs(url.as_str(), &mut found)?;
    }
    for key in KEY.find_iter(value).map(|m| m.as_str()) {
        if !matches!(
            key.split_once('-')?.0,
            "AES"
                | "ANSI"
                | "CVE"
                | "CWE"
                | "ECMA"
                | "IEC"
                | "IEEE"
                | "ISO"
                | "PEP"
                | "RFC"
                | "RSA"
                | "SHA"
                | "TLS"
                | "UCS"
                | "UTF"
        ) {
            found.insert(format!("key:{key}"));
        }
    }
    Some(found)
}

struct Signal {
    verb: &'static str,
    what: String,
    at: String,
    url: String,
    refs: Refs,
}

pub struct Signals {
    all: Vec<Signal>,
    /// The zone of a time that has no offset.
    zone: Tz,
}

/// Python's `_when`: an instant, or nothing for text that is not a time.
/// A time with no offset is local; an hour that the clock skips takes the
/// offset from before the change, as Python does.
fn when(text: &str, zone: Tz) -> Option<DateTime<FixedOffset>> {
    let (naive, offset) = careerbrew_vault::clock::parse(&text.replace('Z', "+00:00")).ok()?;
    let offset = match offset {
        Some(offset) => offset,
        None => zone
            .from_local_datetime(&naive)
            .earliest()
            .or_else(|| {
                zone.from_local_datetime(&(naive - TimeDelta::days(1)))
                    .earliest()
            })?
            .offset()
            .fix(),
    };
    offset.from_local_datetime(&naive).single()
}

impl Signals {
    pub fn load(evidence: &[Value], feed: &[Value], zone: Tz) -> Option<Self> {
        let mut all = Vec::new();
        for row in evidence {
            let url = text(row.get("url"));
            let mut keys = Refs::new();
            url_refs(&url, &mut keys)?;
            let mut at = text(row.get("at"));
            let id = text(row.get("id"));
            // Python's `$` also matches before a last line break.
            let id = id.strip_suffix('\n').unwrap_or(&id);
            // Python stops on a row that is not a map. A row with no text
            // kind, or an id in another form, gives it no signal.
            row.as_object()?;
            let (verb, what) = match row["kind"].as_str().unwrap_or("") {
                "pr" => {
                    let Some(id) = id.strip_prefix("pr:").filter(|s| PR.is_match(s)) else {
                        continue;
                    };
                    keys.insert(format!("pr:{}", id.to_lowercase()));
                    let state = text(row.get("state")).to_lowercase();
                    if !matches!(state.as_str(), "merged" | "closed") {
                        continue;
                    }
                    let closed = text(row.get("closedAt"));
                    if !closed.is_empty() {
                        at = closed;
                    }
                    (
                        if state == "merged" { "merge" } else { "" },
                        format!("PR {id} {state}"),
                    )
                }
                "github" => {
                    let delivery = match &row["tags"] {
                        Value::Array(tags) => tags.iter().any(|v| v == "delivery"),
                        Value::String(tags) => tags.contains("delivery"),
                        Value::Object(tags) => tags.contains_key("delivery"),
                        // Python tests membership in (tags or []).
                        Value::Null | Value::Bool(false) => false,
                        Value::Number(n) if n.as_f64() == Some(0.0) => false,
                        _ => return None,
                    };
                    if !delivery || keys.is_empty() {
                        continue;
                    }
                    ("", "PR merged or closed (GitHub)".to_owned())
                }
                "jira" => {
                    let Some(key) = id
                        .strip_prefix("jira:")
                        .filter(|s| KEY.find(s).is_some_and(|m| m.as_str() == *s))
                    else {
                        continue;
                    };
                    keys.insert(format!("key:{key}"));
                    ("ticket", format!("{key} resolved (Jira)"))
                }
                _ => continue,
            };
            all.push(Signal {
                verb,
                what,
                at,
                url: link(url),
                refs: keys,
            });
        }
        let mut last = BTreeMap::new();
        let mut runs = Vec::new();
        for row in feed {
            let kind = text(row.get("kind")).to_lowercase();
            let status = text(row.get("status")).to_lowercase();
            let url = text(row.get("url"));
            let mut keys = refs(&text(row.get("title")))?;
            url_refs(&url, &mut keys)?;
            // A plugin suggestion names a feed thread by its id.
            for name in ["id", "thread"] {
                let value = text(row.get(name));
                if !value.is_empty() {
                    keys.insert(format!("thread:{value}"));
                }
            }
            let at = text(row.get("at"));
            let src = row["source"]
                .as_str()
                .filter(|s| !s.is_empty())
                .unwrap_or("the feed");
            let (verb, what) = if row["actor"] == "me"
                && matches!(
                    kind.as_str(),
                    "review"
                        | "review-given"
                        | "review_given"
                        | "review-submitted"
                        | "review_submitted"
                        | "approval"
                        | "approve"
                        | "approved"
                ) {
                ("review", format!("you gave a review ({src})"))
            } else if status == "merged"
                || matches!(kind.as_str(), "merge" | "merged" | "pr-merged")
            {
                ("merge", format!("PR merged ({src})"))
            } else if matches!(
                kind.as_str(),
                "ci" | "build" | "check" | "checks" | "pipeline" | "workflow" | "ci-run"
            ) {
                let green = match status.as_str() {
                    "success" | "succeeded" | "passed" | "pass" | "green" | "fixed" | "ok" => true,
                    "failure" | "failed" | "fail" | "red" | "broken" | "error" | "errored"
                    | "timed_out" | "timed-out" => false,
                    _ => continue,
                };
                for key in &keys {
                    if last.get(key).is_none_or(|(prior, _)| &at >= prior) {
                        last.insert(key.clone(), (at.clone(), runs.len()));
                    }
                }
                runs.push((
                    green,
                    Signal {
                        verb: "ci",
                        what: format!("CI green ({src})"),
                        at,
                        url: link(url),
                        refs: keys,
                    },
                ));
                continue;
            } else {
                continue;
            };
            all.push(Signal {
                verb,
                what,
                at,
                url: link(url),
                refs: keys,
            });
        }
        for (index, (green, mut run)) in runs.into_iter().enumerate() {
            if green {
                run.refs.retain(|k| last[k].1 == index);
                all.push(run);
            }
        }
        Some(Self { all, zone })
    }

    pub fn completion(&self, task: &Value, created: &str, now: &str) -> Option<Value> {
        let title = task["title"].as_str()?;
        let mut own = refs(title)?;
        for link in careerbrew_projects::priorities::links(task) {
            url_refs(link["url"].as_str()?, &mut own)?;
        }
        let weak = refs(&text(task.get("why")))?;
        self.judge(&own, &weak, verb(title), created, now)
    }

    /// `_ask` for the other asks: a plugin suggestion or an assigned ticket.
    /// A field that is not text refuses, as Python writes it another way.
    pub fn item_completion(
        &self,
        kind: &str,
        data: &Value,
        why: &str,
        created: &str,
        now: &str,
    ) -> Option<Value> {
        let field = |name: &str| match &data[name] {
            Value::Null => Some(""),
            value => value.as_str(),
        };
        if kind == "plugin" {
            let (title, name) = (field("what")?, field("ref")?);
            let mut own = refs(title)?;
            url_refs(field("link")?, &mut own)?;
            own.extend(refs(name)?);
            if !name.is_empty() {
                own.insert(format!("thread:{name}"));
            }
            return self.judge(&own, &refs(why)?, verb(title), created, now);
        }
        let (title, key) = (field("title")?, field("key")?);
        let own = if key.is_empty() {
            refs(title.split(':').next()?)?
        } else {
            Refs::from([format!("key:{key}")])
        };
        self.judge(&own, &Refs::new(), "ticket", created, now)
    }

    fn judge(
        &self,
        own: &Refs,
        weak: &Refs,
        verb: &str,
        created: &str,
        now: &str,
    ) -> Option<Value> {
        let mut maybe: Option<&Signal> = None;
        for key in own.union(weak) {
            for signal in self.all.iter().filter(|s| s.refs.contains(key)) {
                if signal.verb == verb
                    && own.contains(key)
                    && (matches!(verb, "merge" | "ticket")
                        // An ask with no readable time stays open. A signal
                        // with none counts as after the ask.
                        || when(created, self.zone).is_some_and(|made| {
                            when(&signal.at, self.zone).is_none_or(|at| at >= made)
                        }))
                {
                    return Some(json!({"expired":{"what":signal.what,"url":signal.url,"at":now}}));
                }
                if maybe.is_none_or(|s| s.at < signal.at) {
                    maybe = Some(signal);
                }
            }
        }
        Some(maybe.map_or(
            Value::Null,
            |s| json!({"maybe_done":{"what":s.what,"url":s.url,"at":s.at}}),
        ))
    }
}

fn verb(title: &str) -> &'static str {
    if REVIEW.is_match(title) {
        "review"
    } else if CI.is_match(title) {
        "ci"
    } else if MERGE.is_match(title) {
        "merge"
    } else {
        "other"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn refs_read_links_pr_numbers_and_keys() {
        let set = |parts: &[&str]| parts.iter().map(|p| (*p).to_owned()).collect::<Refs>();
        assert_eq!(
            refs("See https://github.com/Acme/Shop/pull/12/files and SYN-4, not UTF-8"),
            Some(set(&[
                "url:github.com/Acme/Shop/pull/12/files",
                "pr:acme/shop#12",
                "key:SYN-4",
            ]))
        );
        assert_eq!(
            refs("acme/shop#12 and https://jira.example.com/browse/SYN-9."),
            Some(set(&[
                "pr:acme/shop#12",
                "url:jira.example.com/browse/SYN-9",
                "key:SYN-9",
            ]))
        );
    }
    #[test]
    fn only_the_requested_merge_is_conclusive() {
        let rows = [json!({"id":"pr:sample/demo#1","kind":"pr","state":"merged"})];
        for (title, why, expected) in [
            ("Ship sample/demo#1", "", "expired"),
            ("Review sample/demo#1", "", "maybe_done"),
            ("Merge the fix", "See sample/demo#1", "maybe_done"),
            (
                "Check https://example.com/sample/demo/pull/1",
                "",
                "maybe_done",
            ),
            ("Land sample/demo#10", "", ""),
        ] {
            let result = Signals::load(&rows, &[], Tz::UTC)
                .unwrap()
                .completion(&json!({"title":title,"why":why}), "created", "now")
                .unwrap();
            if expected.is_empty() {
                assert!(result.is_null())
            } else {
                assert_eq!(result[expected]["what"], "PR sample/demo#1 merged");
            }
        }
    }

    #[test]
    fn require_the_latest_run_and_a_review_after_the_ask() {
        let created = "2026-11-20T10:00:00+00:00";
        let feed = json!([
            {"kind":"ci","title":"sample/demo#1","at":"2026-11-20T11:00:00Z","status":"green"},
            {"kind":"ci","title":"sample/demo#1","at":"2026-11-20T12:00:00Z","status":"failed"},
            {"kind":"review","title":"sample/demo#1","at":"2026-11-20T09:00:00Z","actor":"me"}
        ]);
        let feed = feed.as_array().unwrap();
        let check = |rows: &[Value], action: &str| {
            Signals::load(&[], rows, Tz::UTC)
                .unwrap()
                .completion(
                    &json!({"title":format!("{action} sample/demo#1")}),
                    created,
                    "now",
                )
                .unwrap()
        };
        assert!(check(&feed[..1], "Fix CI").get("expired").is_some());
        assert!(check(&feed[..2], "Fix CI").is_null());
        assert!(check(feed, "Review").get("maybe_done").is_some());
    }

    #[test]
    fn times_are_read_as_python_reads_them() {
        let toronto: Tz = "America/Toronto".parse().unwrap();
        let ask = "2026-11-20T10:00:00+00:00";
        for (created, at, expected) in [
            ("", json!(null), "maybe_done"),
            ("yesterday", json!("2026-11-21T10:00:00Z"), "maybe_done"),
            (ask, json!(null), "expired"),
            (ask, json!("soon"), "expired"),
            (ask, json!(5), "expired"),
            // 05:00 and 04:59 in Toronto are 10:00 and 09:59 UTC.
            (ask, json!("2026-11-20T05:00:00"), "expired"),
            (ask, json!("2026-11-20T04:59:00"), "maybe_done"),
            // The clock skips this hour: the offset before the change.
            (
                "2026-03-08T07:30:00Z",
                json!("2026-03-08T02:30:00"),
                "expired",
            ),
            (
                "2026-03-08T07:31:00Z",
                json!("2026-03-08T02:30:00"),
                "maybe_done",
            ),
        ] {
            let feed = [json!({"kind":"review","title":"sample/demo#1","actor":"me","at":at})];
            let task = json!({"title":"Review sample/demo#1"});
            let result = Signals::load(&[], &feed, toronto)
                .unwrap()
                .completion(&task, created, "now")
                .unwrap();
            assert!(result.get(expected).is_some(), "{created} {at}");
        }
    }
}
