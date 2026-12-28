//! Test-only switches work only in a marked test home (#1577).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// `day log` with a pinned clock and a write trace, on a home of its own.
/// Returns the printed text and whether a trace file was written.
fn day_log(mark: bool) -> (String, bool) {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let root = base.join("data");
    std::fs::create_dir(&root).unwrap();
    if mark {
        std::fs::write(base.join(".data.careerbrew-test-owner"), "").unwrap();
    }
    let trace = base.join("trace.txt");
    let out = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
        .args(["day", "log"])
        .current_dir(repo())
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", &base)
        .env("CAREERBREW_HOME", &root)
        .env("CAREERBREW_KEY_FILE", base.join("backup.key"))
        .env("CAREERBREW_ENCRYPT", "off")
        .env("DO_NOT_TRACK", "1")
        .env("CAREERBREW_NOW", "2001-02-03T09:30:00")
        .env("CAREERBREW_RUST13_WRITE_TRACE", &trace)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    (String::from_utf8(out.stdout).unwrap(), trace.exists())
}

#[test]
fn a_marked_home_obeys_the_pinned_clock_and_the_write_trace() {
    let (stdout, traced) = day_log(true);
    assert!(stdout.starts_with("log for 2001-02-03:"), "{stdout}");
    assert!(traced);
}

#[test]
fn an_unmarked_home_ignores_the_pinned_clock_and_the_write_trace() {
    let (stdout, traced) = day_log(false);
    assert!(stdout.starts_with("log for "), "{stdout}");
    assert!(!stdout.contains("2001-02-03"), "{stdout}");
    assert!(!traced);
}

/// A new `CAREERBREW_TEST_*` or `CAREERBREW_RUST<n>_*` name in the code joins
/// the list, or it works in a normal home.
#[test]
fn every_test_named_switch_is_listed() {
    let found = Command::new("git")
        .args([
            "grep",
            "-ohE",
            r#""CAREERBREW_(TEST|RUST[0-9]+)_[A-Z0-9_]+""#,
            "--",
            "crates/*/src/*.rs",
        ])
        .current_dir(repo())
        .output()
        .unwrap();
    let text = String::from_utf8(found.stdout).unwrap();
    let names: BTreeSet<&str> = text.lines().map(|line| line.trim_matches('"')).collect();
    assert!(names.len() > 30, "{names:?}");
    let listed: BTreeSet<&str> = careerbrew_vault::test_home::SWITCHES
        .iter()
        .copied()
        .collect();
    // The owner switch of the same mark is checked where it is read.
    let unlisted: Vec<&&str> = names
        .difference(&listed)
        .filter(|name| **name != "CAREERBREW_TEST_OWNER")
        .collect();
    assert!(unlisted.is_empty(), "{unlisted:?}");
}

/// The Python day plan and log ask which checks are due on their own day. They
/// name it in `CAREERBREW_CHECK_DAY`, which works in every home.
#[test]
fn an_unmarked_home_lists_the_checks_due_on_the_requested_day() {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let root = base.join("data");
    std::fs::create_dir(&root).unwrap();
    let run = |args: &[&str], day: &str| {
        let out = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
            .args(args)
            .current_dir(repo())
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", &base)
            .env("CAREERBREW_HOME", &root)
            .env("CAREERBREW_KEY_FILE", base.join("backup.key"))
            .env("CAREERBREW_ENCRYPT", "off")
            .env("DO_NOT_TRACK", "1")
            .env("CAREERBREW_CHECK_DAY", day)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    };
    run(
        &["work", "check", "add", "metrics read", "--every", "1w"],
        "",
    );
    run(&["work", "check", "done", "metrics read"], "");
    let due = ["work", "check", "list", "--due", "--json"];
    let today = run(&due, "");
    assert!(!today.contains("metrics read"), "{today}");
    let later = run(&due, "2099-01-01");
    assert!(later.contains("metrics read"), "{later}");
    let python = repo().join("src/careerbrew/work/growth.py");
    if let Ok(source) = std::fs::read_to_string(python) {
        assert!(source.contains("\"CAREERBREW_CHECK_DAY\": on"));
    }
}
