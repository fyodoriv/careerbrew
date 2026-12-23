//! Compare a populated feed against Python, including its side effects.
mod common;
use common::*;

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
