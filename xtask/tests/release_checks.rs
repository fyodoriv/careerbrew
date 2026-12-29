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

const ON_NEED: &str = include_str!("../../.github/workflows/release-on-need.yml");
const PROGRAM: &str = include_str!("../../.github/workflows/release-program.yml");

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

/// The answer of `release-checks` with green required checks and one more check run.
fn with_extra(name: &str, status: &str, conclusion: Option<&str>) -> Value {
    let runs = json!([
        {"id":1,"name":"local-gate","status":"completed","conclusion":"success"},
        {"id":2,"name":"public-readiness","status":"completed","conclusion":"success"},
        {"id":3,"name":name,"status":status,"conclusion":conclusion},
    ]);
    run(
        &mut Command::new(env!("CARGO_BIN_EXE_release-checks")),
        &json!({"op":"checks","runs":runs}),
    )
}

#[test]
fn the_release_jobs_never_hold_their_own_gate() {
    // The job names of the two release workflows, as GitHub reports them on the commit (#3311).
    for (workflow, job, shown) in [
        (ON_NEED, "release-on-need", "release-on-need"),
        (
            PROGRAM,
            "ready program (${{ matrix.target }})",
            "ready program (aarch64-apple-darwin)",
        ),
        (PROGRAM, "add the ready programs", "add the ready programs"),
    ] {
        assert!(workflow.contains(&format!("    name: {job}\n")), "{job}");
        for (status, conclusion) in [
            ("in_progress", None),
            ("queued", None),
            ("waiting", None),
            ("completed", Some("failure")),
            ("completed", Some("cancelled")),
        ] {
            let answer = with_extra(shown, status, conclusion);
            assert_eq!(answer[0], "pass", "{shown} {status}: {answer}");
        }
    }
    for name in ["another check", "release-on-need / part"] {
        assert_eq!(with_extra(name, "in_progress", None)[0], "pending");
        assert_eq!(with_extra(name, "completed", Some("failure"))[0], "blocked");
    }
}

#[test]
fn a_rehearsal_never_replaces_a_waiting_build() {
    assert!(PROGRAM.contains(
        "group: release-program-${{ github.ref }}${{ inputs.tag == '' && '-rehearsal' || '' }}"
    ));
}

#[test]
fn a_long_history_gets_short_notes() {
    let plan = |commits: Vec<Value>| {
        let answer = run(
            &mut Command::new(env!("CARGO_BIN_EXE_release-checks")),
            &json!({"op":"plan","repo":"example/project","file":"0.1.0","tags":[],"commits":commits}),
        );
        answer["notes"].as_str().unwrap().to_owned()
    };
    let many: Vec<_> = (0..201)
        .map(|n| json!({"subject": format!("fix: repair number {n}")}))
        .collect();
    assert_eq!(
        plan(many),
        "## careerbrew 0.1.0\n\nThis release holds 201 changes, too many to list here.\n\n- Fixes: 201\n\n**Full changelog**: https://github.com/example/project/commits/v0.1.0\n"
    );
    // Few commits with very long subjects would pass GitHub's limit of 125,000 characters too.
    let long = vec![json!({"subject": format!("fix: {}", "x".repeat(130_000))})];
    assert!(plan(long).len() < 1_000);
    let full: Vec<_> = (0..200)
        .map(|n| json!({"subject": format!("fix: repair number {n}")}))
        .collect();
    assert!(plan(full).contains("- fix: repair number 199\n"));
}
