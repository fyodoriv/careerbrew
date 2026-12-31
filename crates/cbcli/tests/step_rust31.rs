//! The `rust-31` native handler (`work tokens`, US-137). The command lives only
//! in Rust, so these cases check the native output, not a Python twin. The
//! counts themselves are tested in `careerbrew-day` and the US-137 story.
//! Route key: "work.tokens".
mod common;
use common::{observe, prepare_setup, strict, Home, Setup, Side};

fn home() -> Home {
    strict("2026-11-20T09:00:00");
    prepare_setup(&Setup {
        id: "tokens-empty",
        cli: &[],
        files: &[],
    })
}

#[test]
fn a_home_with_no_work_chat_says_so() {
    let home = home();
    let text = observe(&home, &["work", "tokens"], &Side::Native);
    assert_eq!(text.code, Some(0), "{}", text.stdout);
    assert!(
        text.stdout.contains("no data: no /work chat"),
        "{}",
        text.stdout
    );
    let json = observe(&home, &["work", "tokens", "--json"], &Side::Native);
    assert_eq!(json.code, Some(0), "{}", json.stdout);
    let report: serde_json::Value = serde_json::from_str(&json.stdout).unwrap();
    assert_eq!(report["days"], serde_json::json!([]));
    assert!(report["median_new_tokens"].is_null());
}

#[test]
fn a_window_over_ninety_days_is_refused() {
    let got = observe(&home(), &["work", "tokens", "--days", "91"], &Side::Native);
    assert_eq!(got.code, Some(2), "{}", got.stdout);
}

#[test]
fn board_messages_are_not_chat_usage_samples() {
    let home = home();
    std::fs::write(home.home.join("note"), "sample question").unwrap();
    let posted = common::native_command(
        &home,
        &[
            "board",
            "add",
            "--task",
            "issue:sample/one#42",
            "--kind",
            "question",
            "--file",
            "note",
        ],
    )
    .current_dir(&home.home)
    .env("CLAUDE_CODE_SESSION_ID", "alpha")
    .output()
    .unwrap();
    assert!(posted.status.success(), "{posted:?}");
    let result = observe(&home, &["work", "tokens", "--json"], &Side::Native);
    assert_eq!(result.code, Some(0));
    let report: serde_json::Value = serde_json::from_str(&result.stdout).unwrap();
    assert_eq!(report["days"], serde_json::json!([]));
}
