//! Readiness and the owner's first turn (#308, #310).
use super::*;
use careerbrew_workday::{stages, steps};
use serde_json::{json, Value};

const ORDERED: Files = &[
    PLAIN,
    (
        "settings.yaml",
        "timezone: Etc/UTC
work_steps:
- step: /a
  scope: a
- step: /b
  scope: b
  after: /a
",
    ),
    (
        "day/work-2026-11-20.json",
        r#"{"day":"2026-11-20","handled":{},"rows":[{"step":"/careerbrew","status":"done"},{"step":"/a","status":"done"}]}"#,
    ),
];
const OPERATOR: Files = &[
    PLAIN,
    (
        "settings.yaml",
        "timezone: Etc/UTC
work_steps:
- step: /sessions
  operatorTurn: true
  scope: sessions
",
    ),
];
const FAILED: Files = &[
    PLAIN,
    (
        "settings.yaml",
        "timezone: Etc/UTC
work_signin_probe: sh -c 'exit 3'
work_steps:
- step: /dispatch
  operator_turn: true
  uses: browser:sso
",
    ),
];

fn answer(home: &Home, args: &[&str], label: &str) -> String {
    let (got, _) = oracle::compare_live(home, args, true, label);
    assert_eq!(got.code, Some(0), "{label}: {}", got.stdout);
    got.stdout
}

#[test]
fn day_check_lists_the_successor() {
    strict(NOW);
    let h = run_home("dispatch-order", ORDERED);
    let out = answer(&h, &["day", "check", "--json"], "successor");
    let check: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(check["ready"], json!(["/b"]));
}

// The synthetic home has no MCP server configuration. Linux adds no MCP rows.
#[test]
fn the_owner_runs_the_dispatcher_before_background_work() {
    strict(NOW);
    let h = run_home("dispatch-owner", OPERATOR);
    let out = answer(&h, &["day", "run", "--json"], "first turn");
    let plan: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(plan["start_of_day"]["operator_turn"], json!(["/sessions"]));
    let flow = plan["flow"].as_str().unwrap();
    assert!(flow.contains("owner") && flow.contains("before"));
}

#[test]
fn failed_signin_keeps_the_browser_dispatcher_blocked() {
    strict(NOW);
    let h = run_home("dispatch-signin", FAILED);
    let out = answer(&h, &["day", "start"], "failed sign-in");
    assert!(out.contains("operator-turn browser steps stay blocked until sign-in succeeds"));
    assert!(!out.contains("/dispatch run after every other step"));
    after(&h, &[&["day", "start", "--json"]]);
    let out = answer(&h, &["day", "run", "--json"], "blocked dispatcher");
    let plan: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(
        plan["start_of_day"]["operator_turn_blocked"],
        json!(["/dispatch"])
    );
}

fn declared(raw: Value) -> Vec<Value> {
    steps::validate(&raw, "settings").unwrap()
}

fn build(raw: Value) -> Vec<Value> {
    stages::build(&declared(raw), &Default::default())
        .unwrap()
        .0
}

fn row(step: &str, status: &str) -> Value {
    json!({"step": step, "status": status})
}

#[test]
fn only_a_steps_own_dependencies_hold_it_back() {
    let plan = build(json!([
        {"step":"/tools", "scope":"tools"},
        {"step":"/service", "scope":"service"},
        {"step":"/status", "scope":"status", "after":"/tools"},
        {"step":"/prs", "scope":"prs", "after":["/tools","/service"]}
    ]));
    assert_eq!(plan[2]["ready_when"]["after"], json!(["/tools"]));
    assert_eq!(
        stages::ready(&plan, &[row("/tools", "done"), row("/service", "running")]),
        ["/status"]
    );
    let pair = build(json!([
        {"step":"/tools", "scope":"tools"},
        {"step":"/status", "scope":"status", "after":"/tools"}
    ]));
    assert_eq!(
        stages::ready(&pair, &[row("/tools", "blocked")]),
        ["/status"]
    );
    assert!(stages::ready(&pair, &[row("/tools", "failed")]).is_empty());
}

#[test]
fn running_and_new_work_reserve_scopes_and_resources() {
    let plan = build(json!([
        {"step":"/a", "scope":"repo"},
        {"step":"/b", "scope":"repo/web"},
        {"step":"/c", "uses":"browser:sso"},
        {"step":"/d", "uses":"browser:sso"}
    ]));
    assert_eq!(stages::ready(&plan, &[row("/a", "running")]), ["/c"]);
    let serial = build(json!(["/careerbrew", "/standup", {"step":"/other","scope":"other"}]));
    assert_eq!(
        stages::ready(&serial, &[row("/careerbrew", "done")]),
        ["/standup"]
    );
    let reversed = build(json!([{"step":"/report","after":"/refresh"}, "/refresh"]));
    assert_eq!(
        (reversed[0]["step"].as_str(), reversed[0]["stage"].as_i64()),
        (Some("/report"), Some(2))
    );
    assert_eq!(
        (reversed[1]["step"].as_str(), reversed[1]["stage"].as_i64()),
        (Some("/refresh"), Some(1))
    );
}

#[test]
fn a_loop_shares_a_stage_only_with_independent_work() {
    let plan = build(json!(["/careerbrew", {"step":"/slow","scope":"slow"},
        {"step":"/feed","longRunning":true,"scope":"feed"}]));
    assert_eq!(
        stages::ready(&plan, &[row("/careerbrew", "done")]),
        ["/slow", "/feed"]
    );
    assert_eq!(plan[1]["stage"], 2);
    assert_eq!(plan[2]["stage"], 2);
    let shared = build(json!([
        {"step":"/feed","longRunning":true,"uses":"browser:sso"},
        {"step":"/check","uses":"browser:sso"}
    ]));
    assert_eq!(shared[0]["ready_when"]["after"], json!(["/check"]));
    assert!(shared[0]["why"].as_str().unwrap().contains("resource"));
    assert_eq!(stages::ready(&shared, &[]), ["/check"]);
    assert_eq!(stages::ready(&shared, &[row("/check", "done")]), ["/feed"]);
}

