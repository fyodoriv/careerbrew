//! Check the compiled Rust registry against the catalog and routing table.
mod common;
#[allow(dead_code)]
mod catalog {
    include!("../../../xtask/tests/fixtures/capture/catalog.rs");
}

use careerbrew_cli::{
    registry::{Registry, REGISTRY},
    render::json_listing,
};
use common::routes;
use serde_json::{json, Value};
use std::collections::BTreeSet;

const KEPT: &str = include_str!("../../../tests/fixtures/frozen-native-routes.txt");
fn committed() -> Value {
    serde_json::from_str(REGISTRY).unwrap()
}

fn assert_exclusive(groups: &Value) {
    let expected = json!({
        "work.project.source": [{"flags": ["--undo-remove", "--remove"], "required": false}],
        "work.project.rules-set": [{"flags": ["--text", "--clear"], "required": true}],
        "work.project.list": [{"flags": ["--status", "--active", "--all"], "required": false}],
        "work.project.explain": [{"flags": ["--short", "--deep"], "required": false}],
        "day.wrap": [{"flags": ["--at", "--hold"], "required": false}],
        "indie.measure": [{"flags": ["--value", "--remove-last"], "required": false}]
    });
    assert_eq!(groups, &expected, "exclusive registry drift");
}

#[test]
#[should_panic(expected = "exclusive registry drift")]
fn exclusive_groups_reject_a_removed_flag() {
    let mut groups = committed()["exclusive"].take();
    groups["work.project.list"][0]["flags"]
        .as_array_mut()
        .unwrap()
        .pop();
    assert_exclusive(&groups);
}

#[test]
#[should_panic(expected = "exclusive registry drift")]
fn exclusive_groups_reject_a_flipped_requirement() {
    let mut groups = committed()["exclusive"].take();
    groups["work.project.rules-set"][0]["required"] = json!(false);
    assert_exclusive(&groups);
}

#[test]
#[should_panic(expected = "exclusive registry drift")]
fn exclusive_groups_reject_an_empty_group() {
    let mut groups = committed()["exclusive"].take();
    groups["day.wrap"][0]["flags"] = json!([]);
    assert_exclusive(&groups);
}

