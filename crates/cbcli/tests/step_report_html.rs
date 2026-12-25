//! `__report-html`, the run page of `scripts/report-html.sh` and
//! `scripts/checkup.sh`, with no uv and no Python. Synthetic data only.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::{json, Value};

const BIN: &str = env!("CARGO_BIN_EXE_careerbrew-native");

struct Home {
    dir: tempfile::TempDir,
}

impl Home {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("data")).unwrap();
        std::fs::write(dir.path().join("data/.plaintext"), "").unwrap();
        Self { dir }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn write(&self, name: &str, text: &str) {
        let path = self.path(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.path(name)).unwrap()
    }

    /// `PATH` holds the system tools only: no uv.
    fn env(&self, command: &mut Command) {
        command
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", self.path("home"))
            .env("CAREERBREW_HOME", self.path("data"))
            .env("CAREERBREW_EVENTS", "on")
            .env("CAREERBREW_NOW", "2026-03-02T09:00:00+00:00")
            .env("TZ", "UTC")
            .env("DO_NOT_TRACK", "1");
    }

    fn run(&self, args: &[&str]) -> Output {
        let mut command = Command::new(BIN);
        self.env(&mut command);
        command
            .current_dir(self.dir.path())
            .arg("__report-html")
            .args(args)
            .output()
            .unwrap()
    }

    /// One section log as `scripts/checkup.sh` writes it.
    fn section(&self, n: u32, id: &str, code: i32, log: &str) {
        let base = format!("logs/{n:02}-{id}");
        self.write(&format!("{base}.title"), &format!("Section {id}\n"));
        self.write(&format!("{base}.cmd"), &format!("scripts/{id}.sh\n"));
        self.write(&format!("{base}.log"), log);
        self.write(&format!("{base}.rc"), &format!("{code}\n"));
    }

    fn summary(&self) -> Value {
        serde_json::from_str(&self.read("data/out/reports/latest.json")).unwrap()
    }
}

