//! Damaged imports must stop before the first write or external program.
mod common;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

fn snapshot(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut files = vec![];
    for entry in fs::read_dir(root).unwrap() {
        let p = entry.unwrap().path();
        if p.is_dir() {
            files.extend(snapshot(&p));
            files.push((p, vec![]));
        } else {
            files.push((p.clone(), fs::read(p).unwrap()));
        }
    }
    files.sort();
    files
}

fn put(root: &Path, file: &str, text: &str) {
    let path = root.join(file);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn run(root: &Path, args: &[&str]) -> std::process::Output {
    // Keep CLI handover diagnostics outside the data tree under test.
    let state = tempfile::tempdir().unwrap();
    Command::new(common::BIN)
        .args(args)
        .env_clear()
        .current_dir(root)
        .env("HOME", root)
        .env("XDG_STATE_HOME", state.path())
        .env("CAREERBREW_HOME", careerbrew_vault::test_home::marked(root))
        .env("PATH", root.join("traps"))
        .env("CAREERBREW_KEY_FILE", root.join("backup.key"))
        .env("CAREERBREW_NOW", "2026-11-20T09:00:00+00:00")
        .env("TZ", "UTC")
        .env("DO_NOT_TRACK", "1")
        .env("CAREERBREW_LLM", "off")
        .env("CAREERBREW_NOTIFY", "off")
        .output()
        .unwrap()
}

fn home() -> tempfile::TempDir {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    put(root, ".plaintext", "");
    put(root, "backup.key", "");
    for tool in [
        "python",
        "python3",
        "uv",
        "open",
        "xdg-open",
        "curl",
        "sendmail",
        "osascript",
    ] {
        let file = format!("traps/{tool}");
        put(root, &file, "#!/bin/sh\n: > \"$HOME/started\"\nexit 97\n");
        fs::set_permissions(root.join(file), fs::Permissions::from_mode(0o755)).unwrap();
    }
    dir
}

fn refuses(root: &Path, args: &[&str], want: &str) {
    let before = snapshot(root);
    let out = run(root, args);
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(out.stdout.is_empty(), "{out:?}");
    assert_eq!(
        String::from_utf8(out.stderr).unwrap(),
        format!("error: {want}. Nothing was changed.\n")
    );
    assert_eq!(snapshot(root), before);
}
/// Python's own words for a line without a field. Only its log row is saved.
fn lacks(root: &Path, args: &[&str], key: &str) {
    let data = || {
        let mut files = snapshot(root);
        files.retain(|(path, _)| !path.starts_with(root.join("logs")));
        files
    };
    let before = data();
    let out = run(root, args);
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        format!("error: line 3: missing {key} (fix: every event needs id, at, and title)\n")
    );
    assert_eq!(data(), before);
}
fn repaired(root: &Path, args: &[&str]) {
    let out = run(root, args);
    assert!(out.status.success(), "{out:?}");
    assert!(!root.join("started").exists());
}

#[test]
fn feed_checks_every_line_before_ingest() {
    let dir = home();
    let root = dir.path();
    let args = ["work", "feed", "add", "input.jsonl"];
    let row = r#"{"id":"a","at":"2026-11-20T08:00:00Z","title":"Synthetic","source":"chat"}"#;
    for (key, old) in [("id", "a"), ("title", "Synthetic")] {
        for value in ["[]", "{}", "false", "null"] {
            let bad = row.replace(&format!("\"{old}\""), value);
            put(root, "input.jsonl", &format!("{row}\n\n{bad}\n"));
            lacks(root, &args, key);
        }
    }
    for value in ["[]", "{}"] {
        let bad = row.replace("\"2026-11-20T08:00:00Z\"", value);
        put(root, "input.jsonl", &format!("{row}\n\n{bad}\n"));
        lacks(root, &args, "at");
    }
    for value in ["true", "[1]", r#"{"x":1}"#, "1.50"] {
        let bad = row.replace("\"2026-11-20T08:00:00Z\"", value);
        put(root, "input.jsonl", &format!("{row}\n\n{bad}\n"));
        refuses(root,&args,"input.jsonl, line 3: key at is not an ISO time (fix: write at as 2026-10-21T14:03:00Z)");
    }
    for value in ["123456", "\"2026-13-31\""] {
        put(
            root,
            "input.jsonl",
            &row.replace("\"2026-11-20T08:00:00Z\"", value),
        );
        refuses(root,&args,"input.jsonl, line 1: key at is not an ISO time (fix: write at as 2026-10-21T14:03:00Z)");
    }
    put(root, "input.jsonl", row);
    let projects = "work/projects.yaml";
    for broken in [
        "# synthetic\nprojects: *missing\n",
        "# synthetic\nprojects: [unclosed\n",
        "# synthetic\nprojects: {entry: []",
        "defaults: &empty {}\nprojects: &empty {}\n",
    ] {
        put(root, projects, broken);
        refuses(root, &args, "work/projects.yaml, line 2: key projects is not readable YAML (fix: restore it from a backup)");
    }
    put(root, projects, "defaults: &empty {}\nprojects: *empty\n");
    repaired(root, &args);
    let events = fs::read_to_string(root.join("work/feed/events.jsonl")).unwrap();
    let stored: serde_json::Value = serde_json::from_str(&events).unwrap();
    let expected: serde_json::Value = serde_json::from_str(row).unwrap();
    for key in ["id", "source", "at", "title"] {
        assert_eq!(stored[key], expected[key], "{key}");
    }
}

