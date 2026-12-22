//! Answers for bad input, missing records and a pinned time without a zone
//! (#1278). Each command has its refusal case and a valid case, in sealed
//! and plaintext homes, with and without terms to redact.
mod common;
#[path = "common/oracle.rs"]
mod oracle;

use common::{strict, Home, Setup};

const NOW: &str = "2026-11-20T09:00:00";
const TERMS: (&str, &str) = (
    "sensitive-terms.txt",
    "unknown\ncard\nsession\nalpha\nbackup\nmachine\n",
);

/// Runs `check` in the four homes of one setup.
fn homes(
    cli: &'static [&'static [&'static str]],
    files: &[(&'static str, &'static str)],
    check: impl Fn(&Home),
) {
    for (sealed, terms) in [(true, false), (true, true), (false, false), (false, true)] {
        let mut all = files.to_vec();
        if !sealed {
            all.push((".plaintext", ""));
        }
        if terms {
            all.push(TERMS);
        }
        let home = oracle::prepare_setup(&Setup {
            id: "native-answers",
            cli,
            files: Box::leak(all.into_boxed_slice()),
        });
        check(&home);
    }
}

fn served(home: &Home, args: &[&str]) {
    oracle::assert_same(home, args, true, "native answer");
}

const CONCEPTS: &str = "concepts:\n  - {id: queue, section: core, title: The queue, cites: [file:readme], questions: [{bloom: understand, prompt: \"Why a queue?\", answer: Decoupling.}]}\n";

#[test]
fn learn_reads_a_time_without_a_zone() {
    strict(NOW);
    let files = [
        ("learn/alpha/manifest.json", "{\"sources\": []}\n"),
        ("learn/alpha/concepts.yaml", CONCEPTS),
    ];
    homes(&[&["init"]], &files, |home| {
        served(home, &["learn", "status", "alpha"]);
        served(home, &["learn", "next", "alpha"]);
        served(home, &["learn", "status", "nobody"]);
        served(home, &["learn", "next", "nobody"]);
    });
}

/// One project with one open session, as files: replay runs without Python.
const SESSION: &[(&str, &str)] = &[
    (
        "work/projects.yaml",
        "projects:\n  alpha:\n    incarnation_id: '00000000000000000000000000000000'\n    created_at: '2026-11-19T10:00:00+00:00'\n    memory: ''\n    stale_after_days: 14\n    sources: []\n    tasks: []\n",
    ),
    (
        "work/sessions.json",
        "{\"claims\": [], \"sessions\": [{\"day\": \"2026-11-20\", \"ended\": \"\", \"id\": \"sess-1\", \"project\": \"alpha\", \"started\": \"2026-11-20T08:00:00+00:00\"}]}",
    ),
];

#[test]
fn session_writes_read_a_time_without_a_zone() {
    strict(NOW);
    homes(&[], SESSION, |home| {
        served(
            home,
            &[
                "work",
                "session",
                "ask",
                "sess-1",
                "Ship it now?",
                "--recheck",
                "https://example.com/x",
            ],
        );
        served(
            home,
            &["work", "session", "handoff", "sess-1", "Next is review."],
        );
    });
}

#[test]
fn an_unknown_session_and_a_valid_one() {
    strict(NOW);
    homes(&[], SESSION, |home| {
        served(home, &["work", "session", "pr-state", "nope", "ready"]);
        served(home, &["work", "session", "handoff", "nope", "Next."]);
        served(home, &["work", "session", "pr-state", "sess-1", "ready"]);
        served(
            home,
            &["work", "claim", "take", "browser:sso", "--session", "nope"],
        );
        served(
            home,
            &[
                "work",
                "claim",
                "take",
                "browser:sso",
                "--session",
                "sess-1",
            ],
        );
    });
}

#[test]
fn an_unknown_card_and_a_public_one() {
    strict(NOW);
    homes(&[], &[], |home| {
        served(home, &["cards", "grade", "nope", "good"]);
        served(home, &["cards", "unsuspend", "nope"]);
        // The scheduler spreads due dates at random: compare the written state
        // only where it is sealed (size only).
        if !home.data.join(".plaintext").exists() {
            served(home, &["cards", "grade", "kb-b34d21ae5816", "good"]);
        }
        served(home, &["cards", "unsuspend", "kb-b34d21ae5816"]);
    });
}

#[test]
fn an_unknown_library_page_and_a_saved_one() {
    strict(NOW);
    let files = [
        (
            "library/notion/index.json",
            "[{\"id\": \"a1b2c3d4e5f6\", \"section\": \"guides\", \"title\": \"Graph notes\", \"file\": \"graph.md\"}]",
        ),
        ("library/notion/graph.md", "BFS uses a queue.\n"),
    ];
    homes(&[], &files, |home| {
        served(home, &["library", "show", "zz"]);
        served(home, &["library", "show", "a1b2c3d4e5f6"]);
    });
}

/// A new backup has a wall-clock name, so only the answer with none is
/// recorded here.
#[test]
fn verify_without_a_backup() {
    strict(NOW);
    homes(&[], &[], |home| served(home, &["backup", "verify"]));
}

const PAIR_KEY: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
/// `{"ladder": "generic-swe", "target_level": "senior"}` from personal.
const BUNDLE: &str = "gAAAAABrCk8VrawBtXrKv-XKzm3zpEi_Xj1BviNvXm_pum1ysLSlcpkScYs1zgYKO2Efwxa8iD1nIrChIY4sJtFOHtNdAf6sCfbHWqfhem5xsrhevOH5ouA5lFMxCREiB3Qx40nYPiryZOQFOr-AFlQr_HM-7LwdaYemQwD_WZDrvVuEI95Ibse-InDPNcB9NzLSvO01J6zN_tX3xvF7uLGwnblwmpwXbSbcpeW_Vt94NNS08DW_QoJjMNReSnEELnJhycIZnpOE";

#[test]
fn import_without_and_with_a_pairing_key() {
    strict(NOW);
    let files = [("in.cbsync", BUNDLE)];
    let import = |home: &Home| {
        let file = home.data.join("in.cbsync").display().to_string();
        served(home, &["sync", "import", &file]);
    };
    homes(&[], &files, import);
    // The valid import stays with Python while there are terms or a sealed
    // store: `step_rust06` covers the served form.
    let home = oracle::prepare_setup(&Setup {
        id: "native-answers-paired",
        cli: &[
            &["pair", "join", PAIR_KEY],
            &["machine", "set", "corporate"],
        ],
        files: &[("in.cbsync", BUNDLE)],
    });
    import(&home);
}

const NOTIFICATIONS: &str = r#"{"items": [
 {"id": "n-0004", "key": "chat:dm-1", "kind": "dm", "sub": "", "source": "chat", "headline": "a direct message asks you", "why": "it was sent to you directly", "next": "reply in chat", "priority": 4, "priority_why": "", "item": "", "refs": ["f-1"], "count": 1, "at": "2026-11-20T08:00:00+00:00", "status": "new", "popup": null, "created_at": "2026-11-20T08:00:00+00:00", "updated_at": "2026-11-20T08:00:00+00:00", "acted_at": "", "snooze_until": "", "resolved": ""}
], "popups": []}
"#;

#[test]
fn an_unknown_notification_and_a_stored_one() {
    strict(NOW);
    homes(&[], &[("day/notifications.json", NOTIFICATIONS)], |home| {
        served(home, &["notify", "act", "n-9999", "read"]);
        served(home, &["notify", "act", "n-9999", "accept"]);
        served(home, &["notify", "act", "n-0004", "read"]);
    });
}
