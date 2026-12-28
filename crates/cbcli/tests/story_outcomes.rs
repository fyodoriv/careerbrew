//! Story metrics and the two consumers of the suggestion log (#186, #54).
mod common;

use careerbrew_reports::{
    review::{Clock, Reader},
    run, stories,
};
use careerbrew_vault::transfer::Context;
use common::{base, prepare_step, repo, Home, Setup, BIN};
use std::{fs, process::Command};

fn native(home: &Home, at: &str, args: &[&str]) -> String {
    let mut cmd = Command::new(BIN);
    base(&mut cmd, home);
    let out = cmd.env("CAREERBREW_NOW", at).args(args).output().unwrap();
    assert!(out.status.success(), "{args:?}: {out:?}");
    String::from_utf8(out.stdout).unwrap()
}

fn seed(home: &Home) {
    let write = |path: &str, text: &str| {
        let path = home.data.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, format!("{text}\n")).unwrap();
    };
    // The UTC completion has a later date on paper, but the same Toronto date.
    write(
        "work/tasks.yaml",
        "tasks:\n- id: t001\n  title: one\n  status: done\n  done_at: '2026-10-20T03:45:00+00:00'",
    );
    write(
        "day/suggestions.jsonl",
        r#"{"kind":"task","task":"t001","at":"2026-10-19T23:30:00-04:00"}
{"plugin":"demo","origin":"plugin:demo","ref":"doc-1","what":"Review notes","why":"Changed","at":"2026-10-19T23:31:00-04:00"}"#,
    );
    write(
        "work/evidence.jsonl",
        r#"{"title":"Sample","origin":"plugin:demo","at":"2026-10-20T03:53:00Z","collected_at":"2026-10-20T03:53:00Z"}"#,
    );
    write(
        "jobs/strategy.json",
        r#"{"tiers":{"target":[{"company":"synthetic-target"}]}}"#,
    );
    write(
        "prep/sample.json",
        r#"{"runs":[{"at":"2026-10-19T21:00:00Z","score":0.75}]}"#,
    );
    write(
        "jobs/inbox.jsonl",
        r#"{"id":"m1","received":"2026-10-19T23:00:00Z"}"#,
    );
    write(
        "jobs/applications.jsonl",
        r#"{"company":"synthetic-target","tier":"target","stage":"screen","at":"2026-10-20T04:00:00+00:00","origin":"user"}"#,
    );
    write("day/watch.json", r#"{"cpu_history":[10,20,30,400]}"#);
    write(
        "day/plan-2026-10-19.json",
        r#"{"schedule":[{"task":"t001"},{"task":"t009"}]}"#,
    );
}

// One test in this binary owns the clock and the synthetic data root.
#[test]
fn story_outcomes_separate_planner_rows_and_keep_the_first_install() {
    let home = prepare_step(
        &Setup {
            id: "story-outcomes",
            cli: &[],
            files: &[
                (".plaintext", ""),
                ("settings.yaml", "timezone: America/Toronto\n"),
            ],
        },
        tempfile::tempdir().unwrap(),
        |_, _| {},
    );
    let root = &home.data;
    let at = "2026-10-20T04:00:00+00:00";
    std::env::set_var("HOME", &home.home);
    std::env::set_var("CAREERBREW_HOME", careerbrew_vault::test_home::marked(root));
    std::env::set_var("CAREERBREW_KEY_FILE", &home.key);
    std::env::set_var("CAREERBREW_NOW", at);
    let context = Context::from_env().unwrap();
    let reader = Reader {
        store: context.store(),
        root: root.clone(),
    };
    let clock = Clock::now(root).unwrap();
    let metrics = || stories::story_metrics(&reader, &context, &clock, &repo()).unwrap();
    let empty = metrics();
    assert_eq!(empty.len(), 7);
    assert!(empty.iter().all(|(_, value)| value.is_none()));

    let src = home.home.join("src");
    fs::create_dir(&src).unwrap();
    fs::write(
        src.join("careerbrew-plugin.yaml"),
        "name: demo\nversion: 0.1.0\n",
    )
    .unwrap();
    let add = ["plugin", "add", src.to_str().unwrap(), "--allow-exec"];
    let installed = || {
        let plugins = careerbrew_setup::plugins::installed_in(&context, true).unwrap();
        plugins[0].entry.clone()
    };
    native(&home, "2026-10-20T03:51:00+00:00", &add);
    let first = installed();
    assert!(first["first_installed_at"].is_string());
    seed(&home);
    native(&home, at, &add);
    let second = installed();
    assert_ne!(second["installed_at"], first["installed_at"]);
    assert_eq!(second["first_installed_at"], first["first_installed_at"]);

    let listing = native(&home, at, &["day", "suggestions"]);
    assert!(
        listing.lines().any(|line| line
            .split_whitespace()
            .skip(1)
            .eq(["demo", "open", "doc-1"])),
        "{listing}"
    );
    assert!(listing.contains("1 plugin suggestion(s)"));

    let values = metrics();
    let value = |key: &str| {
        values
            .iter()
            .find(|(k, _)| *k == key)
            .unwrap()
            .1
            .unwrap()
            .f()
    };
    assert!((0.0..=1.0).contains(&value("loops_sourced")));
    assert!(!values.iter().any(|(k, _)| *k == "eligible_postings"));
    assert_eq!(value("prep_score"), 0.75);
    assert_eq!(value("interview_followup"), 1.0);
    assert_eq!(value("plugin_setup_minutes"), 2.0);
    assert_eq!(value("watcher_cpu_ms"), 400.0);
    assert_eq!(value("suggestion_follow_rate"), 1.0);
    assert_eq!(value("plan_done_rate"), 0.5);
    let review = run::evaluate(&reader, &context, &clock, &repo()).unwrap();
    let status = |metric: &str| {
        review
            .rows
            .iter()
            .find(|row| row.metric == metric)
            .unwrap()
            .status
    };
    assert_eq!(status("interview_followup"), "KEEP");
    assert_eq!(status("plan_done_rate"), "WATCH");

    // Midnight in Toronto changes the local day without changing the UTC date.
    let task = root.join("work/tasks.yaml");
    let before = fs::read_to_string(&task).unwrap();
    fs::write(task, before.replace("03:45:00", "04:00:00")).unwrap();
    let (_, rate) = metrics()
        .into_iter()
        .find(|(k, _)| *k == "suggestion_follow_rate")
        .unwrap();
    assert_eq!(rate.unwrap().f(), 0.0);

    // A repeated message still counts once. A gate never enters the task rate.
    let hit = fs::read_to_string(root.join("jobs/inbox.jsonl")).unwrap();
    let old = r#"{"id":"m2","received":"2026-10-01T10:00:00Z"}"#;
    fs::write(
        root.join("day/suggestions.jsonl"),
        r#"{"kind":"gate","task":"gate:demo:tool","at":"2026-10-20T04:00:00Z"}"#,
    )
    .unwrap();
    for copies in [1, 10] {
        fs::write(
            root.join("jobs/inbox.jsonl"),
            format!("{old}\n{}", hit.repeat(copies)),
        )
        .unwrap();
        let values = metrics();
        let lookup = |name: &str| {
            values
                .iter()
                .find(|(k, _)| *k == name)
                .unwrap()
                .1
                .as_ref()
                .map(|v| v.f())
        };
        assert_eq!(lookup("interview_followup"), Some(0.5));
        assert_eq!(lookup("suggestion_follow_rate"), None);
    }
}
