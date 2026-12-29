//! rust-29b: the connector sources of the usual `work collect`
//! (`connectors.run` and its readers `github`, `jira`, `slack`, `gdocs`,
//! `zoom`, `outlook` and `pagerduty`), with `secrets.resolve` (an `env:`
//! variable, the Keychain through `security`, 1Password through `op`) and
//! `connectors.http_json` (the recorded fixtures that
//! `CAREERBREW_HTTP_FIXTURES` names, else one real HTTPS GET through
//! `careerbrew_sources::net`).
//!
//! Each reader follows Python's order of reads, so an error Python catches
//! (`evidence.collect`'s `KeyError`, `OSError`, `RuntimeError`, `ValueError`)
//! becomes the same source error text. A step this port does not spell the
//! way Python does refuses (`Fail::Refuse`), and the whole run goes to
//! Python before any write: a field of a type Python would print or compare
//! another way, a stamp outside the plain ISO forms, and a proxy that the
//! environment or the macOS system settings name. Slack and PagerDuty
//! evidence passes the work feed's rules and marks (`feed.personal_check`,
//! `feed.evidence_from`): the caller gives them as a [`Judge`] when the owner
//! has either. With only the built-in rules no judge is needed.
//! A redirect, a transport error, a timeout or a cut-off answer is the error
//! row of that source alone, and the other sources go on (#3060).
use super::rust14::get;
use super::rust28b2_collect::{
    json_float, key_error, py_format, py_strip, spawn_error, tags_for, universal,
};
use careerbrew_sources::net::{self, Got};
use careerbrew_vault::canon::Canon;
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::process::{Command, Stdio};

/// `connectors.KINDS`.
pub(super) const KINDS: &[&str] = &[
    "github",
    "jira",
    "slack",
    "gdocs",
    "zoom",
    "outlook",
    "pagerduty",
];

const GRAPH_API: &str = "https://graph.microsoft.com/v1.0";
const PAGERDUTY_API: &str = "https://api.pagerduty.com";
const JIRA_MAX_PAGES: usize = 50;
/// GitHub's search answers at most this many rows.
const SEARCH_LIMIT: usize = 1000;
/// Graph pages of 500 calendar entries read in one run.
const GRAPH_MAX_PAGES: usize = 20;
const PD_MAX_PAGES: usize = 10;
/// Pages of one Slack, Drive or Zoom list read in one run.
const LIST_MAX_PAGES: usize = 10;
const FEED_DAYS: i64 = 2;
const TIMEOUT_SECONDS: u64 = 30;
const PROXY_VARS: &[&str] = &[
    "http_proxy",
    "HTTP_PROXY",
    "https_proxy",
    "HTTPS_PROXY",
    "all_proxy",
    "ALL_PROXY",
];

/// `<param>=<token>` when the answer names a next page under `key`.
fn token_after(data: &Map<String, Value>, key: &str, param: &str) -> Option<String> {
    let token = data.get(key)?.as_str().filter(|token| !token.is_empty())?;
    Some(format!("{param}={}", quote(token)))
}

/// Why a reader stopped.
pub(super) enum Fail {
    /// An error `evidence.collect` catches: the text it records.
    Reason(String),
    /// urllib's `HTTPError` (a code and its reason).
    Http(i64, String),
    /// A case this port does not run the way Python does.
    Refuse,
}

impl Fail {
    /// `str(exc)`; None for a refusal.
    pub(super) fn text(self) -> Option<String> {
        match self {
            Fail::Reason(text) => Some(text),
            Fail::Http(code, why) => Some(format!("HTTP Error {code}: {why}")),
            Fail::Refuse => None,
        }
    }
}

type R<T> = Result<T, Fail>;

/// An event row the run writes, in Python's order.
pub(super) enum Ev {
    /// `secret.missing` (the backend kind).
    Missing(&'static str),
    /// `connector.run` (the connector kind and the item count).
    Run(String, i64),
    /// `work.collect.error` (the source kind).
    CollectError(String),
    /// A list this run did not read to its end: the note it prints.
    Cut(String),
}

/// The work feed's rules, marks and roster. An `Err` rule list is Python's
/// `FeedError` for the owner's rules file: each judged source records it.
pub(super) struct Judge {
    pub(super) rules: Result<Vec<Value>, String>,
    pub(super) marks: BTreeMap<String, bool>,
    pub(super) roster: Vec<Value>,
}

impl Judge {
    fn rules(&self) -> R<&[Value]> {
        self.rules
            .as_deref()
            .map_err(|said| Fail::Reason(said.clone()))
    }

    /// `analyze(clean(item), ...)` with the owner's mark of the event.
    fn row(&self, item: &Value, origin: &str, terms: &[String]) -> R<Value> {
        use careerbrew_feed::feed;
        let rules = self.rules()?;
        let mark = item["id"].as_str().and_then(|id| self.marks.get(id));
        let clean = feed::clean_with_terms(item, "event", terms)
            .map_err(|error| Fail::Reason(error.message))?;
        Ok(feed::analyze(
            &clean,
            rules,
            origin,
            mark.copied(),
            &self.roster,
        ))
    }
}

/// The run's reader state: where HTTP answers come from, and the events.
pub(super) struct Conn {
    /// `CAREERBREW_HTTP_FIXTURES`, when set and not empty.
    fixtures: Option<String>,
    /// Whether the macOS system settings name a proxy (read once).
    system_proxy: Option<bool>,
    /// Set when the owner has feed rules or marked events.
    pub(super) judge: Option<Judge>,
    /// Where the source in hand was configured: `user` or a plugin.
    pub(super) origin: String,
    pub(super) events: Vec<Ev>,
    /// A watcher turn: it has written when the source runs, so a real
    /// request is read as `urllib` reads it and nothing hands over.
    pub(super) turn: bool,
    /// The terms a saved cut hides.
    pub(super) terms: Vec<String>,
    /// The zone of the data folder: a review counts on its day there.
    pub(super) zone: chrono_tz::Tz,
}

impl Conn {
    /// None when the fixtures folder is named in a form whose joined path
    /// `pathlib` would print another way.
    pub(super) fn new(root: &std::path::Path) -> Option<Conn> {
        let fixtures = match std::env::var("CAREERBREW_HTTP_FIXTURES") {
            Ok(text) if text.is_empty() => None,
            Ok(text) => {
                let trimmed = text.trim_end_matches('/');
                let plain = trimmed.starts_with('/')
                    && trimmed[1..]
                        .split('/')
                        .all(|part| !part.is_empty() && part != "." && part != "..")
                    && plain_path(trimmed);
                if !plain {
                    return None;
                }
                Some(trimmed.to_owned())
            }
            Err(std::env::VarError::NotPresent) => None,
            Err(_) => return None,
        };
        Some(Conn {
            fixtures,
            system_proxy: None,
            judge: None,
            origin: "user".to_owned(),
            events: Vec::new(),
            turn: false,
            terms: Vec::new(),
            zone: careerbrew_tutor::local_zone(root),
        })
    }

    /// `connectors.run` for one source; each row keeps `self.origin`.
    pub(super) fn run(&mut self, cfg: &Canon, kind: &str, refreshed: &mut bool) -> R<Vec<Canon>> {
        // `if "token" in cfg: secrets.backend_of(cfg["token"])`.
        if let Some(token) = get(cfg, "token") {
            let Canon::Str(reference) = token else {
                return Err(Fail::Refuse);
            };
            backend_of(reference)?;
        }
        let mut items = match kind {
            "github" => self.github(cfg)?,
            "jira" => self.jira(cfg)?,
            "slack" => self.slack(cfg)?,
            "gdocs" => self.gdocs(cfg)?,
            "zoom" => self.zoom(cfg)?,
            "outlook" => self.outlook(cfg, refreshed)?,
            "pagerduty" => self.pagerduty(cfg)?,
            _ => return Err(Fail::Refuse),
        };
        for row in &mut items {
            let Canon::Map(pairs) = row else { continue };
            let held = pairs
                .iter_mut()
                .find(|(key, ..)| matches!(key, Canon::Str(key) if key == "origin"));
            if let Some(held) = held {
                held.1 = Canon::Str(self.origin.clone());
            }
        }
        let count = i64::try_from(items.len()).map_err(|_| Fail::Refuse)?;
        self.events.push(Ev::Run(kind.to_owned(), count));
        Ok(items)
    }

    // ---------- secrets.resolve ----------