#[test]
fn an_operator_step_is_short_and_cannot_wait_on_background_work() {
    let quick = steps::entry(
        &json!({"step":"/sessions","operatorTurn":true,"scope":"sessions"}),
        "settings",
    )
    .unwrap();
    assert_eq!(quick["operator_turn"], true);
    assert_eq!(quick["timeout"], 3);
    let custom = steps::entry(
        &json!({"step":"/sessions","operator_turn":true,"timeout":5}),
        "settings",
    )
    .unwrap();
    assert_eq!(custom["timeout"], 5);
    for raw in [
        json!({"step":"/sessions","operatorTurn":"yes"}),
        json!({"step":"/sessions","operatorTurn":true,"longRunning":true}),
    ] {
        let error = steps::entry(&raw, "settings").unwrap_err();
        assert!(error.message.contains("operator"), "{error:?}");
    }
    let bad = declared(json!([
        {"step":"/check","scope":"check"},
        {"step":"/sessions","operatorTurn":true,"scope":"sessions","after":"/check"}
    ]));
    let error = stages::build(&bad, &Default::default()).unwrap_err();
    assert!(error.message.contains("operatorTurn"), "{error:?}");
}

#[test]
fn the_first_turn_only_waits_for_signin_on_browser_steps() {
    let done = [row("/careerbrew", "done")];
    let plan = build(json!(["/careerbrew", {"step":"/slow","scope":"slow"},
        {"step":"/dispatch","operatorTurn":true,"scope":"sessions"}]));
    assert_eq!(plan[2]["stage"], 2);
    assert_eq!(plan[1]["stage"], 3);
    assert_eq!(stages::ready(&plan, &done), ["/dispatch"]);
    let browser = declared(json!(["/careerbrew",
        {"step":"/sessions","operatorTurn":true,"uses":"browser:sso"},
        {"step":"/notes","scope":"notes"}]));
    let (failed, _) = stages::build(&browser, &["/sessions".to_owned()].into()).unwrap();
    assert_eq!(failed[1]["ready_when"]["signin_required"], true);
    assert_eq!(stages::ready(&failed, &done), ["/notes"]);
}

// Intentional difference from the recorded Python planner (#255): a step that runs alone and is
// declared before an operator-turn dispatcher comes first.
#[test]
fn a_start_gate_runs_before_the_dispatchers_declared_after_it() {
    let plan = build(json!([
        "/careerbrew",
        {"step":"/tools", "scope":"tools"},
        "/work-start",
        {"step":"/sessions", "operatorTurn":true, "scope":"sessions"},
        {"step":"/oncall", "operatorTurn":true, "scope":"oncall"},
        {"step":"/prs", "scope":"prs"}
    ]));
    let done = |steps: &[&str]| steps.iter().map(|s| row(s, "done")).collect::<Vec<_>>();
    assert_eq!(stages::ready(&plan, &done(&["/careerbrew"])), ["/tools"]);
    assert_eq!(
        stages::ready(&plan, &done(&["/careerbrew", "/tools"])),
        ["/work-start"]
    );
    assert_eq!(
        stages::ready(&plan, &done(&["/careerbrew", "/tools", "/work-start"])),
        ["/sessions", "/oncall"]
    );
    assert!(plan[5]["ready_when"]["after"]
        .as_array()
        .unwrap()
        .contains(&json!("/sessions")));
}

#[test]
fn a_step_that_runs_alone_after_a_dispatcher_still_waits_for_it() {
    let plan = build(json!([
        {"step":"/sessions", "operatorTurn":true, "scope":"sessions"},
        "/late-alone"
    ]));
    assert_eq!(plan[0]["ready_when"]["after"], json!([]));
    assert_eq!(plan[1]["ready_when"]["after"], json!(["/sessions"]));
}

#[test]
fn a_gate_between_two_ordered_dispatchers_makes_no_loop() {
    let plan = build(json!([
        {"step":"/a", "operatorTurn":true, "scope":"a", "after":"/b"},
        "/gate",
        {"step":"/b", "operatorTurn":true, "scope":"b"}
    ]));
    assert_eq!(plan[0]["ready_when"]["after"], json!(["/b"]));
    assert_eq!(plan[1]["ready_when"]["after"], json!(["/a", "/b"]));
    assert_eq!(plan[2]["ready_when"]["after"], json!([]));
}

/// #3082 intentional difference: a step that spells the field both ways no
/// longer stops the day. The spelling written later wins, as in Python.
#[test]
fn the_later_operator_spelling_wins() {
    strict(NOW);
    for (fields, dispatchers) in [
        ("operator_turn: true\n  operatorTurn: false", json!([])),
        (
            "operator_turn: false\n  operatorTurn: true",
            json!(["/sessions"]),
        ),
    ] {
        let settings = format!("work_steps:\n- step: /sessions\n  {fields}\n");
        let files = [PLAIN, ("settings.yaml", &*settings.leak())];
        let h = run_home("dispatch-alias", Box::leak(Box::new(files)));
        let result = observe(&h, &["day", "run", "--json"], &Side::Native);
        assert_eq!(result.code, Some(0), "{fields}: {}", result.stdout);
        let plan: Value = serde_json::from_str(&result.stdout).unwrap();
        assert_eq!(
            plan["start_of_day"]["operator_turn"], dispatchers,
            "{fields}"
        );
    }
}
