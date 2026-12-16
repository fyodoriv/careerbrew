//! Compare both fallback hooks in an isolated worktree. The native PATH holds
//! only Git and a recording gitleaks executable.
use std::{
    fs,
    io::Write,
    os::unix::fs::{symlink, PermissionsExt},
    path::Path,
    process::{Command, Output, Stdio},
};

const XTASK: &str = env!("CARGO_BIN_EXE_careerbrew-xtask");
const REMOTE: &str = "https://example.invalid/REMOTE_CANARY";
const TERM: &str = "zxqsensitivefixture";

fn git(root: &Path, args: &[&str]) -> String {
    let out = Command::new("/usr/bin/git")
        .current_dir(root)
        .env_clear()
        .env("HOME", root)
        .args([
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=test@localhost",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap().trim().into()
}

fn executable(path: &Path, script: &str) {
    fs::write(path, script).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

struct Fixture {
    dir: tempfile::TempDir,
    base: String,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        git(root, &["init", "-q", "-b", "main"]);
        for sub in [
            "docs",
            "scripts",
            "hooks/lefthook/pre-push",
            ".venv/bin",
            "bin",
            "data",
            "xtask/src",
        ] {
            fs::create_dir_all(root.join(sub)).unwrap();
        }
        fs::write(root.join("docs/README.md"), "(user-stories.md)\n").unwrap();
        fs::write(root.join("docs/user-stories.md"), "").unwrap();
        fs::write(root.join(".gitignore"), "*.rs\n").unwrap();
        git(root, &["add", "docs", ".gitignore"]);
        git(root, &["commit", "-qm", "start"]);
        let base = git(root, &["rev-parse", "HEAD"]);
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        for file in [
            "hooks/pre-commit",
            "hooks/pre-push",
            "hooks/lefthook/pre-push/privacy.sh",
            "scripts/check-docs.sh",
            "scripts/check-xtask-sources.py",
            "scripts/verify-push-context.py",
            "scripts/leak-check.sh",
        ] {
            fs::copy(source.join(file), root.join(file)).unwrap();
        }
        symlink("/usr/bin/git", root.join("bin/git")).unwrap();
        fs::write(root.join("data/sensitive-terms.txt"), TERM).unwrap();
        // Point the real CLI handler at the fixture instead of its build checkout.
        executable(
            &root.join(".venv/bin/careerbrew"),
            r#"#!/usr/bin/env python3
import os,sys
from argparse import Namespace
from careerbrew.cli import cmd_privacy_scan
assert sys.argv[1:3] == ["privacy","scan"]
sys.exit(cmd_privacy_scan(Namespace(repo=os.getcwd(),files=[],show=False,staged="--staged" in sys.argv)))
"#,
        );
        executable(
            &root.join("bin/gitleaks"),
            r#"#!/bin/sh
printf '%s\n' "$*" >>calls
case "$*" in
  *--staged*) exit "$STAGED" ;;
  *--log-opts=-20) exit "$RECENT" ;;
  *) exit "$RANGE" ;;
esac
"#,
        );
        Self { dir, base }
    }

    fn run(&self, native: bool, rows: Option<&str>, fail: &str) -> (Output, String) {
        let root = self.dir.path();
        let bin = root.join("bin");
        let name = if rows.is_some() {
            "pre-push"
        } else {
            "pre-commit"
        };
        fs::write(root.join("calls"), "").unwrap();
        let mut cmd = if native {
            let mut cmd = Command::new(XTASK);
            cmd.env_clear().env("PATH", &bin).args(["hook", name]);
            cmd
        } else {
            let mut cmd = Command::new("/bin/bash");
            cmd.env_clear()
                .env(
                    "PATH",
                    format!(
                        "{}:{}/../.venv/bin:/usr/bin:/bin",
                        bin.display(),
                        env!("CARGO_MANIFEST_DIR")
                    ),
                )
                .env("CAREERBREW_NATIVE_TOOLS", "0")
                .arg(root.join("hooks").join(name));
            if rows.is_some() {
                cmd.args(["origin", REMOTE]);
            }
            cmd
        };
        for stage in ["STAGED", "RECENT", "RANGE"] {
            cmd.env(stage, if stage == fail { "7" } else { "0" });
        }
        if fail == "UNBUFFERED" {
            cmd.env("PYTHONUNBUFFERED", "1");
        }
        let mut child = cmd
            .current_dir(root)
            .env("HOME", root)
            .env("LC_ALL", "C")
            .env("CAREERBREW_HOME", root.join("data"))
            .env("CAREERBREW_KEY_FILE", root.join("absent"))
            .env(
                "CAREERBREW_ENCRYPT",
                if fail == "KEY" { "on" } else { "off" },
            )
            .env("CAREERBREW_EVENTS", "off")
            .env("CAREERBREW_PUBLIC_ROOT", &self.base)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        if let Some(rows) = rows {
            let mut stdin = child.stdin.take().unwrap();
            if native {
                write!(stdin, "origin\0{REMOTE}\0").unwrap();
            }
            stdin.write_all(rows.as_bytes()).unwrap();
        }
        let out = child.wait_with_output().unwrap();
        let calls = fs::read_to_string(root.join("calls")).unwrap();
        for canary in ["REMOTE_CANARY", TERM] {
            assert!(!format!("{out:?}{calls}").contains(canary));
        }
        (out, calls)
    }

    fn compare(&self, rows: Option<&str>, fail: &str, code: i32) -> String {
        let baseline = self.run(false, rows, fail);
        assert_eq!(baseline.0.status.code(), Some(code), "{baseline:?}");
        assert_eq!(self.run(true, rows, fail), baseline);
        baseline.1
    }

    fn push(&self) -> String {
        format!("HEAD {} refs/heads/topic {}\n", self.base, "0".repeat(40))
    }
}