    fn resolve(&mut self, reference: &str) -> R<String> {
        let kind = backend_of(reference)?;
        careerbrew_sources::transport::check_backend(kind)
            .map_err(|error| Fail::Reason(error.message))?;
        let value = match kind {
            "env" => {
                let name = &reference[4..];
                if name.is_empty() || name.contains(['=', '\0']) {
                    String::new()
                } else {
                    match std::env::var(name) {
                        Ok(value) => value,
                        Err(std::env::VarError::NotPresent) => String::new(),
                        Err(_) => return Err(Fail::Refuse),
                    }
                }
            }
            "keychain" => {
                let user = getuser()?;
                run_tool(
                    "security",
                    &[
                        "find-generic-password",
                        "-s",
                        &reference[9..],
                        "-a",
                        &user,
                        "-w",
                    ],
                )?
            }
            _ => run_tool("op", &["read", reference])?,
        };
        if value.is_empty() {
            self.events.push(Ev::Missing(kind));
            return Err(Fail::Reason(format!(
                "secret {kind} reference did not resolve (fix: `careerbrew connect <name>` or check the reference)"
            )));
        }
        Ok(value)
    }

    fn token(&mut self, cfg: &Canon) -> R<String> {
        match get(cfg, "token") {
            None => Err(Fail::Reason(key_error("token"))),
            Some(Canon::Str(reference)) => {
                let reference = reference.clone();
                self.resolve(&reference)
            }
            Some(_) => Err(Fail::Refuse),
        }
    }

    // ---------- connectors.http_json ----------

    fn http_json(&mut self, url: &str, headers: &[(&str, String)]) -> R<Value> {
        let parts = split_url(url).ok_or(Fail::Refuse)?;
        check_allowed_host(url)?;
        if let Some(root) = &self.fixtures {
            let file = format!("{root}/{}/{}.json", parts.netloc, fixture_key(&parts.path));
            // A later page has its own recorded answer, chosen by the query.
            let file = careerbrew_sources::http::narrowed(file.as_ref(), url)
                .and_then(|found| found.into_os_string().into_string().ok())
                .unwrap_or(file);
            if !plain_path(&file) {
                return Err(Fail::Refuse);
            }
            let text = match std::fs::read(&file) {
                Ok(bytes) => String::from_utf8(bytes).map_err(|_| Fail::Refuse)?,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    return Err(Fail::Reason(format!(
                        "[Errno 2] No such file or directory: '{file}'"
                    )));
                }
                Err(_) => return Err(Fail::Refuse),
            };
            let value: Value = serde_json::from_str(&text).map_err(|_| Fail::Refuse)?;
            if let Some(status) = value.as_object().and_then(|map| map.get("__status")) {
                let code = match status {
                    Value::Number(n) if !json_float(status) => n.as_i64().ok_or(Fail::Refuse)?,
                    _ => return Err(Fail::Refuse),
                };
                return Err(Fail::Http(code, "fixture".to_owned()));
            }
            return Ok(value);
        }
        if parts.scheme != "https" && parts.scheme != "http" {
            return Err(Fail::Refuse);
        }
        // A proxy the environment names, or on macOS one the system settings
        // name, is read as `urllib` reads it, by the shared transport.
        let proxied = PROXY_VARS
            .iter()
            .any(|name| std::env::var_os(name).is_some_and(|v| !v.is_empty()))
            || *self.system_proxy.get_or_insert_with(system_proxy);
        let mut all: Vec<(&str, String)> = vec![
            ("Accept", "application/json".to_owned()),
            ("Content-Type", "application/json".to_owned()),
        ];
        for (name, value) in headers {
            match all.iter_mut().find(|(have, _)| have == name) {
                Some(slot) => slot.1 = value.clone(),
                None => all.push((name, value.clone())),
            }
        }
        if self.turn {
            return as_urllib(url, &all);
        }
        let limit = std::time::Duration::from_secs(TIMEOUT_SECONDS);
        // `net::get` would change some addresses on the way; this path does not.
        let got = if proxied || careerbrew_sources::http::rewritten(url) {
            through_proxy(url, &all, limit)?
        } else {
            net::get(url, &all, limit)
        };
        match got {
            Got::Body(body) => parsed(&body),
            Got::Status(code, why) => Err(Fail::Http(i64::from(code), why)),
            Got::Other(why) => Err(Fail::Reason(format!("<urlopen error {why}>"))),
        }
    }

    // ---------- the readers ----------

    fn github(&mut self, cfg: &Canon) -> R<Vec<Canon>> {
        let api = opt_str(cfg, "api")?.unwrap_or_else(|| "https://api.github.com".to_owned());
        let api = api.trim_end_matches('/').to_owned();
        let token = self.token(cfg)?;
        let user = match get(cfg, "user") {
            None => return Err(Fail::Reason(key_error("user"))),
            Some(value) => careerbrew_day::py_str_ordered(value).ok_or(Fail::Refuse)?,
        };
        let since = now_utc() - chrono::Duration::days(days(cfg, "days", 365)?);
        let auth = vec![("Authorization", format!("Bearer {token}"))];
        let q = quote(&format!(
            "author:{user} type:pr created:>={}",
            since.format("%Y-%m-%d")
        ));
        let search = format!("{api}/search/issues?q={q}&per_page=100");
        let pulls = self.search(&search, 100, "pull requests", &auth)?;
        let mut out = Vec::new();
        for pr in &pulls {
            let pr = obj(pr)?;
            let merged = match pr.get("pull_request") {
                None => Value::Null,
                Some(Value::Object(inner)) => {
                    inner.get("merged_at").cloned().unwrap_or(Value::Null)
                }
                Some(_) => return Err(Fail::Refuse),
            };
            let tags: &[&str] = if truthy(Some(&merged)) {
                &["delivery"]
            } else {
                &[]
            };
            let id = fmt(need(pr, "id")?)?;
            let title = need(pr, "title")?;
            let at = scalar(need(pr, "created_at")?)?;
            let Value::String(title) = title else {
                return Err(Fail::Refuse);
            };
            let url = scalar(pr.get("html_url").unwrap_or(&Value::String(String::new())))?;
            let mut row = item("github", &id, title, at, url, tags, &self.terms);
            row.push(pair(
                "draft",
                Canon::Bool(pr.get("draft") == Some(&Value::Bool(true))),
            ));
            row.push(pair(
                "state",
                scalar(pr.get("state").unwrap_or(&Value::Null))?,
            ));
            row.push(pair("merged_at", scalar(&merged)?));
            out.push(Canon::Map(row));
        }
        // Reviews submitted today (issues #44, #52).
        let now = now_utc();
        let today = now.with_timezone(&self.zone).date_naive();
        let day = today.to_string();
        // GitHub compares `updated:` with the UTC date of the local midnight.
        let since = today
            .and_hms_opt(0, 0, 0)
            .and_then(|midnight| careerbrew_memory::memory_sync::local_naive(self.zone, midnight))
            .map_or(today, |midnight| {
                midnight.with_timezone(&chrono::Utc).date_naive()
            });
        let q = quote(&format!("reviewed-by:{user} type:pr updated:>={since}"));
        let search = format!("{api}/search/issues?q={q}&per_page=50");
        let review_start = self.events.len();
        let found = self.search(&search, 50, "reviewed pull requests", &auth)?;
        let mut count = 0;
        for pr in &found {
            let pr = obj(pr)?;
            if !truthy(pr.get("repository_url")) || !truthy(pr.get("number")) {
                continue;
            }
            let url = format!(
                "{}/pulls/{}/reviews?per_page=100",
                fmt(need(pr, "repository_url")?)?,
                fmt(need(pr, "number")?)?
            );
            // The reply names this address, so the token goes to it only on
            // the origin of the settings. Python sends it anywhere.
            if !careerbrew_sources::http::same_origin(&url, &api) {
                continue;
            }
            let mut hit = false;
            // The search limit applies to pull requests, not their reviews.
            for page in 1..=careerbrew_live::review::MAX_REVIEW_PAGES {
                let reviews = match self.review_page(&page_url(&url, page), &auth) {
                    Ok(reviews) => reviews,
                    Err(fail) if page > 1 => {
                        self.incomplete("github: the list of reviews", fail);
                        break;
                    }
                    Err(fail) => return Err(fail),
                };
                for review in &reviews {
                    let review = obj(review)?;
                    let login = or_obj(review.get("user"))?.and_then(|m| m.get("login"));
                    if matches!(get(cfg, "user"), Some(Canon::Str(_)))
                        && login.and_then(Value::as_str) == Some(user.as_str())
                    {
                        let at = fmt(review
                            .get("submitted_at")
                            .unwrap_or(&Value::String(String::new())))?;
                        let on = careerbrew_vault::clock::aware_at(&at)
                            .map(|at| at.with_timezone(&self.zone).date_naive());
                        if on.map_or_else(|| at.starts_with(&day), |on| on == today) {
                            hit = true;
                            break;
                        }
                    }
                }
                if hit || reviews.len() < 100 {
                    break;
                }
                if page == careerbrew_live::review::MAX_REVIEW_PAGES {
                    self.events.push(Ev::Cut(
                        "github: the list of reviews is not complete: page limit reached".into(),
                    ));
                }
            }
            if hit {
                count += 1;
            }
        }
        // Individual pulls stand alone. The daily count needs both complete
        // search results and complete review reads for those pulls.
        let partial = self.events[review_start..]
            .iter()
            .any(|event| matches!(event, Ev::Cut(_)));
        if count > 0 && !partial {
            let at = now.format("%Y-%m-%dT%H:%M:%S+00:00").to_string();
            out.push(Canon::Map(item(
                "github",
                &format!("reviews-{day}"),
                &format!("Reviewed {count} pull requests"),
                Canon::Str(at),
                Canon::Str(String::new()),
                &["collaboration"],
                &self.terms,
            )));
        }
        Ok(out)
    }

