//! Each expected value is the output of the same `day/log.py` function for
//! the same synthetic input (#1073).
use careerbrew_day::{log_parts, pm_checks, pm_text};
use serde_json::{json, Value};
use std::collections::BTreeMap;

fn owned(values: &[&str]) -> Vec<String> {
    values.iter().map(|v| (*v).to_owned()).collect()
}

#[test]
fn refs_and_evidence_links_read_like_python() {
    assert_eq!(
        log_parts::refs(&["PROJ-12 and #3, proj-1", "see #3, OPS-7 é#4 #5a"]),
        ["PROJ-12", "#3", "OPS-7", "#4"]
    );
    let mut rows = vec![
        json!({"id": "a", "url": "u"}),
        json!({"id": "b", "url": ""}),
    ];
    assert_eq!(
        log_parts::links_of(&rows),
        BTreeMap::from([("a".to_owned(), "u".to_owned())])
    );
    rows.push(json!({"url": "w"}));
    assert!(log_parts::links_of(&rows).is_empty());
}

#[test]
fn meeting_notes_skip_a_standup() {
    let rows = [
        json!({"id": "m1", "kind": "meeting", "led": true, "title": "Design"}),
        json!({"id": "m2", "kind": "meeting", "led": true, "title": "Daily stand-up"}),
    ];
    let events = [
        json!({"id": "e1", "kind": "meeting-notes", "thread": "m1"}),
        json!({"id": "e2", "kind": "meeting-notes", "thread": "m2"}),
    ];
    let originals = BTreeMap::from([
        (
            "e1".to_owned(),
            json!({"original": {"goal": "  pick\n a  cache ", "outcome": "done"}}),
        ),
        ("e2".to_owned(), json!({"original": {"goal": "x"}})),
    ]);
    assert_eq!(
        log_parts::meeting_notes(&rows, &events, &originals),
        BTreeMap::from([(
            "m1".to_owned(),
            "goal: pick a cache, outcome: done".to_owned()
        )])
    );
}

#[test]
fn a_write_time_rounds_like_python() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("f");
    let at = std::time::UNIX_EPOCH + std::time::Duration::new(1_800_000_059, 999_999_999);
    std::fs::File::create(&path)
        .unwrap()
        .set_modified(at)
        .unwrap();
    let zone = chrono_tz::America::Toronto;
    assert_eq!(
        log_parts::written_at(&path, zone).unwrap(),
        "2027-01-15T03:01-05:00"
    );
    assert_eq!(
        log_parts::written_at(&dir.path().join("no"), zone).unwrap(),
        ""
    );
}

// The only test here that reads the data root, so it alone sets it.
#[test]
fn the_ladder_grades_the_draft_lines() {
    let home = tempfile::tempdir().unwrap();
    std::env::set_var("CAREERBREW_HOME", home.path());
    assert_eq!(log_parts::ladder("x", "nope", "senior").unwrap(), json!({}));
    let graded = log_parts::ladder(
        "Led the design review\n\nfixed an incident",
        "generic-swe",
        "senior",
    )
    .unwrap();
    assert_eq!(
        graded["lines"],
        json!([
            {"line": "Led the design review", "dims": ["design", "collaboration"]},
            {"line": "fixed an incident", "dims": ["quality", "ownership"]},
        ])
    );
}

#[test]
fn plain_words_labels_and_states_read_like_python() {
    let ticket = pm_text::Ticket::new(&[], &[]);
    for (title, want) in [
        (
            "fix(cache): Speed up the index for PROJ-12",
            "speed up the index",
        ),
        ("Add UTF-8 names (#4, PR #5) in", "add UTF-8 names ( , PR )"),
        ("ÉCOLE guide t0001", "ÉCOLE guide"),
        (
            "Write a very long guide about the cache and its index layout",
            "write a very long guide about…",
        ),
    ] {
        assert_eq!(pm_text::plain(title, 30, &ticket), want);
    }
    let states = [
        json!({"isDraft": true}),
        json!({"kind": "pr", "state": "OPEN"}),
        json!({"kind": "github", "state": "closed"}),
        json!({"kind": "pr", "state": "closed", "merged_at": "x"}),
        json!({"title": "[draft] x"}),
    ]
    .iter()
    .map(pm_text::state_note)
    .collect::<Vec<_>>();
    assert_eq!(
        states,
        [
            "In draft",
            "Open PR",
            "Closed PR; merge not confirmed",
            "",
            "In draft"
        ]
    );
    let url = json!({"url": "https://github.com/org/u/pull/1"});
    assert_eq!(pm_text::label(&url, "", &ticket), "u");
    assert_eq!(pm_text::label(&json!({}), "OPS-7 x", &ticket), "OPS");
    let both = json!({"priority": "p", "project": "q"});
    assert_eq!(pm_text::label(&both, "", &ticket), "p");
    assert_eq!(
        pm_text::few(&owned(&["a", "b", "c", "d"])),
        "a, b, and 2 more"
    );
    assert_eq!(pm_text::all(&owned(&["a", "b", "c"])), "a, b, and c");
    let ten = (0..10).map(|i| i.to_string()).collect::<Vec<_>>();
    assert_eq!(pm_text::all(&ten), "0, 1, 2, 3, 4, 5, 6, 7, and 2 more");
}

#[test]
fn a_done_phrase_reads_like_python() {
    let items: Vec<Value> = vec![
        json!({"noun": "PR", "title": "chore: bump lint", "repo": "org/b"}),
        json!({"noun": "PR", "title": "feat: Add search", "repo": "org/a", "promise_done": true}),
        json!({"noun": "commit", "title": "Fix index", "repo": "app"}),
        json!({"noun": "led meeting", "title": "Design review", "meeting_summary": "goal: pick"}),
        json!({"noun": "launch", "title": "team", "url": "https://example.com/l"}),
        json!({"noun": "meeting", "title": "Sync"}),
        json!({"noun": "check-in", "title": "infra", "url": ""}),
        json!({"noun": "review", "title": "r", "reviews": 2}),
    ];
    assert_eq!(
        pm_text::done_phrase(&items, "app", &pm_text::Ticket::new(&[], &[])),
        "launched ([announced in #team](https://example.com/l)), led design review (goal: pick), add search, fix index, and bump lint (2 PRs and 1 commit in 2 repos (a, b)), 1 meeting, checked in on #infra, reviewed 2 PRs"
    );
}

#[test]
fn content_rules_with_done_work_read_like_python() {
    let done = [("Shipped".to_owned(), owned(&["docs: Guide"]))];
    let rows = [json!({"title": "Draft PR: Cache index", "repo": "org/app"})];
    let text = "app: cache index, next: Guide and tests; overdue: x\u{2028}app: cache index in draft.\nStatus: no action needed.\nETA 2 days left, 3x faster";
    let found = pm_checks::content_checks_for(text, &done, &rows, &[]);
    let got = found
        .iter()
        .map(|check| (check.rule, check.line.as_str()))
        .collect::<Vec<_>>();
    let first = "app: cache index, next: Guide and tests; overdue: x";
    assert_eq!(
        got,
        [
            ("draft-state", first),
            ("next-done", first),
            ("no-action", "Status: no action needed."),
            ("time-estimate", "ETA 2 days left, 3x faster"),
            ("number-without-evidence", "ETA 2 days left, 3x faster"),
        ]
    );
}
