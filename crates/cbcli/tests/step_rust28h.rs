//! rust-28h native bare start (`careerbrew start --no-watch --no-web
//! --no-refresh`): parity with the Python CLI in synthetic homes. The
//! native side has no Python to hand over to (`CAREERBREW_NATIVE_PYTHON`
//! names a missing file), so a refusal shows as exit 64.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
use oracle::{assert_same, prepare_setup};

use common::*;

const NOW: &str = "2026-11-30T09:00:00";
const PLAIN: (&str, &str) = (".plaintext", "");
const ARGS: &[&str] = &["start", "--no-watch", "--no-web", "--no-refresh"];

/// Plain tasks: one overdue, one due tomorrow, one with no due day.
const TASKS: &str = "tasks:
- id: t001
  title: Ship the synthetic billing export
  impact: 5
  urgency: 3
  estimate_h: 2
  due: '2026-11-27'
  status: open
- id: t002
  title: Write a design doc for the synthetic cache
  impact: 4
  urgency: 2
  estimate_h: 1.5
  due: '2026-12-01'
  status: open
- id: t003
  title: Mentor a synthetic teammate on code review
  impact: 3
  estimate_h: 0.5
  status: open
";

fn home(
    id: &'static str,
    cli: &'static [&'static [&'static str]],
    files: &'static [(&'static str, &'static str)],
) -> Home {
    let mut h = prepare_setup(&Setup { id, cli, files });
    with_env(&mut h, "CAREERBREW_NATIVE_PYTHON", "/nonexistent/python");
    h
}

/// A new data folder: `init` copies the examples, the day log is built
/// and the run page is written; the same files, page and two lines.
#[test]
fn start_inits_a_new_home_like_python() {
    strict(NOW);
    let h = home("rust28h-new", &[], &[PLAIN]);
    assert_same(&h, &ARGS[1..], true, "root flags");
    assert_same(&h, ARGS, true, "start");
}

/// The same with encryption at rest (no `.plaintext`): sizes only.
#[test]
fn start_inits_an_encrypted_home_like_python() {
    strict(NOW);
    let h = home("rust28h-sealed", &[], &[]);
    assert_same(&h, ARGS, true, "start");
}

/// A second run: no init, today's plan and log are kept, and the page of
/// the same pinned second takes its write number.
#[test]
fn start_again_keeps_the_plan_and_numbers_the_page_like_python() {
    strict(NOW);
    let h = home("rust28h-again", &[ARGS], &[PLAIN]);
    assert_same(&h, ARGS, true, "start");
}

/// A task list with an overdue task: a blocker on the page and in the
/// summary, a planned count, and a blocked status.
#[test]
fn start_shows_overdue_tasks_like_python() {
    strict(NOW);
    let h = home(
        "rust28h-tasks",
        &[&["init"]],
        &[PLAIN, ("work/tasks.yaml", TASKS)],
    );
    assert_same(&h, ARGS, true, "start");
}

/// The voice practice settings, which a start never reads.
#[test]
fn start_takes_the_voice_practice_settings_like_python() {
    strict(NOW);
    let h = home(
        "rust28h-voice",
        &[
            &["init"],
            &["config", "set", "stt_command", "synthetic-stt -f {audio}"],
            &["config", "set", "stt_model", "~/synthetic-model.bin"],
        ],
        &[PLAIN],
    );
    assert_same(&h, ARGS, true, "start");
}

/// Python runs starts with edited examples or files that `init` does not write.
#[test]
fn start_refuses_what_it_cannot_match() {
    strict(NOW);
    let edited = home(
        "rust28h-edited",
        &[&["init"]],
        &[PLAIN, ("settings.yaml", "timezone: Etc/UTC\n")],
    );
    assert_same(&edited, ARGS, false, "start");
    assert_refused(&edited, ARGS, "start edited settings");
    assert_refused(&edited, &ARGS[1..], "root flags with edited settings");
    let other = home(
        "rust28h-other",
        &[],
        &[PLAIN, ("goals.yaml", "goals: []\n")],
    );
    assert_refused(&other, ARGS, "start other file");
}

#[test]
fn startup_flags_alone_use_the_start_route_once_and_respect_rollback() {
    use std::process::Command;

    strict(NOW);
    let h = home("root-flag-routing", &[], &[PLAIN]);
    let flags = &ARGS[1..];
    let mut cases = Vec::new();
    for mask in 1..8 {
        let words: Vec<_> = flags
            .iter()
            .enumerate()
            .filter(|(i, _)| mask & (1 << i) != 0)
            .map(|(_, flag)| *flag)
            .collect();
        cases.push(words);
    }
    cases.push(vec!["--no-web", "--no-refresh", "--no-web", "--no-watch"]);
    let supported = cases.len();
    cases.extend([
        vec![],
        vec!["--no-"],
        vec!["--no-web", "actions"],
        vec!["--no-refresh", "--other"],
    ]);
    let answers = oracle::answer(
        "startup/flags",
        serde_json::json!([oracle::start(&h, &[]), cases]),
        || {
            let mut python = Command::new(repo().join(".venv/bin/python"));
            base(&mut python, &h);
            let result = python
                .env("CAREERBREW_NATIVE_BIN", BIN)
                .args([
                    "-P",
                    "-s",
                    "-c",
                    r#"
import json, os, sys
from unittest.mock import patch
from careerbrew import console
for override in ("", "python"):
    os.environ["CAREERBREW_ROUTE_START"] = override
    for words in json.loads(sys.argv[1]):
        with patch("subprocess.run") as run:
            run.return_value.returncode = 35
            code = console._native_route(words)
            print(json.dumps([code, [call.args[0][1:] for call in run.call_args_list]]))
"#,
                    &serde_json::json!(cases).to_string(),
                ])
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stderr)
            );
            let answers: Vec<serde_json::Value> = String::from_utf8(result.stdout)
                .unwrap()
                .lines()
                .map(|line| serde_json::from_str(line).unwrap())
                .collect();
            serde_json::json!({"cases":cases,"answers":answers})
        },
    );
    assert_eq!(answers["cases"], serde_json::json!(cases));
    let answers = answers["answers"].as_array().unwrap();
    assert_eq!(answers.len(), cases.len() * 2);
    for (i, words) in cases.iter().enumerate() {
        let args: Vec<_> = words.iter().map(|s| s.to_string()).collect();
        if i < supported {
            assert_eq!(careerbrew_cli::steps::command_of(&args), Some(("start", 0)));
            assert_eq!(answers[i], serde_json::json!([35, [words]]));
        } else {
            assert_eq!(careerbrew_cli::steps::command_of(&args), None);
            assert_eq!(answers[i], serde_json::json!([null, []]));
        }
        assert_eq!(answers[i + cases.len()], serde_json::json!([null, []]));
    }
}
