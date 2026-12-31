//! Answers for bad input, missing records and a pinned time without a zone
//! (#1278). Each command has its refusal case and a valid case, in sealed
//! and plaintext homes, with and without terms to redact.
mod common;
#[path = "common/oracle.rs"]
mod oracle;

use careerbrew_vault::{store::Store, synthetic::key_for_data};
use common::{strict, Home, Observed, Setup, Side};
use serde_json::{json, Value};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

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

/// A wrong id beside the one live session of `SESSION`.
fn unknown(home: &Home, args: &[&str]) {
    oracle::same_naming_live(home, args, "native answer", "sess-1");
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
        unknown(home, &["work", "session", "pr-state", "nope", "ready"]);
        unknown(home, &["work", "session", "handoff", "nope", "Next."]);
        served(home, &["work", "session", "pr-state", "sess-1", "ready"]);
        unknown(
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

const ASK: &[&str] = &[
    "work",
    "session",
    "ask",
    "sess-1",
    "Ship it now?",
    "--recheck",
    "https://example.com/x",
];

/// A home of `files`, sealed unless `files` marks it as plaintext.
fn home_of(files: &[(&'static str, &'static str)]) -> Home {
    oracle::prepare_setup(&Setup {
        id: "native-answers-one",
        cli: &[],
        files: Box::leak(files.to_vec().into_boxed_slice()),
    })
}

/// One run in the home as it stands, with extra environment variables.
fn run_with(home: &Home, args: &[&str], side: &Side, env: &[(&str, &str)]) -> Observed {
    common::observe_configured(home, args, side, |cmd| {
        cmd.envs(env.iter().copied());
    })
}

/// The day records and the session store, opened with the home's key.
fn opened(home: &Home) -> Value {
    let keys = |create| key_for_data(&home.data, Path::new(&home.key), create);
    let store = Store::new(&home.data, true, &keys);
    let mut names: Vec<_> = std::fs::read_dir(home.data.join("day"))
        .map(|dir| dir.map(|e| e.unwrap().file_name()).collect())
        .unwrap_or_default();
    names.sort();
    let days = names
        .into_iter()
        .map(|name| format!("day/{}", name.to_str().unwrap()))
        .filter(|name| name.ends_with(".json"));
    let mut out = serde_json::Map::new();
    for name in days.chain(["work/sessions.json".to_owned()]) {
        let Some(text) = store
            .read_text(&home.data.join(&name), None, false)
            .unwrap()
        else {
            continue;
        };
        // Intentional difference (#1): the saved work day says its schema
        // version and when it was written.
        let text = if name.starts_with("day/work-2") {
            common::before_schema(&text)
        } else {
            text
        };
        out.insert(name, serde_json::from_str(&text).unwrap());
    }
    Value::Object(out)
}

/// The answer and the opened records of one question, against Python's.
fn same_records(home: &Home, key: &str, env: &[(&str, &str)]) {
    let shown = |side: &Side| {
        common::restore(home);
        let got = run_with(home, ASK, side, env);
        json!({"code": got.code, "stdout": common::before_question_hours(&got.stdout), "records": opened(home)})
    };
    common::restore(home);
    let start = json!([oracle::start(home, ASK), env]);
    let want = oracle::answer(key, start, || shown(&Side::Python));
    assert_eq!(shown(&Side::Native), want, "{key}");
}

#[test]
fn a_sealed_question_holds_what_python_writes() {
    strict(NOW);
    let home = home_of(SESSION);
    same_records(&home, "sealed-ask", &[]);
    let day = std::fs::read(home.data.join("day/work-2026-11-20.json")).unwrap();
    assert!(
        day.starts_with(b"CBV1\n"),
        "the day record must stay sealed"
    );
}

#[test]
fn a_sealed_home_without_its_key_is_left_to_python() {
    strict(NOW);
    let home = home_of(SESSION);
    let today = home.data.join("day/work-2026-11-20.json");
    let mut again = ASK.to_vec();
    again[4] = "Merge it now?";
    // Sealed data in today's record, then only in a file the command never reads.
    for moved in [false, true] {
        common::restore(&home);
        assert_eq!(run_with(&home, ASK, &Side::Native, &[]).code, Some(0));
        let sealed = if moved {
            let path = home.data.join("work/elsewhere.json");
            std::fs::rename(&today, &path).unwrap();
            path
        } else {
            today.clone()
        };
        let before = std::fs::read(&sealed).unwrap();
        std::fs::remove_file(&home.key).unwrap();
        let got = run_with(&home, &again, &Side::Native, &[]);
        assert_eq!(got.code, Some(64), "moved={moved}: {}", got.stdout);
        assert!(!Path::new(&home.key).exists(), "moved={moved}: a new key");
        assert_eq!(today.exists(), !moved, "moved={moved}: a new record");
        assert_eq!(std::fs::read(sealed).unwrap(), before, "moved={moved}");
    }
}

#[test]
fn a_naive_time_follows_the_zone() {
    strict(NOW);
    let plain: Vec<_> = SESSION
        .iter()
        .copied()
        .chain([(".plaintext", "")])
        .collect();
    let home = home_of(&plain);
    same_records(&home, "toronto-ask", &[("TZ", "America/Toronto")]);
    // The clocks of Toronto change on this day. Python decided it before
    // #3059; now the time takes the offset after the change.
    let sessions = SESSION[1].1.replace("2026-11-20", "2026-11-01");
    let early = home_of(&[SESSION[0], ("work/sessions.json", sessions.leak()), PLAIN]);
    let change = [
        ("TZ", "America/Toronto"),
        ("CAREERBREW_NOW", "2026-11-01T10:00:00"),
    ];
    let got = run_with(&early, ASK, &Side::Native, &change);
    assert_eq!(got.code, Some(0), "{}", got.stdout);
    let asked = &opened(&early)["day/work-2026-11-01.json"]["questions"][0];
    assert_eq!(asked["text"], "Ship it now?");
    assert_eq!(asked["createdAt"], "2026-11-01T10:00:00-05:00");
    // The `timezone` setting differs from the machine's zone.
    let set: Vec<_> = plain
        .iter()
        .copied()
        .chain([("settings.yaml", "timezone: Asia/Tokyo\n")])
        .collect();
    same_records(&home_of(&set), "tokyo-setting-ask", &[]);
}

#[test]
fn an_unreadable_time_is_left_to_python() {
    strict(NOW);
    let home = home_of(&[("day/notifications.json", NOTIFICATIONS)]);
    let garbage = [("CAREERBREW_NOW", "garbage")];
    for args in [
        &["learn", "next", "nobody"][..],
        &["learn", "status", "nobody"][..],
        &["notify", "act", "n-9999", "read"][..],
    ] {
        common::restore(&home);
        let got = run_with(&home, args, &Side::Native, &garbage);
        assert_eq!(got.code, Some(64), "{args:?}: {}", got.stdout);
        assert!(!home.data.join("learn/nobody").exists(), "{args:?}");
        assert!(
            !home.data.join("day/notifications.lock").exists(),
            "{args:?}"
        );
    }
}

#[test]
fn input_that_is_not_json() {
    strict(NOW);
    homes(&[], &[("bad.txt", "synthetic\n")], |home| {
        let bad = home.data.join("bad.txt").display().to_string();
        let none = home.data.join("none.json").display().to_string();
        served(home, &["draft", "fit", "--thread", &bad]);
        served(home, &["draft", "fit", "--thread", &none]);
        served(
            home,
            &["draft", "route", "--ask", &bad, "--directory", &bad],
        );
        served(
            home,
            &[
                "draft",
                "judge",
                "--draft",
                &bad,
                "--channel",
                "c",
                "--directory",
                &bad,
            ],
        );
        served(home, &["learn", "tour", "add", "alpha", "intro", &bad]);
    });
}

#[test]
fn files_that_hold_no_proofs_or_lessons() {
    strict(NOW);
    homes(&[], &[("bad.txt", "synthetic\n")], |home| {
        let bad = home.data.join("bad.txt").display().to_string();
        let none = home.data.join("none.json").display().to_string();
        served(home, &["work", "proofs", "save", "--file", &bad]);
        served(home, &["work", "proofs", "save", "--file", &none]);
        served(home, &["work", "proofs", "import", &bad]);
        served(home, &["work", "proofs", "import", &none]);
        // A tracked file of the checkout: outside the data folder on both sides.
        served(home, &["peer", "import", "--file", ".python-version"]);
    });
}

#[test]
fn a_note_of_an_unknown_project_and_an_unpaired_export() {
    strict(NOW);
    homes(&[], &[], |home| {
        served(home, &["learn", "note", "nobody", "01/a.md"]);
        served(home, &["sync", "export", "out.cbsync"]);
    });
}

const HANDOFF: &[&str] = &["work", "session", "handoff", "sess-1", "Next is review."];
const CHECK: &[&str] = &["day", "question", "check-text", "Ship it now?"];
const STAMP: &[&str] = &[
    "day",
    "question",
    "stamp",
    "q-562b333d",
    "--evidence",
    "https://example.com/seen",
];
/// The clocks of New York go back on this day.
const CHANGE: (&str, &str) = ("CAREERBREW_NOW", "2026-11-01T01:30:00");
const ZONES: &[(&str, &[(&str, &str)])] = &[
    ("utc", &[("TZ", "UTC")]),
    ("new-york", &[("TZ", "America/New_York")]),
    ("tokyo", &[("TZ", "Asia/Tokyo")]),
    ("change", &[("TZ", "America/New_York"), CHANGE]),
];
const ASKED: (&str, &str) = (
    "day/work-2026-11-20.json",
    "{\"day\": \"2026-11-20\", \"handled\": {}, \"questions\": [{\"closed\": \"\", \"closedAt\": \"\", \"createdAt\": \"2026-11-20T08:00:00+00:00\", \"id\": \"q-562b333d\", \"options\": [], \"pick\": \"\", \"recheck\": \"https://example.com/x\", \"source\": \"agent\", \"step\": \"session:sess-1\", \"text\": \"Ship it now?\"}], \"rows\": []}\n",
);

/// Each command in turn, in one home, against Python's answers and records.
fn same_run(home: &Home, key: &str, commands: &[&[&str]], env: &[(&str, &str)]) {
    let shown = |side: &Side| {
        common::restore(home);
        let answers: Vec<_> = commands
            .iter()
            .map(|args| {
                let got = run_with(home, args, side, env);
                json!({"code": got.code, "stdout": got.stdout})
            })
            .collect();
        json!({"answers": answers, "records": opened(home)})
    };
    let starts: Vec<_> = commands
        .iter()
        .map(|args| oracle::start(home, args))
        .collect();
    let want = oracle::answer(key, json!([starts, env]), || shown(&Side::Python));
    assert_eq!(shown(&Side::Native), want, "{key}");
}

#[test]
fn a_handoff_keeps_the_local_offset() {
    strict(NOW);
    let plain: Vec<_> = SESSION
        .iter()
        .copied()
        .chain([(".plaintext", "")])
        .collect();
    let home = home_of(&plain);
    for (zone, env) in ZONES {
        same_run(&home, &format!("handoff-{zone}"), &[HANDOFF], env);
    }
}

#[test]
fn a_live_check_keeps_the_local_offset() {
    strict(NOW);
    // The check reads a day-plan home: no project file beside the day file.
    let home = home_of(&[(".plaintext", ""), ASKED]);
    let early = home_of(&[(".plaintext", ""), ("day/work-2026-11-01.json", ASKED.1)]);
    for (zone, env) in ZONES {
        // A question is carried from before the pinned day only.
        let at = if *zone == "change" { &early } else { &home };
        same_run(at, &format!("stamp-{zone}"), &[STAMP, CHECK], env);
    }
}

/// Every data file's bytes, to see that nothing was written.
fn bytes(home: &Home) -> Vec<Vec<u8>> {
    ["work/sessions.json", "day/work-2026-11-20.json"]
        .iter()
        .map(|name| std::fs::read(home.data.join(name)).unwrap_or_default())
        .collect()
}

const PLAIN: (&str, &str) = (".plaintext", "");

#[test]
fn a_time_python_cannot_hold_is_left_to_it() {
    strict(NOW);
    let files: Vec<_> = SESSION.iter().copied().chain([PLAIN, ASKED]).collect();
    let home = home_of(&files);
    let before = bytes(&home);
    for pin in [
        "2026-12-31T23:59:60Z",
        "0000-01-01T00:00:00Z",
        "9999-12-31T23:00:00-05:00",
        "2026-11-20T24:00:00",
        "2026-11-20T09:00:00+24:00",
    ] {
        for args in [HANDOFF, STAMP, &["sync", "export", "out.cbsync"]] {
            left_to_python(&home, args, |cmd| {
                cmd.env("CAREERBREW_NOW", pin);
            });
        }
    }
    assert_eq!(bytes(&home), before);
}

/// New York has no 02:30 on this day. Python answered there before #3059; now
/// the time takes the offset before the change, as Python's `fold=0` does.
#[test]
fn a_time_the_clock_skips_takes_the_offset_before_it() {
    strict(NOW);
    let gap = [
        ("TZ", "America/New_York"),
        ("CAREERBREW_NOW", "2027-03-14T02:30:00"),
    ];
    let files: Vec<_> = SESSION.iter().copied().chain([PLAIN]).collect();
    let home = home_of(&files);
    let got = run_with(&home, HANDOFF, &Side::Native, &gap);
    assert_eq!(got.code, Some(0), "{}", got.stdout);
    let saved = opened(&home);
    assert_eq!(
        saved["work/sessions.json"]["sessions"][0]["handoff_at"],
        "2027-03-14T02:30:00.000000-05:00"
    );
    assert_eq!(
        saved["day/handoff-2027-03-14.json"]["items"][0]["text"],
        "alpha: Next is review."
    );

    let home = home_of(&[PLAIN, ("day/work-2027-03-14.json", ASKED.1)]);
    let got = run_with(&home, STAMP, &Side::Native, &gap);
    assert_eq!(got.code, Some(0), "{}", got.stdout);
    let asked = &opened(&home)["day/work-2027-03-14.json"]["questions"][0];
    assert_eq!(asked["checkedAt"], "2027-03-14T02:30:00-05:00");
}

#[test]
fn settings_that_are_not_a_map_are_left_to_python() {
    strict(NOW);
    let list = ("settings.yaml", "- synthetic\n");
    let files: Vec<_> = SESSION
        .iter()
        .copied()
        .chain([PLAIN, ASKED, list])
        .collect();
    let home = home_of(&files);
    let before = bytes(&home);
    // Python fails in `local_tz()`, which a pin without a zone reaches.
    let want = oracle::answer("list settings", oracle::start(&home, STAMP), || {
        common::restore(&home);
        json!(run_with(&home, STAMP, &Side::Python, &[]).code)
    });
    assert_ne!(want, json!(0));
    common::restore(&home);
    for args in [STAMP, CHECK, HANDOFF] {
        for pin in [NOW, "2026-11-20T09:00:00+00:00"] {
            left_to_python(&home, args, |cmd| {
                cmd.env("CAREERBREW_NOW", pin);
            });
        }
    }
    assert_eq!(bytes(&home), before);
}

/// `now` is `requested + 1us` to the instant, written with another offset.
const TIED: (&str, &str) = (
    "work/sessions.json",
    "{\"claims\": [], \"sessions\": [{\"day\": \"2026-11-20\", \"ended\": \"\", \"id\": \"sess-1\", \"project\": \"alpha\", \"started\": \"2026-11-20T08:00:00+00:00\", \"wrap_request_id\": \"wrap-1\", \"wrap_requested_at\": \"2026-11-20T17:59:59.999999+09:00\"}]}",
);

#[test]
fn a_tie_with_the_wrap_request_keeps_the_local_offset() {
    strict(NOW);
    let home = home_of(&[PLAIN, SESSION[0], TIED]);
    let pin = [("CAREERBREW_NOW", "2026-11-20T09:00:00+00:00")];
    same_run(&home, "tie", &[HANDOFF], &pin);
}

#[test]
fn a_live_stamp_is_read_under_another_offset() {
    strict(NOW);
    let home = home_of(&[PLAIN, ASKED]);
    // The stamp is written at 09:00Z; the check reads it 15 minutes later,
    // and one microsecond more.
    for (key, check, fresh) in [
        ("inside", "2026-11-20T18:15:00+09:00", true),
        ("outside", "2026-11-20T04:15:00.000001-05:00", false),
    ] {
        let shown = |side: &Side| {
            common::restore(&home);
            let run = |args, pin| run_with(&home, args, side, &[("CAREERBREW_NOW", pin)]);
            let stamped = run(STAMP, "2026-11-20T09:00:00+00:00");
            assert_eq!(stamped.code, Some(0), "{}", stamped.stdout);
            let checked = run(CHECK, check);
            json!({"code": checked.code, "stdout": checked.stdout, "records": opened(&home)})
        };
        let starts = [STAMP, CHECK].map(|args| oracle::start(&home, args));
        let inputs = json!([starts, check]);
        let want = oracle::answer(&format!("window-{key}"), inputs, || shown(&Side::Python));
        assert_eq!(want["code"] == json!(0), fresh, "{key}: {want}");
        let got = shown(&Side::Native);
        if fresh || got["code"] != json!(64) {
            assert_eq!(got, want, "{key}");
        } else {
            assert_eq!(got["records"], want["records"], "{key}");
        }
    }
}

/// The native binary leaves these to Python and writes nothing.
fn left_to_python(home: &Home, args: &[&str], configure: impl Fn(&mut std::process::Command)) {
    let got = common::observe_configured(home, args, &Side::Native, configure);
    assert_eq!(got.code, Some(64), "{args:?}: {}", got.stdout);
    assert!(got.events.is_empty(), "{args:?}");
}

#[test]
fn inputs_python_reads_differently_are_left_to_it() {
    strict(NOW);
    let home = home_of(&[("locked/cache/a.jsonl", "")]);
    let none = home.data.join("none.md").display().to_string();
    // The `--set` file is read before the project is looked up.
    let note = ["learn", "note", "nobody", "x.md", "--set", &none];
    assert!(!oracle::assert_same(
        &home,
        &note,
        false,
        "note set missing"
    ));
    // Both spellings resolve to the synthetic data folder.
    let folder = home.data.file_name().unwrap().to_str().unwrap();
    let tilde = format!("~/../{folder}/out.cbsync");
    for path in [tilde.as_str(), "out.cbsync"] {
        common::restore(&home);
        let got =
            common::observe_configured(&home, &["sync", "export", path], &Side::Native, |cmd| {
                cmd.current_dir(&home.data);
            });
        assert_eq!(got.code, Some(2), "{path}: {got:?}");
        assert_eq!(
            got.stdout,
            "error: sync bundle must be outside the data folder\n"
        );
        assert!(got.events.iter().any(|row| row.contains("valueerror")));
        assert!(!home.data.join("out.cbsync").exists());
    }

    // The export refusal logs an event. The next probe starts from the fixture.
    common::restore(&home);
    // A folder Python may not look into.
    let locked = home.data.join("locked");
    let cache = locked.join("cache").display().to_string();
    let mode = |bits| {
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(bits)).unwrap();
    };
    mode(0o000);
    left_to_python(&home, &["work", "proofs", "import", &cache], |_| {});
    mode(0o700);
}

#[test]
fn a_damaged_sealed_record_is_left_to_python() {
    strict(NOW);
    let files: Vec<_> = SESSION
        .iter()
        .copied()
        .chain([("day/work-2026-11-20.json", "CBV1\nnot sealed bytes\n")])
        .collect();
    let home = home_of(&files);
    let today = home.data.join("day/work-2026-11-20.json");
    let before = std::fs::read(&today).unwrap();
    left_to_python(&home, ASK, |_| {});
    assert_eq!(std::fs::read(&today).unwrap(), before);
}
