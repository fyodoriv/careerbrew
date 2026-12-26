//! rust-15 native handler against Python: `work session handoff`, in
//! synthetic homes (`common`) with one live project session.
mod common;
#[path = "python_need/used.rs"]
mod used;

use common::*;

const HANDOFF: &str = "work.session.handoff";

/// The clock both sides read: the handler serves only a UTC clock.
const NOW: &str = "2026-11-20T09:00:00+00:00";

const OPEN: &[&[&str]] = &[
    &["work", "project", "add", "synth-proj"],
    &["work", "session", "open", "synth-proj", "--id", "sess-1"],
];

/// A profile that is not a mapping: Python's `say` cannot read its terms
/// and stops, so the native handler refuses.
const ODD_PROFILE: (&str, &str) = ("profile.yaml", "- one\n- two\n");

/// Terms that match the words these commands print.
const SAY_TERMS: (&str, &str) = (
    "sensitive-terms.txt",
    "work day\ncareerbrew\nquestion\nready\nsession\nhandoff\nsynth proj\nrunning\nrecheck\n",
);

/// A plain-text home with the terms.
const SAY_FILES: &[(&str, &str)] = &[(".plaintext", ""), SAY_TERMS];

/// Writes one data-root file into the live home and its snapshot, after
/// the setup commands (they print with `say`, so they need a profile that
/// Python can read).
fn plant(home: &Home, rel: &str, text: &str) {
    let live = home.home.parent().unwrap();
    for root in [live.to_path_buf(), live.with_file_name("snap")] {
        let path = root.join("data").join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
}

const OPEN_TWICE: &[&[&str]] = &[
    &["work", "project", "add", "synth-proj"],
    &["work", "session", "open", "synth-proj", "--id", "sess-1"],
    &[
        "work",
        "session",
        "handoff",
        "sess-1",
        "first status; next: review the draft",
    ],
];

#[test]
fn work_session_handoff_matches_python() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "handoff-open",
        cli: OPEN,
        files: &[],
    });
    for argv in [
        &[
            "work",
            "session",
            "handoff",
            "sess-1",
            "draft is ready; next: ask for review",
        ][..],
        &[
            "work",
            "session",
            "handoff",
            "synth-proj",
            "tests pass; next: merge",
        ][..],
        &[
            "work",
            "session",
            "handoff",
            "sess-1",
            "  spaced   text\tis folded  ",
        ][..],
        &[
            "work",
            "session",
            "handoff",
            "sess-1",
            "see the report",
            "--link",
            "https://example.com/x",
        ][..],
    ] {
        assert_same(&home, argv, true, &format!("{HANDOFF} open"));
    }
    assert_same(
        &home,
        &[
            "work",
            "session",
            "handoff",
            "sess-1",
            "continue the next pass",
            "--actual-model",
            "synthetic-model",
            "--actual-effort",
            "high",
        ],
        true,
        HANDOFF,
    );
    let again = prepare_setup(&Setup {
        id: "handoff-replace",
        cli: OPEN_TWICE,
        files: &[],
    });
    assert_same(
        &again,
        &[
            "work",
            "session",
            "handoff",
            "sess-1",
            "second status; next: ship it",
        ],
        true,
        &format!("{HANDOFF} replace"),
    );
}

#[test]
fn a_handoff_follows_a_legacy_local_wrap_timestamp() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "legacy-local-wrap",
        cli: OPEN,
        files: &[(".plaintext", "")],
    });
    let path = home.data.join("work/sessions.json");
    restore(&home);
    let mut sessions: serde_json::Value =
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    sessions["sessions"][0]["wrap_requested_at"] = serde_json::json!("2026-11-20 09:30:00");
    plant(&home, "work/sessions.json", &sessions.to_string());
    assert_same(
        &home,
        &["work", "session", "handoff", "sess-1", "Draft ready"],
        true,
        "legacy local wrap",
    );
}

#[test]
fn work_session_handoff_refuses_what_it_cannot_copy() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "handoff-refuse",
        cli: OPEN,
        files: &[],
    });
    let long = "x".repeat(220);
    for (label, argv) in [
        // Python's own errors stay with Python.
        (
            "empty text",
            &["work", "session", "handoff", "sess-1", "   "][..],
        ),
        (
            "empty text before model option error",
            &[
                "work",
                "session",
                "handoff",
                "sess-1",
                "",
                "--actual-model",
                "synthetic-model",
            ][..],
        ),
        (
            "ftp link",
            &[
                "work", "session", "handoff", "sess-1", "status", "--link", "ftp://x",
            ][..],
        ),
        (
            "long text",
            &["work", "session", "handoff", "sess-1", long.as_str()][..],
        ),
    ] {
        assert!(
            !assert_same(&home, argv, false, &format!("{HANDOFF} {label}")),
            "{label} must refuse"
        );
    }
    let none = prepare_setup(&Setup {
        id: "handoff-no-store",
        cli: &[],
        files: &[],
    });
    assert_same(
        &none,
        &["work", "session", "handoff", "sess-1", "status"],
        true,
        HANDOFF,
    );
    assert_same(
        &home,
        &["work", "session", "handoff", "sess-9", "status"],
        true,
        &format!("{HANDOFF} unknown session"),
    );
    let redact = prepare_setup(&Setup {
        id: "handoff-redaction",
        cli: OPEN,
        files: &[],
    });
    plant(&redact, ODD_PROFILE.0, ODD_PROFILE.1);
    assert!(!assert_same(
        &redact,
        &["work", "session", "handoff", "sess-1", "status"],
        false,
        HANDOFF
    ));
}

/// Negative control: two texts of different length leave different files,
/// so the comparison would see a wrong write.
#[test]
fn the_comparison_detects_a_planted_difference() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "handoff-control",
        cli: OPEN,
        files: &[],
    });
    let short = observe(
        &home,
        &["work", "session", "handoff", "sess-1", "ok"],
        &Side::Native,
    );
    let long = observe(
        &home,
        &[
            "work",
            "session",
            "handoff",
            "sess-1",
            "a much longer status line; next: something else",
        ],
        &Side::Python,
    );
    assert_eq!(short.code, Some(0));
    assert_eq!(short.stdout, long.stdout);
    assert_ne!(short.files, long.files);
}

// ---------- wave 4: work session open ----------

const OPEN_CMD: &str = "work.session.open";

const PROJECT: &[&[&str]] = &[&["work", "project", "add", "synth-proj"]];

#[test]
fn work_session_open_unknown_project_matches_python() {
    strict(NOW);
    for (id, cli) in [("open-no-projects", &[][..]), ("open-other", PROJECT)] {
        let home = prepare_setup(&Setup {
            id,
            cli,
            files: &[],
        });
        for argv in [
            &["work", "session", "open", "ghost-proj"][..],
            &["work", "session", "open", "ghost-proj", "--id", "sess-9"][..],
            &["work", "session", "open", "ghost-proj", "--json"][..],
        ] {
            assert_same(&home, argv, true, &format!("{OPEN_CMD} {id}"));
        }
    }
}

#[test]
fn invalid_session_ids_stop_before_admission() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "session-id",
        cli: PROJECT,
        files: &[],
    });
    restore(&home);
    let mut before = Vec::new();
    walk(&home.data, &home.data, &mut before);
    before.sort();
    let too_long = "s".repeat(65);
    for id in [
        "   ",
        " bad id ",
        ".dot",
        "a/b",
        "a'b",
        r#"a'"b\c"#,
        &too_long,
    ] {
        let args = [
            "work",
            "session",
            "open",
            "synth-proj",
            "--id",
            id,
            "--json",
        ];
        let (seen, _) = compare_live(&home, &args, true, OPEN_CMD);
        assert_eq!(seen.code, Some(2));
        assert!(seen.stdout.starts_with("error: session id "));
        assert!(seen.stdout.ends_with("(breaks US-107)\n"));
        assert_eq!(seen.files, before);
        if id == too_long {
            assert!(seen.stdout.contains(&format!("'{}'", "s".repeat(40))));
        }
    }
    let (missing, _) = compare_live(
        &home,
        &["work", "session", "open", "missing", "--id", "bad id"],
        true,
        OPEN_CMD,
    );
    assert!(missing.stdout.starts_with("error: unknown project"));
    for id in ["non-ASCII é", "a\tb"] {
        assert_refused_unwritten(
            &home,
            &["work", "session", "open", "synth-proj", "--id", id],
            OPEN_CMD,
        );
    }
}

#[test]
fn a_refused_session_open_keeps_the_legacy_project_bytes() {
    strict(NOW);
    const PROJECT_FILE: &str = "projects:\n  synth-proj:\n    title: Synthetic project\n";
    let home = prepare_setup(&Setup {
        id: "open-legacy-without-id",
        cli: &[],
        files: &[(".plaintext", ""), ("work/projects.yaml", PROJECT_FILE)],
    });
    assert_same(
        &home,
        &["work", "session", "open", "synth-proj"],
        true,
        OPEN_CMD,
    );
    assert_eq!(
        std::fs::read(home.data.join("work/projects.yaml")).unwrap(),
        PROJECT_FILE.as_bytes()
    );
}

#[test]
fn work_session_open_checks_and_reuses_a_known_project() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "open-known",
        cli: PROJECT,
        files: &[],
    });
    assert_same(
        &home,
        &["work", "session", "open", "synth-proj"],
        true,
        OPEN_CMD,
    );
    assert_same(
        &home,
        &["work", "session", "open", " synth-proj "],
        true,
        OPEN_CMD,
    );
    let reused = prepare_setup(&Setup {
        id: "open-reused",
        cli: OPEN,
        files: &[],
    });
    for argv in [
        &["work", "session", "open", "synth-proj", "--json"][..],
        &["work", "session", "open", "synth-proj", "--id", "sess-1"][..],
    ] {
        assert_same(&reused, argv, true, OPEN_CMD);
    }
    let control = observe(
        &home,
        &["work", "session", "open", "ghost-proj"],
        &Side::Native,
    );
    assert_eq!(control.code, Some(2));
    assert!(control.stdout.starts_with("error: unknown project"));
}

#[test]
fn opening_a_session_uses_the_plugin_business_policy() {
    strict(NOW);
    let h = prepare_setup(&Setup {
        id: "open-session-business-grant",
        cli: &[
            &["work", "project", "add", "synth-proj"],
            &["plugin", "add", "tests/fixtures/plugin-1249-business"],
            // A new session gets a random record id, so compare a reused one.
            &["work", "session", "open", "synth-proj", "--id", "sess-1"],
        ],
        files: PLAIN,
    });
    for args in [
        &["work", "session", "open", "synth-proj", "--id", "sess-1"][..],
        &[
            "work",
            "session",
            "open",
            "synth-proj",
            "--id",
            "sess-1",
            "--json",
        ],
    ] {
        assert!(assert_same(
            &h,
            args,
            true,
            "session open with a plugin grant"
        ));
    }
}

// ---------- wave 6: work session ask ----------

const ASK: &str = "work.session.ask";

/// Plaintext fixtures let the comparator check the exact serialized bytes.
const PLAIN: &[(&str, &str)] = &[(".plaintext", "")];

const ASKED_ONCE: &[&[&str]] = &[
    &["work", "project", "add", "synth-proj"],
    &["work", "session", "open", "synth-proj", "--id", "sess-1"],
    &[
        "work",
        "session",
        "ask",
        "sess-1",
        "an earlier question",
        "--recheck",
        "https://example.com/questions/an-earlier-question",
    ],
];

/// A session opened on an earlier day, written as `sessions._load` reads it.
const STALE: &[(&str, &str)] = &[
    (".plaintext", ""),
    (
        "work/sessions.json",
        "{\"claims\": [], \"sessions\": [{\"day\": \"2026-11-19\", \"ended\": \"\", \"id\": \"sess-old\", \"project\": \"synth-proj\", \"started\": \"2026-11-19T09:00:00+00:00\"}]}",
    ),
];

#[test]
fn work_session_ask_saves_a_new_question_like_python() {
    strict(NOW);
    let sealed = prepare_setup(&Setup {
        id: "ask-sealed",
        cli: OPEN,
        files: &[],
    });
    assert_same(
        &sealed,
        &[
            "work",
            "session",
            "ask",
            "sess-1",
            "q",
            "--recheck",
            "https://example.com/open",
        ],
        true,
        "sealed session question",
    );
    let home = prepare_setup(&Setup {
        id: "ask-open",
        cli: OPEN,
        files: PLAIN,
    });
    for argv in [
        &[
            "work",
            "session",
            "ask",
            "sess-1",
            "Which branch should I use?",
            "--recheck",
            "https://example.com/questions/which-branch-should-i-use",
        ][..],
        &[
            "work",
            "session",
            "ask",
            "synth-proj",
            "Merge now?",
            "--recheck",
            "https://example.com/questions/merge-now",
        ][..],
        &[
            "work",
            "session",
            "ask",
            "sess-1",
            "Pick a base",
            "--option",
            "main",
            "--option",
            "dev",
            "--option",
            " main ",
            "--pick",
            "dev",
            "--recheck",
            "https://example.com/questions/pick-a-base",
        ][..],
        &[
            "work",
            "session",
            "ask",
            "sess-1",
            "  spaced   question\tfolds  ",
            "--recheck",
            "https://example.com/pr/1",
        ][..],
        &[
            "work",
            "session",
            "ask",
            "sess-1",
            "caf\u{e9} \u{2014} ok?",
            "--recheck",
            "https://example.com/questions/caf-u-e9---u-2014--ok",
        ][..],
    ] {
        assert_same(&home, argv, true, &format!("{ASK} new"));
    }
    let again = prepare_setup(&Setup {
        id: "ask-second",
        cli: ASKED_ONCE,
        files: PLAIN,
    });
    assert_same(
        &again,
        &[
            "work",
            "session",
            "ask",
            "sess-1",
            "a second question",
            "--recheck",
            "https://example.com/questions/a-second-question",
        ],
        false,
        &format!("{ASK} second"),
    );
}

#[test]
fn work_session_ask_errors_match_python() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "ask-errors",
        cli: OPEN,
        files: PLAIN,
    });
    let long = "x".repeat(201);
    let long_option = "y".repeat(81);
    for (label, argv) in [
        (
            "empty question",
            &["work", "session", "ask", "sess-1", "   "][..],
        ),
        (
            "long question",
            &["work", "session", "ask", "sess-1", long.as_str()][..],
        ),
        (
            "long option",
            &[
                "work",
                "session",
                "ask",
                "sess-1",
                "q",
                "--option",
                long_option.as_str(),
            ][..],
        ),
        (
            "seven options",
            &[
                "work", "session", "ask", "sess-1", "q", "--option", "a", "--option", "b",
                "--option", "c", "--option", "d", "--option", "e", "--option", "f", "--option",
                "g",
            ][..],
        ),
        (
            "pick not an option",
            &[
                "work", "session", "ask", "sess-1", "q", "--option", "a", "--pick", "b",
            ][..],
        ),
        (
            "unknown session",
            &["work", "session", "ask", "sess-9", "q"][..],
        ),
    ] {
        assert_same(&home, argv, true, &format!("{ASK} {label}"));
    }
    let none = prepare_setup(&Setup {
        id: "ask-no-store",
        cli: &[],
        files: PLAIN,
    });
    assert_same(
        &none,
        &["work", "session", "ask", "sess-1", "q"],
        true,
        &format!("{ASK} no store"),
    );
    let stale = prepare_setup(&Setup {
        id: "ask-stale",
        cli: PROJECT,
        files: STALE,
    });
    assert_same(
        &stale,
        &["work", "session", "ask", "sess-old", "q"],
        true,
        &format!("{ASK} stale"),
    );
}

