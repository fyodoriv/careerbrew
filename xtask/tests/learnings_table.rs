//! Differential controls for `cargo xtask learnings-table` (rust-27b slice
//! 5). Each test builds a synthetic temp repo and compares the native
//! command's stdout, stderr and exit code, in both the table mode and
//! `--check`, with what the retired `scripts/learnings-table.py` printed on
//! the same repo (`fixtures/oracle/learnings_table.json`).
#[path = "support/oracle.rs"]
mod oracle;
use std::path::Path;
use std::process::{Command, Output};

const XTASK: &str = env!("CARGO_BIN_EXE_careerbrew-xtask");

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap()
}

fn write(dir: &Path, rel: &str, text: &str) {
    let path = dir.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn repo() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

fn learning(dir: &Path, name: &str, text: &str) {
    write(dir, &format!("docs/learnings/{name}"), text);
}

const GOOD: &str =
    "# A change\n\n## Predicted\n\nfast\n\n## Observed\n\nfaster\n\n## Lesson\n\nmeasure\n";

fn native(dir: &Path, check: bool) -> Output {
    let mut cmd = Command::new(XTASK);
    cmd.arg("learnings-table").arg("--repo").arg(dir);
    if check {
        cmd.arg("--check");
    }
    cmd.output().unwrap()
}

/// Both modes agree on stdout, stderr and exit code; returns the `--check` run.
fn same(dir: &Path) -> Output {
    for check in [false, true] {
        let p = oracle::expected("learnings_table", dir);
        let n = native(dir, check);
        assert_eq!(
            String::from_utf8_lossy(&n.stdout),
            String::from_utf8_lossy(&p.stdout),
            "stdout (check={check})"
        );
        assert_eq!(
            String::from_utf8_lossy(&n.stderr),
            String::from_utf8_lossy(&p.stderr),
            "stderr (check={check})"
        );
        assert_eq!(n.status.code(), p.status.code(), "exit (check={check})");
    }
    native(dir, true)
}

fn text(out: &Output) -> String {
    String::from_utf8(out.stdout.clone()).unwrap()
}

#[test]
fn no_folder_and_no_index_print_an_empty_table() {
    let dir = repo();
    let out = same(dir.path());
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(text(&out), "learnings: 0 learning file(s), 0 problem(s)\n");
}

#[test]
fn valid_files_sort_newest_first_then_by_name() {
    let dir = repo();
    learning(dir.path(), "2026-01-02-b.md", GOOD);
    learning(dir.path(), "2026-01-02-a.md", GOOD);
    learning(dir.path(), "2025-12-31-z-9.md", GOOD);
    learning(dir.path(), "2026-03-01-later.md", GOOD);
    let out = same(dir.path());
    assert_eq!(out.status.code(), Some(0));
    let table = text(&native(dir.path(), false));
    assert!(table.lines().nth(2).unwrap().starts_with("| 2026-03-01 |"));
    assert_eq!(table.lines().count(), 6);
}

#[test]
fn bad_names_and_dates_are_problems() {
    let dir = repo();
    for name in [
        ".DS_Store",
        "2026-01-02-Upper.md",
        "2026-01-02-a--b.md",
        "2026-01-02.md",
        "2026-1-02-a.md",
        "notes.md",
        "2026-01-02-a.txt",
    ] {
        learning(dir.path(), name, GOOD);
    }
    learning(dir.path(), "2026-02-30-feb.md", GOOD);
    learning(dir.path(), "0000-01-01-zero.md", GOOD);
    learning(dir.path(), "2024-02-29-leap.md", GOOD);
    learning(dir.path(), "2023-02-29-noleap.md", GOOD);
    learning(dir.path(), "2026-13-01-month.md", GOOD);
    // Python's `$` also matches before one final newline.
    learning(dir.path(), "2026-01-03-newline.md\n", GOOD);
    let out = same(dir.path());
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out).contains("2026-02-30 is not a date"));
}

#[test]
fn section_rules_match() {
    let dir = repo();
    let cases = [
        (
            "2026-01-01-order.md",
            "# T\n## Observed\nx\n## Predicted\ny\n## Lesson\nz\n",
        ),
        (
            "2026-01-02-dup.md",
            "# T\n## Predicted\nx\n## Predicted\ny\n## Observed\nz\n## Lesson\nw\n",
        ),
        (
            "2026-01-03-unknown.md",
            "# T\n## Predicted\nx\n##  Extra  \ny\n## Observed\nz\n## Lesson\nw\n",
        ),
        (
            "2026-01-04-empty.md",
            "# T\n## Predicted\n\n   \n## Observed\nz\n## Lesson\nw\n",
        ),
        (
            "2026-01-05-outside.md",
            "intro\n# T\n## Predicted\nx\n## Observed\nz\n## Lesson\nw\n",
        ),
        (
            "2026-01-06-notitle.md",
            "## Predicted\nx\n## Observed\nz\n## Lesson\nw\n",
        ),
        (
            "2026-01-07-blanktitle.md",
            "#  \n# Real\n## Predicted\nx\n## Observed\nz\n## Lesson\nw\n",
        ),
        (
            "2026-01-08-missing.md",
            "# T\n## Predicted\nx\n## Lesson\nw\n",
        ),
        (
            "2026-01-09-second.md",
            "# T\n# Again\n## Predicted\nx\n## Observed\nz\n## Lesson\nw\n",
        ),
        ("2026-01-10-empty-file.md", ""),
    ];
    for (name, body) in cases {
        learning(dir.path(), name, body);
    }
    let out = same(dir.path());
    assert_eq!(out.status.code(), Some(1));
}

