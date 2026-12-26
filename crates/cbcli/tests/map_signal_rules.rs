//! `tests/unit/test_issue_185_signals.py`, the rules with no command of
//! their own (#2088). One test owns this binary's environment.
use careerbrew_day::{inbox, signals};
use careerbrew_setup::value::{from_canon, to_canon};
use careerbrew_vault::{canon::Canon, transfer::Context};
use chrono::{DateTime, Utc};
use serde_json::{json, Value};
use std::{env, fs};

fn now() -> DateTime<Utc> {
    "2026-10-21T10:00:00Z".parse().unwrap()
}

#[test]
fn signal_sources_counts_and_order_hold() {
    each_kind_has_a_source_of_its_own();
    expired_and_reopened_items_are_not_decisions();
    no_decisions_keep_the_saved_order();
}

fn each_kind_has_a_source_of_its_own() {
    for (item, source) in [
        (
            json!({"kind": "impact", "data": {"source": "github"}}),
            "github",
        ),
        (
            json!({"kind": "impact", "data": {"source": "pr"}}),
            "github",
        ),
        (json!({"kind": "project", "data": {"kind": "repo"}}), "repo"),
        (
            json!({"kind": "competency", "data": {"task": "t1", "source": "agent"}}),
            "agent",
        ),
        (
            json!({"kind": "memory", "data": {"project": "billing"}}),
            "project:billing",
        ),
        (
            json!({"kind": "plugin", "origin": "plugin:acme", "data": {"project": "billing"}}),
            "plugin:acme",
        ),
    ] {
        let Ok((kind, found)) = signals::key(&to_canon(&item)) else {
            panic!("no key for {item}");
        };
        assert_eq!((json!(kind), found), (item["kind"].clone(), source.into()));
    }
}

fn expired_and_reopened_items_are_not_decisions() {
    let row = |status: &str| {
        to_canon(
            &json!({"id": status, "type": "proposal", "kind": "plugin", "status": status,
            "origin": "plugin:acme", "decided_at": "2026-10-20T10:00:00", "keep": true}),
        )
    };
    let count = |rows: &[Canon]| {
        let Ok(counts) = signals::inbox_counts(rows, None, now()) else {
            panic!("the rows do not count");
        };
        counts.len()
    };
    assert_eq!(count(&[row("expired"), row("open")]), 0);
    assert_eq!(count(&[row("dismissed")]), 1);
}

fn no_decisions_keep_the_saved_order() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    let root = home.join("data");
    env::set_var("HOME", &home);
    env::set_var("CAREERBREW_HOME", &root);
    env::set_var("CAREERBREW_KEY_FILE", home.join("keys/backup.key"));
    env::set_var("CAREERBREW_EVENTS", "off");
    let item = |plugin: &str| {
        json!({"id": plugin, "type": "proposal", "kind": "plugin", "status": "open",
               "origin": format!("plugin:{plugin}"), "text": "idea", "why": "w",
               "data": {"plugin": plugin, "ref": plugin, "what": "idea", "accept": "ok"}})
    };
    fs::create_dir_all(root.join("day")).unwrap();
    fs::write(root.join(".plaintext"), "").unwrap();
    let saved = json!({"items": [item("b"), item("a")]}).to_string();
    fs::write(root.join("day/inbox.json"), saved).unwrap();
    let context = Context::from_env().unwrap();
    let Ok(rows) = inbox::open_items(&context.store(), &root, now()) else {
        panic!("the inbox does not read");
    };
    let order: Vec<Value> = rows
        .iter()
        .map(|row| from_canon(row)["id"].clone())
        .collect();
    assert_eq!(order, [json!("b"), json!("a")]);
}
