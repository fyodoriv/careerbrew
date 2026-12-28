//! Read-only study sync. The invocation owns the optional session and the
//! collected slugs. Credentials only accompany the fixed solved-list query.
use crate::{http, net, Result, SourceError};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::time::Duration;

const URL: &str = "https://leetcode.com/graphql";
const USER_AGENT: &str = "careerbrew/0.2 (personal study sync)";
const RECENT: &str = "query recentAc($username: String!, $limit: Int!) { recentAcSubmissionList(username: $username, limit: $limit) { titleSlug } }";
const SOLVED: &str = "query solved($skip: Int!) { questionList(categorySlug: \"\", limit: 500, skip: $skip, filters: {status: AC}) { totalNum data { titleSlug } } }";
const PROFILE: &str = "query($u:String!){matchedUser(username:$u){submitStatsGlobal{acSubmissionNum{difficulty count}}}}";

pub struct Profile {
    pub slugs: Vec<String>,
    pub total: Option<u64>,
}

fn slugs(rows: &Value) -> impl Iterator<Item = String> + '_ {
    rows.as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| row["titleSlug"].as_str())
        .filter(|s| !s.is_empty())
        .map(String::from)
}

fn collect(
    username: &str,
    session: &str,
    csrf: &str,
    mut fetch: impl FnMut(&[(&str, String)], Value) -> Result<Value>,
) -> Result<Profile> {
    if !username.chars().any(char::is_alphanumeric)
        || !username
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_'))
    {
        return Err(SourceError::value("give your public LeetCode username"));
    }
    let public = [
        ("Referer", "https://leetcode.com".into()),
        ("User-Agent", USER_AGENT.into()),
    ];
    let recent = fetch(
        &public,
        json!({"query":RECENT,"variables":{"username":username,"limit":20}}),
    )?;
    let mut ids: BTreeSet<_> = slugs(&recent["data"]["recentAcSubmissionList"]).collect();
    if !session.is_empty() {
        let mut cookie = format!("LEETCODE_SESSION={session}");
        let mut headers = vec![
            ("Referer", "https://leetcode.com/problemset/".into()),
            ("User-Agent", USER_AGENT.into()),
        ];
        if !csrf.is_empty() {
            cookie.push_str(&format!("; csrftoken={csrf}"));
            headers.push(("x-csrftoken", csrf.into()))
        }
        headers.push(("Cookie", cookie));
        for skip in (0..5000).step_by(500) {
            let value = fetch(&headers, json!({"query":SOLVED,"variables":{"skip":skip}}))?;
            let page = &value["data"]["questionList"];
            ids.extend(slugs(&page["data"]));
            if skip + 500 >= page["totalNum"].as_u64().unwrap_or_default() {
                break;
            }
        }
    }
    let total = if ids.is_empty() {
        fetch(&public, json!({"query":PROFILE,"variables":{"u":username}}))
            .ok()
            .and_then(|v| {
                v["data"]["matchedUser"]["submitStatsGlobal"]["acSubmissionNum"]
                    .as_array()?
                    .iter()
                    .find(|r| r["difficulty"] == "All")?["count"]
                    .as_u64()
            })
    } else {
        None
    };
    Ok(Profile {
        slugs: ids.into_iter().collect(),
        total,
    })
}

pub fn read(username: &str) -> Result<Profile> {
    let allowed = crate::allowed_hosts()?;
    http::check_host(URL, allowed.as_deref())?;
    let session = std::env::var("LEETCODE_SESSION").unwrap_or_default();
    let csrf = std::env::var("LEETCODE_CSRF").unwrap_or_default();
    collect(username, session.trim(), csrf.trim(), |headers, body| {
        if let Some(dir) = std::env::var_os("CAREERBREW_HTTP_FIXTURES").filter(|v| !v.is_empty()) {
            return http::get_json(std::path::Path::new(&dir), URL, allowed.as_deref());
        }
        let mut headers = headers.to_vec();
        headers.push(("Accept", "application/json".into()));
        headers.push(("Content-Type", "application/json".into()));
        match net::request(
            URL,
            &headers,
            Duration::from_secs(30),
            Some(&body.to_string()),
        ) {
            net::Got::Body(bytes) => Ok(serde_json::from_slice(&bytes)?),
            net::Got::Status(status, _) => Err(SourceError::http(status)),
            net::Got::Other(_) => Err(SourceError::new("URLError", "LeetCode is unreachable")),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn public_and_authenticated_pages_stay_separate() {
        for session in ["", "synthetic"] {
            let mut calls = 0;
            let profile = collect("sample", session, "placeholder", |headers, body| {
                let private = body["query"] == SOLVED;
                let has = |key| headers.iter().any(|(name, _)| *name == key);
                assert_eq!(has("Cookie"), private);
                assert_eq!(has("x-csrftoken"), private);
                let cookie = headers.iter().find(|(name, _)| *name == "Cookie");
                assert!(cookie.is_none_or(|(_, value)| value.contains(session)));
                assert!(headers.iter().any(|(name, value)| {
                    *name == "User-Agent" && value == "careerbrew/0.2 (personal study sync)"
                }));
                calls += 1;
                if private {
                    assert_eq!(body["variables"]["skip"], (calls - 2) * 500);
                    let page = json!({"totalNum":501, "data":[{"titleSlug":"second"}]});
                    Ok(json!({"data":{"questionList":page}}))
                } else {
                    let first = json!({"titleSlug":"first"});
                    Ok(json!({"data":{"recentAcSubmissionList":[first,first]}}))
                }
            })
            .unwrap();
            if session.is_empty() {
                assert_eq!(calls, 1);
                assert_eq!(profile.slugs, ["first"])
            } else {
                assert_eq!(calls, 3);
                assert_eq!(profile.slugs, ["first", "second"])
            }
        }
    }
    #[test]
    fn validate_before_network_and_keep_unreachable_distinct_from_empty() {
        assert!(collect("bad name", "", "", |_, _| panic!()).is_err());
        assert!(collect("sample", "", "", |_, _| Err(SourceError::http(503))).is_err());
        let profile = collect("sample", "", "", |_, _| {
            let stats = json!({"acSubmissionNum":[{"difficulty":"All","count":7}]});
            Ok(json!({"data":{"matchedUser":{"submitStatsGlobal":stats}}}))
        })
        .unwrap();
        assert_eq!(profile.total, Some(7));
        assert!(profile.slugs.is_empty());
    }
}