    /// A later page failed: the rows before it stay, with a note.
    fn incomplete(&mut self, list: &str, fail: Fail) {
        let why = fail
            .text()
            .unwrap_or_else(|| "an answer that could not be read".to_owned());
        self.events
            .push(Ev::Cut(format!("{list} is not complete: {why}")));
    }

    /// Every row of one list. `page` gives the rows of one answer and the
    /// query part that asks for the next one, so the token stays on the host.
    /// A later page that fails keeps the rows before it, with a note.
    fn listed<T>(
        &mut self,
        list: &str,
        first: &str,
        auth: &[(&str, String)],
        mut page: impl FnMut(&Map<String, Value>) -> R<(Vec<T>, Option<String>)>,
    ) -> R<Vec<T>> {
        let data = self.http_json(first, auth)?;
        let (mut rows, mut next) = page(obj(&data)?)?;
        for _ in 1..LIST_MAX_PAGES {
            let Some(after) = next.take() else {
                return Ok(rows);
            };
            let answer = self
                .http_json(&format!("{first}&{after}"), auth)
                .and_then(|data| page(obj(&data)?));
            match answer {
                Ok((more, after)) => {
                    rows.extend(more);
                    next = after;
                }
                Err(fail) => {
                    self.incomplete(list, fail);
                    return Ok(rows);
                }
            }
        }
        if next.is_some() {
            self.events.push(Ev::Cut(format!("{list} was cut")));
        }
        Ok(rows)
    }

    fn review_page(&mut self, url: &str, auth: &[(&str, String)]) -> R<Vec<Value>> {
        match self.http_json(url, auth)? {
            Value::Array(items) => Ok(items),
            other if !truthy(Some(&other)) => Ok(Vec::new()),
            _ => Err(Fail::Refuse),
        }
    }

    /// Rows, advertised total and timeout flag for one GitHub search page.
    fn search_page(
        &mut self,
        url: &str,
        auth: &[(&str, String)],
    ) -> R<(Vec<Value>, Option<u64>, bool)> {
        let data = self.http_json(url, auth)?;
        let data = obj(&data)?;
        let total = data.get("total_count").and_then(Value::as_u64);
        Ok((
            list_of(data, "items")?.to_vec(),
            total,
            data.get("incomplete_results") == Some(&Value::Bool(true)),
        ))
    }

    /// The rows of one GitHub search, page by page up to the search limit.
    /// A longer list, or one with a later page that fails, is said in a note.
    fn search(
        &mut self,
        url: &str,
        per_page: usize,
        what: &str,
        auth: &[(&str, String)],
    ) -> R<Vec<Value>> {
        let mut rows: Vec<Value> = Vec::new();
        let mut total = None;
        for page in 1..=SEARCH_LIMIT / per_page {
            let (found, named, incomplete) = match self.search_page(&page_url(url, page), auth) {
                Ok(read) => read,
                Err(fail) if page > 1 => {
                    self.incomplete(&format!("github: the list of {what}"), fail);
                    return Ok(rows);
                }
                Err(fail) => return Err(fail),
            };
            let full = found.len() >= per_page;
            rows.extend(found);
            total = named.or(total);
            if incomplete || (!full && total.is_some_and(|n| n > rows.len() as u64)) {
                let message = if what == "reviewed pull requests" {
                    "The review search was incomplete."
                } else {
                    "The pull request search was incomplete."
                };
                self.events.push(Ev::Cut(format!("github: {message}")));
                return Ok(rows);
            }
            if !full || total.is_some_and(|total| total <= rows.len() as u64) {
                return Ok(rows);
            }
        }
        if !total.is_some_and(|total| total <= rows.len() as u64) {
            self.events.push(Ev::Cut(format!(
                "github: the list of {what} was cut at {SEARCH_LIMIT}"
            )));
        }
        Ok(rows)
    }

    fn jira(&mut self, cfg: &Canon) -> R<Vec<Canon>> {
        let base = match get(cfg, "base_url") {
            None => return Err(Fail::Reason(key_error("base_url"))),
            Some(Canon::Str(base)) => base.trim_end_matches('/').to_owned(),
            Some(_) => return Err(Fail::Refuse),
        };
        let days = days(cfg, "days", 365)?;
        let jql = match get(cfg, "jql") {
            None => format!(
                "assignee = currentUser() AND statusCategory = Done AND resolved >= -{days}d"
            ),
            Some(Canon::Str(jql)) => jql.clone(),
            Some(_) => return Err(Fail::Refuse),
        };
        let token = self.token(cfg)?;
        let email = match get(cfg, "email") {
            None | Some(Canon::Null) => String::new(),
            Some(value) if !careerbrew_day::inbox::truthy(value) => String::new(),
            Some(value) => careerbrew_day::py_str_ordered(value).ok_or(Fail::Refuse)?,
        };
        let auth = vec![(
            "Authorization",
            careerbrew_sources::connectors::jira_auth(&email, &token),
        )];
        // An unauthenticated search answers 200 with 0 issues (issue #19).
        match self.http_json(&format!("{base}/rest/api/3/myself"), &auth) {
            Ok(_) => {}
            Err(Fail::Http(code @ (401 | 403), _)) => {
                return Err(Fail::Reason(format!(
                    "jira rejected the token ({code} on /rest/api/3/myself) (fix: check the email and token; a scoped token needs base_url https://api.atlassian.com/ex/jira/<cloudId>)"
                )));
            }
            Err(other) => return Err(other),
        }
        let mut issues: Vec<Value> = Vec::new();
        let mut page_token = String::new();
        for page in 1..=JIRA_MAX_PAGES {
            let mut url = format!(
                "{base}/rest/api/3/search/jql?jql={}&fields=summary,resolutiondate,issuetype,priority&maxResults=100",
                quote(&jql)
            );
            if !page_token.is_empty() {
                url.push_str(&format!("&nextPageToken={}", quote(&page_token)));
            }
            let data = self.http_json(&url, &auth)?;
            let data = obj(&data)?;
            issues.extend(list_of(data, "issues")?.iter().cloned());
            page_token = match data.get("nextPageToken") {
                None => String::new(),
                next if !truthy(next) => String::new(),
                Some(Value::String(next)) => next.clone(),
                Some(_) => return Err(Fail::Refuse),
            };
            if data
                .get("isLast")
                .map_or(page_token.is_empty(), |v| truthy(Some(v)))
            {
                break;
            }
            if page_token.is_empty() || page == JIRA_MAX_PAGES {
                self.events
                    .push(Ev::Cut("jira: the list of issues was cut".into()));
                break;
            }
        }
        let mut out = Vec::new();
        for issue in &issues {
            let issue = obj(issue)?;
            let empty = Map::new();
            let fields = match issue.get("fields") {
                None => &empty,
                Some(Value::Object(fields)) => fields,
                Some(_) => return Err(Fail::Refuse),
            };
            let itype = match or_obj(fields.get("issuetype"))?.and_then(|m| m.get("name")) {
                None => String::new(),
                Some(Value::String(name)) => name.to_lowercase(),
                Some(_) => return Err(Fail::Refuse),
            };
            let tags: &[&str] = match itype.as_str() {
                "bug" => &["quality"],
                "incident" => &["ownership"],
                "epic" => &["impact"],
                _ => &["delivery"],
            };
            let key = fmt(need(issue, "key")?)?;
            let summary = fmt(fields
                .get("summary")
                .unwrap_or(&Value::String(String::new())))?;
            let at = match fields.get("resolutiondate") {
                Some(value) if truthy(Some(value)) => scalar(value)?,
                _ => Canon::Str(String::new()),
            };
            out.push(Canon::Map(item(
                "jira",
                &key,
                &format!("{key}: {summary}"),
                at,
                Canon::Str(format!("{base}/browse/{key}")),
                tags,
                &self.terms,
            )));
        }
        Ok(out)
    }

