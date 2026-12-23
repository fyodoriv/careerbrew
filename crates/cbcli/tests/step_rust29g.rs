//! Parity cases for rust-29g: the real-home inputs `"work.focus"`,
//! `"day.pm-grade"` and `"day.send"` now read natively.
//!
//! Those are the inbox's decisions and signal resets (the order of the
//! open questions), the `timezone` and `pm_slack` settings, files these
//! commands never read (`telemetry.json`, `day/loops.json`,
//! `work/feed/feed-cycle.json`), `day pm-grade --record` and `day send
//! --text`. Each case compares the native result with recorded Python
//! output, exit code, files and events. One test owns the suite clock.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
use oracle::{assert_same, prepare_setup};

use common::*;

const FORMS: &[&[&str]] = &[
    &["work", "focus"],
    &["day", "pm-grade"],
    &["day", "pm-grade", "--json"],
    &["day", "pm-grade", "--record"],
    &["day", "pm-grade", "--json", "--record"],
    &["day", "send"],
    &["day", "send", "--via", "slack"],
    &["day", "send", "--via", "email"],
];

/// Plaintext data files, so a case can write the inbox as JSON.
const PLAIN: (&str, &str) = (".plaintext", "");

/// A Slack channel, a zone name and an email route.
const SETTINGS: &str = "pm_slack: '#synthetic-updates'
timezone: America/New_York
pm_email: pm@example.com
";

/// Plain titles: a tagged task the ladder grades, untagged ones, a due
/// date, and a done task.
const TASKS: &str = "tasks:
- id: t001
  title: Ship the synthetic billing export
  impact: 5
  urgency: 3
  estimate_h: 2
  competencies: [delivery]
  due: '2026-12-04'
  status: open
- id: t002
  title: Write a design doc for the synthetic cache
  impact: 4
  urgency: 2
  estimate_h: 1.5
  competencies: [collaboration]
  status: open
- id: t003
  title: Review the synthetic teammate's change
  impact: 3
  estimate_h: 0.5
  status: open
- id: t004
  title: Finished synthetic chore
  status: done
";

/// Three open questions, then decisions: two dismissals of the first
/// question's kind and source, one Dismiss all of two rows (counts once),
/// an accepted question of the third kind, and a dismissal too old to
/// count. The weights put the third question first and the first last.
const INBOX: &str = r#"{"items": [
 {"id": "question-aaaa0001", "type": "question", "kind": "impact", "status": "open", "text": "Which synthetic change mattered most?", "data": {"source": "pr"}, "created_at": "2026-12-01T09:00:00+00:00"},
 {"id": "question-aaaa0002", "type": "question", "kind": "competency", "status": "open", "text": "Did the synthetic review teach you something?", "data": {}, "created_at": "2026-12-01T09:00:00+00:00"},
 {"id": "question-aaaa0003", "type": "question", "kind": "goal", "status": "open", "text": "Is the synthetic goal still right?", "data": {"project": "alpha"}, "created_at": "2026-12-01T09:00:00+00:00"},
 {"id": "question-bbbb0001", "type": "question", "kind": "impact", "status": "dismissed", "text": "old", "data": {"source": "github"}, "created_at": "2026-11-20T09:00:00+00:00", "decided_at": "2026-11-20T10:00:00+00:00"},
 {"id": "question-bbbb0002", "type": "question", "kind": "impact", "status": "dismissed", "text": "old", "data": {"source": "pr"}, "created_at": "2026-11-25T09:00:00Z", "decided_at": "2026-11-25T10:00:00Z"},
 {"id": "question-bbbb0003", "type": "question", "kind": "competency", "status": "dismissed", "text": "old", "data": {}, "created_at": "2026-11-26T09:00:00", "decided_at": "2026-11-26T10:00:00", "decided_group": "grp-synthetic"},
 {"id": "question-bbbb0004", "type": "question", "kind": "competency", "status": "dismissed", "text": "old", "data": {}, "created_at": "2026-11-26T09:00:00", "decided_at": "2026-11-26T10:00:00", "decided_group": "grp-synthetic"},
 {"id": "question-bbbb0005", "type": "question", "kind": "goal", "status": "answered", "text": "old", "data": {"project": "alpha"}, "created_at": "2026-11-27T09:00:00-05:00", "decided_at": "2026-11-27T10:00:00-05:00"},
 {"id": "question-bbbb0006", "type": "question", "kind": "goal", "status": "dismissed", "text": "old", "data": {"project": "alpha"}, "created_at": "2026-06-01T09:00:00+00:00", "decided_at": "2026-06-01T10:00:00+00:00"}
]}
"#;

/// A reset of the first question's signal between its two dismissals:
/// only the later one counts, so it ties with the second question.
const RESETS: &str = r#"{"resets": {"impact|github": "2026-11-24T00:00:00+00:00"}}"#;

/// Files these commands never read.
const UNREAD: &[(&str, &str)] = &[
    ("telemetry.json", "{\"asked\": true, \"consent\": false}"),
    ("day/loops.json", "{\"loops\": {}}"),
    (
        "work/feed/feed-cycle.json",
        "{\"at\": \"2026-12-01T09:00:00+00:00\"}",
    ),
];