/// Saved asks of sess-1 (`questions.qid("session:sess-1", text)`) in
/// carried days, as `questions.save` writes them: an open one two days back,
/// a closed one three days back, and a closed one today.
const CARRIED_ASKS: &[(&str, &str)] = &[
    (".plaintext", ""),
    (
        "day/work-2026-11-18.json",
        "{\"day\": \"2026-11-18\", \"handled\": {}, \"rows\": [], \"questions\": [{\"id\": \"q-8264f064\", \"step\": \"session:sess-1\", \"text\": \"carried question\", \"options\": [], \"pick\": \"\", \"createdAt\": \"2026-11-18T08:00:00+00:00\", \"recheck\": \"\", \"source\": \"agent\", \"closed\": \"\", \"closedAt\": \"\"}]}",
    ),
    (
        "day/work-2026-11-17.json",
        "{\"day\": \"2026-11-17\", \"handled\": {}, \"rows\": [], \"questions\": [{\"id\": \"q-aceb8a9b\", \"step\": \"session:sess-1\", \"text\": \"closed question\", \"options\": [], \"pick\": \"\", \"createdAt\": \"2026-11-17T08:00:00+00:00\", \"recheck\": \"\", \"source\": \"agent\", \"closed\": \"answered\", \"closedAt\": \"2026-11-17T09:00:00+00:00\"}]}",
    ),
    (
        "day/work-2026-11-20.json",
        "{\"day\": \"2026-11-20\", \"handled\": {}, \"rows\": [], \"questions\": [{\"id\": \"q-8d7f114a\", \"step\": \"session:sess-1\", \"text\": \"an earlier question\", \"options\": [], \"pick\": \"\", \"createdAt\": \"2026-11-20T08:00:00+00:00\", \"recheck\": \"https://example.com/pr/1\", \"source\": \"agent\", \"closed\": \"answered\", \"closedAt\": \"2026-11-20T08:30:00+00:00\"}]}",
    ),
];

/// Today's closed record carries the ask's id with other text (an edited
/// file): `save` replaces it with the new ask.
const CLOSED_OTHER_TEXT: &[(&str, &str)] = &[
    (".plaintext", ""),
    (
        "day/work-2026-11-20.json",
        "{\"day\": \"2026-11-20\", \"handled\": {\"synth\": \"/careerbrew\"}, \"rows\": [], \"questions\": [{\"id\": \"q-8d7f114a\", \"step\": \"session:sess-1\", \"text\": \"other text\", \"options\": [], \"pick\": \"\", \"createdAt\": \"2026-11-20T08:00:00+00:00\", \"recheck\": \"\", \"source\": \"agent\", \"closed\": \"answered\", \"closedAt\": \"2026-11-20T08:30:00+00:00\"}, {\"id\": \"q-other001\", \"step\": \"/careerbrew\", \"text\": \"keep me\", \"options\": [], \"pick\": \"\", \"createdAt\": \"2026-11-20T07:00:00+00:00\", \"recheck\": \"\", \"source\": \"agent\", \"closed\": \"\", \"closedAt\": \"\"}]}",
    ),
];

/// Two records with one id in a day: `_find` and `save` pick different ones.
const TWO_OF_ONE_ID: &[(&str, &str)] = &[
    (".plaintext", ""),
    (
        "day/work-2026-11-18.json",
        "{\"day\": \"2026-11-18\", \"handled\": {}, \"rows\": [], \"questions\": [{\"id\": \"q-8264f064\", \"step\": \"session:sess-1\", \"text\": \"carried question\", \"options\": [], \"pick\": \"\", \"createdAt\": \"2026-11-18T08:00:00+00:00\", \"recheck\": \"\", \"source\": \"agent\", \"closed\": \"\", \"closedAt\": \"\"}, {\"id\": \"q-8264f064\", \"step\": \"session:sess-1\", \"text\": \"carried question\", \"options\": [], \"pick\": \"\", \"createdAt\": \"2026-11-18T09:00:00+00:00\", \"recheck\": \"\", \"source\": \"agent\", \"closed\": \"done\", \"closedAt\": \"2026-11-18T10:00:00+00:00\"}]}",
    ),
];

/// Issue #526: `questions.save_ask` matches repeats across sessions, keeps
/// the first record and refuses one closed today.
#[test]
fn work_session_ask_repeats_match_python() {
    strict(NOW);
    let again = prepare_setup(&Setup {
        id: "ask-repeat",
        cli: ASKED_ONCE,
        files: PLAIN,
    });
    for (label, argv) in [
        (
            "same open question today",
            &[
                "work",
                "session",
                "ask",
                "sess-1",
                "an earlier question",
                "--recheck",
                "https://example.com/decision",
            ][..],
        ),
        (
            "same open question with new options",
            &[
                "work",
                "session",
                "ask",
                "sess-1",
                "an earlier question",
                "--option",
                "yes",
                "--option",
                "no",
                "--recheck",
                "https://example.com/decision",
            ][..],
        ),
    ] {
        assert_same(&again, argv, true, &format!("{ASK} {label}"));
    }
    let carried = prepare_setup(&Setup {
        id: "ask-carried",
        cli: OPEN,
        files: CARRIED_ASKS,
    });
    for (label, argv) in [
        (
            "open in an earlier day, unchanged",
            &[
                "work",
                "session",
                "ask",
                "sess-1",
                "carried question",
                "--recheck",
                "https://example.com/decision",
            ][..],
        ),
        (
            "open in an earlier day, new pick",
            &[
                "work",
                "session",
                "ask",
                "sess-1",
                "carried question",
                "--recheck",
                "careerbrew:signin",
            ][..],
        ),
        (
            "closed in an earlier day",
            &[
                "work",
                "session",
                "ask",
                "sess-1",
                "closed question",
                "--recheck",
                "https://example.com/decision",
            ][..],
        ),
        (
            "closed today, same text",
            &[
                "work",
                "session",
                "ask",
                "sess-1",
                "an earlier question",
                "--recheck",
                "https://example.com/decision",
            ][..],
        ),
    ] {
        assert_same(&carried, argv, false, &format!("{ASK} {label}"));
    }
    let other = prepare_setup(&Setup {
        id: "ask-closed-other-text",
        cli: OPEN,
        files: CLOSED_OTHER_TEXT,
    });
    assert_same(
        &other,
        &[
            "work",
            "session",
            "ask",
            "sess-1",
            "an earlier question",
            "--recheck",
            "https://example.com/decision",
        ],
        false,
        &format!("{ASK} closed today, other text"),
    );
}

/// Negative control: Python keeps the open ask in its earlier day's file;
/// a save that wrote a new record into today's file instead would differ,
/// so the comparison sees a wrong home day.
#[test]
fn the_repeat_ask_comparison_detects_a_wrong_home_day() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "ask-repeat-control",
        cli: OPEN,
        files: CARRIED_ASKS,
    });
    let argv = &[
        "work",
        "session",
        "ask",
        "sess-1",
        "carried question",
        "--option",
        "a",
        "--recheck",
        "https://example.com/decision",
    ];
    let python = observe(&home, argv, &Side::Python);
    let fresh = observe(
        &home,
        &[
            "work",
            "session",
            "ask",
            "sess-1",
            "a new question",
            "--option",
            "a",
            "--recheck",
            "https://example.com/decision",
        ],
        &Side::Python,
    );
    assert_eq!(python.code, Some(0));
    assert_eq!(fresh.code, Some(0));
    assert_ne!(python.files, fresh.files);
}

#[test]
fn work_session_ask_refuses_what_it_cannot_copy() {
    strict(NOW);
    let again = prepare_setup(&Setup {
        id: "ask-refuse-two-of-one-id",
        cli: OPEN,
        files: TWO_OF_ONE_ID,
    });
    let home = prepare_setup(&Setup {
        id: "ask-refuse",
        cli: OPEN,
        files: PLAIN,
    });
    let redact = prepare_setup(&Setup {
        id: "ask-refuse-redaction",
        cli: OPEN,
        files: PLAIN,
    });
    plant(&redact, ODD_PROFILE.0, ODD_PROFILE.1);
    assert_same(
        &home,
        &["work", "session", "ask", "sess-1", "q", "--recheck", "true"],
        true,
        "local session command recheck",
    );
    for (label, at, argv) in [
        (
            "two records of one id in a day",
            &again,
            &[
                "work",
                "session",
                "ask",
                "sess-1",
                "carried question",
                "--recheck",
                "https://example.com/questions/carried-question",
            ][..],
        ),
        (
            "live sign-in probe",
            &again,
            &[
                "work",
                "session",
                "ask",
                "sess-1",
                "Sign in again?",
                "--recheck",
                "careerbrew:signin",
            ][..],
        ),
        (
            "redaction input",
            &redact,
            &["work", "session", "ask", "sess-1", "q"][..],
        ),
    ] {
        assert!(
            !assert_same(at, argv, false, &format!("{ASK} {label}")),
            "{label} must refuse"
        );
    }
}

/// Negative control: two questions leave different day files, so the
/// comparison would see a wrong write.
#[test]
fn the_ask_comparison_detects_a_planted_difference() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "ask-control",
        cli: OPEN,
        files: PLAIN,
    });
    let one = observe(
        &home,
        &[
            "work",
            "session",
            "ask",
            "sess-1",
            "first",
            "--recheck",
            "https://example.com/questions/first",
        ],
        &Side::Native,
    );
    let two = observe(
        &home,
        &[
            "work",
            "session",
            "ask",
            "sess-1",
            "second",
            "--recheck",
            "https://example.com/questions/second",
        ],
        &Side::Python,
    );
    assert_eq!(one.code, Some(0));
    assert_eq!(two.code, Some(0));
    assert_ne!(one.stdout, two.stdout);
    assert_ne!(one.files, two.files);
}

// ---------- wave 8: day check, day update, day question add ----------

const CHECK: &str = "day.check";
const UPDATE: &str = "day.update";
const QUESTION_ADD: &str = "day.question.add";

/// Two `work_steps` from the settings, one after the other.
const STEPS: &[(&str, &str)] = &[
    (".plaintext", ""),
    (
        "settings.yaml",
        "work_steps:\n- /synth-review\n- step: /synth-ship\n  after: /synth-review\n  timeout: 5\n",
    ),
];

/// A row started at 01:00 UTC: past its 30 minutes at 09:00.
const RUNNING_ONCE: &[(&str, &str)] = &[
    (".plaintext", ""),
    (
        "day/work-2026-11-20.json",
        "{\"day\": \"2026-11-20\", \"handled\": {}, \"rows\": [{\"at\": \"2026-11-20T01:00:00+00:00\", \"attempt\": 1, \"ended\": \"\", \"error_class\": \"\", \"link\": \"\", \"needs_you\": \"\", \"next\": \"\", \"retry\": false, \"seconds\": null, \"started\": \"2026-11-20T01:00:00+00:00\", \"status\": \"running\", \"step\": \"/careerbrew\", \"summary\": \"\", \"timed_out\": false, \"verify\": \"\"}]}",
    ),
];

/// The same row on its second attempt: the next timeout fails it.
const RUNNING_TWICE: &[(&str, &str)] = &[
    (".plaintext", ""),
    (
        "day/work-2026-11-20.json",
        "{\"day\": \"2026-11-20\", \"handled\": {}, \"rows\": [{\"at\": \"2026-11-20T01:00:00+00:00\", \"attempt\": 2, \"ended\": \"\", \"error_class\": \"\", \"link\": \"\", \"needs_you\": \"\", \"next\": \"\", \"retry\": false, \"seconds\": null, \"started\": \"2026-11-20T01:00:00+00:00\", \"status\": \"running\", \"step\": \"/careerbrew\", \"summary\": \"\", \"timed_out\": false, \"verify\": \"\"}]}",
    ),
];

const HELD: &[&[&str]] = &[&["day", "wrap", "--hold"]];

const BLOCKED: &[&[&str]] = &[&[
    "day",
    "update",
    "/careerbrew",
    "--status",
    "blocked",
    "--needs-you",
    "pick one",
]];

const ASKED: &[&[&str]] = &[&[
    "day",
    "question",
    "add",
    "/careerbrew",
    "pick a reviewer",
    "--option",
    "synth-a",
    "--option",
    "synth-b",
    "--recheck",
    "https://example.com/questions/pick-a-reviewer",
]];

#[test]
fn day_check_matches_python() {
    strict(NOW);
    let empty = prepare_setup(&Setup {
        id: "check-empty",
        cli: &[],
        files: PLAIN,
    });
    let steps = prepare_setup(&Setup {
        id: "check-steps",
        cli: &[],
        files: STEPS,
    });
    let once = prepare_setup(&Setup {
        id: "check-retry",
        cli: &[],
        files: RUNNING_ONCE,
    });
    let twice = prepare_setup(&Setup {
        id: "check-failed",
        cli: &[],
        files: RUNNING_TWICE,
    });
    let held = prepare_setup(&Setup {
        id: "check-held",
        cli: HELD,
        files: PLAIN,
    });
    for (label, at) in [
        ("empty", &empty),
        ("steps", &steps),
        ("retry", &once),
        ("failed", &twice),
        ("held", &held),
    ] {
        for argv in [&["day", "check"][..], &["day", "check", "--json"][..]] {
            assert_same(at, argv, true, &format!("{CHECK} {label}"));
        }
    }
}

#[test]
fn day_updates_and_questions_follow_a_healthy_linked_day_folder() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "update-linked-day",
        cli: &[],
        files: PLAIN,
    });
    let data = home
        .home
        .parent()
        .unwrap()
        .with_file_name("snap")
        .join("data");
    std::fs::create_dir(data.join("linked-day")).unwrap();
    std::os::unix::fs::symlink("linked-day", data.join("day")).unwrap();
    for args in [
        &["day", "update", "/careerbrew", "--status", "running"][..],
        &[
            "day",
            "question",
            "add",
            "/careerbrew",
            "Review the synthetic milestone",
            "--recheck",
            "https://example.com/decision",
        ][..],
    ] {
        let (python, _) = compare_live(&home, args, true, "linked day folder");
        assert_eq!(python.code, Some(0));
        assert!(home.data.join("linked-day/work-2026-11-20.json").is_file());
    }
}

#[test]
fn day_update_matches_python() {
    strict(NOW);
    let empty = prepare_setup(&Setup {
        id: "update-empty",
        cli: &[],
        files: PLAIN,
    });
    let steps = prepare_setup(&Setup {
        id: "update-steps",
        cli: &[],
        files: STEPS,
    });
    let asked = prepare_setup(&Setup {
        id: "update-asked",
        cli: BLOCKED,
        files: PLAIN,
    });
    let empty_cases: &[&[&str]] = &[
        &["day", "update", "/careerbrew", "--status", "running"],
        &[
            "day",
            "update",
            "careerbrew",
            "--status",
            "done",
            "--summary",
            "all good",
        ],
        &[
            "day",
            "update",
            "/careerbrew",
            "--status",
            "blocked",
            "--needs-you",
            "pick a reviewer",
        ],
        &["day", "update", "/careerbrew", "--status", "blocked"],
        &[
            "day",
            "update",
            "/careerbrew",
            "--status",
            "failed",
            "--error-class",
            "tool",
        ],
        &["day", "update", "/careerbrew", "--status", "failed"],
        &[
            "day",
            "update",
            "/careerbrew",
            "--status",
            "running",
            "--error-class",
            "env",
        ],
        &["day", "update", "/careerbrew"],
        &["day", "update", "/synth-missing", "--status", "running"],
        &[
            "day",
            "update",
            "/careerbrew",
            "--link",
            "https://example.com/x",
        ],
        &[
            "day",
            "update",
            "/careerbrew",
            "--handled",
            "checkout:synth-repo",
            "--handled",
            "pr:synth-repo#7",
        ],
    ];
    for argv in empty_cases {
        assert_same(&empty, argv, true, &format!("{UPDATE} empty"));
    }
    let steps_cases: &[&[&str]] = &[
        &["day", "update", "/synth-review", "--status", "running"],
        &["day", "update", "/synth-ship", "--status", "done"],
        &["day", "update", "/synth-review", "--status", "done"],
    ];
    for argv in steps_cases {
        assert_same(&steps, argv, true, &format!("{UPDATE} steps"));
    }
    let asked_cases: &[&[&str]] = &[
        &["day", "update", "/careerbrew", "--status", "done"],
        &[
            "day",
            "update",
            "/careerbrew",
            "--status",
            "blocked",
            "--needs-you",
            "pick one",
        ],
        &["day", "update", "/careerbrew", "--summary", "still waiting"],
    ];
    for argv in asked_cases {
        assert_same(&asked, argv, true, &format!("{UPDATE} asked"));
    }
}

