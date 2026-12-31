//! The work feed's source readers. Every request goes through
//! careerbrew-sources' bounded transport: recorded fixtures or the network.

use crate::{emit, field, now_utc, read_yaml, text, truthy, ComponentProvider, FeedError, Result};
use careerbrew_sources::connectors as source_connectors;
use careerbrew_sources::transport::{self, Transport};
use careerbrew_vault::canon::Canon;
use chrono::{DateTime, Datelike, TimeDelta, Utc};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

/// `PULL_TIMEOUT_SECONDS`: the time limit of one source in a pull.
const PULL_TIMEOUT: Duration = Duration::from_secs(60);
/// The most pages one list reads in a pull, the first one included.
const MAX_PAGES: usize = 10;
/// Later pages stop this long before the source's limit, so that the rows in
/// hand are still stored.
const STORE_MARGIN: Duration = Duration::from_secs(15);

fn get(transport: &Transport, url: &str, headers: &[(&str, String)]) -> Result<Value> {
    let allowed = careerbrew_sources::allowed_hosts()?;
    Ok(transport.get_json(url, headers, allowed.as_deref())?)
}

/// The rows under `key` of every page of one list. `next` gives the address of
/// the page after an answer, on the host of the first request only. A failed
/// first page fails the source; a later one keeps the rows read. `notes` names
/// a list that is not complete.
fn paged(
    transport: &Transport,
    auth: &[(&str, String)],
    (list, key): (&str, &str),
    first: String,
    mut next: impl FnMut(&Value) -> Option<String>,
    notes: &mut Vec<String>,
) -> Result<Vec<Value>> {
    let sooner = with_store_margin(transport);
    let mut data = get(transport, &first, auth)?;
    let mut found = rows(&data, key).to_vec();
    for _ in 1..MAX_PAGES {
        let Some(url) = next(&data) else {
            return Ok(found);
        };
        if !careerbrew_sources::http::same_origin(&url, &first) {
            notes.push(format!("{list} was cut"));
            return Ok(found);
        }
        match get(&sooner, &url, auth) {
            Ok(page) => data = page,
            Err(error) => {
                notes.push(format!("{list} is not complete: {}", error.message));
                return Ok(found);
            }
        }
        found.extend_from_slice(rows(&data, key));
    }
    if next(&data).is_some() {
        notes.push(format!("{list} was cut"));
    }
    Ok(found)
}

/// Microsoft Graph gives the next page as a whole address.
fn graph_next(data: &Value) -> Option<String> {
    Some(text(field(data, "@odata.nextLink"))).filter(|link| !link.is_empty())
}

/// PagerDuty says `more`, and counts pages by the rows already read.
fn pagerduty_next<'a>(base: &'a str, key: &'a str) -> impl FnMut(&Value) -> Option<String> + 'a {
    let mut offset = 0usize;
    move |data| {
        truthy(field(data, "more")).then(|| {
            let count = rows(data, key).len();
            offset += if count == 0 { 100 } else { count };
            format!("{base}&offset={offset}")
        })
    }
}

fn bearer(token: &str) -> (&'static str, String) {
    ("Authorization", format!("Bearer {token}"))
}

fn api(cfg: &Value, default: &str) -> String {
    let api = text(field(cfg, "api")).pipe_empty(default);
    api.trim_end_matches('/').to_owned()
}

fn feed_days(cfg: &Value) -> Result<i64> {
    cfg.get("feed_days")
        .map_or(Some(2), crate::feed::day_count)
        .ok_or_else(|| FeedError::value("feed_days must be a number"))
}

fn earlier(end: DateTime<Utc>, days: i64) -> Result<DateTime<Utc>> {
    TimeDelta::try_days(days)
        .and_then(|delta| end.checked_sub_signed(delta))
        .filter(|start| (1..=9999).contains(&start.year()))
        .ok_or_else(|| FeedError::new("OverflowError", "feed_days exceeds the date range"))
}

fn window(days: i64) -> Result<(DateTime<Utc>, DateTime<Utc>)> {
    let end = now_utc();
    Ok((earlier(end, days)?, end))
}

fn iso(value: DateTime<Utc>) -> String {
    value.format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

fn object<'a>(value: &'a Value, key: &str) -> &'a Value {
    field(value, key).unwrap_or(&Value::Null)
}

fn rows<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    field(value, key)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

fn slack_item(message: &Value, me: &str, thread: &str) -> Result<Value> {
    let channel = object(message, "channel");
    let value = text(field(message, "text"));
    let user = text(field(message, "user"));
    let actor = if !me.is_empty() && user == me {
        "me"
    } else if !text(field(message, "bot_id")).is_empty()
        || text(field(message, "subtype")) == "bot_message"
        || user.is_empty()
    {
        "bot"
    } else {
        "other"
    };
    let dm = truthy(field(channel, "is_im")) || truthy(field(channel, "is_mpim"));
    let mention = !me.is_empty() && value.contains(&format!("<@{me}>"));
    let name = {
        let name = text(field(message, "username"));
        if name.is_empty() {
            if user.is_empty() {
                "someone".into()
            } else {
                user.clone()
            }
        } else {
            name
        }
    };
    let where_ = if dm {
        "a DM".to_owned()
    } else {
        let name = text(field(channel, "name"));
        format!(
            "#{}",
            if name.is_empty() {
                "channel".to_owned()
            } else {
                name
            }
        )
    };
    let title = if actor == "me" {
        format!("You wrote in {where_}")
    } else if dm {
        format!("DM from {name}")
    } else if mention {
        format!("Mention from {name} in {where_}")
    } else {
        format!("{name} in {where_}")
    };
    let permalink = text(field(message, "permalink"));
    let thread_ts = permalink
        .split_once("thread_ts=")
        .and_then(|(_, tail)| tail.split(['&', '#']).next())
        .unwrap_or_default()
        .to_owned();
    let ts = text(field(message, "ts"));
    let root = if thread_ts.is_empty() {
        ts.clone()
    } else {
        thread_ts
    };
    let cid = {
        let id = text(field(channel, "id"));
        if id.is_empty() {
            text(field(channel, "name"))
        } else {
            id
        }
    };
    let seconds = ts
        .parse::<f64>()
        .map_err(|_| FeedError::value("invalid Slack timestamp"))?;
    if !seconds.is_finite() {
        return Err(FeedError::value("invalid Slack timestamp"));
    }
    let at = DateTime::from_timestamp(seconds as i64, 0)
        .ok_or_else(|| FeedError::value("invalid Slack timestamp"))?
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, false);
    Ok(json!({
        "id": format!("slack:{cid}:{ts}"),
        "source": "slack",
        "kind": if dm { "dm" } else if mention { "mention" } else { "message" },
        "at": at,
        "title": title,
        "actor": actor,
        "actor_id": user,
        "to_me": (dm || mention) && actor != "me",
        "channel": if dm { "".to_owned() } else { text(field(channel, "name")) },
        "from": name,
        "url": permalink,
        "thread": if !thread.is_empty() { thread.to_owned() } else if dm { format!("slack:{cid}") } else { format!("slack:{cid}:{root}") },
        "text": value,
        "original": message,
    }))
}

fn keep_slack(
    found: &mut Vec<Value>,
    roots: &mut BTreeMap<String, Value>,
    data: &Value,
    me: &str,
) -> Result<()> {
    for message in rows(object(data, "messages"), "matches") {
        if text(field(message, "ts")).is_empty() {
            continue;
        }
        let item = slack_item(message, me, "")?;
        let id = text(field(&item, "id"));
        if let Some(old) = found.iter_mut().find(|old| text(field(old, "id")) == id) {
            *old = item.clone();
        } else {
            found.push(item.clone());
        }
        if field(&item, "thread") == field(&item, "id") {
            roots.insert(id, message.clone());
        }
    }
    Ok(())
}

