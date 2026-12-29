//! Scheduled plugins use a silent exit status to decide whether to run.
use serde_json::{json, Value};
use std::{fs, path::Path, process::Command};

const START: &str = "2026-10-28T08:00:00-04:00";

fn save(root: &Path, at: &str, ended: bool) {
    let mut record = json!({"start":{"at":at}});
    if ended {
        record["end"] = json!({"at":"2026-10-28T12:00:00-04:00"});
    }
    fs::create_dir_all(root.join("day")).unwrap();
    fs::write(root.join("day/work-2026-10-28.json"), record.to_string()).unwrap();
}

fn check(root: &Path, now: &str, hours: Option<&str>, code: i32) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"));
    command
        .env_clear()
        .env("HOME", root.parent().unwrap())
        .env("CAREERBREW_HOME", careerbrew_vault::test_home::marked(root))
        .env("CAREERBREW_NOW", now)
        .env("TZ", "America/New_York")
        .env("CAREERBREW_ENCRYPT", "off")
        .env("CAREERBREW_EVENTS", "off")
        .env("DO_NOT_TRACK", "1")
        .args(["day", "active"]);
    if let Some(value) = hours {
        command.args(["--window-hours", value]);
    }
    let out = command.output().unwrap();
    assert_eq!(out.status.code(), Some(code), "{now} {hours:?}: {out:?}");
    let expected = if code == 2 {
        "error: --window-hours must be a positive whole number\n"
    } else {
        ""
    };
    assert_eq!(String::from_utf8(out.stdout).unwrap(), expected);
}

#[test]
fn day_active_lifecycle() {
    let home = tempfile::tempdir().unwrap();
    let root = home.path().join("records");
    fs::create_dir(&root).unwrap();
    fs::write(root.join(".plaintext"), "").unwrap();
    check(&root, START, None, 1);
    save(&root, START, false);
    check(&root, START, None, 0);
    check(&root, "2026-10-28T21:59:59-04:00", None, 0);
    check(&root, "2026-10-28T22:00:00-04:00", None, 1);
    for (hours, code) in [("2", 1), ("3", 0), ("0", 2)] {
        check(&root, "2026-10-28T10:00:00-04:00", Some(hours), code);
    }
    save(&root, START, true);
    check(&root, "2026-10-28T13:00:00-04:00", None, 1);
    save(&root, "2026-10-28T23:59:00-04:00", false);
    check(&root, "2026-10-29T00:00:00-04:00", None, 1);
    for stamp in [
        "bad",
        "2026-10-28",
        "2026-10-28T07:59:59",
        "2026-10-28T09:00:00-04:00",
        "2026-10-27T23:59:00-04:00",
    ] {
        save(&root, stamp, false);
        check(&root, START, None, 1);
    }
}

#[test]
fn catalog_adds_only_the_activity_check() {
    let old: Vec<Value> = serde_json::from_str(include_str!(
        "../../../xtask/tests/fixtures/capture/actions-reference-prep-time-v22.json"
    ))
    .unwrap();
    let mut new: Vec<Value> = serde_json::from_str(include_str!(
        "../../../xtask/tests/fixtures/capture/actions-reference-day-active-v23.json"
    ))
    .unwrap();
    assert_eq!(new.len(), old.len() + 1);
    let i = new.iter().position(|r| r["name"] == "day.active").unwrap();
    let expected = new.remove(i);
    assert_eq!(new, old);
    let live: Value = serde_json::from_str(careerbrew_cli::registry::REGISTRY).unwrap();
    let rows = live["rows"].as_array().unwrap();
    assert_eq!(
        rows.iter().find(|r| r["name"] == "day.active"),
        Some(&expected)
    );
}