#[test]
fn day_check_and_update_name_invalid_step_declarations() {
    strict(NOW);
    let h = prepare_setup(&Setup {
        id: "bad-step-declarations",
        cli: &[],
        files: PLAIN,
    });
    for (fields, message) in [
        (
            "    verify: 3\n",
            "`verify` must be a command, such as `careerbrew feed check`",
        ),
        (
            "    verify: ''\n",
            "`verify` must be a command, such as `careerbrew feed check`",
        ),
        ("    verify: \"echo '\"\n", "`verify` has an unclosed quote"),
        (
            "    timeout: 0\n",
            "`timeout` is whole minutes from 1 to 1440, for example `timeout: 30`",
        ),
        (
            "    timeout: 30m\n",
            "`timeout` is whole minutes from 1 to 1440, for example `timeout: 30`",
        ),
        (
            "    longRunning: true\n    timeout: 30\n",
            "a long-running step never ends, so it takes no `timeout`",
        ),
    ] {
        plant(
            &h,
            "settings.yaml",
            &format!("work_steps:\n  - step: /a\n{fields}"),
        );
        for (args, story) in [
            (&["day", "check", "--json"][..], "US-100"),
            (
                &["day", "update", "/careerbrew", "--status", "running"][..],
                "US-94",
            ),
        ] {
            let got = observe(&h, args, &Side::Native);
            assert_eq!(got.code, Some(2), "{fields} {args:?}");
            assert_eq!(
                got.stdout,
                format!("error: work step /a from settings: {message} (breaks {story})\n")
            );
            assert!(!h.data.join("day/work-2026-11-20.json").exists());
        }
    }

    // Argument validation comes before the plan, even while a bad step is configured.
    let mut cmd = std::process::Command::new(BIN);
    base(&mut cmd, &h);
    let got = cmd
        .args([
            "day",
            "update",
            "/careerbrew",
            "--status",
            "failed",
            "--error-class",
            "cosmic",
        ])
        .output()
        .unwrap();
    assert_eq!(got.status.code(), Some(2));
    assert!(got.stdout.is_empty());
    let error = String::from_utf8(got.stderr).unwrap();
    assert!(error.ends_with(
        "careerbrew day update: error: argument --error-class: invalid choice: 'cosmic' (choose from env, auth, network, conflict, tool)\n"
    ), "{error}");
}

#[test]
fn day_update_names_a_step_that_waits_for_itself() {
    strict(NOW);
    let h = prepare_setup(&Setup {
        id: "step-waits-for-itself",
        cli: &[],
        files: PLAIN,
    });
    plant(
        &h,
        "settings.yaml",
        "work_steps:\n  - step: /a\n    after: /a\n",
    );
    let args = ["day", "update", "/careerbrew", "--status", "running"];
    let got = observe(&h, &args, &Side::Native);
    assert_eq!(got.code, Some(2));
    assert!(
        got.stdout.contains("wait for each other") && got.stdout.contains("breaks US-94"),
        "{got:?}"
    );
    assert!(!h.data.join("day/work-2026-11-20.json").exists());
}

#[test]
fn day_update_keeps_completed_durations_on_summary_edits() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "update-duration",
        cli: &[],
        files: PLAIN,
    });
    let step = "/careerbrew";
    let run = |at: &str, flags: &[&str]| {
        let mut args = vec!["day", "update", step];
        args.extend_from_slice(flags);
        let out = observe_configured(&home, &args, &Side::Native, |cmd| {
            cmd.env("CAREERBREW_NOW", at);
        });
        assert_eq!(out.code, Some(0), "{out:?}");
    };
    let read = |file: &str| {
        let text = std::fs::read_to_string(home.data.join(file)).unwrap();
        serde_json::from_str::<serde_json::Value>(&text).unwrap()
    };
    for (date, started, ended, edited) in [
        (
            "2026-11-19",
            "2026-11-19T09:00:00+00:00",
            "2026-11-19T09:01:00+00:00",
            "2026-11-19T09:05:00+00:00",
        ),
        (
            "2026-11-20",
            NOW,
            "2026-11-20T09:01:00+00:00",
            "2026-11-20T09:05:00+00:00",
        ),
    ] {
        run(started, &["--status", "running"]);
        run(ended, &["--status", "done"]);
        run(edited, &["--summary", "Updated summary"]);
        let file = format!("day/work-{date}.json");
        let document = read(file.as_str());
        let row = &document["rows"][0];
        assert_eq!(row["summary"], "Updated summary");
        assert_eq!(row["seconds"], 60);
        assert_eq!(row["started"], started);
        assert_eq!(row["ended"], ended);
    }
    let history = read("day/work-history.json");
    for date in ["2026-11-19", "2026-11-20"] {
        assert_eq!(
            history["days"][date][step],
            serde_json::json!({"seconds": 60, "status": "done"})
        );
    }
}

#[test]
fn day_question_add_matches_python() {
    strict(NOW);
    let empty = prepare_setup(&Setup {
        id: "question-empty",
        cli: &[],
        files: PLAIN,
    });
    let asked = prepare_setup(&Setup {
        id: "question-asked",
        cli: ASKED,
        files: PLAIN,
    });
    let empty_cases: &[&[&str]] = &[
        &[
            "day",
            "question",
            "add",
            "/careerbrew",
            "pick a reviewer",
            "--option",
            "synth-a",
            "--option",
            "synth-b",
            "--pick",
            "synth-a",
            "--recheck",
            "https://example.com/questions/pick-a-reviewer",
        ],
        &[
            "day",
            "question",
            "add",
            "careerbrew",
            "is the page up?",
            "--recheck",
            "https://example.com/x",
        ],
        &[
            "day",
            "question",
            "add",
            "/careerbrew",
            "  spaced   ask  ",
            "--recheck",
            "https://example.com/questions/spaced---ask",
        ],
        &["day", "question", "add", "/synth-missing", "q"],
        &[
            "day",
            "question",
            "add",
            "/careerbrew",
            "q",
            "--plugin",
            "synth-plugin",
        ],
        &["day", "question", "add", "/careerbrew", "   "],
        &[
            "day",
            "question",
            "add",
            "/careerbrew",
            "q",
            "--option",
            "a",
            "--pick",
            "b",
        ],
    ];
    for argv in empty_cases {
        assert_same(&empty, argv, true, &format!("{QUESTION_ADD} empty"));
    }
    let asked_cases: &[&[&str]] = &[
        &[
            "day",
            "question",
            "add",
            "/careerbrew",
            "pick a reviewer",
            "--option",
            "synth-a",
            "--option",
            "synth-b",
            "--recheck",
            "https://example.com/questions/pick-a-reviewer",
        ],
        &[
            "day",
            "question",
            "add",
            "/careerbrew",
            "another ask",
            "--recheck",
            "https://example.com/questions/another-ask",
        ],
    ];
    for argv in asked_cases {
        assert_same(&asked, argv, true, &format!("{QUESTION_ADD} asked"));
    }
}

#[test]
fn the_work_day_plan_refuses_what_it_cannot_copy() {
    strict(NOW);
    let sealed = prepare_setup(&Setup {
        id: "plan-sealed",
        cli: &[],
        files: &[("sensitive-terms.txt", "")],
    });
    let verify = prepare_setup(&Setup {
        id: "plan-refuse-verify",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "settings.yaml",
                "work_steps:\n- step: /synth-test\n  verify: /usr/bin/false\n",
            ),
        ],
    });
    let other = prepare_setup(&Setup {
        id: "plan-refuse-project",
        cli: &[&["work", "project", "add", "synth-proj"]],
        files: PLAIN,
    });
    let home = prepare_setup(&Setup {
        id: "plan-refuse",
        cli: &[],
        files: PLAIN,
    });
    for args in [
        &["day", "check"][..],
        &["day", "update", "/careerbrew", "--status", "running"],
        &["day", "question", "add", "/careerbrew", "q"],
    ] {
        assert_same(&sealed, args, true, "sealed workday");
    }
    assert_same(&other, &["day", "check"], true, "work day with projects");
    assert_same(
        &home,
        &[
            "day",
            "question",
            "add",
            "/careerbrew",
            "q",
            "--recheck",
            "true",
        ],
        true,
        "local day command recheck",
    );
    for args in [
        &["day", "update", "/synth-test", "--status", "done"][..],
        &["day", "check"][..],
    ] {
        assert_same(&verify, args, true, "work day plan with a verify command");
    }
    let passed = prepare_setup(&Setup {
        id: "day-verify-passed",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "settings.yaml",
                "run_pages: false\nwork_steps:\n- step: /synth-test\n  verify: /usr/bin/true\n",
            ),
        ],
    });
    let update = ["day", "update", "/synth-test", "--status", "done"];
    let (answer, _) = compare_live(&passed, &update, true, "verify passes");
    assert_eq!(answer.code, Some(0));
    assert_eq!(observe(&verify, &update, &Side::Native).code, Some(1),);
    assert!(assert_same(
        &home,
        &["day", "update", "/careerbrew", "--handled", "branch:synth"],
        true,
        "a handled item it does not check",
    ));
}

#[test]
fn day_writers_refuse_damaged_records_and_lock_paths_before_writing() {
    strict(NOW);
    for locked in [false, true] {
        let home = prepare_setup(&Setup {
            id: "work-day-damaged",
            cli: &[],
            files: PLAIN,
        });
        restore(&home);
        let day = home.data.join("day");
        std::fs::create_dir_all(&day).unwrap();
        if locked {
            std::fs::create_dir(day.join(".work-2026-11-20.json.lock")).unwrap();
        } else {
            std::fs::write(day.join("work-2026-11-20.json"), "{").unwrap();
        }
        let before = observe_current(&home, &["--version"], &Side::Native);
        for argv in [
            &["day", "update", "/careerbrew", "--status", "done"][..],
            &[
                "day",
                "question",
                "add",
                "/careerbrew",
                "What next?",
                "--recheck",
                "https://example.com",
            ][..],
        ] {
            let result = observe_current(&home, argv, &Side::Native);
            // A damaged record of today is Python's; a lock path that is
            // not a file is refused here.
            if locked {
                assert_eq!(result.code, Some(2), "{result:?}");
                assert!(result.stdout.contains("Restore the work-day record"));
            } else {
                assert_eq!(result.code, Some(64), "{result:?}");
            }
            assert_eq!(result.files, before.files);
        }
    }
}

/// Python reads a day file from days ago that is not a map as empty (#2110).
#[test]
fn day_writers_read_an_old_day_file_that_is_not_a_map_as_empty() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "work-day-old-damaged",
        cli: &[],
        files: &[(".plaintext", ""), ("day/work-2026-11-17.json", "[1]")],
    });
    for argv in [
        &["day", "update", "/careerbrew", "--status", "done"][..],
        &[
            "day",
            "question",
            "add",
            "/careerbrew",
            "What next?",
            "--recheck",
            "https://example.com",
        ][..],
    ] {
        assert_same(&home, argv, true, "an old day file that is not a map");
    }
}

/// Python reads today's or yesterday's status file that is no map as empty
/// (#2413).
#[test]
fn the_day_run_and_day_update_read_a_recent_day_file_that_is_not_a_map_as_empty() {
    strict(NOW);
    for rel in ["day/work-2026-11-20.json", "day/work-2026-11-19.json"] {
        for body in ["[\"not\", \"an\", \"object\"]", "null", "0"] {
            let home = prepare_setup(&Setup {
                id: "work-day-recent-no-map",
                cli: &[],
                files: Box::leak(Box::new([(".plaintext", ""), (rel, body)])),
            });
            for argv in [
                &["day", "run"][..],
                &["day", "update", "/careerbrew", "--status", "done"][..],
            ] {
                assert_same(&home, argv, true, "a recent day file that is not a map");
            }
        }
    }
}

/// Settings work steps with the optional fields, and both spellings of one
/// (#2346). No command of a field runs.
#[test]
fn the_day_check_and_day_update_take_every_field_of_a_work_step() {
    strict(NOW);
    for (label, fields) in [
        ("cycle", "cycle: touch ran"),
        ("empty cycle field", "cycle: null"),
        ("review ask cycle", "review_ask_cycle: touch ran"),
        ("watch list", "watch: [feed:chat, 'file:a']"),
        ("watch text", "watch: feed:chat"),
        ("operator turn", "operatorTurn: true"),
        ("snake operator turn", "operator_turn: true"),
        (
            "camel then snake",
            "operatorTurn: true, operator_turn: false",
        ),
        (
            "snake then camel",
            "operator_turn: false, operatorTurn: true",
        ),
        ("long then snake", "longRunning: true, long_running: false"),
        ("snake then long", "long_running: false, longRunning: true"),
        (
            "later long spelling with operator turn",
            "long_running: false, longRunning: true, operatorTurn: true",
        ),
        ("bad cycle and watch", "cycle: 5, watch: [chat]"),
        ("bad watch", "watch: [chat]"),
    ] {
        let text = format!("timezone: Etc/UTC\nwork_steps: [{{step: /one, {fields}}}]\n");
        let home = prepare_setup(&Setup {
            id: "work-day-step-fields",
            cli: &[],
            files: Box::leak(Box::new([
                (".plaintext", ""),
                ("settings.yaml", &*Box::leak(text.into_boxed_str())),
            ])),
        });
        for argv in [
            &["day", "check", "--json"][..],
            &["day", "update", "/one", "--status", "running"][..],
            &["day", "check"][..],
        ] {
            assert_same(&home, argv, true, label);
        }
    }
}

/// A second reason stops the native plan: the step's fault is read from the
/// same later spelling that Python takes, so no wrong error is printed.
#[test]
fn a_later_alias_gives_no_step_fault_when_another_setting_goes_to_python() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "work-day-staging-alias",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "settings.yaml",
                "timezone: Etc/UTC\nsample_note: x\nwork_steps: [{step: /one, long_running: true, longRunning: false, operatorTurn: true}]\n",
            ),
        ],
    });
    assert_same(
        &home,
        &["day", "update", "/one", "--status", "running"],
        false,
        "a later alias with another setting",
    );
}

/// Python crashes on a refused installed plugin, so no plan exists to port.
/// The native program names the repair and writes no record (#2353).
#[test]
fn the_day_run_and_day_start_name_the_repair_of_a_refused_plugin() {
    strict(NOW);
    for (role, plugin) in [
        (
            "role: personal\n",
            ("plugins/steps-co/careerbrew-plugin.yaml", "name: BAD\n"),
        ),
        (
            "role: corporate\nlabel: synthetic\n",
            ("plugins/steps-co/careerbrew-plugin.yaml", "name: BAD\n"),
        ),
        // The lock names a plugin whose folder is gone.
        ("role: personal\n", ("plugins/.keep", "")),
    ] {
        let home = prepare_setup(&Setup {
            id: "work-day-refused-plugin",
            cli: &[],
            files: Box::leak(Box::new([
                (".plaintext", ""),
                ("machine.yaml", role),
                (
                    "plugins.lock.json",
                    "{\"plugins\": {\"steps-co\": {\"origin\": \"plugin:steps-co\"}}}",
                ),
                plugin,
            ])),
        });
        for argv in [
            &["day", "run"][..],
            &["day", "run", "--json"][..],
            &["day", "start"][..],
        ] {
            let records = |mut rows: Vec<String>| {
                rows.retain(|row| !row.starts_with("logs/") && !row.contains(".lock "));
                rows.sort();
                rows
            };
            let python = observe(&home, argv, &Side::Python);
            assert_ne!(python.code, Some(0), "{role} {argv:?}: {python:?}");
            let native = observe(&home, argv, &Side::Native);
            assert_eq!(native.code, Some(2), "{role} {argv:?}: {native:?}");
            assert!(
                native.stdout.contains("careerbrew plugin remove"),
                "{native:?}"
            );
            assert_eq!(
                records(native.files),
                records(python.files),
                "{argv:?} wrote"
            );
        }
    }
}

