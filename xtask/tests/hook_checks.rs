//! Compare both fallback hooks in an isolated worktree. The native PATH holds
//! only Git and a recording gitleaks executable.
use std::{
    fs,
    io::Write,
    os::unix::fs::{symlink, PermissionsExt},
    path::Path,
    process::{Command, Output, Stdio},
};

use wait_timeout::ChildExt;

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
            "scripts/check-commit-files.sh",
            "scripts/check-docs.sh",
            "scripts/check-xtask-sources.sh",
            "scripts/leak-check.sh",
        ] {
            fs::copy(source.join(file), root.join(file)).unwrap();
        }
        // No Cargo workspace exists in the miniature checkout. Require the
        // exact offline invocation, then use the binary under test.
        symlink(
            env!("CARGO_BIN_EXE_verify-push-context"),
            root.join("bin/verify-push-context"),
        )
        .unwrap();
        symlink(XTASK, root.join("bin/careerbrew-xtask")).unwrap();
        executable(
            &root.join("bin/cargo"),
            r#"#!/bin/sh
if [ "$*" = "run --quiet --locked --offline -p careerbrew-xtask --bin careerbrew-xtask -- check-xtask-sources" ]; then
    exec "$PWD/bin/careerbrew-xtask" check-xtask-sources
fi
[ "$*" = "run --quiet --locked --offline -p careerbrew-xtask --bin verify-push-context" ] || exit 95
exec "$PWD/bin/verify-push-context"
"#,
        );
        symlink("/usr/bin/git", root.join("bin/git")).unwrap();
        executable(
            &root.join("scripts/check.sh"),
            "#!/bin/sh\necho gate >gate-ran\nexit 1\n",
        );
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
        // leak-check.sh runs the scan through native.sh; this one reaches the handler above.
        executable(
            &root.join("scripts/native.sh"),
            "#!/bin/sh\nexec \"$PWD/.venv/bin/careerbrew\" \"$@\"\n",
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
        if fail == "TRACE" {
            cmd.env("BASH_ENV", root.join("trace"));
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
        if child
            .wait_timeout(std::time::Duration::from_secs(120))
            .unwrap()
            .is_none()
        {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("hook fixture timed out");
        }
        let out = child.wait_with_output().unwrap();
        assert!(!root.join("gate-ran").exists());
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
fn pre_commit_reports_ignored_xtask_sources() {
    let repo = Fixture::new();
    let root = repo.dir.path();
    let config = yaml_rust2::YamlLoader::load_from_str(include_str!("../../lefthook.yml")).unwrap();
    let run = config[0]["pre-commit"]["commands"]["xtask-sources"]["run"]
        .as_str()
        .unwrap();
    assert_eq!(run, "scripts/check-xtask-sources.sh");
    let mut rules = include_str!("../../.gitignore").to_owned();
    fs::write(root.join(".gitignore"), &rules).unwrap();
    for name in [
        "xtask/src/new.rs",
        "xtask/tests/new [test].rs",
        "xtask/src/notes.txt",
        "xtask/target/generated.rs",
        "xtask/src/main.rs",
    ] {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "").unwrap();
    }
    let guard = || {
        Command::new(root.join(run))
            .current_dir(root)
            .env_clear()
            .env("PATH", format!("{}/bin:/usr/bin:/bin", root.display()))
            .env("HOME", root)
            .output()
            .unwrap()
    };
    let blocked = guard();
    assert_eq!(blocked.status.code(), Some(1), "{blocked:?}");
    let stderr = String::from_utf8(blocked.stderr).unwrap();
    let reported: Vec<_> = stderr
        .lines()
        .filter(|line| line.starts_with("!/"))
        .collect();
    assert_eq!(
        reported,
        ["!/xtask/src/new.rs", r"!/xtask/tests/new \[test\].rs"]
    );
    rules.push_str(&format!("\n{}\n", reported.join("\n")));
    fs::write(root.join(".gitignore"), rules).unwrap();
    assert!(guard().status.success());
}

#[test]
fn source_guard_builds_only_for_ignored_rust_and_propagates_failures() {
    let repo = Fixture::new();
    let root = repo.dir.path();
    let guard = |literal: &str| {
        Command::new("/bin/bash")
            .arg("scripts/check-xtask-sources.sh")
            .current_dir(root)
            .env_clear()
            .env("GIT_LITERAL_PATHSPECS", literal)
            .env("PATH", format!("{}/bin:/usr/bin:/bin", root.display()))
            .env("HOME", root)
            .output()
            .unwrap()
    };
    executable(&root.join("bin/cargo"), "#!/bin/sh\nexit 101\n");
    fs::write(root.join("xtask/src/notes.txt"), "").unwrap();
    assert!(guard("0").status.success());
    fs::create_dir_all(root.join("xtask/tests/nested")).unwrap();
    fs::write(root.join("xtask/tests/nested/new [test]\nfile.rs"), "").unwrap();
    assert_eq!(guard("0").status.code(), Some(101));
    assert_eq!(guard("1").status.code(), Some(101));
    fs::remove_file(root.join("bin/git")).unwrap();
    executable(&root.join("bin/git"), "#!/bin/sh\nexit 91\n");
    assert_eq!(guard("0").status.code(), Some(91));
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
fn unavailable_verifier_stops_the_hook_before_scans() {
    let repo = Fixture::new();
    let root = repo.dir.path();
    executable(&root.join("bin/cargo"), "#!/bin/sh\nexit 101\n");
    executable(
        &root.join("scripts/leak-check.sh"),
        "#!/bin/sh\ntouch scan-ran\n",
    );
    let (out, calls) = repo.run(false, Some(&repo.push()), "");
    assert_eq!(out.status.code(), Some(101), "{out:?}");
    assert!(calls.is_empty());
    assert!(!root.join("scan-ran").exists());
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
    for native in [false, true] {
        let (out, calls) = repo.run(native, Some(&repo.push()), "");
        assert!(!out.status.success() && calls.is_empty());
        assert!(String::from_utf8_lossy(&out.stderr).contains("gitleaks"));
    }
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

#[test]
fn reject_foreign_roots_and_tree_tags_before_scanning_any_ref() {
    let repo = Fixture::new();
    let root = repo.dir.path();
    let tree = git(root, &["rev-parse", "HEAD^{tree}"]);
    let old = git(root, &["commit-tree", &tree, "-m", "unrelated"]);
    let mixed = git(
        root,
        &[
            "commit-tree",
            &tree,
            "-p",
            "HEAD",
            "-p",
            &old,
            "-m",
            "mixed",
        ],
    );
    git(root, &["tag", "-a", "tree", "-m", "tree tag", &tree]);
    let tag = git(root, &["rev-parse", "refs/tags/tree"]);
    for tip in [old, mixed, tag] {
        let rows = format!("{}HEAD {tip} refs/heads/next {}\n", repo.push(), repo.base);
        assert!(repo.compare(Some(&rows), "", 1).is_empty());
        let (out, _) = repo.run(true, Some(&rows), "");
        assert!(out.stdout.is_empty());
        let error = String::from_utf8(out.stderr).unwrap();
        assert!(error.contains("docs/migrate-to-public-history.md"));
        assert!(!error.contains(&tip));
    }
}

#[test]
fn validate_all_ranges_and_stop_if_git_cannot_read_one() {
    let repo = Fixture::new();
    let root = repo.dir.path();
    let base = &repo.base;
    git(root, &["commit", "-qm", "update", "--allow-empty"]);
    let tip = git(root, &["rev-parse", "HEAD"]);
    git(root, &["tag", "-a", "v1", "-m", "version"]);
    let tag = git(root, &["rev-parse", "v1"]);
    let zero = "0".repeat(40);
    let rows = format!("refs/heads/main {tip} refs/heads/main {base}\nHEAD~1 {base} refs/heads/revision {zero}\n{tip} {tip} refs/heads/raw {zero}\nrefs/tags/v1 {tag} refs/tags/v1 {zero}\n(delete) {zero} refs/heads/gone {base}\n");
    let calls = repo.compare(Some(&rows), "", 0);
    assert_eq!(calls.lines().count(), 5);
    assert!(calls.contains(&format!("--log-opts=-m {base}..{tip}\n")));
    for id in [base, &tip, &tag] {
        assert!(calls.contains(&format!("--log-opts=-m {id} --not --remotes=origin\n")));
    }
    let stub = root.join("bin/git");
    fs::remove_file(&stub).unwrap();
    executable(
        &stub,
        r#"#!/bin/sh
if [ "$1" = rev-list ] && [ "$2" = --quiet ]; then exit 128; fi
exec /usr/bin/git "$@"
"#,
    );
    assert!(repo.compare(Some(&rows), "", 1).is_empty());
    let (out, _) = repo.run(true, Some(&rows), "");
    assert!(String::from_utf8(out.stderr)
        .unwrap()
        .contains("cannot read a pushed range"));
}

// Build real diffs without switching the checked-out branch. The history
// canary exists only in objects, never in the tracked working tree.
fn revision(root: &Path, text: &str, parents: &[&str]) -> String {
    fs::write(root.join("notes"), text).unwrap();
    git(root, &["add", "notes"]);
    let tree = git(root, &["write-tree"]);
    let mut args = vec!["commit-tree", &tree, "-m", "synthetic revision"];
    for parent in parents {
        args.extend(["-p", parent]);
    }
    git(root, &args)
}

fn use_real_gitleaks(root: &Path) {
    let tool = std::env::split_paths(&std::env::var_os("PATH").unwrap())
        .map(|dir| dir.join("gitleaks"))
        .find(|path| path.is_file())
        .expect("install gitleaks to check pushed history");
    fs::remove_file(root.join("bin/gitleaks")).unwrap();
    symlink(tool.canonicalize().unwrap(), root.join("bin/gitleaks")).unwrap();
}

#[test]
fn scan_old_and_merge_only_findings_with_real_gitleaks() {
    let repo = Fixture::new();
    let root = repo.dir.path();
    use_real_gitleaks(root);
    // Keep a deterministic local rule as well as the stock scanner below.
    fs::write(
        root.join(".gitleaks.toml"),
        r#"[[rules]]
id = "fixture"
description = "synthetic marker"
regex = 'qzx[0-9]{8}canary'
"#,
    )
    .unwrap();
    let marker = "qzx01234567canary";
    history_cases(&repo, marker);
}

#[test]
fn built_in_rules_redact_synthetic_history_findings() {
    use sha2::{Digest, Sha256};
    let repo = Fixture::new();
    use_real_gitleaks(repo.dir.path());
    // Construct the same synthetic token shape as the retired test only
    // in the disposable repository. Never log it, even on a failed match.
    let suffix = format!("{:x}", Sha256::digest(b"push test fixture"));
    let marker = format!("ghp_{}", &suffix[..36]);
    history_cases(&repo, &marker);
}

fn history_cases(repo: &Fixture, marker: &str) {
    let root = repo.dir.path();
    let base = &repo.base;
    let clean = revision(root, "clean", &[base]);
    let old = revision(root, marker, &[base]);
    let side = revision(root, "side", &[base]);
    let merge = revision(root, marker, &[&clean, &side]);
    let after = revision(root, "removed", &[&merge]);
    let mut long = revision(root, "removed", &[&old]);
    let mut safe = clean;
    for i in 0..25 {
        long = revision(root, &i.to_string(), &[&long]);
        safe = revision(root, &i.to_string(), &[&safe]);
    }
    git(root, &["update-ref", "refs/remotes/origin/main", base]);
    let zero = "0".repeat(40);
    let good = format!("HEAD {safe} refs/heads/main {base}\n");
    for (rows, code) in [
        (good.clone(), 0),
        (format!("HEAD {long} refs/heads/main {base}\n"), 1),
        (format!("HEAD {long} refs/heads/new {zero}\n"), 1),
        (format!("{good}HEAD {long} refs/heads/new {zero}\n"), 1),
        (format!("HEAD {after} refs/heads/main {base}\n"), 1),
    ] {
        for native in [false, true] {
            let (out, _) = repo.run(native, Some(&rows), "");
            assert!(!format!("{out:?}").contains(marker));
            assert_eq!(out.status.code(), Some(code), "{out:?}");
            if code == 1 {
                assert!(String::from_utf8(out.stderr)
                    .unwrap()
                    .contains("gitleaks found a secret"));
            }
        }
    }
}

#[test]
fn wrapper_forwards_argv_and_input_without_tracing_the_remote() {
    let repo = Fixture::new();
    let root = repo.dir.path();
    executable(
        &root.join("bin/lefthook"),
        r#"#!/bin/sh
printf '%s\n' "$@" >arguments
cat >records
"#,
    );
    fs::write(root.join("trace"), "set -x\n").unwrap();
    let rows = repo.push();
    let (out, calls) = repo.run(false, Some(&rows), "TRACE");
    assert!(out.status.success());
    assert!(calls.is_empty());
    assert_eq!(
        fs::read_to_string(root.join("arguments")).unwrap(),
        format!("run\npre-push\norigin\n{REMOTE}\n")
    );
    assert_eq!(fs::read_to_string(root.join("records")).unwrap(), rows);
}

#[test]
fn git_generates_framed_push_records_for_a_disposable_local_remote() {
    let repo = Fixture::new();
    let root = repo.dir.path();
    let remote = tempfile::tempdir().unwrap();
    git(remote.path(), &["init", "--bare", "-q", "-b", "main"]);
    git(
        root,
        &["remote", "add", "origin", remote.path().to_str().unwrap()],
    );
    git(root, &["branch", "topic"]);
    git(root, &["tag", "-a", "v1", "-m", "first tag"]);
    git(root, &["commit", "--allow-empty", "-qm", "next"]);
    executable(
        &root.join(".git/hooks/pre-push"),
        r#"#!/bin/sh
{ printf '%s\0%s\0' "$1" "$2"; cat; } | PATH="$PWD/bin" "$XTASK" hook pre-push
"#,
    );
    let out = Command::new("/usr/bin/git")
        .env_clear()
        .current_dir(root)
        .env("HOME", root)
        .env("PATH", "/usr/bin:/bin")
        .env("XTASK", XTASK)
        .env("GIT_ALLOW_PROTOCOL", "file")
        .env("CAREERBREW_HOME", root.join("data"))
        .env("CAREERBREW_ENCRYPT", "off")
        .env("CAREERBREW_PUBLIC_ROOT", &repo.base)
        .env("RANGE", "0")
        .env("RECENT", "0")
        .args([
            "-c",
            "core.hooksPath=.git/hooks",
            "push",
            "--dry-run",
            "origin",
            "main",
            "topic",
            "v1",
            "HEAD~1:refs/heads/revision",
        ])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        fs::read_to_string(root.join("calls"))
            .unwrap()
            .lines()
            .count(),
        5
    );
    assert!(git(remote.path(), &["for-each-ref"]).is_empty());
}

#[test]
fn fallback_runs_both_scans_once_even_with_shell_tracing() {
    let repo = Fixture::new();
    let root = repo.dir.path();
    fs::write(root.join("trace"), "set -x\n").unwrap();
    executable(
        &root.join("scripts/leak-check.sh"),
        "#!/bin/sh\necho scan >>privacy-calls\n",
    );
    let rows = format!(
        "HEAD {} refs/heads/topic {}\n",
        "1".repeat(40),
        "0".repeat(40)
    );
    let (out, calls) = repo.run(false, Some(&rows), "TRACE");
    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        fs::read_to_string(root.join("privacy-calls")).unwrap(),
        "scan\n"
    );
    assert_eq!(calls.lines().count(), 1);
    assert!(calls.ends_with("--log-opts=-20\n"));
}

#[test]
fn installed_lefthook_checks_eight_local_push_shapes() {
    let Some(tool) = std::env::split_paths(&std::env::var_os("PATH").unwrap())
        .map(|dir| dir.join("lefthook"))
        .find(|p| p.is_file())
    else {
        eprintln!("Lefthook unavailable, as in the optional installation test");
        return;
    };
    let repo = Fixture::new();
    let root = repo.dir.path();
    let remote = tempfile::tempdir().unwrap();
    git(remote.path(), &["init", "--bare", "-q", "-b", "main"]);
    git(
        root,
        &["remote", "add", "origin", remote.path().to_str().unwrap()],
    );
    fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../lefthook.yml"),
        root.join("lefthook.yml"),
    )
    .unwrap();
    symlink(tool.canonicalize().unwrap(), root.join("bin/lefthook")).unwrap();
    executable(
        &root.join("scripts/leak-check.sh"),
        "#!/bin/sh\necho scan >>privacy-calls\n",
    );
    // Prepare two descendants before installing the actual pre-push hook.
    let next = revision(root, "first", &[&repo.base]);
    let last = revision(root, "second", &[&next]);
    git(root, &["branch", "one", &next]);
    git(root, &["branch", "two", &next]);
    git(root, &["tag", "-a", "v1", "-m", "synthetic", &next]);
    let run = |program: &str, args: &[&str]| {
        let log = root.join("hook-output");
        let mut child = Command::new(program)
            .env_clear()
            .current_dir(root)
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin", root.join("bin").display()),
            )
            .env("HOME", root)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_ALLOW_PROTOCOL", "file")
            .env("CAREERBREW_PUBLIC_ROOT", &repo.base)
            .env("RECENT", "0")
            .env("RANGE", "0")
            .args(args)
            .stdout(fs::File::create(&log).unwrap())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        if child
            .wait_timeout(std::time::Duration::from_secs(20))
            .unwrap()
            .is_none()
        {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("local hook test timed out: {args:?}");
        }
        let out = child.wait_with_output().unwrap();
        assert!(
            out.status.success(),
            "{args:?}: {out:?} {}",
            fs::read_to_string(log).unwrap()
        );
    };
    run("lefthook", &["install"]);
    let push = |refs: &[&str]| {
        run("git", &[&["push", "-q", "origin"][..], refs].concat());
        assert!(!root.join("gate-ran").exists());
    };
    push(&["main"]);
    push(&["main"]);
    run("git", &["update-ref", "refs/heads/main", &next]);
    push(&["main"]);
    push(&["HEAD~1:refs/heads/revision"]);
    push(&["one", "two"]);
    push(&["v1"]);
    push(&[":refs/heads/one"]);
    fs::copy(
        root.join("hooks/pre-push"),
        root.join(".git/hooks/pre-push"),
    )
    .unwrap();
    run("git", &["update-ref", "refs/heads/main", &last]);
    push(&["main"]);
    assert_eq!(
        fs::read_to_string(root.join("privacy-calls")).unwrap(),
        "scan\n".repeat(8)
    );
}