    fn slack(&mut self, cfg: &Canon) -> R<Vec<Canon>> {
        let token = self.token(cfg)?;
        let query = opt_str(cfg, "query")?
            .unwrap_or_else(|| "thanks OR kudos OR shoutout to:me".to_owned());
        let auth = vec![("Authorization", format!("Bearer {token}"))];
        let search = format!(
            "https://slack.com/api/search.messages?query={}&count=100",
            quote(&query)
        );
        let mut number = 1;
        let matches = self.listed("slack: the list of messages", &search, &auth, |data| {
            if !truthy(data.get("ok")) {
                let error = fmt(data
                    .get("error")
                    .unwrap_or(&Value::String("unknown".to_owned())))?;
                return Err(Fail::Reason(format!(
                    "slack error: {error} (fix: a user token with search:read)"
                )));
            }
            let Some(messages) = or_obj(data.get("messages"))? else {
                return Ok((Vec::new(), None));
            };
            let pages = [("paging", "pages"), ("pagination", "page_count")]
                .iter()
                .find_map(|(key, count)| messages.get(*key)?.get(*count)?.as_u64());
            number += 1;
            let next = (pages >= Some(number)).then(|| format!("page={number}"));
            let rows = list_of(messages, "matches")?;
            // A later page is checked before its rows join the earlier ones.
            if number > 2 {
                for row in rows {
                    let ts = obj(row)?.get("ts");
                    from_timestamp(ts.ok_or_else(|| Fail::Reason(key_error("ts")))?)?;
                }
            }
            Ok((rows.to_vec(), next))
        })?;
        // `feed.personal_check` reads the rules before the first message.
        if let Some(judge) = &self.judge {
            judge.rules()?;
        }
        let mut out = Vec::new();
        for message in &matches {
            let message = obj(message)?;
            // `personal(_slack_item(m, ""))`. With only the built-in rules it
            // is never personal; only its errors matter.
            let channel = or_obj(message.get("channel"))?;
            let link = message.get("permalink");
            if truthy(link) {
                let link = fmt(link.ok_or(Fail::Refuse)?)?;
                if link.contains(['[', ']']) || !plain_path(&link) {
                    return Err(Fail::Refuse);
                }
            }
            let Some(ts) = message.get("ts") else {
                return Err(Fail::Reason(key_error("ts")));
            };
            let when = from_timestamp(ts)?;
            let name = match channel {
                Some(channel) => fmt(channel
                    .get("name")
                    .unwrap_or(&Value::String("dm".to_owned())))?,
                None => "dm".to_owned(),
            };
            if let Some(judge) = &self.judge {
                let event = slack_event(message, channel, ts, &when)?;
                if truthy(
                    judge
                        .row(&event, &self.origin, &self.terms)?
                        .get("personal"),
                ) {
                    continue;
                }
            }
            let url = scalar(
                message
                    .get("permalink")
                    .unwrap_or(&Value::String(String::new())),
            )?;
            out.push(Canon::Map(item(
                "slack",
                &fmt(ts)?,
                &format!("Recognition in #{name}"),
                Canon::Str(when),
                url,
                &["collaboration"],
                &self.terms,
            )));
        }
        Ok(out)
    }

    fn gdocs(&mut self, cfg: &Canon) -> R<Vec<Canon>> {
        let token = self.token(cfg)?;
        let since = now_utc() - chrono::Duration::days(days(cfg, "days", 365)?);
        let q = format!(
            "'me' in owners and mimeType='application/vnd.google-apps.document' and modifiedTime > '{}'",
            since.format("%Y-%m-%dT%H:%M:%S")
        );
        let search = format!(
            "https://www.googleapis.com/drive/v3/files?q={}&fields=nextPageToken,files(id,name,createdTime,webViewLink)&pageSize=200",
            quote(&q)
        );
        let auth = [("Authorization", format!("Bearer {token}"))];
        let files = self.listed("gdocs: the list of documents", &search, &auth, |data| {
            let next = token_after(data, "nextPageToken", "pageToken");
            let rows = list_of(data, "files")?.iter().map(document);
            Ok((rows.collect::<R<Vec<_>>>()?, next))
        })?;
        let mut out = Vec::new();
        for (id, name, at, url) in files {
            let low = name.to_lowercase();
            let mut tags: &[&str] = if ["design", "rfc", "proposal", "adr", "architecture"]
                .iter()
                .any(|word| low.contains(word))
            {
                &["design"]
            } else {
                &["communication"]
            };
            if low.contains("postmortem") || low.contains("incident") {
                tags = &["ownership"];
            }
            out.push(Canon::Map(item(
                "gdocs",
                &id,
                &name,
                at,
                url,
                tags,
                &self.terms,
            )));
        }
        Ok(out)
    }

    fn zoom(&mut self, cfg: &Canon) -> R<Vec<Canon>> {
        let token = self.token(cfg)?;
        let since = now_utc() - chrono::Duration::days(days(cfg, "days", 365)?);
        let search = format!(
            "https://api.zoom.us/v2/users/me/meetings?type=previous_meetings&page_size=300&from={}",
            since.format("%Y-%m-%d")
        );
        let auth = [("Authorization", format!("Bearer {token}"))];
        let meetings = self.listed("zoom: the list of meetings", &search, &auth, |data| {
            let next = token_after(data, "next_page_token", "next_page_token");
            let rows = list_of(data, "meetings")?.iter().map(meeting_row);
            Ok((rows.collect::<R<Vec<_>>>()?, next))
        })?;
        let mut out = Vec::new();
        for (id, topic, at) in meetings {
            out.push(Canon::Map(item(
                "zoom",
                &id,
                &format!("Hosted: {topic}"),
                at,
                Canon::Str(String::new()),
                meeting_tags(&topic),
                &self.terms,
            )));
        }
        Ok(out)
    }

    /// `_graph`: a stored token or the existing Outlook refresh flow,
    /// then the Graph pages of one list in UTC. A next page is read only on
    /// the origin of the settings, so the token goes nowhere else.
    fn graph(&mut self, cfg: &Canon, path: &str, refreshed: &mut bool) -> R<Vec<Value>> {
        use careerbrew_sources::transport::{self, Transport};
        use std::time::Duration;
        let reference = match get(cfg, "token") {
            None => return Err(Fail::Reason(key_error("token"))),
            Some(Canon::Str(reference)) => reference.clone(),
            Some(_) => return Err(Fail::Refuse),
        };
        let api = opt_str(cfg, "api")?.unwrap_or_else(|| GRAPH_API.to_owned());
        let mut url = format!("{}{path}", api.trim_end_matches('/'));
        let mut network = None;
        let headers = |token: &str| {
            [
                ("Authorization", format!("Bearer {token}")),
                ("Prefer", "outlook.timezone=\"UTC\"".to_owned()),
                ("Content-Type", "application/json".to_owned()),
            ]
        };
        let allowed = careerbrew_sources::allowed_hosts().map_err(|_| Fail::Refuse)?;
        careerbrew_sources::http::check_host(&url, allowed.as_deref())
            .map_err(|error| Fail::Reason(error.message))?;
        let token = match get(cfg, "auth") {
            Some(Canon::Str(auth)) if auth == "device" => {
                let transport = Transport::from_env().within(Duration::from_secs(TIMEOUT_SECONDS));
                // A refresh can update the reconnect record or the stored
                // reference. The caller must not replay this collection.
                *refreshed = true;
                let cfg = careerbrew_setup::value::from_canon(cfg);
                let token = transport::outlook_bearer(&transport, &cfg, allowed.as_deref())
                    .map_err(|error| Fail::Reason(error.message))?;
                // The sign-in and Graph each select a proxy for their own host.
                if matches!(transport, Transport::Network { .. }) {
                    network = Some(transport);
                }
                token
            }
            None | Some(Canon::Null | Canon::Str(_)) => self.resolve(&reference)?,
            Some(_) => return Err(Fail::Refuse),
        };
        let mut rows = Vec::new();
        for page in 1..=GRAPH_MAX_PAGES {
            let data = match &network {
                Some(transport) => transport
                    .get_json_as_urllib(&url, &headers(&token), allowed.as_deref())
                    .map_err(|error| Fail::Reason(error.message)),
                None => self.http_json(&url, &headers(&token)),
            };
            let read = data.and_then(|data| {
                let data = obj(&data)?;
                let next = data.get("@odata.nextLink").cloned();
                Ok((list_of(data, "value")?.to_vec(), next))
            });
            let (found, next) = match read {
                Ok(read) => read,
                Err(fail) if page > 1 => {
                    self.incomplete("outlook: the list of calendar entries", fail);
                    return Ok(rows);
                }
                Err(fail) => return Err(fail),
            };
            rows.extend(found);
            match next {
                None | Some(Value::Null) => return Ok(rows),
                Some(Value::String(next))
                    if page < GRAPH_MAX_PAGES
                        && next.is_ascii()
                        && careerbrew_sources::http::same_origin(&next, &api) =>
                {
                    url = next;
                }
                Some(_) => break,
            }
        }
        self.events.push(Ev::Cut(
            "outlook: the list of calendar entries was cut".to_owned(),
        ));
        Ok(rows)
    }

