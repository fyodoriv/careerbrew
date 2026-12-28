//! Cases of `tests/unit/test_projects.py` (#2075). Synthetic data only.

mod common;

use careerbrew_vault::transfer::Context;
use careerbrew_web::http::Request;
use careerbrew_web::server::{Outcome, State};
use common::{fake_tools, observe, prepare_setup, synthetic_index, with_env, Setup, Side};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Command;

const NOW: &str = "2026-10-01T09:00:00+00:00";

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

/// A synthetic plain home.
fn home() -> tempfile::TempDir {
    let temp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(temp.path().join("data")).unwrap();
    std::fs::write(temp.path().join("data/.plaintext"), "").unwrap();
    temp
}

fn read(home: &Path, name: &str) -> String {
    std::fs::read_to_string(home.join("data").join(name)).unwrap_or_default()
}

/// The exit code and everything the command said.
fn run(home: &Path, now: &str, events: &str, args: &[&str]) -> (Option<i32>, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
        .args(args)
        .current_dir(repo_root())
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", home)
        .env(
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(home.join("data")),
        )
        .env("CAREERBREW_KEY_FILE", home.join("synthetic.key"))
        .env("CAREERBREW_EVENTS", events)
        .env("CAREERBREW_LLM", "off")
        .env("CAREERBREW_NOW", now)
        .env("DO_NOT_TRACK", "1")
        .env("TZ", "UTC")
        .output()
        .unwrap();
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (out.status.code(), said)
}

fn ok_at(home: &Path, now: &str, args: &[&str]) -> String {
    let (code, said) = run(home, now, "off", args);
    assert_eq!(code, Some(0), "{args:?}: {said}");
    said
}

fn ok(home: &Path, args: &[&str]) -> String {
    ok_at(home, NOW, args)
}

fn refused(home: &Path, args: &[&str], words: &str) {
    let (code, said) = run(home, NOW, "off", args);
    assert_eq!(code, Some(2), "{args:?}: {said}");
    assert!(said.contains(words), "{args:?}: {said}");
}

/// The values of every `key:` line of the saved projects.
fn values(saved: &str, key: &str) -> Vec<String> {
    let start = format!("{key}:");
    saved
        .lines()
        .filter_map(|line| {
            let line = line.trim_start().trim_start_matches("- ");
            line.strip_prefix(&start)
        })
        .map(|value| value.trim().trim_matches('\'').to_owned())
        .collect()
}

#[test]
fn a_check_stamps_utc_and_keeps_the_status() {
    let temp = home();
    let home = temp.path();
    ok(
        home,
        &["work", "project", "add", "billing", "--stale-after", "7d"],
    );
    ok(
        home,
        &["work", "project", "source", "billing", "tracker", "PROJ-1"],
    );
    let said = ok(
        home,
        &[
            "work", "project", "check", "billing", "PROJ-1", "--status", "epic 3/5",
        ],
    );
    assert!(said.contains("checked 1 source(s) of billing"), "{said}");
    let saved = read(home, "work/projects.yaml");
    assert_eq!(values(&saved, "checked_at"), [NOW], "{saved}");
    assert_eq!(values(&saved, "status"), ["epic 3/5"], "{saved}");
}

#[test]
fn a_check_of_every_source_goes_stale_after_one_week() {
    let temp = home();
    let home = temp.path();
    ok(
        home,
        &[
            "work",
            "project",
            "add",
            "billing",
            "--memory",
            "notes/billing.md",
            "--stale-after",
            "1w",
        ],
    );
    ok(
        home,
        &["work", "project", "source", "billing", "doc", "doc-42"],
    );
    let said = ok(home, &["work", "project", "check", "billing"]);
    assert!(said.contains("checked 2 source(s) of billing"), "{said}");
    for (now, mark) in [
        ("2026-10-08T08:00:00+00:00", "ok   "),
        ("2026-10-08T10:00:00+00:00", "STALE"),
    ] {
        let shown = ok_at(home, now, &["work", "project", "show", "billing"]);
        for reference in ["notes/billing.md", "doc-42"] {
            let line = shown
                .lines()
                .find(|line| line.contains(reference) && line.contains("read by"))
                .unwrap_or_else(|| panic!("{reference}: {shown}"));
            assert!(line.starts_with(&format!("  {mark}  ")), "{now}: {shown}");
        }
    }
}

