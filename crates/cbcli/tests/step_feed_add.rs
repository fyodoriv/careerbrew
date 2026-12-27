//! File ingest against recorded Python answers. All inputs are synthetic.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
use common::*;
use oracle::{compare_live, prepare_setup};

const OLD: (&str, &str) = (
    "work/feed/events.jsonl",
    r#"{"id":"a","source":"mail","title":"Initial","at":"2026-11-20T08:00:00Z","marked":true,"personal":true,"triage":"fyi"}
"#,
);
const UPDATE: &str = r#"{"id":"a","source":"mail","title":"Revised","at":"2026-11-20T08:00:00Z"}
{"id":"b","source":"mail","title":"Request","at":"2026-11-20T08:15:00Z","text":"Review the patch?","to_me":true}
"#;
fn home(files: &'static [(&'static str, &'static str)]) -> Home {
    strict("2026-11-20T09:00:00+00:00");
    prepare_setup(&Setup {
        id: "feed-input",
        cli: &[],
        files,
    })
}

#[test]
fn file_import_updates_marked_rows_and_keeps_new_originals() {
    let h = home(&[
        (".plaintext", ""),
        OLD,
        ("in/events.jsonl", UPDATE),
        ("sensitive-terms.txt", "originals\n"),
    ]);
    let file = h.data.join("in/events.jsonl");
    let args = ["work", "feed", "add", file.to_str().unwrap()];
    let (out, _) = compare_live(&h, &args, true, "new and changed");
    assert_eq!(out.code, Some(0));
    assert!(out.stdout.contains("added 1 event(s), updated 1"));
    assert!(out.stdout.contains("[REDACTED]"));
    let originals = std::fs::read_to_string(h.data.join("work/feed/originals.jsonl")).unwrap();
    assert!(originals.contains("Review the patch?"));
    let events = std::fs::read_to_string(h.data.join(OLD.0)).unwrap();
    assert_eq!(events.lines().count(), 2);
    assert!(events.contains("\"marked\": true"));
}

#[test]
fn plugin_ids_are_scoped_and_bad_lines_do_not_change_the_store() {
    let h = home(&[
        (".plaintext", ""),
        OLD,
        ("in/events.jsonl", UPDATE),
        (
            "plugins.lock.json",
            r#"{"plugins":{"example-plugin":{"name":"example-plugin","version":"1"}}}"#,
        ),
        (
            "plugins/example-plugin/careerbrew-plugin.yaml",
            "name: example-plugin\nversion: '1'\npolicy:\n  agent_may_read_business: false\n",
        ),
    ]);
    let file = h.data.join("in/events.jsonl");
    let args = [
        "work",
        "feed",
        "add",
        file.to_str().unwrap(),
        "--plugin",
        "example-plugin",
    ];
    let (out, _) = compare_live(&h, &args, true, "scoped ids");
    assert_eq!(out.code, Some(0));
    assert!(std::fs::read_to_string(h.data.join(OLD.0))
        .unwrap()
        .contains("example-plugin:b"));

    let h = home(&[
        (".plaintext", ""),
        OLD,
        (
            "in/events.jsonl",
            "{\"id\":\"x\",\"at\":\"2026-11-20T08:00:00Z\",\"title\":\"New\"}\n{\n",
        ),
    ]);
    let file = h.data.join("in/events.jsonl");
    restore(&h);
    assert_damage(
        &h,
        &["work", "feed", "add", file.to_str().unwrap()],
        "error: in/events.jsonl, line 2: invalid JSON (fix: write one JSON object per line with id, at and title). Nothing was changed.",
    );
}

#[test]
fn reimport_keeps_the_project_name_and_large_original_values() {
    let h = home(&[
        (".plaintext", ""),
        (
            OLD.0,
            r#"{"id":"a","source":"mail","title":"Initial","at":"2026-11-20T08:00:00Z","project":"Atlas"}
"#,
        ),
        (
            "in/events.jsonl",
            r#"{"id":"a","source":"mail","title":"Revised","at":"2026-11-20T08:00:00Z","project":{"title":null,"name":"Atlas"},"original":{"counter":18446744073709551617}}
"#,
        ),
    ]);
    let file = h.data.join("in/events.jsonl");
    let (out, _) = compare_live(
        &h,
        &["work", "feed", "add", file.to_str().unwrap()],
        true,
        "project fallback",
    );
    assert_eq!(out.code, Some(0));
    let events = std::fs::read_to_string(h.data.join(OLD.0)).unwrap();
    assert!(events.contains(r#""project": "Atlas""#));
    let originals = std::fs::read_to_string(h.data.join("work/feed/originals.jsonl")).unwrap();
    assert!(originals.contains("18446744073709551617"));
}

#[test]
fn plugin_meeting_notes_have_no_launch_signal() {
    let h = home(&[
        (".plaintext", ""),
        OLD,
        (
            "in/notes.jsonl",
            r#"{"id":"notes","at":"2026-11-20T08:20:00Z","actor":"me","channel":"garden","kind":"meeting-notes","title":"Review","text":"Pilot is live"}
"#,
        ),
        (
            "plugins.lock.json",
            r#"{"plugins":{"example-plugin":{"name":"example-plugin","version":"1"}}}"#,
        ),
        (
            "plugins/example-plugin/careerbrew-plugin.yaml",
            "name: example-plugin\nversion: '1'\npolicy:\n  agent_may_read_business: false\n",
        ),
    ]);
    let file = h.data.join("in/notes.jsonl");
    let (out, _) = compare_live(
        &h,
        &[
            "work",
            "feed",
            "add",
            file.to_str().unwrap(),
            "--plugin",
            "example-plugin",
        ],
        true,
        "meeting notes",
    );
    assert_eq!(out.code, Some(0));
    let saved = std::fs::read_to_string(h.data.join(OLD.0)).unwrap();
    let note: serde_json::Value = serde_json::from_str(saved.lines().last().unwrap()).unwrap();
    assert_eq!(note["kind"], "meeting-notes");
    assert_eq!(note["signal"], "");
}
