//! A synthetic pattern and a temporary Git history per test.
#[path = "support/release_oracle.rs"]
mod reference;
use serde_json::{json, Value};
use std::{
    env, fs,
    io::Write,
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Command, Output, Stdio},
};

const TOOL: &str = env!("CARGO_BIN_EXE_release-tree");
const ORACLE: &str = r#"
import json,runpy,sys
m=runpy.run_path(sys.argv[1])
t=m['Tree'](sys.argv[2])
assert not t.problem
m['s1'].__globals__.update(PATTERN=sys.stdin.read(),PATTERN_FILE='yes')
result=m['s1'](t)
print(json.dumps({'S1': result},separators=(',',':')))
sys.exit(int(result[0]!='pass'))
"#;

fn command(root: &Path, tool: &Path) -> Command {
    let mut cmd = Command::new(tool);
    cmd.current_dir(root)
        .env_clear()
        .env("HOME", root)
        .env("PATH", env::var_os("PATH").unwrap())
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1");
    cmd
}

fn git(root: &Path, args: &[&str]) {
    let out = command(root, Path::new("git"))
        .args([
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=test@example.invalid",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "{args:?}");
}

fn fixture() -> tempfile::TempDir {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    git(root, &["init", "-q", "--template="]);
    fs::create_dir(root.join("config")).unwrap();
    fs::create_dir(root.join("omit")).unwrap();
    fs::write(root.join("config/public-release-exclude.txt"), "omit/\n").unwrap();
    fs::write(root.join("omit/probe47"), "probe47\n").unwrap();
    fs::write(root.join("unchanged"), b"\0probe47\n").unwrap();
    git(root, &["add", "--", "config", "omit", "unchanged"]);
    git(root, &["commit", "-qm", "baseline"]);
    fs::write(
        root.join("path:probe47\nnotes"),
        "PROBE47 probe47\nnone\nprobe47\n",
    )
    .unwrap();
    git(root, &["add", "--", "path:probe47\nnotes"]);
    git(
        root,
        &["commit", "-qm", "probe47 probe47\n\nanother PROBE47"],
    );
    tmp
}

fn feed(mut cmd: Command, pattern: &str) -> Output {
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(pattern.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

fn native(root: &Path, rev: &str) -> Command {
    let mut cmd = command(root, Path::new(TOOL));
    cmd.args(["--pattern-check", "--tree", rev]);
    cmd
}

fn compare(root: &Path, rev: &str, pattern: &str, code: i32) -> Value {
    let python = reference::answer(root, &["--pattern-check", "--tree", rev, pattern], || {
        let base = reference::pinned();
        let mut cmd = command(root, &base.join(".venv/bin/python"));
        cmd.args(["-IB", "-c", ORACLE])
            .arg(base.join("scripts/public-readiness.py"))
            .arg(rev);
        feed(cmd, pattern)
    });
    let rust = feed(native(root, rev), pattern);
    assert_eq!(
        python.status.code(),
        Some(code),
        "{}",
        String::from_utf8_lossy(&python.stderr)
    );
    assert_eq!(
        rust.status.code(),
        Some(code),
        "{}",
        String::from_utf8_lossy(&rust.stdout)
    );
    assert!(rust.stderr.is_empty());
    assert_eq!(
        String::from_utf8_lossy(&rust.stdout),
        String::from_utf8_lossy(&python.stdout)
    );
    serde_json::from_slice(&rust.stdout).unwrap()
}

#[test]
#[should_panic(expected = "stale release fixture, record again")]
fn a_changed_file_invalidates_the_same_symbolic_arguments() {
    let dir = fixture();
    let root = dir.path();
    let args = &["--tree", "HEAD"];
    let saved = serde_json::json!({"start": reference::signature(root, args, &[], "")});
    fs::write(root.join("unchanged"), b"\0probe48\n").unwrap();
    reference::check_start(&saved, &reference::signature(root, args, &[], ""));
}

#[test]
#[should_panic(expected = "stale release arguments")]
fn a_changed_revision_invalidates_the_record() {
    let saved = serde_json::json!({"args":["--tree", "HEAD"]});
    reference::check_args(&saved, &["--tree", "HEAD~1"]);
}

#[test]
fn count_lines_in_selected_text_names_and_commit() {
    let tmp = fixture();
    let root = tmp.path();
    let term = " probe[4]7|otherword \n";
    assert_eq!(
        compare(root, "HEAD~1", term, 0)["S1"],
        json!(["pass", 0, ""])
    );
    fs::write(root.join("path:probe47\nnotes"), "edited").unwrap();
    assert_eq!(compare(root, "HEAD", term, 1)["S1"], json!(["fail", 5, ""]));
    assert_eq!(compare(root, "HEAD", "another", 1)["S1"][1], 1);
    assert_eq!(compare(root, "HEAD", "^notes$", 1)["S1"][1], 1);
}

#[test]
fn refuse_empty_multiline_and_malformed_input() {
    let tmp = fixture();
    for (pattern, state) in [
        ("", "fail"),
        ("  \n", "fail"),
        ("one\ntwo", "error"),
        ("(unclosed", "error"),
    ] {
        assert_eq!(compare(tmp.path(), "HEAD", pattern, 1)["S1"][0], state);
    }
    let out = native(tmp.path(), "HEAD")
        .args(["--write-release-tree", "copy"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(!tmp.path().join("copy").exists());
}

#[test]
fn only_the_pipe_carries_the_pattern() {
    let tmp = fixture();
    let root = tmp.path();
    let bin = root.join("bin");
    fs::create_dir(&bin).unwrap();
    let path = env::var_os("PATH").unwrap();
    for tool in ["git", "grep"] {
        let wrapper = bin.join(tool);
        fs::write(
            &wrapper,
            r#"#!/bin/sh
case "$*" in *probe47*) echo leaked > disclosure ;; esac
if env | /usr/bin/grep -q probe47; then echo leaked > disclosure; fi
echo call >> calls
PATH="$FIXTURE_PATH"
exec "${0##*/}" "$@"
"#,
        )
        .unwrap();
        fs::set_permissions(wrapper, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let mut cmd = native(root, "HEAD");
    let search = env::join_paths(std::iter::once(bin).chain(env::split_paths(&path))).unwrap();
    cmd.env("PATH", search)
        .env("FIXTURE_PATH", path)
        .env("PUBLIC_READINESS_PATTERN", "probe47")
        .env(concat!("OSS_READINESS_", "INTERNAL_PATTERN"), "probe47");
    let out = feed(cmd, "probe47");
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(out.stdout, b"{\"S1\":[\"fail\",5,\"\"]}\n");
    assert!(out.stderr.is_empty());
    assert!(
        fs::read_to_string(root.join("calls"))
            .unwrap()
            .lines()
            .count()
            >= 7
    );
    assert!(!root.join("disclosure").exists());
}