fn said(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn labels(summary: &Value, kind: &str) -> Vec<String> {
    summary[kind]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["label"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn a_log_file_renders_its_blockers_and_next_steps() {
    let home = Home::new();
    home.write(
        "run.log",
        "== build <one>\nok\n\u{1b}[31mFAIL\u{1b}[0m it broke\n-> run `make build`\n## docs\nall good\ncheckup: needs work\n",
    );
    let output = home.run(&["html", "Run of 2026-03-02", "run.log", "out/page.html"]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(said(&output), "");
    let page = home.read("out/page.html");
    for want in [
        "<title>Run of Mon Mar 2</title>",
        "status-blocked",
        "<strong>Verdict:</strong> needs work",
        "build &lt;one&gt;",
        "<code>make build</code>",
        "all good",
        "Holds the run's own output",
    ] {
        assert!(page.contains(want), "{want}: {page}");
    }
    assert!(!page.contains("\u{1b}"));
    assert!(!home.path("data/out/reports").exists());
}

fn checkup(home: &Home) {
    home.section(
        1,
        "open-prs",
        1,
        "OPEN  #7 synthetic change (branch feat/x)\n      next: merge it\n",
    );
    home.section(2, "health", 1, "ok one\nFAIL two -> fix: scripts/fix.sh\n");
    home.section(3, "gate", 0, "check.sh: lint cached\nall steps passed\n");
    home.section(
        4,
        "open-work",
        0,
        "- branch old: likely landed (90% of its added lines are on main)\n- branch new: 2 commits\n",
    );
    home.section(5, "p0", 0, "- #1 synthetic task\n");
    home.section(6, "audit", 0, "audit -> run it: scripts/audit.sh\n");
}

#[test]
fn a_section_folder_is_kept_as_a_run_page() {
    let home = Home::new();
    checkup(&home);
    let output = home.run(&["html", "careerbrew checkup", "logs", "out/page.html", "1"]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let summary = home.summary();
    assert_eq!(summary["run"], "repo-checkup");
    assert_eq!(summary["status"], "blocked");
    assert_eq!(summary["personal"], json!(false));
    assert_eq!(
        labels(&summary, "blockers"),
        ["1 open pull request(s) to finish first", "Health: two"]
    );
    assert_eq!(
        labels(&summary, "next"),
        [
            "Finish PR #7 (synthetic change): merge it",
            "Continue: branch new: 2 commits",
            "Fix: Health: two",
            "Clean up: branch old: likely landed (90% of its added lines are on main)",
            "P0 task: #1 synthetic task",
            "Monthly requirements audit is due",
        ]
    );
    assert_eq!(
        summary["counts"],
        json!({"blockers": 2, "exit_code": 1, "open_prs": 1, "passed": 4, "sections": 6})
    );
    let page = summary["page"].as_str().unwrap();
    assert!(said(&output).starts_with(&format!("page: {page}\n")));
    assert!(said(&output).contains("repo-checkup: blocked: "));
    assert!(said(&output)
        .contains("; next: gh pr checkout 7 (agents: careerbrew report latest --json)"));
    let html = home.read("out/page.html");
    assert_eq!(html, std::fs::read_to_string(page).unwrap());
    assert!(html.contains("<summary>Section gate (exit 0)</summary>"));
    assert!(html.contains("all steps passed (1 step(s) cached)"));
    assert!(html.contains("may be shared"));
    let events = home.read("data/logs/events.jsonl");
    assert!(events.contains("report.write"), "{events}");
}

#[test]
fn with_pages_off_the_page_goes_only_where_asked() {
    let home = Home::new();
    home.write("data/settings.yaml", "run_pages: false\n");
    home.section(1, "health", 0, "ok one\n");
    assert_eq!(home.run(&["enabled"]).status.code(), Some(1));
    let output = home.run(&["html", "careerbrew checkup", "logs", "out/page.html", "0"]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(said(&output).starts_with("page: out/page.html\nrepo-checkup: ok: "));
    assert!(home.read("out/page.html").contains("Health: 1 check(s) ok"));
    assert!(!home.path("data/out/reports").exists());
}

#[test]
fn bad_arguments_exit_2() {
    let home = Home::new();
    assert_eq!(home.run(&["enabled"]).status.code(), Some(0));
    assert_eq!(home.run(&["html", "only a title"]).status.code(), Some(2));
    // As in Python, an exit code that is not a number is a failed run.
    assert_eq!(
        home.run(&["html", "t", "a", "b", "x"]).status.code(),
        Some(1)
    );
}

/// The script as a machine without uv runs it: the built binary, no `.venv`.
#[test]
fn the_script_renders_without_uv() {
    let home = Home::new();
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/report-html.sh");
    home.write(
        "repo/scripts/report-html.sh",
        &std::fs::read_to_string(script).unwrap(),
    );
    std::fs::create_dir_all(home.path("repo/target/release")).unwrap();
    std::os::unix::fs::symlink(BIN, home.path("repo/target/release/careerbrew-native")).unwrap();
    home.write("repo/run.log", "== one\nfine\ncheckup: healthy\n");
    let mut command = Command::new("/bin/bash");
    home.env(&mut command);
    let output = command
        .current_dir(home.path("repo"))
        .args([
            "scripts/report-html.sh",
            "careerbrew checkup",
            "run.log",
            "page.html",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(home.read("repo/page.html").contains("status-ok"));
}

/// The review of #2170: a normal setup sets no `CAREERBREW_HOME`.
#[test]
fn a_checkout_needs_no_careerbrew_home() {
    let home = Home::new();
    for folder in ["repo/target/release", "repo/private"] {
        std::fs::create_dir_all(home.path(folder)).unwrap();
    }
    home.write("repo/src/careerbrew/console.py", "");
    home.write("repo/pyproject.toml", "");
    home.write("repo/private/.plaintext", "");
    home.write("run.log", "== one\nfine\ncheckup: healthy\n");
    let program = home.path("repo/target/release/careerbrew-native");
    std::fs::copy(BIN, &program).unwrap();
    checkup(&home);
    let run = |args: &[&str]| {
        let mut command = Command::new(&program);
        home.env(&mut command);
        command
            .env_remove("CAREERBREW_HOME")
            .current_dir(home.dir.path())
            .arg("__report-html")
            .args(args)
            .output()
            .unwrap()
    };
    let output = run(&["html", "careerbrew checkup", "run.log", "page.html"]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(home.read("page.html").contains("status-ok"));
    let output = run(&["html", "careerbrew checkup", "logs", "page.html", "1"]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(home.path("repo/private/out/reports/latest.json").exists());
    assert_eq!(run(&["enabled"]).status.code(), Some(0));
    home.write("repo/private/settings.yaml", "run_pages: false\n");
    assert_eq!(run(&["enabled"]).status.code(), Some(1));
}

#[test]
fn a_missing_log_writes_no_page() {
    let home = Home::new();
    let output = home.run(&["html", "t", "nope.log", "page.html"]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(!home.path("page.html").exists());
}

#[test]
fn a_carriage_return_ends_a_line_and_an_empty_verdict_has_words() {
    let home = Home::new();
    let page = |log: &str| {
        home.write("run.log", log);
        let output = home.run(&["html", "t", "run.log", "page.html"]);
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        home.read("page.html")
    };
    assert!(page("== a\nprogress 1\rcheckup: healthy\n").contains("status-ok"));
    assert!(page("== a\r\nx\r-> run `make`\r\n").contains("<code>make</code>"));
    let empty = page("== a\ncheckup: \n");
    assert!(empty.contains("<strong>Verdict:</strong> Blocked: fix the blockers first"));
}

/// The open-work cases of `test_run_pages.py`: a failed check, a landed and a
/// retired branch, and a landed branch whose worktree has files.
#[test]
fn open_work_is_told_as_python_tells_it() {
    let run = |skill: &str, code: i32, own: &str| {
        let home = Home::new();
        home.section(1, "open-work-skill", code, skill);
        home.section(2, "open-work", 0, own);
        let env_home = format!("{}/", home.path("home").display());
        let mut command = Command::new(BIN);
        home.env(&mut command);
        let output = command
            .env("HOME", env_home)
            .current_dir(home.dir.path())
            .args(["__report-html", "html", "t", "logs", "page.html", "1"])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        (home.summary(), home.read("page.html"))
    };
    let landed = "- branch feat/old: likely landed (95% of its added lines are on main): look\n";

    let (summary, _) = run("open-work: not a git checkout: .\n", 2, "");
    assert!(labels(&summary, "blockers").contains(&"Open work could not be checked".to_owned()));

    let skill = "  branch    feat/old: 1 commit(s) not on main\n  branch    feat/new: 2 commit(s) not on main\n";
    let (summary, _) = run(skill, 1, landed);
    assert!(
        labels(&summary, "blockers").contains(&"1 open work item(s) to finish first".to_owned())
    );
    let next = labels(&summary, "next");
    assert!(next
        .iter()
        .any(|l| l.starts_with("Clean up: branch feat/old: likely landed")));

    let retired = "(retired: branch feat/old matches tag archive/old)\n";
    let (summary, _) = run("  branch    feat/old: 1 commit(s)\n", 1, retired);
    assert!(labels(&summary, "done")
        .contains(&"No open work: 1 item(s) on retired branches".to_owned()));

    let dirty = format!(
        "  worktree  {}/wt [feat/old]: 1 commit(s), 2 uncommitted file(s)\n",
        "~"
    );
    let (summary, page) = run(&dirty, 1, landed);
    assert!(
        labels(&summary, "blockers").contains(&"1 open work item(s) to finish first".to_owned())
    );
    assert!(!page.contains("cd ~w"), "{page}");
}