#[test]
fn an_unknown_project_names_the_fix_and_duplicates_are_refused() {
    let temp = home();
    let home = temp.path();
    refused(
        home,
        &["work", "project", "check", "nope"],
        "careerbrew work project add nope",
    );
    ok(home, &["work", "project", "add", "billing"]);
    refused(
        home,
        &["work", "project", "add", "billing"],
        "already exists",
    );
    let source = [
        "work",
        "project",
        "source",
        "billing",
        "repo",
        "svc-billing",
    ];
    ok(home, &source);
    refused(home, &source, "already a source");
    refused(
        home,
        &["work", "project", "source", "billing", "email", "x"],
        "unknown source kind",
    );
}

#[test]
fn the_list_puts_stale_first_and_show_says_never_checked() {
    let temp = home();
    let home = temp.path();
    ok(home, &["work", "project", "add", "fresh"]);
    ok(home, &["work", "project", "source", "fresh", "doc", "d1"]);
    ok(home, &["work", "project", "check", "fresh"]);
    ok(home, &["work", "project", "add", "old"]);
    ok(home, &["work", "project", "source", "old", "doc", "d2"]);
    let list = ok(home, &["work", "project", "list"]);
    let at = |name: &str| {
        list.lines()
            .position(|line| line.starts_with(name))
            .unwrap_or_else(|| panic!("{name}: {list}"))
    };
    assert!(at("old") < at("fresh"), "{list}");
    let shown = ok(home, &["work", "project", "show", "old"]);
    let line = shown
        .lines()
        .find(|line| line.contains("d2") && line.contains("read by"))
        .unwrap_or_else(|| panic!("{shown}"));
    assert!(line.contains("never checked"), "{shown}");
}

#[test]
fn the_project_record_is_encrypted_at_rest() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let data = home.join("data");
    std::fs::create_dir_all(&data).unwrap();
    careerbrew_vault::synthetic::key_for_data(&data, &home.join("synthetic.key"), true).unwrap();
    ok(home, &["work", "project", "add", "billing"]);
    ok(
        home,
        &[
            "work",
            "project",
            "source",
            "billing",
            "tracker",
            "PROJ-SECRET-1",
        ],
    );
    let raw = std::fs::read(data.join("work/projects.yaml")).unwrap();
    assert!(raw.starts_with(careerbrew_vault::MAGIC));
    let secret = b"PROJ-SECRET-1";
    assert!(!raw.windows(secret.len()).any(|part| part == secret));
}

#[test]
fn the_project_events_keep_the_action_and_never_the_name() {
    let temp = home();
    let home = temp.path();
    for args in [
        &["work", "project", "add", "zebra-canary-7q"][..],
        &["work", "priority", "set", "zebra-canary-7q"][..],
    ] {
        let (code, said) = run(home, NOW, "on", args);
        assert_eq!(code, Some(0), "{args:?}: {said}");
    }
    let text = read(home, "logs/events.jsonl");
    let rows: Vec<Value> = text
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let first = |event: &str| {
        rows.iter()
            .find(|row| row["event"] == event)
            .unwrap_or_else(|| panic!("no {event}: {text}"))
    };
    assert_eq!(first("work.project")["status"], json!("ok"), "{text}");
    assert_eq!(first("work.project")["action"], json!("add"), "{text}");
    assert_eq!(first("work.priority")["action"], json!("set"), "{text}");
    assert!(!text.contains("zebra-canary-7q"), "{text}");
}

