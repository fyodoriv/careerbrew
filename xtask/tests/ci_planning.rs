use serde_json::{json, Value};
use std::{fs, os::unix::fs::PermissionsExt, path::Path, process::Command};

const PLAN: &str = env!("CARGO_BIN_EXE_ci-plan");
fn source(name: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("scripts")
        .join(name)
}

fn fixture() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(
        root.join("gh"),
        r#"#!/bin/sh
case "$1 $2" in
  "pr view") cat reply ;;
  "run list") cat runs ;;
  "run view") cat "jobs-$3" ;;
  *) exit 9 ;;
esac
"#,
    )
    .unwrap();
    fs::set_permissions(root.join("gh"), fs::Permissions::from_mode(0o755)).unwrap();
    dir
}

fn command(root: &Path, name: &str) -> Command {
    let mut cmd = Command::new(name);
    cmd.current_dir(root)
        .env_clear()
        .env("HOME", root)
        .env("PATH", format!("{}:/usr/bin:/bin", root.display()));
    cmd
}

#[test]
fn complete_windows_include_cancellations_but_skip_empty_jobs() {
    let dir = fixture();
    let root = dir.path();
    let run = |id, branch, workflow, status| json!({"headBranch":branch,"headSha":"abcdef1234567890","createdAt":format!("2026-11-0{id}T00:00:00Z"),"updatedAt":"2026-11-08T00:00:00Z","workflowName":workflow,"databaseId":id,"status":status});
    let first = run(1, "one", "CI", "completed");
    let other = run(2, "one", "Docs", "completed");
    let second = run(3, "two", "CI", "completed");
    let pending = run(4, "three", "CI", "in_progress");
    let job = |conclusion, steps: Value| json!({"startedAt":"2026-11-01T00:00:00Z","completedAt":"2026-11-01T00:01:30Z","conclusion":conclusion,"steps":steps});
    let jobs = json!({"jobs":[job("success",json!([1])),job("cancelled",json!([1])),job("skipped",json!([1])),job("success",json!([]))]});
    for id in 1..=3 {
        fs::write(root.join(format!("jobs-{id}")), jobs.to_string()).unwrap();
    }
    let compare = |runs: Value, flag: &str, count: &str, ok: bool| {
        fs::write(root.join("runs"), runs.to_string()).unwrap();
        let args = [flag, "2026-11-09T00:00:00Z", "--count", count];
        let reference = command(root, source("../.venv/bin/python").to_str().unwrap())
            .arg(source("ci-minutes.py"))
            .args(args)
            .output()
            .unwrap();
        assert_eq!(reference.status.success(), ok, "{reference:?}");
        assert_eq!(
            command(root, PLAN)
                .arg("minutes")
                .args(args)
                .output()
                .unwrap(),
            reference
        );
    };
    compare(
        json!([first, other, second, pending]),
        "--before",
        "2",
        true,
    );
    compare(json!([first, other, second, pending]), "--after", "2", true);
    compare(json!([first, pending]), "--after", "2", false);
    compare(Value::Array(vec![first; 200]), "--after", "1", false);
}

fn git(root: &Path, args: &[&str]) -> String {
    let out = command(root, "git")
        .args([
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@localhost",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=/dev/null",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap().trim().into()
}

#[test]
fn preflight_only_no_trial_merge_or_gate() {
    let dir = fixture();
    let root = dir.path();
    git(root, &["init", "-q", "-b", "main"]);
    git(root, &["remote", "add", "origin", "."]);
    fs::create_dir(root.join("scripts")).unwrap();
    fs::write(root.join("scripts/check.sh"), "exit 99\n").unwrap();
    git(root, &["add", "scripts/check.sh"]);
    git(root, &["commit", "-qm", "base"]);
    let base = git(root, &["rev-parse", "HEAD"]);
    git(root, &["switch", "-qc", "topic"]);
    fs::create_dir_all(root.join("tests/e2e")).unwrap();
    fs::write(root.join("tests/e2e/us-01-example.sh"), "exit 99\n").unwrap();
    git(root, &["add", "tests/e2e/us-01-example.sh"]);
    git(root, &["commit", "-qm", "story"]);
    let head = git(root, &["rev-parse", "HEAD"]);
    git(root, &["update-ref", "refs/pull/1/head", &head]);
    let script = fs::read_to_string(source("batch-gate.sh")).unwrap();
    let (preflight, _) = script.split_once("# --- Trial merge:").unwrap();
    assert!(!preflight.contains("gate_set()"));
    fs::write(
        root.join("scripts/preflight.sh"),
        format!("{preflight}\nexit 0\n"),
    )
    .unwrap();
    let reply = |state: &str, draft: bool, branch: &str, sha: &str| {
        fs::write(root.join("reply"),json!({"number":1,"state":state,"isDraft":draft,"baseRefName":branch,"headRefOid":sha,"url":"https://github.example.com/test/repo/pull/1"}).to_string()).unwrap();
    };
    let compare = |numbers: &[&str], ok: bool| {
        let old = command(root, "/bin/bash")
            .arg("scripts/preflight.sh")
            .args(numbers)
            .env("BATCH_GATE_WORKTREE", root)
            .output()
            .unwrap();
        let native = command(root, PLAN)
            .arg("batch")
            .args(numbers)
            .output()
            .unwrap();
        assert_eq!(old.status.success(), ok, "{old:?}");
        assert_eq!(native.status, old.status, "{native:?} vs {old:?}");
        if ok {
            let result: Value = serde_json::from_slice(&native.stdout).unwrap();
            assert_eq!(result["base"], base);
            assert_eq!(result["candidates"][0]["head"], head);
            assert_eq!(
                result["candidates"][0]["stories"],
                json!(["tests/e2e/us-01-example.sh"])
            );
        } else {
            let expected = String::from_utf8(old.stdout).unwrap();
            let message = String::from_utf8(native.stdout).unwrap();
            assert!(
                expected.starts_with(message.trim()) && !message.is_empty(),
                "{message} vs {expected}"
            );
        }
    };
    compare(&["1", "2", "3", "4", "5"], false);
    reply("CLOSED", true, "other", &head);
    compare(&["1"], false);
    reply("OPEN", false, "main", &base);
    compare(&["1"], false);
    reply("OPEN", false, "main", &head);
    compare(&["1"], true);
    git(root, &["mv", "scripts/check.sh", "scripts/moved.sh"]);
    git(root, &["commit", "-qm", "rename"]);
    let moved = git(root, &["rev-parse", "HEAD"]);
    git(root, &["update-ref", "refs/pull/1/head", &moved]);
    reply("OPEN", false, "main", &moved);
    compare(&["1"], false);
    assert_eq!(git(root, &["rev-parse", "main"]), base);
}
