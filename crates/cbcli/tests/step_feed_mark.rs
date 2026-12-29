//! A populated feed against recorded Python answers, side effects included.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
use common::*;
use oracle::{compare_live, prepare_setup};

const ID: &str = "slack:sample:123.456";
const EVENTS: (&str, &str) = (
    "work/feed/events.jsonl",
    r#"{"id":"slack:sample:123.456","at":"2026-11-19T20:00:00Z","triage":"mine","evidence_rule":true,"ask_mark":"done","ask_marked_at":"2026-11-19T20:01:00Z"}
{"id":"older","at":"2026-11-19T16:00:00Z","triage":"fyi"}
"#,
);
const PLAIN: (&str, &str) = (".plaintext", "");
fn home(files: &'static [(&'static str, &'static str)]) -> Home {
    strict("2026-11-20T09:00:00+00:00");
    prepare_setup(&Setup {
        id: "mark",
        cli: &[],
        files,
    })
}

#[test]
fn ask_marks_and_owner_override_match_python() {
    let h = home(&[PLAIN, EVENTS, ("sensitive-terms.txt", "sample\n")]);
    for value in ["ask", "done", "not-ask", "work"] {
        let (out, _) = compare_live(&h, &["work", "feed", "mark", ID, value], true, value);
        assert_eq!(out.code, Some(0));
        assert!(out.stdout.contains("[REDACTED]"));
        assert!(!out.stdout.contains("sample"));
    }
    for value in ["done", "personal"] {
        let (out, _) = compare_live(&h, &["work", "feed", "mark", "missing", value], true, value);
        assert_eq!(out.code, Some(2));
    }
}

#[test]
fn personal_drops_the_alias_but_keeps_other_evidence() {
    let h = home(&[
        PLAIN,
        EVENTS,
        (
            "work/evidence.jsonl",
            r#"{"id":"slack:123.456"}
{"id":"slack:sample:123.456"}
{"id":"other"}
"#,
        ),
    ]);
    let args = ["work", "feed", "mark", ID, "personal"];
    let (out, _) = compare_live(&h, &args, true, "personal");
    assert_eq!(out.code, Some(0));
    assert!(out.stdout.contains("2 evidence row(s) removed"));
    let evidence = std::fs::read_to_string(h.data.join("work/evidence.jsonl")).unwrap();
    assert_eq!(evidence.trim(), r#"{"id": "other"}"#);
    let h = home(&[PLAIN, EVENTS, ("work/memory-sync.json", "{")]);
    assert_refused_unwritten(&h, &args, "broken project memory");
}

#[test]
fn personal_forgets_only_the_recorded_note() {
    use careerbrew_memory::digest;
    let h = home(&[
        PLAIN,
        EVENTS,
        ("settings.yaml", "project_memory_sync: false\n"),
        ("notes.md", "- retain\n- linked\n"),
    ]);
    let path = h.data.join("notes.md");
    let state = serde_json::json!({"files":{(path.to_str().unwrap()):{"notes":{(digest("slack:123.456")):[digest("- linked"),"2026-11-19"]}}}});
    let snap = h.data.parent().unwrap().with_file_name("snap").join("data");
    std::fs::write(snap.join("work/memory-sync.json"), state.to_string()).unwrap();
    let (out, _) = compare_live(
        &h,
        &["work", "feed", "mark", ID, "personal"],
        true,
        "forget note",
    );
    assert_eq!(out.code, Some(0));
    assert!(out.stdout.contains("1 project memory note(s) removed"));
    assert_eq!(std::fs::read_to_string(path).unwrap(), "- retain\n");
}

#[test]
fn personal_reports_ambiguous_legacy_notes_and_keeps_the_record() {
    // A legacy record without ownership used to disappear even with two matches.
    use careerbrew_memory::digest;
    let h = home(&[
        PLAIN,
        EVENTS,
        ("settings.yaml", "project_memory_sync: false\n"),
        ("notes.md", "- linked\n- linked\n"),
    ]);
    restore(&h);
    let path = h.data.join("notes.md");
    let state = h.data.join("work/memory-sync.json");
    let record = serde_json::json!({"files":{(path.to_str().unwrap()):{"notes":{(digest("slack:123.456")):[digest("- linked"),"2026-11-19"]}}}});
    std::fs::write(&state, record.to_string()).unwrap();
    let out = observe_current(&h, &["work", "feed", "mark", ID, "personal"], &Side::Native);
    assert_eq!(out.code, Some(0));
    assert!(
        out.stdout.contains("notes.md") && out.stdout.contains("multiple"),
        "{out:?}"
    );
    assert_eq!(
        std::fs::read_to_string(path).unwrap(),
        "- linked\n- linked\n"
    );
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&std::fs::read(state).unwrap()).unwrap(),
        record
    );
}

#[test]
fn personal_forgets_a_missing_note_without_counting_a_removed_line() {
    use careerbrew_memory::digest;
    let h = home(&[
        PLAIN,
        EVENTS,
        ("settings.yaml", "project_memory_sync: false\n"),
    ]);
    let path = h.data.join("moved.md");
    let record = digest("slack:123.456");
    let state = serde_json::json!({"files":{(path.to_str().unwrap()):{"notes":{(record.clone()):[digest("- linked"),"2026-11-19"]}}}});
    let snap = h.data.parent().unwrap().with_file_name("snap").join("data");
    std::fs::write(snap.join("work/memory-sync.json"), state.to_string()).unwrap();
    let (out, _) = compare_live(
        &h,
        &["work", "feed", "mark", ID, "personal"],
        true,
        "missing note",
    );
    assert_eq!(out.code, Some(0));
    assert!(!out.stdout.contains("project memory note(s) removed"));
    assert!(!path.exists());
    let saved = std::fs::read_to_string(h.data.join("work/memory-sync.json")).unwrap();
    assert!(!saved.contains(&record));
}
