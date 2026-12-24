//! The hand-over count of `careerbrew-native` (#1682).
use std::path::Path;
use std::process::{Command, Output};

const CANARY: &str = "SYNTHCANARY";

fn run(home: &Path, args: &[&str], env: &[(&str, &str)]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
        .args(args)
        .env_clear()
        .env("HOME", home)
        .env("CAREERBREW_HOME", home.join("data"))
        .envs(env.iter().copied())
        .output()
        .expect("careerbrew-native runs")
}

fn lines(home: &Path) -> Vec<String> {
    let folder = home.join(".local/state/careerbrew/handovers");
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut lines: Vec<String> = entries
        .flatten()
        .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
        .flat_map(|text| text.lines().map(str::to_owned).collect::<Vec<_>>())
        .collect();
    lines.sort();
    lines
}

fn report(home: &Path, args: &[&str]) -> String {
    let out = run(home, args, &[]);
    assert_eq!(out.status.code(), Some(0));
    String::from_utf8(out.stdout).expect("utf-8 report")
}

#[test]
fn a_native_call_and_a_refused_call_are_counted_without_their_arguments() {
    let home = tempfile::tempdir().expect("home");
    let home = home.path();
    assert_eq!(run(home, &["actions"], &[]).status.code(), Some(0));
    assert_eq!(run(home, &[CANARY, "--x"], &[]).status.code(), Some(64));
    assert_eq!(
        lines(home),
        ["actions\tpipe\tnative", "other\tpipe\tpython"]
    );
    assert!(!home.join("data/state").exists());
    let summary =
        "Hand-overs: 50% of 2 calls stayed native in the last 7 days; 1 went to Python.\n";
    assert_eq!(
        report(home, &["__handovers"]),
        format!("{summary}    1  other\n")
    );
    assert_eq!(report(home, &["__handovers", "line"]), summary);
    // The report itself is not a call.
    assert_eq!(lines(home).len(), 2);
}

#[test]
fn the_caller_is_named() {
    let home = tempfile::tempdir().expect("home");
    let home = home.path();
    run(home, &["actions"], &[("CAREERBREW_NATIVE_STDOUT_TTY", "1")]);
    run(home, &["actions"], &[("CAREERBREW_NATIVE_VIA", "ui")]);
    run(home, &["actions"], &[("CAREERBREW_WATCH_PHASE", "skip")]);
    assert_eq!(
        lines(home),
        [
            "actions\tterminal\tnative",
            "actions\twatcher\tnative",
            "actions\tweb\tnative"
        ]
    );
}

#[test]
fn events_off_and_launcher_queries_write_nothing() {
    let home = tempfile::tempdir().expect("home");
    let home = home.path();
    run(home, &["actions"], &[("CAREERBREW_EVENTS", "off")]);
    run(home, &["--version"], &[]);
    assert_eq!(lines(home), Vec::<String>::new());
    assert_eq!(
        report(home, &["__handovers"]),
        "Hand-overs: no calls counted in the last 7 days.\n"
    );
}

#[test]
fn a_state_folder_that_cannot_be_written_changes_nothing() {
    let home = tempfile::tempdir().expect("home");
    let home = home.path();
    let plain = run(home, &["actions"], &[("CAREERBREW_EVENTS", "off")]);
    let blocked = home.join("blocked");
    std::fs::write(&blocked, "a file, not a folder").expect("blocker");
    let out = run(
        home,
        &["actions"],
        &[("XDG_STATE_HOME", blocked.to_str().expect("utf-8 path"))],
    );
    assert_eq!(out.status.code(), plain.status.code());
    assert_eq!(out.stdout, plain.stdout);
    assert_eq!(out.stderr, plain.stderr);
}

#[test]
fn a_day_file_older_than_30_days_is_removed() {
    let home = tempfile::tempdir().expect("home");
    let home = home.path();
    let folder = home.join(".local/state/careerbrew/handovers");
    std::fs::create_dir_all(&folder).expect("state folder");
    std::fs::write(folder.join("2000-01-01"), "actions\tpipe\tpython\n").expect("old day");
    std::fs::write(folder.join("notes"), "").expect("other file");
    run(home, &["actions"], &[]);
    assert!(!folder.join("2000-01-01").exists());
    assert!(folder.join("notes").exists());
}

#[test]
fn the_board_read_goes_on_without_the_command_and_is_not_counted() {
    let home = tempfile::tempdir().expect("home");
    let home = home.path();
    let out = run(home, &["__board"], &[("PATH", "/nonexistent")]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(
        String::from_utf8(out.stdout).expect("utf-8"),
        "agent-board: not installed; /work goes on without the board.\n"
    );
    assert!(lines(home).is_empty());
}
