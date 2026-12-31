//! A draft run that starts late cancels the full gate that `gh pr ready` started
//! (#3315; docs/ci.md, "Which event runs which jobs"). The worker skill holds the
//! command that waits for the draft run first. These tests run that command from
//! the skill against a stand-in `gh`.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

const SKILL: &str = include_str!("../../skills/careerbrew-work-plan/SKILL.md");

#[test]
fn worker_options_are_single_arguments_in_zsh_and_bash() {
    let section = SKILL
        .split_once("## 3. Launch")
        .unwrap()
        .1
        .split_once("## 3a.")
        .unwrap()
        .0;
    let valid = |text: &str| {
        text.matches(r#"${model:+--model="$model"} ${effort:+--effort="$effort"}"#)
            .count()
            == 2
            && !text.contains(r#"${model:+--model "$model"}"#)
    };
    assert!(valid(section));
    let broken = section.replacen(r#"--model="$model""#, r#"--model "$model""#, 1);
    assert!(!valid(&broken));
}

/// Answers each check-runs call with the next file `runs.<n>`, or the last one.
const GH: &str = r#"#!/bin/sh
if [ "$1" = api ]; then
  case "$2" in "repos/o/careerbrew/commits/abc123/check-runs?per_page=100") ;; *) exit 9 ;; esac
  n=$(($(cat "$STUB/calls" 2>/dev/null || echo 0) + 1))
  echo "$n" > "$STUB/calls"
  while [ ! -f "$STUB/runs.$n" ]; do n=$((n - 1)); done
  cat "$STUB/runs.$n"
else
  echo "$*" >> "$STUB/ready"
fi
"#;

fn command() -> String {
    let section = SKILL
        .split("### A worker merges its own careerbrew PR")
        .nth(1);
    let section = section.and_then(|s| s.split("\n### ").next()).unwrap();
    let line = section
        .lines()
        .map(str::trim)
        .find(|line| line.starts_with('`') && line.contains("gh pr ready <PR>"))
        .expect("the skill holds one command line that marks the PR ready");
    line.trim_matches('`').replace("<PR>", "7")
}

fn check_runs(rows: &[(&str, Option<&str>)]) -> String {
    let rows: Vec<_> = rows
        .iter()
        .map(|(name, conclusion)| serde_json::json!({"name": name, "conclusion": conclusion}))
        .collect();
    serde_json::json!({ "check_runs": rows }).to_string()
}

/// Runs the command against these answers: what `gh pr` got, and how often `gh api` ran.
fn run(answers: &[String]) -> (bool, String, usize) {
    let dir = tempfile::tempdir().unwrap();
    let stub = |name: &str, text: &str| {
        let path = dir.path().join(name);
        fs::write(&path, text).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    };
    stub("gh", GH);
    stub("git", "#!/bin/sh\necho abc123\n");
    stub("sleep", "#!/bin/sh\n");
    for (n, answer) in answers.iter().enumerate() {
        stub(&format!("runs.{}", n + 1), answer);
    }
    let path = format!(
        "{}:{}",
        dir.path().display(),
        std::env::var("PATH").unwrap()
    );
    let status = Command::new("bash")
        .args(["-c", &command()])
        .env("PATH", path)
        .env("STUB", dir.path())
        .env("R", "o/careerbrew")
        .status()
        .unwrap();
    let read =
        |name: &str| fs::read_to_string(Path::new(dir.path()).join(name)).unwrap_or_default();
    let calls = read("calls").trim().parse().unwrap_or(0);
    (status.success(), read("ready"), calls)
}

const QUICK: &str = "draft quick (ubuntu-24.04) / part";

#[test]
fn the_pr_is_marked_ready_only_after_the_draft_run_of_the_head_has_its_job() {
    let none = check_runs(&[]);
    // The rows of an earlier ready run, where the draft job is skipped.
    let skipped = check_runs(&[("draft quick (ubuntu-24.04)", Some("skipped"))]);
    let queued = check_runs(&[(QUICK, None)]);
    let (ok, ready, calls) = run(&[none, skipped, queued]);
    assert!(ok);
    assert_eq!(ready, "pr ready 7 --repo o/careerbrew\n");
    assert_eq!(calls, 3);
}

#[test]
fn a_finished_draft_run_needs_no_wait() {
    let (ok, ready, calls) = run(&[check_runs(&[(QUICK, Some("failure"))])]);
    assert!(ok);
    assert_eq!(ready.lines().count(), 1);
    assert_eq!(calls, 1);
}

#[test]
fn without_a_draft_run_the_pr_stays_a_draft() {
    let other = check_runs(&[("public-readiness", None)]);
    let (ok, ready, calls) = run(&[other]);
    assert!(!ok);
    assert_eq!(ready, "");
    assert_eq!(calls, 40);
}

#[test]
fn the_job_name_the_command_waits_for_is_the_draft_job() {
    let ci = include_str!("../../.github/workflows/ci.yml");
    assert!(ci.contains("name: draft quick (ubuntu-24.04)\n"));
}