#[test]
fn commit_checks_staged_content_then_docs_then_sources() {
    let repo = Fixture::new();
    let root = repo.dir.path();
    assert_eq!(
        repo.compare(None, "", 0),
        "git --staged --no-banner --redact -l warn\n"
    );
    repo.compare(None, "STAGED", 7);
    fs::write(root.join("xtask/src").join("ignored.rs"), "").unwrap();
    repo.compare(None, "", 1);
    fs::write(root.join("docs").join("missing.md"), "").unwrap();
    repo.compare(None, "", 1);
    fs::write(root.join("staged.md"), TERM).unwrap();
    git(root, &["add", "staged.md"]);
    fs::write(root.join("staged.md"), "safe").unwrap();
    repo.compare(None, "", 1);
}

#[test]
fn push_checks_context_then_worktree_then_ranges_then_recent_history() {
    let mut repo = Fixture::new();
    let push = repo.push();
    let calls = repo.compare(Some(&push), "", 0);
    assert_eq!(repo.compare(Some(&push), "UNBUFFERED", 0), calls);
    assert_eq!(calls.lines().count(), 2);
    assert!(calls.contains("--log-opts=-m "));
    assert!(calls.ends_with("--log-opts=-20\n"));
    assert_eq!(repo.compare(Some(""), "", 0).lines().count(), 1);
    assert_eq!(repo.compare(Some(&push), "RANGE", 1).lines().count(), 1);
    assert_eq!(repo.compare(Some(&push), "RECENT", 7), calls);
    assert!(repo.compare(Some("invalid\n"), "", 1).is_empty());
    fs::write(repo.dir.path().join("docs/README.md"), TERM).unwrap();
    assert!(repo.compare(Some(&push), "", 1).is_empty());
    repo.base = "1".repeat(40);
    assert!(repo.compare(Some(&push), "", 1).is_empty());
}

#[test]
fn reject_unavailable_tools_keys_and_unsafe_invocations() {
    let repo = Fixture::new();
    let root = repo.dir.path();
    for rows in [None, Some("")] {
        let (out, _) = repo.run(true, rows, "KEY");
        assert_eq!(out.status.code(), Some(2), "{out:?}");
        assert!(!root.join("absent").exists());
    }
    fs::remove_file(root.join("bin/gitleaks")).unwrap();
    assert!(repo.compare(None, "", 1).is_empty());
    assert!(repo.compare(Some(""), "", 1).is_empty());
    for (sub, args, code) in [
        ("docs", vec!["hook", "pre-commit"], 1),
        ("", vec!["hook", "pre-push", REMOTE], 2),
    ] {
        let out = Command::new(XTASK)
            .current_dir(root.join(sub))
            .args(args)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(code));
        assert!(!format!("{out:?}").contains("REMOTE_CANARY"));
    }
}
