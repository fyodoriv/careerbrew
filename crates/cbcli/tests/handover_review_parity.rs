//! Review cases of the project and evidence handovers (#1888), each compared
//! with the recorded Python answer. The `HTTPS://` reference case is
//! `a_capitalized_github_scheme_matches_the_saved_reference` in `step_rust24`.
//! All text here is synthetic.
mod common;
#[path = "common/oracle.rs"]
mod oracle;

use common::*;
use oracle::{compare_live, prepare_setup};
use std::fs;

const NOW: &str = "2026-11-20T09:00:00";
const TASK: &str = "tasks:\n- id: t001\n  title: Write the parser\n  estimate_h: 1.0\n";

#[test]
fn metrics_sealed_by_another_key_keep_the_task_and_log_the_python_error() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "review-foreign-metrics",
        cli: &[],
        files: &[],
    });
    let snap = home._dir.path().join("snap");
    let data = snap.join("data");
    fs::create_dir_all(data.join("work")).unwrap();
    let key = careerbrew_vault::synthetic::key_for_data(&data, &snap.join("home/backup.key"), true)
        .unwrap();
    let other = tempfile::tempdir().unwrap();
    let foreign = careerbrew_vault::synthetic::key_for_data(
        &other.path().join("data"),
        &other.path().join("backup.key"),
        true,
    )
    .unwrap();
    assert_ne!(key, foreign);
    let tasks = careerbrew_vault::seal(&key, TASK.as_bytes()).unwrap();
    let metrics = careerbrew_vault::seal(&foreign, b"{}\n").unwrap();
    fs::write(data.join("work/tasks.yaml"), &tasks).unwrap();
    fs::write(data.join("metrics.jsonl"), &metrics).unwrap();
    let args = ["work", "done", "t001", "1.5"];

    let native = observe(&home, &args, &Side::Native);
    assert_eq!(fs::read(home.data.join("work/tasks.yaml")).unwrap(), tasks);
    assert_eq!(fs::read(home.data.join("metrics.jsonl")).unwrap(), metrics);
    // Python saves the task before it reads the metrics, so the stored files
    // differ on purpose: compare what the user and the event log see.
    // The sealed files differ on every run, so the inputs are their plaintext.
    let inputs = serde_json::json!([args, TASK]);
    let python = oracle::answer("foreign-metrics", inputs, || {
        let seen = observe(&home, &args, &Side::Python);
        serde_json::json!([seen.code, seen.stdout, seen.events])
    });
    assert_eq!(native.code, Some(2));
    assert_eq!(
        serde_json::json!([native.code, native.stdout, native.events]),
        python
    );
}

#[test]
fn priority_show_keeps_a_ticket_before_a_combining_accent() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "review-ticket-accent",
        cli: &[&["config", "set", "project_priority", "acme=PROJ-*"]],
        files: &[
            (".plaintext", ""),
            (
                "work/tasks.yaml",
                "tasks:\n- id: t001\n  title: Fix PROJ-12\u{301}\n",
            ),
        ],
    });
    let (seen, _) = compare_live(
        &home,
        &["work", "priority", "show"],
        true,
        "a ticket before a combining accent",
    );
    assert!(seen.stdout.contains("1 open task,"), "{}", seen.stdout);
}

#[test]
fn draft_fit_ends_a_mention_before_a_combining_accent() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "review-mention-accent",
        cli: &[],
        files: &[(".plaintext", "")],
    });
    // Python's mention stops at the accent, so `please` stays a word and the
    // newest message is more than a small acknowledgement.
    let text = "[{\"author\": \"sam\", \"ts\": \"10\", \"text\": \"thanks @lee\u{301}please\"}]\n";
    fs::create_dir_all(home._dir.path().join("in")).unwrap();
    let input = home._dir.path().join("in/thread.json");
    fs::write(&input, text).unwrap();
    compare_live(
        &home,
        &[
            "draft",
            "fit",
            "--thread",
            input.to_str().unwrap(),
            "--json",
        ],
        true,
        "a mention before a combining accent",
    );
}