#[test]
fn a_stale_project_is_the_first_checkup_row_and_fails() {
    common::strict("2026-10-01T09:00:00");
    let mut home = prepare_setup(&Setup {
        id: "rows-projects-checkup",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n"),
            (
                "work/projects.yaml",
                "projects:\n  billing:\n    sources:\n    - {kind: tracker, ref: PROJ-1}\n",
            ),
        ],
    });
    synthetic_index(&mut home);
    fake_tools(&mut home, &[("sysctl", "echo 0")]);
    with_env(&mut home, "CAREERBREW_NATIVE_PYTHON", "/nonexistent/python");
    let out = observe(&home, &["checkup", "--offline"], &Side::Native);
    assert_eq!(out.code, Some(1), "{}", out.stdout);
    let first = out.stdout.lines().next().unwrap_or_default();
    assert!(
        first.starts_with("FAIL  project sources fresh (1 stale; stalest: billing tracker PROJ-1)"),
        "{}",
        out.stdout
    );
}

/// The next step and the focus page. The only test here that sets this
/// process's environment.
#[test]
fn next_steps_are_known_task_ids_and_focus_lists_the_stale_source() {
    let temp = home();
    let home = temp.path();
    // An owner's task: one an agent adds waits for the owner's accept.
    std::fs::create_dir_all(home.join("data/work")).unwrap();
    std::fs::write(
        home.join("data/work/tasks.yaml"),
        "tasks:\n- id: t001\n  title: finish billing migration\n  impact: 4\n  urgency: 3\n  estimate_h: 2\n",
    )
    .unwrap();
    ok(home, &["work", "project", "add", "billing"]);
    ok(
        home,
        &["work", "project", "source", "billing", "tracker", "PROJ-1"],
    );
    ok(home, &["work", "project", "next", "billing", "t001"]);
    // `show` hides task lines from an agent, so read the saved record.
    let saved = read(home, "work/projects.yaml");
    assert!(saved.contains("tasks:\n    - t001\n"), "{saved}");
    refused(
        home,
        &["work", "project", "next", "billing", "t999"],
        "unknown task",
    );

    std::fs::write(home.join("data/settings.yaml"), "timezone: Etc/UTC\n").unwrap();
    std::env::set_var("HOME", home);
    std::env::set_var(
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(home.join("data")),
    );
    std::env::set_var("CAREERBREW_KEY_FILE", home.join("synthetic.key"));
    std::env::set_var("CAREERBREW_NOW", "2026-10-01T09:00:00");
    std::env::set_var("CAREERBREW_EVENTS", "off");
    std::env::set_var("DO_NOT_TRACK", "1");
    let state = State::new(
        Context::from_env().unwrap(),
        4173,
        Some("synthetic".into()),
        repo_root().join("web/dist"),
    );
    let request = Request {
        method: "GET".into(),
        target: "/api/focus".into(),
        headers: vec![
            ("Host".into(), "127.0.0.1:4173".into()),
            ("X-Careerbrew-Token".into(), "synthetic".into()),
        ],
        http09: false,
    };
    let Outcome::Answer(reply) = state.handle(&request, b"") else {
        panic!("focus handed over");
    };
    let text = String::from_utf8(reply.body).unwrap();
    assert_eq!(reply.status, 200, "{text}");
    let focus: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(focus["stale"][0]["ref"], "PROJ-1", "{text}");
}

/// #2396: a pinned clock accepts each day of the calendar, and no other.
#[test]
fn a_pinned_day_after_the_28th_adds_a_project() {
    for day in ["29", "30", "31"] {
        let temp = home();
        let now = format!("2026-10-{day}T09:00:00+00:00");
        ok_at(temp.path(), &now, &["work", "project", "add", "demo"]);
    }
    let temp = home();
    let args = ["work", "project", "add", "demo"];
    let (code, said) = run(temp.path(), "2026-02-30T09:00:00+00:00", "off", &args);
    assert_ne!(code, Some(0), "{said}");
}
