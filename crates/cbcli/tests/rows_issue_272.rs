//! Background agent events of `tests/unit/test_issue_272.py` (#272, #2075).
//! Synthetic data only.

use careerbrew_sessions::agents;
use careerbrew_vault::{atomic::StoreError, store::Store};
use careerbrew_web::http::Request;
use careerbrew_web::server::{Outcome, State};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const BIN: &str = env!("CARGO_BIN_EXE_careerbrew-native");
const TOKEN: &str = "synthetic-token-synthetic-token";
const PR: &str = "https://github.example.com/org/shop/pull/7";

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

fn command(home: &Path, clock: &str) -> Command {
    let mut command = Command::new(BIN);
    command
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", home)
        .env(
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(home.join("data")),
        )
        .env("CAREERBREW_KEY_FILE", home.join("synthetic.key"))
        .env("CAREERBREW_EVENTS", "off")
        .env("CAREERBREW_NOW", format!("{clock}+00:00"))
        .env("DO_NOT_TRACK", "1")
        .env("TZ", "UTC");
    command
}

fn said(mut command: Command, args: &[&str]) -> (Option<i32>, String) {
    let out = command.args(args).output().unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (out.status.code(), text)
}

fn ok(home: &Path, clock: &str, args: &[&str]) -> String {
    let (code, text) = said(command(home, clock), args);
    assert_eq!(code, Some(0), "{args:?}: {text}");
    text
}

fn event(home: &Path, clock: &str, rest: &[&str]) -> String {
    let args = [&["work", "agent", "event"][..], rest].concat();
    ok(home, clock, &args)
}

