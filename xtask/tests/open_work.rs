use std::{fs, os::unix::fs::PermissionsExt, path::Path, process::Command};

fn git(root: &Path, args: &[&str]) {
    let out = Command::new("git")
        .current_dir(root)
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
}

fn repo() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "-q", "-b", "main"]);
    fs::create_dir(root.join("scripts")).unwrap();
    fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .join("scripts/open-work.sh"),
        root.join("scripts/open-work.sh"),
    )
    .unwrap();
    let gh = root.join("scripts/gh");
    fs::write(
        &gh,
        r#"#!/bin/sh
case "$*" in
  "auth status") test "$DRAFT" = 1 ;;
  *"state open"*) printf '17\tSynthetic change\ttopic\ttrue\n' ;;
esac
"#,
    )
    .unwrap();
    fs::set_permissions(gh, fs::Permissions::from_mode(0o755)).unwrap();
    git(root, &["add", "scripts"]);
    git(root, &["commit", "-qm", "base"]);
    git(root, &["switch", "-qc", "topic"]);
    dir
}
fn compare(root: &Path, draft: bool) -> String {
    let run = |native| {
        let mut cmd = if native {
            Command::new(env!("CARGO_BIN_EXE_open-work"))
        } else {
            let mut cmd = Command::new("/bin/bash");
            cmd.arg("scripts/open-work.sh");
            cmd
        };
        let out = cmd
            .current_dir(root)
            .env_clear()
            .env("HOME", root)
            .env("DRAFT", if draft { "1" } else { "0" })
            .env("PATH", format!("{}/scripts:/usr/bin:/bin", root.display()))
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        out
    };
    let old = run(false);
    assert_eq!(run(true), old);
    String::from_utf8(old.stdout).unwrap()
}
fn commit_file(root: &Path, file: &str, body: &str) {
    fs::write(root.join(file), body).unwrap();
    git(root, &["add", file]);
    git(root, &["commit", "-qm", "update"]);
}
#[test]
fn local_changes_archives_and_unpushed_commits() {
    let dir = repo();
    let root = dir.path();
    assert!(compare(root, false).ends_with("none\n"));
    commit_file(root, "file with spaces", "local\n");
    assert!(compare(root, false).contains("never pushed"));
    git(root, &["tag", "archive/topic"]);
    assert!(compare(root, false).contains("retired: branch topic"));
    git(root, &["update-ref", "refs/remotes/origin/topic", "HEAD"]);
    commit_file(root, "file with spaces", "local\nmore\n");
    fs::write(root.join("other"), "uncommitted text").unwrap();
    let out = compare(root, true);
    assert!(
        out.contains("1 unpushed commit(s)")
            && out.contains("PR #17 (topic, draft)")
            && out.contains("1 file(s)")
    );
    assert!(!out.contains("uncommitted text"));
}
#[test]
fn patch_matches_reverts_and_likely_landed_changes() {
    for file in ["sample", "file with spaces"] {
        let dir = repo();
        let root = dir.path();
        commit_file(root, file, "first\n");
        commit_file(root, file, "first\nsecond\n");
        git(root, &["switch", "-q", "main"]);
        commit_file(root, file, "first\nsecond\n");
        assert!(compare(root, false).ends_with("none\n"));
        git(root, &["rm", "-q", file]);
        git(root, &["commit", "-qm", "revert"]);
        assert!(compare(root, false).contains("branch topic"));
        commit_file(root, file, " first\nsecond \nextra\n");
        let report = compare(root, false);
        // Git appends a tab to the patch header of a path with spaces.
        // The script leaves that branch listed for review.
        if file == "sample" {
            assert!(report.contains("likely landed (100%"), "{report}");
        } else {
            assert!(report.contains("branch topic"), "{report}");
        }
    }
}
