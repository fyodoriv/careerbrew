//! Compare release decisions without invoking git, gh or the network.
use serde_json::{json, Value};
use std::{
    io::Write,
    process::{Command, Stdio},
};

fn run(cmd: &mut Command, input: &Value) -> Value {
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.to_string().as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    serde_json::from_slice(&out.stdout).unwrap()
}

fn compare(name: &str, cases: Vec<Value>) {
    // Expected decisions and exact notes from the Python driver at 00a3c0297.
    let recorded: Value =
        serde_json::from_str(include_str!("fixtures/release-policy.json")).unwrap();
    let expected = recorded[name].as_array().unwrap();
    assert_eq!(cases.len(), expected.len(), "{name}");
    for (case, want) in cases.iter().zip(expected) {
        let actual = run(
            &mut Command::new(env!("CARGO_BIN_EXE_release-checks")),
            case,
        );
        assert_eq!(&actual, want, "{case}");
        assert!(!actual.to_string().contains("BODY_ONLY"));
    }
}

#[test]
fn workflow_trigger_and_tip() {
    let mut cases = vec![];
    for (event, branch, conclusion, tip, ci) in [
        ("push", "main", "success", "aaaa1111", Some("success")),
        ("push", "main", "success", "bbbb2222", Some("success")),
        ("push", "other", "success", "aaaa1111", Some("success")),
        (
            "pull_request",
            "main",
            "success",
            "aaaa1111",
            Some("success"),
        ),
        ("push", "main", "failure", "aaaa1111", Some("success")),
        ("push", "main", "success", "aaaa1111", None),
        ("push", "main", "success", "aaaa1111", Some("cancelled")),
    ] {
        cases.push(json!({"op":"workflow","event":"workflow_run","payload":{"workflow_run":{"event":event,"head_branch":branch,"conclusion":conclusion}},"candidate":"aaaa1111","main":tip,"ci":ci}));
    }
    cases.push(json!({"op":"workflow","event":"workflow_dispatch","payload":{},"candidate":"abcd","main":"abcd","ci":"success"}));
    for (candidate, ci) in [
        ("old", Some("success")),
        ("abcd", None),
        ("abcd", Some("failure")),
    ] {
        cases.push(json!({"op":"workflow","event":"workflow_dispatch","payload":{},"candidate":candidate,"main":"abcd","ci":ci}));
    }
    compare("workflow", cases);
}

#[test]
fn latest_run_wins_and_extra_failures_block() {
    let good = json!({"id":1,"name":"local-gate","status":"completed","conclusion":"success"});
    let ready =
        json!({"id":2,"name":"public-readiness","status":"completed","conclusion":"success"});
    let mut cases = vec![
        json!({"op":"checks","runs":[]}),
        json!({"op":"checks","runs":[good,ready]}),
        json!({"op":"checks","runs":[good],"required":["local-gate"]}),
    ];
    for name in ["local-gate", "optional"] {
        for conclusion in [
            "failure",
            "cancelled",
            "timed_out",
            "action_required",
            "stale",
            "startup_failure",
            "skipped",
            "neutral",
            "success",
        ] {
            for id in [0, 3] {
                cases.push(json!({"op":"checks","runs":[{"id":id,"name":name,"status":"completed","conclusion":conclusion},ready,good]}));
            }
        }
        cases.push(json!({"op":"checks","runs":[good,ready,{"id":3,"name":name,"status":"queued","conclusion":null}]}));
    }
    for name in ["public-readiness", "extra-check"] {
        for status in ["queued", "in_progress"] {
            cases.push(json!({"op":"checks","runs":[good,ready,{"id":6,"name":name,"status":status,"conclusion":null}]}));
        }
    }
    let failed =
        json!({"id":10,"name":"public-readiness","status":"completed","conclusion":"failure"});
    cases.push(json!({"op":"checks","runs":[good]}));
    cases.push(json!({"op":"checks","runs":[good,ready,failed]}));
    cases.push(json!({"op":"checks","runs":[good,ready,failed,{"id":11,"name":"public-readiness","status":"completed","conclusion":"success"}]}));
    compare("checks", cases);
}

#[test]
fn semantic_versions_and_subject_only_notes() {
    let mut cases = vec![];
    for (tags, file) in [
        (vec![], None),
        (
            vec!["v0.9.1", "v0.10.0", "v4.3.0-beta", "v02.0.0", "2.3.0"],
            Some("0.9.0"),
        ),
        (vec!["v1.2.3"], Some("1.2.3")),
        (vec!["v1.0.0"], Some("2.0.0")),
    ] {
        for commits in [
            json!([{"subject":"docs: change"},{"subject":"feat:no space"}]),
            json!([{"subject":"perf(core): faster"}]),
            json!([{"subject":"fix: repair"}]),
            json!([{"subject":"feat: <thing> & \t more\u{0001}"},{"subject":"docs: cleanup"},{"subject":"FIX(cli): adjust"}]),
            json!([{"subject":"chore!: break"}]),
            json!([{"subject":"refactor: change","body":"BODY_ONLY\nBREAKING CHANGE: remove"}]),
            json!([{"subject":"fix: repair","body":"BODY_ONLY\nBREAKING-CHANGE: remove"}]),
            json!([{"subject":"BREAKING CHANGE: change"}]),
        ] {
            cases.push(json!({"op":"plan","repo":"example/project","file":file,"tags":tags,"commits":commits}));
        }
    }
    compare("plans", cases);
}
