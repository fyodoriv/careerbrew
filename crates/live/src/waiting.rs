//! The reviews that wait for the user (`work review-ask waiting`, issues #142 and #171).
//!
//! One GraphQL read on the github connector, with a time limit and one retry.
//! Nothing is written to GitHub. A part that cannot be read is listed, never
//! dropped.

use crate::{field, now_utc, parse_utc, review, setting, text, Result};
use careerbrew_sources::transport::Transport;
use regex::Regex;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Duration;

/// The time limit for one read call.
pub const LIMIT: Duration = Duration::from_secs(30);
/// A pull request with no update for this many days is stale.
pub const STALE_DAYS: i64 = 30;
/// How far back the "I am part of it" searches look.
pub const RECENT_DAYS: i64 = 14;
const PAGE: usize = 50;

pub const NEVER: &str = "never reviewed";
pub const NEW_COMMITS: &str = "new commits since your review";
pub const ASKED_AGAIN: &str = "asked again";
pub const STALE: &str = "stale";
pub const UNREAD: &str = "could not read";

const NODE: &str = "url number isDraft updatedAt headRefOid author{login __typename} \
repository{nameWithOwner} reviewRequests(first:30){nodes{requestedReviewer{\
... on User{login} ... on Team{slug organization{login}}}}} \
viewerLatestReview{state commit{oid}}";

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub url: String,
    pub state: &'static str,
}

#[derive(Debug, Default)]
pub struct Sweep {
    /// The pull requests that wait for the user, and the ones not read.
    pub rows: Vec<Row>,
    /// The parts of the answer that could not be read, in plain words.
    pub unread: Vec<String>,
    /// Pull request link to the reason it was left out.
    pub skipped: BTreeMap<String, &'static str>,
    /// Pull request link to the reason it waits for nothing.
    pub done: BTreeMap<String, &'static str>,
    /// Reviewed, with no commit since.
    pub current: usize,
    /// `review_scope` is empty, so every changed path counts.
    pub scope_unset: bool,
}

impl Sweep {
    /// The rows a review session drafts: all but stale and unread ones.
    pub fn to_draft(&self) -> usize {
        self.rows
            .iter()
            .filter(|row| row.state != STALE && row.state != UNREAD)
            .count()
    }

    /// `skipped` counted by reason.
    pub fn skip_counts(&self) -> BTreeMap<&'static str, usize> {
        let mut counts = BTreeMap::new();
        for reason in self.skipped.values() {
            *counts.entry(*reason).or_insert(0) += 1;
        }
        counts
    }
}

struct Rules {
    teams: BTreeSet<String>,
    scope: Vec<Regex>,
    repos: BTreeSet<String>,
    /// Repositories that count only when a request names the user.
    quiet: BTreeSet<String>,
}

fn list(root: &Path, key: &str) -> Result<Vec<String>> {
    Ok(setting(root, key, json!([]))?
        .as_array()
        .into_iter()
        .flatten()
        .map(|value| text(Some(value)).trim().to_owned())
        .filter(|value| !value.is_empty())
        .collect())
}

fn name_part(value: &str) -> bool {
    !value.is_empty()
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
}

fn slug(value: &str) -> Option<(&str, &str)> {
    value
        .split_once('/')
        .filter(|(owner, name)| name_part(owner) && name_part(name))
}

