//! The gate scripts queue themselves through heavy-run. A script that starts browsers queues as a
//! browser run (`--browser`, heavy_run_browser_slots); one that starts none does not. A stub
//! heavy-run records its arguments and never runs the gate.
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
};

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .canonicalize()
        .unwrap()
}

/// Run `bash scripts/<script> <args>` with a stub heavy-run; return the arguments the stub saw.
fn queued(script: &str, args: &[&str], usage: &str, extra: &[(&str, &str)]) -> Vec<String> {
    let dir = tempfile::tempdir().unwrap();
    let calls = dir.path().join("calls");
    let stub = dir.path().join("heavy-run");
    fs::write(
        &stub,
        "#!/bin/sh\nif [ $# -eq 0 ]; then echo \"$STUB_USAGE\" >&2; exit 2; fi\nprintf '%s\\n' \"$*\" >> \"$STUB_CALLS\"\n",
    )
    .unwrap();
    fs::set_permissions(&stub, fs::Permissions::from_mode(0o755)).unwrap();
    let mut cmd = Command::new("/bin/bash");
    cmd.arg(repo().join("scripts").join(script))
        .args(args)
        .current_dir(repo())
        .env_clear()
        .env("PATH", format!("{}:/usr/bin:/bin", dir.path().display()))
        .env("HOME", dir.path())
        .env("STUB_USAGE", usage)
        .env("STUB_CALLS", &calls);
    for (k, v) in extra {
        cmd.env(k, v);
    }
    let out = cmd.output().unwrap();
    assert!(out.status.success(), "{out:?}");
    fs::read_to_string(&calls)
        .unwrap_or_default()
        .lines()
        .map(|l| l.replace(&repo().display().to_string(), "<repo>"))
        .collect()
}

const NEW: &str = "Usage: heavy-run [--exclusive | --no-pause] [--browser] <command...>";
const OLD: &str = "Usage: heavy-run [--exclusive | --no-pause] <command...>";

#[test]
fn the_full_gate_queues_as_a_browser_run() {
    assert_eq!(
        queued("check.sh", &[], NEW, &[]),
        ["--browser <repo>/scripts/check.sh"]
    );
}

#[test]
fn the_fast_gate_and_a_part_without_e2e_start_no_browser() {
    assert_eq!(
        queued("check.sh", &["fast"], NEW, &[]),
        ["<repo>/scripts/check.sh fast"]
    );
    assert_eq!(
        queued("check.sh", &[], NEW, &[("CHECK_STEPS", "docs,lint")]),
        ["<repo>/scripts/check.sh"]
    );
    assert_eq!(
        queued("check.sh", &[], NEW, &[("CHECK_STEPS", "lint e2e")]),
        ["--browser <repo>/scripts/check.sh"]
    );
}

#[test]
fn the_e2e_script_queues_as_a_browser_run() {
    assert_eq!(
        queued("e2e.sh", &[], NEW, &[]),
        ["--browser <repo>/scripts/e2e.sh"]
    );
}

#[test]
fn an_older_heavy_run_without_the_flag_gets_none() {
    assert_eq!(
        queued("check.sh", &[], OLD, &[]),
        ["<repo>/scripts/check.sh"]
    );
    assert_eq!(queued("e2e.sh", &[], OLD, &[]), ["<repo>/scripts/e2e.sh"]);
}
