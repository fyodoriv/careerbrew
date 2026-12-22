//! `cargo xtask python-growth` on synthetic repos (issue #1392).

use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

const XTASK: &str = env!("CARGO_BIN_EXE_careerbrew-xtask");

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

fn lines(count: usize) -> String {
    "x = 1\n".repeat(count)
}

/// Write `count` lines to `path` and commit them.
fn commit(root: &Path, path: &str, count: usize, subject: &str) -> String {
    let file = root.join(path);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, lines(count)).unwrap();
    git(root, &["add", "-A"]);
    git(root, &["commit", "-q", "-m", subject]);
    git(root, &["rev-parse", "HEAD"])
}

/// A repo whose main holds 100 lines of product Python.
fn repo() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "-q", "-b", "main"]);
    commit(root, "src/app/base.py", 100, "feat: base");
    git(root, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
    git(root, &["checkout", "-q", "-b", "work"]);
    dir
}

fn branch(root: &Path, name: &str) {
    git(root, &["checkout", "-q", "-b", name, "main"]);
}

fn merge(root: &Path, name: &str, subject: &str) {
    git(root, &["merge", "-q", "--no-ff", "-m", subject, name]);
}

fn check(root: &Path, number: u64, title: &str, head_ref: &str) -> Output {
    let event = root.join(".git/event.json");
    let head = git(root, &["rev-parse", "HEAD"]);
    let body = serde_json::json!({"pull_request": {
        "number": number, "title": title, "head": {"ref": head_ref, "sha": head}}});
    fs::write(&event, body.to_string()).unwrap();
    Command::new(XTASK)
        .arg("python-growth")
        .current_dir(root)
        .env("GITHUB_EVENT_NAME", "pull_request")
        .env("GITHUB_EVENT_PATH", event)
        .output()
        .unwrap()
}