#[test]
fn pipes_whitespace_and_line_breaks_match_python() {
    let dir = repo();
    learning(
        dir.path(),
        "2026-02-01-pipes.md",
        "# a | b \\| c\n## Predicted\n`x|y` and \\|\n## Observed\n\u{a0} spaced \u{3000}\n\n  second\u{1c}\n## Lesson\nlast|\n",
    );
    learning(
        dir.path(),
        "2026-02-02-breaks.md",
        "# Crlf\r\n## Predicted\r\nx\ry\u{2028}z\u{85}w\n## Observed\u{0b}o\u{0c}p\n## Lesson\nl\u{1d}m\u{1e}n\u{2029}q",
    );
    learning(
        dir.path(),
        "2026-02-03-unicode.md",
        "# Ünïcode ✓ 🙂\n## Predicted\n\u{1f}tab\u{1f}\n## Observed\n\u{feff}bom\n## Lesson\nok\n",
    );
    let out = same(dir.path());
    assert_eq!(out.status.code(), Some(0));
}

#[test]
fn stray_index_rows_are_problems_and_headers_are_not() {
    let dir = repo();
    learning(dir.path(), "2026-01-01-ok.md", GOOD);
    let long = format!("| 2026-01-01 | {} | p | o | l |", "é".repeat(80));
    write(
        dir.path(),
        "docs/learnings.md",
        &format!(
            "# Learnings\n| Date | Change |\n|---|---|\n|  - | x |\n|\u{a0}Date\u{3000}| y |\n| 2026-01-01 | row | p | o | l |\n{long}\n|Dates| z |\n"
        ),
    );
    let out = same(dir.path());
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(text(&out).matches("a table row").count(), 3);
}

#[test]
fn an_unreadable_learning_fails_with_the_same_stdout_and_exit() {
    let dir = repo();
    learning(dir.path(), "2026-01-01-ok.md", GOOD);
    // Not UTF-8. The folder and the name are joined here, so no literal
    // path names a file the public release tree leaves out (surface S21).
    let bad = dir
        .path()
        .join("docs")
        .join("learnings")
        .join("2026-01-02-bad.md");
    std::fs::write(bad, b"# \xff\n").unwrap();
    for check in [false, true] {
        let p = oracle::expected("learnings_table", dir.path());
        let n = native(dir.path(), check);
        // Python printed a traceback; the native command a short line.
        assert_eq!(n.stdout, p.stdout);
        assert_eq!(n.status.code(), p.status.code());
        assert_eq!(n.status.code(), Some(1));
        assert!(!n.stderr.is_empty());
    }
}