/// Reads the list. `links` are pull request links from chat asks: they are
/// read too, whatever team they belong to.
pub fn sweep(root: &Path, links: &[String]) -> Result<Sweep> {
    let mut out = Sweep::default();
    let rules = Rules {
        teams: list(root, "review_teams")?
            .iter()
            .map(|team| team.trim_start_matches('@').to_lowercase())
            .collect(),
        scope: list(root, "review_scope")?
            .iter()
            .map(|glob| review::pattern(glob))
            .collect(),
        repos: list(root, "review_all_prs")?
            .iter()
            .map(|repo| repo.to_lowercase())
            .collect(),
        quiet: list(root, "review_skip_unless_asked")?
            .iter()
            .map(|repo| repo.to_lowercase())
            .collect(),
    };
    out.scope_unset = rules.scope.is_empty();
    let source = match review::connector(root) {
        Ok(source) => source,
        Err(error) => {
            out.unread.push(format!("GitHub: {}", error.message));
            return Ok(out);
        }
    };
    let api = match text(field(&source, "api")) {
        api if api.is_empty() => "https://api.github.com".to_owned(),
        api => api.trim_end_matches('/').to_owned(),
    };
    let host = review::web_host(&api).to_lowercase();
    let since = (now_utc() - chrono::Duration::days(RECENT_DAYS)).format("%Y-%m-%d");
    let fields = if rules.scope.is_empty() {
        NODE.to_owned()
    } else {
        format!("{NODE} files(first:100){{pageInfo{{hasNextPage}} nodes{{path}}}}")
    };

    // Alias to the words that name it when it cannot be read.
    let mut parts = BTreeMap::<String, String>::new();
    let mut query = String::from("query{viewer{login}");
    for (alias, label, terms) in [
        ("requested", "your review requests", "review-requested:@me"),
        ("involved", "pull requests you are part of", "involves:@me"),
        ("reviewed", "pull requests you reviewed", "reviewed-by:@me"),
    ] {
        let recent = if alias == "requested" {
            String::new()
        } else {
            format!(" updated:>={since}")
        };
        query.push_str(&format!(
            " {alias}:search(query:\"is:open is:pr {terms}{recent}\",type:ISSUE,first:{PAGE})\
{{pageInfo{{hasNextPage}} nodes{{... on PullRequest{{{fields}}}}}}}"
        ));
        parts.insert(alias.to_owned(), label.to_owned());
    }
    for (index, repo) in rules.repos.iter().enumerate() {
        let Some((owner, name)) = slug(repo) else {
            out.unread
                .push("a review_all_prs entry is not owner/name".to_owned());
            continue;
        };
        query.push_str(&format!(
            " r{index}:repository(owner:\"{owner}\",name:\"{name}\")\
{{pullRequests(states:OPEN,first:{PAGE},orderBy:{{field:UPDATED_AT,direction:DESC}})\
{{pageInfo{{hasNextPage}} nodes{{{fields}}}}}}}"
        ));
        parts.insert(
            format!("r{index}"),
            format!("review_all_prs repository {}", index + 1),
        );
    }
    let mut asked = BTreeSet::new();
    for (index, link) in links.iter().collect::<BTreeSet<_>>().iter().enumerate() {
        let reference = match review::parse_url(link) {
            Ok(reference) if text(field(&reference, "host")).to_lowercase() == host => reference,
            _ => {
                out.unread
                    .push("a linked pull request on another host".to_owned());
                continue;
            }
        };
        let (owner, name) = (
            text(field(&reference, "owner")),
            text(field(&reference, "repo")),
        );
        let number = reference["number"].as_i64().unwrap_or_default();
        query.push_str(&format!(
            " p{index}:repository(owner:\"{owner}\",name:\"{name}\")\
{{pullRequest(number:{number}){{state {fields}}}}}"
        ));
        asked.insert(format!("{owner}/{name}/{number}").to_lowercase());
        parts.insert(format!("p{index}"), "a linked pull request".to_owned());
    }
    query.push('}');

    let answer = match read(&source, &api, &query) {
        Ok(answer) => answer,
        Err(why) => {
            out.unread.push(format!("GitHub: {why}"));
            return Ok(out);
        }
    };
    let data = &answer["data"];
    let me = text(field(&data["viewer"], "login")).to_lowercase();
    if me.is_empty() {
        out.unread.push("GitHub: your account".to_owned());
        return Ok(out);
    }
    let mut seen = BTreeSet::new();
    for (alias, label) in &parts {
        let found = &data[alias.as_str()];
        let (nodes, more) = if alias.starts_with('p') {
            let pr = &found["pullRequest"];
            match pr["state"].as_str() {
                Some("OPEN") => (Some(vec![pr.clone()]), false),
                // A closed or merged pull request waits for nothing.
                Some(_) => {
                    out.done.insert(text(field(pr, "url")), "closed or merged");
                    (Some(Vec::new()), false)
                }
                None => (None, false),
            }
        } else {
            let page = if is_repo(alias) {
                &found["pullRequests"]
            } else {
                found
            };
            (
                page["nodes"].as_array().cloned(),
                page["pageInfo"]["hasNextPage"] == json!(true),
            )
        };
        let Some(nodes) = nodes else {
            out.unread.push(label.clone());
            continue;
        };
        if more {
            out.unread
                .push(format!("{label}: the list is cut at {PAGE}"));
        }
        for node in nodes {
            classify(&node, &me, &rules, &asked, &mut seen, &mut out);
        }
    }
    let failed = answer["errors"].as_array().is_some_and(|e| !e.is_empty());
    if failed && out.unread.is_empty() {
        out.unread
            .push("GitHub reported an error for part of the answer".to_owned());
    }
    out.rows.sort_by(|a, b| a.url.cmp(&b.url));
    Ok(out)
}

