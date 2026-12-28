//! The session contract and attention states of
//! `tests/unit/test_session_parity.py` (#2075). Synthetic data only.

mod common;

use serde_json::{json, Value};
use std::fs;
use std::path::Path;
use std::process::Command;

const NOW: &str = "2026-11-19T10:00:00+00:00";

/// A synthetic plain home.
fn home() -> tempfile::TempDir {
    let temp = tempfile::tempdir().unwrap();
    fs::create_dir_all(temp.path().join("data")).unwrap();
    fs::write(temp.path().join("data/.plaintext"), "").unwrap();
    fs::write(
        temp.path().join("data/settings.yaml"),
        "timezone: Etc/UTC\n",
    )
    .unwrap();
    temp
}

/// Standard output of a command that must succeed.
fn at(home: &Path, now: &str, args: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
        .args(args)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", home)
        .env(
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(home.join("data")),
        )
        .env("CAREERBREW_KEY_FILE", home.join("synthetic.key"))
        .env("CAREERBREW_EVENTS", "off")
        .env("CAREERBREW_LLM", "off")
        .env("CAREERBREW_NOW", now)
        .env("DO_NOT_TRACK", "1")
        .env("TZ", "UTC")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{args:?}: {out:?}");
    String::from_utf8(out.stdout).unwrap()
}

fn ok(home: &Path, args: &[&str]) -> String {
    at(home, NOW, args)
}

/// The text and value of `day run --json` and `indie run --json`.
fn plans() -> [(String, Value); 2] {
    let temp = home();
    ["day", "indie"].map(|mode| {
        let text = ok(temp.path(), &[mode, "run", "--json"]);
        let value = serde_json::from_str(&text).unwrap();
        (text, value)
    })
}

#[test]
fn both_plans_carry_the_shared_rules_and_a_measurable_goal() {
    let [(_, work), (_, indie)] = plans();
    let sessions = work["sessions"].as_str().unwrap();
    // The work contract is the recorded Python text: the shared rules, then
    // the part the sessions crate holds too.
    let records: Value =
        serde_json::from_str(include_str!("common/oracle/step_rust29o.json")).unwrap();
    let case = &records["cases"]["day_run_labels_every_checkout_natively#0"];
    let recorded: Value = serde_json::from_str(case["python"]["stdout"].as_str().unwrap()).unwrap();
    assert_eq!(
        common::before_session_contract(sessions),
        recorded["sessions"].as_str().unwrap()
    );
    // The default work scope sentence (#35) follows the sessions text.
    let shared = sessions
        .split_once(" Work scope (`work_scope: own`)")
        .and_then(|(head, _)| head.strip_suffix(careerbrew_sessions::sessions::CONTRACT))
        .expect("the work contract keeps matching its Rust copy");
    assert!(shared.starts_with("/goal "), "{shared}");
    let bet = indie["contract"].as_str().unwrap();
    assert_eq!(
        bet,
        format!("{shared}You are the session for one bet. Work only in its repo and deliver its next action. An outcome is a merged feat, fix or perf change; a plan is not an outcome.")
    );
    for contract in [sessions, bet] {
        let goal = contract.lines().next().unwrap();
        assert!(goal.starts_with("/goal "), "{goal}");
        for part in ["<item>", "<end state>", "<check>"] {
            assert!(goal.contains(part), "{part}: {goal}");
        }
        assert!(contract.contains("Tried:") && contract.contains("Blocked because:"));
    }
}

#[test]
fn both_plans_show_one_attention_legend_and_no_name_colors() {
    let [(text, work), (_, indie)] = plans();
    assert_eq!(work["attention"], indie["attention"]);
    assert!(work.get("session_colors").is_none() && indie.get("session_colors").is_none());
    let legend = work["attention"].as_object().unwrap();
    assert_eq!(legend.len(), 4);
    let shown = &text[text.find("\"attention\": {").unwrap()..];
    let order = ["now", "soon", "working", "done"].map(|state| {
        assert!(!legend[state]["means"].as_str().unwrap().is_empty());
        shown.find(&format!("\"{state}\": {{")).unwrap()
    });
    assert!(order.windows(2).all(|pair| pair[0] < pair[1]), "{shown}");
    for (state, emoji) in [
        ("now", "\u{1f534}"),
        ("soon", "\u{1f7e1}"),
        ("working", "\u{1f7e2}"),
        ("done", "\u{26aa}"),
    ] {
        assert_eq!(legend[state]["emoji"], emoji, "{state}");
    }
}

/// A home with the project `alpha` and its open session `sess-a`.
fn session() -> tempfile::TempDir {
    let temp = home();
    ok(temp.path(), &["work", "project", "add", "alpha"]);
    ok(
        temp.path(),
        &["work", "session", "open", "alpha", "--id", "sess-a"],
    );
    temp
}

fn attention(home: &Path) -> String {
    let text = ok(home, &["work", "session", "list", "--json"]);
    let value: Value = serde_json::from_str(&text).unwrap();
    let row = &value["sessions"][0];
    assert_eq!(row["id"], "sess-a");
    row["attention"].as_str().unwrap().to_owned()
}

