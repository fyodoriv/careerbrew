//! Wrong and empty session ids (#49, #99) and the quiet date in the project
//! answers (#125). Synthetic data only.

use serde_json::{json, Value};
use std::fs;
use std::path::Path;
use std::process::Command;

const NOW: &str = "2026-11-19T10:00:00+00:00";

/// A synthetic plain home with the projects `alpha` and `beta`.
fn home() -> tempfile::TempDir {
    let temp = tempfile::tempdir().unwrap();
    fs::create_dir_all(temp.path().join("data")).unwrap();
    fs::write(temp.path().join("data/.plaintext"), "").unwrap();
    fs::write(
        temp.path().join("data/settings.yaml"),
        "timezone: Etc/UTC\n",
    )
    .unwrap();
    for name in ["alpha", "beta"] {
        ok(temp.path(), &["work", "project", "add", name]);
    }
    temp
}

/// The exit code, standard output and standard error of one command.
fn run_as(home: &Path, env: &[(&str, &str)], args: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
        .args(args)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", home)
        .env(
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(home.join("data")),
        )
        .env("CAREERBREW_KEY_FILE", home.join("synthetic.key"))
        .env("CAREERBREW_EVENTS", "off")
        .env("CAREERBREW_LLM", "off")
        .env("CAREERBREW_NOW", NOW)
        .env("DO_NOT_TRACK", "1")
        .env("TZ", "UTC")
        .envs(env.iter().copied())
        .output()
        .unwrap();
    (
        out.status.code().unwrap(),
        String::from_utf8(out.stdout).unwrap(),
        String::from_utf8(out.stderr).unwrap(),
    )
}

fn ok(home: &Path, args: &[&str]) -> String {
    let (code, out, err) = run_as(home, &[], args);
    assert_eq!(code, 0, "{args:?}: {out}{err}");
    out
}

fn open<'a>(project: &'a str, id: &'a str) -> [&'a str; 6] {
    ["work", "session", "open", project, "--id", id]
}

/// Saves one open row of today with the empty id, as an old version did.
fn save_empty_row(home: &Path) {
    ok(home, &open("alpha", "sess-a"));
    let path = home.join("data/work/sessions.json");
    let mut state: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    state["sessions"][0]["id"] = json!("local_");
    fs::write(&path, state.to_string()).unwrap();
    let loops = home.join("data/day/loops.json");
    let saved = fs::read_to_string(&loops).unwrap();
    fs::write(&loops, saved.replace("sess-a", "local_")).unwrap();
}

#[test]
fn the_bare_prefix_is_refused_with_the_expected_form() {
    let temp = home();
    let (code, out, _) = run_as(temp.path(), &[], &open("alpha", "local_"));
    assert_eq!(code, 2, "{out}");
    assert!(
        out.contains("the id after it is empty: pass local_<id>"),
        "{out}"
    );
    ok(temp.path(), &open("alpha", "local_1a2b"));
}

#[test]
fn a_saved_empty_id_blocks_nothing_and_says_how_to_close_it() {
    let temp = home();
    save_empty_row(temp.path());
    let (code, out, err) = run_as(temp.path(), &[], &open("alpha", "local_1a2b"));
    assert_eq!(code, 0, "{out}{err}");
    assert!(err.contains("careerbrew work session end local_"), "{err}");
    ok(
        temp.path(),
        &["work", "session", "handoff", "local_", "Synthetic status"],
    );
    ok(temp.path(), &["work", "session", "end", "local_"]);
    let (code, _, err) = run_as(temp.path(), &[], &open("alpha", "local_1a2b"));
    assert_eq!((code, err.as_str()), (0, ""));
}

#[test]
fn an_id_that_is_not_the_callers_is_named_and_still_accepted() {
    let temp = home();
    let folder = temp
        .path()
        .join("Library/Application Support/Claude/claude-code-sessions/account/org");
    fs::create_dir_all(&folder).unwrap();
    fs::write(
        folder.join("local_right.json"),
        json!({"sessionId": "local_right", "cliSessionId": "cli-1"}).to_string(),
    )
    .unwrap();
    let caller = [("CLAUDE_CODE_SESSION_ID", "cli-1")];
    let (code, out, err) = run_as(temp.path(), &caller, &open("alpha", "scratch-9"));
    assert_eq!(code, 0, "{out}{err}");
    assert!(
        err.contains("scratch-9 is not the id of this session, which is local_right"),
        "{err}"
    );
    let (code, _, err) = run_as(temp.path(), &caller, &open("beta", "local_right"));
    assert_eq!((code, err.as_str()), (0, ""));
}

#[test]
fn no_open_session_names_the_live_sessions() {
    let temp = home();
    ok(temp.path(), &open("alpha", "sess-a"));
    for args in [
        &["work", "session", "handoff", "wrong-id", "Synthetic status"][..],
        &["work", "session", "end", "wrong-id"][..],
        &["work", "session", "pr-state", "wrong-id", "ready"][..],
        &[
            "work",
            "claim",
            "take",
            "browser:sso",
            "--session",
            "wrong-id",
        ][..],
    ] {
        let (code, out, _) = run_as(temp.path(), &[], args);
        assert_eq!(code, 2, "{out}");
        assert!(out.contains("; live today: sess-a"), "{out}");
    }
    ok(
        temp.path(),
        &["work", "session", "handoff", "sess-a", "Synthetic status"],
    );
    ok(temp.path(), &["work", "session", "end", "sess-a"]);
    ok(temp.path(), &open("alpha", "sess-b"));
    let (_, out, _) = run_as(temp.path(), &[], &["work", "session", "end", "sess-a"]);
    assert!(
        out.contains("; the live session of its project is sess-b"),
        "{out}"
    );
}

