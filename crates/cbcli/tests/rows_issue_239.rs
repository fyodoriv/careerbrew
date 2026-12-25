//! Cases of `tests/unit/test_issue_239.py` (#2075): the feed import, then the
//! production day build into the PM draft. Synthetic data only.

use serde_json::{json, Value};
use std::path::Path;
use std::process::Command;

const NOW: &str = "2026-10-21T17:00:00";

/// A synthetic plain home with one ranked project.
fn home() -> tempfile::TempDir {
    let temp = tempfile::tempdir().unwrap();
    put(temp.path(), ".plaintext", "");
    put(
        temp.path(),
        "settings.yaml",
        "timezone: Etc/UTC\nrun_pages: false\nproject_priority:\n- billing=acme/billing|*billing*\n",
    );
    temp
}

fn put(home: &Path, name: &str, text: &str) {
    let path = home.join("data").join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// The data files of a home, named when a command hands over.
fn listing(dir: &std::path::Path, out: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            listing(&path, out);
        } else {
            out.push(path.display().to_string());
        }
    }
}

fn ok(home: &Path, args: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
        .args(args)
        .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", home)
        .env("CAREERBREW_HOME", home.join("data"))
        .env("CAREERBREW_KEY_FILE", home.join("synthetic.key"))
        .env("CAREERBREW_EVENTS", "off")
        .env("CAREERBREW_LLM", "off")
        .env("CAREERBREW_NOW", NOW)
        .env("DO_NOT_TRACK", "1")
        .env("TZ", "UTC")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stdout).into_owned();
    assert_eq!(
        out.status.code(),
        Some(0),
        "{args:?}: {said}{} {:?}",
        String::from_utf8_lossy(&out.stderr),
        {
            let mut files = Vec::new();
            listing(&home.join("data"), &mut files);
            files
        }
    );
    said
}

fn jsonl(rows: &[Value]) -> String {
    rows.iter().map(|row| format!("{row}\n")).collect()
}

/// A message of the owner in a channel, with `changes` on top.
fn post(id: &str, text: &str, changes: Value) -> Value {
    let channel = changes["channel"].as_str().unwrap_or("billing-news");
    let tail = &id[id.len() - 4..];
    let mut row = json!({"id": id, "source": "slack", "kind": "message",
        "at": "2026-10-21T15:00:00Z", "title": format!("You wrote in #{channel}"),
        "actor": "me", "channel": channel,
        "url": format!("https://chat.example.com/archives/C1/p{tail}"),
        "thread": id, "text": text});
    let fields = row.as_object_mut().unwrap();
    for (key, value) in changes.as_object().unwrap() {
        fields.insert(key.clone(), value.clone());
    }
    row
}

/// The PM draft of the day after these results and feed events.
fn draft(results: &[Value], events: &[Value]) -> String {
    let temp = home();
    let home = temp.path();
    if !results.is_empty() {
        put(home, "day/2026-10-21.jsonl", &jsonl(results));
    }
    if !events.is_empty() {
        put(home, "in/events.jsonl", &jsonl(events));
        let file = home.join("data/in/events.jsonl");
        ok(home, &["work", "feed", "add", file.to_str().unwrap()]);
    }
    let text = ok(home, &["__web-daylog"]);
    let build: Value = serde_json::from_str(&text).unwrap_or_else(|e| panic!("{e}: {text}"));
    build["pm"]["body"].as_str().unwrap().to_owned()
}

fn result(id: &str, kind: &str, title: &str) -> Value {
    json!({"id": id, "at": "2026-10-21T09:00", "kind": kind, "title": title,
        "source": "evidence", "origin": "user"})
}

#[test]
fn a_launch_post_leads_its_projects_line_with_a_link() {
    let body = draft(
        &[result("pr:acme/billing#4", "pr", "Export invoices (#4)")],
        &[post(
            "slack:C1:1.0001",
            "Billing export is now live for every team!",
            json!({}),
        )],
    );
    assert_eq!(body.lines().count(), 1, "{body}");
    let head = "billing: launched ([announced in #billing-news](https://chat.example.com/archives/C1/p0001)), export invoices";
    assert!(body.starts_with(head), "{body}");
    assert_eq!(careerbrew_day::pm_checks::unlinked_refs(&body), 0, "{body}");
}

#[test]
fn an_own_reply_in_a_group_thread_is_a_check_in() {
    let body = draft(
        &[],
        &[post(
            "slack:C1:2.0002",
            "Status: on track, next review Friday",
            json!({"thread": "slack:C1:1.0000", "channel": "billing-initiative"}),
        )],
    );
    assert_eq!(
        body,
        "billing: checked in on [#billing-initiative](https://chat.example.com/archives/C1/p0002)."
    );
}

#[test]
fn a_dm_a_personal_post_or_someone_elses_post_adds_nothing() {
    let body = draft(
        &[],
        &[
            post(
                "slack:D1:3.0003",
                "we are now live",
                json!({"kind": "dm", "channel": ""}),
            ),
            post(
                "slack:C1:4.0004",
                "my side project is now live",
                json!({"personal": true}),
            ),
            post(
                "slack:C1:5.0005",
                "billing is now live",
                json!({"actor": "other"}),
            ),
        ],
    );
    assert_eq!(body, "Nothing recorded yet.");
}

#[test]
fn a_reply_to_an_ask_is_not_a_check_in() {
    let body = draft(
        &[],
        &[
            post(
                "slack:C1:1.0000",
                "<@U1> can you look?",
                json!({"actor": "other", "kind": "mention", "to_me": true,
                    "title": "Mention from sam"}),
            ),
            post(
                "slack:C1:2.0002",
                "done, see the PR",
                json!({"thread": "slack:C1:1.0000", "channel": "billing-initiative"}),
            ),
        ],
    );
    assert_eq!(body, "Nothing recorded yet.");
}

#[test]
fn meeting_notes_require_the_exact_work_meeting() {
    let mut meeting = result("meeting:1", "meeting", "Billing planning");
    meeting["led"] = json!(true);
    for (thread, personal, visible) in [
        ("meeting:1", false, true),
        ("meeting:2", false, false),
        ("meeting:1", true, false),
    ] {
        let notes = post(
            "notes:1",
            "",
            json!({"thread": thread, "kind": "meeting-notes", "personal": personal,
                "original": {"goal": "Agree scope", "outcome": "Approved pilot"}}),
        );
        let body = draft(std::slice::from_ref(&meeting), &[notes]).to_lowercase();
        assert!(!body.contains("checked in"), "{thread} {personal}: {body}");
        for words in ["agree scope", "approved pilot"] {
            assert_eq!(body.contains(words), visible, "{thread} {personal}: {body}");
        }
    }
}