    fn outlook(&mut self, cfg: &Canon, refreshed: &mut bool) -> R<Vec<Canon>> {
        let end = now_utc();
        let start = end - chrono::Duration::days(days(cfg, "days", 365)?);
        let fmt_z = "%Y-%m-%dT%H:%M:%SZ";
        let events = self.graph(
            cfg,
            &format!(
                "/me/calendarView?startDateTime={}&endDateTime={}&$select=id,subject,start,isOrganizer,isCancelled,sensitivity&$top=500",
                start.format(fmt_z),
                end.format(fmt_z)
            ),
            refreshed,
        )?;
        let mut out = Vec::new();
        for event in &events {
            let event = obj(event)?;
            let personal = matches!(
                event.get("sensitivity"),
                Some(Value::String(s)) if s == "personal" || s == "private"
            );
            if !truthy(event.get("isOrganizer")) || truthy(event.get("isCancelled")) || personal {
                continue;
            }
            let subject = match event.get("subject") {
                None => "Meeting".to_owned(),
                value if !truthy(value) => "Meeting".to_owned(),
                Some(Value::String(subject)) => subject.clone(),
                Some(_) => return Err(Fail::Refuse),
            };
            let stamp = match or_obj(event.get("start"))?.and_then(|m| m.get("dateTime")) {
                None => String::new(),
                Some(Value::String(stamp)) => stamp.clone(),
                Some(_) => return Err(Fail::Refuse),
            };
            let at = format!("{}Z", stamp.chars().take(19).collect::<String>());
            let id = match event.get("id") {
                None => at.clone(),
                Some(id) => fmt(id)?,
            };
            out.push(Canon::Map(item(
                "outlook",
                &id,
                &format!("Organized: {subject}"),
                Canon::Str(at),
                Canon::Str(String::new()),
                meeting_tags(&subject),
                &self.terms,
            )));
        }
        Ok(out)
    }

    /// Whether the connector's user is on an on-call schedule now (#35). A
    /// policy level with no schedule is a standing assignment, not a shift.
    pub(super) fn on_call(&mut self, cfg: &Canon) -> R<bool> {
        let (api, headers, me) = self.pd_user(cfg)?;
        let url = format!("{api}/oncalls?user_ids%5B%5D={}&limit=100", quote(&me));
        let data = self.http_json(&url, &headers)?;
        let rows = data.get("oncalls").and_then(Value::as_array);
        let rows = rows.ok_or(Fail::Refuse)?;
        let found = rows.iter().any(|row| row["schedule"].is_object());
        // A shift can sit on a page that was not read.
        if !found && data["more"] == true {
            return Err(Fail::Refuse);
        }
        Ok(found)
    }

    /// `_pd`: the API, the headers and your user id.
    #[allow(clippy::type_complexity)]
    fn pd_user(&mut self, cfg: &Canon) -> R<(String, Vec<(&'static str, String)>, String)> {
        let api = opt_str(cfg, "api")?.unwrap_or_else(|| PAGERDUTY_API.to_owned());
        let api = api.trim_end_matches('/').to_owned();
        let token = self.token(cfg)?;
        let headers = vec![
            ("Authorization", format!("Token token={token}")),
            (
                "Accept",
                "application/vnd.pagerduty+json;version=2".to_owned(),
            ),
        ];
        let who = self.http_json(&format!("{api}/users/me"), &headers)?;
        let me = match or_obj(Some(&who))?.and_then(|m| or_obj(m.get("user")).transpose()) {
            None => String::new(),
            Some(user) => match user?.get("id") {
                None => String::new(),
                id if !truthy(id) => String::new(),
                Some(id) => fmt(id)?,
            },
        };
        if me.is_empty() {
            return Err(Fail::Reason(
                "pagerduty: /users/me has no user (fix: use a user API token, not an account token)"
                    .to_owned(),
            ));
        }
        Ok((api, headers, me))
    }

    fn pagerduty(&mut self, cfg: &Canon) -> R<Vec<Canon>> {
        let (api, headers, me) = self.pd_user(cfg)?;
        // `_feed_window(cfg, days=int(cfg.get("days", 365)))`.
        let mut days = days(cfg, "days", 365)?;
        if days == 0 {
            days = self::days(cfg, "feed_days", FEED_DAYS)?;
        }
        let end = now_utc();
        let start = end - chrono::Duration::days(days);
        let iso = |t: chrono::DateTime<chrono::Utc>| t.format("%Y-%m-%dT%H:%M:%SZ").to_string();
        // `_pd_actions`: your acknowledged and resolved pages.
        let mut actions: Vec<PageAction> = Vec::new();
        let mut offset: usize = 0;
        for page in 1..=PD_MAX_PAGES {
            let url = format!(
                "{api}/users/{}/log_entries?since={}&until={}&time_zone=UTC&is_overview=true&limit=100&offset={offset}",
                quote(&me),
                iso(start),
                iso(end)
            );
            let data = match self.http_json(&url, &headers) {
                Ok(data) => data,
                Err(fail) if offset > 0 => {
                    self.incomplete("pagerduty: the list of log entries", fail);
                    break;
                }
                Err(fail) => return Err(fail),
            };
            let data = obj(&data)?;
            let entries = list_of(data, "log_entries")?;
            for entry in entries {
                let entry = obj(entry)?;
                let verb = match entry.get("type") {
                    Some(Value::String(t)) if t == "acknowledge_log_entry" => "Acknowledged page",
                    Some(Value::String(t)) if t == "resolve_log_entry" => "Resolved incident",
                    _ => continue,
                };
                let agent = or_obj(entry.get("agent"))?.and_then(|m| m.get("id"));
                if agent != Some(&Value::String(me.clone())) {
                    continue;
                }
                let empty = Map::new();
                let incident = or_obj(entry.get("incident"))?.unwrap_or(&empty);
                let summary = match incident.get("summary") {
                    None => "an incident".to_owned(),
                    value if !truthy(value) => "an incident".to_owned(),
                    Some(value) => fmt(value)?,
                };
                let id = format!("pagerduty:{}", fmt(need(entry, "id")?)?);
                let at = entry
                    .get("created_at")
                    .cloned()
                    .unwrap_or(Value::String(String::new()));
                let url = match incident.get("html_url") {
                    None => String::new(),
                    value if !truthy(value) => String::new(),
                    Some(value) => fmt(value)?,
                };
                fmt(incident.get("id").unwrap_or(&Value::String(String::new())))?;
                actions.push(PageAction {
                    id,
                    at,
                    verb,
                    summary,
                    url,
                });
            }
            if !truthy(data.get("more")) {
                break;
            }
            if page == PD_MAX_PAGES {
                self.events
                    .push(Ev::Cut("pagerduty: the list of log entries was cut".into()));
                break;
            }
            offset += if entries.is_empty() {
                100
            } else {
                entries.len()
            };
        }
        // `feed.evidence_from`: `clean`, then the rules. With only the built-in
        // ones every action is the owner's handled page, so it is evidence.
        if let Some(judge) = &self.judge {
            judge.rules()?;
        }
        let mut out = Vec::new();
        for PageAction {
            id,
            at,
            verb,
            summary,
            url,
        } in actions
        {
            let title = format!("{verb}: {summary}");
            let present = truthy(Some(&at)) && !py_strip(&fmt(&at)?).is_empty();
            if !present {
                return Err(Fail::Reason(
                    "event: missing at (fix: every event needs id, at, and title)".to_owned(),
                ));
            }
            let Value::String(at) = at else {
                return Err(Fail::Refuse);
            };
            if let Some(judge) = &self.judge {
                let event = serde_json::json!({
                    "id": id,
                    "source": "pagerduty",
                    "kind": "incident-action",
                    "at": at,
                    "title": title,
                    "actor": "me",
                    "status": if verb.starts_with("Ack") { "acknowledged" } else { "resolved" },
                    "url": url,
                    "tags": ["ownership"],
                    "text": summary,
                });
                if !truthy(
                    judge
                        .row(&event, &self.origin, &self.terms)?
                        .get("evidence"),
                ) {
                    continue;
                }
            }
            let at = utc(&at).ok_or(Fail::Refuse)?;
            let mut tags = tags_for(&short(&title, 200));
            let title =
                careerbrew_policy::outputs::cut(&short(&title, usize::MAX), 200, &self.terms);
            tags.push("ownership".to_owned());
            tags.sort();
            tags.dedup();
            out.push(Canon::Map(vec![
                pair("id", Canon::Str(short(&id, 200))),
                pair("kind", Canon::Str("pagerduty".to_owned())),
                pair("title", Canon::Str(title)),
                pair("at", Canon::Str(at)),
                pair(
                    "url",
                    Canon::Str(careerbrew_policy::outputs::cut(&url, 500, &[])),
                ),
                pair(
                    "tags",
                    Canon::List(tags.into_iter().map(Canon::Str).collect()),
                ),
                pair("origin", Canon::Str("user".to_owned())),
                pair("feed_source", Canon::Str("pagerduty".to_owned())),
            ]));
        }
        Ok(out)
    }
}

// ---------- helpers ----------

/// One of your acknowledged or resolved pages.
struct PageAction {
    id: String,
    at: Value,
    verb: &'static str,
    summary: String,
    url: String,
}

/// `connectors._slack_item(m, "")`: what the rules read of one message.
fn slack_event(
    message: &Map<String, Value>,
    channel: Option<&Map<String, Value>>,
    ts: &Value,
    at: &str,
) -> R<Value> {
    // Python's `str(x or "")`.
    let said = |value: Option<&Value>| match value {
        Some(value) if truthy(Some(value)) => fmt(value),
        _ => Ok(String::new()),
    };
    let in_channel = |key: &str| channel.and_then(|map| map.get(key));
    let user = said(message.get("user"))?;
    let bot = truthy(message.get("bot_id"))
        || message.get("subtype") == Some(&Value::String("bot_message".to_owned()))
        || user.is_empty();
    let dm = truthy(in_channel("is_im")) || truthy(in_channel("is_mpim"));
    let mut name = said(message.get("username"))?;
    if name.is_empty() {
        name = if user.is_empty() {
            "someone".to_owned()
        } else {
            user.clone()
        };
    }
    let title = if dm {
        format!("DM from {name}")
    } else {
        let channel = match in_channel("name") {
            Some(value) => fmt(value)?,
            None => "channel".to_owned(),
        };
        format!("{name} in #{channel}")
    };
    let mut cid = said(in_channel("id"))?;
    if cid.is_empty() {
        cid = said(in_channel("name"))?;
    }
    Ok(serde_json::json!({
        "id": format!("slack:{cid}:{}", fmt(ts)?),
        "source": "slack",
        "kind": if dm { "dm" } else { "message" },
        "at": at,
        "title": title,
        "actor": if bot { "bot" } else { "other" },
        "actor_id": user,
        "to_me": dm,
        "channel": if dm { String::new() } else { said(in_channel("name"))? },
        "from": name,
        "url": said(message.get("permalink"))?,
        "text": said(message.get("text"))?,
    }))
}

/// `secrets.backend_of`.
fn backend_of(reference: &str) -> R<&'static str> {
    if reference.starts_with("keychain:") {
        Ok("keychain")
    } else if reference.starts_with("op://") {
        Ok("op")
    } else if reference.starts_with("env:") {
        Ok("env")
    } else {
        Err(Fail::Reason(
            "a secret must be a reference (keychain:<service>, op://vault/item/field, or env:NAME), never a literal value"
                .to_owned(),
        ))
    }
}