#[test]
fn exclusive_group_members_require_one_long_flag() {
    let registry = committed();
    assert_exclusive(&registry["exclusive"]);
    for (name, groups) in registry["exclusive"].as_object().unwrap() {
        let row = registry["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["name"] == name.as_str())
            .unwrap();
        for group in groups.as_array().unwrap() {
            let mut seen = BTreeSet::new();
            let flags = group["flags"].as_array().unwrap();
            assert!(flags.len() >= 2, "{name}: expected at least two flags");
            for flag in flags {
                let flag = flag.as_str().unwrap();
                assert!(
                    flag.starts_with("--") && seen.insert(flag),
                    "{name}: {flag}"
                );
                let args = row["args"].as_array().unwrap();
                assert_eq!(
                    args.iter().filter(|arg| arg["flag"] == flag).count(),
                    1,
                    "{name}: {flag}"
                );
            }
        }
    }
}

#[test]
fn compiled_rows_match_the_current_catalog() {
    let registry = Registry::load().unwrap();
    let rows = json_listing(&registry.rows.iter().collect::<Vec<_>>());
    assert!(rows == catalog::ACTIONS, "native catalog drift");
    let expected = committed();
    assert_eq!(expected["meta"]["rows"], registry.rows.len());
    let actual: Value = serde_json::from_str(&rows).unwrap();
    assert_eq!(actual, expected["rows"]);
}

#[test]
fn every_command_has_help_and_a_native_route() {
    let registry = Registry::load().unwrap();
    let names: Vec<_> = registry
        .rows
        .iter()
        .filter(|r| r.get("route").is_none())
        .map(|r| r.get("name").unwrap().as_str().unwrap())
        .collect();
    let table = routes();
    assert_eq!(
        table.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(),
        names
    );
    assert!(registry.help("").unwrap().starts_with("usage: careerbrew"));
    for (name, route) in &table {
        assert_eq!(route, "native", "{name}");
        assert!(registry.help(&name.replace('.', " ")).is_some(), "{name}");
    }
    assert_eq!(names.iter().collect::<BTreeSet<_>>().len(), names.len());
}

#[test]
fn web_only_rows_use_the_action_endpoint_and_have_no_cli_help() {
    let registry = Registry::load().unwrap();
    // Exercise the checks even when every catalog action has a CLI command.
    let example = careerbrew_cli::registry::parse(
        r#"{"name":"jobs.synthetic-count","route":"/api/actions/jobs.synthetic-count"}"#,
    )
    .unwrap();
    for row in registry.rows.iter().chain([&example]) {
        let Some(route) = row.get("route") else {
            continue;
        };
        let name = row.get("name").unwrap().as_str().unwrap();
        assert_eq!(route.as_str().unwrap(), format!("/api/actions/{name}"));
        assert!(registry.help(&name.replace('.', " ")).is_none(), "{name}");
    }
}

#[test]
fn policy_notes_match_the_frozen_catalog() {
    let catalog: Vec<Value> = serde_json::from_str(catalog::ACTIONS).unwrap();
    let registry = committed();
    let notes = &registry["notes"];
    for (key, field) in [
        ("terminal_only", "terminal_only"),
        ("confirm", "confirm"),
        ("agent_notes", "agent_note"),
    ] {
        let expected: serde_json::Map<String, Value> = catalog
            .iter()
            .filter(|row| !row[field].is_null())
            .map(|row| (row["name"].as_str().unwrap().to_owned(), row[field].clone()))
            .collect();
        assert_eq!(notes[key], Value::Object(expected), "{key}");
    }
    let mut confirmed: Vec<_> = catalog
        .iter()
        .filter(|row| {
            !row["confirm"].is_null()
                && row["args"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|arg| arg["flag"] == "--yes")
        })
        .map(|row| row["name"].as_str().unwrap())
        .collect();
    confirmed.sort_unstable();
    assert_eq!(notes["yes_from_confirm"], json!(confirmed));
}

fn retired<'a>(kept: &'a str, table: &[(String, String)]) -> BTreeSet<&'a str> {
    let native: BTreeSet<_> = table
        .iter()
        .filter(|(_, route)| route == "native")
        .map(|(name, _)| name.as_str())
        .collect();
    kept.lines().filter(|name| !native.contains(name)).collect()
}

#[test]
fn adding_a_route_is_safe_but_retirement_requires_evidence() {
    let lost = retired(KEPT, &routes());
    assert!(
        lost.is_empty(),
        "native routes retired without evidence: {lost:?}"
    );
    let kept = "actions\ninit\n";
    let mut rows = vec![
        ("actions".into(), "native".into()),
        ("init".into(), "native".into()),
        ("new.port".into(), "native".into()),
    ];
    assert!(retired(kept, &rows).is_empty());
    rows[1].1 = "python".into();
    assert_eq!(retired(kept, &rows), BTreeSet::from(["init"]));
    rows.remove(1);
    assert_eq!(retired(kept, &rows), BTreeSet::from(["init"]));
}

#[test]
fn work_indie_guidance_names_the_shared_command() {
    let check = |text: &str| {
        assert!(text.contains("/work"));
        assert!(!text.contains("/indie"));
    };
    let registry = Registry::load().unwrap();
    check(registry.help("").unwrap());
    for (name, field) in [
        ("day.sessions-page", "terminal_only"),
        ("indie.decide", "agent_note"),
    ] {
        let row = registry
            .rows
            .iter()
            .find(|row| row.get("name").and_then(|v| v.as_str()) == Some(name))
            .unwrap();
        check(row.get(field).unwrap().as_str().unwrap());
    }
    let result = careerbrew_purevec::run(
        "settings",
        &json!({"vectors":[{"id":"defaults","op":"effective","input":{}}]}),
    )
    .unwrap();
    let defaults = result["results"][0]["output"]["ok"].as_array().unwrap();
    fn field<'a>(row: &'a Value, name: &str) -> &'a str {
        let pair = row["v"]
            .as_array()
            .unwrap()
            .iter()
            .find(|pair| pair[0]["v"] == name)
            .unwrap();
        pair[1]["v"].as_str().unwrap()
    }
    for name in ["indie_session_model", "indie_session_effort"] {
        let row = defaults
            .iter()
            .find(|row| field(row, "key") == name)
            .unwrap();
        check(field(row, "help"));
    }
}