/// The stored session row.
fn row(home: &Path) -> Value {
    let text = fs::read_to_string(home.join("data/work/sessions.json")).unwrap();
    let value: Value = serde_json::from_str(&text).unwrap();
    value["sessions"][0].clone()
}

fn take(home: &Path, claim: &str) {
    ok(
        home,
        &["work", "claim", "take", claim, "--session", "sess-a"],
    );
}

fn release(home: &Path, claim: &str) {
    ok(
        home,
        &["work", "claim", "release", claim, "--session", "sess-a"],
    );
}

fn ask(home: &Path) {
    ok(
        home,
        &[
            "work",
            "session",
            "ask",
            "sess-a",
            "Merge the synthetic PR?",
            "--recheck",
            "https://example.com/decision",
        ],
    );
}

fn handoff(home: &Path, text: &str) {
    ok(home, &["work", "session", "handoff", "sess-a", text]);
}

fn pr_state(home: &Path, state: &str) {
    ok(home, &["work", "session", "pr-state", "sess-a", state]);
}

fn event(home: &Path, now: &str, status: &str) {
    at(
        home,
        now,
        &[
            "work",
            "agent",
            "event",
            "synthetic-agent",
            "synthetic step",
            "--status",
            status,
            "--session",
            "sess-a",
        ],
    );
}

#[test]
fn a_session_goes_soon_working_now_then_done() {
    let temp = session();
    let home = temp.path();
    assert_eq!(attention(home), "soon");
    take(home, "pr:example/app#1");
    assert_eq!(attention(home), "working");
    ask(home);
    assert_eq!(attention(home), "now");
    let day = fs::read_to_string(home.join("data/day/work-2026-11-19.json")).unwrap();
    let day: Value = serde_json::from_str(&day).unwrap();
    let id = day["questions"][0]["id"].as_str().unwrap();
    ok(home, &["day", "question", "close", id]);
    assert_eq!(attention(home), "working");
    handoff(home, "merged; nothing left");
    assert_eq!(attention(home), "working");
    release(home, "pr:example/app#1");
    assert_eq!(attention(home), "done");
    // The title is this state's emoji and the project.
    assert_eq!(row(home)["project"], "alpha");
}

#[test]
fn a_pr_state_sets_the_attention_when_no_work_is_in_flight() {
    for (state, has_handoff, want) in [
        ("ready", true, "soon"),
        ("merged", true, "done"),
        ("merged", false, "soon"),
    ] {
        let temp = session();
        let home = temp.path();
        if has_handoff {
            handoff(home, "Synthetic handoff");
        }
        pr_state(home, state);
        assert_eq!(row(home)["pr_state"], state);
        assert_eq!(row(home)["project"], "alpha");
        assert_eq!(attention(home), want, "{state} {has_handoff}");
    }
}

#[test]
fn pr_review_respects_active_work_and_can_be_cleared() {
    let temp = session();
    let home = temp.path();
    handoff(home, "Synthetic handoff");
    pr_state(home, "ready");
    take(home, "pr:example/app#2");
    assert_eq!(attention(home), "working");
    ask(home);
    assert_eq!(attention(home), "now");
    pr_state(home, "none");
    assert!(row(home).get("pr_state").is_none(), "{}", row(home));
}

#[test]
fn a_running_agent_event_is_working() {
    let temp = session();
    event(temp.path(), NOW, "running");
    assert_eq!(attention(temp.path()), "working");
}

#[test]
fn a_handoff_with_newer_work_in_flight_is_still_working() {
    let temp = session();
    let home = temp.path();
    handoff(home, "PR 1 merged");
    assert_eq!(attention(home), "done");
    take(home, "pr:example/app#2");
    assert_eq!(attention(home), "working");
    release(home, "pr:example/app#2");
    assert_eq!(attention(home), "done");
    let later = "2026-11-19T11:00:00+00:00";
    event(home, later, "done");
    let text = at(home, later, &["work", "session", "list", "--json"]);
    let value: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(value["sessions"][0]["attention"], "working", "{text}");
}

#[test]
fn the_public_row_keeps_the_attention_and_no_name() {
    let temp = session();
    let out = ok(temp.path(), &["work", "session", "list", "--json"]);
    assert!(out.contains("\"attention\": \"soon\""), "{out}");
    assert!(!out.contains("alpha"), "{out}");
}

#[test]
fn the_session_pr_catalog_only_adds_pr_state() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../xtask/tests/fixtures/capture");
    let read = |name: &str| -> Vec<Value> {
        serde_json::from_str(&fs::read_to_string(fixtures.join(name)).unwrap()).unwrap()
    };
    let previous = read("actions-reference-signed-releases-v19.json");
    let current = read("actions-reference-session-pr-v20.json");
    let added = |row: &&Value| row["name"] == json!("work.session.pr-state");
    assert_eq!(current.iter().filter(added).count(), 1);
    let rest: Vec<_> = current.iter().filter(|r| !added(r)).cloned().collect();
    assert_eq!(rest, previous);
}