#[test]
fn learning_action_returns_the_same_repair() {
    // Isolate the server environment from concurrent CLI fixtures.
    if std::env::var_os("SYNTHETIC_ACTION_CHILD").is_some() {
        let error =
            careerbrew_web::actions_run::post("/api/actions/learn.list", &serde_json::json!({}))
                .expect("handed over")
                .expect_err("expected a web error");
        assert_eq!(error,(400,"error: learn/alpha/model.json, item 1: project record is not readable JSON (fix: restore it from a backup). Nothing was changed.".to_owned()));
        return;
    }
    let dir = home();
    let root = dir.path();
    put(root, "learn/alpha/manifest.json", r#"{"sources":[]}"#);
    put(root, "learn/alpha/model.json", "{");
    let sample =
        serde_json::json!({"token":"sample".repeat(5),"created":"2026-11-20T08:00:00+00:00"});
    put(root, "day/web-token.json", &sample.to_string());
    let before = snapshot(root);
    let state = tempfile::tempdir().unwrap();
    let out = Command::new(std::env::current_exe().unwrap())
        .env_clear()
        .args(["--exact", "learning_action_returns_the_same_repair"])
        .env("SYNTHETIC_ACTION_CHILD", "1")
        .env("CAREERBREW_NATIVE_BIN", common::BIN)
        .env("HOME", root)
        .env("XDG_STATE_HOME", state.path())
        .env("CAREERBREW_HOME", careerbrew_vault::test_home::marked(root))
        .env("PATH", root.join("traps"))
        .env("CAREERBREW_KEY_FILE", root.join("backup.key"))
        .env("CAREERBREW_NOW", "2026-11-20T09:00:00+00:00")
        .env("DO_NOT_TRACK", "1")
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stdout).contains("1 passed"));
    assert_eq!(snapshot(root), before);
}
#[test]
fn calendar_stops_before_a_plan_or_watch_turn() {
    let dir = home();
    let root = dir.path();
    let config = "day/calendars.yaml";
    let settings = "calendars:\n- kind: ics\n  path: ~/day/sample.ics\n";
    let file = "day/sample.ics";
    let good = "BEGIN:VCALENDAR\nVERSION:2.0\nEND:VCALENDAR\n";
    put(root, config, settings);
    for (bad, n, key) in [
        ("BEGIN:VCARD\nEND:VCARD\n", 1, "BEGIN"),
        (
            "BEGIN:VCALENDAR\nBEGIN:VCALENDAR\nEND:VEVENT\nEND:VCALENDAR\n",
            3,
            "END",
        ),
        ("BEGIN:VCALENDAR\nBEGIN:VEVENT\nEND:VCALENDAR\n", 2, "BEGIN"),
        (
            "BEGIN:VCALENDAR\nBEGIN:VEVENT\nEND:VTODO\nEND:VCALENDAR\n",
            3,
            "END",
        ),
        (
            "BEGIN:VCALENDAR\nEND:VCALENDAR\nSUMMARY:private\n",
            3,
            "END",
        ),
    ] {
        put(root, file, bad);
        for args in [
            &["day", "plan"][..],
            &["day", "watch", "once"],
            &["start", "--no-watch", "--no-web"],
        ] {
            refuses(root,args,&format!("{file}, line {n}: invalid calendar component at key {key} (fix: restore it from a backup)"));
        }
    }
    put(
        root,
        file,
        "BEGIN:VCALENDAR\nBEGIN:VCALENDAR\nEND:VCALENDAR\nEND:VCALENDAR\n",
    );
    repaired(root, &["day", "plan"]);
    put(root, file, good);
    repaired(root, &["day", "watch", "status"]);
    for bad in ["1", "100000000000000000000", "true", "2026-12-26", "1.5"] {
        put(root, config, &format!("{settings}  me: {bad}\n"));
        repaired(root, &["day", "watch", "status"]);
        refuses(root,&["day","watch","once"],"day/calendars.yaml, line 4: key me needs addresses (fix: write me as a list of email addresses)");
    }
    put(
        root,
        config,
        &format!("{settings}  me: [me@example.invalid]\n"),
    );
    repaired(root, &["day", "watch", "status"]);
    // Python reads any list as its text, so a nested one is not damage.
    put(root, config, &format!("{settings}  me: [[a]]\n"));
    repaired(root, &["day", "watch", "once"]);
}
#[test]
fn mapped_replies_and_saved_files() {
    let args = ["work", "feed", "transcript", "session.jsonl"];
    let session = |value: &str| {
        let result = serde_json::json!({"type":"user","timestamp":"2026-11-20T08:00:00Z","message":{"content":[{"type":"tool_result","tool_use_id":"t1","content":value}]}});
        format!(
            "{}\n\n{result}\n",
            r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"t1","name":"mcp__chat__search"}]}}"#
        )
    };
    let good = session(r#"{"id":"e","title":"Synthetic","at":"2026-11-20T08:00:00Z"}"#);
    let dir = home();
    let root = dir.path();
    put(
        root,
        "settings.yaml",
        "feed_tool_sources: ['mcp__chat__*=chat']\n",
    );
    for value in [
        "NaN",
        "Infinity",
        "-Infinity",
        "1e999",
        "9200000000000000000",
        r#""\ud800""#,
        "[1]",
    ] {
        put(
            root,
            "session.jsonl",
            &session(&format!("[{{\"type\":{value}}}]")),
        );
        refuses(root,&args,"session.jsonl, line 3: key content contains an unreadable tool reply (fix: restore it from a backup)");
    }
    put(root, "session.jsonl", &good);
    repaired(root, &args);
    for bad in ["[x]", "{x: y}"] {
        put(
            root,
            "work/team.yaml",
            &format!("team:\n- name: sample\n  chat: {bad}\n"),
        );
        refuses(
            root,
            &args,
            "work/team.yaml, line 3: key chat needs text (fix: write chat as a quoted string)",
        );
    }
    put(root, "work/team.yaml", "team: []\n");
    repaired(root, &args);
    for bad in ["[1]", "{", "true"] {
        put(root, "work/memory-sync.json", bad);
        refuses(root,&args,"work/memory-sync.json, item 1: memory-sync needs a JSON object (fix: restore it from a backup)");
    }
    put(root, "work/memory-sync.json", "{}");
    repaired(root, &args);
}