/// `getpass.getuser()`: the first set login variable, else the account name.
fn getuser() -> R<String> {
    for name in ["LOGNAME", "USER", "LNAME", "USERNAME"] {
        match std::env::var(name) {
            Ok(user) if !user.is_empty() => return Ok(user),
            Ok(_) | Err(std::env::VarError::NotPresent) => {}
            Err(_) => return Err(Fail::Refuse),
        }
    }
    let output = Command::new("/usr/bin/id")
        .arg("-un")
        .stdin(Stdio::null())
        .output()
        .map_err(|_| Fail::Refuse)?;
    let user = String::from_utf8(output.stdout).map_err(|_| Fail::Refuse)?;
    let user = user.trim_end_matches('\n');
    if !output.status.success() || user.is_empty() || user.contains('\n') {
        return Err(Fail::Refuse);
    }
    Ok(user.to_owned())
}

/// `json.loads` over an answer. A sign-in page in place of JSON is the
/// source's row, with Python's text: other requests may already be sent.
fn parsed(body: &[u8]) -> R<Value> {
    let text = body.strip_prefix(b"\xef\xbb\xbf").unwrap_or(body);
    serde_json::from_slice(text).map_err(|_| match careerbrew_web::pyjson::loads(body) {
        Err(why) => Fail::Reason(why),
        // Python reads it, such as `NaN`: nothing here can.
        Ok(_) => Fail::Refuse,
    })
}

/// One request by `urllib`'s proxy rule.
fn through_proxy(url: &str, headers: &[(&str, String)], limit: std::time::Duration) -> R<Got> {
    let allowed = careerbrew_sources::allowed_hosts().map_err(|_| Fail::Refuse)?;
    let transport = careerbrew_sources::transport::Transport::from_env().within(limit);
    match transport.get_as_urllib(url, headers, allowed.as_deref()) {
        Ok(body) => Ok(Got::Body(body)),
        Err(error) => match error.http_error_status() {
            Some(code) => {
                let prefix = format!("HTTP Error {code}: ");
                let why = error
                    .message
                    .strip_prefix(&prefix)
                    .unwrap_or(&error.message);
                Ok(Got::Status(code, why.to_owned()))
            }
            // Said by `careerbrew`, or `urllib`'s own words.
            None if error.class == "ConnectorError"
                || error.message.starts_with("<urlopen error ") =>
            {
                Err(Fail::Reason(error.message))
            }
            // A dead proxy, a failed CONNECT, TLS or a time limit: Python
            // records the source's row and goes on. Other requests may
            // already be sent, so this run cannot hand over.
            None => Err(Fail::Reason(format!("<urlopen error {}>", error.message))),
        },
    }
}

/// True when only Python can send this connector's requests with these proxy
/// settings. `collect` asks before the first request.
pub(super) fn needs_python(kind: &str, cfg: &Canon) -> bool {
    address_of(kind, cfg).is_some_and(|address| {
        careerbrew_sources::transport::Transport::from_env().urllib_needs_python(address)
    })
}

/// True for a connector address outside ASCII, which `split_url` refuses.
pub(super) fn odd_address(kind: &str, cfg: &Canon) -> bool {
    // github() reports the token or missing user before it builds any URL.
    if kind == "github" && get(cfg, "user").is_none() {
        return false;
    }
    address_of(kind, cfg).is_some_and(|address| !address.is_ascii())
}

fn address_of<'a>(kind: &str, cfg: &'a Canon) -> Option<&'a str> {
    let (key, default) = match kind {
        "github" => ("api", "https://api.github.com"),
        "jira" => ("base_url", ""),
        "slack" => ("", "https://slack.com/"),
        "gdocs" => ("", "https://www.googleapis.com/"),
        "zoom" => ("", "https://api.zoom.us/"),
        "pagerduty" => ("api", PAGERDUTY_API),
        "outlook" => ("api", GRAPH_API),
        _ => return None,
    };
    Some(match get(cfg, key) {
        Some(Canon::Str(address)) => address,
        _ => default,
    })
}

/// urllib's `getproxies()` on macOS reads the system proxy settings
/// (`_scproxy`) when no proxy variable is set: true when an HTTP or HTTPS
/// proxy is on there, or when `scutil` cannot say. Always false elsewhere.
fn system_proxy() -> bool {
    if !cfg!(target_os = "macos") {
        return false;
    }
    let Ok(output) = Command::new("/usr/sbin/scutil")
        .arg("--proxy")
        .stdin(Stdio::null())
        .output()
    else {
        return true;
    };
    if !output.status.success() {
        return true;
    }
    proxy_on(&String::from_utf8_lossy(&output.stdout))
}

/// True when `scutil --proxy` output turns on an HTTP or HTTPS proxy.
fn proxy_on(text: &str) -> bool {
    text.lines()
        .any(|line| matches!(line.trim(), "HTTPEnable : 1" | "HTTPSEnable : 1"))
}

/// `subprocess.run([...], capture_output=True, text=True)`: the stripped
/// stdout on exit 0, else "".
fn run_tool(tool: &str, args: &[&str]) -> R<String> {
    if args.iter().any(|arg| arg.contains('\0')) {
        return Err(Fail::Refuse);
    }
    let output = match Command::new(tool)
        .args(args)
        .stdin(Stdio::inherit())
        .output()
    {
        Ok(output) => output,
        Err(error) => {
            return Err(spawn_error(tool, &error).map_or(Fail::Refuse, Fail::Reason));
        }
    };
    let stdout = String::from_utf8(output.stdout).map_err(|_| Fail::Refuse)?;
    String::from_utf8(output.stderr).map_err(|_| Fail::Refuse)?;
    if !output.status.success() {
        return Ok(String::new());
    }
    Ok(py_strip(&universal(&stdout)).to_owned())
}