/// Python's shlex keeps a backslash in single quotes, and its limits count
/// characters. A plugin that passes there is not refused (#2353).
#[test]
fn a_plugin_that_python_accepts_does_not_stop_the_day_run() {
    strict(NOW);
    let manifest = format!(
        "name: steps-co\nversion: '1'\nwork_steps:\n- step: /one\n  verify: grep 'x\\' notes\n- step: /two\n  verify: test {long}\n  scope: [{wide}]\n",
        long = "\u{e9}".repeat(300),
        wide = "\u{e9}".repeat(150),
    );
    let home = prepare_setup(&Setup {
        id: "work-day-accepted-plugin",
        cli: &[],
        files: Box::leak(Box::new([
            (".plaintext", ""),
            (
                "plugins.lock.json",
                "{\"plugins\": {\"steps-co\": {\"name\": \"steps-co\", \"version\": \"1\", \"origin\": \"plugin:steps-co\"}}}",
            ),
            (
                "plugins/steps-co/careerbrew-plugin.yaml",
                &*Box::leak(manifest.into_boxed_str()),
            ),
        ])),
    });
    for argv in [&["day", "run", "--json"][..], &["day", "start"][..]] {
        let python = observe(&home, argv, &Side::Python);
        assert_eq!(python.code, Some(0), "{argv:?}: {python:?}");
        assert_same(&home, argv, false, "a plugin Python accepts");
        let native = observe(&home, argv, &Side::Native);
        assert!(!native.stdout.contains("invalid manifest"), "{native:?}");
    }
}

/// Negative control: two statuses leave different day files and lines, so
/// the comparison would see a wrong write.
#[test]
fn the_work_day_comparison_detects_a_planted_difference() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "plan-control",
        cli: &[],
        files: PLAIN,
    });
    let one = observe(
        &home,
        &["day", "update", "/careerbrew", "--status", "running"],
        &Side::Native,
    );
    let two = observe(
        &home,
        &["day", "update", "/careerbrew", "--status", "done"],
        &Side::Python,
    );
    assert_eq!(one.code, Some(0));
    assert_eq!(two.code, Some(0));
    assert_ne!(one.stdout, two.stdout);
    assert_ne!(one.files, two.files);
}

// ---------- wave 9: day question recheck, day render, day end ----------

const RECHECK: &str = "day.question.recheck";
const RENDER: &str = "day.render";
const END: &str = "day.end";

const LINKED: &[&[&str]] = &[
    &[
        "day",
        "question",
        "add",
        "/careerbrew",
        "pick a reviewer",
        "--recheck",
        "https://example.com/questions/pick-a-reviewer",
    ],
    &[
        "day",
        "question",
        "add",
        "/careerbrew",
        "is the page up?",
        "--recheck",
        "https://example.com/x",
    ],
];

/// An open question saved two days back: `open_records` carries it.
const CARRIED: &[(&str, &str)] = &[
    (".plaintext", ""),
    (
        "day/work-2026-11-18.json",
        "{\"day\": \"2026-11-18\", \"handled\": {}, \"rows\": [], \"questions\": [{\"id\": \"q-synth001\", \"step\": \"/careerbrew\", \"text\": \"synth ask\", \"options\": [\"a\", \"b\"], \"pick\": \"a\", \"createdAt\": \"2026-11-18T08:00:00+00:00\", \"recheck\": \"\", \"source\": \"plugin:synth\", \"closed\": \"\", \"closedAt\": \"\"}]}",
    ),
];

#[test]
fn day_question_recheck_matches_python() {
    strict(NOW);
    let empty = prepare_setup(&Setup {
        id: "recheck-empty",
        cli: &[],
        files: PLAIN,
    });
    let linked = prepare_setup(&Setup {
        id: "recheck-linked",
        cli: LINKED,
        files: PLAIN,
    });
    let blocked = prepare_setup(&Setup {
        id: "recheck-row",
        cli: BLOCKED,
        files: PLAIN,
    });
    let carried = prepare_setup(&Setup {
        id: "recheck-carried",
        cli: &[],
        files: CARRIED,
    });
    for (label, at) in [
        ("empty", &empty),
        ("linked", &linked),
        ("row", &blocked),
        ("carried", &carried),
    ] {
        for argv in [
            &["day", "question", "recheck"][..],
            &["day", "question", "recheck", "--json"][..],
        ] {
            assert_same(at, argv, true, &format!("{RECHECK} {label}"));
        }
    }
}

#[test]
fn question_recheck_with_a_plugin_grant_matches_python() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "question-recheck-grant",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-1249-business"]],
        files: CARRIED,
    });
    for args in [
        &["day", "question", "recheck"][..],
        &["day", "question", "recheck", "--json"],
    ] {
        assert!(assert_same(
            &home,
            args,
            true,
            "recheck with business reading grant"
        ));
    }
    let result = observe(
        &home,
        &["day", "question", "recheck", "--json"],
        &Side::Native,
    );
    assert!(result.stdout.contains("synth ask"), "{result:?}");
}

#[test]
fn a_review_question_without_a_github_connector_stays_open() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "recheck-missing-review-connector",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "day/work-2026-11-20.json",
                r#"{"questions":[{"id":"q-review","step":"/careerbrew","text":"Request a review","createdAt":"2026-11-20T08:00:00+00:00","recheck":"careerbrew:review-pr https://github.com/example/repo/pull/12","source":"agent","closed":"","closedAt":""}]}"#,
            ),
        ],
    });
    for args in [
        &["day", "question", "recheck"][..],
        &["day", "question", "recheck", "--json"][..],
    ] {
        let (result, _) = compare_live(&home, args, true, "review with no connector");
        assert!(result
            .stdout
            .contains("review recheck: could not verify PR state"));
    }
}

const PAGES_OFF: &[(&str, &str)] = &[(".plaintext", ""), ("settings.yaml", "run_pages: false\n")];

const PAGES_OFF_STEPS: &[(&str, &str)] = &[
    (".plaintext", ""),
    (
        "settings.yaml",
        "run_pages: false\nwork_steps:\n- /synth-review\n- step: /synth-ship\n  after: /synth-review\n",
    ),
];

const MIXED: &[&[&str]] = &[
    &["day", "update", "/synth-review", "--status", "running"],
    &["day", "update", "/synth-review", "--status", "done"],
    &[
        "day",
        "update",
        "/synth-ship",
        "--status",
        "failed",
        "--error-class",
        "tool",
    ],
    &["day", "update", "/careerbrew", "--needs-you", "pick one"],
    &[
        "day",
        "question",
        "add",
        "/careerbrew",
        "another ask",
        "--recheck",
        "https://example.com/questions/another-ask",
    ],
];

#[test]
fn day_render_matches_python() {
    strict(NOW);
    let empty = prepare_setup(&Setup {
        id: "render-empty",
        cli: &[],
        files: PAGES_OFF,
    });
    let blocked = prepare_setup(&Setup {
        id: "render-blocked",
        cli: BLOCKED,
        files: PAGES_OFF,
    });
    let mixed = prepare_setup(&Setup {
        id: "render-mixed",
        cli: MIXED,
        files: PAGES_OFF_STEPS,
    });
    for (label, at) in [("empty", &empty), ("blocked", &blocked), ("mixed", &mixed)] {
        assert_same(at, &["day", "render"], true, &format!("{RENDER} {label}"));
    }
}

const ENDED: &[(&str, &str)] = &[
    (".plaintext", ""),
    (
        "day/work-2026-11-20.json",
        "{\"day\": \"2026-11-20\", \"handled\": {}, \"rows\": [], \"end\": {\"at\": \"2026-11-20T08:30+00:00\", \"by\": \"owner\", \"handoff\": {\"prs\": 0, \"questions\": 0, \"other\": 0}, \"page\": \"\"}}",
    ),
];

const ENDED_BY_CLOCK: &[(&str, &str)] = &[
    (".plaintext", ""),
    (
        "day/work-2026-11-20.json",
        "{\"day\": \"2026-11-20\", \"handled\": {}, \"rows\": [], \"wrapup\": {\"at\": \"2026-11-20T08:00+00:00\", \"reminded\": \"\"}, \"end\": {\"at\": \"2026-11-20T08:45+00:00\", \"by\": \"clock\"}}",
    ),
];

#[test]
fn day_end_on_an_ended_day_matches_python() {
    strict(NOW);
    let owner = prepare_setup(&Setup {
        id: "end-owner",
        cli: &[],
        files: ENDED,
    });
    let clock = prepare_setup(&Setup {
        id: "end-clock",
        cli: &[],
        files: ENDED_BY_CLOCK,
    });
    for (label, at) in [("owner", &owner), ("clock", &clock)] {
        for argv in [&["day", "end"][..], &["day", "end", "--json"][..]] {
            assert_same(at, argv, true, &format!("{END} {label}"));
        }
    }
}

#[test]
fn repeated_day_end_reports_running_loops_in_text() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "end-still-running",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "day/work-2026-11-20.json",
                r#"{"day":"2026-11-20","handled":{},"rows":[],"end":{"at":"2026-11-20T08:30+00:00","by":"owner","pm":{"edited":true,"lines":3,"checks":0,"unlinked":1},"handoff":{"prs":1,"questions":2,"other":0},"page":""}}"#,
            ),
            (
                "day/loops.json",
                r#"{"passes":[],"inputs":{},"loops":[{"kind":"monitor","id":"synth-monitor","step":"/careerbrew","day":"2026-11-20","started":"2026-11-20T08:10+00:00","stopped":""},{"kind":"session","id":"synth-session","step":"","day":"2026-11-20","started":"2026-11-20T08:15+00:00","stopped":""}]}"#,
            ),
        ],
    });
    let args = ["day", "end"];
    let (report, _) = compare_live(&home, &args, true, "running loops after end");
    assert_eq!(report.code, Some(1));
    assert!(report.stdout.contains("waiting for 2 loop(s)"));
    assert!(report.stdout.contains("day loop stop --id synth-monitor"));
    assert!(report.stdout.contains("work session end synth-session"));
    assert_same_tty(&home, &args, "owner sees the running loops after end");
}

const PAGES_OFF_TERMS: &[(&str, &str)] = &[PAGES_OFF[0], PAGES_OFF[1], SAY_TERMS];

const ENDED_TERMS: &[(&str, &str)] = &[ENDED[0], ENDED[1], SAY_TERMS];

/// With terms to redact, the `day render` line (pages off) and the second
/// `day end` line come out as Python writes them.
#[test]
fn day_render_and_end_redact_as_python() {
    strict(NOW);
    let render = prepare_setup(&Setup {
        id: "render-terms",
        cli: &[],
        files: PAGES_OFF_TERMS,
    });
    let ended = prepare_setup(&Setup {
        id: "end-terms",
        cli: &[],
        files: ENDED_TERMS,
    });
    for (label, at, argv) in [
        (RENDER, &render, ["day", "render"]),
        (END, &ended, ["day", "end"]),
    ] {
        assert_same(at, &argv, true, &format!("{label} terms"));
        let native = observe(at, &argv, &Side::Native);
        assert!(native.stdout.contains("[REDACTED]"), "{}", native.stdout);
    }
}

#[test]
fn wave_nine_reads_used_project_and_command_records() {
    strict(NOW);
    let command = prepare_setup(&Setup {
        id: "wave9-refuse-command",
        cli: &[&[
            "day",
            "question",
            "add",
            "/careerbrew",
            "q",
            "--recheck",
            "true",
        ]],
        files: PLAIN,
    });
    let project = prepare_setup(&Setup {
        id: "wave9-refuse-project",
        cli: &[&["work", "project", "add", "synth-proj"]],
        files: PAGES_OFF,
    });
    let sealed = prepare_setup(&Setup {
        id: "wave9-sealed",
        cli: ASKED,
        files: &[],
    });
    assert_same(
        &sealed,
        &["day", "question", "recheck"],
        true,
        "sealed recheck",
    );
    for argv in [&["day", "question", "recheck"][..], &["day", "render"][..]] {
        assert_same(&project, argv, true, "work day with projects");
    }
    let argv = ["day", "question", "recheck"];
    assert_same(&command, &argv, true, "command recheck");
}

#[test]
fn work_day_turns_use_saved_schedule_and_session_questions() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "work-day-used-home",
        cli: ASKED_ONCE,
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "work_end: '18:30'\nwork_wrap_minutes: 45\nwork_days: [0, 2, 4]\nrun_pages: false\n"),
        ],
    });
    for argv in [
        &["day", "check", "--json"][..],
        &["day", "update", "/careerbrew", "--status", "running"][..],
        &["day", "render"][..],
        &["day", "question", "recheck", "--json"][..],
    ] {
        assert_same(&home, argv, true, "used work day");
    }
}

/// Negative control: an owner's end and a clock's end print different
/// lines, so the comparison would see a wrong end-of-day answer.
#[test]
fn the_ended_day_comparison_detects_a_planted_difference() {
    strict(NOW);
    let owner = prepare_setup(&Setup {
        id: "end-control-owner",
        cli: &[],
        files: ENDED,
    });
    let clock = prepare_setup(&Setup {
        id: "end-control-clock",
        cli: &[],
        files: ENDED_BY_CLOCK,
    });
    let one = observe(&owner, &["day", "end"], &Side::Native);
    let two = observe(&clock, &["day", "end"], &Side::Python);
    assert_eq!(one.code, Some(0));
    assert_eq!(two.code, Some(0));
    assert_ne!(one.stdout, two.stdout);
}

#[test]
fn route302_session_pr_state() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "session-pr",
        cli: OPEN,
        files: &[(".plaintext", "")],
    });
    for (id, state) in [
        ("sess-1", "ready"),
        ("synth-proj", "merged"),
        ("sess-1", "none"),
    ] {
        assert_same(
            &home,
            &["work", "session", "pr-state", id, state],
            true,
            "work.session.pr-state",
        );
    }
    const READY: &[&[&str]] = &[
        OPEN[0],
        OPEN[1],
        &["work", "session", "pr-state", "sess-1", "ready"],
    ];
    let ready = prepare_setup(&Setup {
        id: "session-pr-clear",
        cli: READY,
        files: &[],
    });
    assert_same(
        &ready,
        &["work", "session", "pr-state", "sess-1", "none"],
        true,
        "clear",
    );
    assert_same(
        &ready,
        &["work", "session", "pr-state", "bad", "ready"],
        true,
        "missing",
    );
}

#[test]
fn session_pr_state_preserves_a_legacy_claim() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "pr-state-legacy-claim",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "work/sessions.json",
                r#"{"sessions":[{"id":"sess-1","project":"synthetic","day":"2026-11-20","started":"2026-11-20T08:00:00+00:00","ended":""}],"claims":[{"resource":"pr:example/sample#1","session":"sess-1","until":"2026-11-20T16:00:00"}]}"#,
            ),
        ],
    });
    assert_same(
        &home,
        &["work", "session", "pr-state", "sess-1", "ready"],
        true,
        "legacy claim",
    );
}