fn slack_code(data: &Value) -> String {
    let code = text(field(data, "error"));
    let code = if code.is_empty() {
        "unknown".to_owned()
    } else {
        code
    };
    if Regex::new(r"^[a-z_]{1,40}$")
        .expect("Slack code")
        .is_match(&code)
    {
        code
    } else {
        "unknown".into()
    }
}

use regex::Regex;

fn slack_replies(
    transport: &Transport,
    auth: &[(&str, String)],
    me: &str,
    roots: &BTreeMap<String, Value>,
    base: &str,
    notes: &mut Vec<String>,
) -> Result<Vec<Value>> {
    let mut out = Vec::new();
    let mut skipped = 0usize;
    let mut done = 0usize;
    // The pull keeps what it has and says where the threads stop (#3332).
    let stopped = |done: usize, code: &str| {
        let next = if crate::unread::SLACK_SIGN_IN.contains(&code) {
            "Run `careerbrew connect slack`."
        } else {
            "Run `careerbrew work feed pull` again later."
        };
        format!("slack: thread replies stopped after {done} threads ({code}). {next}")
    };
    let mut ordered = roots.iter().collect::<Vec<_>>();
    ordered.sort_by(|(_, left), (_, right)| {
        text(field(right, "ts"))
            .parse::<f64>()
            .unwrap_or_default()
            .total_cmp(&text(field(left, "ts")).parse::<f64>().unwrap_or_default())
    });
    for (parent_id, message) in ordered.into_iter().take(30) {
        let channel = object(message, "channel");
        if truthy(field(channel, "is_im")) || truthy(field(channel, "is_mpim")) {
            continue;
        }
        let cid = text(field(channel, "id"));
        if cid.is_empty() {
            continue;
        }
        let ts = text(field(message, "ts"));
        let mut cursor = String::new();
        let mut unreadable = false;
        for _ in 0..source_connectors::REPLY_PAGES {
            let mut url = format!(
                "https://slack.com/api/conversations.replies?channel={}&ts={}&limit=100",
                source_connectors::urlencode(&cid),
                source_connectors::urlencode(&ts)
            );
            if !cursor.is_empty() {
                url.push_str(&format!(
                    "&cursor={}",
                    source_connectors::urlencode(&cursor)
                ));
            }
            let data =
                if std::env::var("CAREERBREW_RUST13_TRANSPORT_ERROR").as_deref() == Ok("replies") {
                    Err(FeedError::new(
                        "RuntimeError",
                        "synthetic transport failure",
                    ))
                } else {
                    get(transport, &url, auth)
                };
            let data = match data {
                Ok(data) => data,
                Err(error) => {
                    notes.push(stopped(done, error.class));
                    emit(
                        &crate::root()?,
                        "work.feed.replies",
                        vec![
                            ("status", Canon::Str("error".into())),
                            ("error", Canon::Str(error.class.into())),
                            ("count", Canon::Int(out.len().into())),
                            ("story", Canon::Str("us-78".into())),
                        ],
                    )?;
                    return Ok(out);
                }
            };
            if !truthy(field(&data, "ok")) {
                let code = slack_code(&data);
                // A missing scope stops only for a public channel: a private
                // one needs a scope of its own.
                let ended = crate::unread::SLACK_SIGN_IN.contains(&code.as_str());
                if code == "ratelimited"
                    || (ended && (code != "missing_scope" || !truthy(field(channel, "is_private"))))
                {
                    notes.push(stopped(done, &code));
                    emit(
                        &crate::root()?,
                        "work.feed.replies",
                        vec![
                            ("status", Canon::Str("error".into())),
                            ("error", Canon::Str(code)),
                            ("count", Canon::Int(out.len().into())),
                            ("story", Canon::Str("us-78".into())),
                        ],
                    )?;
                    return Ok(out);
                }
                skipped += 1;
                unreadable = true;
                break;
            }
            for reply in rows(&data, "messages") {
                let reply_ts = text(field(reply, "ts"));
                if reply_ts.is_empty() || reply_ts == ts {
                    continue;
                }
                let mut reply = reply.as_object().cloned().unwrap_or_default();
                reply.insert("channel".into(), channel.clone());
                reply.insert(
                    "permalink".into(),
                    json!(if base.is_empty() {
                        String::new()
                    } else {
                        format!(
                            "{}/archives/{}/p{}?thread_ts={}&cid={}",
                            base.trim_end_matches('/'),
                            cid,
                            reply_ts.replace('.', ""),
                            ts,
                            cid
                        )
                    }),
                );
                out.push(slack_item(&Value::Object(reply), me, parent_id)?);
            }
            cursor = text(field(object(&data, "response_metadata"), "next_cursor"));
            if !truthy(field(&data, "has_more")) || cursor.is_empty() {
                break;
            }
        }
        done += usize::from(!unreadable);
    }
    if !roots.is_empty() {
        emit(
            &crate::root()?,
            "work.feed.replies",
            vec![
                ("status", Canon::Str("ok".into())),
                ("count", Canon::Int(out.len().into())),
                ("skipped", Canon::Int(skipped.into())),
                ("story", Canon::Str("us-78".into())),
            ],
        )?;
    }
    Ok(out)
}

fn slack_search_error(response: &Value) -> FeedError {
    let code = slack_code(response);
    FeedError::new(
        "ConnectorError",
        format!("slack error: {code} (fix: a user token with search:read)"),
    )
}

fn slack_queries(cfg: &Value) -> Result<Vec<String>> {
    let queries = &cfg["feed_queries"];
    if !truthy(Some(queries)) {
        return Ok(vec!["to:me".into(), "from:me".into()]);
    }
    match queries {
        Value::Array(items) => Ok(items
            .iter()
            .map(|item| match item {
                Value::String(query) => query.clone(),
                Value::Number(n) if n.is_f64() => {
                    careerbrew_projects::python_float(n.as_f64().unwrap())
                }
                _ => careerbrew_setup::cli::python_repr(item),
            })
            .collect()),
        Value::String(s) => Ok(s.chars().map(|c| c.to_string()).collect()),
        Value::Object(map) => Ok(map.keys().cloned().collect()),
        _ => Err(FeedError::value("feed_queries must be iterable")),
    }
}