#[test]
fn a_wrong_argument_is_a_usage_error() {
    let out = Command::new(XTASK)
        .args(["learnings-table", "--split"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
}

#[test]
fn unicode_decimal_dates_fail_as_dates_not_as_slugs() {
    let dir = repo();
    learning(dir.path(), "２０２６-01-01-title.md", GOOD);
    learning(dir.path(), "2026-٠١-01-title.md", GOOD);
    let out = same(dir.path());
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(text(&out).matches("is not a date").count(), 2);
}

// The controls of the retired tests/unit/test_learnings_table.py.

fn shaped(predicted: &str, observed: &str, lesson: &str) -> String {
    format!("# x\n\n## Predicted\n\n{predicted}\n\n## Observed\n\n{observed}\n\n## Lesson\n\n{lesson}\n")
}

fn with_page() -> tempfile::TempDir {
    let dir = repo();
    write(
        dir.path(),
        "docs/learnings.md",
        "# Learnings\n\nOne file per change in learnings/.\n",
    );
    std::fs::create_dir_all(dir.path().join("docs/learnings")).unwrap();
    dir
}

fn rows(out: &Output) -> Vec<String> {
    text(out)
        .lines()
        .filter(|l| l.starts_with('|'))
        .skip(2)
        .map(String::from)
        .collect()
}

#[test]
fn each_broken_shape_fails_the_check_and_stays_out_of_the_table() {
    let good = shaped("0 → 1", "1", "keep it");
    let cases = [
        ("notes.md", good.clone(), "name it <YYYY-MM-DD>-<slug>.md"),
        ("2026-10-23-Upper.md", good.clone(), "name it"),
        ("2026-13-40-bad-date.md", good.clone(), "is not a date"),
        (
            "2026-10-23-no-title.md",
            good.splitn(3, '\n').nth(2).unwrap().to_string(),
            "no '# <what changed>'",
        ),
        (
            "2026-10-23-missing.md",
            good.split("## Lesson").next().unwrap().to_string(),
            "needs the sections",
        ),
        (
            "2026-10-23-order.md",
            "# x\n\n## Observed\n\n1\n\n## Predicted\n\n0\n\n## Lesson\n\nl\n".to_string(),
            "in that order",
        ),
        (
            "2026-10-23-empty.md",
            shaped("0 → 1", "", "keep it"),
            "'## Observed' is empty",
        ),
        (
            "2026-10-23-extra.md",
            format!("{good}\n## Notes\n\nmore\n"),
            "unexpected heading",
        ),
        (
            "2026-10-23-stray.md",
            format!("intro\n\n{good}"),
            "text outside a section",
        ),
    ];
    for (name, body, says) in cases {
        let dir = with_page();
        learning(dir.path(), name, &body);
        let out = same(dir.path());
        assert_eq!(out.status.code(), Some(1), "{name}");
        assert!(text(&out).contains(says), "{name}: {}", text(&out));
        assert!(rows(&native(dir.path(), false)).is_empty(), "{name}");
    }
}

#[test]
fn a_diff3_marker_keeps_its_row_at_five_cells() {
    let dir = with_page();
    let lesson = "strip the diff3 `|||||||` line";
    learning(
        dir.path(),
        "2026-10-23-pipes.md",
        &shaped("0 → 1", "1", lesson),
    );
    assert_eq!(same(dir.path()).status.code(), Some(0));
    let [row] = rows(&native(dir.path(), false)).try_into().unwrap();
    assert!(row.contains("`\\|\\|\\|\\|\\|\\|\\|`"), "{row}");
}

fn git(dir: &Path, args: &[&str]) -> Output {
    Command::new("git")
        .args([
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.com",
        ])
        .args(args)
        .current_dir(dir)
        .env_remove("GIT_DIR")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_WORK_TREE")
        .output()
        .unwrap()
}

/// One file per learning: two pull requests that each add one merge
/// cleanly, while two rows appended to one shared table conflict.
#[test]
fn per_file_learnings_merge_and_a_shared_table_conflicts() {
    let dir = with_page();
    let repo = dir.path();
    let ok = |out: Output| assert!(out.status.success(), "{out:?}");
    ok(git(repo, &["init", "-q", "-b", "main"]));
    ok(git(repo, &["add", "-A"]));
    ok(git(repo, &["commit", "-qm", "main"]));
    for branch in ["alpha", "beta"] {
        ok(git(repo, &["switch", "-q", "-c", branch, "main"]));
        let body = shaped("0 → 1", "1", &format!("synthetic change {branch}"));
        learning(repo, &format!("2026-10-23-{branch}.md"), &body);
        assert_eq!(native(repo, true).status.code(), Some(0));
        ok(git(repo, &["add", "-A"]));
        ok(git(repo, &["commit", "-qm", branch]));
    }
    let merged = git(repo, &["merge-tree", "--write-tree", "alpha", "beta"]);
    assert!(merged.status.success(), "{merged:?}");
    let tree = text(&merged);
    let listed = git(
        repo,
        &[
            "ls-tree",
            "-r",
            "--name-only",
            tree.trim(),
            "docs/learnings",
        ],
    );
    let files = text(&listed);
    for branch in ["alpha", "beta"] {
        assert!(
            files.contains(&format!("2026-10-23-{branch}.md")),
            "{files}"
        );
    }

    let shared = tempfile::tempdir().unwrap();
    let repo = shared.path();
    write(
        repo,
        "log.md",
        "| Date | Change |\n|---|---|\n| 2026-10-22 | old |\n",
    );
    ok(git(repo, &["init", "-q", "-b", "main"]));
    ok(git(repo, &["add", "-A"]));
    ok(git(repo, &["commit", "-qm", "main"]));
    for branch in ["alpha", "beta"] {
        ok(git(repo, &["switch", "-q", "-c", branch, "main"]));
        let old = std::fs::read_to_string(repo.join("log.md")).unwrap();
        write(repo, "log.md", &format!("{old}| 2026-10-23 | {branch} |\n"));
        ok(git(repo, &["commit", "-qam", branch]));
    }
    let conflict = git(repo, &["merge-tree", "--write-tree", "alpha", "beta"]);
    assert_eq!(conflict.status.code(), Some(1));
    assert!(text(&conflict).contains("CONFLICT"));
}

#[test]
fn the_gate_runs_the_native_learnings_check_and_the_repository_passes() {
    let gate = std::fs::read_to_string(root().join("scripts/check.sh")).unwrap();
    assert!(gate.contains("step learnings cargo xtask learnings-table --check"));
    assert_eq!(native(root(), true).status.code(), Some(0));
}
