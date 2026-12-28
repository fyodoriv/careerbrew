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

#[test]
fn exclusive_group_members_require_one_long_flag() {
    let registry = committed();
    for (name, groups) in registry["exclusive"].as_object().unwrap() {
        let row = registry["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["name"] == name.as_str())
            .unwrap();
        for group in groups.as_array().unwrap() {
            let mut seen = BTreeSet::new();
            for flag in group["flags"].as_array().unwrap() {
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
fn every_command_has_help_a_route_and_the_live_policy_notes() {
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
    let expected = committed();
    let notes = &expected["notes"];
    for row in expected["rows"].as_array().unwrap() {
        let name = row["name"].as_str().unwrap();
        for (key, field) in [
            ("terminal_only", "terminal_only"),
            ("confirm", "confirm"),
            ("agent_notes", "agent_note"),
        ] {
            assert_eq!(row[field], notes[key][name], "{name}: {field}");
        }
        if let Some(route) = row.get("route") {
            assert!(!names.contains(&name));
            assert_eq!(route.as_str().unwrap(), format!("/api/actions/{name}"));
            assert!(registry.help(&name.replace('.', " ")).is_none());
        }
    }
    for name in notes["yes_from_confirm"].as_array().unwrap() {
        assert!(names.contains(&name.as_str().unwrap()));
    }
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