pub fn slack(transport: &Transport, cfg: &Value, notes: &mut Vec<String>) -> Result<Vec<Value>> {
    let auth = [bearer(&transport::secret(&text(field(cfg, "token")))?)];
    let who = get(transport, "https://slack.com/api/auth.test", &auth)?;
    if !truthy(field(&who, "ok")) {
        return Err(slack_search_error(&who));
    }
    let me = text(field(&who, "user_id"));
    let (start, _) = window(feed_days(cfg)?)?;
    let after = earlier(start, 1)?.date_naive().format("%Y-%m-%d");
    let mut found = Vec::new();
    let mut roots = BTreeMap::new();
    for query in slack_queries(cfg)? {
        let data = get(
            transport,
            &format!(
                "https://slack.com/api/search.messages?query={}&count=100&sort=timestamp",
                source_connectors::urlencode(&format!("{query} after:{after}"))
            ),
            &auth,
        )?;
        if !truthy(field(&data, "ok")) {
            return Err(slack_search_error(&data));
        }
        keep_slack(&mut found, &mut roots, &data, &me)?;
    }
    let roster = careerbrew_projects::team::load(&crate::root()?)?;
    let ids = roster
        .into_iter()
        .map(|row| text(field(&row, "chat")))
        .filter(|id| !id.is_empty())
        .collect::<Vec<_>>();
    if !ids.is_empty() {
        let turn = now_utc().timestamp().div_euclid(900);
        let groups = ids.len().div_ceil(5).max(1) as i64;
        let first = (turn.rem_euclid(groups) * 5) as usize;
        'teams: for id in ids.iter().skip(first).take(5) {
            for query in [format!("from:<@{id}>"), format!("<@{id}>")] {
                let data = if std::env::var("CAREERBREW_RUST13_TRANSPORT_ERROR").as_deref()
                    == Ok("team-search")
                {
                    Err(FeedError::new(
                        "RuntimeError",
                        "synthetic transport failure",
                    ))
                } else {
                    get(
                        transport,
                        &format!(
                            "https://slack.com/api/search.messages?query={}&count=100&sort=timestamp",
                            source_connectors::urlencode(&format!("{query} after:{after}"))
                        ),
                        &auth,
                    )
                };
                let data = match data {
                    Ok(data) => data,
                    Err(error) => {
                        emit(
                            &crate::root()?,
                            "work.feed.team_search",
                            vec![
                                ("status", Canon::Str("error".into())),
                                ("error", Canon::Str(error.class.into())),
                                ("story", Canon::Str("us-78".into())),
                            ],
                        )?;
                        break 'teams;
                    }
                };
                if !truthy(field(&data, "ok")) {
                    emit(
                        &crate::root()?,
                        "work.feed.team_search",
                        vec![
                            ("status", Canon::Str("error".into())),
                            ("error", Canon::Str(slack_code(&data))),
                            ("story", Canon::Str("us-78".into())),
                        ],
                    )?;
                    break 'teams;
                }
                keep_slack(&mut found, &mut roots, &data, &me)?;
            }
        }
    }
    let base = text(field(&who, "url")).trim_end_matches('/').to_owned();
    for item in slack_replies(transport, &auth, &me, &roots, &base, notes)? {
        let id = text(field(&item, "id"));
        if let Some(selected) = found.iter_mut().find(|old| text(field(old, "id")) == id) {
            if field(selected, "thread") == field(selected, "id")
                && field(selected, "thread") != field(&item, "thread")
                && !text(field(selected, "url")).contains("thread_ts=")
            {
                selected["thread"] = item["thread"].clone();
            }
        } else {
            found.push(item);
        }
    }
    Ok(found)
}

fn pagerduty_actions(
    transport: &Transport,
    api: &str,
    auth: &[(&str, String)],
    me: &str,
    start: DateTime<Utc>,
    end: DateTime<Utc>,
    notes: &mut Vec<String>,
) -> Result<Vec<Value>> {
    let base = format!(
        "{api}/users/{me}/log_entries?since={}&until={}&time_zone=UTC&is_overview=true&limit=100",
        iso(start),
        iso(end)
    );
    let entries = paged(
        transport,
        auth,
        ("pagerduty: the list of incident actions", "log_entries"),
        format!("{base}&offset=0"),
        pagerduty_next(&base, "log_entries"),
        notes,
    )?;
    let mut out = Vec::new();
    for entry in &entries {
        if text(field(object(entry, "agent"), "id")) != me {
            continue;
        }
        let (title, status) = match text(field(entry, "type")).as_str() {
            "acknowledge_log_entry" => ("Acknowledged page", "acknowledged"),
            "resolve_log_entry" => ("Resolved incident", "resolved"),
            _ => continue,
        };
        let incident = object(entry, "incident");
        let summary = {
            let value = text(field(incident, "summary"));
            if value.is_empty() {
                "an incident".into()
            } else {
                value
            }
        };
        out.push(json!({
            "id": format!("pagerduty:{}", text(field(entry, "id"))),
            "source": "pagerduty", "kind": "incident-action", "at": text(field(entry, "created_at")),
            "title": format!("{title}: {summary}"), "actor": "me", "status": status,
            "url": text(field(incident, "html_url")), "thread": format!("pagerduty:{}", text(field(incident, "id"))),
            "tags": ["ownership"], "text": summary, "original": entry,
        }));
    }
    Ok(out)
}

fn with_store_margin(transport: &Transport) -> Transport {
    match transport {
        Transport::Network {
            deadline: Some(end),
        } => Transport::Network {
            deadline: end.checked_sub(STORE_MARGIN),
        },
        other => other.clone(),
    }
}