fn stored(home: &Path) -> Vec<Value> {
    fs::read_to_string(home.join("data/work/agents/events.jsonl"))
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

/// `GET /api/agents`: the cache header and the body.
fn get(state: &State) -> (String, Value) {
    let request = Request {
        method: "GET".into(),
        target: "/api/agents".into(),
        headers: vec![
            ("Host".into(), "127.0.0.1:8765".into()),
            ("X-Careerbrew-Token".into(), TOKEN.into()),
        ],
        http09: false,
    };
    let Outcome::Answer(answer) = state.handle(&request, b"") else {
        panic!("/api/agents was forwarded");
    };
    assert_eq!(answer.status, 200);
    let cache = answer.header("X-Careerbrew-Cache").unwrap().to_owned();
    (cache, serde_json::from_slice(&answer.body).unwrap())
}

/// One test: the web server reads process variables.
#[test]
fn the_web_view_groups_runs_and_is_cached_for_a_minute() {
    let temp = home();
    let path = temp.path();
    event(
        path,
        "2026-10-21T14:00:00",
        &[
            "review-bot",
            "Reviewing PR 7",
            "--project",
            "billing",
            "--url",
            PR,
        ],
    );
    event(
        path,
        "2026-10-21T14:05:00",
        &["fix-bot", "Fixing the flaky test", "--project", "ledger"],
    );
    event(
        path,
        "2026-10-21T14:10:00",
        &[
            "review-bot",
            "Left 3 comments on PR 7",
            "--status",
            "done",
            "--project",
            "billing",
            "--url",
            PR,
        ],
    );
    event(
        path,
        "2026-10-21T14:10:00",
        &["standup-bot", "Refreshed the standup rows"],
    );
    let now = |value: &str| std::env::set_var("CAREERBREW_NOW", format!("{value}+00:00"));
    for (key, value) in [
        ("HOME", path.to_path_buf()),
        (
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(path.join("data")),
        ),
        ("CAREERBREW_KEY_FILE", path.join("synthetic.key")),
        ("CAREERBREW_EVENTS", PathBuf::from("off")),
        ("DO_NOT_TRACK", PathBuf::from("1")),
        ("TZ", PathBuf::from("UTC")),
    ] {
        std::env::set_var(key, value);
    }
    now("2026-10-21T14:10:00");
    let context = careerbrew_vault::transfer::Context::from_env().unwrap();
    let state = State::new(context, 8765, Some(TOKEN.to_owned()), path.join("dist"));

    let (cache, view) = get(&state);
    assert_eq!(cache, "miss");
    assert_eq!(
        view["counts"],
        json!({"running": 2, "quiet": 0, "done": 1, "failed": 0})
    );
    let groups = view["groups"].as_array().unwrap();
    let names: Vec<_> = groups.iter().map(|g| g["project"].clone()).collect();
    assert_eq!(names, ["", "ledger", "billing"]);
    let billing = groups[2]["runs"].as_array().unwrap();
    assert_eq!(billing.len(), 1);
    for (field, want) in [
        ("agent", json!("review-bot")),
        ("status", json!("done")),
        ("title", json!("Left 3 comments on PR 7")),
        ("url", json!(PR)),
        ("events", json!(2)),
        ("started_at", json!("2026-10-21T14:00:00+00:00")),
        ("at", json!("2026-10-21T14:10:00+00:00")),
    ] {
        assert_eq!(billing[0][field], want, "{field}");
    }

    // The same minute is answered from memory.
    now("2026-10-21T14:10:30");
    assert_eq!(get(&state).0, "hit");
    // No write, a later minute: rebuilt, so a silent run turns quiet.
    now("2026-10-21T15:11:00");
    let (cache, view) = get(&state);
    assert_eq!(cache, "miss");
    assert_eq!(view["counts"]["quiet"], 2);
    // A write moves the cache version at once.
    event(path, "2026-10-21T15:11:00", &["fix-bot", "Back"]);
    assert_eq!(get(&state).0, "miss");
}

#[test]
fn a_running_event_after_done_runs_again() {
    let temp = home();
    let path = temp.path();
    event(path, "2026-10-21T14:00:00", &["fix-bot", "Started"]);
    event(
        path,
        "2026-10-21T14:01:00",
        &["fix-bot", "Done", "--status", "done"],
    );
    event(path, "2026-10-21T14:02:00", &["fix-bot", "Started again"]);
    let text = ok(
        path,
        "2026-10-21T14:02:00",
        &["work", "agent", "show", "--json"],
    );
    let run = serde_json::from_str::<Value>(&text).unwrap()["runs"][0].clone();
    assert_eq!(run["status"], "running");
    assert_eq!(run["events"], 1);
    assert_eq!(run["started_at"], run["at"]);
}

#[test]
fn a_bad_name_status_title_link_or_project_is_refused_and_writes_nothing() {
    let temp = home();
    let path = temp.path();
    let long_title = "x".repeat(201);
    let long_project = "p".repeat(81);
    for (rest, fix) in [
        (vec!["", "x"], "bad agent name ''"),
        (vec!["a b", "x"], "bad agent name 'a b'"),
        (vec!["bot", "x", "--run", "r r"], "bad run name 'r r'"),
        (vec!["bot", "x", "--status", "paused"], "invalid choice"),
        (vec!["bot", "  "], "title is empty"),
        (vec!["bot", &long_title], "limit is 200"),
        (
            vec!["bot", "x", "--url", "javascript:alert(1)"],
            "full http(s) URL",
        ),
        (vec!["bot", "x", "--url", "/local/path"], "full http(s) URL"),
        (vec!["bot", "x", "--project", &long_project], "limit is 80"),
        (vec!["bot", "x", "--url", "ftp://x"], "breaks US-91"),
    ] {
        let args = [&["work", "agent", "event"][..], &rest].concat();
        let (code, text) = said(command(path, "2026-10-21T14:00:00"), &args);
        assert_eq!(code, Some(2), "{args:?}: {text}");
        assert!(text.contains(fix), "{args:?}: {text}");
        assert!(!path.join("data/work/agents/events.jsonl").exists());
    }
    // The argument reader stops a bad status first; the record rule names it too.
    let at = careerbrew_vault::clock::aware_at("2026-10-21T14:00:00+00:00").unwrap();
    let data = path.join("data");
    let refusal = agents::record_at(&data, "bot", "x", "paused", "", "", "", at).unwrap_err();
    assert!(refusal.message.contains("bad status"), "{refusal:?}");
    assert!(!data.join("work/agents/events.jsonl").exists());
}

#[test]
fn a_multi_line_title_is_stored_as_one_line() {
    let temp = home();
    event(
        temp.path(),
        "2026-10-21T14:00:00",
        &["bot", "line one\nline two"],
    );
    assert_eq!(stored(temp.path())[0]["title"], "line one line two");
}

#[test]
fn rows_past_the_keep_days_are_hidden_and_then_dropped() {
    let temp = home();
    let path = temp.path();
    event(path, "2026-10-21T14:00:00", &["old-bot", "long ago"]);
    let text = ok(
        path,
        "2026-10-29T14:00:00",
        &["work", "agent", "show", "--json"],
    );
    let view: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(view["runs"], json!([]));
    event(path, "2026-10-29T14:00:00", &["new-bot", "now"]);
    let agents: Vec<_> = stored(path).iter().map(|r| r["agent"].clone()).collect();
    assert_eq!(agents, ["new-bot"]);
}

#[test]
fn events_are_sealed_and_the_event_log_gets_no_text() {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let data = base.join("data");
    fs::create_dir_all(&data).unwrap();
    let key = base.join("key/backup.key");
    careerbrew_vault::synthetic::key_for_data(&data, &key, true).unwrap();
    let mut command = command(&base, "2026-10-21T14:00:00");
    command
        .env("CAREERBREW_KEY_FILE", &key)
        .env("CAREERBREW_EVENTS", "on");
    let (code, text) = said(
        command,
        &[
            "work",
            "agent",
            "event",
            "bot",
            "CANARYAGENTTITLE step",
            "--url",
            "https://example.com/CANARYAGENTURL",
            "--project",
            "CANARYPROJECT",
        ],
    );
    assert_eq!(code, Some(0), "{text}");
    let file = data.join("work/agents/events.jsonl");
    let raw = fs::read(&file).unwrap();
    let raw = String::from_utf8_lossy(&raw);
    assert!(
        !raw.contains("CANARYAGENT") && !raw.contains("CANARYPROJECT"),
        "{raw}"
    );
    let secret = fs::read_to_string(&key).unwrap();
    let keys = move |_: bool| Ok::<_, StoreError>(secret.trim().to_owned());
    let plain = Store::new(&data, true, &keys)
        .read_text(&file, None, false)
        .unwrap()
        .unwrap();
    assert!(plain.contains("CANARYAGENTTITLE"), "{plain}");
    let log = fs::read_to_string(data.join("logs/events.jsonl")).unwrap();
    assert!(
        log.contains("work.agent.event") && !log.contains("CANARY"),
        "{log}"
    );
}

#[test]
fn the_cli_shows_counts_and_names_but_no_titles_or_links() {
    let temp = home();
    let path = temp.path();
    let show = |args: &[&str]| ok(path, "2026-10-21T14:00:00", args);
    let empty = show(&["work", "agent", "show"]);
    assert!(empty.contains("no agent activity yet"), "{empty}");
    let stored = event(
        path,
        "2026-10-21T14:00:00",
        &[
            "review-bot",
            "CANARYAGENT Reviewing PR 7",
            "--project",
            "billing",
            "--url",
            PR,
        ],
    );
    assert!(
        stored.contains("event stored: review-bot running"),
        "{stored}"
    );
    let out = show(&["work", "agent", "show"]);
    assert!(
        out.contains("1 run(s): 1 running, 0 quiet, 0 done, 0 failed"),
        "{out}"
    );
    assert!(out.contains("billing"), "{out}");
    assert!(
        !out.contains("CANARYAGENT") && !out.contains("github.example.com"),
        "{out}"
    );
    let text = show(&["work", "agent", "show", "--json"]);
    let view: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(view["counts"]["running"], 1);
    assert!(view["runs"][0].get("title").is_none(), "{text}");
}
