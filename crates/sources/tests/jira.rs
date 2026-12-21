//! Jira (#19): a rejected token is a source error, not an empty success,
//! and every page of results is read.

use careerbrew_sources::{connectors, Result, SourceError};
use serde_json::{json, Value};

fn issue(key: &str) -> Value {
    json!({"key": key, "fields": {"summary": format!("done {key}"), "resolutiondate": "2026-10-01T00:00:00.000+0000", "issuetype": {"name": "Task"}}})
}

#[test]
fn jira_reports_a_rejected_token_and_reads_every_page() {
    std::env::set_var("CB_TEST_TOKEN", "synthetic-token");
    let cfg = json!({"kind": "jira", "token": "env:CB_TEST_TOKEN", "base_url": "https://jira.example.com", "email": "me@example.com"});

    let mut rejecting = |url: &str| -> Result<Value> {
        if url.ends_with("/myself") {
            return Err(SourceError::http(401));
        }
        Ok(json!({"issues": [], "isLast": true}))
    };
    let error = connectors::jira(&cfg, "user", &mut rejecting).unwrap_err();
    assert_eq!(error.class, "ConnectorError");
    assert!(
        error.message.contains("rejected the token"),
        "{}",
        error.message
    );

    let mut seen = Vec::new();
    let mut paged = |url: &str| -> Result<Value> {
        if url.ends_with("/myself") {
            return Ok(json!({"accountId": "x"}));
        }
        seen.push(url.to_owned());
        if !url.contains("nextPageToken=") {
            let first = (0..100)
                .map(|n| issue(&format!("PROJ-{n}")))
                .collect::<Vec<_>>();
            return Ok(json!({"issues": first, "nextPageToken": "tok2", "isLast": false}));
        }
        Ok(json!({"issues": [issue("PROJ-100")], "isLast": true}))
    };
    let got = connectors::jira(&cfg, "user", &mut paged).unwrap();
    assert_eq!(got.len(), 101);
    assert_eq!(seen.len(), 2);
    assert!(seen[1].contains("nextPageToken=tok2"), "{}", seen[1]);
}