/// Credentials and listed IDs live only for this pull. A second connector
/// can share an origin without sharing an account.
struct PageAccount {
    api: String,
    auth: [(&'static str, String); 2],
}

#[derive(Default)]
struct PageLists {
    listed: BTreeSet<String>,
    accounts: BTreeMap<String, Vec<PageAccount>>,
}

impl PageAccount {
    fn lookup(
        &self,
        transport: &Transport,
        id: &str,
        allowed: Option<&[String]>,
    ) -> std::result::Result<Value, String> {
        let url = format!("{}/incidents/{id}", self.api);
        let answer =
            transport
                .get_json_once(&url, &self.auth, allowed)
                .map_err(|error| match error.status {
                    Some(code) => format!("HTTP {code}"),
                    None if error.class == "TimeoutError" => "timeout".into(),
                    None => "answer not understood".into(),
                })?;
        let page = &answer["incident"];
        if page["id"].as_str() != Some(id)
            || !matches!(
                page["status"].as_str(),
                Some("triggered" | "acknowledged" | "resolved")
            )
            || page["created_at"]
                .as_str()
                .and_then(careerbrew_vault::clock::aware_at)
                .is_none()
        {
            return Err("answer not understood".into());
        }
        Ok(page_event(page))
    }
}

/// The owner's last completed detail check. Replaced on each check, including
/// an empty list on recovery. The vault protects the IDs like feed events.
const UNCHECKED: &str = "work/feed/unchecked.json";

impl PageLists {
    fn finish(
        self,
        root: &Path,
        components: &dyn ComponentProvider,
        stats: &mut Value,
    ) -> Option<(String, BTreeSet<String>)> {
        if self.accounts.is_empty() {
            return None;
        }
        // All source results are already stored. Preserve them even if the
        // follow-up read or write fails. Only the static error class is safe.
        let mut affected = BTreeSet::new();
        let note = match self.check_missing(root, components, stats, &mut affected) {
            Ok(None) => return None,
            Ok(Some(note)) => note,
            Err(error) => {
                affected.extend(self.accounts.into_keys());
                let message = format!("pagerduty: missing pages could not be checked ({}). They stay open. The next pull tries again.", error.class);
                redacted_reason(root, &message).unwrap_or_else(|_| {
                    "pagerduty: missing pages could not be checked. The next pull tries again."
                        .into()
                })
            }
        };
        match stats["notes"].as_array_mut() {
            Some(all) => all.push(json!(note)),
            None => stats["notes"] = json!([note]),
        }
        Some((note, affected))
    }

    fn check_missing(
        &self,
        root: &Path,
        components: &dyn ComponentProvider,
        stats: &mut Value,
        affected: &mut BTreeSet<String>,
    ) -> Result<Option<String>> {
        // Other sources may have used all of the list reader's time.
        // Every account and incident shares this one new deadline.
        let transport = Transport::from_env().within(Duration::from_secs(20));
        let mut asks = crate::feed::open_asks(root, None, false)?;
        asks.retain(|row| {
            row["source"] == "pagerduty"
                && row["kind"] == "page"
                && matches!(row["status"].as_str(), Some("triggered" | "acknowledged"))
                && !self.listed.contains(&text(row.get("id")))
        });
        asks.sort_by_cached_key(|row| {
            std::cmp::Reverse((
                row["at"]
                    .as_str()
                    .and_then(careerbrew_vault::clock::aware_at),
                text(row.get("id")),
            ))
        });
        // Start at the first skipped page still open. Only current asks
        // supply request IDs. A stale or damaged queue cannot add requests.
        if let Ok(previous) = crate::read_json(root, UNCHECKED, json!([])) {
            let positions: BTreeMap<_, _> = asks
                .iter()
                .enumerate()
                .map(|(i, row)| (text(row.get("id")), i))
                .collect();
            if let Some(start) = previous
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .find_map(|id| positions.get(id))
            {
                asks.rotate_left(*start);
            }
        }
        let allowed = careerbrew_sources::allowed_hosts()?;
        let mut remaining = 20;
        let mut updates = BTreeMap::<String, Vec<Value>>::new();
        let mut unchecked = Vec::new();
        let mut attempted = Vec::new();
        let mut reasons = BTreeSet::new();
        'pages: for row in asks {
            let origin = text(row.get("origin")).pipe_empty("user");
            let Some(accounts) = self.accounts.get(&origin) else {
                continue;
            };
            let mut skipped = false;
            let mut reason = String::from("answer not understood");
            if let Some(id) = row["id"]
                .as_str()
                .and_then(|s| s.strip_prefix("pagerduty:"))
                .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric()))
            {
                for (index, account) in accounts.iter().enumerate() {
                    if transport.expired() {
                        skipped = index == 0;
                        reason = "timeout".into();
                        break;
                    }
                    if remaining == 0 {
                        skipped = index == 0;
                        reason = "20-request limit".into();
                        break;
                    }
                    remaining -= 1;
                    match account.lookup(&transport, id, allowed.as_deref()) {
                        Ok(page) => {
                            updates.entry(origin).or_default().push(page);
                            continue 'pages;
                        }
                        Err(error) => reason = error,
                    }
                }
            }
            affected.insert(origin);
            if skipped {
                unchecked.push(text(row.get("id")));
            } else {
                attempted.push(text(row.get("id")));
            }
            reasons.insert(reason);
        }
        for (origin, items) in updates {
            let result = crate::feed::ingest(root, &items, &origin, "pagerduty", &[], components)?;
            for key in ["new", "updated"] {
                stats[key] = json!(
                    stats[key].as_u64().unwrap_or_default()
                        + result[key].as_u64().unwrap_or_default()
                );
            }
        }
        // Retry the unvisited tail before any page that had its turn.
        unchecked.extend(attempted);
        let unknown = unchecked.len();
        if unknown > 0 || root.join(UNCHECKED).exists() {
            crate::write_json_if_changed(root, UNCHECKED, &json!(unchecked))?;
        }
        if unknown > 0 {
            let pages = if unknown == 1 { "page" } else { "pages" };
            let mut reasons = reasons.into_iter().collect::<Vec<_>>();
            reasons.sort_by_key(|reason| reason != "timeout");
            let reasons = reasons.into_iter().take(3).collect::<Vec<_>>().join(", ");
            let note = format!("pagerduty: {unknown} {pages} could not be checked ({reasons}). Kept open. IDs: careerbrew data show work/feed/unchecked.json. If resolved: careerbrew work feed mark <id> done.");
            return Ok(Some(careerbrew_policy::redact(
                &note,
                &redaction_terms(root)?,
            )));
        }
        Ok(None)
    }
}

pub fn pagerduty(
    transport: &Transport,
    cfg: &Value,
    notes: &mut Vec<String>,
) -> Result<Vec<Value>> {
    pagerduty_with_pages(transport, cfg, notes, None)
}

fn pagerduty_with_pages(
    transport: &Transport,
    cfg: &Value,
    notes: &mut Vec<String>,
    lists: Option<&std::sync::Mutex<PageLists>>,
) -> Result<Vec<Value>> {
    let token = transport::secret(&text(field(cfg, "token")))?;
    let auth = [
        ("Authorization", format!("Token token={token}")),
        ("Accept", "application/vnd.pagerduty+json;version=2".into()),
    ];
    let api = api(cfg, "https://api.pagerduty.com");
    let who = get(transport, &format!("{api}/users/me"), &auth)?;
    let me = text(field(object(&who, "user"), "id"));
    if me.is_empty() {
        return Err(FeedError::new(
            "ConnectorError",
            "pagerduty: /users/me has no user",
        ));
    }
    let (start, end) = window(feed_days(cfg)?)?;
    let base = format!(
        "{api}/incidents?user_ids%5B%5D={me}&since={}&until={}&time_zone=UTC&limit=100",
        iso(start),
        iso(end)
    );
    let incidents = paged(
        transport,
        &auth,
        ("pagerduty: the list of incidents", "incidents"),
        base.clone(),
        pagerduty_next(&base, "incidents"),
        notes,
    )?;
    let mut out = incidents.iter().map(page_event).collect::<Vec<_>>();
    if let Some(lists) = lists {
        let mut lists = lists.lock().expect("PagerDuty lists");
        lists
            .listed
            .extend(out.iter().map(|row| text(row.get("id"))));
        let origin = text(cfg.get("origin")).pipe_empty("user");
        let accounts = lists.accounts.entry(origin).or_default();
        if !accounts.iter().any(|a| a.api == api && a.auth == auth) {
            accounts.push(PageAccount {
                api: api.clone(),
                auth: auth.clone(),
            });
        }
    }
    out.extend(pagerduty_actions(
        transport, &api, &auth, &me, start, end, notes,
    )?);
    Ok(out)
}

fn page_event(incident: &Value) -> Value {
    let id = text(field(incident, "id"));
    let title = {
        let title = text(field(incident, "title"));
        let summary = text(field(incident, "summary"));
        if !title.is_empty() {
            title
        } else if !summary.is_empty() {
            summary
        } else {
            "an incident".into()
        }
    };
    json!({
        "id": format!("pagerduty:{id}"), "source": "pagerduty", "kind": "page",
        "at": text(field(incident, "created_at")), "title": format!("Page: {title}"),
        "actor": "other", "to_me": true, "channel": text(field(object(incident, "service"), "summary")),
        "status": text(field(incident, "status")), "importance": text(field(incident, "urgency")),
        "url": text(field(incident, "html_url")), "thread": format!("pagerduty:{id}"),
        "tags": ["ownership"], "text": text(field(incident, "title")), "original": incident,
    })
}