#[test]
fn route302_day_active() {
    strict(NOW);
    const DAY: &str = "day/work-2026-11-20.json";
    const CASES: &[&[(&str, &str)]] = &[
        &[(DAY, r#"{}"#)],
        &[(DAY, r#"{"start":{"at":"2026-11-20T08:00:00+00:00"}}"#)],
        &[(DAY, r#"{"start":{"at":"2026-11-20T08:00+00:00"}}"#)],
        &[(DAY, r#"{"start":{"at":"2026-11-20T08:00Z"}}"#)],
        &[(DAY, r#"{"start":{"at":"2026-11-20 08:00:00+0000"}}"#)],
        &[(DAY, r#"{"start":{"at":"2026-11-20T08:00"}}"#)],
        &[(DAY, r#"{"start":{"at":"2026-11-20T09:01+00:00"}}"#)],
        &[(DAY, r#"{"start":{"at":"2026-11-20T04:30:00-04:00"}}"#)],
        &[(
            DAY,
            r#"{"start":{"at":"2026-11-20T08:59:59+00:00"},"end":null}"#,
        )],
        &[(DAY, r#"{"start":{"at":"2026-11-20T09:01:00+00:00"}}"#)],
        &[(DAY, r#"{"start":{"at":"2026-11-19T23:00:00+00:00"}}"#)],
    ];
    for files in CASES {
        let home = prepare_setup(&Setup {
            id: "active",
            cli: &[],
            files,
        });
        for args in [
            &["day", "active"][..],
            &["day", "active", "--window-hours", "1"],
        ] {
            assert_same(&home, args, true, "day.active");
        }
    }
}

// ---------- #302: day question check-text and stamp ----------

const CHECK_TEXT: &str = "day.question.check-text";
const STAMP: &str = "day.question.stamp";

/// `questions.qid("/careerbrew", "pick a reviewer")`, the ask `ASKED` saves.
const ASKED_ID: &str = "q-28edfbea";

const STAMPED: &[&[&str]] = &[
    ASKED[0],
    &[
        "day",
        "question",
        "stamp",
        ASKED_ID,
        "--evidence",
        "https://example.com/evidence/1",
    ],
];

const CLOSED: &[&[&str]] = &[ASKED[0], &["day", "question", "close", ASKED_ID]];

/// One saved link question, stamped at `$checked`, in today's day file.
macro_rules! stamped_day {
    ($checked:literal) => {
        &[
            (".plaintext", ""),
            (
                "day/work-2026-11-20.json",
                concat!(
                    "{\"day\": \"2026-11-20\", \"handled\": {}, \"rows\": [], \"questions\": [",
                    "{\"id\": \"q-synth001\", \"step\": \"/careerbrew\", ",
                    "\"text\": \"pick a reviewer for the synthetic draft\", \"options\": [], ",
                    "\"pick\": \"\", \"createdAt\": \"2026-11-20T08:00:00+00:00\", ",
                    "\"recheck\": \"https://example.com/questions/synthetic\", ",
                    "\"source\": \"agent\", \"closed\": \"\", \"closedAt\": \"\", ",
                    "\"checkedAt\": \"",
                    $checked,
                    "\", \"evidence\": \"https://example.com/evidence/1\"}]}"
                ),
            ),
        ]
    };
}

/// A saved question with no recheck: a live stamp needs an HTTPS one.
const NO_RECHECK: &[(&str, &str)] = &[
    (".plaintext", ""),
    (
        "day/work-2026-11-20.json",
        "{\"day\": \"2026-11-20\", \"handled\": {}, \"rows\": [], \"questions\": [{\"id\": \"q-plain001\", \"step\": \"/careerbrew\", \"text\": \"pick a base branch\", \"options\": [], \"pick\": \"\", \"createdAt\": \"2026-11-20T08:00:00+00:00\", \"recheck\": \"\", \"source\": \"agent\", \"closed\": \"\", \"closedAt\": \"\"}]}",
    ),
];

fn stamp<'a>(id: &'a str, evidence: &'a str) -> [&'a str; 6] {
    ["day", "question", "stamp", id, "--evidence", evidence]
}

fn check_text(text: &str) -> [&str; 4] {
    ["day", "question", "check-text", text]
}

#[test]
fn a_hostless_url_does_not_match_a_saved_pull_request() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "hostless-question-link",
        cli: &[&[
            "day",
            "question",
            "add",
            "/careerbrew",
            "review the draft",
            "--recheck",
            "https://example.com/acme/widget/pull/12",
        ]],
        files: PLAIN,
    });
    let args = [
        "day",
        "question",
        "add",
        "/careerbrew",
        "select the new owner",
        "--recheck",
        "https:///acme/widget/pull/12",
    ];
    let (result, _) = compare_live(&home, &args, true, "the URL needs a host to match a PR");
    assert_eq!(result.code, Some(0));
    let saved = std::fs::read_to_string(home.data.join("day/work-2026-11-20.json")).unwrap();
    assert!(saved.contains("select the new owner"));
    assert!(saved.contains("review the draft"));
}

#[test]
fn question_stamp_accepts_unicode_evidence() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "unicode-question-evidence",
        cli: ASKED,
        files: PLAIN,
    });
    for evidence in ["https://example.com/café", "https://exämple.com/evidence"] {
        let (result, _) = compare_live(&home, &stamp(ASKED_ID, evidence), true, "Unicode evidence");
        assert_eq!(result.code, Some(0));
    }
}

#[test]
fn question_check_text_uses_the_saved_command_result() {
    strict(NOW);
    for (command, code, answer) in [
        ("/usr/bin/true", 0, "is still open"),
        ("/usr/bin/false", 2, "recheck: closed (exit 1)"),
    ] {
        let day = NO_RECHECK[1]
            .1
            .replace(r#""recheck": """#, &format!(r#""recheck": "{command}""#));
        let home = prepare_setup(&Setup {
            id: "check-text-command",
            cli: &[],
            files: PLAIN,
        });
        plant(&home, NO_RECHECK[1].0, &day);
        let (result, _) = compare_live(
            &home,
            &check_text("pick a base branch"),
            true,
            "saved command recheck",
        );
        assert_eq!(result.code, Some(code));
        assert!(result.stdout.contains(answer));
    }
}

#[test]
fn route302_question_stamp() {
    strict(NOW);
    let asked = prepare_setup(&Setup {
        id: "stamp-asked",
        cli: ASKED,
        files: PLAIN,
    });
    for (label, evidence) in [
        ("stamped", "https://example.com/evidence/1"),
        ("IPv6 evidence", "https://[2001:db8::1]:443/evidence"),
        ("plain http", "http://example.com/evidence/1"),
        ("no host", "https://"),
        ("port only", "https://user@:443/evidence"),
        ("space", "https://example.com/a b"),
    ] {
        assert_same(
            &asked,
            &stamp(ASKED_ID, evidence),
            true,
            &format!("{STAMP} {label}"),
        );
    }
    assert_same(
        &asked,
        &stamp("q-00000000", "https://example.com/evidence/1"),
        true,
        "no matching question",
    );
    // `urlsplit` raises for a malformed bracketed host.
    assert!(!assert_same(
        &asked,
        &stamp(ASKED_ID, "https://[::1/evidence"),
        false,
        "bracket"
    ));
    let restamped = prepare_setup(&Setup {
        id: "stamp-again",
        cli: STAMPED,
        files: PLAIN,
    });
    assert_same(
        &restamped,
        &stamp(ASKED_ID, "https://example.com/evidence/1"),
        true,
        "same stamp writes nothing",
    );
    assert_same(
        &restamped,
        &stamp(ASKED_ID, "https://example.com/evidence/2"),
        true,
        "new evidence",
    );
    let closed = prepare_setup(&Setup {
        id: "stamp-closed",
        cli: CLOSED,
        files: PLAIN,
    });
    assert_same(
        &closed,
        &stamp(ASKED_ID, "https://example.com/evidence/1"),
        true,
        "closed",
    );
    let plain = prepare_setup(&Setup {
        id: "stamp-no-recheck",
        cli: &[],
        files: NO_RECHECK,
    });
    assert_same(
        &plain,
        &stamp("q-plain001", "https://example.com/evidence/1"),
        true,
        "no recheck",
    );
}

#[test]
fn route302_question_check_text() {
    strict(NOW);
    let asked = prepare_setup(&Setup {
        id: "check-text-asked",
        cli: ASKED,
        files: PLAIN,
    });
    let long = "a ".repeat(120);
    for (label, text) in [
        ("unstamped", "pick a reviewer"),
        ("unrecorded", "an unrecorded question"),
        ("empty", "   "),
        ("too long", long.as_str()),
    ] {
        assert_same(&asked, &check_text(text), true, label);
    }
    let stamped = prepare_setup(&Setup {
        id: "check-text-stamped",
        cli: STAMPED,
        files: PLAIN,
    });
    for (label, text) in [
        ("fresh", "pick a reviewer"),
        ("case and spaces", "  Pick   A reviewer "),
        ("other ask", "merge the synthetic branch"),
    ] {
        assert_same(
            &stamped,
            &check_text(text),
            true,
            &format!("{CHECK_TEXT} {label}"),
        );
    }
    // Reference and Unicode inputs use the same matching rules as Python.
    for text in [
        "pick 'a' reviewer",
        "pick a reviewer for #12",
        "pick a reviewer for AB-12",
        "pick https://example.com/x",
        "pick a reviewer\u{e9}",
    ] {
        assert_same(&stamped, &check_text(text), true, text);
    }
    let closed = prepare_setup(&Setup {
        id: "check-text-closed",
        cli: CLOSED,
        files: PLAIN,
    });
    assert_same(
        &closed,
        &check_text("pick a reviewer"),
        true,
        "closed today",
    );
    for (label, files) in [
        ("boundary", stamped_day!("2026-11-20T08:45:00+00:00")),
        ("stale", stamped_day!("2026-11-20T08:44:59+00:00")),
        ("micros", stamped_day!("2026-11-20T08:59:00.500000+00:00")),
        ("future", stamped_day!("2026-11-20T09:00:01+00:00")),
        ("empty stamp", stamped_day!("")),
    ] {
        let home = prepare_setup(&Setup {
            id: "check-text-day",
            cli: &[],
            files,
        });
        let text = "pick a reviewer for the synthetic draft";
        assert_same(&home, &check_text(text), true, label);
        // Seven of eight words shared: the same ask.
        let close = "please pick a reviewer for the synthetic draft";
        assert_same(&home, &check_text(close), true, label);
    }
    let no_recheck = prepare_setup(&Setup {
        id: "check-text-no-recheck",
        cli: &[],
        files: NO_RECHECK,
    });
    assert_same(
        &no_recheck,
        &check_text("pick a base branch"),
        true,
        "no recheck",
    );
}

/// Every command prints through `say`: with terms to redact, the native
/// lines are Python's lines. A `--json` text printed with `print` stays as
/// it is.
#[test]
fn lines_are_redacted_as_say_does() {
    strict(NOW);
    let native = |home: &Home, args: &[&str]| observe(home, args, &Side::Native).stdout;
    let day = prepare_setup(&Setup {
        id: "say-day",
        cli: &[],
        files: SAY_FILES,
    });
    let cases: [(&[&str], &str); 10] = [
        // Two `say` texts, each redacted on its own.
        (
            &["day", "check"],
            "[REDACTED]: /[REDACTED]\n[REDACTED] check: 0 [REDACTED], 0 to retry, 0 failed after a timeout\n",
        ),
        (
            &["day", "update", "/careerbrew", "--status", "running"],
            "[REDACTED]: /[REDACTED] is [REDACTED] (0/1 done); the page: [REDACTED] day render\n",
        ),
        (
            &["day", "update", "/careerbrew", "--status", "blocked", "--needs-you", "pick one"],
            "[REDACTED]: /[REDACTED] is blocked; needs you (0/1 done); the page: [REDACTED] day render\n  next: answer the ask in the end-of-steps [REDACTED]s, then run /[REDACTED] again\n",
        ),
        (
            &["day", "update", "/careerbrew", "--status", "failed", "--error-class", "tool"],
            "[REDACTED]: /[REDACTED] is failed (tool) (0/1 done); the page: [REDACTED] day render\n  next: read the log of /[REDACTED], fix the tool or the step, then run /[REDACTED] again\n",
        ),
        // An `error:` line is one `say` text too.
        (
            &["day", "update", "/synth-missing", "--status", "running"],
            "error: step /synth-missing is not in today's plan (steps: /[REDACTED]; see `[REDACTED] day run`) (breaks US-94)\n",
        ),
        (
            &["day", "question", "add", "/careerbrew", " "],
            "error: the [REDACTED] text is empty (breaks US-104)\n",
        ),
        (
            &["day", "question", "add", "/careerbrew", "q"],
            "error: supply --[REDACTED] so the ask can be checked before it reaches the owner (breaks US-104)\n",
        ),
        (
            &["day", "question", "recheck"],
            "[REDACTED]s: 0 to ask, 0 dropped as closed, 0 for an agent to check\n",
        ),
        (
            &["day", "question", "stamp", "q-nope", "--evidence", "https://example.com/x"],
            "error: no matching [REDACTED] (breaks US-104)\n",
        ),
        (
            &["day", "question", "check-text", "is the page up?"],
            "error: ask needs exactly one matching [REDACTED] (breaks US-104)\n",
        ),
    ];
    for (args, line) in cases {
        assert!(assert_same(&day, args, true, "say-day"), "{args:?}");
        assert_eq!(native(&day, args), line, "{args:?}");
    }
    for args in [
        &["day", "check", "--json"][..],
        &["day", "question", "recheck", "--json"],
    ] {
        assert!(assert_same(&day, args, true, "say-day json"), "{args:?}");
        assert!(!native(&day, args).contains("[REDACTED]"), "{args:?}");
    }
    let session = prepare_setup(&Setup {
        id: "say-session",
        cli: OPEN,
        files: SAY_FILES,
    });
    let cases: [(&[&str], &str); 3] = [
        (
            &["work", "session", "handoff", "sess-1", "draft is ready; next: ask for review"],
            "[REDACTED] written for [REDACTED] sess-1 (Project [REDACTED]s in [REDACTED] day [REDACTED] show); end it: [REDACTED] work [REDACTED] end sess-1\n",
        ),
        (
            &["work", "session", "ask", "sess-9", "q"],
            "error: no open [REDACTED] 'sess-9': open one with `[REDACTED] work [REDACTED] open <project> --id <[REDACTED] id>` ([REDACTED] work [REDACTED] list shows them) (breaks US-107)\n",
        ),
        (
            &["work", "session", "open", "nope", "--id", "sess-2"],
            "error: unknown project: add it first with `[REDACTED] work project add <name>` ([REDACTED] work project list shows them) (breaks US-107)\n",
        ),
    ];
    for (args, line) in cases {
        assert!(assert_same(&session, args, true, "say-session"), "{args:?}");
        assert_eq!(native(&session, args), line, "{args:?}");
    }
}

#[test]
fn a_plugin_without_a_business_grant_is_served() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "guard-15-plugin",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-acme"]],
        files: &[(".plaintext", ""), ("settings.yaml", "timezone: Etc/UTC\n")],
    });
    let args = ["work", "session", "open", "nothing"];
    assert!(assert_same(&home, &args, true, "plugin home"));
}

#[test]
fn a_plugin_that_grants_business_reading_matches_python() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "guard-15-grant",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-1249-business"]],
        files: &[(".plaintext", ""), ("settings.yaml", "timezone: Etc/UTC\n")],
    });
    assert!(assert_same(
        &home,
        &["work", "session", "open", "nothing"],
        true,
        "plugin grant"
    ));
}

#[test]
fn live_question_checks_match_python_with_a_signin_probe_and_github_connector() {
    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "questions-live-provider",
        cli: OPEN,
        files: PLAIN,
    });
    plant(&home, "settings.yaml", "work_signin_probe: 'false'\n");
    plant(
        &home,
        "work/connectors.yaml",
        "connectors:\n- kind: github\n  api: https://api.example.com\n  token: env:SYNTH_REVIEW_TOKEN\n",
    );
    let fixtures = home._dir.path().join("review-http");
    let api = fixtures.join("api.example.com");
    std::fs::create_dir_all(&api).unwrap();
    let pull = api.join("repos_sample_widget_pulls_7.json");
    let stem = r#"{"number":7,"html_url":"https://example.com/sample/widget/pull/7","merged":false,"state":"open","user":{"login":"author"},"requested_reviewers":[],"requested_teams":[]}"#;
    std::fs::write(&pull, stem).unwrap();
    let reviews = api.join("repos_sample_widget_pulls_7_reviews.json");
    std::fs::write(&reviews, "[]").unwrap();
    with_env(
        &mut home,
        "CAREERBREW_HTTP_FIXTURES",
        fixtures.to_str().unwrap(),
    );
    with_env(&mut home, "SYNTH_REVIEW_TOKEN", "synthetic-review");
    let review = "careerbrew:review-pr https://example.com/sample/widget/pull/7";
    for (text, check) in [
        ("check sign-in", "careerbrew:signin"),
        ("ask for review", review),
    ] {
        for argv in [
            &[
                "day",
                "question",
                "add",
                "/careerbrew",
                text,
                "--recheck",
                check,
            ][..],
            &["work", "session", "ask", "sess-1", text, "--recheck", check],
        ] {
            let (out, _) = compare_live(&home, argv, true, "live question before saving");
            assert_eq!(out.code, Some(0), "{argv:?} {out:?}");
        }
    }
    plant(
        &home,
        "day/work-2026-11-20.json",
        r#"{"day":"2026-11-20","rows":[],"handled":{},"questions":[{"id":"q-review","step":"/careerbrew","text":"Ask for review","options":[],"pick":"","createdAt":"2026-11-20T08:00:00+00:00","recheck":"careerbrew:review-pr https://example.com/sample/widget/pull/7","source":"agent","closed":"","closedAt":""}]}"#,
    );
    let argv = ["day", "question", "recheck", "--json"];
    let (open, _) = compare_live(&home, &argv, true, "open GitHub review");
    assert!(
        open.stdout.contains("review recheck: still open"),
        "{open:?}"
    );
    std::fs::write(
        reviews,
        r#"[{"state":"APPROVED","user":{"login":"reviewer","type":"User"},"submitted_at":"2026-11-20T08:30:00Z"}]"#,
    )
    .unwrap();
    let (closed, _) = compare_live(&home, &argv, true, "submitted GitHub review");
    assert!(
        closed
            .stdout
            .contains("review recheck: reviewer has responded"),
        "{closed:?}"
    );
}

#[test]
fn day_end_text_retry_after_only_the_claim_matches_python() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "end-claim-and-monitor",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "day/work-2026-11-20.json",
                r#"{"day":"2026-11-20","handled":{},"rows":[],"end":{"at":"2026-11-20T08:30+00:00","by":"owner"}}"#,
            ),
            (
                "day/loops.json",
                r#"{"passes":[],"inputs":{},"loops":[{"kind":"monitor","id":"synth-monitor","step":"/careerbrew","day":"2026-11-20","started":"2026-11-20T08:10+00:00","stopped":""}]}"#,
            ),
        ],
    });
    let before = observe(&home, &["--version"], &Side::Native);
    let (retry, _) = compare_live(&home, &["day", "end"], true, "retry after the end claim");
    assert_eq!(retry.code, Some(2));
    assert!(retry.stdout.contains("waiting for 1 loop(s)"));
    let without_locks = |files: Vec<String>| {
        files
            .into_iter()
            .filter(|line| !line.split_once(' ').unwrap().0.ends_with(".lock"))
            .collect::<Vec<_>>()
    };
    assert_eq!(without_locks(retry.files), without_locks(before.files));
}

#[test]
fn first_day_end_matches_python_with_a_calendar_and_evidence_sources() {
    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "end-local-calendar-and-connectors",
        cli: &[],
        files: PAGES_OFF,
    });
    let calendar = home._dir.path().join("work.ics");
    std::fs::write(
        &calendar,
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:synthetic\r\nBEGIN:VEVENT\r\nUID:synthetic\r\nDTSTART:20261120T140000Z\r\nDTEND:20261120T150000Z\r\nSUMMARY:Synthetic review\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n",
    )
    .unwrap();
    plant(
        &home,
        "day/calendars.yaml",
        &format!(
            "calendars:\n- kind: ics\n  path: '{}'\n",
            calendar.display()
        ),
    );
    plant(&home, "work/sources.yaml", "sources: [{kind: gh}]\n");
    plant(
        &home,
        "work/connectors.yaml",
        "connectors: [{kind: slack}]\n",
    );
    // A fixed wall clock also controls the day-log planner.
    with_env(&mut home, "TZ", "Etc/UTC");
    let (end, _) = compare_live(
        &home,
        &["day", "end", "--json"],
        true,
        "first end with calendar and sources",
    );
    assert_eq!(end.code, Some(0), "{end:?}");
}