#[test]
fn project_set_and_show_name_the_quiet_date() {
    let temp = home();
    let set = |date| {
        ok(
            temp.path(),
            &["work", "project", "set", "alpha", "--quiet-until", date],
        )
    };
    assert!(set("2026-12-01").contains(", quiet until 2026-12-01\n"));
    let show = ["work", "project", "show", "alpha"];
    assert!(ok(temp.path(), &show).contains("\n  quiet until 2026-12-01\n"));
    let listed = ok(temp.path(), &["work", "project", "list", "--all", "--json"]);
    assert!(listed.contains("2026-12-01"), "{listed}");
    assert!(!set("none").contains("quiet until"));
    assert!(!ok(temp.path(), &show).contains("quiet until"));
}

#[test]
fn end_all_leaves_a_saved_empty_id_and_an_explicit_end_closes_it() {
    let temp = home();
    save_empty_row(temp.path());
    ok(temp.path(), &open("alpha", "local_1a2b"));
    ok(
        temp.path(),
        &[
            "work",
            "session",
            "handoff",
            "local_1a2b",
            "Synthetic status",
        ],
    );
    let all = ["work", "session", "end", "--all"];
    let out = ok(temp.path(), &all);
    assert!(out.contains("ended local_1a2b"), "{out}");
    ok(
        temp.path(),
        &["work", "session", "handoff", "local_", "Synthetic status"],
    );
    assert!(ok(temp.path(), &all).contains("ended local_:"));
}

#[test]
fn tool_id_takes_priority_over_the_orca_wrapper() {
    for tool in ["CLAUDE_CODE_SESSION_ID", "CODEX_THREAD_ID"] {
        let temp = home();
        let caller = [(tool, "cli-1"), ("ORCA_AGENT_SESSION_ID", "wrapper")];
        let (code, _, err) = run_as(temp.path(), &caller, &open("alpha", "scratch-9"));
        assert_eq!(code, 0);
        assert!(err.contains("which is cli-1"), "{err}");
    }
}

#[test]
fn an_unclear_or_malformed_caller_id_is_never_named() {
    let temp = home();
    let two = [
        ("CLAUDE_CODE_SESSION_ID", "cli-1"),
        ("CODEX_THREAD_ID", "cli-2"),
    ];
    let (code, _, err) = run_as(temp.path(), &two, &open("alpha", "scratch-9"));
    assert_eq!((code, err.as_str()), (0, ""));
    let bad = [(
        "CLAUDE_CODE_SESSION_ID",
        "synthetic private words\nsecond line",
    )];
    let (code, _, err) = run_as(temp.path(), &bad, &open("beta", "scratch-8"));
    assert_eq!((code, err.as_str()), (0, ""));
    ok(temp.path(), &["work", "project", "add", "gamma"]);
    // The damaged id may be the caller's own: the parent's one is not the caller.
    let damaged = [
        ("CLAUDE_CODE_SESSION_ID", "synthetic damaged id"),
        ("CODEX_THREAD_ID", "cli-1"),
    ];
    let (code, _, err) = run_as(temp.path(), &damaged, &open("gamma", "scratch-7"));
    assert_eq!((code, err.as_str()), (0, ""));
}

#[test]
fn a_malformed_app_id_is_not_printed() {
    let temp = home();
    let folder = temp
        .path()
        .join("Library/Application Support/Claude/claude-code-sessions/account/org");
    fs::create_dir_all(&folder).unwrap();
    fs::write(
        folder.join("local_bad.json"),
        json!({"sessionId": "synthetic private\nwords", "cliSessionId": "cli-1"}).to_string(),
    )
    .unwrap();
    let caller = [("CLAUDE_CODE_SESSION_ID", "cli-1")];
    let (code, _, err) = run_as(temp.path(), &caller, &open("alpha", "scratch-9"));
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("which is cli-1."), "{err}");
    assert!(!err.contains("synthetic private"), "{err}");
}

#[test]
fn a_session_of_an_older_project_with_the_name_is_not_its_replacement() {
    let temp = home();
    ok(temp.path(), &open("alpha", "sess-a"));
    ok(
        temp.path(),
        &["work", "session", "handoff", "sess-a", "Synthetic status"],
    );
    ok(temp.path(), &["work", "session", "end", "sess-a"]);
    ok(temp.path(), &open("alpha", "sess-b"));
    let path = temp.path().join("data/work/sessions.json");
    let mut state: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    for row in state["sessions"].as_array_mut().unwrap() {
        if row["id"] == "sess-a" {
            row["project_incarnation"] = json!("older-project");
        }
    }
    fs::write(&path, state.to_string()).unwrap();
    let (_, out, _) = run_as(temp.path(), &[], &["work", "session", "end", "sess-a"]);
    assert!(out.contains("; live today: sess-b"), "{out}");
}