/// Printable ASCII with no quote or backslash: a path or link that Python's
/// `repr` and `urlsplit` read as written.
fn plain_path(text: &str) -> bool {
    text.chars()
        .all(|c| c.is_ascii_graphic() && c != '\'' && c != '\\')
}

/// The parts of `urllib.parse.urlsplit` the fixture path and the request use.
struct Parts {
    scheme: String,
    netloc: String,
    path: String,
}

/// The first page keeps its address; a later one adds its number.
fn page_url(url: &str, page: usize) -> String {
    match page {
        1 => url.to_owned(),
        _ => format!("{url}&page={page}"),
    }
}

/// `urlsplit` of a URL this port builds; None for one it may read another way.
fn split_url(url: &str) -> Option<Parts> {
    if !url.chars().all(|c| c.is_ascii_graphic()) || url.contains(['\\', '\'']) {
        return None;
    }
    let (scheme, rest) = url.split_once("://")?;
    if scheme.is_empty() || !scheme.chars().all(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let netloc = &rest[..end];
    if netloc.is_empty() || netloc == "." || netloc == ".." {
        return None;
    }
    if netloc.contains(['[', ']']) && careerbrew_sources::http::policy_host(netloc) == netloc {
        return None;
    }
    let tail = &rest[end..];
    let path_end = tail.find(['?', '#']).unwrap_or(tail.len());
    Some(Parts {
        scheme: scheme.to_ascii_lowercase(),
        netloc: netloc.to_owned(),
        path: tail[..path_end].to_owned(),
    })
}

/// `connectors.check_host`: the plugin policy `allowed_hosts`, before any
/// request and before a recorded answer is read.
fn check_allowed_host(url: &str) -> R<()> {
    let allowed = careerbrew_sources::allowed_hosts().map_err(|_| Fail::Refuse)?;
    let Some(allowed) = allowed else {
        return Ok(());
    };
    let host = careerbrew_sources::http::parse_url(url)
        .map_err(|_| Fail::Refuse)?
        .host;
    careerbrew_sources::http::check_host(&host, Some(&allowed))
        .map_err(|error| Fail::Reason(error.message))
}

/// One GET of a watcher turn: `urllib`'s redirects, under the host policy and
/// with no token on another origin. A refusal, a transport error or a time
/// limit is a failed source, as in Python.
fn as_urllib(url: &str, headers: &[(&str, String)]) -> R<Value> {
    let allowed = careerbrew_sources::allowed_hosts().map_err(|_| Fail::Refuse)?;
    let body = careerbrew_sources::transport::Transport::from_env()
        .within(std::time::Duration::from_secs(TIMEOUT_SECONDS))
        .get_as_urllib(url, headers, allowed.as_deref())
        .map_err(|error| Fail::Reason(error.message))?;
    // `json.loads` of bytes skips a byte-order mark.
    let body = body.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&body);
    serde_json::from_slice(body).map_err(|_| Fail::Refuse)
}

/// Evidence and assignment requests share the same transport restriction.
pub(super) fn connector_address(address: &str) -> bool {
    use careerbrew_sources::http::{parse_url, policy_host};
    parse_url(address).is_ok_and(|url| {
        url.scheme == "https" || matches!(policy_host(&url.host), "localhost" | "127.0.0.1" | "::1")
    })
}

/// Check each optional reader before token lookup or requests.
/// The caller keeps the failure in source order alongside healthy readers.
pub(super) fn validate_settings(kind: &str, cfg: &Canon, checkup: bool) -> Result<(), String> {
    let fields: &[&str] = match kind {
        "github" | "outlook" | "pagerduty" => &["api", "token"],
        "jira" => &["base_url", "token", "jql"],
        "slack" => &["token", "query"],
        "gdocs" | "zoom" => &["token"],
        _ => return Ok(()),
    };
    for &key in fields {
        let Some(value) = get(cfg, key) else { continue };
        let Canon::Str(value) = value else {
            return Err(format!("{key} must be text"));
        };
        if matches!(key, "api" | "base_url") && !connector_address(value) {
            // Checkup collects Jira evidence through the same local proxy as
            // its tracker refresh. A direct remote HTTP request stays blocked.
            if checkup && kind == "jira" && careerbrew_sources::transport::via_loopback_proxy(value)
            {
                continue;
            }
            return Err(format!("{key} needs HTTPS or a loopback HTTP address"));
        }
    }
    if kind != "slack" && get(cfg, "days").is_some() {
        let window = days(cfg, "days", 365)
            .map_err(|_| "days must be a number within the supported date range")?;
        if kind == "pagerduty" && window == 0 && days(cfg, "feed_days", FEED_DAYS).is_err() {
            return Err("feed_days must be a number within the supported date range".to_owned());
        }
    }
    Ok(())
}

/// `_fixture_path`'s file name: the path without its outer slashes, each run
/// of other characters one `_`, or "root".
fn fixture_key(path: &str) -> String {
    let mut out = String::new();
    let mut run = false;
    for c in path.trim_matches('/').chars() {
        if c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-') {
            out.push(c);
            run = false;
        } else if !run {
            out.push('_');
            run = true;
        }
    }
    if out.is_empty() {
        "root".to_owned()
    } else {
        out
    }
}

/// `urllib.parse.quote(text)`: `/` and the unreserved characters stay.
fn quote(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b'-' | b'~' | b'/') {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn now_utc() -> chrono::DateTime<chrono::Utc> {
    careerbrew_feed::now_utc()
}

/// Python's integer conversion includes quoted numbers.
fn days(cfg: &Canon, key: &str, default: i64) -> R<i64> {
    let n = match get(cfg, key) {
        None => Some(default),
        Some(Canon::Int(n)) => n.to_string().parse().ok(),
        Some(Canon::Str(text)) => careerbrew_web::token::py_int(text),
        Some(Canon::Bool(value)) => Some(i64::from(*value)),
        Some(Canon::Float(f)) if f.is_finite() => Some(*f as i64),
        _ => None,
    }
    .ok_or(Fail::Refuse)?;
    // Check the Python calendar range before subtracting a duration.
    let window = chrono::Duration::try_days(n).ok_or(Fail::Refuse)?;
    let since = now_utc().checked_sub_signed(window).ok_or(Fail::Refuse)?;
    (1..=9999)
        .contains(&chrono::Datelike::year(&since))
        .then_some(n)
        .ok_or(Fail::Refuse)
}

/// `cfg.get(key, default)` used as a string: None when absent.
fn opt_str(cfg: &Canon, key: &str) -> R<Option<String>> {
    match get(cfg, key) {
        None => Ok(None),
        Some(Canon::Str(text)) => Ok(Some(text.clone())),
        Some(_) => Err(Fail::Refuse),
    }
}

/// A JSON object Python calls `.get` on.
fn obj(value: &Value) -> R<&Map<String, Value>> {
    value.as_object().ok_or(Fail::Refuse)
}

/// `value or {}` used as a mapping: None for a false value.
fn or_obj(value: Option<&Value>) -> R<Option<&Map<String, Value>>> {
    match value {
        Some(Value::Object(map)) => Ok(Some(map)),
        other if !truthy(other) => Ok(None),
        _ => Err(Fail::Refuse),
    }
}

/// `data.get(key, [])` iterated as a list.
fn list_of<'a>(map: &'a Map<String, Value>, key: &str) -> R<&'a [Value]> {
    match map.get(key) {
        None => Ok(&[]),
        Some(Value::Array(items)) => Ok(items),
        Some(_) => Err(Fail::Refuse),
    }
}

/// `map[key]`: a missing key is the `KeyError` Python records.
fn need<'a>(map: &'a Map<String, Value>, key: &str) -> R<&'a Value> {
    map.get(key).ok_or_else(|| Fail::Reason(key_error(key)))
}

/// Python's truth value of a JSON value.
fn truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(items)) => !items.is_empty(),
        Some(Value::Object(map)) => !map.is_empty(),
        Some(Value::Number(n)) => n.as_f64() != Some(0.0),
    }
}

/// `str(value)` (or an f-string) of a JSON scalar.
fn fmt(value: &Value) -> R<String> {
    py_format(value).ok_or(Fail::Refuse)
}