#[test]
fn first_day_end_uses_the_team_pm_title() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "end-team-pm-title",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "settings.yaml",
                "run_pages: false\nselected_team: sample-team\n",
            ),
            (
                "plugins.lock.json",
                r#"{"plugins":{"sample":{"name":"sample","version":"1","origin":"plugin:sample"}}}"#,
            ),
            (
                "plugins/sample/careerbrew-plugin.yaml",
                "name: sample\nversion: '1'\nteam_settings: teams.yaml\n",
            ),
            (
                "plugins/sample/teams.yaml",
                "sample-team:\n  pm_report_title: Synthetic team update\n  pm_email: ignored@example.com\n",
            ),
        ],
    });
    let (end, _) = compare_live(
        &home,
        &["day", "end", "--json"],
        true,
        "first end with a team PM title",
    );
    assert_eq!(end.code, Some(0));
}

#[test]
fn first_day_end_uses_personal_pm_settings_when_the_team_declares_only_delivery() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "end-team-pm-delivery",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "run_pages: false\nselected_team: sample-team\npm_report_title: Personal update\npm_send_via: email\npm_email: personal@example.com\n"),
            (
                "plugins.lock.json",
                r#"{"plugins":{"sample":{"name":"sample","version":"1","origin":"plugin:sample"}}}"#,
            ),
            (
                "plugins/sample/careerbrew-plugin.yaml",
                "name: sample\nversion: '1'\nteam_settings: teams.yaml\n",
            ),
            (
                "plugins/sample/teams.yaml",
                "sample-team:\n  pm_send_via: slack\n  pm_slack: synthetic-channel\n",
            ),
        ],
    });
    let (end, _) = compare_live(
        &home,
        &["day", "end", "--json"],
        true,
        "team delivery does not override personal PM settings",
    );
    assert_eq!(end.code, Some(0));
    let args = ["day", "end"];
    let python = observe_tty(&home, &args, &Side::Python);
    let native = observe_tty(&home, &args, &Side::Native);
    let console = observe_tty(&home, &args, &Side::Console);
    assert_eq!(native.code, Some(0));
    assert!(python.stdout.contains("Personal update 2026-11-20"));
    assert_eq!(native.stdout, python.stdout);
    assert_eq!(console.stdout, python.stdout);
    assert_eq!(native.events, python.events);
    assert_eq!(console.events, python.events);
}

#[test]
fn first_day_end_grades_the_selected_team_target_with_a_personal_override() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "end-team-target",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "settings.yaml",
                "run_pages: false\nselected_team: sample-team\n",
            ),
            (
                "plugins.lock.json",
                r#"{"plugins":{"sample":{"name":"sample","version":"1","origin":"plugin:sample"}}}"#,
            ),
            (
                "plugins/sample/careerbrew-plugin.yaml",
                "name: sample\nversion: '1'\nteam_settings: teams.yaml\n",
            ),
            (
                "plugins/sample/teams.yaml",
                "sample-team:\n  target_level: staff\n  feed_ask_overdue_hours: 5\n",
            ),
        ],
    });
    let args = ["day", "end", "--json"];
    let (staff, _) = compare_live(&home, &args, true, "team grading target");
    assert!(staff
        .events
        .iter()
        .any(|row| row.contains("work.ladder_grade")));
    plant(
        &home,
        "settings.yaml",
        "run_pages: false\nselected_team: sample-team\ntarget_level: synthetic-unknown\n",
    );
    let (unknown, _) = compare_live(&home, &args, true, "personal grading target");
    assert_eq!(unknown.code, Some(0));
    assert!(unknown
        .events
        .iter()
        .all(|row| !row.contains("work.ladder_grade")));
    plant(
        &home,
        "plugins/sample/teams.yaml",
        "sample-team:\n  feed_ask_overdue_hours: 5\n",
    );
    plant(
        &home,
        "settings.yaml",
        "run_pages: false\nselected_team: sample-team\n",
    );
    let (overdue, _) = compare_live(&home, &args, true, "team ask aging does not change day end");
    assert_eq!(overdue.code, Some(0));
}

#[test]
fn a_round_across_a_minute_runs_again() {
    // A round reads the clock twice, or once when its answers agree.
    let rounds = |clock: &[u64], agree_at: usize| {
        let (at, mut runs) = (std::cell::Cell::new(0), 0);
        common::within_one_minute(
            || clock[at.replace(at.get() + 1)],
            |round: &usize| *round == agree_at,
            || {
                runs += 1;
                runs
            },
        )
    };
    assert_eq!(rounds(&[7, 8], 1), 1, "agreement needs no second round");
    assert_eq!(rounds(&[7, 7], 0), 1, "a real difference is not repeated");
    assert_eq!(rounds(&[7, 8, 8, 8], 0), 2, "a minute passed once");
    assert_eq!(rounds(&[1, 2, 2, 3, 3, 4], 0), 3, "three rounds at most");
}

#[test]
fn a_quiet_refusal_agrees_and_a_difference_does_not() {
    let saw = |code: i32, stdout: &str| Observed {
        code: Some(code),
        stdout: stdout.into(),
        files: vec![],
        events: vec![],
    };
    let round = |direct: Observed, console: Observed| {
        common::round_agrees(&(saw(0, "11:14"), direct, console))
    };
    assert!(round(saw(0, "11:14"), saw(0, "11:14")));
    assert!(round(saw(64, ""), saw(0, "11:14")), "a quiet refusal");
    assert!(!round(saw(64, "text"), saw(0, "11:14")), "a loud refusal");
    assert!(!round(saw(0, "11:15"), saw(0, "11:14")), "native differs");
    assert!(!round(saw(64, ""), saw(0, "11:15")), "the console differs");
}

#[test]
fn first_day_end_grades_against_the_plugin_ladder() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "end-plugin-ladder",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "run_pages: false\nselected_team: sample-team\n"),
            (
                "plugins.lock.json",
                r#"{"plugins":{"sample":{"name":"sample","version":"1","origin":"plugin:sample"}}}"#,
            ),
            (
                "plugins/sample/careerbrew-plugin.yaml",
                "name: sample\nversion: '1'\nteam_settings: teams.yaml\nprovides:\n  ladders: ladders/*.yaml\n",
            ),
            (
                "plugins/sample/teams.yaml",
                "sample-team:\n  ladder: sample-eng\n  target_level: one\n",
            ),
            (
                "plugins/sample/ladders/engineering.yaml",
                "id: sample-eng\nlevels: [one]\ncompetencies:\n- {id: review, name: Review, weight: 1, signals: {}, expect: {one: 1}}\n",
            ),
        ],
    });
    let (end, _) = compare_live(
        &home,
        &["day", "end", "--json"],
        true,
        "first end grades against the selected plugin ladder",
    );
    assert_eq!(end.code, Some(0));
    assert!(end
        .events
        .iter()
        .any(|row| row.contains("work.ladder_grade") && row.contains("none\": 1")));
}

#[test]
fn first_day_end_matches_python_with_a_recorded_outlook_calendar() {
    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "end-outlook-calendar",
        cli: &[],
        files: PAGES_OFF,
    });
    let fixtures = home._dir.path().join("outlook-http");
    let graph = fixtures.join("graph.microsoft.com");
    std::fs::create_dir_all(&graph).unwrap();
    std::fs::write(
        graph.join("v1.0_me_calendarView.json"),
        r#"{"value":[{"id":"synthetic-meeting","subject":"Synthetic review","start":{"dateTime":"2026-11-20T14:30:00.0000000"},"end":{"dateTime":"2026-11-20T15:00:00.0000000"},"showAs":"busy"}]}"#,
    )
    .unwrap();
    with_env(
        &mut home,
        "CAREERBREW_HTTP_FIXTURES",
        fixtures.to_str().unwrap(),
    );
    with_env(&mut home, "SYNTHETIC_OUTLOOK", "synthetic");
    let args = ["day", "end", "--json"];
    plant(
        &home,
        "work/connectors.yaml",
        "connectors:\n- {kind: outlook, token: 'env:SYNTHETIC_OUTLOOK'}\n",
    );
    let (end, _) = compare_live(
        &home,
        &args,
        true,
        "first end reads Outlook calendar events",
    );
    assert_eq!(end.code, Some(0));
    let login = fixtures.join("login.microsoftonline.com");
    std::fs::create_dir_all(&login).unwrap();
    std::fs::write(
        login.join("organizations_oauth2_v2.0_token.json"),
        r#"{"access_token":"synthetic-access","expires_in":3600}"#,
    )
    .unwrap();
    plant(&home, "work/outlook-auth.json", "{\"reconnect\": true}");
    plant(
        &home,
        "work/connectors.yaml",
        "connectors:\n- {kind: outlook, auth: device, client_id: synthetic, token: 'env:SYNTHETIC_OUTLOOK'}\n",
    );
    let (device, _) = compare_live(&home, &args, true, "first end refreshes Outlook sign-in");
    assert_eq!(device.code, Some(0));
    std::fs::write(
        graph.join("v1.0_me_calendarView.json"),
        r#"{"__status":503}"#,
    )
    .unwrap();
    let (failed_calendar, _) = compare_live(
        &home,
        &args,
        true,
        "day end saves after a Graph outage following refresh",
    );
    assert_eq!(failed_calendar.code, Some(0));
    assert!(failed_calendar
        .events
        .iter()
        .any(|row| row.contains("calendar.error")
            && row.contains("httperror")
            && row.contains("graph")));
    assert!(failed_calendar
        .files
        .iter()
        .any(|file| file.starts_with("day/work-2026-11-20.json ")));
    assert!(failed_calendar
        .files
        .iter()
        .any(|file| file.starts_with("work/outlook-auth.json ")));

    std::fs::write(graph.join("v1.0_me_calendarView.json"), r#"{"value":[]}"#).unwrap();
    plant(&home, "work/connectors.yaml", "connectors: []\n");
    plant(
        &home,
        "plugins.lock.json",
        r#"{"plugins":{"sample":{"name":"sample","version":"1","origin":"plugin:sample"}}}"#,
    );
    plant(
        &home,
        "plugins/sample/careerbrew-plugin.yaml",
        "name: sample\nversion: '1'\nprovides: {evidence_sources: sources.yaml}\n",
    );
    plant(
        &home,
        "plugins/sample/sources.yaml",
        "sources: [{kind: outlook, token: 'env:SYNTHETIC_OUTLOOK'}]\n",
    );
    let (plugin, _) = compare_live(
        &home,
        &args,
        true,
        "first end reads a plugin Outlook calendar",
    );
    assert_eq!(plugin.code, Some(0));
}

#[test]
fn github_review_recheck_uses_the_https_proxy_without_sending_the_bearer_to_it() {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::time::{Duration, Instant};

    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "questions-review-proxy",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "work/connectors.yaml",
                "connectors: [{kind: github, api: 'https://api.example.com', token: 'env:SYNTH_REVIEW_TOKEN'}]\n",
            ),
            (
                "day/work-2026-11-20.json",
                r#"{"day":"2026-11-20","rows":[],"handled":{},"questions":[{"id":"q-review","step":"/careerbrew","text":"Ask for review","options":[],"pick":"","createdAt":"2026-11-20T08:00:00+00:00","recheck":"careerbrew:review-pr https://example.com/sample/widget/pull/7","source":"agent","closed":"","closedAt":""}]}"#,
            ),
        ],
    });
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    with_env(
        &mut home,
        "https_proxy",
        &format!("http://{}", listener.local_addr().unwrap()),
    );
    with_env(&mut home, "NO_PROXY", "api.example.com:8443");
    with_env(&mut home, "SYNTH_REVIEW_TOKEN", "synthetic-review");
    let proxy = std::thread::spawn(move || {
        let end = Instant::now() + Duration::from_secs(10);
        let mut count = 0;
        while count < 3 && Instant::now() < end {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    // An accepted socket can inherit the listener's nonblocking mode.
                    stream.set_nonblocking(false).unwrap();
                    stream
                        .set_read_timeout(Some(Duration::from_secs(2)))
                        .unwrap();
                    let mut reader = BufReader::new(&stream);
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    assert!(line.starts_with("CONNECT api.example.com:443 "));
                    while !line.trim().is_empty() {
                        assert!(!line.to_lowercase().starts_with("authorization:"));
                        assert!(!line.contains("synthetic-review"));
                        line.clear();
                        if reader.read_line(&mut line).unwrap() == 0 {
                            break;
                        }
                    }
                    stream.write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
                    count += 1;
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(error) => panic!("proxy accept: {error}"),
            }
        }
        count
    });
    let (out, _) = compare_live(
        &home,
        &["day", "question", "recheck", "--json"],
        true,
        "review recheck uses the proxy despite a no-proxy entry for another port",
    );
    assert!(out
        .stdout
        .contains("review recheck: could not verify PR state"));
    assert_eq!(proxy.join().unwrap(), 3);
}

