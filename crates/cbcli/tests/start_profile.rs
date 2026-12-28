//! A bare start in a home whose owner changed `profile.yaml`,
//! `sensitive-terms.txt` or a setting of daily use. The first two only add
//! redaction terms. `step_start_terms` compares the text with recorded Python.
use std::path::Path;
use std::process::{Command, Output};

const TASKS: &str = "tasks:
- id: t001
  title: Ship the synthetic billing export
  impact: 5
  urgency: 3
  estimate_h: 2
  due: '2026-11-27'
  status: open
";

const START: &[&str] = &["start", "--no-watch", "--no-web", "--no-refresh"];

fn start(base: &Path, profile: &str) -> Output {
    run(
        base,
        &[("work/tasks.yaml", TASKS), ("profile.yaml", profile)],
        START,
    )
}

fn run(base: &Path, files: &[(&str, &str)], args: &[&str]) -> Output {
    let data = base.join("data");
    std::fs::create_dir_all(data.join("work")).unwrap();
    for (name, body) in [(".plaintext", "")].iter().chain(files) {
        std::fs::create_dir_all(data.join(name).parent().unwrap()).unwrap();
        std::fs::write(data.join(name), body).unwrap();
    }
    Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
        .args(args)
        .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", base)
        .env("TZ", "UTC")
        .env(
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(&data),
        )
        .env("CAREERBREW_KEY_FILE", base.join("backup.key"))
        .env("CAREERBREW_NOW", "2026-11-30T09:00:00")
        .env("CAREERBREW_ENCRYPT", "off")
        .env("CAREERBREW_NATIVE_PYTHON", "/nonexistent/python")
        .env("DO_NOT_TRACK", "1")
        .output()
        .unwrap()
}

#[test]
fn a_changed_profile_starts_natively() {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let out = start(&base, "name: Jordan Synthetic\n");
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let page = std::fs::read_to_string(base.join("data/out/reports/latest.html")).unwrap();
    assert!(page.contains("synthetic billing export"), "{page}");
}

/// As in Python, the owner's private page keeps the original text. The
/// terminal, the JSON summary and the event log never hold a listed term.
fn start_with_a_listed_term(file: &str, terms: &str) {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let files = [("work/tasks.yaml", TASKS), (file, terms)];
    let out = run(&base, &files, START);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert!(!String::from_utf8_lossy(&out.stdout).contains("billing export"));
    let data = base.join("data");
    let reports = data.join("out/reports");
    for name in ["latest", "start-20261130-090000"] {
        let page = std::fs::read_to_string(reports.join(format!("{name}.html"))).unwrap();
        assert!(page.contains(r#"<div class="detail">Ship the synthetic billing export</div>"#));
        let json = std::fs::read_to_string(reports.join(format!("{name}.json"))).unwrap();
        assert!(!json.contains("billing export"));
        let summary: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(summary["blockers"][0]["id"], "overdue-t001");
        assert!(summary["blockers"][0].get("detail").is_none());
    }
    let events = std::fs::read_to_string(data.join("logs/events.jsonl")).unwrap();
    assert!(!events.is_empty());
    assert!(!events.contains("billing export"));
}

#[test]
fn a_profile_term_stays_out_of_the_start_summary() {
    start_with_a_listed_term("profile.yaml", "sensitive: [billing export]\n");
}

/// A start with these files in the home runs natively and writes the page.
fn starts(files: &[(&str, &str)]) {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let files = [&[("work/tasks.yaml", TASKS)], files].concat();
    let out = run(&base, &files, START);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert!(base.join("data/out/reports/latest.html").exists());
}

#[test]
fn a_changed_term_list_starts_natively() {
    starts(&[("sensitive-terms.txt", "quillstone\n")]);
}

#[test]
fn a_listed_term_stays_out_of_the_start_summary() {
    start_with_a_listed_term("sensitive-terms.txt", "billing export\n");
}

#[test]
fn a_project_order_and_a_popup_priority_start_natively() {
    starts(&[(
        "settings.yaml",
        "ladder: generic-swe\ntarget_level: senior\nbackup_targets: [~/Backups/careerbrew]\n\
         project_priority:\n- sample=sample\nnotify_min_priority: 3\n",
    )]);
}

#[test]
fn a_changed_term_list_runs_one_watch_cycle_natively() {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let files = [
        ("sensitive-terms.txt", "result\n"),
        ("day/watch.json", "{\"state\": \"on\"}"),
    ];
    let out = run(&base, &files, &["day", "watch", "once"]);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let line = String::from_utf8_lossy(&out.stdout);
    assert!(line.starts_with("cycle: 0 new [REDACTED](s)"), "{line}");
}

/// No listed text holds the term, but the page title does.
#[test]
fn a_listed_term_in_the_title_is_redacted() {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let out = run(&base, &[("sensitive-terms.txt", "matters\n")], START);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let saved = std::fs::read_to_string(base.join("data/out/reports/latest.json")).unwrap();
    assert!(saved.contains("what [REDACTED] now"), "{saved}");
    assert!(!saved.contains("what matters now"), "{saved}");
}

#[test]
fn root_switches_start_in_a_controlled_home() {
    for flag in [
        "--no-watch",
        "--no-web",
        "--no-refresh",
        "--no-wa",
        "--no-we",
        "--no-r",
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().canonicalize().unwrap();
        let result = run(
            &base,
            &[
                ("settings.yaml", "start_watch: false\nstart_web: false\n"),
                ("work/tasks.yaml", TASKS),
            ],
            &[flag],
        );
        assert!(result.status.success(), "{flag}: {result:?}");
        let data = base.join("data");
        assert!(
            data.join("out/reports/start-20261130-090000.html")
                .is_file(),
            "{flag}"
        );
        assert!(
            std::fs::read_to_string(data.join("logs/events.jsonl"))
                .unwrap()
                .lines()
                .any(|line| {
                    let row: serde_json::Value = serde_json::from_str(line).unwrap();
                    row["event"] == "cli.run" && row["command"] == "start"
                }),
            "{flag}"
        );
    }
}
