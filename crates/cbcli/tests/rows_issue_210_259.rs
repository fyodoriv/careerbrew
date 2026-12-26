//! Cases of `tests/unit/test_issue_210.py` and `test_issue_259.py` (#2088):
//! the handoff line of a start and the next action of a failed row.
//! Synthetic data only.

use serde_json::Value;
use std::path::Path;
use std::process::Command;

/// A synthetic plain home with these settings lines.
fn home(settings: &str) -> tempfile::TempDir {
    let temp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(temp.path().join("data")).unwrap();
    std::fs::write(temp.path().join("data/.plaintext"), "").unwrap();
    std::fs::write(
        temp.path().join("data/settings.yaml"),
        format!("timezone: Etc/UTC\n{settings}"),
    )
    .unwrap();
    temp
}

/// The exit code and the printed text of one command at `now`.
fn run(home: &Path, now: &str, args: &[&str]) -> (i32, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
        .args(args)
        .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", home)
        .env("CAREERBREW_HOME", home.join("data"))
        .env("CAREERBREW_KEY_FILE", home.join("synthetic.key"))
        .env("CAREERBREW_EVENTS", "off")
        .env("CAREERBREW_LLM", "off")
        .env("CAREERBREW_NOW", now)
        .env("DO_NOT_TRACK", "1")
        .env("TZ", "UTC")
        .output()
        .unwrap();
    let text = String::from_utf8([out.stdout, out.stderr].concat()).unwrap();
    (out.status.code().unwrap(), text)
}

fn ok(home: &Path, now: &str, args: &[&str]) -> String {
    let (code, text) = run(home, now, args);
    assert_eq!(code, 0, "{args:?}: {text}");
    text
}

#[test]
fn a_start_with_pages_off_shows_the_handoff_before_today() {
    let temp = home("run_pages: false\n");
    let home = temp.path();
    let item = "Synthetic review on PR 12";
    ok(
        home,
        "2026-10-21T17:00:00",
        &["day", "handoff", "add", "waiting", item],
    );
    let text = ok(
        home,
        "2026-10-22T09:00:00",
        &["start", "--no-watch", "--no-web", "--no-refresh"],
    );
    let at = |want: &str| {
        text.lines()
            .position(|line| line.contains(want))
            .unwrap_or_else(|| panic!("no line with {want:?}: {text}"))
    };
    assert!(
        at("handoff from 2026-10-21: 1 item(s)") < at("today: "),
        "{text}"
    );
}

#[test]
fn a_failed_row_needs_a_class_and_says_to_renew_the_token() {
    let temp = home("");
    let home = temp.path();
    let now = "2026-10-28T09:00:00";
    ok(home, now, &["init"]);
    let row = || {
        let text = ok(home, now, &["day", "run", "--json"]);
        let day: Value = serde_json::from_str(&text).unwrap_or_else(|e| panic!("{e}: {text}"));
        let rows = day["dashboard"]["rows"].as_array().unwrap();
        rows.iter()
            .find(|row| row["step"] == "/careerbrew")
            .unwrap_or_else(|| panic!("no row: {text}"))
            .clone()
    };
    let failed = ["day", "update", "/careerbrew", "--status", "failed"];
    let (code, text) = run(home, now, &failed);
    assert_eq!(code, 2, "{text}");
    assert!(text.contains("failed needs an error class"), "{text}");
    ok(
        home,
        now,
        &[&failed[..], &["--error-class", "auth"]].concat(),
    );
    let saved = row();
    assert_eq!(
        (&saved["status"], &saved["error_class"]),
        (&"failed".into(), &"auth".into()),
        "{saved}"
    );
    let next = saved["next"].as_str().unwrap();
    assert!(next.contains("renew the token /careerbrew uses"), "{saved}");
    ok(
        home,
        now,
        &["day", "update", "/careerbrew", "--status", "done"],
    );
    let cleared = row();
    assert_eq!(
        (&cleared["error_class"], &cleared["next"]),
        (&"".into(), &"".into()),
        "{cleared}"
    );
}

/// #2631: a start serves a settings file that lacks the example's keys, with
/// no Python to hand it to.
#[test]
fn a_start_on_a_partial_settings_file_needs_no_python() {
    for settings in ["", "run_pages: false\n"] {
        let temp = home(settings);
        let out = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
            .args(["start", "--no-watch", "--no-web", "--no-refresh"])
            .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", temp.path())
            .env("CAREERBREW_HOME", temp.path().join("data"))
            .env("CAREERBREW_KEY_FILE", temp.path().join("synthetic.key"))
            .env("CAREERBREW_EVENTS", "off")
            .env("CAREERBREW_LLM", "off")
            .env("CAREERBREW_NATIVE_PYTHON", "/nonexistent/python")
            .env("DO_NOT_TRACK", "1")
            .env("TZ", "UTC")
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(0), "{settings:?}: {out:?}");
    }
}
