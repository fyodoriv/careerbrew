//! The one-time telemetry question of a first `careerbrew start` (#1835):
//! parity with the Python CLI on a real terminal, for each kind of answer.
//!
//! Its own suite, so the answers record on Linux.
mod common;
#[allow(dead_code)]
#[path = "common/oracle.rs"]
mod oracle;

use common::*;
use serde_json::{json, Value};
use std::io::{Read, Write};

const NOW: &str = "2026-11-30T09:00:00";
const ARGS: &[&str] = &["start", "--no-watch", "--no-web"];

/// A home nothing has run in. The key is made up, and the send after a yes
/// goes to a closed port, so no count leaves this machine.
fn first_run() -> Home {
    let mut h = oracle::prepare_setup(&Setup {
        id: "start-question",
        cli: &[],
        files: &[(".plaintext", "")],
    });
    native_checkout(&mut h);
    with_env(&mut h, "CAREERBREW_NATIVE_PYTHON", "/nonexistent/python");
    with_env(&mut h, "DO_NOT_TRACK", "0");
    with_env(&mut h, "CAREERBREW_POSTHOG_KEY", "phc_synthetic0000");
    with_env(&mut h, "CAREERBREW_TELEMETRY_URL", "http://127.0.0.1:9");
    h
}

/// Runs `cmd` on a terminal with `typed` waiting, then returns what the
/// person saw and what the run saved about consent.
fn seen(h: &Home, mut cmd: std::process::Command, typed: &str) -> Value {
    let (mut reader, terminal) = terminal_pair();
    reader.write_all(typed.as_bytes()).unwrap();
    let mut child = cmd
        .stdin(terminal.try_clone().unwrap())
        .stdout(terminal.try_clone().unwrap())
        .stderr(terminal)
        .spawn()
        .unwrap();
    drop(cmd);
    let mut output = String::new();
    if let Err(err) = reader.read_to_string(&mut output) {
        // Linux reports EIO after the last slave handle closes.
        assert_eq!(err.raw_os_error(), Some(libc::EIO));
    }
    let code = child.wait().unwrap().code();
    let text = |name: &str| std::fs::read_to_string(h.data.join(name)).unwrap_or_default();
    let mut state: Value = serde_json::from_str(&text("telemetry.json")).unwrap_or_default();
    if let Some(fields) = state.as_object_mut() {
        // The real clock, the event log's length and a random id.
        for (name, value) in fields.iter_mut() {
            if ["telemetry_consent_time", "offset", "install_id"].contains(&name.as_str()) {
                *value = json!("<masked>");
            }
        }
    }
    let consent: Vec<String> = text("settings.yaml")
        .lines()
        .filter(|line| line.starts_with("telemetry"))
        .map(str::to_owned)
        .collect();
    let events: Vec<String> = text("logs/events.jsonl")
        .lines()
        .filter_map(|row| serde_json::from_str::<Value>(row).ok())
        .filter_map(|row| row["event"].as_str().map(str::to_owned))
        .collect();
    json!({
        "code": code,
        "screen": portable(output.replace("\r\n", "\n"), &h.aliases),
        "consent": consent,
        "state": state,
        "events": events,
    })
}

fn native(h: &Home, typed: &str) -> Value {
    restore(h);
    let mut cmd = std::process::Command::new(BIN);
    base(&mut cmd, h);
    cmd.args(ARGS);
    seen(h, cmd, typed)
}

#[test]
fn each_answer_to_the_first_run_question_is_like_python() {
    strict(NOW);
    let h = first_run();
    for (label, typed) in [
        ("no", "n\n"),
        ("yes", "y\n"),
        ("empty", "\n"),
        ("unclear then no", "maybe\nn\n"),
    ] {
        let start = oracle::start_with(&h, ARGS, |_, text| text);
        let want = oracle::answer(&format!("question/{label}"), json!([start, typed]), || {
            restore(&h);
            let mut cmd = python(&h, ARGS);
            cmd.env("CAREERBREW_NATIVE", "off");
            seen(&h, cmd, typed)
        });
        let got = native(&h, typed);
        let screen = got["screen"].as_str().unwrap();
        assert!(
            screen.contains("share anonymous usage counts?"),
            "{label}: {screen}"
        );
        assert_eq!(got, want, "{label}");
    }
}
