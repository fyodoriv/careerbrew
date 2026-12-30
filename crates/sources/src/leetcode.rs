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
        let incomplete = || {
            SourceError::value("Incomplete solved list. Nothing changed. Retry the LeetCode sync.")
        };
        // Recent submissions may overlap this list but cannot fill a gap in it.
        let mut solved = BTreeSet::new();
        let mut expected = None;
        let mut skip = 0usize;
        loop {
            let value = fetch(&headers, json!({"query":SOLVED,"variables":{"skip":skip}}))?;
            if let Some(errors) = value["errors"].as_array().filter(|rows| !rows.is_empty()) {
                if errors.iter().any(|error| {
                    error["message"] == "Unauthenticated"
                        || error["extensions"]["code"] == "UNAUTHENTICATED"
                }) {
                    return Err(SourceError::value("LeetCode authentication expired before sync finished. Sign in again. Nothing changed."));
                }
                return Err(incomplete());
            }
            let page = &value["data"]["questionList"];
            let total = page["totalNum"].as_u64().ok_or_else(incomplete)?;
            let rows = page["data"].as_array().ok_or_else(incomplete)?;
            if total > 5000 || *expected.get_or_insert(total) != total {
                return Err(incomplete());
            }
            let batch: Vec<_> = slugs(&page["data"]).collect();
            if batch.len() != rows.len() || (rows.is_empty() && skip < total as usize) {
                return Err(incomplete());
            }
            skip += rows.len();
            solved.extend(batch);
            if solved.len() != skip || skip > total as usize {
                return Err(incomplete());
            }
            if skip == total as usize {
                ids.extend(solved);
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
    fn capped_pages_advance_by_received_rows_and_stop_on_an_early_empty_page() {
        for early_empty in [false, true] {
            let mut offsets = Vec::new();
            let result = collect("sample", "synthetic", "", |_, body| {
                if body["query"] == RECENT {
                    return Ok(json!({"data":{"recentAcSubmissionList":[]}}));
                }
                let skip = body["variables"]["skip"].as_u64().unwrap();
                offsets.push(skip);
                assert!(offsets.len() <= 3);
                let end = if early_empty && skip == 100 {
                    skip
                } else {
                    (skip + 100).min(250)
                };
                let rows: Vec<_> = (skip..end)
                    .map(|n| json!({"titleSlug":format!("sample-{n}")}))
                    .collect();
                Ok(json!({"data":{"questionList":{"totalNum":250,"data":rows}}}))
            });
            if early_empty {
                assert_eq!(offsets, [0, 100]);
                assert!(result.is_err());
            } else {
                assert_eq!(offsets, [0, 100, 200]);
                assert_eq!(result.unwrap().slugs.len(), 250);
            }
        }
    }

    #[test]
    fn expired_second_page_never_returns_partial_history() {
        let rows: Vec<_> = (0..500)
            .map(|n| json!({"titleSlug":format!("sample-{n}")}))
            .collect();
        let result = collect("sample", "synthetic", "", |_, body| {
            if body["query"] == RECENT {
                return Ok(json!({"data":{"recentAcSubmissionList":[]}}));
            }
            if body["variables"]["skip"] == 0 {
                return Ok(json!({"data":{"questionList":{"totalNum":501,"data":rows}}}));
            }
            assert_eq!(body["variables"]["skip"], 500);
            Ok(json!({"errors":[{"message":"Unauthenticated"}],"data":{"questionList":null}}))
        });
        let error = result
            .err()
            .expect("partial history must not reach mark_solved");
        assert_eq!(error.class, "ValueError");
        assert!(error.message.contains("authentication expired"));
    }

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
                    let rows: Vec<_> = if calls == 2 {
                        (0..500)
                            .map(|n| json!({"titleSlug":format!("sample-{n}")}))
                            .collect()
                    } else {
                        vec![json!({"titleSlug":"first"})]
                    };
                    let page = json!({"totalNum":501, "data":rows});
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
                let mut expected: BTreeSet<_> = (0..500).map(|n| format!("sample-{n}")).collect();
                expected.insert("first".to_owned());
                assert_eq!(profile.slugs, expected.into_iter().collect::<Vec<_>>())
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