fn said(out: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

fn passes(out: &Output) {
    assert!(out.status.success(), "{}", said(out));
}

fn fails(out: &Output, with: &str) {
    assert_eq!(out.status.code(), Some(1), "{}", said(out));
    assert!(said(out).contains(with), "{}", said(out));
}

#[test]
fn a_feature_with_new_python_fails_and_says_what_to_do() {
    let dir = repo();
    let root = dir.path();
    commit(root, "src/app/new.py", 3, "feat: new thing");
    let out = check(root, 2000, "feat: new thing", "work");
    fails(&out, "adds 3 net lines of product Python and is not a fix");
    assert!(said(&out).contains("Write it in Rust or TypeScript, or make it a fix"));
    assert!(said(&out).contains("product Python lines (*.py outside tests/): 103"));
}

#[test]
fn a_feature_in_rust_passes() {
    let dir = repo();
    let root = dir.path();
    commit(root, "crates/app/src/new.rs", 500, "feat: new thing");
    commit(root, "tests/unit/test_new.py", 500, "test: cover it");
    let out = check(root, 2000, "feat: new thing", "work");
    passes(&out);
    assert!(said(&out).contains("by +0 net lines"));
}

#[test]
fn a_small_fix_passes_and_151_lines_do_not() {
    let dir = repo();
    let root = dir.path();
    commit(root, "src/app/fix.py", 150, "fix: a thing");
    passes(&check(root, 2000, "fix(app): a thing", "work"));
    passes(&check(root, 2000, "security: a thing", "work"));
    commit(root, "src/app/more.py", 1, "fix: more");
    fails(
        &check(root, 2000, "fix: a thing", "work"),
        "adds 151 net lines of product Python; the limit is 150. Split it",
    );
}

#[test]
fn a_pure_move_and_a_deletion_pass() {
    let dir = repo();
    let root = dir.path();
    git(root, &["mv", "src/app/base.py", "src/app/moved.py"]);
    git(root, &["commit", "-q", "-m", "refactor: move"]);
    passes(&check(root, 2000, "refactor: move", "work"));
    commit(root, "src/app/moved.py", 40, "refactor: delete most");
    let out = check(root, 2000, "refactor: delete most", "work");
    passes(&out);
    assert!(said(&out).contains("by -60 net lines"));
}

#[test]
fn a_train_passes_when_each_member_passes_and_shows_its_total() {
    let dir = repo();
    let root = dir.path();
    for (name, size) in [("one", 100), ("two", 120)] {
        branch(root, name);
        commit(root, &format!("src/app/{name}.py"), size, "fix: a bug");
        commit(root, &format!("docs/{name}.md"), 1, "docs: say it");
    }
    branch(root, "train/a");
    merge(root, "one", "chore: merge #2001 into the train");
    merge(root, "two", "chore: merge #2002 into the train");
    let out = check(root, 2100, "chore: merge train A", "train/a");
    passes(&out);
    assert!(said(&out).contains("the whole train: +220 net lines"));
}

#[test]
fn a_train_with_a_feature_member_or_a_large_member_fails() {
    let dir = repo();
    let root = dir.path();
    branch(root, "one");
    commit(root, "src/app/one.py", 5, "feat: new thing");
    branch(root, "two");
    commit(root, "src/app/two.py", 151, "fix: a large bug");
    branch(root, "train/a");
    merge(root, "one", "chore: merge #2001 into the train");
    merge(root, "two", "chore: merge #2002 into the train");
    let out = check(root, 2100, "chore: merge train A", "train/a");
    fails(&out, "adds 5 net lines of product Python and is not a fix");
    assert!(said(&out).contains("adds 151 net lines"), "{}", said(&out));
}

#[test]
fn a_train_commit_that_adds_a_feature_fails() {
    let dir = repo();
    let root = dir.path();
    branch(root, "one");
    commit(root, "docs/one.md", 1, "docs: say it");
    branch(root, "train/a");
    merge(root, "one", "chore: merge #2001 into the train");
    commit(root, "src/app/own.py", 4, "feat: slipped in");
    fails(
        &check(root, 2100, "chore: merge train A", "train/a"),
        "feat: slipped in",
    );
}

/// A train whose member adds no Python and whose merge adds one line to `base.py`.
fn train_with_a_merged_line() -> tempfile::TempDir {
    let dir = repo();
    let root = dir.path();
    git(root, &["checkout", "-q", "main"]);
    commit(root, "src/app/other.py", 10, "feat: another file");
    git(root, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
    git(root, &["checkout", "-q", "work"]);
    commit(root, "crates/x/lib.rs", 5, "feat: member in Rust");
    branch(root, "train/a");
    git(root, &["merge", "-q", "--no-ff", "--no-commit", "work"]);
    commit(
        root,
        "src/app/base.py",
        101,
        "chore: merge #2001 into the train",
    );
    dir
}

#[test]
fn a_move_by_the_train_does_not_hide_a_line_from_a_merge() {
    let dir = train_with_a_merged_line();
    let root = dir.path();
    fs::write(root.join("src/app/base.py"), lines(99)).unwrap();
    commit(root, "src/app/other.py", 12, "chore: move two lines");
    fails(
        &check(root, 2100, "chore: merge train A", "train/a"),
        "the train's own commits together adds 1 net lines of product Python and is not a fix",
    );
}

#[test]
fn a_line_from_a_merge_fails_until_a_train_commit_takes_it_away() {
    let dir = train_with_a_merged_line();
    let root = dir.path();
    let judge = || check(root, 2100, "chore: merge train A", "train/a");
    let why = "the train's merge resolutions adds 1 net lines of product Python";
    fails(&judge(), why);
    commit(root, "src/app/other.py", 9, "chore: shorten another file");
    fails(&judge(), why);
    commit(root, "src/app/base.py", 100, "fix: take the line away");
    let out = judge();
    passes(&out);
    assert!(said(&out).contains("the whole train: -1 net lines"));
    // That deletion is used up: it makes no room for a larger fix in another file.
    commit(root, "src/app/other.py", 161, "fix: other file");
    fails(&judge(), "a fix that adds 151 net lines");
}

#[test]
fn a_train_name_without_a_merged_member_is_judged_by_its_title() {
    let dir = repo();
    let root = dir.path();
    branch(root, "train/x");
    commit(root, "src/app/one.py", 100, "fix: one half");
    commit(root, "src/app/two.py", 10, "fix: other half");
    fails(
        &check(root, 2100, "feat: new thing", "train/x"),
        "not a fix",
    );
    // A merge of main brings no member.
    git(root, &["checkout", "-q", "main"]);
    commit(root, "docs/later.md", 1, "docs: later");
    git(root, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
    git(root, &["checkout", "-q", "train/x"]);
    merge(root, "main", "chore: merge main");
    let out = check(root, 2100, "feat: merge train x", "train/x");
    fails(&out, "not a fix");
    assert!(said(&out).contains("must merge main"), "{}", said(&out));
}

/// Commit the allowed list on main: one row for #1390.
fn allow(root: &Path, first: &str, lines: i64, until: &str) {
    git(root, &["checkout", "-q", "main"]);
    let file = root.join("config/python-growth-allowed.csv");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    let row = format!("# comment\n1390,{first},{lines},{until},old change\n");
    fs::write(file, row).unwrap();
    git(root, &["add", "-A"]);
    git(root, &["commit", "-q", "-m", "chore: list"]);
    git(root, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
}

/// An old feature of 300 lines on branch `old`, which then merges main's list row.
fn old_change(root: &Path, lines: i64, until: &str) {
    branch(root, "old");
    let first = commit(root, "src/app/old.py", 300, "feat: old thing");
    allow(root, &first, lines, until);
    git(root, &["checkout", "-q", "old"]);
    merge(root, "main", "chore: merge main");
}

#[test]
fn an_allowed_old_pull_request_passes_alone_and_in_a_train() {
    let dir = repo();
    let root = dir.path();
    old_change(root, 300, "2999-01-01");
    passes(&check(root, 1390, "feat: old thing", "old"));
    branch(root, "train/a");
    merge(root, "old", "chore: merge #1390 into the train");
    let out = check(root, 2100, "chore: merge train A", "train/a");
    passes(&out);
    assert!(said(&out).contains("train member #1390: +300 lines, allowed"));
}

#[test]
fn a_row_ends_at_its_line_limit_and_its_last_day() {
    for (lines, until, why) in [
        (299, "2999-01-01", "allows 299 net lines, not 300"),
        (300, "2000-01-01", "ended on 2000-01-01"),
    ] {
        let dir = repo();
        let root = dir.path();
        old_change(root, lines, until);
        fails(&check(root, 1390, "feat: old thing", "old"), why);
        branch(root, "train/a");
        merge(root, "old", "chore: merge #1390 into the train");
        fails(&check(root, 2100, "chore: merge train A", "train/a"), why);
    }
}

#[test]
fn a_pull_request_cannot_allow_itself() {
    let dir = repo();
    let root = dir.path();
    let first = commit(root, "src/app/new.py", 3, "feat: new thing");
    fs::create_dir_all(root.join("config")).unwrap();
    fs::write(
        root.join("config/python-growth-allowed.csv"),
        format!("1390,{first},999,2999-01-01,mine\n"),
    )
    .unwrap();
    git(root, &["add", "-A"]);
    git(root, &["commit", "-q", "-m", "feat: allow myself"]);
    fails(&check(root, 1390, "feat: new thing", "work"), "not a fix");
}

#[test]
fn a_new_pull_request_that_copies_an_allowed_number_fails() {
    let dir = repo();
    let root = dir.path();
    old_change(root, 999, "2999-01-01");
    branch(root, "new");
    commit(root, "src/app/new.py", 3, "feat: new thing (#1390)");
    fails(
        &check(root, 2000, "feat: new thing (#1390)", "new"),
        "not a fix",
    );
    // The number alone is not enough either: the pinned commit is missing.
    fails(&check(root, 1390, "feat: new thing", "new"), "not a fix");
    branch(root, "train/a");
    merge(root, "new", "chore: merge #1390 into the train");
    fails(
        &check(root, 2100, "chore: merge train A", "train/a"),
        "not a fix",
    );
}

#[test]
fn python_outside_src_counts_and_python_in_tests_does_not() {
    let dir = repo();
    let root = dir.path();
    commit(root, "tests/unit/test_new.py", 500, "test: cover it");
    passes(&check(root, 2000, "feat: new thing", "work"));
    commit(root, "scripts/feature.py", 2, "feat: in scripts");
    commit(root, "tool.py", 1, "feat: at the root");
    fails(
        &check(root, 2000, "feat: new thing", "work"),
        "adds 3 net lines",
    );
}

#[test]
fn a_missing_base_says_to_fetch_main() {
    let dir = repo();
    let root = dir.path();
    git(root, &["update-ref", "-d", "refs/remotes/origin/main"]);
    let out = check(root, 2000, "feat: new thing", "work");
    fails(&out, "git fetch origin main");
    assert!(said(&out).contains("fetch-depth: 0"), "{}", said(&out));
    assert!(!said(&out).contains("Write it in Rust"), "{}", said(&out));
}

#[test]
fn a_run_without_a_pull_request_only_prints_the_count() {
    let dir = repo();
    let out = Command::new(XTASK)
        .arg("python-growth")
        .current_dir(dir.path())
        .env("GITHUB_EVENT_NAME", "push")
        .output()
        .unwrap();
    passes(&out);
    assert!(said(&out).contains("product Python lines (*.py outside tests/): 100"));
}

#[test]
fn a_pull_request_that_cannot_be_read_fails() {
    let dir = repo();
    let out = Command::new(XTASK)
        .arg("python-growth")
        .current_dir(dir.path())
        .env("GITHUB_EVENT_NAME", "pull_request")
        .env_remove("GITHUB_EVENT_PATH")
        .output()
        .unwrap();
    fails(&out, "cannot read the event file");
}
