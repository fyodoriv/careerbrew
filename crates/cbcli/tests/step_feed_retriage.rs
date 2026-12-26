//! Re-evaluate a retained original in the same synthetic home on both paths.
mod common;
#[path = "common/oracle.rs"]
mod oracle;

use common::*;
use oracle::{compare_live, prepare_setup};

const EVENTS: (&str, &str) = (
    "work/feed/events.jsonl",
    r#"{"id":"e1","source":"mail","kind":"mail","at":"2026-11-19T16:00:00Z","title":"Report","actor":"other","actor_id":"u1","to_me":true,"channel":"","from":"","status":"","importance":"","url":"","thread":"","tags":[],"project":"","triage":"fyi","marked":true,"ask_mark":"done","agent_analysis":{"summary":"Recorded"},"research":[{"url":"https://example.com/t","summary":"Kept"}]}
{"id":"old","source":"mail","kind":"mail","at":"2026-10-01T08:00:00Z","triage":"fyi","title":"Pruned"}
"#,
);
const ORIGINAL: (&str, &str) = (
    "work/feed/originals.jsonl",
    r#"{"id":"e1","at":"2026-11-19T16:00:00Z","text":"Read https://example.com/t"}
"#,
);
const RULE: (&str, &str) = (
    "work/feed-rules.yaml",
    "rules: [{name: read, when: {source: mail}, triage: act}]\n",
);
const PLAIN: (&str, &str) = (".plaintext", "");
const ARGS: &[&str] = &["work", "feed", "retriage"];
fn home(files: &'static [(&'static str, &'static str)]) -> Home {
    strict("2026-11-20T09:00:00+00:00");
    prepare_setup(&Setup {
        id: "retriage-stored",
        cli: &[],
        files,
    })
}

#[test]
fn changed_rule_keeps_owner_decisions_links_and_review() {
    let h = home(&[
        PLAIN,
        EVENTS,
        ORIGINAL,
        RULE,
        ("sensitive-terms.txt", "originals\n"),
    ]);
    let (out, _) = compare_live(&h, ARGS, true, "changed rule");
    assert_eq!(out.code, Some(0));
    assert!(out.stdout.contains("[REDACTED]"));
    assert!(out.stdout.ends_with("1 changed\n"));
    let text = std::fs::read_to_string(h.data.join(EVENTS.0)).unwrap();
    let rows: Vec<serde_json::Value> = text
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect();
    assert_eq!(rows[0]["triage"], "fyi");
    let row = &rows[1];
    assert_eq!(row["triage"], "act");
    assert_eq!(row["personal"], true);
    assert_eq!(row["ask_mark"], "done");
    assert_eq!(row["research"][0]["summary"], "Kept");
    assert_eq!(row["agent_analysis"]["summary"], "Recorded");
}

#[test]
fn missing_original_leaves_rows_alone_and_broken_inputs_refuse() {
    let h = home(&[PLAIN, EVENTS, RULE]);
    let (out, _) = compare_live(&h, ARGS, true, "nothing retained");
    assert_eq!(out.code, Some(0));
    assert_eq!(
        std::fs::read_to_string(h.data.join(EVENTS.0)).unwrap(),
        EVENTS.1
    );
    let h = home(&[PLAIN, EVENTS, ("work/feed/originals.jsonl", "{")]);
    assert_refused_unwritten(&h, ARGS, "damaged original");
    let h = home(&[
        PLAIN,
        EVENTS,
        ORIGINAL,
        ("work/feed-rules.yaml", "rules: ["),
    ]);
    assert_refused_unwritten(&h, ARGS, "damaged rules");
}

#[test]
fn repeated_stars_match_channels_and_meeting_notes_are_not_launches() {
    let h = home(&[
        PLAIN,
        (
            EVENTS.0,
            r#"{"id":"alert","at":"2026-11-19T16:00:00Z","source":"chat","kind":"message","channel":"alerts-api","title":"Notice","actor":"other","triage":"fyi"}
{"id":"notes","at":"2026-11-19T17:00:00Z","source":"chat","kind":"meeting-notes","channel":"garden","title":"Notes","actor":"me","triage":"fyi"}
"#,
        ),
        (
            ORIGINAL.0,
            r#"{"id":"alert","at":"2026-11-19T16:00:00Z","text":"Notice"}
{"id":"notes","at":"2026-11-19T17:00:00Z","text":"Released today"}
"#,
        ),
        (
            RULE.0,
            "rules: [{name: ignore, when: {channel: 'alerts-**'}, triage: noise}]\n",
        ),
    ]);
    let (out, _) = compare_live(&h, ARGS, true, "channel and notes");
    assert_eq!(out.code, Some(0));
    let saved = std::fs::read_to_string(h.data.join(EVENTS.0)).unwrap();
    let rows: Vec<serde_json::Value> = saved
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect();
    assert_eq!(rows[0]["triage"], "noise");
    assert_ne!(rows[1]["signal"], "launch");
}

#[test]
fn an_unclosed_bracket_is_literal_in_a_personal_rule() {
    let h = home(&[
        PLAIN,
        (
            EVENTS.0,
            r#"{"id":"e1","source":"mail","kind":"mail","at":"2026-11-19T16:00:00Z","title":"[External] Follow-up","actor":"other","triage":"fyi"}
"#,
        ),
        ORIGINAL,
        (
            RULE.0,
            "rules: [{name: outside, when: {title: '[External*'}, personal: true}]\n",
        ),
    ]);
    let (out, _) = compare_live(&h, ARGS, true, "literal opening bracket");
    assert_eq!(out.code, Some(0));
    let saved = std::fs::read_to_string(h.data.join(EVENTS.0)).unwrap();
    let row: serde_json::Value = serde_json::from_str(&saved).unwrap();
    assert_eq!(row["personal"], true);
}