/// `r0`, `r1`, ...: a whole repository. `requested` and `reviewed` are searches.
fn is_repo(alias: &str) -> bool {
    alias
        .strip_prefix('r')
        .is_some_and(|rest| rest.parse::<usize>().is_ok())
}

/// Try at most twice. The reason never holds the answer or the token.
fn read(source: &Value, api: &str, query: &str) -> std::result::Result<Value, String> {
    let allowed = careerbrew_sources::allowed_hosts().map_err(|_| "the plugin host policy")?;
    let token = careerbrew_sources::transport::secret(&text(field(source, "token")))
        .map_err(|_| "no token (fix: careerbrew connect github)")?;
    let url = match api.strip_suffix("/api/v3") {
        Some(base) => format!("{base}/api/graphql"),
        None => format!("{api}/graphql"),
    };
    let headers = vec![("Authorization", format!("Bearer {token}"))];
    read_with_retry(
        || {
            Transport::from_env().within(LIMIT).post_json(
                &url,
                &headers,
                &json!({"query": query}),
                allowed.as_deref(),
            )
        },
        now_utc,
    )
}

fn read_with_retry(
    mut send: impl FnMut() -> careerbrew_sources::Result<Value>,
    now: impl Fn() -> chrono::DateTime<chrono::Utc>,
) -> std::result::Result<Value, String> {
    let mut why = String::new();
    for _ in 0..2 {
        match send() {
            Ok(answer) if answer["data"].is_object() => return Ok(answer),
            Ok(_) => why = "the answer holds no data".to_owned(),
            Err(error) if error.http_error_status() == Some(429) => {
                let retry = error
                    .retry_after_seconds
                    .and_then(|seconds| i64::try_from(seconds).ok())
                    .and_then(chrono::Duration::try_seconds)
                    .and_then(|delay| now().checked_add_signed(delay))
                    .map(|at| format!("at {}", at.format("%Y-%m-%d %H:%M:%S UTC")))
                    .unwrap_or_else(|| "later".to_owned());
                return Err(format!("rate limited (HTTP 429). Try again {retry}."));
            }
            Err(error) => why = format!("the read failed ({})", error.class),
        }
    }
    Err(why)
}

#[test]
fn rate_limit_stops_after_one_call_and_names_the_retry_time() {
    let mut calls = 0;
    let now = chrono::DateTime::from_timestamp(0, 0).unwrap();
    let reason = read_with_retry(
        || {
            calls += 1;
            let mut error = careerbrew_sources::SourceError::http(429);
            error.retry_after_seconds = Some(120);
            Err(error)
        },
        || now,
    )
    .unwrap_err();
    assert_eq!(calls, 1);
    assert!(reason.contains("1970-01-01 00:02:00 UTC"), "{reason}");
}