pub fn outlook(transport: &Transport, cfg: &Value, notes: &mut Vec<String>) -> Result<Vec<Value>> {
    let allowed = careerbrew_sources::allowed_hosts()?;
    let auth = [
        bearer(&transport::outlook_bearer(
            transport,
            cfg,
            allowed.as_deref(),
        )?),
        ("Prefer", r#"outlook.timezone="UTC""#.into()),
    ];
    let api = api(cfg, "https://graph.microsoft.com/v1.0");
    let me = get(transport, &format!("{api}/me"), &auth)?;
    let mine = ["mail", "userPrincipalName"]
        .into_iter()
        .map(|key| text(field(&me, key)).to_lowercase())
        .filter(|value| !value.is_empty())
        .collect::<Vec<_>>();
    let (start, end) = window(feed_days(cfg)?)?;
    let calendar = paged(transport, &auth, ("outlook: the list of calendar entries", "value"), format!("{api}/me/calendarView?startDateTime={}&endDateTime={}&$select=id,subject,start,isOrganizer,isCancelled,sensitivity,organizer,webLink&$top=200", iso(start), iso(end)), graph_next, notes)?;
    let mut out = Vec::new();
    for event in &calendar {
        let id = text(field(event, "id"));
        if truthy(field(event, "isCancelled")) || id.is_empty() {
            continue;
        }
        let subject = {
            let value = text(field(event, "subject"));
            if value.is_empty() {
                "Meeting".into()
            } else {
                value
            }
        };
        let organizer = truthy(field(event, "isOrganizer"));
        let at = text(field(object(event, "start"), "dateTime"))
            .chars()
            .take(19)
            .collect::<String>()
            + "Z";
        out.push(json!({
            "id": format!("outlook:{id}"), "source": "outlook", "kind": "meeting", "at": at,
            "title": if organizer { format!("Organized: {subject}") } else { format!("Meeting: {subject}") },
            "actor": if organizer { "me" } else { "other" }, "to_me": !organizer,
            "from": text(field(object(object(event, "organizer"), "emailAddress"), "name")),
            "url": text(field(event, "webLink")), "thread": format!("outlook:{id}"),
            "personal": matches!(text(field(event, "sensitivity")).as_str(), "personal" | "private"),
            "tags": source_connectors::meeting_tags(&subject), "text": subject, "original": event,
        }));
    }
    let mail = paged(transport, &auth, ("outlook: the list of mail", "value"), format!("{api}/me/messages?$select=id,conversationId,subject,from,toRecipients,receivedDateTime,importance,flag,webLink&$top=100&$orderby=receivedDateTime%20desc&$filter=receivedDateTime%20ge%20{}", iso(start)), graph_next, notes)?;
    let no_reply = Regex::new(r"^(?:no-?reply|do-?not-?reply|notifications?|alerts?|mailer-daemon|bounces?)(?:[+._-].*)?$").expect("no-reply regex");
    for message in &mail {
        let sender = object(object(message, "from"), "emailAddress");
        let address = text(field(sender, "address")).to_lowercase();
        let subject = {
            let value = text(field(message, "subject"));
            if value.is_empty() {
                "(no subject)".into()
            } else {
                value
            }
        };
        let actor = if mine.contains(&address) {
            "me"
        } else if no_reply.is_match(address.split('@').next().unwrap_or_default()) {
            "bot"
        } else {
            "other"
        };
        let recipients = rows(message, "toRecipients")
            .iter()
            .map(|row| text(field(object(row, "emailAddress"), "address")).to_lowercase())
            .collect::<Vec<_>>();
        let id = text(field(message, "id"));
        let conversation = {
            let value = text(field(message, "conversationId"));
            if value.is_empty() {
                id.clone()
            } else {
                value
            }
        };
        out.push(json!({
            "id": format!("outlook:mail:{id}"), "source": "outlook", "kind": "mail",
            "at": text(field(message, "receivedDateTime")),
            "title": if actor == "me" { format!("You sent: {subject}") } else { format!("Mail from {}: {subject}", { let name = text(field(sender, "name")); if name.is_empty() { address.clone() } else { name } }) },
            "actor": actor, "to_me": recipients.iter().any(|to| mine.contains(to)) && actor != "me",
            "from": address, "status": if text(field(object(message, "flag"), "flagStatus")) == "flagged" { "flagged" } else { "" },
            "importance": text(field(message, "importance")), "url": text(field(message, "webLink")),
            "thread": format!("outlook:conv:{conversation}"), "text": subject, "original": message,
        }));
    }
    Ok(out)
}

pub fn read(transport: &Transport, cfg: &Value, notes: &mut Vec<String>) -> Result<Vec<Value>> {
    read_with_pages(transport, cfg, notes, None)
}

fn read_with_pages(
    transport: &Transport,
    cfg: &Value,
    notes: &mut Vec<String>,
    lists: Option<&std::sync::Mutex<PageLists>>,
) -> Result<Vec<Value>> {
    let kind = text(field(cfg, "kind"));
    if let Ok(mode) = std::env::var("CAREERBREW_RUST13_SOURCE_FAILURE") {
        let marker = if mode == "root-only" {
            "CANARYSOURCE"
        } else {
            "CANARYSOURCE CANARYPLUGIN"
        };
        return Err(FeedError::new(
            "RuntimeError",
            format!("{marker} {}", "x".repeat(250)),
        ));
    }
    let policy = careerbrew_setup::plugins::effective_policy()?;
    if let Some(allowed) = field(&policy, "allowed_connectors").and_then(Value::as_array) {
        if !allowed.iter().any(|allowed| text(Some(allowed)) == kind) {
            let names = allowed
                .iter()
                .map(|v| format!("'{}'", text(Some(v))))
                .collect::<Vec<_>>()
                .join(", ");
            return Err(FeedError::new(
                "ConnectorError",
                format!("connector {kind} is not allowed by plugin policy (allowed: [{names}])"),
            ));
        }
    }
    // Rejects a literal token in the config.
    careerbrew_sources::secret_backend(&text(field(cfg, "token")))?;
    let items = match kind.as_str() {
        "slack" => slack(transport, cfg, notes),
        "pagerduty" => pagerduty_with_pages(transport, cfg, notes, lists),
        "outlook" => outlook(transport, cfg, notes),
        _ => Err(FeedError::new(
            "KeyError",
            format!("unknown connector {kind}"),
        )),
    };
    if let Err(error) = &items {
        let (event, status) = match error.class {
            "MissingSecretError" => ("secret.missing", None),
            "ReconnectNeeded" => ("connector.reconnect", Some("expired")),
            _ => ("", None),
        };
        if !event.is_empty() {
            let source = match status {
                Some(_) => kind.clone(),
                None => careerbrew_sources::secret_backend(&text(field(cfg, "token")))?.to_owned(),
            };
            let mut fields = vec![("source_kind", Canon::Str(source))];
            if let Some(status) = status {
                fields.push(("status", Canon::Str(status.into())));
            }
            emit(&crate::root()?, event, fields)?;
        }
    }
    let items = items?;
    let status = if notes.is_empty() { "ok" } else { "partial" };
    emit(
        &crate::root()?,
        "connector.feed",
        vec![
            ("source_kind", Canon::Str(kind)),
            ("status", Canon::Str(status.into())),
            ("items", Canon::Int(items.len().into())),
        ],
    )?;
    Ok(items)
}

/// The private terms every outgoing text is redacted with, from the shared
/// reader. An error, and no shorter list, when it cannot read one input.
pub fn redaction_terms(root: &Path) -> Result<Vec<String>> {
    careerbrew_setup::redaction::terms_or_reason(root).map_err(FeedError::value)
}

fn redacted_reason(root: &Path, message: &str) -> Result<String> {
    let terms = redaction_terms(root)?;
    Ok(careerbrew_policy::redact(message, &terms)
        .chars()
        .take(200)
        .collect())
}

pub fn inventory(root: &Path) -> Result<Vec<Value>> {
    let mut out = Vec::new();
    for (path, key) in [
        ("work/sources.yaml", "sources"),
        ("work/connectors.yaml", "connectors"),
    ] {
        let config = read_yaml(root, path, json!({}))?;
        out.extend(rows(&config, key).iter().map(|row| {
            let mut row = row.clone();
            row["origin"] = json!("user");
            row
        }));
    }
    let context = crate::context()?;
    let store = context.store();
    for plugin in careerbrew_setup::plugins::installed()? {
        let Some(provides) = field(&plugin.manifest, "provides") else {
            continue;
        };
        let Some(resources) = field(provides, "evidence_sources") else {
            continue;
        };
        let resources = if let Some(resources) = resources.as_array() {
            resources.clone()
        } else {
            vec![resources.clone()]
        };
        let origin = field(&plugin.entry, "origin")
            .cloned()
            .unwrap_or_else(|| json!(""));
        for resource in resources {
            let pattern = plugin
                .root
                .join(text(Some(&resource)))
                .to_string_lossy()
                .into_owned();
            let mut matches = glob::glob(&pattern)
                .map_err(|_| FeedError::value("invalid plugin resource pattern"))?
                .collect::<std::result::Result<Vec<_>, _>>()
                .map_err(|_| FeedError::value("invalid plugin resource"))?;
            matches.sort();
            for matched in matches {
                let mut files = if matched.is_dir() {
                    let mut files = Vec::new();
                    collect_files(&matched, &mut files)?;
                    files
                } else {
                    vec![matched]
                };
                files.sort();
                for file in files {
                    if !file.is_file() {
                        continue;
                    }
                    let data = careerbrew_setup::value::from_canon(&store.read_yaml(
                        &file,
                        careerbrew_vault::canon::Canon::Map(Vec::new()),
                        true,
                    )?);
                    for key in ["sources", "connectors"] {
                        out.extend(rows(&data, key).iter().map(|row| {
                            let mut row = row.clone();
                            row["origin"] = origin.clone();
                            row
                        }));
                    }
                }
            }
        }
    }
    Ok(out)
}

fn collect_files(root: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    for entry in std::fs::read_dir(root)? {
        let path = entry?.path();
        if path.is_dir() {
            collect_files(&path, out)?;
        } else if path.is_file() {
            out.push(path);
        }
    }
    Ok(())
}

/// Python gives up on the whole source at its limit, so a late answer and a
/// late failure (a slow Keychain) both read as a timeout.
fn unless_late<T>(late: bool, answer: Result<T>) -> Result<T> {
    if late {
        return Err(FeedError::new("TimeoutError", "source read timed out"));
    }
    answer
}

pub fn pull(root: &Path, components: &dyn ComponentProvider) -> Result<Value> {
    pull_configured(root, &inventory(root)?, components)
}

struct SourceRead {
    deadline: Instant,
    items: mpsc::Receiver<Answer>,
}

impl SourceRead {
    fn start(transport: &Transport, cfg: &Value, read: &Reader, limit: Duration) -> Self {
        let transport = transport.within(limit);
        let deadline = Instant::now() + limit;
        let read = read.clone();
        let cfg = cfg.clone();
        let (send, items) = mpsc::sync_channel(1);
        std::thread::spawn(move || {
            let mut notes = Vec::new();
            let result = read(&transport, &cfg, &mut notes);
            let _ = send.send((unless_late(transport.expired(), result), notes));
        });
        Self { deadline, items }
    }

    fn finish(self) -> Answer {
        self.items
            .recv_timeout(self.deadline.saturating_duration_since(Instant::now()))
            .unwrap_or_else(|_| {
                let late = FeedError::new("TimeoutError", "source read timed out");
                (Err(late), Vec::new())
            })
    }
}

/// Use exactly the source set checked before the first connector call.
pub fn pull_configured(
    root: &Path,
    config: &[Value],
    components: &dyn ComponentProvider,
) -> Result<Value> {
    Ok(pull_with_page_note(root, config, components, None)?.0)
}

/// Only the bounded page summary is safe for the watcher log. Other source
/// notes can include error messages from remote services.
pub fn pull_with_page_note(
    root: &Path,
    config: &[Value],
    components: &dyn ComponentProvider,
    partial: Option<crate::unread::MissingList>,
) -> Result<(Value, Option<String>)> {
    let lists = Arc::new(std::sync::Mutex::new(PageLists::default()));
    let collecting = lists.clone();
    let read: Reader = Arc::new(move |transport, cfg, notes| {
        validate_fields(cfg)?;
        read_with_pages(transport, cfg, notes, Some(&collecting))
    });
    pull_reading(
        root,
        config,
        components,
        &read,
        PULL_TIMEOUT,
        &lists,
        partial,
    )
}

/// Check the fields before this connector can look up credentials or send a request.
pub fn validate_fields(cfg: &Value) -> Result<()> {
    let token = cfg["token"]
        .as_str()
        .ok_or_else(|| FeedError::value("token must be a reference"))?;
    careerbrew_sources::secret_backend(token)?;
    feed_days(cfg)?;
    if cfg["kind"] == "slack" {
        slack_queries(cfg)?;
    } else if let Some(value) = cfg.get("api") {
        let address = value
            .as_str()
            .ok_or_else(|| FeedError::value("api must be a URL"))?;
        careerbrew_sources::http::parse_url(address)
            .map_err(|_| FeedError::value("invalid api URL"))?;
    }
    Ok(())
}

/// The items of one source, and what names a list that is not complete.
type Answer = (Result<Vec<Value>>, Vec<String>);

/// One connector read. A test passes slow and late ones.
type Reader = Arc<dyn Fn(&Transport, &Value, &mut Vec<String>) -> Result<Vec<Value>> + Send + Sync>;

fn pull_reading(
    root: &Path,
    config: &[Value],
    components: &dyn ComponentProvider,
    read: &Reader,
    limit: Duration,
    lists: &std::sync::Mutex<PageLists>,
    partial: Option<crate::unread::MissingList>,
) -> Result<(Value, Option<String>)> {
    let transport = Transport::from_env();
    let selected: Vec<_> = config
        .iter()
        .filter_map(|cfg| {
            let kind = cfg["kind"].as_str()?;
            ["slack", "pagerduty", "outlook"]
                .contains(&kind)
                .then_some((kind, cfg))
        })
        .collect();
    let mut queued = BTreeMap::<_, VecDeque<_>>::new();
    for (kind, cfg) in &selected {
        queued.entry(*kind).or_default().push_back(*cfg);
    }
    // Independent kinds read in parallel. Repeated kinds and all writes
    // follow configuration order.
    let mut active: BTreeMap<_, _> = queued
        .iter_mut()
        .filter_map(|(kind, queue)| {
            queue
                .pop_front()
                .map(|cfg| (*kind, SourceRead::start(&transport, cfg, read, limit)))
        })
        .collect();
    let mut not_stored: Vec<String> = Vec::new();
    let mut faults = crate::unread::Pull::new();
    let mut page_sources = BTreeMap::new();
    let mut stats =
        json!({"sources": selected.len(), "new": 0, "updated": 0, "errors": 0, "reasons": []});
    let origin_of = |cfg: &Value| text(field(cfg, "origin")).pipe_empty("user");
    let mut counts = BTreeMap::<(String, &str), usize>::new();
    for (kind, cfg) in &selected {
        *counts.entry((origin_of(cfg), *kind)).or_default() += 1;
    }
    let mut places = BTreeMap::<(String, &str), usize>::new();
    for (kind, cfg) in selected {
        let source = active.remove(kind).expect("one source read per kind");
        let (items, notes) = source.finish();
        let origin = origin_of(cfg);
        let place = places.entry((origin.clone(), kind)).or_default();
        *place += 1;
        let of = counts[&(origin.clone(), kind)];
        let at = (origin.clone(), kind.to_owned(), *place, of);
        match items.and_then(|items| {
            crate::feed::ingest(root, &items, &origin, kind, &[kind.to_owned()], components)
        }) {
            Ok(result) => {
                // The check spans accounts. Show it once per affected origin,
                // beside a successful list, preserving any sign-in failures.
                if kind == "pagerduty" {
                    page_sources
                        .entry(origin.clone())
                        .or_insert_with(|| at.clone());
                }
                stats["new"] = json!(
                    stats["new"].as_i64().unwrap_or_default()
                        + result["new"].as_i64().unwrap_or_default()
                );
                stats["updated"] = json!(
                    stats["updated"].as_i64().unwrap_or_default()
                        + result["updated"].as_i64().unwrap_or_default()
                );
                for note in notes {
                    // A note can end with an error text, which can name an
                    // address. The saved one is cut before any term is hidden.
                    let saved = match note.split_once(" is not complete: ") {
                        Some((list, _)) => format!("{list} is not complete"),
                        None => note.clone(),
                    };
                    faults
                        .entry(at.clone())
                        .or_default()
                        .notes
                        .push(redacted_reason(root, &saved)?);
                    let note = json!(redacted_reason(root, &note)?);
                    match stats["notes"].as_array_mut() {
                        Some(all) => all.push(note),
                        None => stats["notes"] = json!([note]),
                    }
                }
            }
            Err(error) => {
                faults.entry(at).or_default().error = Some((
                    error.class,
                    crate::unread::fix(cfg, error.class, &error.message),
                ));
                if error.class == "TimeoutError" {
                    if !not_stored.iter().any(|name| name == kind) {
                        not_stored.push(kind.to_owned());
                    }
                } else {
                    crate::feed::note_failure(root, kind)?;
                }
                stats["errors"] = json!(stats["errors"].as_i64().unwrap_or_default() + 1);
                let reason = redacted_reason(root, &error.message)?;
                stats["reasons"]
                    .as_array_mut()
                    .expect("reason list")
                    .push(json!(format!("{kind}: {reason}")));
                emit(
                    root,
                    "work.feed.error",
                    vec![
                        ("source_kind", Canon::Str(kind.to_owned())),
                        ("error", Canon::Str(error.class.into())),
                        ("story", Canon::Str("us-61".into())),
                    ],
                )?;
            }
        }
        if let Some(next) = queued.get_mut(kind).and_then(VecDeque::pop_front) {
            active.insert(kind, SourceRead::start(&transport, next, read, limit));
        }
    }
    for kind in &not_stored {
        crate::feed::note_failure(root, kind)?;
    }
    if !not_stored.is_empty() {
        stats["not_stored"] = json!(not_stored);
    }
    let lists = std::mem::take(&mut *lists.lock().expect("PagerDuty lists"));
    let summary = lists
        .finish(root, components, &mut stats)
        .map(|(note, affected)| {
            for origin in affected {
                if let Some(at) = page_sources.remove(&origin) {
                    faults.entry(at).or_default().notes.push(note.clone());
                }
            }
            note
        });
    // The items are stored by now, so this list stops no pull (#3332).
    if crate::unread::record(root, faults, partial.map(|missing| (missing, &counts))).is_err() {
        let note = json!(crate::unread::NOT_SAVED);
        match stats["notes"].as_array_mut() {
            Some(all) => all.push(note),
            None => stats["notes"] = json!([note]),
        }
    }
    emit(
        root,
        "work.feed.pull",
        vec![
            ("status", Canon::Str("ok".into())),
            (
                "sources",
                Canon::Int(stats["sources"].as_i64().unwrap_or_default().into()),
            ),
            (
                "new",
                Canon::Int(stats["new"].as_i64().unwrap_or_default().into()),
            ),
            (
                "errors",
                Canon::Int(stats["errors"].as_i64().unwrap_or_default().into()),
            ),
        ],
    )?;
    Ok((stats, summary))
}

trait EmptyDefault {
    fn pipe_empty(self, default: &str) -> String;
}

impl EmptyDefault for String {
    fn pipe_empty(self, default: &str) -> String {
        if self.is_empty() {
            default.into()
        } else {
            self
        }
    }
}

#[cfg(test)]
mod late_tests {
    use super::*;

    #[test]
    fn a_late_source_reads_as_a_timeout() {
        let slow_secret = Err::<(), _>(FeedError::new("TimeoutError", "security did not answer"));
        for answer in [Ok(()), slow_secret] {
            let late = unless_late(true, answer).unwrap_err();
            assert_eq!(late.class, "TimeoutError");
            assert_eq!(late.message, "source read timed out");
        }
        assert!(unless_late(false, Ok(())).is_ok());
    }
}

#[cfg(test)]
mod pull_tests {
    use super::*;
    use crate::synthetic::SyntheticComponents;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Barrier, Mutex, MutexGuard, PoisonError};

    /// One test at a time: the store reads its home from the environment.
    static HOME: Mutex<()> = Mutex::new(());

    fn home(name: &str) -> (PathBuf, MutexGuard<'static, ()>) {
        let held = HOME.lock().unwrap_or_else(PoisonError::into_inner);
        let root = std::env::temp_dir().join(format!("cb-pull-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join(".plaintext"), "").unwrap();
        std::env::set_var("CAREERBREW_HOME", &root);
        std::env::set_var("CAREERBREW_EVENTS", "off");
        (root, held)
    }

    fn item(cfg: &Value, id: &str) -> Value {
        json!({
            "id": id, "source": cfg["kind"], "kind": "mention",
            "at": now_utc().format("%Y-%m-%dT%H:%M:%SZ").to_string(),
            "title": cfg["origin"], "actor": "other",
        })
    }

    fn pull(root: &Path, config: &[Value], read: Reader, limit: Duration) -> Value {
        pull_reading(
            root,
            config,
            &SyntheticComponents,
            &read,
            limit,
            &Mutex::default(),
            None,
        )
        .unwrap()
        .0
    }

    #[test]
    fn a_slow_second_source_does_not_spend_the_page_check_deadline() {
        use std::io::{BufRead, BufReader, Write};
        use std::net::TcpListener;

        let (root, _held) = home("page-time");
        let page = page_event(&json!({"id":"P1", "status":"triggered",
            "created_at":"2026-10-19T10:00:00Z"}));
        crate::feed::ingest(
            &root,
            &[page],
            "user",
            "pagerduty",
            &[],
            &SyntheticComponents,
        )
        .unwrap();
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let api = format!("http://{}", server.local_addr().unwrap());
        let responder = std::thread::spawn(move || {
            for link in server.incoming() {
                let mut link = link.unwrap();
                let mut lines = BufReader::new(&link).lines();
                let first = lines.next().unwrap().unwrap();
                while !lines.next().unwrap().unwrap().is_empty() {}
                let body = match first
                    .split_whitespace()
                    .nth(1)
                    .unwrap()
                    .split('?')
                    .next()
                    .unwrap()
                {
                    "/users/me" => r#"{"user":{"id":"U1"}}"#,
                    "/incidents" => r#"{"incidents":[]}"#,
                    "/users/U1/log_entries" => r#"{"log_entries":[]}"#,
                    "/incidents/P1" => {
                        r#"{"incident":{"id":"P1","status":"resolved","created_at":"2026-10-19T10:00:00Z"}}"#
                    }
                    _ => panic!("{first}"),
                };
                write!(
                    link,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
                if first.contains("/incidents/P1 ") {
                    break;
                }
            }
        });
        std::env::set_var("SYNTH_PAGE_TOKEN", "synthetic");
        let config = [
            json!({"kind":"pagerduty","api":api,"token":"env:SYNTH_PAGE_TOKEN"}),
            json!({"kind":"slack","origin":"user"}),
        ];
        let lists = Arc::new(Mutex::new(PageLists::default()));
        let collecting = lists.clone();
        let ready = Barrier::new(2);
        let read: Reader = Arc::new(move |transport, cfg, notes| {
            if cfg["kind"] == "pagerduty" {
                let pages = pagerduty_with_pages(transport, cfg, notes, Some(&collecting));
                ready.wait();
                pages
            } else {
                ready.wait();
                std::thread::sleep(Duration::from_millis(30));
                Ok(vec![item(cfg, "slack:1")])
            }
        });
        // The old detail deadline expired ten milliseconds after the list started.
        let (stats, summary) = pull_reading(
            &root,
            &config,
            &SyntheticComponents,
            &read,
            STORE_MARGIN + Duration::from_millis(10),
            &lists,
            None,
        )
        .unwrap();
        std::env::remove_var("SYNTH_PAGE_TOKEN");
        assert!(summary.is_none());
        assert_eq!(stats["errors"], 0, "{stats}");
        assert_eq!(stats["new"], 1, "{stats}");
        assert_eq!(stats["updated"], 1, "{stats}");
        assert!(crate::feed::load(&root)
            .unwrap()
            .iter()
            .any(|row| row["id"] == "pagerduty:P1" && row["status"] == "resolved"));
        responder.join().unwrap();
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn unreadable_pages_keep_the_finished_pull_and_add_one_note() {
        let (root, _held) = home("page-error");
        let mut lists = PageLists::default();
        lists.accounts.insert("user".into(), Vec::new());
        let stats = json!({"sources":2,"new":3,"updated":1,"errors":1,
            "reasons":["another source failed"],"notes":["earlier note"]});
        let path = crate::feed::events_path(&root);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "{broken").unwrap();
        let mut result = stats.clone();
        let (summary, affected) = lists
            .finish(&root, &SyntheticComponents, &mut result)
            .unwrap();
        let note = result["notes"].as_array_mut().unwrap().pop().unwrap();
        assert!(affected.contains("user"));
        assert_eq!(note, summary);
        assert_eq!(result, stats);
        assert_eq!(note,"pagerduty: missing pages could not be checked (StoreError). They stay open. The next pull tries again.");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn three_slow_sources_read_at_the_same_time() {
        let (root, _held) = home("overlap");
        let config =
            ["slack", "pagerduty", "outlook"].map(|kind| json!({"kind": kind, "origin": kind}));
        // Each read waits for the other two: reads in a row would all time out.
        // They then end in reverse order. A shared id shows the store order:
        // the source that the configuration lists later writes later.
        let barrier = Barrier::new(3);
        let turn = AtomicUsize::new(0);
        let read: Reader = Arc::new(move |_, cfg, _| {
            barrier.wait();
            let kind = cfg["kind"].as_str().unwrap_or_default();
            let (rank, shared): (usize, &[&str]) = match kind {
                "outlook" => (0, &["shared:b"]),
                "pagerduty" => (1, &["shared:a", "shared:b"]),
                _ => (2, &["shared:a"]),
            };
            while turn.load(Ordering::SeqCst) != rank {
                std::thread::sleep(Duration::from_millis(1));
            }
            turn.fetch_add(1, Ordering::SeqCst);
            let own = format!("{kind}:1");
            let ids = std::iter::once(own.as_str()).chain(shared.iter().copied());
            Ok(ids.map(|id| item(cfg, id)).collect())
        });
        let stats = pull(&root, &config, read, Duration::from_secs(10));
        assert_eq!(stats["errors"], 0, "{stats}");
        assert_eq!(stats["sources"], 3);
        assert_eq!((&stats["new"], &stats["updated"]), (&json!(5), &json!(2)));
        let rows = crate::feed::load(&root).unwrap();
        for (id, origin) in [
            ("slack:1", "slack"),
            ("pagerduty:1", "pagerduty"),
            ("outlook:1", "outlook"),
        ] {
            let row = rows.iter().find(|row| row["id"] == id).unwrap();
            assert_eq!(row["origin"], origin);
        }
        for (id, last) in [("shared:a", "pagerduty"), ("shared:b", "outlook")] {
            let row = rows.iter().find(|row| row["id"] == id).unwrap();
            assert_eq!(row["title"], last);
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_late_source_is_dropped_and_the_others_are_stored() {
        let (root, _held) = home("late");
        let kinds = ["slack", "pagerduty", "outlook"];
        let slack = ["slack".to_owned()];
        crate::feed::ingest(&root, &[], "user", "slack", &slack, &SyntheticComponents).unwrap();
        let config = kinds.map(|kind| json!({"kind": kind}));
        let (release, wait) = mpsc::channel::<()>();
        let wait = Mutex::new(wait);
        let read: Reader = Arc::new(move |_, cfg, _| {
            if cfg["kind"] == "slack" {
                let _ = wait.lock().unwrap().recv();
                return Ok(vec![item(cfg, "slack:late")]);
            }
            Ok(Vec::new())
        });
        let stats = pull(&root, &config, read, Duration::from_secs(2));
        drop(release);
        assert_eq!(stats["not_stored"], json!(["slack"]), "{stats}");
        assert_eq!(stats["errors"], 1);
        assert!(crate::feed::load(&root).unwrap().is_empty());
        let required = kinds.map(String::from);
        let cycle = crate::feed::mark_cycle(&root, Some(&required), &SyntheticComponents).unwrap();
        assert_eq!(cycle["not_stored"], json!(["slack"]), "{cycle}");
        assert_eq!(cycle["stored"], json!(["outlook", "pagerduty", "slack"]));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn sources_of_one_kind_keep_the_configuration_order() {
        let (root, _held) = home("order");
        let config = [
            json!({"kind": "outlook", "origin": "first"}),
            json!({"kind": "outlook", "origin": "second"}),
            json!({"kind": "slack", "origin": "third"}),
        ];
        let first_done = AtomicBool::new(false);
        let both = Barrier::new(2);
        // The first outlook read and the slack read overlap. The second
        // outlook read starts only after the first one ended.
        let read: Reader = Arc::new(move |_, cfg, _| {
            let origin = cfg["origin"].as_str().unwrap_or_default();
            if origin == "second" {
                assert!(first_done.load(Ordering::SeqCst));
            } else {
                both.wait();
            }
            if origin == "first" {
                first_done.store(true, Ordering::SeqCst);
            }
            // A shared id shows the store order: the later write wins.
            let shared: &[&str] = match origin {
                "first" => &["shared:a"],
                "second" => &["shared:a", "shared:b"],
                _ => &["shared:b"],
            };
            let own = format!("{origin}:1");
            let ids = std::iter::once(own.as_str()).chain(shared.iter().copied());
            Ok(ids.map(|id| item(cfg, id)).collect())
        });
        let stats = pull(&root, &config, read, Duration::from_secs(10));
        assert_eq!(stats["errors"], 0, "{stats}");
        assert_eq!((&stats["new"], &stats["updated"]), (&json!(5), &json!(2)));
        let rows = crate::feed::load(&root).unwrap();
        for origin in ["first", "second", "third"] {
            let id = format!("{origin}:1");
            let row = rows.iter().find(|row| row["id"] == id.as_str()).unwrap();
            assert_eq!(row["origin"], origin);
        }
        for (id, last) in [("shared:a", "second"), ("shared:b", "third")] {
            let row = rows.iter().find(|row| row["id"] == id).unwrap();
            assert_eq!(row["title"], last);
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[cfg(test)]
mod saved_reply_tests {
    use super::*;

    #[test]
    fn a_saved_reply_keeps_the_link_the_connector_keeps() {
        let link = "https://example.slack.com/archives/C1/p1792937999000100?thread_ts=1792937000.000100&cid=C1";
        let reply = json!({"ts": "1792937999.000100", "text": "synthetic ask", "permalink": link,
            "channel": {"id": "C1", "name": "team-alpha"}, "user": "U2", "username": "bo"});
        let connector = slack_item(&reply, "U1", "").unwrap();
        let (saved, ..) = crate::feed::raw_events(&json!({"messages": [reply]}), "slack")
            .unwrap()
            .unwrap();
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0]["url"], connector["url"]);
        assert_eq!(saved[0]["url"], link);
    }
}