#[test]
fn deck_and_model_damage() {
    let dir = home();
    let root = dir.path();
    let args = ["learn", "list"];
    put(root, "learn/alpha/manifest.json", r#"{"sources":[]}"#);
    let file = "learn/alpha/srs/decks/concepts.yaml";
    for bad in ["[2026-11-20]", "{x: 2026-11-20}", "[]", "{}"] {
        put(root, file, &format!("cards:\n- topic: core\n  id: {bad}\n"));
        refuses(
            root,
            &args,
            &format!(
                "{file}, line 3: key id needs a single value (fix: write id as a quoted string)"
            ),
        );
    }
    put(root, file, "cards: *missing\n");
    refuses(
        root,
        &args,
        &format!("{file}, line 1: key cards is not readable YAML (fix: restore it from a backup)"),
    );
    put(root, file, "cards: [{id: 'a', topic: core}]\n");
    repaired(root, &args);
    for bad in [
        "{".to_owned(),
        format!("{}{}", "[".repeat(200), "]".repeat(200)),
    ] {
        put(root, "learn/alpha/model.json", &bad);
        refuses(root,&args,"learn/alpha/model.json, item 1: project record is not readable JSON (fix: restore it from a backup)");
    }
    put(root, "learn/alpha/model.json", "{}");
    repaired(root, &args);
}