/// Both clients trust this test's CA through their regular certificate loader.
fn review_test_tls(dir: &std::path::Path) -> std::sync::Arc<rustls::ServerConfig> {
    use rustls::pki_types::{pem::PemObject, CertificateDer, PrivateKeyDer};

    let openssl = |args: &[&str]| {
        let out = std::process::Command::new("openssl")
            .current_dir(dir)
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    // Own settings: the system's may already mark a CA, and an old openssl
    // then writes `basicConstraints` twice, which rustls refuses (#1934).
    std::fs::write(
        dir.join("ca.cnf"),
        "[req]\ndistinguished_name=name\n[name]\n[ca]\nbasicConstraints=critical,CA:TRUE\n",
    )
    .unwrap();
    openssl(&[
        "req",
        "-x509",
        "-newkey",
        "rsa:2048",
        "-nodes",
        "-days",
        "2",
        "-subj",
        "/CN=Careerbrew Test CA",
        "-config",
        "ca.cnf",
        "-extensions",
        "ca",
        "-keyout",
        "ca.key",
        "-out",
        "ca.pem",
    ]);
    openssl(&[
        "req",
        "-newkey",
        "rsa:2048",
        "-nodes",
        "-subj",
        "/CN=localhost",
        "-keyout",
        "server.key",
        "-out",
        "server.csr",
    ]);
    std::fs::write(
        dir.join("server.ext"),
        "subjectAltName=DNS:localhost,IP:127.0.0.1\nextendedKeyUsage=serverAuth\n",
    )
    .unwrap();
    openssl(&[
        "x509",
        "-req",
        "-in",
        "server.csr",
        "-CA",
        "ca.pem",
        "-CAkey",
        "ca.key",
        "-CAcreateserial",
        "-days",
        "2",
        "-extfile",
        "server.ext",
        "-out",
        "server.pem",
    ]);
    let cert = CertificateDer::from_pem_file(dir.join("server.pem")).unwrap();
    let key = PrivateKeyDer::from_pem_file(dir.join("server.key")).unwrap();
    std::sync::Arc::new(
        rustls::ServerConfig::builder()
            .with_no_client_auth()
            .with_single_cert(vec![cert], key)
            .unwrap(),
    )
}

#[test]
fn github_review_recheck_refuses_live_same_and_cross_origin_redirects() {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::time::{Duration, Instant};

    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "questions-review-redirect",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "day/work-2026-11-20.json",
                r#"{"day":"2026-11-20","rows":[],"handled":{},"questions":[{"id":"q-review","step":"/careerbrew","text":"Ask for review","options":[],"pick":"","createdAt":"2026-11-20T08:00:00+00:00","recheck":"careerbrew:review-pr https://127.0.0.1/sample/widget/pull/7","source":"agent","closed":"","closedAt":""}]}"#,
            ),
        ],
    });
    let certs = tempfile::tempdir().unwrap();
    let tls = review_test_tls(certs.path());
    with_env(
        &mut home,
        "SSL_CERT_FILE",
        certs.path().join("ca.pem").to_str().unwrap(),
    );
    with_env(&mut home, "NO_PROXY", "*");
    with_env(&mut home, "SYNTH_REVIEW_TOKEN", "synthetic-review");

    for (status, cross) in [("307 Temporary Redirect", false), ("302 Found", true)] {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let address = listener.local_addr().unwrap();
        plant(
            &home,
            "work/connectors.yaml",
            &format!("connectors: [{{kind: github, api: 'https://{address}', token: 'env:SYNTH_REVIEW_TOKEN'}}]\n"),
        );
        let location = if cross {
            format!("https://localhost:{}/redirected", address.port())
        } else {
            "/redirected".into()
        };
        let tls = tls.clone();
        let (stop, stopped) = std::sync::mpsc::channel();
        let server = std::thread::spawn(move || {
            let end = Instant::now() + Duration::from_secs(20);
            let mut requests = Vec::new();
            while Instant::now() < end {
                let stream = match listener.accept() {
                    Ok((stream, _)) => stream,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        match stopped.recv_timeout(Duration::from_millis(5)) {
                            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                            _ => break,
                        }
                    }
                    Err(error) => panic!("review API accept: {error}"),
                };
                // An accepted socket can inherit the listener's nonblocking mode.
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                stream
                    .set_write_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                let mut stream = rustls::StreamOwned::new(
                    rustls::ServerConnection::new(tls.clone()).unwrap(),
                    stream,
                );
                let mut reader = BufReader::new(&mut stream);
                let mut request = String::new();
                let mut line = String::new();
                while reader.read_line(&mut line).unwrap() != 0 && line != "\r\n" {
                    request.push_str(&line);
                    line.clear();
                }
                let first = request.starts_with("GET /repos/sample/widget/pulls/7 ");
                requests.push((
                    first,
                    request
                        .to_ascii_lowercase()
                        .contains("authorization: bearer synthetic-review\r\n"),
                ));
                if first {
                    write!(stream, "HTTP/1.1 {status}\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
                } else {
                    let closed = r#"{"html_url":"https://127.0.0.1/sample/widget/pull/7","number":7,"merged":false,"state":"closed"}"#;
                    write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{closed}", closed.len()).unwrap();
                }
                stream.flush().unwrap();
                stream.conn.send_close_notify();
                let _ = stream.flush();
            }
            requests
        });

        let (out, _) = compare_live(
            &home,
            &["day", "question", "recheck", "--json"],
            true,
            status,
        );
        let _ = stop.send(());
        assert_eq!(
            server.join().unwrap(),
            [(true, true); 3],
            "{status}: only the original authenticated requests may reach the server"
        );
        assert!(
            out.stdout
                .contains("review recheck: could not verify PR state"),
            "{out:?}"
        );
        let day = std::fs::read_to_string(home.data.join("day/work-2026-11-20.json")).unwrap();
        let day: serde_json::Value = serde_json::from_str(&day).unwrap();
        assert_eq!(day["questions"][0]["closed"], "");
    }
}

#[test]
fn a_business_grant_serves_day_and_session_commands_like_python() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "grant-day-session",
        cli: &[
            &["plugin", "add", "tests/fixtures/plugin-1249-business"],
            &["work", "project", "add", "synth-proj"],
            &["work", "session", "open", "synth-proj", "--id", "sess-1"],
        ],
        files: PLAIN,
    });
    for args in [
        &["day", "active"][..],
        &["day", "render"][..],
        &["day", "check"][..],
        &["day", "update", "/careerbrew", "--status", "running"][..],
        &[
            "work",
            "session",
            "handoff",
            "sess-1",
            "first status; next: review the draft",
        ][..],
    ] {
        assert_same(&home, args, true, "plugin grant");
    }
}

/// A home in daily use (#1995): every command on the work-day plan is native
/// beside the files of other features.
#[test]
fn the_work_day_serves_the_used_home() {
    strict("2026-12-03T10:00:00+00:00");
    let home = prepare_setup(&Setup {
        id: "used",
        cli: &[&["init"]],
        files: &[],
    });
    used::fill(&home);
    keep(&home);
    for args in [
        &["day", "check"][..],
        &["day", "check", "--json"],
        &["day", "update", "/careerbrew", "--status", "running"],
        &["day", "update", "/sample-step", "--status", "done"],
        &["day", "render"],
        &[
            "day",
            "question",
            "add",
            "/careerbrew",
            "q",
            "--recheck",
            "https://example.com/q",
        ],
        &["day", "question", "recheck"],
        &[
            "day",
            "question",
            "stamp",
            "q-missing",
            "--evidence",
            "https://example.com/x",
        ],
        &["day", "question", "check-text", "Synthetic question"],
    ] {
        assert_same(&home, args, true, "used");
    }
}

/// `day next`, `plan`, `log` and `end` accept the records of other features,
/// the empty mail list and an unmarked url source (#1995).
#[test]
fn the_plan_log_and_end_serve_the_used_home() {
    // `day plan` hands over a pin with an offset.
    strict("2026-12-03T10:00:00");
    let home = prepare_setup(&Setup {
        id: "used-plan-end",
        cli: &[&["init"]],
        files: &[],
    });
    used::fill(&home);
    keep(&home);
    for args in [
        &["day", "next"][..],
        &["day", "plan"],
        &["day", "plan", "--date", "2026-12-05"],
        &["day", "log"],
        &["day", "log", "--date", "2026-12-01"],
        &["day", "end"],
        &["day", "end", "--json"],
    ] {
        assert_same(&home, args, true, "used plan and end");
    }
}

/// `day end` over the same hand-written files as `step_day_rows` (#1995).
#[test]
fn the_day_end_serves_hand_written_files() {
    strict(NOW);
    for (rel, text) in [
        ("goals.yaml", ""),
        ("goals.yaml", "extra: 1\n"),
        ("day/plan-2026-11-20.json", "{}"),
        ("day/plan-2026-11-20.json", "null"),
        ("day/inbox.json", "null"),
    ] {
        let home = prepare_setup(&Setup {
            id: "hand-written-end",
            cli: &[],
            files: &[(".plaintext", ""), ("settings.yaml", "run_pages: false\n")],
        });
        plant(&home, rel, text);
        assert_same(&home, &["day", "end"], true, rel);
    }
}

/// The focus page and the PM commands over the same hand-written files.
#[test]
fn focus_and_the_pm_commands_serve_hand_written_files() {
    strict(NOW);
    for (rel, text) in [
        ("goals.yaml", ""),
        ("day/plan-2026-11-20.json", "{}"),
        ("day/inbox.json", "null"),
    ] {
        let home = prepare_setup(&Setup {
            id: "hand-written-pm",
            cli: &[],
            files: &[(".plaintext", ""), ("settings.yaml", "run_pages: false\n")],
        });
        plant(&home, rel, text);
        for args in [&["work", "focus"], &["day", "pm-grade"], &["day", "send"]] {
            assert_same(&home, args, true, rel);
        }
    }
}

/// Python reads today's plan only in free work time. After hours the log
/// keeps its advice over a plan that it cannot use.
#[test]
fn the_day_log_keeps_its_advice_after_hours() {
    strict("2026-11-20T22:00:00");
    for command in ["log", "end"] {
        let home = prepare_setup(&Setup {
            id: "after-hours-plan",
            cli: &[],
            files: &[(".plaintext", ""), ("settings.yaml", "run_pages: false\n")],
        });
        plant(
            &home,
            "work/tasks.yaml",
            "tasks:\n- id: t001\n  title: Sample\n  estimate_h: 2\n  due: 2026-11-24\n",
        );
        plant(
            &home,
            "day/plan-2026-11-20.json",
            r#"{"schedule": "later"}"#,
        );
        assert_same(&home, &["day", command], true, "after hours");
    }
}