fn classify(
    node: &Value,
    me: &str,
    rules: &Rules,
    asked: &BTreeSet<String>,
    seen: &mut BTreeSet<String>,
    out: &mut Sweep,
) {
    let url = text(field(node, "url"));
    if url.is_empty() {
        out.unread.push("a pull request with no link".to_owned());
        return;
    }
    if !seen.insert(url.clone()) {
        return;
    }
    let author = text(field(&node["author"], "login")).to_lowercase();
    let repo = text(field(&node["repository"], "nameWithOwner")).to_lowercase();
    let head = text(field(node, "headRefOid"));
    let updated = parse_utc(&text(field(node, "updatedAt")));
    let (Some(draft), Some(updated), Some(requests)) = (
        node["isDraft"].as_bool(),
        updated,
        node["reviewRequests"]["nodes"].as_array(),
    ) else {
        out.rows.push(Row { url, state: UNREAD });
        return;
    };
    if repo.is_empty() || head.is_empty() {
        out.rows.push(Row { url, state: UNREAD });
        return;
    }
    let by_name = requests
        .iter()
        .any(|request| text(field(&request["requestedReviewer"], "login")).to_lowercase() == me);
    let by_team = requests.iter().any(|request| {
        let reviewer = &request["requestedReviewer"];
        let team = format!(
            "{}/{}",
            text(field(&reviewer["organization"], "login")),
            text(field(reviewer, "slug"))
        );
        rules.teams.contains(&team.to_lowercase())
    });
    let review = &node["viewerLatestReview"];
    // A review the user has not sent yet counts as none.
    let reviewed = review
        .as_object()
        .filter(|_| review["state"] != json!("PENDING"));
    let number = node["number"].as_i64().unwrap_or_default();
    let linked = asked.contains(&format!("{repo}/{number}"));
    let bot = node["author"]["__typename"] == json!("Bot")
        || author.ends_with("[bot]")
        || matches!(author.as_str(), "renovate" | "dependabot");
    let reason = if author == me {
        Some("yours")
    } else if bot {
        Some("from a bot")
    } else if draft && !by_name {
        Some("draft")
    } else if !by_name && rules.quiet.contains(&repo) {
        Some("repository skipped unless asked")
    } else if !(rules.teams.is_empty()
        || by_team
        || by_name
        || linked
        || reviewed.is_some()
        || rules.repos.contains(&repo))
    {
        Some("outside your teams")
    } else {
        None
    };
    if let Some(reason) = reason {
        out.skipped.insert(url, reason);
        return;
    }
    if !rules.scope.is_empty() {
        let Some(files) = node["files"]["nodes"].as_array() else {
            out.rows.push(Row { url, state: UNREAD });
            return;
        };
        let inside = files.iter().any(|file| {
            let path = text(field(file, "path"));
            rules.scope.iter().any(|glob| glob.is_match(&path))
        });
        if !inside {
            if node["files"]["pageInfo"]["hasNextPage"] == json!(false) {
                out.skipped.insert(url, "outside your scope");
            } else {
                out.rows.push(Row { url, state: UNREAD });
            }
            return;
        }
    }
    let state = match reviewed {
        None => NEVER,
        Some(_) if text(field(&review["commit"], "oid")) != head => NEW_COMMITS,
        Some(_) if by_name => ASKED_AGAIN,
        Some(_) => {
            out.current += 1;
            out.done.insert(url, "already reviewed");
            return;
        }
    };
    let old = now_utc() - updated >= chrono::Duration::days(STALE_DAYS);
    out.rows.push(Row {
        url,
        state: if old { STALE } else { state },
    });
}