const HOME: &[(&str, &str)] = &[
    PLAIN,
    ("settings.yaml", SETTINGS),
    ("work/tasks.yaml", TASKS),
    ("day/inbox.json", INBOX),
    UNREAD[0],
    UNREAD[1],
    UNREAD[2],
];

const HOME_RESET: &[(&str, &str)] = &[
    PLAIN,
    ("settings.yaml", SETTINGS),
    ("work/tasks.yaml", TASKS),
    ("day/inbox.json", INBOX),
    ("day/signal-resets.json", RESETS),
];

/// Free texts for `day send --text`: plain, each content rule, an
/// unlinked PR number and ticket key (refused with exit 1), linked ones,
/// a standard that is not a key, one a tracker link names, and marks.
const TEXTS: &[&str] = &[
    "Shipped the synthetic export.",
    "Synthetic cache: ETA two days.",
    "Made the synthetic build 3x faster.",
    "Made the synthetic build 3x faster https://example.com/run/1",
    "Status: no action needed.",
    "Fixed #12 in the synthetic export.",
    "Fixed [#12](https://example.com/pull/12) in the synthetic export.",
    "Closed PROJ-12 for the synthetic team.",
    "Closed <https://example.com/browse/PROJ-12> for the synthetic team.",
    "Decode UTF-8 synthetic names.",
    "UTF-8 synthetic names https://example.com/browse/UTF-9",
    "Shipped the export \u{2014} synthetic \u{2026} done\nNext: the synthetic cache\n\nwill take 2 days",
    "",
];

#[test]
fn a_real_home_is_served() {
    for now in [
        "2026-12-02T10:00:00",
        "2026-12-02T18:30:00",
        "2026-12-05T12:00:00",
    ] {
        strict(now);
        for (id, files) in [("rust29g-home", HOME), ("rust29g-reset", HOME_RESET)] {
            let home = prepare_setup(&Setup {
                id,
                cli: &[],
                files,
            });
            for args in FORMS {
                assert!(assert_same(&home, args, true, id));
            }
        }
    }

    strict("2026-12-02T10:00:00");
    // With no Python to hand over to, the native binary still serves it.
    let mut home = prepare_setup(&Setup {
        id: "rust29g-no-python",
        cli: &[],
        files: HOME,
    });
    with_env(&mut home, "CAREERBREW_NATIVE_PYTHON", "/nonexistent");
    for args in FORMS {
        assert!(assert_same(&home, args, true, "rust29g-no-python"));
    }

    // A second run keeps today's plan, log and shown draft.
    let home = prepare_setup(&Setup {
        id: "rust29g-kept",
        cli: &[&["day", "pm-grade"]],
        files: HOME,
    });
    for args in FORMS {
        assert!(assert_same(&home, args, true, "rust29g-kept"));
    }
    // A recorded grade leaves evidence for the next focus and grade. The
    // send path still needs the full draft builder for this fixture.
    let home = prepare_setup(&Setup {
        id: "rust29g-recorded",
        cli: &[&["day", "pm-grade", "--record"]],
        files: HOME,
    });
    for args in FORMS {
        if args[1] == "send" {
            assert_refused(&home, args, "rust29g-recorded");
            continue;
        }
        let seen = observe(&home, args, &Side::Native);
        assert_eq!(seen.code, Some(0), "{args:?}: {seen:?}");
        if args[1] == "focus" {
            assert!(seen.stdout.contains("Right now"), "{seen:?}");
        } else {
            assert!(seen.stdout.contains("generic-swe"), "{seen:?}");
        }
    }

    free_text_is_served();
}

/// Called from the one test above: `strict` sets the clock for the whole
/// test binary.
fn free_text_is_served() {
    let home = prepare_setup(&Setup {
        id: "rust29g-text",
        cli: &[],
        files: HOME,
    });
    for text in TEXTS {
        for args in [
            &["day", "send", "--text", text][..],
            &["day", "send", "--via", "email", "--text", text],
        ] {
            assert!(assert_same(&home, args, true, "rust29g-text"));
        }
    }
    let mut alone = prepare_setup(&Setup {
        id: "rust29g-text-no-python",
        cli: &[],
        files: HOME,
    });
    with_env(&mut alone, "CAREERBREW_NATIVE_PYTHON", "/nonexistent");
    for text in &TEXTS[..6] {
        assert!(assert_same(
            &alone,
            &["day", "send", "--text", text],
            true,
            "rust29g-text-no-python"
        ));
    }

    // Text the ASCII rules could read differently, and a real send, go to
    // Python.
    for args in [
        &[
            "day",
            "send",
            "--text",
            "Shipped the synthetic caf\u{e9} menu.",
        ][..],
        &["day", "send", "--text", "Synthetic\u{b}line"],
        &["day", "send", "--yes"],
    ] {
        assert_refused(&home, args, "rust29g-text");
    }
}