/// A JSON value stored as is in an evidence row: a scalar Python and this
/// port store alike (an object's key order would differ).
fn scalar(value: &Value) -> R<Canon> {
    match value {
        Value::Null => Ok(Canon::Null),
        Value::Bool(b) => Ok(Canon::Bool(*b)),
        Value::String(text) => Ok(Canon::Str(text.clone())),
        Value::Number(_) if !json_float(value) => Ok(careerbrew_setup::value::to_canon(value)),
        _ => Err(Fail::Refuse),
    }
}

fn pair(key: &str, value: Canon) -> (Canon, Canon) {
    (Canon::Str(key.to_owned()), value)
}

/// `connectors._item` with `origin` "user".
fn item(
    kind: &str,
    iid: &str,
    title: &str,
    at: Canon,
    url: Canon,
    tags: &[&str],
    terms: &[String],
) -> Vec<(Canon, Canon)> {
    let mut all = tags_for(title);
    all.extend(tags.iter().map(|tag| (*tag).to_owned()));
    all.sort();
    all.dedup();
    vec![
        pair("id", Canon::Str(format!("{kind}:{iid}"))),
        pair("kind", Canon::Str(kind.to_owned())),
        pair(
            "title",
            Canon::Str(careerbrew_policy::outputs::cut(title, 200, terms)),
        ),
        pair("at", at),
        pair("url", url),
        pair(
            "tags",
            Canon::List(all.into_iter().map(Canon::Str).collect()),
        ),
        pair("origin", Canon::Str("user".to_owned())),
    ]
}

/// One Drive document, checked before it joins the list: id, name, time, link.
fn document(file: &Value) -> R<(String, String, Canon, Canon)> {
    let file = obj(file)?;
    let Value::String(name) = need(file, "name")? else {
        return Err(Fail::Refuse);
    };
    let id = fmt(need(file, "id")?)?;
    let empty = Value::String(String::new());
    let at = scalar(file.get("createdTime").unwrap_or(&empty))?;
    let url = scalar(file.get("webViewLink").unwrap_or(&empty))?;
    Ok((id, name.clone(), at, url))
}

/// One Zoom meeting, checked the same way: id, topic, time.
fn meeting_row(meeting: &Value) -> R<(String, String, Canon)> {
    let meeting = obj(meeting)?;
    let id = fmt(need(meeting, "uuid")?)?;
    let topic = match meeting.get("topic") {
        None => "Meeting".to_owned(),
        Some(Value::String(topic)) => topic.clone(),
        Some(_) => return Err(Fail::Refuse),
    };
    let empty = Value::String(String::new());
    let at = scalar(meeting.get("start_time").unwrap_or(&empty))?;
    Ok((id, topic, at))
}

/// `connectors._meeting_tags`.
fn meeting_tags(topic: &str) -> &'static [&'static str] {
    let low = topic.to_lowercase();
    if ["design review", "architecture", "rfc"]
        .iter()
        .any(|word| low.contains(word))
    {
        &["design"]
    } else if ["1:1", "mentor", "onboard", "interview"]
        .iter()
        .any(|word| low.contains(word))
    {
        &["leadership"]
    } else {
        &["collaboration"]
    }
}

/// `datetime.fromtimestamp(float(ts), UTC).isoformat(timespec="seconds")`
/// for a plain Slack stamp ("1763542800.123456" or a whole number).
fn from_timestamp(ts: &Value) -> R<String> {
    let text = match ts {
        Value::String(text) => text.clone(),
        Value::Number(_) if !json_float(ts) => ts.to_string(),
        _ => return Err(Fail::Refuse),
    };
    let (whole, frac) = text.split_once('.').unwrap_or((&text, ""));
    let plain = !whole.is_empty()
        && whole.len() <= 11
        && whole.bytes().all(|b| b.is_ascii_digit())
        && frac.len() <= 9
        && frac.bytes().all(|b| b.is_ascii_digit())
        && (frac.is_empty() != text.contains('.'));
    if !plain {
        return Err(Fail::Refuse);
    }
    // `float()` then `fromtimestamp`'s split: whole seconds and the
    // microseconds rounded half to even (a round up can carry a second).
    let value: f64 = text.parse().map_err(|_| Fail::Refuse)?;
    let mut secs = value.trunc();
    let micros = ((value - secs) * 1e6).round_ties_even();
    if micros >= 1e6 {
        secs += 1.0;
    }
    #[allow(clippy::cast_possible_truncation)]
    let secs = secs as i64;
    let when = chrono::DateTime::from_timestamp(secs, 0).ok_or(Fail::Refuse)?;
    Ok(when.format("%Y-%m-%dT%H:%M:%S+00:00").to_string())
}

/// `feed._short`: whitespace runs as one space, cut to `limit` characters.
fn short(text: &str, limit: usize) -> String {
    text.split(|c: char| c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c))
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(limit)
        .collect()
}

/// `feed._utc` of a stamp with an offset ("…T…Z" or "…T…+HH:MM", optional
/// fraction): the UTC second "%Y-%m-%dT%H:%M:%SZ". None for another form.
fn utc(raw: &str) -> Option<String> {
    let text = py_strip(raw);
    if !text.is_ascii() {
        return None;
    }
    let text = match text.strip_suffix('Z') {
        Some(head) => format!("{head}+00:00"),
        None => text.to_owned(),
    };
    if text.contains('Z') || text.len() < 25 {
        return None;
    }
    let (body, offset) = text.split_at(text.len() - 6);
    let b = offset.as_bytes();
    let sign = match b[0] {
        b'+' => 1,
        b'-' => -1,
        _ => return None,
    };
    if b[3] != b':' || ![1, 2, 4, 5].iter().all(|&i| b[i].is_ascii_digit()) {
        return None;
    }
    let hours = i64::from(b[1] - b'0') * 10 + i64::from(b[2] - b'0');
    let minutes = i64::from(b[4] - b'0') * 10 + i64::from(b[5] - b'0');
    if hours > 23 || minutes > 59 {
        return None;
    }
    let (second, frac) = body.split_at(19);
    if !frac.is_empty() {
        let digits = frac.strip_prefix('.')?;
        if digits.is_empty() || digits.len() > 6 || !digits.bytes().all(|d| d.is_ascii_digit()) {
            return None;
        }
    }
    let bytes = second.as_bytes();
    let marks = [(4, b'-'), (7, b'-'), (10, b'T'), (13, b':'), (16, b':')];
    if !marks.iter().all(|&(i, m)| bytes[i] == m)
        || !bytes
            .iter()
            .enumerate()
            .all(|(i, d)| marks.iter().any(|&(j, _)| j == i) || d.is_ascii_digit())
    {
        return None;
    }
    let (naive, _) = careerbrew_vault::clock::parse(second).ok()?;
    let shifted = naive - chrono::Duration::minutes(sign * (hours * 60 + minutes));
    if !(1..=9999).contains(&chrono::Datelike::year(&shifted)) {
        return None;
    }
    Some(shifted.format("%Y-%m-%dT%H:%M:%SZ").to_string())
}

#[cfg(test)]
mod tests {
    use super::proxy_on;

    #[test]
    fn a_system_proxy_is_read_from_scutil() {
        let off = "<dictionary> {\n  HTTPEnable : 0\n  HTTPSEnable : 0\n}\n";
        assert!(!proxy_on(off));
        let on = "<dictionary> {\n  HTTPEnable : 0\n  HTTPSEnable : 1\n  HTTPSPort : 8080\n}\n";
        assert!(proxy_on(on));
        assert!(proxy_on("<dictionary> {\n  HTTPEnable : 1\n}\n"));
    }
}

#[cfg(test)]
mod turn_tests {
    use super::*;

    fn connector(extra: &[(&str, &str)]) -> Canon {
        let base = [
            ("kind", "github"),
            ("user", "sample"),
            ("token", "env:SAMPLE"),
        ];
        Canon::Map(
            base.iter()
                .chain(extra)
                .map(|(key, value)| pair(key, Canon::Str((*value).to_owned())))
                .collect(),
        )
    }

    #[test]
    fn a_turn_runs_a_connector_only_on_a_safe_address() {
        assert!(validate_settings("github", &connector(&[]), false).is_ok());
        for api in [
            "http://127.0.0.1:1",
            "http://localhost",
            "http://[::1]:80",
            "https://example.invalid",
        ] {
            assert!(
                validate_settings("github", &connector(&[("api", api)]), false).is_ok(),
                "{api}"
            );
        }
        for api in [
            "http://127.0.0.1.example.invalid",
            "http://127.0.0.1:1@example.invalid",
            "http://example.invalid",
            "http://[::1].example.invalid",
            "http://[2001:db8::1]",
        ] {
            assert!(
                validate_settings("github", &connector(&[("api", api)]), false).is_err(),
                "{api}"
            );
        }
    }
}
