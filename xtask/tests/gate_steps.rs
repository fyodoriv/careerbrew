//! Compare only filtered steps in disposable repos. Commands that could start a suite are stubs.
use serde_json::Value;
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Command, Output},
};

fn git(root: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(root)
        .args([
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@localhost",
            "-c",
            "commit.gpgSign=false",
            "-c",
            "core.hooksPath=/dev/null",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap().trim().into()
}

fn fixture() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "-q", "-b", "main"]);
    for d in ["scripts", "bin", "web/node_modules"] {
        fs::create_dir_all(root.join(d)).unwrap();
    }
    fs::write(root.join(".gitignore"), ".metrics/\n").unwrap();
    for name in ["check.sh", "input-key.sh"] {
        fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .parent()
                .unwrap()
                .join("scripts")
                .join(name),
            root.join("scripts").join(name),
        )
        .unwrap();
    }
    for file in ["Cargo.toml", "web/package.json", "notice file"] {
        fs::write(root.join(file), "base\n").unwrap();
    }
    for cmd in [
        "scripts/check-docs.sh",
        "scripts/leak-check.sh",
        "scripts/e2e.sh",
        "bin/cargo",
        "bin/npm",
        "bin/gitleaks",
    ] {
        let path = root.join(cmd);
        fs::write(&path,format!("#!/bin/sh\n[ -z \"$CHECK_STEPS$RUST_TEST_GROUP\" ] || exit 9\necho '{cmd}' \"$@\"\n[ \"$FAIL_CMD\" != '{cmd}' ]\n")).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }
    git(
        root,
        &[
            "add",
            ".gitignore",
            "Cargo.toml",
            "web/package.json",
            "notice file",
            "scripts",
            "bin",
        ],
    );
    git(root, &["commit", "-qm", "base"]);
    dir
}

fn invoke(
    root: &Path,
    native: bool,
    steps: &str,
    args: &[&str],
    fail: &str,
) -> (Output, Vec<Value>) {
    let events = root.join(".metrics/events.jsonl");
    if events.exists() {
        fs::write(&events, "").unwrap();
    }
    let mut cmd = if native {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_careerbrew-xtask"));
        cmd.arg("gate-steps");
        cmd
    } else {
        let mut cmd = Command::new("/bin/bash");
        cmd.arg("scripts/check.sh");
        cmd
    };
    let out = cmd
        .current_dir(root)
        .args(args)
        .env_clear()
        .env(
            "PATH",
            format!("{}:/usr/bin:/bin", root.join("bin").display()),
        )
        .env("HEAVY_RUN_HELD", "1")
        .env("CAREERBREW_NATIVE_TOOLS", "0")
        .env("CHECK_STEPS", steps)
        .env("FAIL_CMD", fail)
        .env("RUST_TEST_GROUP", "workspace-rest")
        .output()
        .unwrap();
    let rows = fs::read_to_string(events)
        .unwrap_or_default()
        .lines()
        .map(|s| {
            let mut val: Value = serde_json::from_str(s).unwrap();
            let obj = val.as_object_mut().unwrap();
            assert!(obj.remove("ts").unwrap().as_str().unwrap().ends_with('Z'));
            assert!(obj.remove("seconds").unwrap().is_u64());
            val
        })
        .collect();
    (out, rows)
}

fn compare(root: &Path, steps: &str, args: &[&str], fail: &str, ok: bool) -> Vec<Value> {
    let old = invoke(root, false, steps, args, fail);
    assert_eq!(old.0.status.success(), ok, "{old:?}");
    assert_eq!(invoke(root, true, steps, args, fail), old);
    old.1
}

#[test]
fn selected_steps_cache_and_invalidation() {
    let dir = fixture();
    let root = dir.path();
    let steps = "web-lint,docs,leaks rust-test secrets";
    let run = || compare(root, steps, &["fast"], "", true);
    let cached = |rows: Vec<Value>| {
        rows.into_iter()
            .filter(|r| r["cached"] == true)
            .map(|r| r["name"].as_str().unwrap().to_string())
            .collect::<Vec<_>>()
    };
    assert!(cached(run()).is_empty());
    assert_eq!(cached(run()), ["docs", "secrets", "web-lint"]);
    fs::write(root.join("RECURRING.md"), "note").unwrap();
    assert_eq!(cached(run()), ["web-lint"]);
    fs::write(root.join("notice file"), "changed").unwrap();
    assert!(cached(run()).is_empty());
}

#[test]
fn step_inputs_and_fail_fast() {
    let dir = fixture();
    let root = dir.path();
    compare(
        root,
        "",
        &[
            "inputs",
            "docs",
            "web-lint",
            "lint",
            "registry",
            "exercises",
            "e2e",
            "leaks",
            "unit",
        ],
        "",
        true,
    );
    compare(root, "docs,e2e,typo", &["fast"], "", false);
    let rows = compare(
        root,
        "leaks,web-unit",
        &["fast"],
        "scripts/leak-check.sh",
        false,
    );
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["ok"], false);
    assert!(!invoke(root, true, "", &["fast"], "").0.status.success());
}

#[test]
fn replay_detects_a_dropped_clean_edit() {
    let dir = fixture();
    let root = dir.path();
    let base = git(root, &["rev-parse", "HEAD"]);
    fs::write(root.join("notice file"), "incoming\n").unwrap();
    git(root, &["commit", "-qam", "incoming"]);
    let incoming = git(root, &["rev-parse", "HEAD"]);
    git(root, &["update-ref", "refs/remotes/origin/main", &incoming]);
    git(root, &["switch", "-qc", "topic", &base]);
    fs::write(root.join("Cargo.toml"), "branch\n").unwrap();
    git(root, &["commit", "-qam", "branch"]);
    compare(root, "merges", &["fast"], "", true);
    let dropped = git(
        root,
        &[
            "commit-tree",
            "HEAD^{tree}",
            "-p",
            "HEAD",
            "-p",
            &incoming,
            "-m",
            "dropped",
        ],
    );
    git(root, &["update-ref", "refs/heads/topic", &dropped]);
    compare(root, "merges", &["fast"], "", false);
}

#[test]
fn anchor_and_learning_steps_use_the_working_tree_without_uv() {
    let dir = fixture();
    let root = dir.path();
    fs::create_dir_all(root.join("docs/plans")).unwrap();
    let table = root
        .join("docs/plans")
        .join("2026-11-04-rust-activation-fixture.tsv");
    fs::write(&table, "activation-manifest-v2\trev\tpartial\n").unwrap();
    let run = || invoke(root, true, "activation-anchors,learnings", &["fast"], "");
    let (first, events) = run();
    assert!(first.status.success(), "{first:?}");
    assert_eq!(events.len(), 2);
    assert_eq!(events[0]["name"], "activation-anchors");
    assert_eq!(events[1]["name"], "learnings");
    assert!(run().1.iter().all(|row| row["cached"] == true));
    fs::create_dir(root.join("docs/learnings")).unwrap();
    fs::write(root.join("docs/learnings").join("bad.md"), "bad").unwrap();
    let (bad, events) = run();
    assert!(!bad.status.success());
    assert_eq!(events[1]["ok"], false);
    fs::write(table, "old header").unwrap();
    let (stale, events) = run();
    assert!(!stale.status.success());
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["ok"], false);
}