/// The log and the end build a plan over one that no command can use, and a
/// snoozed item is no question (#1995).
#[test]
fn the_day_log_and_end_rebuild_an_unusable_plan() {
    strict(NOW);
    let plan = "day/plan-2026-11-20.json";
    for (rel, text) in [
        (plan, "{"),
        (plan, "7"),
        (plan, "[1]"),
        (plan, r#""later""#),
        (plan, r#"{"schedule": "later"}"#),
        (plan, r#"{"schedule": ["later"]}"#),
        (plan, r#"{"schedule": [{}]}"#),
        // Python accepts these two.
        (plan, r#"{"schedule": ""}"#),
        (plan, r#"{"schedule": [{"task": 7}]}"#),
        (
            "day/inbox.json",
            r#"{"items": [{"id": "q1", "status": "snoozed", "type": "question", "text": "sample"}]}"#,
        ),
    ] {
        for command in ["log", "end"] {
            let home = prepare_setup(&Setup {
                id: "unusable-plan",
                cli: &[],
                files: &[(".plaintext", ""), ("settings.yaml", "run_pages: false\n")],
            });
            plant(&home, rel, text);
            assert_same(&home, &["day", command], true, text);
        }
    }
}

/// The focus page lists no questions, so an inbox that the log cannot list
/// does not stop it.
#[test]
fn work_focus_serves_an_unread_inbox() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "focus-unread-inbox",
        cli: &[],
        files: &[(".plaintext", ""), ("settings.yaml", "run_pages: false\n")],
    });
    plant(
        &home,
        "day/inbox.json",
        r#"{"items": [{"id": "q1", "status": "open", "type": "question"}]}"#,
    );
    assert_same(&home, &["work", "focus"], true, "unread inbox");
}

/// A day command reads these hand-written shapes as Python does.
#[test]
fn the_day_commands_serve_hand_written_shapes() {
    strict(NOW);
    let inbox = "day/inbox.json";
    let row = |rest: &str| format!(r#"{{"items": [{{"id": "q1", {rest}}}]}}"#);
    let goal = |row: &str| format!("queue:\n- {row}\n");
    let mut cases = vec![
        (
            inbox,
            row(r#""status": 1, "type": "question", "text": "x""#),
            "log",
        ),
        (
            inbox,
            row(r#""status": "open", "type": "question", "text": 7"#),
            "log",
        ),
        (inbox, row(r#""status": "open", "type": "proposal""#), "log"),
        (
            inbox,
            row(r#""status": "open", "type": "note", "text": "x""#),
            "end",
        ),
        ("day/work-2026-11-20.json", "[]".to_owned(), "end"),
    ];
    for row in [
        "{}",
        "{id: g1, kind: custom, title: Learn, minutes_per_day: '30'}",
        "{id: g1, kind: custom, title: Learn, minutes_per_day: 30.5}",
        "{id: g1, kind: custom, title: Learn, minutes_per_day: 0}",
        "{id: 1, kind: custom, title: 7, company: 7}",
        "{kind: custom}",
    ] {
        cases.push(("goals.yaml", goal(row), "next"));
        cases.push(("goals.yaml", goal(row), "plan"));
    }
    for (rel, text, command) in cases {
        let home = prepare_setup(&Setup {
            id: "hand-written-shapes",
            cli: &[],
            files: &[(".plaintext", ""), ("settings.yaml", "run_pages: false\n")],
        });
        plant(&home, rel, &text);
        assert_same(&home, &["day", command], true, &text);
    }
}

/// The goal day prints the title, and the block sizes multiply the minutes.
/// What native cannot do as Python does stays with Python, before any write.
#[test]
fn a_goal_day_serves_a_plain_title_and_hands_over_the_rest() {
    strict(NOW);
    let prepared = |fields: &str| {
        let home = prepare_setup(&Setup {
            id: "goal-day",
            cli: &[],
            files: &[(".plaintext", ""), ("settings.yaml", "run_pages: false\n")],
        });
        // A `.nan` that nothing reads does not stop the day.
        let row =
            format!("queue:\n- {{id: g1, kind: custom, {fields}}}\nhistory:\n- {{score: .nan}}\n");
        plant(&home, "goals.yaml", &row);
        home
    };
    for fields in [
        "title: Learn, date: '2026-11-20'",
        "title: 7, date: '2026-11-20'",
    ] {
        for command in ["next", "plan", "log", "end"] {
            assert_same(&prepared(fields), &["day", command], true, fields);
        }
    }
    for fields in [
        "title: true, date: '2026-11-20'",
        "title: null, date: '2026-11-22'",
        "title: Learn, minutes_per_day: 1.0e+19",
        "title: Learn, minutes_per_day: '2000000'",
        "title: Learn, minutes_per_day: '1_000'",
    ] {
        for command in ["next", "plan", "log", "end"] {
            let got = observe(&prepared(fields), &["day", command], &Side::Native);
            assert_eq!(got.code, Some(64), "{fields}: {command}");
        }
    }
    // Python ends and logs a goal day with no title.
    for command in ["log", "end"] {
        let home = prepared("date: '2026-11-20'");
        let got = observe(&home, &["day", command], &Side::Native);
        assert_eq!(got.code, Some(64), "{command}");
    }
}

/// Python stops on these files, so native refuses, names the file and saves
/// nothing.
#[test]
fn the_day_commands_refuse_a_file_that_stops_python() {
    strict(NOW);
    let all: &[&str] = &["next", "plan", "log", "end"];
    let built: &[&str] = &["log", "end"];
    let end: &[&str] = &["end"];
    let work = "day/work-2026-11-20.json";
    let inbox = "day/inbox.json";
    let loops = "day/loops.json";
    let goal = |fields: &str| format!("queue:\n- {{id: g1, {fields}}}\n");
    let item = |rest: &str| format!(r#"{{"items": [{{"id": "q1", "status": "open"{rest}}}]}}"#);
    let mut cases = vec![
        (
            "work/tasks.yaml",
            "tasks:\n- title: Sample\n".to_owned(),
            all,
        ),
        (inbox, item(""), built),
        (inbox, item(r#", "type": "question""#), built),
        (work, "{".to_owned(), end),
        (work, String::new(), end),
        (work, r#"{"end": 1}"#.to_owned(), end),
        (loops, "{".to_owned(), end),
        (loops, "[]".to_owned(), end),
        (loops, r#"{"loops": 1}"#.to_owned(), end),
    ];
    for fields in [
        "title: Learn",
        "kind: custom, title: Learn, minutes_per_day: lots",
        "kind: custom, title: Learn, minutes_per_day: .nan",
        "kind: custom, title: Learn, date: soon",
        "kind: custom, title: Learn, date: 2027",
    ] {
        cases.push(("goals.yaml", goal(fields), all));
    }
    // Only a new plan reads the title of a goal on its day.
    let planned: &[&str] = &["next", "plan"];
    cases.push(("goals.yaml", goal("kind: custom, date: '2026-11-20'"), planned));
    let data = |home: &Home| {
        let mut rows = Vec::new();
        walk(&home.data, &home.data, &mut rows);
        rows.retain(|row| !row.starts_with("logs") && !row.contains(".lock "));
        rows
    };
    for (rel, text, commands) in cases {
        for command in commands {
            let case = format!("{rel}: {text}: {command}");
            let home = prepare_setup(&Setup {
                id: "stops-python",
                cli: &[],
                files: &[(".plaintext", ""), ("settings.yaml", "run_pages: false\n")],
            });
            plant(&home, rel, &text);
            restore(&home);
            let before = data(&home);
            let got = observe_current(&home, &["day", command], &Side::Native);
            let code = if *command == "log" { 1 } else { 2 };
            assert_eq!(got.code, Some(code), "{case}");
            assert!(
                got.stdout.contains(&format!("cannot read {rel};")),
                "{case}"
            );
            assert_eq!(data(&home), before, "{case}");
            let python = observe(&home, &["day", command], &Side::Python);
            assert_ne!(python.code, Some(0), "{case}");
        }
    }
}

/// An inbox that the log cannot list is refused before a calendar is fetched.
#[test]
fn the_day_log_refuses_an_unread_inbox_before_any_request() {
    use std::io::{BufRead as _, BufReader, Write as _};

    strict(NOW);
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    // A calendar `url` is a secret reference, not an address.
    let url = format!("http://{}/sample.ics", listener.local_addr().unwrap());
    let (sent, requests) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            while reader.read_line(&mut line).is_ok_and(|bytes| bytes > 2) {
                line.clear();
            }
            sent.send(()).unwrap();
            let body = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nEND:VCALENDAR\r\n";
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len(),
            );
        }
    });
    let calendar = "calendars:\n- {kind: ics, url: 'env:SYNTHETIC_ICS'}\n";
    // Python stops on an open question with no text.
    for (words, served) in [(r#", "text": "sample""#, true), ("", false)] {
        let mut home = prepare_setup(&Setup {
            id: "unread-inbox",
            cli: &[],
            files: &[(".plaintext", ""), ("settings.yaml", "run_pages: false\n")],
        });
        common::with_env(&mut home, "SYNTHETIC_ICS", &url);
        plant(&home, "day/calendars.yaml", calendar);
        let item = format!(
            "{{\"items\": [{{\"id\": \"q1\", \"status\": \"open\", \"type\": \"question\"{words}}}]}}"
        );
        plant(&home, "day/inbox.json", &item);
        let got = observe(&home, &["day", "log"], &Side::Native);
        assert_eq!(got.code != Some(1), served, "{served}");
        assert_eq!(requests.try_recv().is_ok(), served, "{served}");
    }
}

/// The team can name the level too, with no personal setting.
#[test]
fn the_day_log_reads_the_level_that_the_team_names() {
    strict(NOW);
    for level in ["staff", "nope"] {
        let teams = format!("sample-team:\n  target_level: {level}\n");
        let home = prepare_setup(&Setup {
            id: "team-level",
            cli: &[],
            files: &[
                (".plaintext", ""),
                (
                    "settings.yaml",
                    "run_pages: false\nselected_team: sample-team\n",
                ),
                (
                    "plugins.lock.json",
                    r#"{"plugins":{"sample":{"name":"sample","version":"1","origin":"plugin:sample"}}}"#,
                ),
                (
                    "plugins/sample/careerbrew-plugin.yaml",
                    "name: sample\nversion: '1'\nteam_settings: teams.yaml\n",
                ),
                ("plugins/sample/teams.yaml", "sample-team: {}\n"),
            ],
        });
        plant(&home, "plugins/sample/teams.yaml", &teams);
        assert_same(&home, &["day", "log"], true, "team level");
    }
}

/// Python stops partway through a first end on a lock it cannot open, so the
/// end refuses before any write and names the file. The log takes no lock.
#[test]
fn the_day_end_refuses_a_lock_it_cannot_open() {
    use std::os::unix::fs::{symlink, PermissionsExt};
    strict("2026-12-03T10:00:00");
    let work = "day/.work-2026-12-03.json.lock";
    let loops = "day/.loops.json.lock";
    let data = |home: &Home| {
        let mut rows = Vec::new();
        walk(&home.data, &home.data, &mut rows);
        rows.retain(|row| !row.starts_with("logs"));
        rows
    };
    for (rel, shape) in [
        (work, "folder"),
        ("day/.handoff-2026-12-03.json.lock", "folder"),
        ("work/.sessions.json.lock", "folder"),
        (loops, "folder"),
        (work, "read-only"),
        (loops, "write-only"),
        (work, "link to nowhere"),
    ] {
        let case = format!("{rel}: {shape}");
        let home = prepare_setup(&Setup {
            id: "closed-lock",
            cli: &[&["init"]],
            files: &[],
        });
        used::fill(&home);
        let lock = home.data.join(rel);
        let _ = std::fs::remove_file(&lock);
        match shape {
            "folder" => std::fs::create_dir_all(&lock).unwrap(),
            "link to nowhere" => symlink(".lock-target", &lock).unwrap(),
            _ => std::fs::write(&lock, "").unwrap(),
        }
        let allow = |mode| {
            std::fs::set_permissions(&lock, std::fs::Permissions::from_mode(mode)).unwrap();
        };
        if shape == "read-only" {
            allow(0o444);
        }
        keep(&home);
        restore(&home);
        // The fixture copy cannot read such a file, so it changes after it.
        if shape == "write-only" {
            allow(0o200);
        }
        let before = data(&home);
        let got = observe_current(&home, &["day", "end"], &Side::Native);
        assert_eq!(data(&home), before, "{case}");
        // An open creates the target of a link, so Python ends such a day.
        if shape == "link to nowhere" {
            assert_eq!(got.code, Some(64), "{case}");
            continue;
        }
        assert_eq!(got.code, Some(2), "{case}");
        assert!(got.stdout.contains(&format!("cannot open {rel}")), "{case}");
        if shape != "write-only" {
            assert!(assert_same(&home, &["day", "log"], true, &case), "{case}");
        }
    }
}

/// A folder in the place of today's plan stops Python, so the plan commands
/// leave it to Python (#1995).
#[test]
fn the_plan_commands_refuse_a_folder_in_place_of_a_record() {
    // `day plan` hands over a pin with an offset.
    strict("2026-12-03T10:00:00");
    let home = prepare_setup(&Setup {
        id: "folder-plan",
        cli: &[&["init"]],
        files: &[],
    });
    used::fill(&home);
    let plan = home.data.join("day/plan-2026-12-03.json");
    std::fs::remove_file(&plan).unwrap();
    std::fs::create_dir(&plan).unwrap();
    keep(&home);
    // The used home has a meeting that day, so Python may not read the plan.
    assert!(!assert_same(&home, &["day", "next"], false, "folder plan"));
}

/// Shapes the app never writes: a command names the file Python stops on, and
/// serves or hands over the ones Python reads (#1995).
#[test]
fn the_plan_commands_refuse_shapes_the_app_never_writes() {
    // `day plan` hands over a pin with an offset.
    strict("2026-12-03T10:00:00");
    // None: Python reads it, and so does native. Else the exit code of the stop.
    for (rel, text, command, stop) in [
        ("goals.yaml", "long_term: x\n", "next", Some(2)),
        (
            "work/tasks.yaml",
            "tasks: [{id: t001, title: a, links: [null]}]\n",
            "plan",
            Some(2),
        ),
        (
            "work/projects.yaml",
            "projects: {a: {sources: null}}\n",
            "next",
            Some(2),
        ),
        (
            "work/evidence.jsonl",
            "{\"at\": 5, \"title\": \"a\"}\n",
            "next",
            None,
        ),
        (
            "day/inbox.json",
            "{\"items\": [{\"data\": \"x\"}]}",
            "log",
            Some(1),
        ),
        (
            "day/handoff-2026-12-03.json",
            "{\"items\": null}",
            "end",
            Some(2),
        ),
    ] {
        let home = prepare_setup(&Setup {
            id: "plan-shapes",
            cli: &[],
            files: Box::leak(Box::new([(".plaintext", ""), (rel, text)])),
        });
        let args = ["day", command];
        match stop {
            Some(code) => assert_stopped_on_a_file(&home, &args, code, rel, rel),
            None => assert!(assert_same(&home, &args, true, "plan shapes"), "{rel}"),
        }
    }
    let home = prepare_setup(&Setup {
        id: "plan-shapes",
        cli: &[],
        files: &[(".plaintext", ""), ("work/sessions.json", "{}")],
    });
    assert_same(&home, &["day", "end"], true, "empty session file");
}

/// Python stops on job search settings it cannot read, so this goes to it.
#[test]
fn the_work_day_refuses_broken_job_search_settings() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "broken-search",
        cli: &[],
        files: &[(".plaintext", ""), ("jobs/search.json", "{")],
    });
    assert!(!assert_same(
        &home,
        &["day", "check"],
        false,
        "broken search"
    ));
}

/// Python stops on each of these files, so the work day leaves them to it.
fn refused_with(id: &'static str, rel: &'static str, shapes: &[&'static str]) {
    strict(NOW);
    for &text in shapes {
        let home = prepare_setup(&Setup {
            id,
            cli: &[],
            files: Box::leak(Box::new([(".plaintext", ""), (rel, text)])),
        });
        assert!(!assert_same(&home, &["day", "check"], false, id), "{text}");
    }
}

#[test]
fn the_work_day_refuses_a_goal_python_cannot_compare() {
    refused_with(
        "broken-goals",
        "goals.yaml",
        &[
            "queue: [{id: a, kind: interview, title: t, date: 2026-12-10}]\n",
            "queue: [{id: a, kind: interview, title: t, date: 5}]\n",
            "queue: [1, 2]\n",
            "upcoming: x\n",
        ],
    );
}

#[test]
fn the_work_day_refuses_a_broken_session_store() {
    refused_with(
        "broken-sessions",
        "work/sessions.json",
        &["{", "[1]", "{\"sessions\": [{\"id\": \"x\"}]}"],
    );
}

#[test]
fn the_work_day_refuses_a_broken_loop_store() {
    refused_with(
        "broken-loops",
        "day/loops.json",
        &["{", "[1]", "{\"loops\": [1]}"],
    );
}

#[test]
fn the_work_day_refuses_a_broken_machine_file() {
    refused_with("broken-machine", "machine.yaml", &["{", "[1]", "role: ["]);
}

/// An agent event row that is not a mapping stops Python.
#[test]
fn the_work_day_refuses_a_broken_agent_log() {
    refused_with("used-agents", "work/agents/events.jsonl", &["{", "[1]\n"]);
}

/// Yesterday's PM update promise, with one field changed or left out.
fn pm_promise(from: &str, to: &str) -> String {
    let good = "projects:\n  p:\n    kind: promise\n    title: Ship it\n    promise: {source: pm-update, pm_day: '2026-11-19', event: 'pm-update:2026-11-19:p', due: '2026-11-20', weight: 100, to: '', made_at: '2026-11-19T00:00:00', steps: {}}\n";
    assert!(good.contains(from), "{from}");
    good.replacen(from, to, 1)
}

#[test]
fn the_work_day_refuses_a_damaged_pm_update_promise() {
    strict(NOW);
    for (label, from, to) in [
        ("no title", "    title: Ship it\n", ""),
        ("no due", "due: '2026-11-20', ", ""),
        ("due number", "due: '2026-11-20'", "due: 5"),
        ("no weight", "weight: 100, ", ""),
        ("weight text", "weight: 100", "weight: heavy"),
        ("pm_day date", "pm_day: '2026-11-19'", "pm_day: 2026-11-19"),
        (
            "digest list",
            "steps: {}",
            "steps: {}, identity_digest: [1]",
        ),
        (
            "observation text",
            "steps: {}",
            "steps: {}, identity_digest: d, pm_observation: x",
        ),
        (
            "decision text",
            "steps: {}",
            "steps: {}, identity_digest: d, pm_decision: x",
        ),
        ("parent list", "steps: {}", "steps: {}, parent: [1]"),
        ("parent map", "steps: {}", "steps: {}, parent: {a: 1}"),
    ] {
        let text: &'static str = Box::leak(pm_promise(from, to).into_boxed_str());
        let home = prepare_setup(&Setup {
            id: "used-pm-promise",
            cli: &[],
            files: Box::leak(Box::new([(".plaintext", ""), ("work/projects.yaml", text)])),
        });
        for args in [&["day", "check"][..], &["day", "render"]] {
            common::assert_refused_unwritten(&home, args, label);
        }
    }
}

/// The control: the same record with no damage is served.
#[test]
fn the_work_day_serves_a_good_pm_update_promise() {
    strict(NOW);
    let text: &'static str = Box::leak(pm_promise("steps: {}", "steps: {}").into_boxed_str());
    let home = prepare_setup(&Setup {
        id: "used-pm-promise-good",
        cli: &[],
        files: Box::leak(Box::new([(".plaintext", ""), ("work/projects.yaml", text)])),
    });
    assert_same(&home, &["day", "check"], true, "used-pm-promise-good");
}

#[test]
fn the_work_day_refuses_a_damaged_day_file() {
    refused_with("used-day-file", "day/work-2026-11-19.json", &["{"]);
}

/// Python reads a day file that is no map as an empty record.
#[test]
fn the_work_day_reads_a_day_file_that_is_not_a_map_as_empty() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "list-day-file",
        cli: &[],
        files: &[(".plaintext", ""), ("day/work-2026-11-19.json", "[1]")],
    });
    assert_same(&home, &["day", "check"], true, "list day file");
}

/// A folder where the job search settings belong. It holds nothing, so the
/// file list alone cannot see it.
#[test]
fn the_work_day_refuses_a_folder_in_place_of_a_file() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "used-folder",
        cli: &[],
        files: &[(".plaintext", ""), ("jobs/strategy.json", "{}")],
    });
    let live = home.home.parent().unwrap();
    for root in [live.to_path_buf(), live.with_file_name("snap")] {
        std::fs::create_dir_all(root.join("data/jobs/search.json")).unwrap();
    }
    assert!(!assert_same(&home, &["day", "check"], false, "used-folder"));
}
