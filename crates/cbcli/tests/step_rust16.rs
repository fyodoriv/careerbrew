// Named exception to clippy.toml: a test checks that a written stamp is strict RFC 3339 (#2095).
#![allow(clippy::disallowed_methods)]
//! Parity cases for the `rust-16` native handlers: "day.wrap",
//! "day.question.list", "day.question.close", "day.loop",
//! "day.history", "work.promise.done", "work.promise.dropped",
//! "work.promise.step", "work.promise.scan" (nothing new) and
//! "work.promise.add" (its errors, and new records with a masked random
//! id), and the day inbox: "day.accept",
//! "day.dismiss", "day.answer", "day.reopen", "day.suggest",
//! "day.suggestions", "day.accept-all" and "day.dismiss-all" (the cases
//! that touch only the inbox), and the next-day handoff: "day.handoff"
//! (show, add and done, with live promises), and the planner in a home
//! with nothing to place: "day.next" and "day.plan".
//!
//! Each served case runs Python and the native binary in the same fresh
//! synthetic home and compares stdout, exit code, data-root files (with
//! content digests for plaintext) and event rows. The sealed work suite
//! also decrypts the records and compares their contents.
//! Python answers are recorded (#2247).
mod common;
#[path = "common/oracle.rs"]
mod oracle;
#[path = "python_need/used.rs"]
mod used;

#[path = "common/terminal.rs"]
mod terminal;

use common::*;
use oracle::{assert_same, compare_live};
use serde_json::{json, Value};
use std::cell::Cell;
use terminal::{assert_same_tty, observe_tty};

// Python answers are recorded (#2247). Only the pinned recorder starts Python
// and the console script. A replay runs the native binary.

// Set while a closure records its Python side, so that the calls inside it
// run directly and take no case of their own.
thread_local!(static PROBING: Cell<bool> = const { Cell::new(false) });

/// The observation in the form that a recording holds.
fn normal(seen: &Observed) -> Observed {
    oracle::observed(oracle::result(seen))
}

/// Records what `run` gets from Python. A replay reads it back.
fn python_side(home: &Home, args: &[&str], run: impl FnOnce() -> Value) -> Value {
    let key = oracle::next_case();
    oracle::answer(&key, json!([oracle::start(home, args), args]), || {
        PROBING.set(true);
        let value = run();
        PROBING.set(false);
        value
    })
}

fn observe_current(home: &Home, args: &[&str], side: &Side) -> Observed {
    let run = |side| normal(&common::observe_current(home, args, side));
    match side {
        Side::Native => run(side),
        // The console script hands a served command to the binary.
        Side::Console if !oracle::recording() => run(&Side::Native),
        Side::Python | Side::Console if PROBING.get() => run(side),
        Side::Console => run(side),
        Side::Python => oracle::observed(python_side(home, args, || {
            oracle::result(&common::observe_current(home, args, side))
        })),
    }
}

fn observe(home: &Home, args: &[&str], side: &Side) -> Observed {
    restore(home);
    observe_current(home, args, side)
}

fn prepare_setup(setup: &Setup) -> Home {
    let mut home = oracle::prepare_setup(setup);
    // A recording runs Python from a pinned tree. Name the built checkout, so
    // the native binary and the console script share its knowledge folder.
    home.aliases.push((repo().display().to_string(), "<repo>"));
    native_checkout(&mut home);
    // A recorded plugin install keeps `<repo>` for the checkout. Name it
    // again, so the commands after it can read the plugin's source.
    let lock = home.data.join("plugins.lock.json");
    if let Ok(text) = std::fs::read_to_string(&lock) {
        if text.contains("<repo>") {
            let checkout = repo().display().to_string();
            std::fs::write(&lock, text.replace("<repo>", &checkout)).unwrap();
            keep(&home);
        }
    }
    name_random_setup_values(setup, &home);
    home
}

/// A setup command makes a random web token or project id. Each gets one
/// fixed value, so that two recordings start from the same files.
fn name_random_setup_values(setup: &Setup, home: &Home) {
    if setup.cli.iter().any(|args| args.contains(&"rotate-token")) {
        let token = json!({"token": "synthetic-web-token-0123456789",
            "created": "2026-11-20T09:00:00+00:00"});
        std::fs::write(home.data.join("day/web-token.json"), token.to_string()).unwrap();
        keep(home);
    }
    let path = home.data.join("work/projects.yaml");
    if let Ok(text) = std::fs::read_to_string(&path) {
        let ids = identities(home);
        if !setup.cli.is_empty() && !ids.is_empty() {
            let text = ids.iter().fold(text, |text, id| text.replace(id, FIXED_ID));
            std::fs::write(&path, text).unwrap();
            keep(home);
        }
    }
}

/// A `uuid4().hex` with letters, so that YAML never reads it as a number.
const FIXED_ID: &str = "aaaaaaaaaaaa4aaa8aaaaaaaaaaaaaaa";

const NOW: &str = "2026-11-20T09:00:00";

/// A profile that is not a map stops Python's `say`: the native side must
/// refuse, and the console script then gives Python's result.
const ODD_PROFILE: (&str, &str) = ("profile.yaml", "- one\n- two\n");
/// Terms these commands print. `wrap up` matches `wrap-up` across its
/// hyphen.
const SAY_TERMS: (&str, &str) = (
    "sensitive-terms.txt",
    "wrap up\npromise\nhandoff\nloop\nquestions\nresults\nplan for\nsynthetic\nnothing fits\nhistory\nsuggestion\ngroup\ntour\nalpha\nno open\ndraft\nstaged\ntitles hidden\nrecorded\n",
);

const QUESTIONS_TODAY: &str = concat!(
    "{\"day\": \"2026-11-20\", \"handled\": {}, \"questions\": [",
    "{\"closed\": \"\", \"closedAt\": \"\", \"createdAt\": \"2026-11-20T08:10:00+00:00\", ",
    "\"id\": \"q-aaaa1111\", \"options\": [\"yes\", \"no\"], \"pick\": \"\", ",
    "\"recheck\": \"https://example.com/x\", \"source\": \"plugin:demo\", \"step\": \"inbox\", ",
    "\"text\": \"synthetic ask one\"}, ",
    "{\"closed\": \"answered\", \"closedAt\": \"2026-11-20T08:30:00+00:00\", ",
    "\"createdAt\": \"2026-11-20T08:00:00+00:00\", \"id\": \"q-bbbb2222\", \"options\": [], ",
    "\"pick\": \"\", \"recheck\": \"\", \"source\": \"agent\", \"step\": \"standup\", ",
    "\"text\": \"synthetic ask two\"}], \"rows\": []}"
);

const QUESTIONS_EARLIER: &str = concat!(
    "{\"day\": \"2026-11-17\", \"handled\": {}, \"questions\": [",
    "{\"closed\": \"\", \"closedAt\": \"\", \"createdAt\": \"2026-11-17T10:00:00+00:00\", ",
    "\"id\": \"q-cccc3333\", \"options\": [], \"pick\": \"\", \"recheck\": \"echo hi\", ",
    "\"source\": \"agent\", \"step\": \"review\", \"steps\": [\"review\", \"inbox\"], ",
    "\"text\": \"synthetic ask three\"}], \"rows\": []}"
);

const USED: Setup = Setup {
    id: "used",
    cli: &[&["init"]],
    files: &[],
};

const PLAIN: Setup = Setup {
    id: "plain",
    cli: &[],
    files: &[(".plaintext", "")],
};

const MOVED: Setup = Setup {
    id: "moved",
    cli: &[&["day", "wrap", "--at", "15:00"]],
    files: &[(".plaintext", "")],
};

const SETTINGS: Setup = Setup {
    id: "settings",
    cli: &[],
    files: &[
        (".plaintext", ""),
        (
            "settings.yaml",
            "work_end: '18:00'\nwork_wrap_minutes: 45\ntimezone: America/New_York\n",
        ),
    ],
};

const ENDED: Setup = Setup {
    id: "ended",
    cli: &[],
    files: &[
        (".plaintext", ""),
        (
            "day/work-2026-11-20.json",
            "{\"day\": \"2026-11-20\", \"end\": {\"at\": \"2026-11-20T17:00:00+00:00\"}, \"handled\": {}, \"rows\": []}",
        ),
    ],
};

const QUESTIONS: Setup = Setup {
    id: "questions",
    cli: &[],
    files: &[
        (".plaintext", ""),
        ("day/work-2026-11-20.json", QUESTIONS_TODAY),
        ("day/work-2026-11-17.json", QUESTIONS_EARLIER),
    ],
};

/// Read-only listings also match in an encrypted home.
const QUESTIONS_SEALED: Setup = Setup {
    id: "questions-sealed",
    cli: &[&["machine", "set", "personal"], &["data", "encrypt"]],
    files: &[
        ("day/work-2026-11-20.json", QUESTIONS_TODAY),
        ("day/work-2026-11-17.json", QUESTIONS_EARLIER),
    ],
};

const QUESTION_HISTORY: Setup = Setup {
    id: "question-history",
    cli: &[&["day", "question", "recheck"]],
    files: &[
        (".plaintext", ""),
        ("day/work-2026-11-20.json", QUESTIONS_TODAY),
        (
            "day/work-2026-11-17.json",
            concat!(
                r#"{"questions":[{"id":"q-bbbb2222","step":"review","text":"Old synthetic duplicate","createdAt":"2026-11-17T07:00:00+00:00"},"#,
                r#"{"id":"q-recheck","step":"review","text":"Synthetic closed check","recheck":"/usr/bin/false"}]}"#,
            ),
        ),
    ],
};

const REDACTION: Setup = Setup {
    id: "redaction-input",
    cli: &[],
    files: &[(".plaintext", ""), ODD_PROFILE],
};

const FLOAT_DAY: Setup = Setup {
    id: "float-day",
    cli: &[],
    files: &[
        (".plaintext", ""),
        (
            "day/work-2026-11-20.json",
            "{\"day\": \"2026-11-20\", \"handled\": {}, \"rows\": [{\"step\": \"a\", \"seconds\": 1.5}]}",
        ),
    ],
};

const ODD_RECORD: Setup = Setup {
    id: "odd-record",
    cli: &[],
    files: &[
        (".plaintext", ""),
        (
            "day/work-2026-11-20.json",
            "{\"day\": \"2026-11-20\", \"questions\": [{\"id\": 5, \"step\": \"x\"}]}",
        ),
    ],
};

/// A wrap length Python's `timedelta` or `datetime` overflows on.
const HUGE_WRAP: Setup = Setup {
    id: "huge-wrap",
    cli: &[],
    files: &[
        (".plaintext", ""),
        ("settings.yaml", "work_wrap_minutes: 99999999999\n"),
    ],
};

/// A record field holding an object with unsorted keys: `json.loads`
/// keeps their order.
const OBJECT_FIELD: Setup = Setup {
    id: "object-field",
    cli: &[],
    files: &[
        (".plaintext", ""),
        (
            "day/work-2026-11-20.json",
            "{\"day\": \"2026-11-20\", \"questions\": [{\"id\": \"q-dddd4444\", \"step\": \"x\", \"steps\": {\"b\": 1, \"a\": 2}}]}",
        ),
    ],
};

fn refuses(home: &Home, args: &[&str], label: &str) {
    assert!(
        !assert_same(home, args, false, label),
        "{label}: {args:?} served"
    );
}

#[test]
fn day_inbox_refreshes_saved_structured_plugin_suggestions() {
    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "inbox-saved-plugin",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-1249-team"]],
        files: &[
            (".plaintext", ""),
            (
                "day/suggestions.jsonl",
                concat!(
                    r#"{"plugin":"demo-team","origin":"plugin:demo-team","ref":"synthetic","what":"Earlier words","why":"Synthetic evidence","accept":"Review the synthetic task","task":"","link":"https://example.com/action"}"#,
                    "\r\n",
                    r#"{"at":"2026-11-20T09:00:00+00:00","task":"t1"}"#,
                    "\n",
                    r#"{"plugin":"demo-team","origin":"plugin:demo-team","ref":"synthetic","what":"Updated words","why":"Synthetic evidence","accept":"Review the synthetic task","task":"","link":"https://example.com/action"}"#,
                    "\n",
                ),
            ),
        ],
    });
    native_checkout(&mut home);
    assert_same(
        &home,
        &["day", "inbox"],
        true,
        "latest saved plugin suggestion",
    );
    assert_same(
        &home,
        &[
            "day",
            "suggest",
            "--plugin",
            "demo-team",
            "--what",
            "Updated request",
            "--why",
            "Synthetic evidence",
            "--accept",
            "Review the task",
            "--ref",
            "synthetic",
        ],
        true,
        "replace a saved suggestion from an installed plugin",
    );
}

#[test]
fn day_wrap_matches_python() {
    strict(NOW);
    let label = "day.wrap";
    for setup in [&PLAIN, &MOVED, &SETTINGS, &ENDED] {
        let home = prepare_setup(setup);
        for args in [
            &["day", "wrap"][..],
            &["day", "wrap", "--json"],
            &["day", "wrap", "--at", "16:30"],
            &["day", "wrap", "--at", "16:30", "--json"],
            &["day", "wrap", "--hold"],
            &["day", "wrap", "--hold", "--json"],
            &["day", "wrap", "--at", "23:50"],
            &["day", "wrap", "--at", "9:5"],
        ] {
            assert_same(&home, args, true, &format!("{label} in {}", setup.id));
        }
    }
}

#[test]
fn selected_team_schedule_matches_python() {
    strict("2026-11-20T15:45:00");
    oracle::pin_zone();
    const TASK: (&str, &str) = (
        "work/tasks.yaml",
        "tasks:\n- {id: t001, title: Synthetic task, estimate_h: 1}\n",
    );
    const HOMES: [Setup; 2] = [
        Setup {
            id: "inherited-clock",
            cli: &[],
            files: &[
                (".plaintext", ""),
                ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\nselected_team: sample\n"),
                TASK,
            ],
        },
        Setup {
            id: "personal-clock",
            cli: &[],
            files: &[
                (".plaintext", ""),
                ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\nselected_team: sample\nwork_end: '17:00'\n"),
                TASK,
            ],
        },
    ];
    for setup in &HOMES {
        let home = prepare_step(setup, tempfile::tempdir().unwrap(), |home, _| {
            let plugin = home.home.join("team-clock");
            std::fs::create_dir(&plugin).unwrap();
            std::fs::write(
                    plugin.join("careerbrew-plugin.yaml"),
                    "name: test-clock\nversion: 1.0.0\nrequires: '>=0.1.0'\ndescription: Synthetic workday times.\nteam_settings: teams.yaml\n",
                )
                .unwrap();
            std::fs::write(
                    plugin.join("teams.yaml"),
                    "sample:\n  work_start: '08:30'\n  work_end: '15:30'\n  work_wrap_minutes: 15\n  work_days: [0, 1, 2, 3, 4]\n",
                )
                .unwrap();
            let lock = home.data.join("plugins.lock.json");
            let root = home.home.parent().unwrap().parent().unwrap();
            let root = root.to_str().unwrap();
            // The home folder gets its own name, so no record looks like a user path.
            let user = home.home.to_str().unwrap();
            if oracle::recording() {
                let added = python(home, &["plugin", "add", plugin.to_str().unwrap()])
                    .env("CAREERBREW_NATIVE", "off")
                    .output()
                    .unwrap();
                assert!(added.status.success(), "{added:?}");
            }
            let key = format!("team-plugin/{}", setup.id);
            let saved = oracle::answer(&key, json!(setup.id), || {
                json!(std::fs::read_to_string(&lock)
                    .unwrap()
                    .replace(user, "<user>")
                    .replace(root, "<root>"))
            });
            if !oracle::recording() {
                let text = saved.as_str().unwrap().replace("<user>", user);
                let text = text.replace("<root>", root);
                std::fs::write(&lock, text).unwrap();
                let dir = home.data.join("plugins/test-clock");
                std::fs::create_dir_all(dir.parent().unwrap()).unwrap();
                common::copy_tree(&plugin, &dir);
            }
        });
        let mut home = home;
        // The lock names the plugin's folder, which is random.
        let root = home._dir.path().display().to_string();
        home.aliases.push((root, "<root>"));
        for args in [
            &["day", "wrap", "--json"][..],
            &["day", "wrap", "--at", "16:30"],
            &["day", "next"],
            &["day", "plan"],
            &["work", "focus"],
            &["day", "loop", "status", "--json"],
            &["day", "loop", "add", "--kind", "cron", "--id", "synthetic"],
            &["day", "loop", "stop", "--id", "synthetic"],
        ] {
            assert_same(&home, args, true, setup.id);
        }
    }
}

#[test]
fn day_wrap_refuses_what_it_cannot_match() {
    strict(NOW);
    let label = "day.wrap";
    let plain = prepare_setup(&PLAIN);
    // argparse's mutually exclusive group.
    assert_same(
        &plain,
        &["day", "wrap", "--at", "16:30", "--hold"],
        true,
        label,
    );
    refuses(&prepare_setup(&REDACTION), &["day", "wrap"], label);
    // The day file is written back whole, and it holds a float.
    let float = prepare_setup(&FLOAT_DAY);
    refuses(&float, &["day", "wrap", "--hold"], label);
    assert_same(&float, &["day", "wrap"], true, label);
    refuses(&prepare_setup(&HUGE_WRAP), &["day", "wrap"], label);
}

#[test]
fn day_question_list_matches_python() {
    strict(NOW);
    let label = "day.question.list";
    for setup in [&PLAIN, &QUESTIONS, &QUESTIONS_SEALED, &QUESTION_HISTORY] {
        let home = prepare_setup(setup);
        for args in [
            &["day", "question", "list"][..],
            &["day", "question", "list", "--json"],
            &["day", "question", "list", "--all"],
            &["day", "question", "list", "--all", "--json"],
        ] {
            assert_same(&home, args, true, &format!("{label} in {}", setup.id));
        }
    }
    let home = prepare_setup(&QUESTION_HISTORY);
    assert_same_tty(
        &home,
        &["day", "question", "list", "--all", "--json"],
        label,
    );
}

#[test]
fn day_question_list_refuses_what_it_cannot_match() {
    strict(NOW);
    let label = "day.question.list";
    refuses(
        &prepare_setup(&REDACTION),
        &["day", "question", "list"],
        label,
    );
    refuses(
        &prepare_setup(&ODD_RECORD),
        &["day", "question", "list"],
        label,
    );
    refuses(
        &prepare_setup(&FLOAT_DAY),
        &["day", "question", "list"],
        label,
    );
    let object = prepare_setup(&OBJECT_FIELD);
    refuses(&object, &["day", "question", "list", "--json"], label);
    assert_same(&object, &["day", "question", "list"], true, label);
}

#[test]
fn day_question_close_matches_python() {
    strict(NOW);
    let label = "day.question.close";
    let home = prepare_setup(&QUESTIONS);
    for id in ["q-aaaa1111", "q-cccc3333", "q-bbbb2222", "q-missing"] {
        assert_same(&home, &["day", "question", "close", id], true, label);
        assert_same(
            &home,
            &["day", "question", "close", id, "--already-done"],
            true,
            label,
        );
    }
    assert_same(
        &prepare_setup(&PLAIN),
        &["day", "question", "close", "q-missing"],
        true,
        label,
    );
}

#[test]
fn day_question_close_refuses_what_it_cannot_match() {
    strict(NOW);
    let label = "day.question.close";
    refuses(
        &prepare_setup(&REDACTION),
        &["day", "question", "close", "q-aaaa1111"],
        label,
    );
    refuses(
        &prepare_setup(&FLOAT_DAY),
        &["day", "question", "close", "q-aaaa1111"],
        label,
    );
}

#[test]
fn question_close_reports_event_failure_after_saving() {
    strict(NOW);
    let home = prepare_setup(&QUESTIONS);
    restore(&home);
    std::fs::create_dir_all(home.data.join("logs/events.jsonl")).unwrap();
    let args = &["day", "question", "close", "q-aaaa1111", "--already-done"];
    let out = observe_current(&home, args, &Side::Console);
    assert_eq!(out.code, Some(2), "{out:?}");
    assert!(
        out.stdout
            .contains("question closed, but the event log could not be written"),
        "{out:?}"
    );
    let file = std::fs::read_to_string(home.data.join("day/work-2026-11-20.json")).unwrap();
    let record: serde_json::Value = serde_json::from_str(&file).unwrap();
    assert_eq!(record["questions"][0]["closed"], "already done");
}

/// Negative control: the comparison sees a real difference. Closing an open
/// record and a missing one print, exit and write differently.
#[test]
fn the_rust16_comparison_detects_a_planted_difference() {
    strict(NOW);
    let home = prepare_setup(&QUESTIONS);
    let closed = observe(
        &home,
        &["day", "question", "close", "q-aaaa1111"],
        &Side::Native,
    );
    let missing = observe(
        &home,
        &["day", "question", "close", "q-missing"],
        &Side::Python,
    );
    assert_ne!(closed, missing);
    assert_eq!(closed.code, Some(0));
    assert_eq!(missing.code, Some(2));
    let moved = observe(&home, &["day", "wrap", "--at", "16:30"], &Side::Native);
    let held = observe(&home, &["day", "wrap", "--hold"], &Side::Python);
    assert_ne!(moved.stdout, held.stdout);
}

const LOOPS_FILE: &str = concat!(
    "{\"inputs\": {}, \"last\": {\"status\": \"ok\", \"seconds\": 41}, ",
    "\"loops\": [",
    "{\"day\": \"2026-11-20\", \"id\": \"c1\", \"kind\": \"cron\", \"started\": \"2026-11-20T08:15\", ",
    "\"step\": \"/standup\", \"stopped\": \"\"}, ",
    "{\"day\": \"2026-11-18\", \"id\": \"m.old\", \"kind\": \"monitor\", \"started\": \"2026-11-18T10:00\", ",
    "\"step\": \"\", \"stopped\": \"\"}, ",
    "{\"day\": \"2026-11-19\", \"id\": \"a2\", \"kind\": \"agent\", \"started\": \"2026-11-19T11:00\", ",
    "\"step\": \"\", \"stopped\": \"2026-11-19T12:00\"}], ",
    "\"next_at\": \"2026-11-20T09:05:00+00:00\", \"passes\": [41, 50.5, 38]}"
);

const LOOPS: Setup = Setup {
    id: "loops",
    cli: &[],
    files: &[(".plaintext", ""), ("day/loops.json", LOOPS_FILE)],
};

/// A stopped stamp `datetime.fromisoformat` reads but this handler does not.
const ODD_LOOP: Setup = Setup {
    id: "odd-loop",
    cli: &[],
    files: &[
        (".plaintext", ""),
        (
            "day/loops.json",
            "{\"loops\": [{\"day\": \"2026-11-20\", \"id\": \"c1\", \"kind\": \"cron\", \"started\": \"2026-11-20T08:15Z\", \"step\": \"\", \"stopped\": \"\"}]}",
        ),
    ],
};

const BAD_LOOPS: Setup = Setup {
    id: "bad-loops",
    cli: &[],
    files: &[(".plaintext", ""), ("day/loops.json", "{\"loops\": {}}")],
};

const HISTORY_FILE: &str = concat!(
    "{\"days\": {\"2026-11-10\": {\"/old\": {\"seconds\": 5, \"status\": \"done\"}}, ",
    "\"2026-11-18\": {\"/careerbrew\": {\"seconds\": 30, \"status\": \"done\"}, ",
    "\"/zeta\": {\"seconds\": 3700, \"status\": \"failed\"}, \"/alpha\": {\"seconds\": 90, \"status\": \"done\"}}, ",
    "\"2026-11-19\": {\"/careerbrew\": {\"seconds\": 50, \"status\": \"done\"}, ",
    "\"/alpha\": {\"seconds\": 150, \"status\": \"blocked\"}, \"/zeta\": {\"seconds\": null, \"status\": \"failed\"}}, ",
    "\"2026-11-20\": {\"/careerbrew\": {\"seconds\": 41, \"status\": \"done\"}, ",
    "\"/beta\": {\"seconds\": 1.5, \"status\": \"running\"}, \"junk\": 3}, \"2026-11-16\": []}}"
);

/// A home after a web app sign-in: `day/web-token.json` and its lock.
const SIGNED_IN: Setup = Setup {
    id: "history-signed-in",
    cli: &[&["web", "rotate-token", "--yes"]],
    files: &[(".plaintext", "")],
};

const HISTORY: Setup = Setup {
    id: "history",
    cli: &[],
    files: &[(".plaintext", ""), ("day/work-history.json", HISTORY_FILE)],
};

/// Another file `plan.build()` reads: a project list.
const HISTORY_PROJECTS: Setup = Setup {
    id: "history-projects",
    cli: &[],
    files: &[
        (".plaintext", ""),
        ("day/work-history.json", HISTORY_FILE),
        ("work/projects.yaml", "projects: []\n"),
    ],
};

/// The `work_steps` setting keeps its steps' own names.
const HISTORY_STEPS: Setup = Setup {
    id: "history-steps",
    cli: &[],
    files: &[
        (".plaintext", ""),
        ("day/work-history.json", HISTORY_FILE),
        ("settings.yaml", "work_steps:\n- /zeta\n- alpha\n"),
    ],
};

/// `True` is an `int` in Python: refused rather than counted.
const HISTORY_BOOL: Setup = Setup {
    id: "history-bool",
    cli: &[],
    files: &[
        (".plaintext", ""),
        (
            "day/work-history.json",
            "{\"days\": {\"2026-11-20\": {\"/a\": {\"seconds\": true, \"status\": \"done\"}}}}",
        ),
    ],
};

#[test]
fn day_loop_matches_python() {
    strict(NOW);
    let label = "day.loop";
    for setup in [&PLAIN, &LOOPS] {
        let home = prepare_setup(setup);
        for args in [
            &["day", "loop", "status"][..],
            &["day", "loop", "status", "--json"],
            &[
                "day", "loop", "add", "--kind", "cron", "--id", "c9", "--step", "standup",
            ],
            &["day", "loop", "add", "--kind", "agent", "--id", "a.2"],
            &[
                "day",
                "loop",
                "add",
                "--kind",
                "session",
                "--id",
                "s:1",
                "--step",
                " /review ",
            ],
            &["day", "loop", "add", "--kind", "agent"],
            &["day", "loop", "add", "--id", "x1"],
            &["day", "loop", "add", "--kind", "agent", "--id", "bad id"],
            &[
                "day", "loop", "add", "--kind", "agent", "--id", "ok", "--step", "bad step",
            ],
            &[
                "day", "loop", "add", "--kind", "agent", "--id", "ok", "--step", "a..b",
            ],
            &["day", "loop", "stop", "--id", "nope"],
            &["day", "loop", "stop", "--id", "c1"],
            &["day", "loop", "stop", "--id", "a2"],
            &["day", "loop", "stop"],
        ] {
            assert_same(&home, args, true, label);
        }
    }
}

#[test]
fn day_loop_shutdown_matches_python() {
    strict(NOW);
    let services = Setup {
        id: "services",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "day/loops.json",
                r#"{"loops":[
                {"kind":"watch","id":"day-loop","day":"2026-11-20","started":"2026-11-20T08:30","step":"","stopped":""},
                {"kind":"live-feed","id":"live-feed","day":"2026-11-20","started":"2026-11-20T08:31","step":"","stopped":""},
                {"kind":"day-watcher","id":"day-watcher","day":"2026-11-20","started":"2026-11-20T08:32","step":"","stopped":""},
                {"kind":"monitor","id":"other","day":"2026-11-20","started":"2026-11-20T08:33","step":"/check","stopped":""}
            ]}"#,
            ),
            (
                "work/live/state.json",
                r#"{"running":true,"cycles":7,"cursors":{"chat":"cursor"}}"#,
            ),
            ("day/watch.json", r#"{"state":"on","reloads":4}"#),
            (
                "work/sessions.json",
                r#"{"claims":[],"sessions":[{"id":"agent1","project":"demo","day":"2026-11-20","started":"2026-11-20T08:00:00+00:00","ended":""}]}"#,
            ),
        ],
    };
    for setup in [&PLAIN, &LOOPS, &services] {
        let home = prepare_setup(setup);
        for args in [
            &["day", "loop", "end"][..],
            &["day", "loop", "end", "--json"],
        ] {
            assert_same(&home, args, true, "day.loop");
        }
    }
}

#[test]
fn day_loop_end_stops_a_live_watcher_like_python() {
    strict(NOW);
    const ACTIVE: &str = r#"{"loops":[{"kind":"day-watcher","id":"day-watcher","day":"2026-11-20","started":"2026-11-20T08:30","step":"","stopped":""}]}"#;
    let mut home = prepare_setup(&Setup {
        id: "active",
        cli: &[],
        files: &[(".plaintext", ""), ("day/loops.json", ACTIVE)],
    });
    with_env(&mut home, "CAREERBREW_NATIVE_PYTHON", "/nonexistent");
    let measure = |side| {
        restore(&home);
        let looping = watcher_loop(&home.data);
        let holder = std::fs::File::create(home.data.join("day/watch.lock")).unwrap();
        holder.lock().unwrap();
        let watch = home.data.join("day/watch.json");
        std::fs::write(&watch, r#"{"state":"on"}"#).unwrap();
        // Like a watcher, give the lock up once the state says off.
        let state = watch.clone();
        let watcher = std::thread::spawn(move || {
            let _holder = holder;
            let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while std::time::Instant::now() < until {
                if std::fs::read_to_string(&state).is_ok_and(|text| text.contains("off")) {
                    return true;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            false
        });
        let got = observe_current(&home, &["day", "loop", "end"], &side);
        assert!(watcher.join().unwrap(), "{got:?}");
        assert_signalled(looping);
        assert_eq!(got.code, Some(0), "{got:?}");
        let load = |path: &std::path::Path| {
            serde_json::from_slice::<serde_json::Value>(&std::fs::read(path).unwrap()).unwrap()
        };
        let loops = load(&home.data.join("day/loops.json"));
        (got.stdout.clone(), loops, load(&watch))
    };
    let want = python_side(&home, &["day", "loop", "end"], || {
        json!(measure(Side::Python))
    });
    assert_eq!(json!(measure(Side::Native)), want);
}

#[test]
fn damaged_loop_store_stops_each_loop_operation_before_writing() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "damaged-loop-state",
        cli: &[],
        files: &[(".plaintext", ""), ("day/loops.json", "{")],
    });
    for args in [
        &["day", "loop", "status"][..],
        &["day", "loop", "add", "--kind", "cron", "--id", "synthetic"],
        &["day", "loop", "stop", "--id", "synthetic"],
        &["day", "loop", "end"],
        &["day", "loop", "catch-up"],
        &["day", "loop", "pass"],
    ] {
        let got = observe(&home, args, &Side::Native);
        assert_eq!(got.code, Some(2), "{args:?}: {got:?}");
        assert!(got.stdout.contains("restore day/loops.json"));
        assert_eq!(
            std::fs::read(home.data.join("day/loops.json")).unwrap(),
            b"{"
        );
    }
}

#[test]
fn damaged_day_records_are_named_before_writing() {
    strict(NOW);
    let pass = &["day", "loop", "pass"][..];
    for (id, file, settings, args) in [
        (
            "bad-day-pass",
            "day/work-2026-11-20.json",
            "timezone: Etc/UTC\n",
            pass,
        ),
        (
            "bad-day-wrap",
            "day/work-2026-11-20.json",
            "timezone: Etc/UTC\n",
            &["day", "wrap"][..],
        ),
        (
            "bad-handoff",
            "day/handoff-2026-11-20.json",
            "timezone: Etc/UTC\nwork_end: '09:30'\nwork_wrap_minutes: 60\n",
            pass,
        ),
        (
            "bad-sessions",
            "work/sessions.json",
            "timezone: Etc/UTC\nwork_end: '09:30'\nwork_wrap_minutes: 60\n",
            pass,
        ),
    ] {
        let files = [(".plaintext", ""), ("settings.yaml", settings), (file, "{")];
        let home = prepare_setup(&Setup {
            id,
            cli: &[],
            files: Box::leak(Box::new(files)),
        });
        let got = observe(&home, args, &Side::Native);
        assert_eq!(got.code, Some(2), "{id}: {got:?}");
        assert!(
            got.stdout.contains("restore it from a good backup"),
            "{id}: {got:?}"
        );
        assert_eq!(std::fs::read(home.data.join(file)).unwrap(), b"{", "{id}");
    }
}

#[test]
fn day_loop_catch_up_checks_the_five_minute_boundary() {
    strict(NOW);
    let boundary = Setup {
        id: "boundary",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("day/loops.json", r#"{"next_at":"2026-11-20T08:55"}"#),
        ],
    };
    let ended = Setup {
        id: "ended",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "day/loops.json",
                r#"{"next_at":"2026-11-20T08:00","ended":"2026-11-20T08:50"}"#,
            ),
        ],
    };
    let held = Setup {
        id: "held",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "day/work-2026-11-20.json",
                r#"{"wrap_control":{"at":"08:00","hold":true}}"#,
            ),
        ],
    };
    let claimed = Setup {
        id: "catch-up-already-settled",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "day/loops.json",
                r#"{"next_at":"2026-11-20T08:54:59","catchup":{"status":"done","due":"loop:2026-11-20T08:54:59+00:00"}}"#,
            ),
        ],
    };
    for setup in [&PLAIN, &LOOPS, &boundary, &ended, &held, &claimed] {
        let mut home = prepare_setup(setup);
        // The saved next_at is in UTC. Keep the naive test clock in that zone.
        with_env(&mut home, "TZ", "Etc/UTC");
        for args in [
            &["day", "loop", "catch-up"][..],
            &["day", "loop", "catch-up", "--json"],
        ] {
            assert_same(&home, args, true, "day.loop");
        }
    }
}

#[test]
fn day_loop_dispatch_matches_python() {
    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "dispatch",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("day/loops.json", r#"{"next_at":"2026-11-20T08:54:59"}"#),
            (
                "settings.yaml",
                "work_steps:\n  - step: /example-cycle\n    cycle: /bin/sh -c 'test \"$CAREERBREW_WATCH_PHASE\" = skip && test \"$1\" = \"screen\u{202f}shot\"' sample screen\u{202f}shot\n    watch: [file:~/synthetic-watch-input]\n",
            ),
        ],
    });
    with_env(&mut home, "TZ", "Etc/UTC");
    for (action, json) in [
        ("pass", false),
        ("pass", true),
        ("catch-up", false),
        ("catch-up", true),
        ("run", false),
    ] {
        let measure = |side| {
            restore(&home);
            // An agent's pass waits 600 s by default (#57), an intentional
            // difference from Python: the lowest setting keeps its 60 s.
            if matches!(side, Side::Native) {
                let path = home.data.join("settings.yaml");
                let mut text = std::fs::read_to_string(&path).unwrap();
                text.push_str("work_loop_min_seconds: 60\n");
                std::fs::write(path, text).unwrap();
            }
            let state = home.data.join("day/loops.json");
            let stop = (action == "run").then(|| {
                let state = state.clone();
                std::thread::spawn(move || stop_test_watch_run(&state))
            });
            let mut args = vec!["day", "loop", action];
            if json {
                args.push("--json");
            }
            let mut got = observe_current(&home, &args, &side);
            assert_ne!(got.code, Some(64), "{action} fell back to Python");
            if let Some(stop) = stop {
                assert!(stop.join().unwrap(), "no pass completed before shutdown");
                assert_eq!(got.stdout, "watch loop ended after 1 pass(es)\n");
            }

            let mut saved: serde_json::Value =
                serde_json::from_str(&std::fs::read_to_string(state).unwrap()).unwrap();
            assert_eq!(saved["last"]["results"]["/example-cycle"], "ok");
            assert_eq!(saved["interval"], 60);
            assert_eq!(saved["passes"].as_array().unwrap().len(), 1);
            assert!(saved["last"]["seconds"].as_f64().unwrap() >= 0.0);
            assert_eq!(saved["passes"][0], saved["last"]["seconds"]);
            if action == "catch-up" {
                assert_eq!(saved["catchup"]["status"], "done");
                assert!(saved["catchup"]["pid"].as_u64().unwrap() > 0);
                saved["catchup"]["pid"] = 0.into();
            }
            saved["passes"][0] = 0.into();
            saved["last"]["seconds"] = 0.into();
            got.files.retain(|line| {
                !line.starts_with("day/loops.json ")
                    && !line.starts_with("settings.yaml ")
                    // Intentional differences (#3298): only Rust holds these locks.
                    && !line.starts_with("day/watch.run.lock ")
                    && !line.starts_with("day/.cursors.json.lock ")
            });
            let duration =
                regex::Regex::new(r#""?seconds": [0-9.]+|[0-9.]+ s; next pass"#).unwrap();
            got.stdout = duration.replace_all(&got.stdout, "<seconds>").into_owned();
            for row in &mut got.events {
                *row = duration.replace_all(row, "<seconds>").into_owned();
            }
            (oracle::result(&got), saved)
        };
        let mut python = python_side(&home, &["day", "loop", action], || {
            json!(measure(Side::Python))
        });
        // The setting line is the one file the two sides hold differently.
        if let Some(files) = python[0]["files"].as_array_mut() {
            files.retain(|line| {
                !line
                    .as_str()
                    .is_some_and(|line| line.starts_with("settings.yaml "))
            });
        }
        assert_eq!(
            json!(measure(Side::Native)),
            python,
            "{action}, JSON={json}"
        );
    }
}

fn finish_test_watch_run(
    state: &std::path::Path,
    passes: usize,
    ended: &str,
    after_pass: impl FnOnce(),
) -> bool {
    use std::time::{Duration, Instant};
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let ready = || {
            std::fs::read_to_string(state)
                .ok()
                .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
                .and_then(|value| value["passes"].as_array().map(Vec::len))
                .is_some_and(|count| count >= passes)
        };
        let passed = ready();
        if passed || Instant::now() >= deadline {
            after_pass();
            careerbrew_vault::lock::with_lock(state, || {
                let mut value: serde_json::Value =
                    serde_json::from_str(&std::fs::read_to_string(state).unwrap()).unwrap();
                value["ended"] = ended.into();
                // Use rename so a reader outside the write lock sees a complete record.
                let next = state.with_extension("next");
                std::fs::write(&next, value.to_string()).unwrap();
                std::fs::rename(next, state).unwrap();
            })
            .unwrap();
            return passed;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn stop_test_watch_run(state: &std::path::Path) -> bool {
    finish_test_watch_run(state, 1, "2026-11-20T09:00+00:00", || {})
}

fn native_watch_checkout(home: &mut Home) {
    let checkout = home._dir.path().join("native-only");
    std::fs::create_dir(&checkout).unwrap();
    with_env(home, "CAREERBREW_NATIVE_REPO", checkout.to_str().unwrap());
    with_env(home, "CAREERBREW_NATIVE_PYTHON", "");
    home.path = checkout.display().to_string();
}

#[cfg(debug_assertions)]
#[test]
fn day_loop_refreshes_wall_time_and_finishes_a_due_wrap() {
    strict("2026-11-20T11:59:59");
    let mut home = prepare_setup(&PLAIN);
    native_watch_checkout(&mut home);
    with_env(&mut home, "CAREERBREW_TEST_OWNER", "1");
    with_env(&mut home, "CAREERBREW_TEST_WATCH_CLOCK", "1");
    restore(&home);
    mark_test_owner(&home.data);
    std::fs::create_dir_all(home.data.join("day")).unwrap();
    std::fs::write(
        home.data.join("day/loops.json"),
        r#"{"next_at":"2026-11-20T11:00"}"#,
    )
    .unwrap();
    let script = r#"#!/bin/sh
set -eu
/bin/mv "$CAREERBREW_HOME/moved-wrap" "$CAREERBREW_HOME/day/work-2026-11-20.json"
printf "%s\n" "2026-11-20T12:00:01" > "$CAREERBREW_HOME/watch-clock"
"#;
    let cycle = home._dir.path().join("move-wrap");
    std::fs::write(&cycle, script).unwrap();
    std::fs::write(
        home.data.join("settings.yaml"),
        format!(
            "timezone: Etc/UTC\nwork_end: '18:00'\nwork_loop_min_seconds: 60\nwork_steps:\n  - step: /move-wrap\n    cycle: /bin/sh '{}'\n",
            cycle.display()
        ),
    )
    .unwrap();
    std::fs::write(
        home.data.join("moved-wrap"),
        r#"{"wrap_control":{"at":"12:00","hold":false}}"#,
    )
    .unwrap();
    let got = observe_current(&home, &["day", "loop", "catch-up", "--json"], &Side::Native);
    assert_eq!(got.code, Some(1), "{got:?}");
    let result: serde_json::Value = serde_json::from_str(&got.stdout).unwrap();
    let pass = &result["pass"];
    assert_eq!(pass["steps"][0]["result"], "ok");
    assert_eq!(pass["wrap_up"]["started"], true);
    assert_eq!(pass["wrap_up"]["phase"], "wrap-up");
    assert_eq!(pass["next_at"], "2026-11-20T12:02+00:00");
    let handoff: serde_json::Value =
        serde_json::from_slice(&std::fs::read(home.data.join("day/work-2026-11-20.json")).unwrap())
            .unwrap();
    assert_eq!(handoff["wrapup"]["at"], "2026-11-20T12:00+00:00");
    let saved: serde_json::Value =
        serde_json::from_slice(&std::fs::read(home.data.join("day/loops.json")).unwrap()).unwrap();
    assert_eq!(saved["last"]["at"], "2026-11-20T12:00+00:00");
    assert_eq!(saved["catchup"]["status"], "done");
}

#[test]
fn day_loop_keeps_running_when_the_feed_has_no_sources() {
    strict(NOW);
    let mut home = prepare_setup(&PLAIN);
    native_watch_checkout(&mut home);
    restore(&home);
    let root = home.data.clone();
    let stop = std::thread::spawn(move || {
        let first = finish_test_watch_run(
            &root.join("day/loops.json"),
            1,
            "2026-11-19T09:00+00:00",
            || {
                std::fs::write(root.join("work/live/state.json"), r#"{"running":true}"#).unwrap();
            },
        );
        let second = finish_test_watch_run(
            &root.join("day/loops.json"),
            2,
            "2026-11-20T09:00+00:00",
            || {},
        );
        first && second
    });
    let got = observe_current(&home, &["day", "loop", "run"], &Side::Native);
    assert!(stop.join().unwrap());
    assert_eq!(got.code, Some(0), "{got:?}");
    assert_eq!(got.stdout, "watch loop ended after 2 pass(es)\n");
    assert!(home.data.join("work/live/cycles.jsonl").is_file());
    let saved: serde_json::Value =
        serde_json::from_slice(&std::fs::read(home.data.join("day/loops.json")).unwrap()).unwrap();
    assert_eq!(saved["ended"], "2026-11-20T09:00+00:00");
    assert_eq!(saved["passes"].as_array().unwrap().len(), 2);
    assert_eq!(
        got.events
            .iter()
            .filter(|row| row.contains("workday.loop"))
            .count(),
        2
    );
}

#[test]
fn an_optional_feed_error_does_not_stop_the_day_cycle() {
    strict(NOW);
    let mut home = prepare_setup(&PLAIN);
    native_watch_checkout(&mut home);
    restore(&home);
    let work = home.data.join("work");
    std::fs::create_dir_all(work.join("live")).unwrap();
    std::fs::write(work.join("live/state.json"), r#"{"running":true}"#).unwrap();
    std::fs::write(home.home.join("reply.json"), r#"{"ok":false}"#).unwrap();
    std::fs::write(work.join("live-sources.yaml"),
        "sources:\n- {name: chat, kind: chat, adapter: file, required: false, inbox: '~/reply.json'}\n").unwrap();
    std::fs::write(
        home.data.join("settings.yaml"),
        r#"timezone: Etc/UTC
work_steps:
  - step: /check-backend
    cycle: /bin/sh -c 'echo pass >> "$CAREERBREW_HOME/cycle-runs"'
"#,
    )
    .unwrap();
    let got = observe_current(&home, &["day", "loop", "pass", "--json"], &Side::Native);
    assert_eq!(got.code, Some(0), "{got:?}");
    let pass: Value = serde_json::from_str(&got.stdout).unwrap();
    assert_eq!(pass["live"]["status"], "ok");
    assert_eq!(pass["steps"][0]["result"], "ok", "{got:?}");
    assert_eq!(
        std::fs::read_to_string(home.data.join("cycle-runs")).unwrap(),
        "pass\n"
    );
    let feed: Value =
        serde_json::from_slice(&std::fs::read(work.join("live/cycles.jsonl")).unwrap()).unwrap();
    assert_eq!(feed["status"], "ok");
    assert_eq!(feed["degraded"], json!(["chat"]));
    assert!(
        feed["sources"]["chat"]["error"]
            .as_str()
            .unwrap()
            .contains("tool error"),
        "{feed}"
    );
    let saved: Value =
        serde_json::from_slice(&std::fs::read(home.data.join("day/loops.json")).unwrap()).unwrap();
    assert_eq!(saved["next_at"], pass["next_at"]);
    assert!(saved["next_at"].is_string());
}

#[cfg(debug_assertions)]
#[test]
fn day_loop_accepts_a_bare_work_end_hour_between_passes() -> std::io::Result<()> {
    strict(NOW);
    const STEPS: &str = r#"timezone: Etc/UTC
work_steps:
  - step: /check-backend
    cycle: /bin/sh -c 'echo pass >> "$CAREERBREW_HOME/cycle-runs"'
"#;
    let mut home = prepare_setup(&Setup {
        id: "resume-bare-hour",
        cli: &[],
        files: &[(".plaintext", ""), ("settings.yaml", STEPS)],
    });
    native_watch_checkout(&mut home);
    use careerbrew_vault::atomic::write_bytes;
    use std::io::{BufRead, BufReader, Write};
    use std::process::Stdio;

    with_env(&mut home, "CAREERBREW_TEST_OWNER", "1");
    with_env(&mut home, "CAREERBREW_TEST_WATCH_CLOCK", "step");
    let state = home.data.join("day/loops.json");
    for attempt in 1..=3 {
        restore(&home);
        mark_test_owner(&home.data);
        let mut child = native_command(&home, &["day", "loop", "run"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let mut input = child.stdin.take().unwrap();
        let start = std::time::Instant::now();
        let mut times = Vec::new();
        for date in ["2026-11-19", "2026-11-20"] {
            // A saved pass signals readiness. An early exit closes stdout.
            let event = lines.next().transpose()?;
            if event.as_deref() != Some("watch waiting") {
                drop(input);
                let exit = child.wait()?;
                panic!("run {attempt}, passes at {times:?}, got {event:?}, exit {exit}");
            }
            times.push(start.elapsed());
            let lock = careerbrew_vault::lock::lock_path(&state);
            let held = careerbrew_vault::lock::acquire_exact(&lock)?;
            let mut saved: Value = serde_json::from_slice(&std::fs::read(&state)?)?;
            assert_eq!(saved["passes"].as_array().unwrap().len(), times.len());
            if times.len() == 1 {
                let settings = format!("{STEPS}work_end: '18'\n");
                write_bytes(&home.data.join("settings.yaml"), settings.as_bytes())?;
            }
            saved["ended"] = format!("{date}T09:00+00:00").into();
            write_bytes(&state, saved.to_string().as_bytes())?;
            drop(held);
            input.write_all(b"+")?;
        }
        drop(input);
        let output = lines.collect::<std::io::Result<Vec<_>>>()?;
        let exit = child.wait()?.code();
        assert_eq!(exit, Some(0), "{attempt}: {times:?}, {output:?}");
        assert_eq!(output, ["watch loop ended after 2 pass(es)"]);
        let cycles = std::fs::read_to_string(home.data.join("cycle-runs"))?;
        assert_eq!(cycles, "pass\npass\n");
    }
    Ok(())
}

#[test]
fn day_loop_saves_the_cycle_across_a_change_to_a_dst_zone() {
    for (pin, receipt) in [
        ("2026-11-01T00:30:00", "2026-11-01T00:30-04:00"),
        ("2026-11-01T09:00:00", "2026-11-01T09:00-05:00"),
    ] {
        check_watch_zone_change(pin, receipt);
    }
}

fn check_watch_zone_change(pin: &str, receipt: &str) {
    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "clock-refusal-after-cycle",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("day/loops.json", r#"{"next_at":"2026-11-01T00:00"}"#),
        ],
    });
    with_env(&mut home, "CAREERBREW_NOW", pin);
    native_watch_checkout(&mut home);
    restore(&home);
    let step = r#"work_steps:
  - step: /move-zone
    cycle: /bin/sh -c 'echo once >> "$CAREERBREW_HOME/cycle-runs" && /bin/mv "$CAREERBREW_HOME/new-clock.yaml" "$CAREERBREW_HOME/settings.yaml"'
    watch: [file:~/synthetic-watch-input]
"#;
    std::fs::write(
        home.data.join("settings.yaml"),
        format!("timezone: Etc/UTC\n{step}"),
    )
    .unwrap();
    std::fs::write(
        home.data.join("new-clock.yaml"),
        format!("timezone: America/New_York\n{step}"),
    )
    .unwrap();
    let caught = observe_current(&home, &["day", "loop", "catch-up", "--json"], &Side::Native);
    assert_eq!(caught.code, Some(1), "{caught:?}");
    let caught: serde_json::Value = serde_json::from_str(&caught.stdout).unwrap();
    assert_eq!(caught["pass"]["steps"][0]["result"], "ok");
    assert_eq!(caught["pass"]["wrap_up"]["phase"], "work");
    let saved: serde_json::Value =
        serde_json::from_slice(&std::fs::read(home.data.join("day/loops.json")).unwrap()).unwrap();
    assert_eq!(saved["last"]["at"], receipt);
    assert!(saved["inputs"]["/move-zone"].is_string());
    assert_eq!(saved["catchup"]["status"], "done");
    assert_eq!(
        caught["pass"]["wrap_up"]["wrap_at"],
        "2026-11-01T17:00-05:00"
    );
    assert_eq!(
        caught["pass"]["wrap_up"]["end_at"],
        "2026-11-01T17:30-05:00"
    );
    with_env(&mut home, "CAREERBREW_NOW", receipt);
    let following = observe_current(&home, &["day", "loop", "pass"], &Side::Native);
    assert!(
        following.stdout.contains("/move-zone unchanged"),
        "{following:?}"
    );
    assert_eq!(
        std::fs::read_to_string(home.data.join("cycle-runs")).unwrap(),
        "once\n"
    );
}

#[test]
fn day_loop_runtime_failure_keeps_the_write_without_replaying_in_python() {
    strict(NOW);
    let home = prepare_setup(&PLAIN);
    restore(&home);
    std::fs::create_dir_all(home.data.join("day/.pm-sent-2026-11-19.lock")).unwrap();
    let got = observe_current(&home, &["day", "loop", "pass"], &Side::Console);
    assert_eq!(got.code, Some(2), "{got:?}");
    assert_eq!(
        got.stdout,
        "error: could not complete the native watch loop (breaks US-103)\n"
    );
    let saved: serde_json::Value =
        serde_json::from_slice(&std::fs::read(home.data.join("day/loops.json")).unwrap()).unwrap();
    assert_eq!(saved["loops"].as_array().unwrap().len(), 1);
    assert!(!got
        .events
        .iter()
        .any(|row| row.contains("cli.native_unsupported")));
}

/// A day record with `end.pm.updated_at` masked. That field is the minute the
/// day log was written, so the two sides of a comparison can differ in it. The
/// value must still match the log of the run that saved the record.
fn mask_log_time(record: &str, log: &std::path::Path) -> String {
    let day: serde_json::Value = serde_json::from_str(record).unwrap();
    let Some(end) = day.get("end") else {
        return record.to_owned();
    };
    let written: chrono::DateTime<chrono::Utc> =
        std::fs::metadata(log).unwrap().modified().unwrap().into();
    let written = written.format("%Y-%m-%dT%H:%M%:z").to_string();
    assert_eq!(end["pm"]["updated_at"], written);
    record.replace(&format!("\"{written}\""), "\"log mtime\"")
}

#[test]
fn day_records_of_logs_written_in_different_minutes_compare_equal() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("log.md");
    let file = std::fs::File::create(&log).unwrap();
    let masked = [
        (0, "1970-01-01T00:00+00:00"),
        (60, "1970-01-01T00:01+00:00"),
    ]
    .map(|(seconds, stamp)| {
        file.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(seconds))
            .unwrap();
        let record = format!(r#"{{"end":{{"pm":{{"updated_at":"{stamp}"}}}}}}"#);
        mask_log_time(&record, &log)
    });
    assert_eq!(masked[0], masked[1]);
}

fn assert_due_wrap(
    id: &'static str,
    cli: &'static [&'static [&'static str]],
    settings: &'static str,
    reminded: &str,
    ends: usize,
) {
    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id,
        cli,
        // A setup holds static text; these rows last as long as the test.
        files: Box::leak(Box::new([
            (".plaintext", ""),
            ("day/work-history.json", r#"{"days":{}}"#),
            ("settings.yaml", settings),
            (
                "day/work-2026-11-20.json",
                r#"{"wrap_control":{"at":"08:50"},"questions":[{"id":"q-one","step":"/review","text":"Check the synthetic result"}],"handled":{"pr:demo/sample#1":"/review"}}"#,
            ),
            (
                "work/sessions.json",
                r#"{"claims":[],"sessions":[{"id":"agent1","project":"demo","day":"2026-11-20","started":"2026-11-20T08:00:00+00:00","ended":""}]}"#,
            ),
            (
                "day/handoff-2026-11-20.json",
                r#"{"items":[{"id":"h-example","section":"waiting","text":"Keep the synthetic item"}]}"#,
            ),
        ])),
    });
    with_env(&mut home, "CAREERBREW_NATIVE_PYTHON", "/nonexistent");
    with_env(&mut home, "CAREERBREW_NOTIFY", "on");
    fake_tools(&mut home, &[("terminal-notifier", "exit 0")]);
    let record = |file: &str| std::fs::read_to_string(home.data.join(file)).unwrap();
    let measure = |side| {
        restore(&home);
        let pass = |started| {
            let got = observe_current(&home, &["day", "loop", "pass", "--json"], &side);
            // No live sources are configured, so the pass reports failed
            // feed health even though the clock transition succeeds.
            assert_eq!(got.code, Some(1), "{got:?}");
            let output: serde_json::Value = serde_json::from_str(&got.stdout).unwrap();
            assert_eq!(output["live"]["status"], "failed");
            assert_eq!(output["wrap_up"]["started"], started);
            let events: Vec<_> = got
                .events
                .into_iter()
                .filter(|row| row.contains("workday.end"))
                .collect();
            (output["wrap_up"].clone(), events)
        };
        let (first, once) = pass(true);
        assert_eq!(once.len(), ends);
        assert_eq!(first["reminded"], reminded);
        assert_eq!(first["sessions"], serde_json::json!(["agent1"]));
        assert_eq!(
            first["handoff"],
            serde_json::json!({"prs": 1, "questions": 1, "other": 1})
        );
        let mut saved = [
            "day/work-2026-11-20.json",
            "day/handoff-2026-11-20.json",
            "work/sessions.json",
        ]
        .map(record);
        // Only native stamps the schema version and write time (#1).
        let day_record = before_schema(&mask_log_time(
            &saved[0],
            &home.data.join("day/log-2026-11-20.md"),
        ));
        let (repeat, events) = pass(false);
        assert_eq!(once, events);
        assert_eq!(
            saved,
            [
                "day/work-2026-11-20.json",
                "day/handoff-2026-11-20.json",
                "work/sessions.json"
            ]
            .map(record)
        );
        saved[0] = day_record;
        (first, repeat, saved, once)
    };
    let want = python_side(&home, &["day", "loop", "pass", "--json"], || {
        json!(measure(Side::Python))
    });
    assert_eq!(json!(measure(Side::Native)), want);
}

#[test]
fn day_loop_writes_a_due_handoff_once_with_reminders_off() {
    assert_due_wrap(
        "due-native-wrap",
        &[],
        "timezone: Etc/UTC\nnotify_events: false\n",
        "off",
        1,
    );
}

#[test]
fn day_loop_wraps_and_ends_on_a_first_pass_after_the_end_time() {
    // The saved wrap time is 08:50, so five minutes of wrap end at 08:55.
    assert_due_wrap(
        "due-ended-wrap",
        &[],
        "timezone: Etc/UTC\nfeed_tool_sources: ['mcp__chat__*=chat']\nlive_source_max_age_minutes: 10080\nnotify_events: false\nrun_pages: false\nwork_wrap_minutes: 5\n",
        "off",
        2,
    );
}

#[test]
fn day_loop_reminds_once_when_a_due_wrap_has_reminders_on() {
    assert_due_wrap(
        "due-reminded-wrap",
        &[],
        "timezone: Etc/UTC\nnotify_events: true\nnotify_backend: terminal-notifier\nnotify_quiet_hours: ''\n",
        "sent",
        1,
    );
}

#[test]
fn day_loop_wraps_with_team_work_hours() {
    assert_due_wrap(
        "due-team-wrap",
        &[&["plugin", "add", "tests/fixtures/plugin-1249-team"]],
        "timezone: Etc/UTC\nnotify_events: false\nselected_team: sample\n",
        "off",
        1,
    );
}

#[test]
fn day_loop_runs_a_review_ask_step_like_python() {
    strict(NOW);
    const INVENTORY: &str = r#"{"complete":true,"pull_requests":[{"url":"https://github.com/Synthetic/demo/pull/7","owned":true,"open":true,"draft":false,"checks_green":true,"mergeable":true,"threads_resolved":true,"reviewer_requested":false,"review_submitted":false},{"url":"https://github.com/synthetic/demo/pull/8","owned":true,"open":true,"draft":true}]}"#;
    let mut home = prepare_setup(&Setup {
        id: "review-ask-pass",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "settings.yaml",
                "timezone: Etc/UTC\nnotify_events: false\nwork_steps:\n  - step: /review\n    review_ask_cycle: /bin/sh -c 'cat \"$CAREERBREW_HOME/inventory.json\"'\n  - step: /broken\n    review_ask_cycle: /bin/false\n",
            ),
            ("inventory.json", INVENTORY),
        ],
    });
    with_env(&mut home, "CAREERBREW_NATIVE_PYTHON", "/nonexistent");
    let measure = |side| {
        restore(&home);
        let got = observe_current(&home, &["day", "loop", "pass", "--json"], &side);
        let output: serde_json::Value = serde_json::from_str(&got.stdout).unwrap();
        let day = std::fs::read_to_string(home.data.join("day/work-2026-11-20.json")).unwrap();
        let day: serde_json::Value = serde_json::from_str(&day).unwrap();
        (got.code, output["steps"].clone(), day["questions"].clone())
    };
    let want = python_side(&home, &["day", "loop", "pass", "--json"], || {
        json!(measure(Side::Python))
    });
    assert_eq!(json!(measure(Side::Native)), want);
}

// Queue both commands behind the day lock, with the owner first.
#[cfg(target_os = "linux")]
#[test]
fn owner_wins_the_clock_end_race() {
    use std::{fs, process::Stdio};
    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "owner-before-clock",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n"),
            (
                "day/work-2026-11-20.json",
                r#"{"wrap_control":{"at":"08:25"},"wrapup":{"at":"2026-11-20T08:25+00:00","reminded":"off"},"rows":[],"handled":{}}"#,
            ),
            ("work/live/state.json", r#"{"running":true}"#),
        ],
    });
    with_env(&mut home, "CAREERBREW_NATIVE_PYTHON", "/nonexistent");
    let mut owner_first = 0;
    for _ in 0..20 {
        restore(&home);
        // A busy cycle is skipped. An unconfigured feed would exit 1.
        let cycle = fs::File::create(home.data.join("work/live/.cycle.lock")).unwrap();
        cycle.lock().unwrap();
        let lock = home.data.join("day/.work-2026-11-20.json.lock");
        let day = fs::File::create(&lock).unwrap();
        day.lock().unwrap();
        let queue = |args: &[&str]| {
            let mut child = native_command(&home, args)
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            if !waiting_on_lock(&child, &lock) {
                let _ = child.kill();
                panic!(
                    "{args:?} did not open the day lock: {:?}",
                    child.wait_with_output().unwrap()
                );
            }
            child
        };
        // The watcher has read the unended record when it opens the lock
        // for its wrap check. Its clock claim comes after that check.
        let owner = queue(&["day", "end"]);
        let watcher = queue(&["day", "loop", "pass", "--json"]);
        drop(day);
        let owner = owner.wait_with_output().unwrap();
        let watcher = watcher.wait_with_output().unwrap();
        assert_eq!(owner.status.code(), Some(0), "{owner:?}");
        assert_eq!(watcher.status.code(), Some(0), "{watcher:?}");
        let pass: Value = serde_json::from_slice(&watcher.stdout).unwrap();
        assert_eq!(pass["wrap_up"]["ended"], true);
        let record: Value =
            serde_json::from_slice(&fs::read(home.data.join("day/work-2026-11-20.json")).unwrap())
                .unwrap();
        // A file lock keeps no order, so the watcher can pass the owner. Then
        // the clock ends the day, and the owner reads that nothing changed.
        let said = String::from_utf8_lossy(&owner.stdout);
        let passed = said.contains("already ended at");
        let by = if passed { "clock" } else { "owner" };
        assert_eq!(record["end"]["by"], by, "{said}");
        owner_first += usize::from(!passed);
        let events = fs::read_to_string(home.data.join("logs/events.jsonl")).unwrap();
        assert_eq!(
            events
                .lines()
                .filter(|line| line.contains("workday.end"))
                .count(),
            1
        );
    }
    assert!(owner_first > 0, "the owner never ended the day first");
}

#[test]
fn day_loop_ends_a_wrapped_day_by_clock() {
    assert_clock_end(ClockEndHome::Empty);
}

#[test]
fn day_loop_ends_a_wrapped_day_with_a_running_watcher() {
    assert_clock_end(ClockEndHome::RunningWatcher);
}

#[test]
fn day_loop_ends_a_wrapped_day_while_the_live_feed_runs() {
    assert_clock_end(ClockEndHome::RunningFeed);
}

#[test]
fn day_loop_ends_a_wrapped_day_with_a_configured_cycle() {
    assert_clock_end(ClockEndHome::ConfiguredCycle);
}

#[test]
fn day_loop_ends_a_wrapped_day_with_a_growth_goal() {
    assert_clock_end(ClockEndHome::GrowGoal);
}

const GROW_GOAL: &str = "queue:\n- id: loop\n  kind: interview\n  title: Practice the loop\n  date: '2026-11-30'\n  company: Example Widgets\n  topics: []\n  minutes_per_day: 30\n- id: g1\n  kind: grow\n  title: Grow into AI engineering\n  topics: [ai engineering]\n  minutes_per_day: 30\n  set_at: '2026-10-01T09:00:00+00:00'\n";
const GROW_TASKS: &str = "tasks:\n- {id: t001, title: Add LLM timeouts and retries, status: done, actual_h: 1.0, done_at: '2026-11-20T08:00:00'}\n- {id: t002, title: Fix the login redirect, status: done, actual_h: 3.0, done_at: '2026-11-20T08:00:00'}\n- {id: t003, title: Add vector search to the docs, status: open, estimate_h: 2.0, due: '2026-11-20'}\n";

/// A record the counts cannot read stops the end while nothing has changed.
#[test]
fn day_end_with_a_damaged_growth_record_writes_nothing() {
    strict(NOW);
    for (id, damaged) in [
        ("end-damaged-goals", "goals.yaml"),
        ("end-damaged-tasks", "work/tasks.yaml"),
        ("end-damaged-days", "growth/days.jsonl"),
    ] {
        let home = prepare_setup(&Setup {
            id,
            cli: &[],
            files: &[
                (".plaintext", ""),
                ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n"),
                ("goals.yaml", GROW_GOAL),
                ("work/tasks.yaml", GROW_TASKS),
            ],
        });
        let path = home._dir.path().join("snap/data").join(damaged);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        // Not UTF-8, so neither program can read it as text.
        std::fs::write(&path, b"queue: [unclosed\n\xff\xfe\n").unwrap();
        restore(&home);
        assert_refused(&home, &["day", "end"], id);
        assert!(!home.data.join("day/work-2026-11-20.json").exists(), "{id}");
    }
}

/// The first end and a repeated one both save the day's growth counts.
#[derive(PartialEq)]
enum ClockEndHome {
    GrowGoal,
    Empty,
    RunningWatcher,
    RunningFeed,
    ConfiguredCycle,
}

/// A stand-in watcher loop: it holds the loop file's lock and ends on SIGTERM.
fn watcher_loop(data: &std::path::Path) -> (std::fs::File, std::process::Child) {
    use std::io::{BufRead, Write};
    let mut child = std::process::Command::new("/bin/sh")
        .args(["-c", "trap 'exit 0' TERM; echo ready; read x; exit 3"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut ready = String::new();
    std::io::BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut ready)
        .unwrap();
    assert_eq!(ready, "ready\n");
    let mut lock = std::fs::File::create(data.join("day/watch.loop.lock")).unwrap();
    write!(lock, "{}", child.id()).unwrap();
    lock.lock().unwrap();
    (lock, child)
}

/// The loop got SIGTERM. Without one it ends on the closed input with 3.
fn assert_signalled((lock, mut child): (std::fs::File, std::process::Child)) {
    drop(child.stdin.take());
    assert_eq!(child.wait().unwrap().code(), Some(0));
    drop(lock);
}

fn assert_clock_end(fixture: ClockEndHome) {
    strict(NOW);
    let watcher_running = fixture == ClockEndHome::RunningWatcher;
    let mut home = prepare_setup(&Setup {
        id: "due-native-end",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n"),
            (
                "day/work-2026-11-20.json",
                r#"{"wrap_control":{"at":"08:25"},"wrapup":{"at":"2026-11-20T08:25+00:00","reminded":"off"},"rows":[],"handled":{}}"#,
            ),
        ],
    });
    match fixture {
        ClockEndHome::Empty | ClockEndHome::RunningWatcher => {
            with_env(&mut home, "CAREERBREW_NATIVE_PYTHON", "/nonexistent")
        }
        ClockEndHome::GrowGoal => {
            with_env(&mut home, "CAREERBREW_NATIVE_PYTHON", "/nonexistent");
            with_env(&mut home, "CAREERBREW_NATIVE_BIN", BIN);
            let data = home._dir.path().join("snap/data");
            std::fs::create_dir_all(data.join("work")).unwrap();
            std::fs::write(data.join("goals.yaml"), GROW_GOAL).unwrap();
            std::fs::write(data.join("work/tasks.yaml"), GROW_TASKS).unwrap();
        }
        ClockEndHome::RunningFeed => {}
        ClockEndHome::ConfiguredCycle => {
            // Both the cycle and the end run without a checkout Python.
            with_env(&mut home, "CAREERBREW_NATIVE_PYTHON", "/nonexistent");
            std::fs::write(
                home._dir.path().join("snap/data/settings.yaml"),
                "timezone: Etc/UTC\nrun_pages: false\nwork_end: '09:00'\nwork_steps:\n- step: /synthetic-cycle\n  cycle: /usr/bin/true\n",
            )
            .unwrap();
        }
    }
    if fixture == ClockEndHome::RunningFeed {
        let work = home._dir.path().join("snap/data/work");
        std::fs::create_dir_all(work.join("live")).unwrap();
        std::fs::write(
            work.join("live-sources.yaml"),
            "sources:\n- name: chat\n  kind: chat\n  adapter: file\n  inbox: /nonexistent/synthetic-inbox.json\n",
        )
        .unwrap();
        std::fs::write(
            work.join("live/state.json"),
            r#"{"running":true,"cycles":0,"cursors":{},"seen":{}}"#,
        )
        .unwrap();
        with_env(&mut home, "CAREERBREW_NATIVE_PYTHON", "/nonexistent");
    }
    let measure = |side| {
        restore(&home);
        let watch_state = home.data.join("day/watch.json");
        let looping = watcher_running.then(|| watcher_loop(&home.data));
        let watcher = watcher_running.then(|| {
            // An older watcher holds the lifetime lock and reads the stop
            // state. Stand in for that watcher without signalling a process.
            let lock = std::fs::File::create(home.data.join("day/watch.lock")).unwrap();
            lock.lock().unwrap();
            std::fs::write(&watch_state, r#"{"state":"on"}"#).unwrap();
            let state = watch_state.clone();
            std::thread::spawn(move || {
                let _lock = lock;
                let timeout = std::time::Instant::now() + std::time::Duration::from_secs(5);
                while std::time::Instant::now() < timeout {
                    let saved = std::fs::read_to_string(&state).unwrap();
                    let row: serde_json::Value = serde_json::from_str(&saved).unwrap();
                    if row["state"] == "off" {
                        return true;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                false
            })
        });
        let args = &["day", "loop", "pass", "--json"];
        let got = observe_current(&home, args, &side);
        let stopped = watcher.map(|handle| handle.join().unwrap());
        assert_eq!(stopped, watcher_running.then_some(true));
        if let Some(looping) = looping {
            assert_signalled(looping);
        }
        let output: serde_json::Value =
            serde_json::from_str(&got.stdout).unwrap_or_else(|error| panic!("{error}: {got:?}"));
        // A running feed reports what its cycle found; a stopped one is failed.
        if fixture != ClockEndHome::RunningFeed {
            assert_eq!(got.code, Some(1), "{got:?}");
            assert_eq!(output["live"]["status"], "failed");
        }
        if fixture == ClockEndHome::ConfiguredCycle {
            assert_eq!(output["steps"][0]["result"], "ok", "{got:?}");
        }
        assert_eq!(output["wrap_up"]["ended"], true, "{got:?}");
        let path = home.data.join("day/work-2026-11-20.json");
        let saved = |name| std::fs::read_to_string(home.data.join(name)).unwrap();
        let first = std::fs::read_to_string(&path).unwrap();
        let log = home.data.join("day/log-2026-11-20.md");
        let day: serde_json::Value =
            serde_json::from_str(&before_schema(&mask_log_time(&first, &log))).unwrap();
        assert_eq!(day["end"]["by"], "clock");
        assert_eq!(day["end"]["pm"]["updated_at"], "log mtime");
        let loops: serde_json::Value = serde_json::from_str(&saved("day/loops.json")).unwrap();
        assert_eq!(loops["ended"], "2026-11-20T09:00+00:00");
        assert_eq!(loops["passes"].as_array().unwrap().len(), 1);
        if watcher_running {
            let watcher = loops["loops"]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row["kind"] == "day-watcher")
                .unwrap();
            assert_eq!(watcher["stopped"], "2026-11-20T09:00+00:00");
        }
        let feed = (fixture == ClockEndHome::RunningFeed).then(|| {
            let state: serde_json::Value =
                serde_json::from_str(&saved("work/live/state.json")).unwrap();
            assert_eq!(state["running"], false);
            (
                got.code,
                output["live"]["status"].clone(),
                state["cycles"].clone(),
            )
        });
        let growth = std::fs::read_to_string(home.data.join("growth/days.jsonl")).ok();
        assert_eq!(growth.is_some(), fixture == ClockEndHome::GrowGoal);
        let repeat = observe_current(&home, args, &side);
        let events: Vec<_> = repeat
            .events
            .into_iter()
            .filter(|row| row.contains("workday.end"))
            .collect();
        assert_eq!(events.len(), 1);
        assert_eq!(std::fs::read_to_string(path).unwrap(), first);
        (
            day,
            saved("day/handoff-2026-11-20.json"),
            saved("day/log-2026-11-20.md"),
            output["wrap_up"].clone(),
            events,
            watcher_running.then(|| std::fs::read_to_string(watch_state).unwrap()),
            feed,
            growth,
        )
    };
    if fixture == ClockEndHome::ConfiguredCycle {
        measure(Side::Native);
        return;
    }
    let mut want = python_side(&home, &["day", "loop", "pass", "--json"], || {
        json!(measure(Side::Python))
    });
    if fixture == ClockEndHome::GrowGoal {
        // Intentional difference #3337: the fourth item in the growth
        // day's plan is now the first work task.
        want[2] = json!(want[2].as_str().unwrap().replace(
            "This week: Flashcards: due reviews, then new cards (system design, behavioural)",
            "This week: Add vector search to the docs",
        ));
    }
    assert_eq!(json!(measure(Side::Native)), want);
}

#[test]
fn a_running_feed_without_sources_produces_a_native_pass_result() {
    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "running-feed-no-sources",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("work/live/state.json", r#"{"running":true}"#),
        ],
    });
    native_watch_checkout(&mut home);
    let got = observe(&home, &["day", "loop", "pass", "--json"], &Side::Native);
    assert_eq!(got.code, Some(1), "{got:?}");
    let pass: serde_json::Value = serde_json::from_str(&got.stdout).unwrap();
    assert_eq!(pass["live"]["status"], "failed");
    assert!(home.data.join("work/live/cycles.jsonl").is_file());
}

/// The end-of-day check refreshes a device sign-in before it can read the
/// draft, so from there the run must finish or stop, never hand over.
#[test]
fn a_late_pass_that_refreshed_a_sign_in_never_hands_over() {
    strict(NOW);
    for (id, title, served) in [
        ("late-latin-draft", "Caf\u{e9} menu", true),
        ("late-symbol-draft", "\u{2705} done", true),
        ("late-mark-draft", "\u{2714}\u{fe0f} #12", true),
        ("late-mark-ref-draft", "Checked \u{2714}\u{fe0f}#12", true),
        (
            "late-cyrillic-draft",
            "\u{41c}\u{435}\u{43d}\u{44e} #12",
            true,
        ),
        ("late-chinese-draft", "\u{83dc}\u{5355}#12", true),
        ("late-control-draft", "Tea \u{7} menu", false),
    ] {
        let row = serde_json::json!({
            "at": "2026-11-20T08:00:00+00:00",
            "id": "a",
            "kind": "pr",
            "repo": "synthetic/demo",
            "title": title,
            "url": "https://git.example.com/synthetic/demo/pull/1",
        });
        let row = format!("{row}\n");
        let files = [
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n"),
            ("day/work-2026-11-20.json", r#"{"wrap_control":{"at":"08:25"}}"#),
            ("day/2026-11-20.jsonl", row.leak() as &str),
            (
                "work/connectors.yaml",
                "connectors:\n- {kind: outlook, auth: device, client_id: synthetic, token: 'env:CB_SYNTH_REFRESH'}\n",
            ),
        ];
        let mut home = prepare_setup(&Setup {
            id,
            cli: &[],
            files: Box::leak(Box::new(files)),
        });
        let fixtures = home._dir.path().join("http");
        for (host, file, body) in [
            (
                "login.microsoftonline.com",
                "organizations_oauth2_v2.0_token.json",
                r#"{"access_token":"synthetic","refresh_token":"synthetic","expires_in":3600}"#,
            ),
            (
                "graph.microsoft.com",
                "v1.0_me_calendarView.json",
                r#"{"value":[]}"#,
            ),
        ] {
            let folder = fixtures.join(host);
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join(file), body).unwrap();
        }
        with_env(
            &mut home,
            "CAREERBREW_HTTP_FIXTURES",
            fixtures.to_str().unwrap(),
        );
        with_env(&mut home, "CB_SYNTH_REFRESH", "synthetic");
        for action in ["pass", "catch-up"] {
            let args = &["day", "loop", action];
            if !served {
                // Native cannot save this draft, so it hands over before the sign-in refresh.
                let got = observe(&home, args, &Side::Native);
                assert_eq!(got.code, Some(64), "{action}: {got:?}");
                assert!(got.stdout.is_empty(), "{action}: {got:?}");
                assert!(got.events.is_empty(), "{action}: {got:?}");
                let day = std::fs::read_to_string(home.data.join("day/work-2026-11-20.json"));
                assert_eq!(day.unwrap(), files[2].1, "{action}: {got:?}");
                assert!(!home.data.join("day/log-2026-11-20.md").exists());
                continue;
            }
            let measure = |side| {
                let got = observe(&home, args, &side);
                let saved = |name| std::fs::read_to_string(home.data.join(name)).unwrap();
                let day: serde_json::Value =
                    serde_json::from_str(&saved("day/work-2026-11-20.json")).unwrap();
                assert_eq!(day["end"]["by"], "clock", "{action}: {got:?}");
                let mut pm = day["end"]["pm"].clone();
                // The time the log file was written.
                pm["updated_at"] = "log mtime".into();
                let log = saved("day/log-2026-11-20.md");
                (got.code, pm, log, saved("day/handoff-2026-11-20.json"))
            };
            let want = python_side(&home, args, || json!(measure(Side::Python)));
            assert_eq!(json!(measure(Side::Native)), want, "{action}");
        }
    }
}

/// No settings file: the first pass after the end time wraps and ends.
#[test]
fn day_loop_ends_a_due_day_with_default_settings_like_python() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "due-default-end",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "day/work-2026-11-20.json",
                r#"{"wrap_control":{"at":"08:25"}}"#,
            ),
        ],
    });
    for action in ["pass", "catch-up"] {
        let measure = |side| {
            let got = observe(&home, &["day", "loop", action], &side);
            let saved = |name| std::fs::read_to_string(home.data.join(name)).unwrap();
            let mut day: serde_json::Value =
                serde_json::from_str(&before_schema(&saved("day/work-2026-11-20.json"))).unwrap();
            assert_eq!(day["end"]["by"], "clock", "{action}: {got:?}");
            // The time the log file was written.
            day["end"]["pm"]["updated_at"] = "log mtime".into();
            // The page path holds the random folder of this home.
            let root = home._dir.path().to_str().unwrap();
            let page = day["end"]["page"].as_str().unwrap().replace(root, "<root>");
            day["end"]["page"] = page.into();
            (
                got.code,
                day,
                saved("day/handoff-2026-11-20.json"),
                saved("day/log-2026-11-20.md"),
            )
        };
        let want = python_side(&home, &["day", "loop", action], || {
            json!(measure(Side::Python))
        });
        assert_eq!(json!(measure(Side::Native)), want, "{action}");
    }
}

#[test]
fn day_loop_names_a_damaged_record_and_another_home_before_writing() {
    strict(NOW);
    const DAMAGED: Setup = Setup {
        id: "damaged-passes",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("day/loops.json", r#"{"passes":["x"]}"#),
        ],
    };
    const NAMED: Setup = Setup {
        id: "named-home-watch",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "settings.yaml",
                "work_steps:\n  - step: /watched\n    cycle: /bin/true\n    watch: ['file:~example/input']\n",
            ),
        ],
    };
    for (setup, said) in [(&DAMAGED, "day/loops.json"), (&NAMED, "another account")] {
        let got = observe(
            &prepare_setup(setup),
            &["day", "loop", "pass"],
            &Side::Native,
        );
        assert_eq!(got.code, Some(2), "{got:?}");
        assert!(got.stdout.contains(said), "{got:?}");
    }
}

#[test]
fn day_loop_busy_pass_matches_python() {
    strict(NOW);
    let home = prepare_setup(&PLAIN);
    for args in [
        &["day", "loop", "pass"][..],
        &["day", "loop", "pass", "--json"],
    ] {
        let busy = |side| {
            restore(&home);
            let _holder = careerbrew_workexec::watch::try_pass_lock(&home.data)
                .unwrap()
                .unwrap();
            oracle::result(&observe_current(&home, args, &side))
        };
        let expected = python_side(&home, args, || json!(busy(Side::Python)));
        assert_eq!(expected["code"], 0);
        assert!(expected["stdout"].as_str().unwrap().contains("skipped"));
        assert_eq!(busy(Side::Native), expected);
        assert_eq!(busy(Side::Console), expected);
    }
}

#[test]
fn day_loop_busy_pass_matches_python_with_a_plugin_grant() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "busy-loop-plugin-grant",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-1249-team"]],
        files: &[(".plaintext", "")],
    });
    let manifest = home
        ._dir
        .path()
        .join("snap/data/plugins/demo-team/careerbrew-plugin.yaml");
    let existing = std::fs::read_to_string(&manifest).unwrap();
    std::fs::write(
        manifest,
        format!("{existing}\npolicy:\n  agent_may_read_business: true\n"),
    )
    .unwrap();
    let args = ["day", "loop", "pass", "--json"];
    let busy = |side| {
        restore(&home);
        let _holder = careerbrew_workexec::watch::try_pass_lock(&home.data)
            .unwrap()
            .unwrap();
        oracle::result(&observe_current(&home, &args, &side))
    };
    let expected = python_side(&home, &args, || json!(busy(Side::Python)));
    assert!(expected["stdout"].as_str().unwrap().contains("skipped"));
    assert_eq!(busy(Side::Native), expected);
    assert_eq!(busy(Side::Console), expected);
}

#[test]
fn day_loop_control_matches_python_with_pasted_inputs_and_utc_stamps() {
    strict(NOW);
    let home = prepare_setup(&ODD_LOOP);
    for args in [
        &["day", "loop", "status"][..],
        &["day", "loop", "status", "--json"],
        &["day", "loop", "add", "--kind", "agent", "--id", "it's"],
        &[
            "day",
            "loop",
            "add",
            "--kind",
            "agent",
            "--id",
            "tool-1\n",
            "--step",
            "\t/review\t",
        ],
        &[
            "day", "loop", "add", "--kind", "agent", "--id", "ok", "--step", "café",
        ],
        &["day", "loop", "stop", "--id", "it's"],
        &["day", "loop", "stop", "--id", "c1"],
    ] {
        assert_same(&home, args, true, "day.loop control");
    }
}

#[test]
fn day_loop_leaves_records_untouched_when_a_lock_path_is_blocked() {
    strict(NOW);
    let home = prepare_setup(&LOOPS);
    for (lock, args) in [
        (
            "day/.loops.json.lock",
            &["day", "loop", "add", "--kind", "cron", "--id", "c2"][..],
        ),
        (
            "day/.loops.json.lock",
            &["day", "loop", "stop", "--id", "c1"],
        ),
        ("day/.loop.lock", &["day", "loop", "pass"]),
    ] {
        restore(&home);
        std::fs::create_dir(home.data.join(lock)).unwrap();
        let mut before = Vec::new();
        walk(&home.data, &home.data, &mut before);
        before.sort();
        let got = observe_current(&home, args, &Side::Native);
        assert_eq!(got.code, Some(2), "{got:?}");
        assert!(got.stdout.contains("lock is blocked"), "{got:?}");
        assert_eq!(got.files, before);
    }
}

#[test]
fn day_loop_refuses_what_it_cannot_match() {
    strict(NOW);
    let home = prepare_setup(&REDACTION);
    refuses(&home, &["day", "loop", "status"], "day.loop");
    refuses(
        &home,
        &["day", "loop", "add", "--kind", "cron", "--id", "c2"],
        "day.loop",
    );
    let damaged = prepare_setup(&BAD_LOOPS);
    for args in [
        &["day", "loop", "status"][..],
        &["day", "loop", "add", "--kind", "cron", "--id", "c2"],
    ] {
        let got = observe(&damaged, args, &Side::Native);
        assert_eq!(got.code, Some(2), "{got:?}");
        assert!(
            got.stdout
                .contains("saved loop records are invalid; repair the loop store"),
            "{got:?}"
        );
        assert_eq!(
            std::fs::read_to_string(damaged.data.join("day/loops.json")).unwrap(),
            r#"{"loops": {}}"#
        );
    }
}

#[test]
fn day_history_matches_python() {
    strict(NOW);
    let label = "day.history";
    for setup in [
        &PLAIN,
        &HISTORY,
        &SIGNED_IN,
        &HISTORY_PROJECTS,
        &HISTORY_STEPS,
    ] {
        let home = prepare_setup(setup);
        for args in [
            &["day", "history"][..],
            &["day", "history", "--json"],
            &["day", "history", "--days", "2"],
            &["day", "history", "--days", "1", "--json"],
            &["day", "history", "--days", "120"],
        ] {
            assert_same(&home, args, true, label);
        }
    }
}

/// A home in daily use (#1995): the files of other features change nothing.
#[test]
fn day_history_serves_the_used_home() {
    strict("2026-12-03T10:00:00+00:00");
    let home = prepare_setup(&USED);
    used::fill(&home);
    keep(&home);
    for args in [&["day", "history"][..], &["day", "history", "--json"]] {
        assert_same(&home, args, true, "day.history used");
    }
}

#[test]
fn day_history_refuses_what_it_cannot_match() {
    strict(NOW);
    for setup in [&HISTORY_BOOL, &REDACTION] {
        let home = prepare_setup(setup);
        refuses(&home, &["day", "history"], "day.history");
    }
    let home = prepare_setup(&HISTORY);
    // `_history_days` refuses these while parsing: argparse's usage error.
    for days in ["0", "121", "+3", "x"] {
        let args = ["day", "history", "--days", days];
        assert_same(&home, &args, true, "day.history");
    }
}

/// Negative control: adding a loop and reading the empty status differ in
/// output and in the files they leave.
#[test]
fn the_loop_comparison_detects_a_planted_difference() {
    strict(NOW);
    let home = prepare_setup(&PLAIN);
    let added = observe(
        &home,
        &["day", "loop", "add", "--kind", "cron", "--id", "c1"],
        &Side::Native,
    );
    let status = observe(&home, &["day", "loop", "status"], &Side::Python);
    assert_ne!(added, status);
    let short = observe(
        &prepare_setup(&HISTORY),
        &["day", "history", "--days", "1"],
        &Side::Native,
    );
    let long = observe(&prepare_setup(&HISTORY), &["day", "history"], &Side::Python);
    assert_ne!(short.stdout, long.stdout);
}

// ---------- work promise done, dropped and step ----------

/// `work/projects.yaml` as `store.write_yaml` writes it: an open promise
/// with a link, one with a step, a removal mark and an old `closed` key, a
/// closed one, and a plain project.
const PROJECTS_YAML: &str = "projects:\n  promise-aaaa1111:\n    incarnation_id: '00000000000000000000000000000000'\n    created_at: '2026-11-19T10:00:00+00:00'\n    memory: ''\n    stale_after_days: 14\n    sources:\n    - kind: url\n      ref: https://example.com/t/1\n      checked_at: null\n      status: ''\n      reference: true\n    tasks: []\n    kind: promise\n    title: Send the synthetic report\n    promise:\n      event: ''\n      to: Sam\n      due: '2026-11-21'\n      made_at: '2026-11-19T10:00:00+00:00'\n      steps: {}\n  promise-bbbb2222:\n    incarnation_id: '11111111111111111111111111111111'\n    created_at: '2026-11-18T10:00:00+00:00'\n    memory: ''\n    stale_after_days: 14\n    sources: []\n    tasks: []\n    kind: promise\n    title: Review the synthetic plan\n    promise:\n      event: ev1\n      to: ''\n      due: ''\n      made_at: '2026-11-18T10:00:00+00:00'\n      steps:\n        research: '2026-11-18T11:00:00+00:00'\n      pm_removed: '2026-11-19'\n      closed: x\n    updates:\n    - at: '2026-11-18T11:00:00+00:00'\n      kind: project\n      text: 'research: looked'\n  promise-cccc3333:\n    incarnation_id: '22222222222222222222222222222222'\n    created_at: '2026-11-17T10:00:00+00:00'\n    memory: ''\n    stale_after_days: 14\n    sources: []\n    tasks: []\n    kind: promise\n    title: Closed one\n    promise:\n      event: ''\n      to: ''\n      due: ''\n      made_at: '2026-11-17T10:00:00+00:00'\n      steps: {}\n      closed: done\n    archived_at: '2026-11-18T10:00:00+00:00'\n  synthetic-proj:\n    incarnation_id: '33333333333333333333333333333333'\n    created_at: '2026-11-17T10:00:00+00:00'\n    memory: ''\n    stale_after_days: 14\n    sources: []\n    tasks: []\n";

const PROMISES: Setup = Setup {
    id: "promises",
    cli: &[],
    files: &[(".plaintext", ""), ("work/projects.yaml", PROJECTS_YAML)],
};

#[test]
fn saved_promise_text_with_punctuation_matches_python() {
    strict(NOW);
    let home = prepare_setup(&PROMISES);
    let projects = PROJECTS_YAML.replace("Send the synthetic report", "Send the report & notes!");
    std::fs::write(
        home._dir.path().join("snap/data/work/projects.yaml"),
        projects,
    )
    .unwrap();
    for args in [
        &["work", "promise", "done", "promise-aaaa1111"][..],
        &["day", "handoff", "done", "promise-aaaa1111"],
    ] {
        assert_same(&home, args, true, "punctuation in a saved promise title");
    }
}

const PROMISES_REDACTION: Setup = Setup {
    id: "promises-redaction",
    cli: &[],
    files: &[
        (".plaintext", ""),
        ODD_PROFILE,
        ("work/projects.yaml", PROJECTS_YAML),
    ],
};

/// Records in flow style: not what `safe_dump` writes back.
const PROMISES_FLOW: Setup = Setup {
    id: "promises-flow",
    cli: &[],
    files: &[
        (".plaintext", ""),
        (
            "work/projects.yaml",
            "{projects: {promise-aaaa1111: {kind: promise, title: x, promise: {steps: {}}}}}\n",
        ),
    ],
};

/// No `.plaintext` marker: every write is sealed and differs.
const PROMISES_SEALED: Setup = Setup {
    id: "promises-sealed",
    cli: &[],
    files: &[("work/projects.yaml", PROJECTS_YAML)],
};

#[test]
fn work_promise_done_and_dropped_match_python() {
    strict(NOW);
    for label in ["work.promise.done", "work.promise.dropped"] {
        let verb = label.rsplit('.').next().unwrap();
        let home = prepare_setup(&PROMISES);
        for name in [
            "promise-aaaa1111",
            "promise-bbbb2222",
            "promise-cccc3333",
            "promise-missing",
            "synthetic-proj",
        ] {
            assert_same(&home, &["work", "promise", verb, name], true, label);
        }
        let empty = prepare_setup(&PLAIN);
        assert_same(
            &empty,
            &["work", "promise", verb, "promise-aaaa1111"],
            true,
            label,
        );
    }
}

#[test]
fn work_promise_step_matches_python() {
    strict(NOW);
    let label = "work.promise.step";
    let home = prepare_setup(&PROMISES);
    let long = "x".repeat(201);
    let edge = "y".repeat(200);
    let cases: Vec<(&str, &str, &str)> = vec![
        ("promise-aaaa1111", "research", "read the synthetic thread"),
        ("promise-aaaa1111", "status", "  told the owner  "),
        ("promise-bbbb2222", "draft", "drafted a reply"),
        ("promise-bbbb2222", "research", "looked again"),
        ("promise-cccc3333", "research", "too late"),
        ("promise-missing", "research", "nothing"),
        ("synthetic-proj", "draft", "not a promise"),
        ("promise-aaaa1111", "draft", "   "),
        ("promise-aaaa1111", "draft", "two\nlines"),
        ("promise-aaaa1111", "draft", &long),
        ("promise-aaaa1111", "draft", &edge),
    ];
    for (name, which, text) in cases {
        assert_same(
            &home,
            &["work", "promise", "step", name, which, text],
            true,
            label,
        );
    }
    let empty = prepare_setup(&PLAIN);
    assert_same(
        &empty,
        &["work", "promise", "step", "promise-aaaa1111", "draft", "x"],
        true,
        label,
    );
}

#[test]
fn work_promise_writers_refuse_what_they_cannot_match() {
    strict(NOW);
    let cases: [(&str, &[&str]); 3] = [
        (
            "work.promise.done",
            &["work", "promise", "done", "promise-aaaa1111"],
        ),
        (
            "work.promise.dropped",
            &["work", "promise", "dropped", "promise-aaaa1111"],
        ),
        (
            "work.promise.step",
            &[
                "work",
                "promise",
                "step",
                "promise-aaaa1111",
                "research",
                "x",
            ],
        ),
    ];
    for (label, args) in cases {
        refuses(&prepare_setup(&PROMISES_REDACTION), args, label);
        assert_same(&prepare_setup(&PROMISES_FLOW), args, true, label);
        assert_same(&prepare_setup(&PROMISES_SEALED), args, true, label);
    }
    // argparse's choices.
    assert_same(
        &prepare_setup(&PROMISES),
        &["work", "promise", "step", "promise-aaaa1111", "review", "x"],
        true,
        "work.promise.step",
    );
}

#[test]
fn promise_writers_on_a_terminal_with_a_plugin_match_python() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "promise-plugin-writes",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-1249-business"]],
        files: PROMISES.files,
    });
    assert_same(
        &home,
        &["work", "promise", "scan"],
        true,
        "promise scan with a valid policy grant",
    );
    for args in [
        &["work", "promise", "done", "promise-aaaa1111"][..],
        &["work", "promise", "dropped", "promise-aaaa1111"],
        &[
            "work",
            "promise",
            "step",
            "promise-aaaa1111",
            "research",
            "Checked",
        ],
    ] {
        assert_same_tty(&home, args, "terminal promise writer with a plugin");
        assert_same(
            &home,
            args,
            true,
            "piped promise writer with a policy grant",
        );
    }
}

/// Negative control: closing a promise and closing a missing one print,
/// exit and write differently, and done and dropped write different files.
#[test]
fn the_promise_comparison_detects_a_planted_difference() {
    strict(NOW);
    let home = prepare_setup(&PROMISES);
    let done = observe(
        &home,
        &["work", "promise", "done", "promise-aaaa1111"],
        &Side::Native,
    );
    let missing = observe(
        &home,
        &["work", "promise", "done", "promise-missing"],
        &Side::Python,
    );
    assert_ne!(done, missing);
    assert_ne!(done.files, missing.files);
    let dropped = observe(
        &home,
        &["work", "promise", "dropped", "promise-aaaa1111"],
        &Side::Python,
    );
    assert_ne!(done.files, dropped.files);
}

// ---------- work promise scan and add (wave 6) ----------

/// Own sent events: ev-1 (kept with text, tracked below), ev-2 (kept, no
/// text), ev-3 from someone else, ev-4 personal, ev-5 a page, ev-6 not kept.
const FEED_EVENTS: &str = concat!(
    "{\"actor\": \"me\", \"at\": \"2026-11-19T10:00:00Z\", \"channel\": \"eng\", \"id\": \"ev-1\", \"kind\": \"message\", \"source\": \"slack\"}\n",
    "{\"actor\": \"me\", \"at\": \"2026-11-19T10:05:00Z\", \"id\": \"ev-2\", \"kind\": \"dm\", \"source\": \"slack\"}\n",
    "{\"actor\": \"other\", \"at\": \"2026-11-19T10:06:00Z\", \"from\": \"Sam\", \"id\": \"ev-3\", \"kind\": \"message\", \"source\": \"slack\"}\n",
    "{\"actor\": \"me\", \"at\": \"2026-11-19T10:07:00Z\", \"id\": \"ev-4\", \"kind\": \"dm\", \"personal\": true, \"source\": \"slack\"}\n",
    "\n",
    "{\"actor\": \"me\", \"at\": \"2026-11-19T10:08:00Z\", \"id\": \"ev-5\", \"kind\": \"page\", \"source\": \"slack\"}\n",
    "{\"actor\": \"me\", \"at\": \"2026-11-19T10:09:00Z\", \"id\": \"ev-6\", \"kind\": \"reply\", \"source\": \"slack\"}\n",
);

const FEED_ORIGINALS: &str = concat!(
    "{\"id\": \"ev-1\", \"text\": \"I'll send the synthetic report tomorrow\"}\n",
    "{\"id\": \"ev-2\", \"text\": \"I can review it next weekend\"}\n",
    "{\"id\": \"ev-3\", \"text\": \"I will look at it today\"}\n",
    "{\"id\": \"ev-4\", \"text\": \"I'll call home tomorrow\"}\n",
    "{\"id\": \"ev-6\", \"text\": \"I can review it tomorrowish\"}\n",
);

/// `name_for("ev-1")` is tracked already; `safe_dump` writes exactly this.
const TRACKED_YAML: &str = "projects:\n  promise-e8bd59a7:\n    kind: promise\n    title: Send the synthetic report\n  synthetic-proj:\n    title: Plain\n";

const FEED_TRACKED: Setup = Setup {
    id: "feed-tracked",
    cli: &[],
    files: &[
        (".plaintext", ""),
        ("work/feed/events.jsonl", FEED_EVENTS),
        ("work/feed/originals.jsonl", FEED_ORIGINALS),
        ("work/projects.yaml", TRACKED_YAML),
    ],
};

/// The same feed with nothing tracked: a scan would make a new record.
const FEED_NEW: Setup = Setup {
    id: "feed-new",
    cli: &[],
    files: &[
        (".plaintext", ""),
        ("work/feed/events.jsonl", FEED_EVENTS),
        ("work/feed/originals.jsonl", FEED_ORIGINALS),
    ],
};

/// Kept events with no own candidate, one line ending in `\r\n`.
const FEED_CRLF: Setup = Setup {
    id: "feed-crlf",
    cli: &[],
    files: &[
        (".plaintext", ""),
        (
            "work/feed/events.jsonl",
            "{\"actor\": \"other\", \"id\": \"ev-3\", \"kind\": \"message\"}\r\n",
        ),
        ("work/feed/originals.jsonl", FEED_ORIGINALS),
    ],
};

const FEED_REDACTION: Setup = Setup {
    id: "feed-redaction",
    cli: &[],
    files: &[
        (".plaintext", ""),
        ODD_PROFILE,
        ("work/feed/events.jsonl", FEED_EVENTS),
        ("work/feed/originals.jsonl", FEED_ORIGINALS),
        ("work/projects.yaml", TRACKED_YAML),
    ],
};

/// The tracked feed in a folder with no `.plaintext` marker.
const FEED_SEALED: Setup = Setup {
    id: "feed-sealed",
    cli: &[],
    files: &[
        ("work/feed/events.jsonl", FEED_EVENTS),
        ("work/feed/originals.jsonl", FEED_ORIGINALS),
        ("work/projects.yaml", TRACKED_YAML),
    ],
};

const SEALED_EMPTY: Setup = Setup {
    id: "sealed-empty",
    cli: &[],
    files: &[],
};

/// The native binary refuses (exit 64) with no output, no event row and no
/// file change. For a case Python serves by writing a record with a random
/// id, where two Python runs differ.
fn native_refuses(home: &Home, args: &[&str], label: &str) {
    restore(home);
    let mut before = Vec::new();
    walk(&home.data, &home.data, &mut before);
    before.sort();
    let got = observe(home, args, &Side::Native);
    if !named_refusal(&got) {
        assert_eq!(got.code, Some(64), "{label}: {args:?} served");
        assert!(
            got.stdout.is_empty() && got.events.is_empty(),
            "{label}: {args:?}"
        );
    }
    // The inbox lock is taken before the items are read, as Python does.
    let mut after = got.files;
    after.retain(|row| !row.starts_with("day/inbox.lock 0 "));
    before.retain(|row| !row.starts_with("day/inbox.lock 0 "));
    assert_eq!(after, before, "{label}: {args:?} wrote");
}

#[test]
fn work_promise_scan_matches_python() {
    strict(NOW);
    let label = "work.promise.scan";
    let args = &["work", "promise", "scan"];
    for setup in [
        &PLAIN,
        &FEED_TRACKED,
        &SEALED_EMPTY,
        &FEED_SEALED,
        &FEED_CRLF,
    ] {
        assert_same(&prepare_setup(setup), args, true, label);
    }
}

#[test]
fn scanning_promises_uses_the_inherited_ticket_patterns() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "promise-inherited-ticket-patterns",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-1249-team"]],
        files: &[
            (".plaintext", ""),
            ("work/feed/events.jsonl", concat!(
                "{\"actor\":\"me\",\"at\":\"2026-11-19T10:00:00Z\",\"id\":\"ev-1\",\"kind\":\"message\",\"source\":\"slack\",\"channel\":\"eng\",\"url\":\"https://example.com/tickets/SYN-7\"}\n",
                "{\"actor\":\"other\",\"at\":\"2026-11-19T09:00:00Z\",\"id\":\"ev-3\",\"kind\":\"message\",\"source\":\"slack\",\"from\":\"Sam\",\"url\":\"https://example.com/tickets/SYN-7\"}\n",
            )),
            ("work/feed/originals.jsonl", FEED_ORIGINALS),
        ],
    });
    let manifest = home
        ._dir
        .path()
        .join("snap/data/plugins/demo-team/careerbrew-plugin.yaml");
    let original = std::fs::read_to_string(&manifest).unwrap();
    std::fs::write(
        manifest,
        format!("{original}\nsettings_defaults:\n  project_priority: ['alpha=API-*']\n"),
    )
    .unwrap();
    let args = &["work", "promise", "scan"];
    let (want, want_text, _) = add_run(&home, args, &Side::Python);
    let (got, got_text, _) = add_run(&home, args, &Side::Native);
    assert_eq!(got.code, Some(0));
    assert_eq!(got.stdout, want.stdout);
    assert_eq!(got.events, want.events);
    assert_eq!(file_names(&got), file_names(&want));
    assert_eq!(got_text, want_text);
    assert!(got_text.contains("#eng"), "{got_text}");
}

#[test]
fn work_promise_scan_refuses_what_it_cannot_match() {
    strict(NOW);
    let label = "work.promise.scan";
    let args = &["work", "promise", "scan"];
    refuses(&prepare_setup(&FEED_REDACTION), args, label);
    let home = prepare_setup(&FEED_NEW);
    let (want, want_text, _) = add_run(&home, args, &Side::Python);
    let (got, got_text, ids) = add_run(&home, args, &Side::Native);
    assert_eq!(got.code, Some(0));
    assert_eq!(got.stdout, want.stdout);
    assert_eq!(got.events, want.events);
    assert_eq!(file_names(&got), file_names(&want));
    assert_eq!(got_text, want_text);
    assert_eq!(ids.len(), 1);
    let again = observe_current(&home, args, &Side::Native);
    assert!(again.stdout.starts_with("promises: 0 new"));
    assert_eq!(identities(&home), ids);
}

#[test]
fn promise_scan_refuses_a_damaged_feed_before_writing() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "promise-damaged-feed",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("work/feed/events.jsonl", "{invalid json}\n"),
            ("work/feed/originals.jsonl", FEED_ORIGINALS),
        ],
    });
    native_refuses(&home, &["work", "promise", "scan"], "malformed saved feed");
}

#[test]
fn promise_add_refuses_a_damaged_ledger_before_taking_the_lock() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "promise-damaged-ledger",
        cli: &[],
        files: &[(".plaintext", ""), ("work/projects.yaml", "projects: [\n")],
    });
    native_refuses(
        &home,
        &["work", "promise", "add", "Send the synthetic report"],
        "malformed promise ledger",
    );
}

#[test]
fn work_promise_add_errors_match_python() {
    strict(NOW);
    let label = "work.promise.add";
    let cases: [&[&str]; 11] = [
        &["work", "promise", "add", "send it", "--due", "tomorrow"],
        &["work", "promise", "add", "send it", "--due", "2026/11/03"],
        &["work", "promise", "add", "send it", "--due", " 2026-11-3 "],
        &["work", "promise", "add", "send it", "--due", "2026-13-01"],
        &["work", "promise", "add", "send it", "--due", "0000-01-01"],
        &["work", "promise", "add", "send it", "--due", "   "],
        &[
            "work", "promise", "add", "send it", "--due", "nope", "--link", "ftp://x",
        ],
        &[
            "work",
            "promise",
            "add",
            "send it",
            "--link",
            "ftp://example.com/x",
        ],
        &["work", "promise", "add", "   "],
        &["work", "promise", "add", "", "--parent", "missing-proj"],
        &[
            "work",
            "promise",
            "add",
            "send it",
            "--parent",
            "missing-proj",
            "--to",
            "Sam",
        ],
    ];
    for setup in [&PLAIN, &PROMISES, &FEED_TRACKED] {
        let home = prepare_setup(setup);
        for args in cases {
            assert_same(&home, args, true, label);
        }
    }
}

#[test]
fn work_promise_add_refuses_what_it_cannot_match() {
    strict(NOW);
    let label = "work.promise.add";
    // An unreadable profile still stops a writer before taking its lock.
    refuses(
        &prepare_setup(&PROMISES_REDACTION),
        &["work", "promise", "add", "x", "--due", "tomorrow"],
        label,
    );
    assert_same(
        &prepare_setup(&PLAIN),
        &["work", "promise", "add", "x", "--due", "it's"],
        true,
        label,
    );
    assert_same(
        &prepare_setup(&PROMISES_FLOW),
        &["work", "promise", "add", "   "],
        true,
        label,
    );
    assert_same(
        &prepare_setup(&PROMISES_SEALED),
        &["work", "promise", "add", "x", "--parent", "missing-proj"],
        true,
        label,
    );
    for setup in [&PROMISES_SEALED, &SEALED_EMPTY] {
        assert_same(
            &prepare_setup(setup),
            &["work", "promise", "add", "send the synthetic report"],
            true,
            label,
        );
    }
}

/// The saved `work/projects.yaml` with each 32-hex `incarnation_id` masked:
/// a new record holds a fresh `uuid4().hex` on every side.
fn masked_projects(home: &Home) -> String {
    let text = std::fs::read_to_string(home.data.join("work/projects.yaml")).unwrap_or_default();
    text.lines()
        .map(
            |line| match line.trim_start().strip_prefix("incarnation_id: ") {
                Some(id) if id.trim_matches('\'').len() == 32 => "    incarnation_id: <id>",
                _ => line,
            },
        )
        .collect::<Vec<_>>()
        .join("\n")
}

/// The `incarnation_id` values in the saved file, in file order.
fn identities(home: &Home) -> Vec<String> {
    let text = std::fs::read_to_string(home.data.join("work/projects.yaml")).unwrap_or_default();
    text.lines()
        .filter_map(|line| line.trim_start().strip_prefix("incarnation_id: "))
        .map(|id| id.trim_matches('\'').to_owned())
        .collect()
}

/// A Python or console run, then its masked file text and identities.
#[test]
fn work_promise_add_normalizes_compact_and_week_dates() {
    strict(NOW);
    let home = prepare_setup(&PROMISES);
    for due in ["20261123", "2026-W48-1", "2026-W48", "2026W481", "2026W48"] {
        let args = &[
            "work",
            "promise",
            "add",
            "Synthetic follow-up",
            "--due",
            due,
        ];
        let (want, want_text, _) = add_run(&home, args, &Side::Python);
        let (got, got_text, _) = add_run(&home, args, &Side::Native);
        assert_eq!(got.code, Some(0), "{due}: {got:?}");
        assert_eq!(got.stdout, want.stdout, "{due}");
        assert_eq!(got.events, want.events, "{due}");
        assert_eq!(file_names(&got), file_names(&want), "{due}");
        assert_eq!(got_text, want_text, "{due}");
        assert!(got_text.contains("due: '2026-11-23'"), "{due}: {got_text}");
    }
}

#[test]
fn work_promise_add_handles_a_space_at_the_title_and_recipient_limits() {
    strict(NOW);
    let home = prepare_setup(&PLAIN);
    let title = format!("{} more", "x".repeat(199));
    let to = format!("{} more", "y".repeat(79));
    let args = &["work", "promise", "add", &title, "--to", &to];
    let (want, want_text, _) = add_run(&home, args, &Side::Python);
    let (got, got_text, _) = add_run(&home, args, &Side::Native);
    assert_eq!(got.code, Some(0), "{got:?}");
    assert_eq!(got.stdout, want.stdout);
    assert_eq!(got.events, want.events);
    assert_eq!(file_names(&got), file_names(&want));
    assert_eq!(got_text, want_text);
    let data = careerbrew_vault::json_yaml::yaml_read(&got_text).unwrap();
    let value = careerbrew_setup::value::from_canon(&data);
    let promise = value["projects"]
        .as_object()
        .unwrap()
        .values()
        .next()
        .unwrap();
    assert_eq!(promise["title"], "x".repeat(199));
    assert_eq!(promise["promise"]["to"], format!("{} ", "y".repeat(79)));
}

fn add_run(home: &Home, args: &[&str], side: &Side) -> (Observed, String, Vec<String>) {
    let run = || {
        let got = normal(&common::observe(home, args, side));
        (got, masked_projects(home), identities(home))
    };
    if matches!(side, Side::Python) {
        let saved = python_side(home, args, || {
            let (mut got, text, ids) = run();
            if !ids.is_empty() {
                // The id is in the file, so its digest is random too. Callers
                // compare the masked text and the file name.
                for file in &mut got.files {
                    if file.starts_with("work/projects.yaml ") {
                        *file = "work/projects.yaml <random id>".to_owned();
                    }
                }
            }
            let ids = vec![FIXED_ID; ids.len()];
            json!([oracle::result(&got), text, ids])
        });
        return (
            oracle::observed(saved[0].clone()),
            serde_json::from_value(saved[1].clone()).unwrap(),
            serde_json::from_value(saved[2].clone()).unwrap(),
        );
    }
    if matches!(side, Side::Console) && !oracle::recording() {
        restore(home);
        let got = observe_current(home, args, side);
        return (got, masked_projects(home), identities(home));
    }
    run()
}

/// Each file's name (its digest differs where a random id was written).
fn file_names(o: &Observed) -> Vec<String> {
    o.files
        .iter()
        .map(|f| f.split(' ').next().unwrap().to_owned())
        .collect()
}

/// A `uuid4().hex`: 32 lowercase hex digits, version 4, RFC 4122 variant.
fn uuid4_hex(id: &str) -> bool {
    id.len() == 32
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        && id.as_bytes()[12] == b'4'
        && matches!(id.as_bytes()[16], b'8' | b'9' | b'a' | b'b')
}

/// Setup for the same text added twice in one second: the second add takes
/// the next name (`manual:<made_at>:<title>:1`).
const PROMISE_ADDED: Setup = Setup {
    id: "promise-added",
    cli: &[&["work", "promise", "add", "send the synthetic report"]],
    files: &[(".plaintext", "")],
};

/// The same adds in a non-UTC zone: `made_at` keeps the local offset,
/// `created_at` is UTC.
const PROMISE_ZONE: Setup = Setup {
    id: "promise-zone",
    cli: &[],
    files: &[
        (".plaintext", ""),
        ("settings.yaml", "timezone: America/New_York\n"),
    ],
};

/// Valid adds (#291): the native binary writes the record itself. Every
/// output matches Python's once the new random `incarnation_id` is masked;
/// the console script matches too.
#[test]
fn work_promise_add_writes_natively() {
    strict(NOW);
    let label = "work.promise.add";
    let long = "a".repeat(230);
    // Words past 80 columns: `safe_dump` folds the title over lines.
    let words = "send the synthetic weekly report ".repeat(8);
    let cases: Vec<Vec<&str>> = vec![
        vec!["work", "promise", "add", "send the synthetic report"],
        vec![
            "work",
            "promise",
            "add",
            "  send   the\tsynthetic  report  ",
        ],
        vec!["work", "promise", "add", "x", "--due", "2026-11-23"],
        vec!["work", "promise", "add", "x", "--due", " 2026-11-23 "],
        vec!["work", "promise", "add", "x", "--parent", "synthetic-proj"],
        vec![
            "work",
            "promise",
            "add",
            "review the plan",
            "--to",
            "  Sam   Lee ",
            "--link",
            "https://example.com/t/9",
            "--due",
            "2026-12-01",
            "--parent",
            "synthetic-proj",
        ],
        vec!["work", "promise", "add", "café résumé ✓"],
        vec!["work", "promise", "add", &long],
        vec!["work", "promise", "add", &words],
    ];
    // Only PROMISES holds `synthetic-proj`, the parent some cases name.
    for (setup, parent) in [
        (&PROMISES, true),
        (&PLAIN, false),
        (&PROMISE_ADDED, false),
        (&PROMISE_ZONE, false),
    ] {
        let home = prepare_setup(setup);
        let before = identities(&home);
        for args in cases.iter().filter(|a| parent || !a.contains(&"--parent")) {
            let (want, want_text, want_ids) = add_run(&home, args, &Side::Python);
            let (got, got_text, got_ids) = add_run(&home, args, &Side::Native);
            assert_eq!(got.code, Some(0), "{label}: {args:?} natively");
            assert_eq!(got.code, want.code, "{label}: {args:?}");
            assert_eq!(got.stdout, want.stdout, "{label}: {args:?}");
            assert_eq!(got.events, want.events, "{label}: {args:?}");
            assert_eq!(file_names(&got), file_names(&want), "{label}: {args:?}");
            assert_eq!(got_text, want_text, "{label}: {args:?}");
            // One new record, with a fresh uuid4 identity on each side.
            assert_eq!(got_ids.len(), before.len() + 1, "{label}: {args:?}");
            let (new_got, new_want) = (got_ids.last().unwrap(), want_ids.last().unwrap());
            assert!(uuid4_hex(new_got), "{label}: {args:?}: {new_got}");
            assert_ne!(new_got, new_want, "{label}: {args:?}");
            assert_eq!(got_ids[..before.len()], before[..], "{label}: {args:?}");
            let (console, console_text, _) = add_run(&home, args, &Side::Console);
            assert_eq!(console.code, want.code, "{label}: {args:?} console");
            assert_eq!(console.stdout, want.stdout, "{label}: {args:?} console");
            assert_eq!(console.events, want.events, "{label}: {args:?} console");
            assert_eq!(console_text, want_text, "{label}: {args:?} console");
        }
    }
}

/// Negative control: the masked comparison sees another title, another
/// recipient, and a second add of the same text (another name).
#[test]
fn the_promise_add_comparison_detects_a_planted_difference() {
    strict(NOW);
    let home = prepare_setup(&PROMISES);
    let (x, x_text, _) = add_run(&home, &["work", "promise", "add", "x"], &Side::Native);
    let (y, y_text, _) = add_run(&home, &["work", "promise", "add", "y"], &Side::Python);
    assert_ne!(x.stdout, y.stdout);
    assert_ne!(x_text, y_text);
    let (_, to_text, _) = add_run(
        &home,
        &["work", "promise", "add", "x", "--to", "Sam"],
        &Side::Native,
    );
    assert_ne!(x_text, to_text);
    let again = prepare_setup(&PROMISE_ADDED);
    let (first, _, _) = add_run(
        &prepare_setup(&PLAIN),
        &["work", "promise", "add", "send the synthetic report"],
        &Side::Native,
    );
    let (second, _, _) = add_run(
        &again,
        &["work", "promise", "add", "send the synthetic report"],
        &Side::Native,
    );
    assert_ne!(first.stdout, second.stdout);
}

/// Negative control: two add errors print different lines, a blank text
/// makes the lock file a due-day error does not, and a scan of another
/// feed prints another count.
#[test]
fn the_promise_add_and_scan_comparison_detects_a_planted_difference() {
    strict(NOW);
    let home = prepare_setup(&PROMISES);
    let due = observe(
        &home,
        &["work", "promise", "add", "x", "--due", "tomorrow"],
        &Side::Native,
    );
    let blank = observe(&home, &["work", "promise", "add", "   "], &Side::Python);
    assert_ne!(due.stdout, blank.stdout);
    assert_ne!(due.files, blank.files);
    let empty = observe(
        &prepare_setup(&PLAIN),
        &["work", "promise", "scan"],
        &Side::Native,
    );
    let tracked = observe(
        &prepare_setup(&FEED_TRACKED),
        &["work", "promise", "scan"],
        &Side::Python,
    );
    assert_ne!(empty.stdout, tracked.stdout);
}

/// "day.handoff" with a positional word after a flag: the argument reader
/// splits the words as argparse does (`argparse_parity` compares the two).
#[test]
fn day_handoff_reads_positionals_around_a_flag() {
    strict(NOW);
    let home = prepare_setup(&PLAIN);
    for args in [
        &[
            "day",
            "handoff",
            "add",
            "--link",
            "u",
            "lessons",
            "synthetic",
        ][..],
        &[
            "day",
            "handoff",
            "add",
            "lessons",
            "--link",
            "u",
            "synthetic",
        ],
    ] {
        let got = observe(&home, args, &Side::Native);
        assert_eq!(got.code, Some(0), "{args:?}");
    }
}

// ---------- the day inbox (wave 7) ----------

/// Synthetic inbox items: an open plugin suggestion with no task, one with
/// a task, a goal, an impact question, a free question, an accepted item,
/// an agent's task, and one hidden as done elsewhere.
const INBOX: &str = concat!(
    "{\"items\": [",
    "{\"created_at\": \"2026-11-19T10:00:00+00:00\", \"data\": {\"accept\": \"Read it\", \"link\": \"\", \"plugin\": \"demo\", \"ref\": \"r1\", \"task\": \"\", \"what\": \"Synthetic idea\"}, ",
    "\"id\": \"plugin-b49eb357\", \"kind\": \"plugin\", \"origin\": \"plugin:demo\", \"status\": \"open\", \"text\": \"Synthetic idea (suggested by plugin demo)\", \"type\": \"proposal\", \"why\": \"synthetic reason\"}, ",
    "{\"data\": {\"plugin\": \"demo\", \"ref\": \"r2\", \"task\": \"Synthetic task\"}, \"id\": \"plugin-73eced0d\", \"kind\": \"plugin\", \"origin\": \"plugin:demo\", \"status\": \"open\", \"type\": \"proposal\"}, ",
    "{\"data\": {\"title\": \"Synthetic goal\"}, \"id\": \"goal-cccc0000\", \"kind\": \"goal\", \"status\": \"open\", \"type\": \"proposal\"}, ",
    "{\"data\": {\"source\": \"pr\", \"title\": \"Synthetic PR\"}, \"id\": \"impact-dddd0000\", \"kind\": \"impact\", \"status\": \"open\", \"type\": \"question\"}, ",
    "{\"data\": {}, \"id\": \"note-eeee0000\", \"kind\": \"note\", \"status\": \"open\", \"type\": \"question\"}, ",
    "{\"data\": {\"task\": \"t-1\"}, \"decided_at\": \"2026-11-19T11:00:00+00:00\", \"id\": \"task-done-ffff0000\", \"kind\": \"task-done\", \"status\": \"accepted\", \"type\": \"proposal\"}, ",
    "{\"data\": {\"task\": \"t-2\"}, \"id\": \"agent-task-gggg0000\", \"kind\": \"agent-task\", \"status\": \"open\", \"type\": \"proposal\"}, ",
    "{\"data\": {\"project\": \"synthetic\"}, \"expired\": {\"at\": \"2026-11-19T12:00:00+00:00\"}, \"id\": \"source-hhhh0000\", \"kind\": \"source\", \"maybe_done\": true, \"status\": \"expired\", \"type\": \"proposal\"}",
    "]}"
);

const INBOX_HOME: Setup = Setup {
    id: "inbox",
    cli: &[],
    files: &[(".plaintext", ""), ("day/inbox.json", INBOX)],
};

/// The same items in a folder with no `.plaintext` marker.
const INBOX_SEALED: Setup = Setup {
    id: "inbox-sealed",
    cli: &[],
    files: &[("day/inbox.json", INBOX)],
};

const INBOX_REDACTION: Setup = Setup {
    id: "inbox-redaction",
    cli: &[],
    files: &[(".plaintext", ""), ODD_PROFILE, ("day/inbox.json", INBOX)],
};

const INBOX_ODD: Setup = Setup {
    id: "inbox-odd",
    cli: &[],
    files: &[
        (".plaintext", ""),
        (
            "day/inbox.json",
            "{\"items\": [{\"id\": \"x-1\", \"status\": \"open\", \"type\": \"question\", \"kind\": \"note\", \"data\": {}, \"score\": 0.5}]}",
        ),
    ],
};

/// Plugin suggestions with no decision: a repeated (origin, ref), the
/// planner's own row, and one item hidden as done elsewhere.
const SUGGESTIONS: &str = concat!(
    "{\"accept\": \"Read it\", \"at\": \"2026-11-19T10:00:00+00:00\", \"link\": \"\", \"origin\": \"plugin:demo\", \"plugin\": \"demo\", \"ref\": \"r1\", \"task\": \"\", \"what\": \"Old words\", \"why\": \"w\"}\n",
    "{\"at\": \"2026-11-19T10:01:00+00:00\", \"task\": \"t-9\"}\n",
    "\n",
    "{\"accept\": \"Look\", \"at\": \"2026-11-19T10:02:00+00:00\", \"link\": \"\", \"origin\": \"plugin:other\", \"plugin\": \"other\", \"ref\": \"x1\", \"task\": \"\", \"what\": \"Other idea\", \"why\": \"w\"}\n",
    "{\"accept\": \"Read it\", \"at\": \"2026-11-19T10:03:00+00:00\", \"link\": \"\", \"origin\": \"plugin:demo\", \"plugin\": \"demo\", \"ref\": \"r1\", \"task\": \"\", \"what\": \"New words\", \"why\": \"w\"}\n",
    "{\"accept\": \"Read it\", \"at\": \"2026-11-19T10:04:00+00:00\", \"link\": \"\", \"origin\": \"plugin:demo\", \"plugin\": \"demo\", \"ref\": \"r2\", \"task\": \"\", \"what\": \"Second\", \"why\": \"w\"}\n",
);

const SUGGESTED: Setup = Setup {
    id: "suggested",
    cli: &[],
    files: &[
        (".plaintext", ""),
        ("day/suggestions.jsonl", SUGGESTIONS),
        (
            "day/inbox.json",
            "{\"items\": [{\"data\": {}, \"id\": \"plugin-73eced0d\", \"kind\": \"plugin\", \"status\": \"expired\", \"type\": \"proposal\"}, {\"data\": {}, \"id\": \"note-1\", \"kind\": \"note\", \"status\": \"open\", \"type\": \"question\"}]}",
        ),
    ],
};

/// The same suggestions after one decision: the weight could change.
const SUGGESTED_DECIDED: Setup = Setup {
    id: "suggested-decided",
    cli: &[],
    files: &[
        (".plaintext", ""),
        ("day/suggestions.jsonl", SUGGESTIONS),
        (
            "day/inbox.json",
            "{\"items\": [{\"data\": {}, \"decided_at\": \"2026-11-19T11:00:00+00:00\", \"id\": \"plugin-73eced0d\", \"kind\": \"plugin\", \"origin\": \"plugin:demo\", \"status\": \"dismissed\", \"type\": \"proposal\"}]}",
        ),
    ],
};

/// Only open questions: no group exists.
const QUESTIONS_ONLY: Setup = Setup {
    id: "questions-only",
    cli: &[],
    files: &[
        (".plaintext", ""),
        (
            "day/inbox.json",
            "{\"items\": [{\"data\": {}, \"id\": \"note-1\", \"kind\": \"note\", \"status\": \"open\", \"type\": \"question\"}]}",
        ),
    ],
};

/// Suggestions the app makes from the feed, and memory questions.
const TAKEN_INBOX: &str = concat!(
    "{\"items\": [",
    "{\"data\": {\"event\": \"e1\", \"project\": \"demo\", \"title\": \"Synthetic follow-up\"}, \"id\": \"feed-task-aaaa0000\", \"kind\": \"feed-task\", \"status\": \"open\", \"type\": \"proposal\", \"why\": \"synthetic reason\"}, ",
    "{\"data\": {\"event\": \"e9\", \"project\": \"demo\", \"title\": \"Gone\"}, \"id\": \"feed-task-bbbb0000\", \"kind\": \"feed-task\", \"status\": \"open\", \"type\": \"proposal\", \"why\": \"synthetic reason\"}, ",
    "{\"data\": {\"rule\": {\"when\": {\"source\": \"slack\"}, \"triage\": \"noise\"}, \"source\": \"slack\", \"where\": \"synthetic\"}, \"id\": \"feed-rule-cccc0000\", \"kind\": \"feed-rule\", \"status\": \"open\", \"text\": \"Synthetic rule\", \"type\": \"proposal\"}, ",
    "{\"data\": {\"project\": \"demo\"}, \"id\": \"memory-dddd0000\", \"kind\": \"memory\", \"status\": \"open\", \"type\": \"question\"}",
    "]}"
);
const TAKEN_EVENTS: (&str, &str) = (
    "work/feed/events.jsonl",
    "{\"actor\": \"Synthetic Mate\", \"agent_analysis\": {\"needs_user\": true, \"project\": \"demo\", \"summary\": \"Synthetic follow-up\"}, \"at\": \"2026-11-19T10:00:00+00:00\", \"id\": \"e1\", \"source\": \"slack\", \"title\": \"raw words\", \"triage\": \"act\"}\n",
);
const TAKEN_ORIGINALS: (&str, &str) = (
    "work/feed/originals.jsonl",
    "{\"at\": \"2026-11-19T10:00:00+00:00\", \"id\": \"e1\", \"source\": \"slack\", \"text\": \"synthetic words\"}\n",
);
const TAKEN_PROJECTS: (&str, &str) = (
    "work/projects.yaml",
    "projects:\n  demo:\n    incarnation_id: '44444444444444444444444444444444'\n    created_at: '2026-11-17T10:00:00+00:00'\n    memory: ''\n    stale_after_days: 14\n    sources: []\n    tasks: []\n",
);

const TAKEN_DECISIONS: Setup = Setup {
    id: "feed-decisions",
    cli: &[],
    files: &[
        (".plaintext", ""),
        ("day/inbox.json", TAKEN_INBOX),
        TAKEN_EVENTS,
        TAKEN_ORIGINALS,
        TAKEN_PROJECTS,
    ],
};

/// The owner already has a rule file with a comment.
const TAKEN_RULED: Setup = Setup {
    id: "feed-ruled",
    cli: &[],
    files: &[
        (".plaintext", ""),
        ("day/inbox.json", TAKEN_INBOX),
        TAKEN_EVENTS,
        (
            "work/feed-rules.yaml",
            "# mine\nrules:\n  - name: keep\n    when: {actor: Synthetic Mate}\n    triage: fyi\n",
        ),
    ],
};

/// A rule file with no block list: Python writes it again.
const TAKEN_INLINE_RULES: Setup = Setup {
    id: "feed-inline-rules",
    cli: &[],
    files: &[
        (".plaintext", ""),
        ("day/inbox.json", TAKEN_INBOX),
        (
            "work/feed-rules.yaml",
            "rules: [{when: {actor: \"Synth\u{e9}tique\"}, triage: fyi}]\n",
        ),
    ],
};

#[test]
fn accepting_feed_suggestions_matches_python() {
    strict(NOW);
    for setup in [&TAKEN_DECISIONS, &TAKEN_RULED, &TAKEN_INLINE_RULES] {
        for id in [
            "feed-task-aaaa0000",
            "feed-task-bbbb0000",
            "feed-rule-cccc0000",
        ] {
            assert_same(
                &prepare_setup(setup),
                &["day", "accept", id],
                true,
                "day.accept feed",
            );
        }
    }
}

#[test]
fn memory_answers_match_python() {
    strict(NOW);
    for text in ["~/notes.md", "~/notes/", "notes/MEMORY.md"] {
        assert_same(
            &prepare_setup(&TAKEN_DECISIONS),
            &["day", "answer", "memory-dddd0000", text],
            true,
            "day.answer memory",
        );
    }
}

const SOURCED_INBOX: &str = concat!(
    "{\"items\": [",
    "{\"data\": {\"kind\": \"tracker\", \"project\": \"demo\", \"ref\": \"https://tracker.example.com/browse/PROJ-7\"}, \"id\": \"source-aaaa0000\", \"kind\": \"source\", \"status\": \"open\", \"type\": \"proposal\"}, ",
    "{\"data\": {\"kind\": \"chat\", \"project\": \"demo\", \"ref\": \"#C0SYNTH1\"}, \"id\": \"source-bbbb0000\", \"kind\": \"source\", \"status\": \"open\", \"type\": \"proposal\"}, ",
    "{\"data\": {\"kind\": \"repo\", \"project\": \"demo\", \"ref\": \"https://github.com/synthetic/demo/tree/main\"}, \"id\": \"source-cccc0000\", \"kind\": \"source\", \"status\": \"open\", \"type\": \"proposal\"}, ",
    "{\"data\": {\"task\": \"t1\"}, \"id\": \"competency-dddd0000\", \"kind\": \"competency\", \"status\": \"open\", \"type\": \"question\"}, ",
    "{\"data\": {}, \"id\": \"project-eeee0000\", \"kind\": \"project\", \"status\": \"open\", \"type\": \"question\"}",
    "]}"
);
/// A saved chat source that Python rewrites to its channel id first.
const SOURCED_PROJECTS: (&str, &str) = (
    "work/projects.yaml",
    "projects:\n  demo:\n    incarnation_id: '44444444444444444444444444444444'\n    created_at: '2026-11-17T10:00:00+00:00'\n    memory: ''\n    stale_after_days: 14\n    sources:\n    - kind: chat\n      ref: '#C0SYNTH2'\n      checked_at: '2026-11-18T10:00:00+00:00'\n      status: read\n    tasks: []\n",
);
const SOURCED: Setup = Setup {
    id: "sourced-decisions",
    cli: &[],
    files: &[
        (".plaintext", ""),
        ("day/inbox.json", SOURCED_INBOX),
        SOURCED_PROJECTS,
        (
            "day/suggestions.jsonl",
            "{\"origin\": \"plugin:demo\", \"plugin\": \"demo\", \"ref\": \"r1\", \"score\": 0.5, \"what\": \"Synthetic\", \"why\": \"synthetic reason\"}\n",
        ),
    ],
};

#[test]
fn rewritten_sources_and_odd_answers_match_python() {
    strict(NOW);
    for args in [
        &["day", "accept", "source-aaaa0000"][..],
        &["day", "accept", "source-bbbb0000"],
        &["day", "accept", "source-cccc0000"],
        &["day", "accept-all", "source", "--yes"],
        &["day", "answer", "competency-dddd0000", "nope's \u{e9}"],
        &["day", "suggestions"],
    ] {
        assert_same(&prepare_setup(&SOURCED), args, true, "day inbox source");
    }
}

/// The owner deleted the task or the project after the suggestion.
#[test]
fn an_item_for_a_gone_task_or_project_matches_python() {
    strict(NOW);
    const GONE_TASK: Setup = Setup {
        id: "gone-task",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "day/inbox.json",
                "{\"items\": [{\"data\": {\"task\": \"t009\"}, \"id\": \"task-done-aaaa0000\", \"kind\": \"task-done\", \"status\": \"open\", \"type\": \"proposal\"}]}",
            ),
            (
                "work/tasks.yaml",
                "tasks:\n- id: t001\n  title: Synthetic task\n",
            ),
        ],
    };
    assert_same(
        &prepare_setup(&GONE_TASK),
        &["day", "accept", "task-done-aaaa0000"],
        true,
        "day.accept gone task",
    );
    const GONE_PROJECT: Setup = Setup {
        id: "gone-project",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "day/inbox.json",
                "{\"items\": [{\"data\": {\"project\": \"beta\"}, \"id\": \"memory-aaaa0000\", \"kind\": \"memory\", \"status\": \"open\", \"type\": \"question\"}]}",
            ),
        ],
    };
    // The path is checked first: a folder gets its log, an index is named.
    for text in ["notes.md", "~/notes/", "~/notes/MEMORY.md"] {
        assert_same(
            &prepare_setup(&GONE_PROJECT),
            &["day", "answer", "memory-aaaa0000", text],
            true,
            "day.answer gone project",
        );
    }
}

/// A port, a user name, an IPv6 host and an upper-case scheme are ordinary.
#[test]
fn web_addresses_with_a_port_or_brackets_match_python() {
    strict(NOW);
    let tasks = [
        "http://localhost:3000/a",
        "HTTPS://Example.com/b",
        "https://someone@example.com/c",
        "http://[::1]:8080/d",
        "http://[broken/e",
        "https://:80/f",
    ]
    .iter()
    .enumerate()
    .map(|(n, url)| {
        format!("- id: t00{n}\n  title: Synthetic {n}\n  why: synthetic\n  source: agent\n  status: proposed\n  links:\n  - label: ''\n    url: {url}\n")
    })
    .collect::<String>();
    let files = [
        (".plaintext", ""),
        ("work/tasks.yaml", format!("tasks:\n{tasks}").leak() as &str),
    ];
    let home = prepare_setup(&Setup {
        id: "web-hosts",
        cli: &[],
        files: Box::leak(Box::new(files)),
    });
    assert_same(&home, &["day", "inbox"], true, "web hosts");
    let files = [
        (".plaintext", ""),
        (
            "day/inbox.json",
            "{\"items\": [{\"created_at\": \"2026-11-19T08:00:00+00:00\", \"data\": {\"task\": \"t001\"}, \"expired\": {\"at\": \"2026-11-20T08:00:00+00:00\"}, \"id\": \"agent-task-aaaa0000\", \"kind\": \"agent-task\", \"status\": \"expired\", \"text\": \"Synthetic\", \"type\": \"proposal\"}]}",
        ),
        (
            "work/tasks.yaml",
            "tasks:\n- id: t001\n  title: Synthetic\n  why: synthetic\n  source: agent\n  status: proposed\n  links:\n  - label: Review\n    url: https://git.example.com:8443/org/repo/pull/7\n",
        ),
    ];
    let home = prepare_setup(&Setup {
        id: "web-port-reopen",
        cli: &[],
        files: Box::leak(Box::new(files)),
    });
    assert_same(
        &home,
        &["day", "reopen", "agent-task-aaaa0000"],
        true,
        "reopen a task linked on a port",
    );
    let signed: Vec<(&str, &str)> = files
        .iter()
        .map(|(name, text)| {
            let text = text.replace("git.example.com:8443", "synthetic@git.example.com");
            (*name, &*Box::leak(text.into_boxed_str()))
        })
        .collect();
    let home = prepare_setup(&Setup {
        id: "web-signed-reopen",
        cli: &[],
        files: Box::leak(signed.into_boxed_slice()),
    });
    assert_same(
        &home,
        &["day", "reopen", "agent-task-aaaa0000"],
        true,
        "reopen a task whose link host has sign-in information",
    );
    let home = prepare_setup(&Setup {
        id: "web-ticket-reopen",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "day/inbox.json",
                "{\"items\": [{\"created_at\": \"2026-11-19T08:00:00+00:00\", \"data\": {\"event\": \"jira:SYN-1\", \"title\": \"Read the synthetic ticket\"}, \"expired\": {\"at\": \"2026-11-20T08:00:00+00:00\"}, \"id\": \"new-task-aaaa0000\", \"kind\": \"new-task\", \"status\": \"expired\", \"text\": \"Synthetic\", \"type\": \"proposal\", \"why\": \"synthetic\"}]}",
            ),
        ],
    });
    assert_same(
        &home,
        &["day", "reopen", "new-task-aaaa0000"],
        true,
        "reopen a new ticket",
    );
}

/// A ladder or feed file that cannot be read gets one sentence and no write.
#[test]
fn an_unreadable_ladder_or_feed_is_named_before_writing() {
    strict(NOW);
    for (id, item, file, text, args) in [
        (
            "bad-ladder",
            "{\"items\": [{\"data\": {\"task\": \"t001\"}, \"id\": \"competency-aaaa0000\", \"kind\": \"competency\", \"status\": \"open\", \"type\": \"question\"}]}",
            "ladders/broken.yaml",
            "name: [\n",
            &["day", "answer", "competency-aaaa0000", "design"][..],
        ),
        (
            "bad-feed",
            "{\"items\": [{\"data\": {\"event\": \"e1\", \"project\": \"alpha\", \"title\": \"Synthetic ask\"}, \"id\": \"feed-task-aaaa0000\", \"kind\": \"feed-task\", \"status\": \"open\", \"type\": \"proposal\", \"why\": \"synthetic\"}]}",
            "work/feed/events.jsonl",
            "{[\n",
            &["day", "accept", "feed-task-aaaa0000"][..],
        ),
    ] {
        let files = [(".plaintext", ""), ("day/inbox.json", item), (file, text)];
        let home = prepare_setup(&Setup {
            id,
            cli: &[],
            files: Box::leak(Box::new(files)),
        });
        native_refuses(&home, args, id);
        restore(&home);
        assert!(
            common::named_refusal(&observe(&home, args, &Side::Native)),
            "{id}"
        );
    }
}

#[test]
fn old_task_links_match_python() {
    strict(NOW);
    const OLD: Setup = Setup {
        id: "old-task-link",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "day/inbox.json",
                "{\"items\": [{\"data\": {\"task\": \"t001\"}, \"id\": \"task-done-aaaa0000\", \"kind\": \"task-done\", \"status\": \"open\", \"type\": \"proposal\"}]}",
            ),
            (
                "work/tasks.yaml",
                "tasks:\n- id: t001\n  title: Synthetic task\n  link: https://example.com/synthetic\n",
            ),
        ],
    };
    assert_same(
        &prepare_setup(&OLD),
        &["day", "accept", "task-done-aaaa0000"],
        true,
        "day.accept old link",
    );
    assert_same(
        &prepare_setup(&OLD),
        &["day", "inbox"],
        true,
        "day.inbox old link",
    );
    const PROPOSED: Setup = Setup {
        id: "old-proposed-link",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "work/tasks.yaml",
                "tasks:\n- id: t001\n  title: Synthetic task\n  why: synthetic\n  source: agent\n  status: proposed\n  link: https://example.com/synthetic\n",
            ),
        ],
    };
    assert_same(
        &prepare_setup(&PROPOSED),
        &["day", "inbox"],
        true,
        "day.inbox proposed old link",
    );
}

#[test]
fn day_accept_matches_python() {
    strict(NOW);
    let home = prepare_setup(&INBOX_HOME);
    for id in [
        "plugin-b49eb357",
        "goal-cccc0000",
        "impact-dddd0000",
        "task-done-ffff0000",
        "missing-0000",
        "plugin-73eced0d",
        "agent-task-gggg0000",
    ] {
        assert_same(&home, &["day", "accept", id], true, "day.accept");
    }
    assert_same(
        &prepare_setup(&INBOX_SEALED),
        &["day", "accept", "plugin-b49eb357"],
        true,
        "day.accept sealed",
    );
    assert_same(
        &prepare_setup(&PLAIN),
        &["day", "accept", "plugin-b49eb357"],
        true,
        "day.accept",
    );
}

#[test]
fn day_accept_refuses_what_it_cannot_match() {
    strict(NOW);
    // A profile `say` cannot read, and an inbox with a float.
    for setup in [&INBOX_REDACTION, &INBOX_ODD] {
        native_refuses(
            &prepare_setup(setup),
            &["day", "accept", "plugin-b49eb357"],
            "day.accept",
        );
    }
}

#[test]
fn day_dismiss_matches_python() {
    strict(NOW);
    let home = prepare_setup(&INBOX_HOME);
    for id in [
        "plugin-b49eb357",
        "plugin-73eced0d",
        "goal-cccc0000",
        "impact-dddd0000",
        "task-done-ffff0000",
        "source-hhhh0000",
        "missing-0000",
        "agent-task-gggg0000",
    ] {
        assert_same(&home, &["day", "dismiss", id], true, "day.dismiss");
    }
    assert_same(
        &prepare_setup(&INBOX_SEALED),
        &["day", "dismiss", "goal-cccc0000"],
        true,
        "day.dismiss sealed",
    );
}

#[test]
fn day_dismiss_refuses_what_it_cannot_match() {
    strict(NOW);
    // A profile `say` cannot read, and an inbox with a float.
    for setup in [&INBOX_REDACTION, &INBOX_ODD] {
        native_refuses(
            &prepare_setup(setup),
            &["day", "dismiss", "goal-cccc0000"],
            "day.dismiss",
        );
    }
}

#[test]
fn day_answer_matches_python() {
    strict(NOW);
    let home = prepare_setup(&INBOX_HOME);
    for (id, text) in [
        ("note-eeee0000", "a synthetic answer"),
        ("plugin-b49eb357", "x"),
        ("task-done-ffff0000", "x"),
        ("missing-0000", "x"),
        ("note-eeee0000", " \t "),
        ("impact-dddd0000", "20% faster"),
    ] {
        assert_same(&home, &["day", "answer", id, text], true, "day.answer");
    }
    assert_same(
        &prepare_setup(&INBOX_SEALED),
        &["day", "answer", "note-eeee0000", "x"],
        true,
        "day.answer sealed",
    );
}

#[test]
fn day_answer_refuses_what_it_cannot_match() {
    strict(NOW);
    // A profile `say` cannot read, and an inbox with a float.
    for setup in [&INBOX_REDACTION, &INBOX_ODD] {
        native_refuses(
            &prepare_setup(setup),
            &["day", "answer", "note-eeee0000", "x"],
            "day.answer",
        );
    }
}

#[test]
fn day_reopen_matches_python() {
    strict(NOW);
    let home = prepare_setup(&INBOX_HOME);
    for id in ["source-hhhh0000", "plugin-b49eb357", "missing-0000"] {
        assert_same(&home, &["day", "reopen", id], true, "day.reopen");
    }
    assert_same(
        &prepare_setup(&INBOX_SEALED),
        &["day", "reopen", "source-hhhh0000"],
        true,
        "day.reopen sealed",
    );
}

#[test]
fn day_reopen_refuses_what_it_cannot_match() {
    strict(NOW);
    // A profile `say` cannot read, and an inbox with a float.
    for setup in [&INBOX_REDACTION, &INBOX_ODD] {
        native_refuses(
            &prepare_setup(setup),
            &["day", "reopen", "source-hhhh0000"],
            "day.reopen",
        );
    }
}

#[test]
fn day_suggest_matches_python() {
    strict(NOW);
    assert_same(
        &prepare_setup(&PLAIN),
        &[
            "day", "suggest", "--plugin", "demo", "--what", "w", "--why", "y", "--accept", "a",
        ],
        true,
        "day.suggest",
    );
}

#[test]
fn a_saved_suggestion_keeps_numeric_metadata_on_a_clock_change_day() {
    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "suggestion-clock-change",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-1249-team"]],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: America/Toronto\n"),
            (
                "day/suggestions.jsonl",
                "{\"origin\": \"plugin:demo-team\", \"plugin\": \"demo-team\", \"ref\": \"previous\", \"what\": \"Synthetic item\", \"why\": \"For review\", \"accept\": \"Review it\", \"task\": \"\", \"link\": \"\", \"at\": \"2027-03-13T09:00:00-05:00\", \"score\": 1.5}\n",
            ),
        ],
    });
    with_env(&mut home, "CAREERBREW_NOW", "2027-03-14T09:00:00");
    assert_same(
        &home,
        &[
            "day",
            "suggest",
            "--plugin",
            "demo-team",
            "--what",
            "Review synthetic notes",
            "--why",
            "Confirm the summary",
            "--accept",
            "Open the notes",
        ],
        true,
        "saved suggestion on a clock-change day",
    );
}

#[test]
fn day_suggest_refuses_what_it_cannot_match() {
    strict(NOW);
    native_refuses(
        &prepare_setup(&INBOX_REDACTION),
        &[
            "day", "suggest", "--plugin", "demo", "--what", "w", "--why", "y", "--accept", "a",
        ],
        "day.suggest",
    );
}

#[test]
fn day_suggestions_matches_python() {
    strict(NOW);
    let home = prepare_setup(&SUGGESTED);
    for args in [
        &["day", "suggestions"][..],
        &["day", "suggestions", "--plugin", "demo"],
        &["day", "suggestions", "--plugin", "nobody"],
    ] {
        assert_same(&home, args, true, "day.suggestions");
    }
    assert_same(
        &prepare_setup(&PLAIN),
        &["day", "suggestions"],
        true,
        "day.suggestions",
    );
}

#[test]
fn day_suggestions_keep_decision_weights_and_refuse_unreadable_terms() {
    strict(NOW);
    assert_same(
        &prepare_setup(&SUGGESTED_DECIDED),
        &["day", "suggestions"],
        true,
        "day.suggestions",
    );
    native_refuses(
        &prepare_setup(&INBOX_REDACTION),
        &["day", "suggestions"],
        "day.suggestions",
    );
}

#[test]
fn day_accept_all_and_dismiss_all_match_python() {
    strict(NOW);
    for setup in [&QUESTIONS_ONLY, &PLAIN] {
        let home = prepare_setup(setup);
        assert_same(
            &home,
            &["day", "accept-all", "grp-0000000000"],
            true,
            "day.accept-all",
        );
        assert_same(
            &home,
            &[
                "day",
                "dismiss-all",
                "grp-0000000000",
                "--yes",
                "--count",
                "2",
            ],
            true,
            "day.dismiss-all",
        );
    }
}

#[test]
fn plugin_inbox_groups_use_inherited_priorities_and_business_visibility() {
    use std::process::Command;

    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "inbox-groups-team-priority",
        cli: &[
            &["plugin", "add", "tests/fixtures/plugin-1249-team"],
            &[
                "work",
                "task",
                "Synthetic release notes",
                "--source",
                "agent",
                "--why",
                "Synthetic reason",
            ],
            &[
                "work",
                "task",
                "Synthetic release tests",
                "--source",
                "agent",
                "--why",
                "Synthetic reason",
            ],
            &[
                "work",
                "task",
                "Synthetic release checks",
                "--source",
                "agent",
                "--why",
                "Synthetic reason",
            ],
            &["day", "inbox"],
        ],
        files: &[(".plaintext", ""), ("settings.yaml", "timezone: Etc/UTC\n")],
    });
    native_checkout(&mut home);
    let path = home
        ._dir
        .path()
        .join("snap/data/plugins/demo-team/careerbrew-plugin.yaml");
    let manifest = std::fs::read_to_string(&path).unwrap();
    std::fs::write(
        path,
        format!("{manifest}\nsettings_defaults:\n  project_priority: ['alpha=*release*']\npolicy:\n  agent_may_read_business: true\n"),
    )
    .unwrap();
    let group = python_side(&home, &["day", "inbox", "group"], || {
        common::restore(&home);
        let mut probe = Command::new(common::repo().join(".venv/bin/python"));
        common::base(&mut probe, &home);
        let result = probe
        .args([
            "-c",
            "from careerbrew.day import inbox; group, = inbox.view()['groups']; assert (group['project'], group['priority'], group['count']) == ('alpha', 1, 3), group; print(group['id'])",
        ])
        .output()
        .unwrap();
        assert!(result.status.success(), "{result:?}");
        json!(String::from_utf8_lossy(&result.stdout).trim())
    });
    let group = group.as_str().unwrap();
    assert!(group.starts_with("grp-"), "{group}");
    assert_same(
        &home,
        &["day", "inbox"],
        true,
        "a plugin grant shows the inbox",
    );
    for sub in ["accept-all", "dismiss-all"] {
        let preview = &["day", sub, group];
        assert_same(&home, preview, true, "team-priority group preview");
        assert_same_tty(&home, preview, "team-priority preview on a terminal");
        assert_same(
            &home,
            &["day", sub, group, "--yes", "--count", "2"],
            true,
            "the approved count is stale",
        );
        assert_same(
            &home,
            &["day", sub, group, "--yes", "--count", "3"],
            true,
            "group decision with inherited project priority",
        );
    }
}

#[test]
fn day_accept_all_and_dismiss_all_refuse_what_they_cannot_match() {
    strict(NOW);
    for setup in [&INBOX_REDACTION, &INBOX_ODD] {
        let home = prepare_setup(setup);
        for sub in ["accept-all", "dismiss-all"] {
            native_refuses(&home, &["day", sub, "grp-0000000000"], "day group");
        }
    }
}

/// Negative control: accepting, dismissing and a missing id print, exit
/// and write differently.
#[test]
fn the_inbox_comparison_detects_a_planted_difference() {
    strict(NOW);
    let home = prepare_setup(&INBOX_HOME);
    let accepted = observe(&home, &["day", "accept", "plugin-b49eb357"], &Side::Native);
    let dismissed = observe(&home, &["day", "dismiss", "plugin-b49eb357"], &Side::Python);
    let missing = observe(&home, &["day", "accept", "missing-0000"], &Side::Python);
    assert_ne!(accepted.stdout, dismissed.stdout);
    assert_ne!(accepted.files, dismissed.files);
    assert_ne!(accepted.events, dismissed.events);
    assert_ne!(accepted, missing);
}

// ---------- day handoff (wave 8) ----------

/// Two items added today through Python (a fresh, sealed home).
const HANDOFF_SEALED: Setup = Setup {
    id: "handoff-sealed",
    cli: &[
        &[
            "day",
            "handoff",
            "add",
            "prs",
            "PR one",
            "--link",
            "https://example.com/pr/1",
        ],
        &["day", "handoff", "add", "waiting", "Wait for review"],
    ],
    files: &[],
};

/// The same two items in a plain-text data folder.
const HANDOFF_PLAIN: Setup = Setup {
    id: "handoff-plain",
    cli: &[
        &[
            "day",
            "handoff",
            "add",
            "prs",
            "PR one",
            "--link",
            "https://example.com/pr/1",
        ],
        &["day", "handoff", "add", "waiting", "Wait for review"],
    ],
    files: &[(".plaintext", "")],
};

/// Earlier days' files written by hand (keys in file order, an extra
/// field, an empty newer day), open questions, and the promise records: a
/// hand-added promises item with a tracked promise's link goes.
const HANDOFF_EARLIER: Setup = Setup {
    id: "handoff-earlier",
    cli: &[],
    files: &[
        (".plaintext", ""),
        (
            "day/handoff-2026-11-18.json",
            "{\"day\": \"2026-11-18\", \"items\": [{\"section\": \"gotchas\", \"id\": \"h-00000001\", \"text\": \"synthetic gotcha\", \"owner\": \"end-of-day\", \"recheck\": \"echo ok\"}, {\"id\": \"h-00000002\", \"section\": \"promises\", \"text\": \"hand promise\", \"link\": \"https://example.com/t/1\"}, {\"id\": \"h-00000003\", \"section\": \"calendar\", \"text\": \"standup\", \"link\": \"https://example.com/cal\"}, {\"id\": \"h-00000004\", \"section\": \"other\", \"text\": \"unknown section\"}]}",
        ),
        (
            "day/handoff-2026-11-19.json",
            "{\"day\": \"2026-11-19\", \"items\": []}",
        ),
        ("day/work-2026-11-20.json", QUESTIONS_TODAY),
        ("work/projects.yaml", PROJECTS_YAML),
    ],
};

#[test]
fn day_handoff_show_matches_python() {
    strict(NOW);
    let label = "day.handoff";
    for setup in [
        &PLAIN,
        &HANDOFF_SEALED,
        &HANDOFF_PLAIN,
        &HANDOFF_EARLIER,
        &PROMISES,
        &PROMISES_SEALED,
    ] {
        let home = prepare_setup(setup);
        for args in [
            &["day", "handoff", "show"][..],
            &["day", "handoff", "show", "--json"],
            &["day", "handoff", "show", "--today"],
            &["day", "handoff", "show", "--today", "--json"],
        ] {
            assert_same(&home, args, true, label);
        }
    }
}

#[test]
fn day_handoff_on_a_terminal_matches_python() {
    strict(NOW);
    for setup in [&HANDOFF_SEALED, &HANDOFF_PLAIN, &HANDOFF_EARLIER, &PROMISES] {
        let home = prepare_setup(setup);
        for args in [
            &["day", "handoff", "show"][..],
            &["day", "handoff", "show", "--json"],
            &["day", "handoff", "show", "--today"],
            &["day", "handoff", "add", "waiting", "Synthetic wait"],
            &["day", "handoff", "done", "h-absent"],
        ] {
            assert_same_tty(&home, args, &format!("tty {args:?}"));
        }
    }
    let mut latin = prepare_setup(&HANDOFF_PLAIN);
    with_env(&mut latin, "LC_ALL", "en_US.ISO8859-1");
    native_tty_refusal(&latin, &["day", "handoff", "show"], "not UTF-8");
}

#[test]
fn day_handoff_on_a_terminal_with_a_plugin_matches_python() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "handoff-tty-plugin",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-acme"]],
        files: &[(".plaintext", "")],
    });
    for args in [
        &["day", "handoff", "add", "waiting", "Synthetic wait"][..],
        &["day", "handoff", "done", "h-absent"],
        &["day", "handoff", "show"],
    ] {
        assert_same_tty(&home, args, &format!("plugin {args:?}"));
    }
}

#[test]
fn day_handoff_uses_the_plugin_business_grant() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "handoff-plugin-grant",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-1249-business"]],
        files: &[
            (".plaintext", ""),
            (
                "day/handoff-2026-11-20.json",
                r#"{"day":"2026-11-20","items":[{"id":"h-00000001","section":"waiting","text":"working on a synthetic handoff"}]}"#,
            ),
        ],
    });
    for args in [
        &["day", "handoff", "show", "--today"][..],
        &["day", "handoff", "show", "--today", "--json"],
    ] {
        assert!(assert_same(&home, args, true, "handoff business grant"));
    }
    let args = ["day", "handoff", "show", "--today"];
    let got = observe(&home, &args, &Side::Native);
    assert!(
        got.stdout.contains("[REDACTED] on a synthetic handoff"),
        "{got:?}"
    );
}

#[test]
fn day_handoff_add_and_done_match_python() {
    strict(NOW);
    let label = "day.handoff";
    let long = "z".repeat(201);
    let edge = "w".repeat(200);
    for setup in [&PLAIN, &HANDOFF_PLAIN, &HANDOFF_EARLIER] {
        let home = prepare_setup(setup);
        for args in [
            &["day", "handoff", "add", "prs", "PR one"][..],
            &[
                "day",
                "handoff",
                "add",
                "prs",
                "PR   one",
                "--link",
                "https://example.com/pr/2",
            ],
            &[
                "day",
                "handoff",
                "add",
                "lessons",
                "  a  synthetic\tlesson ",
            ],
            &["day", "handoff", "add", "gotchas", &edge],
            &[
                "day",
                "handoff",
                "add",
                "unverified",
                "caf\u{e9} \u{2014} na\u{ef}ve",
            ],
            &[
                "day",
                "handoff",
                "add",
                "projects",
                "one\u{1f}two\u{a0}three",
            ],
            &["day", "handoff", "done", "h-79b62677"],
            &["day", "handoff", "done", "h-8faff3ac"],
            &["day", "handoff", "done", "h-zzzzzzzz"],
        ] {
            assert_same(&home, args, true, label);
        }
    }
    // Errors print before any write, in a sealed home too.
    for setup in [&PLAIN, &HANDOFF_SEALED] {
        let home = prepare_setup(setup);
        for args in [
            &["day", "handoff", "add"][..],
            &["day", "handoff", "add", "prs"],
            &["day", "handoff", "add", "nowhere", "text"],
            &["day", "handoff", "add", "prs", "   "],
            &["day", "handoff", "add", "prs", &long],
            &["day", "handoff", "done"],
            &["day", "handoff", "done", "h-zzzzzzzz"],
        ] {
            assert_same(&home, args, true, label);
        }
    }
}

#[test]
fn day_handoff_done_closes_a_promise_like_python() {
    strict(NOW);
    let label = "day.handoff";
    for setup in [&PROMISES, &HANDOFF_EARLIER] {
        let home = prepare_setup(setup);
        for id in ["promise-aaaa1111", "promise-bbbb2222", "promise-missing"] {
            let args = ["day", "handoff", "done", id];
            assert_same(&home, &args, true, label);
            assert_same_tty(&home, &args, label);
        }
    }
}

#[test]
fn day_handoff_normalizes_repeated_items_before_removing_them() {
    strict(NOW);
    let home = prepare_setup(&HANDOFF_PLAIN);
    let path = home.data.join("day/handoff-2026-11-20.json");
    let read_items = || {
        let text = std::fs::read_to_string(&path).unwrap();
        serde_json::from_str::<serde_json::Value>(&text).unwrap()["items"]
            .as_array()
            .unwrap()
            .clone()
    };
    let before = read_items();
    for text in ["Synthetic gotcha", " Synthetic  gotcha "] {
        let out = observe_current(
            &home,
            &["day", "handoff", "add", "gotchas", text],
            &Side::Native,
        );
        assert_eq!(out.code, Some(0), "{out:?}");
    }
    let after = read_items();
    assert_eq!(&after[..before.len()], before.as_slice());
    assert_eq!(after.len(), before.len() + 1);
    let id = after.last().unwrap()["id"].as_str().unwrap();
    for code in [0, 2] {
        let out = observe_current(&home, &["day", "handoff", "done", id], &Side::Native);
        assert_eq!(out.code, Some(code), "{out:?}");
        assert_eq!(read_items(), before);
    }
}

#[test]
fn day_handoff_encrypted_changes_match_after_decryption() {
    strict(NOW);
    let home = prepare_setup(&HANDOFF_SEALED);
    for args in [
        &["day", "handoff", "add", "prs", "PR two"][..],
        &["day", "handoff", "done", "h-79b62677"],
    ] {
        let run = |side| {
            let result = observe(&home, args, side);
            assert_eq!(result.code, Some(0));
            let bytes = std::fs::read(home.data.join("day/handoff-2026-11-20.json")).unwrap();
            assert!(bytes.starts_with(careerbrew_vault::MAGIC));
            let key = std::fs::read_to_string(&home.key).unwrap();
            let plain = careerbrew_vault::open(Some(key.trim()), &bytes).unwrap();
            (oracle::result(&result), plain)
        };
        let expected = python_side(&home, args, || json!(run(&Side::Python)));
        assert_eq!(json!(run(&Side::Native)), expected);
        if oracle::recording() {
            assert_eq!(json!(run(&Side::Console)), expected);
        }
    }
}

#[test]
fn day_handoff_refuses_what_it_cannot_match() {
    strict(NOW);
    let label = "day.handoff";
    // A promise in a sealed project file.
    assert_same(
        &prepare_setup(&PROMISES_SEALED),
        &["day", "handoff", "done", "promise-aaaa1111"],
        true,
        label,
    );
    // Redaction could change the lines.
    native_refuses(
        &prepare_setup(&PROMISES_REDACTION),
        &["day", "handoff", "show"],
        label,
    );
    // Handoff reads and promise closure accept a project file in flow style.
    let flow = prepare_setup(&PROMISES_FLOW);
    for args in [
        &["day", "handoff", "show"][..],
        &["day", "handoff", "show", "--json"],
        &["day", "handoff", "done", "promise-aaaa1111"],
    ] {
        assert_same(&flow, args, true, label);
    }
    // A compact date is ignored. Show matches Python without reading the file.
    let odd = Setup {
        id: "handoff-odd",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("day/handoff-20261119.json", "{\"items\": []}"),
        ],
    };
    assert_same(
        &prepare_setup(&odd),
        &["day", "handoff", "show"],
        true,
        label,
    );
    let float = Setup {
        id: "handoff-float",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "day/handoff-2026-11-20.json",
                "{\"day\": \"2026-11-20\", \"items\": [{\"id\": \"h-1\", \"section\": \"prs\", \"text\": \"x\", \"n\": 1.5}]}",
            ),
        ],
    };
    native_refuses(
        &prepare_setup(&float),
        &["day", "handoff", "add", "prs", "PR two"],
        label,
    );
    // A non-text section in a stored item.
    let odd_item = Setup {
        id: "handoff-odd-item",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "day/handoff-2026-11-19.json",
                "{\"day\": \"2026-11-19\", \"items\": [{\"id\": \"h-1\", \"section\": 3, \"text\": \"x\"}]}",
            ),
        ],
    };
    native_refuses(
        &prepare_setup(&odd_item),
        &["day", "handoff", "show"],
        label,
    );
}

#[test]
fn closing_a_handoff_promise_keeps_a_writer_update() {
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    strict(NOW);
    let home = prepare_setup(&PROMISES);
    let projects = home.data.join("work/projects.yaml");
    let held = careerbrew_vault::lock::acquire_exact(&careerbrew_vault::lock::lock_path(&projects))
        .unwrap();
    let mut cmd = Command::new(common::BIN);
    common::base(&mut cmd, &home);
    let mut child = cmd
        .args(["day", "handoff", "done", "promise-aaaa1111"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let handoff_lock =
        careerbrew_vault::lock::lock_path(&home.data.join("day/handoff-2026-11-20.json"));
    let deadline = Instant::now() + Duration::from_secs(5);
    while !handoff_lock.exists() {
        if child.try_wait().unwrap().is_some() || Instant::now() > deadline {
            let _ = child.kill();
            panic!("the handoff did not take its lock");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let updated = PROJECTS_YAML.replace("Review the synthetic plan", "Updated by another writer");
    std::fs::write(&projects, updated).unwrap();
    drop(held);
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let saved = std::fs::read_to_string(projects).unwrap();
    assert!(saved.contains("title: Updated by another writer"));
    assert!(saved.contains("closed: done"));
}

/// Negative control: an added item and a missing id print, exit and write
/// differently; a show with and without `--json` print differently.
#[test]
fn the_handoff_comparison_detects_a_planted_difference() {
    strict(NOW);
    let home = prepare_setup(&HANDOFF_PLAIN);
    let added = observe(
        &home,
        &["day", "handoff", "add", "prs", "PR two"],
        &Side::Native,
    );
    let dropped = observe(
        &home,
        &["day", "handoff", "done", "h-79b62677"],
        &Side::Python,
    );
    let missing = observe(
        &home,
        &["day", "handoff", "done", "h-zzzzzzzz"],
        &Side::Python,
    );
    assert_ne!(added.stdout, dropped.stdout);
    assert_ne!(added.files, dropped.files);
    assert_ne!(added.code, missing.code);
    let shown = observe(&home, &["day", "handoff", "show", "--today"], &Side::Native);
    let json = observe(
        &home,
        &["day", "handoff", "show", "--today", "--json"],
        &Side::Python,
    );
    assert_ne!(shown.stdout, json.stdout);
}

// ---------- day next and day plan (wave 9) ----------

/// The plan `day plan` builds at NOW in a home with default work hours.
const BUILT_PLAN: &str = "{\n  \"calendar_connected\": false,\n  \"calendar_errors\": [],\n  \"calibration\": 1.0,\n  \"day\": \"2026-11-20\",\n  \"focus_minutes\": 408,\n  \"free_minutes\": 510,\n  \"meetings\": [],\n  \"schedule\": [],\n  \"unplaced\": []\n}";

const PLAN_LATE: Setup = Setup {
    id: "plan-late",
    cli: &[],
    files: &[(".plaintext", ""), ("settings.yaml", "work_end: '08:30'\n")],
};

const PLAN_AT_END: Setup = Setup {
    id: "plan-at-end",
    cli: &[],
    files: &[(".plaintext", ""), ("settings.yaml", "work_end: '09:00'\n")],
};

const PLAN_ONE_MINUTE: Setup = Setup {
    id: "plan-one-minute",
    cli: &[],
    files: &[
        (".plaintext", ""),
        (
            "settings.yaml",
            "work_end: '09:01'\nrun_pages: false\ntimezone: Etc/UTC\n",
        ),
    ],
};

const PLAN_STARTED: Setup = Setup {
    id: "plan-started",
    cli: &[],
    files: &[
        (".plaintext", ""),
        ("settings.yaml", "work_start: '07:45'\nwork_end: '16:10'\n"),
    ],
};

const PLAN_STORED: Setup = Setup {
    id: "plan-stored",
    cli: &[],
    files: &[
        (".plaintext", ""),
        (
            "day/plan-2026-11-20.json",
            "{\"day\": \"2026-11-20\", \"schedule\": []}",
        ),
    ],
};

const PLAN_EMPTY_FILE: Setup = Setup {
    id: "plan-empty-file",
    cli: &[],
    files: &[(".plaintext", ""), ("day/plan-2026-11-20.json", "{}")],
};

const PLAN_SAME: Setup = Setup {
    id: "plan-same",
    cli: &[],
    files: &[
        (".plaintext", ""),
        ("settings.yaml", "run_pages: false\n"),
        ("day/plan-2026-11-20.json", BUILT_PLAN),
    ],
};

const PLAN_PAGES_OFF: Setup = Setup {
    id: "plan-pages-off",
    cli: &[],
    files: &[
        (".plaintext", ""),
        ("settings.yaml", "run_pages: false\ntimezone: Etc/UTC\n"),
    ],
};

const PLAN_NO_ROOM: Setup = Setup {
    id: "plan-no-room",
    cli: &[],
    files: &[
        (".plaintext", ""),
        (
            "settings.yaml",
            "work_start: '10:00'\nwork_end: '09:30'\nrun_pages: false\n",
        ),
    ],
};

const PLAN_ZONE: Setup = Setup {
    id: "plan-zone",
    cli: &[],
    files: &[
        (".plaintext", ""),
        (
            "settings.yaml",
            "run_pages: false\ntimezone: America/New_York\n",
        ),
    ],
};

const PLAN_TASKS: Setup = Setup {
    id: "plan-tasks",
    cli: &[],
    files: &[
        (".plaintext", ""),
        ("settings.yaml", "run_pages: false\n"),
        (
            "work/tasks.yaml",
            "tasks:\n- id: t1\n  title: synthetic task\n  estimate_h: 1\n",
        ),
    ],
};

const PLAN_SCHEDULED: Setup = Setup {
    id: "plan-scheduled",
    cli: &[],
    files: &[
        (".plaintext", ""),
        (
            "day/plan-2026-11-20.json",
            "{\"day\": \"2026-11-20\", \"schedule\": [{\"task\": \"t9\", \"title\": \"x\", \"reason\": \"y\"}]}",
        ),
    ],
};

const PLAN_OTHER_SETTING: Setup = Setup {
    id: "plan-other-setting",
    cli: &[],
    files: &[
        (".plaintext", ""),
        (
            "settings.yaml",
            "run_pages: false\nproject_priority: [alpha]\n",
        ),
    ],
};

const PLAN_SEXAGESIMAL: Setup = Setup {
    id: "plan-sexagesimal",
    cli: &[],
    files: &[(".plaintext", ""), ("settings.yaml", "work_end: 17:30\n")],
};

const PLAN_SEALED: Setup = Setup {
    id: "plan-sealed",
    cli: &[],
    files: &[("settings.yaml", "run_pages: false\n")],
};

#[test]
fn a_study_goal_does_not_need_a_task_file() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "study-before-tasks",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "run_pages: false\n"),
            ("goals.yaml", "queue:\n- {id: graphs, kind: learn, title: Study graphs, topics: [graphs], minutes_per_day: 90}\n"),
        ],
    });
    for command in ["plan", "next"] {
        let (answer, _) = compare_live(&home, &["day", command], true, "study before tasks");
        assert_eq!(answer.code, Some(0));
        if command == "next" {
            assert!(answer.stdout.contains("careerbrew teach next"));
        }
        let saved = std::fs::read(home.data.join("day/plan-2026-11-20.json")).unwrap();
        let plan: serde_json::Value = serde_json::from_slice(&saved).unwrap();
        assert!(plan["schedule"][0]["task"]
            .as_str()
            .unwrap()
            .starts_with("goal:"));
        assert!(!home.data.join("day/suggestions.jsonl").exists());
        assert!(!home.data.join("work/tasks.yaml").exists());
    }
}

#[test]
fn a_goal_without_an_id_is_planned() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "study-missing-id",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "run_pages: false\n"),
            (
                "goals.yaml",
                "queue: [{kind: learn, title: Study graphs}]\n",
            ),
        ],
    });
    // Python prints and saves the same for both.
    for (command, said) in [("plan", "goal:lesson"), ("next", "Study now")] {
        restore(&home);
        let got = observe(&home, &["day", command], &Side::Native);
        assert_eq!(got.code, Some(0), "{command}: {}", got.stdout);
        assert!(got.stdout.contains(said), "{command}: {}", got.stdout);
        assert!(home.data.join("day/plan-2026-11-20.json").exists());
    }
}

#[test]
fn day_next_matches_python() {
    strict(NOW);
    assert_same(
        &prepare_setup(&PLAN_TASKS),
        &["day", "next"],
        true,
        "suggest a scheduled task",
    );
    let kept = prepare_setup(&Setup {
        id: "kept-suggestion",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "work/tasks.yaml",
                "tasks:\n- id: t1\n  title: synthetic task\n  estimate_h: 1\n",
            ),
            (
                "day/plan-2026-11-20.json",
                r#"{"schedule":[{"task":"t1","reason":"due today","title":"synthetic task"}]}"#,
            ),
        ],
    });
    assert_same(&kept, &["day", "next"], true, "preserve the stored reason");
    let label = "day.next";
    for setup in [
        &PLAIN,
        &PLAN_LATE,
        &PLAN_AT_END,
        &PLAN_ONE_MINUTE,
        &PLAN_STARTED,
        &PLAN_STORED,
        &PLAN_EMPTY_FILE,
        &PLAN_SAME,
        &PLAN_NO_ROOM,
        &PLAN_ZONE,
    ] {
        let home = prepare_setup(setup);
        assert_same(
            &home,
            &["day", "next"],
            true,
            &format!("{label} in {}", setup.id),
        );
    }
}

#[test]
fn day_next_refuses_what_it_cannot_match() {
    strict(NOW);
    let label = "day.next";
    for setup in [&REDACTION, &PLAN_SCHEDULED] {
        refuses(&prepare_setup(setup), &["day", "next"], label);
    }
    let args = ["day", "next"];
    assert_same(&prepare_setup(&PLAN_OTHER_SETTING), &args, true, label);
    let home = prepare_setup(&PLAN_SEXAGESIMAL);
    oracle::native_stop(&home, &args, label);
    restore(&home);
    assert_damage(
        &home,
        &args,
        r#"error: settings.yaml, line 1: work_end must be HH:MM, for example 09:00 (fix: careerbrew config set work_end "08:00"). Nothing was changed."#,
    );
    assert_same(&prepare_setup(&PLAN_SEALED), &["day", "next"], true, label);
}

#[test]
fn day_planner_uses_a_configured_outlook_calendar() {
    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "outlook-day-planning",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n"),
            (
                "work/connectors.yaml",
                "connectors:\n- kind: outlook\n  token: env:CB_SYNTH_CALENDAR\n",
            ),
        ],
    });
    let fixtures = home._dir.path().join("http");
    let graph = fixtures.join("graph.microsoft.com");
    std::fs::create_dir_all(&graph).unwrap();
    std::fs::write(
        graph.join("v1.0_me_calendarView.json"),
        r#"{"value":[{"id":"meeting-1","subject":"Synthetic meeting","start":{"dateTime":"2026-11-20T08:30:00"},"end":{"dateTime":"2026-11-20T09:30:00"}}]}"#,
    )
    .unwrap();
    with_env(
        &mut home,
        "CAREERBREW_HTTP_FIXTURES",
        fixtures.to_str().unwrap(),
    );
    with_env(&mut home, "CB_SYNTH_CALENDAR", "synthetic");
    let (next, _) = compare_live(&home, &["day", "next"], true, "Outlook meeting in progress");
    assert!(next.stdout.contains("You are in a meeting"), "{next:?}");
    assert_same(
        &home,
        &["day", "plan"],
        true,
        "Outlook busy block in day plan",
    );
}

#[test]
fn a_failed_outlook_read_adds_a_note_like_python() {
    use std::os::unix::fs::PermissionsExt;
    strict(NOW);
    const ENV: &str = "connectors:\n- {kind: outlook, auth: device, client_id: synthetic, token: 'env:CB_SYNTH_REFRESH'}\n";
    const KEYCHAIN: &str = "connectors:\n- {kind: outlook, auth: device, client_id: synthetic, token: 'keychain:cb.synthetic'}\n";
    const TOKEN: &str =
        r#"{"access_token":"synthetic","refresh_token":"synthetic","expires_in":3600}"#;
    const DOWN: &str = r#"{"__status":503}"#;
    const ENDED: &str = r#"{"error":"invalid_grant"}"#;
    let cases: [(&str, &str, Option<&str>, Option<&str>); 4] = [
        ("outlook-offline", ENV, None, None),
        ("outlook-expired", ENV, Some(ENDED), None),
        ("outlook-server-error", ENV, Some(TOKEN), Some(DOWN)),
        ("outlook-locked-keychain", KEYCHAIN, Some(TOKEN), None),
    ];
    // Every case runs, so one run shows every difference.
    let mut differ = Vec::new();
    for (id, connectors, token, graph) in cases {
        for args in [
            &["day", "next"][..],
            &["day", "plan"],
            &["work", "focus"],
            &["day", "pm-grade"],
            &["day", "send"],
            &["day", "log"],
        ] {
            // A project priority sends the grade and the send to the route
            // that saves the day first. That route reads Outlook.
            let settings = if matches!(args[1], "pm-grade" | "send") {
                "timezone: Etc/UTC\nrun_pages: false\nproject_priority: ['alpha=*task*']\n"
            } else {
                "timezone: Etc/UTC\nrun_pages: false\n"
            };
            let files = [
                (".plaintext", ""),
                ("settings.yaml", settings),
                ("work/connectors.yaml", connectors),
            ];
            let mut home = prepare_setup(&Setup {
                id,
                cli: &[],
                files: Box::leak(Box::new(files)),
            });
            let fixtures = home._dir.path().join("http");
            for (host, file, body) in [
                (
                    "login.microsoftonline.com",
                    "organizations_oauth2_v2.0_token.json",
                    token,
                ),
                ("graph.microsoft.com", "v1.0_me_calendarView.json", graph),
            ] {
                let folder = fixtures.join(host);
                std::fs::create_dir_all(&folder).unwrap();
                if let Some(body) = body {
                    std::fs::write(folder.join(file), body).unwrap();
                }
            }
            let bin = home._dir.path().join("fake-bin");
            std::fs::create_dir_all(&bin).unwrap();
            let security = bin.join("security");
            std::fs::write(&security, "#!/bin/sh\nexit 36\n").unwrap();
            std::fs::set_permissions(&security, std::fs::Permissions::from_mode(0o755)).unwrap();
            let tools = std::env::var("CAREERBREW_TEST_TOOL_PATH")
                .unwrap_or_else(|_| "/usr/bin:/bin".into());
            let path = format!("{}:{tools}", bin.display());
            with_env(&mut home, "PATH", &path);
            with_env(
                &mut home,
                "CAREERBREW_HTTP_FIXTURES",
                fixtures.to_str().unwrap(),
            );
            with_env(&mut home, "CB_SYNTH_REFRESH", "synthetic");
            let label = format!("{id} {}", args.join(" "));
            let run = std::panic::AssertUnwindSafe(|| assert_same(&home, args, true, &label));
            if std::panic::catch_unwind(run).is_err() {
                differ.push(label);
            }
        }
    }
    assert!(differ.is_empty(), "differ from Python: {differ:?}");
}

/// A stored token that does not resolve: the note, then the command finishes.
#[test]
fn a_calendar_token_that_does_not_resolve_is_a_note_like_python() {
    strict(NOW);
    for files in [
        [
            (".plaintext", ""),
            ("settings.yaml", "run_pages: false\n"),
            (
                "day/calendars.yaml",
                "calendars:\n- {kind: graph, token: 'keychain:careerbrew.graph.synthetic'}\n",
            ),
        ],
        [
            (".plaintext", ""),
            ("settings.yaml", "run_pages: false\n"),
            (
                "work/sources.yaml",
                "sources:\n- {kind: outlook, token: 'env:SYNTHETIC_OUTLOOK'}\n",
            ),
        ],
    ] {
        let home = prepare_setup(&Setup {
            id: "calendar-no-token",
            cli: &[],
            files: Box::leak(Box::new(files)),
        });
        for args in [&["day", "next"][..], &["day", "plan"], &["work", "focus"]] {
            assert_same(&home, args, true, "calendar token");
        }
    }
}

#[test]
fn day_planner_uses_the_selected_promotion_level() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "day-plan-staff-target",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\ntarget_level: staff\n"),
            ("work/tasks.yaml", "tasks:\n- {id: t1, title: Synthetic task, estimate_h: 1, competencies: [design]}\n"),
        ],
    });
    for args in [&["day", "next"][..], &["day", "plan"]] {
        assert_same(&home, args, true, "day planner staff target");
    }
}

#[test]
fn day_next_suggests_an_open_ask_or_a_note_for_shipped_work() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "next-ask-or-note",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n"),
            ("work/feed/events.jsonl", "{\"id\":\"review-1\",\"kind\":\"review\",\"actor\":\"other\",\"triage\":\"act\",\"title\":\"Review synthetic update\",\"url\":\"https://example.com/reviews/1\",\"at\":\"2026-11-20T08:30:00Z\"}\n"),
        ],
    });
    let expected = compare_live(&home, &["day", "next"], true, "an open review request").0;
    assert!(
        expected.stdout.contains("Start reviewing this request"),
        "{expected:?}"
    );
    let snap = home._dir.path().join("snap/data/day");
    std::fs::create_dir_all(&snap).unwrap();
    std::fs::write(
        snap.join("2026-11-20.jsonl"),
        "{\"id\":\"change-1\",\"kind\":\"commit\",\"title\":\"Synthetic update\"}\n",
    )
    .unwrap();
    let expected = compare_live(
        &home,
        &["day", "next"],
        true,
        "shipped work before an open ask",
    )
    .0;
    assert!(
        expected.stdout.contains("You shipped work today"),
        "{expected:?}"
    );
}

#[test]
fn day_plan_matches_python() {
    strict(NOW);
    assert_same(
        &prepare_setup(&PLAN_TASKS),
        &["day", "plan"],
        true,
        "scheduled task",
    );
    let linked = prepare_setup(&Setup {
        id: "ranked-daily-plan",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "settings.yaml",
                "timezone: Etc/UTC\nrun_pages: false\nproject_priority: [alpha]\n",
            ),
            (
                "work/projects.yaml",
                "projects: {alpha: {title: Synthetic, tasks: [t1], sources: []}}\n",
            ),
            (
                "work/tasks.yaml",
                "tasks: [{id: t1, title: Synthetic task, status: open, estimate_h: 1}]\n",
            ),
        ],
    });
    for args in [&["day", "plan"][..], &["day", "next"]] {
        assert_same(&linked, args, true, "ranked linked task");
    }
    assert_same(
        &linked,
        &["day", "log"],
        true,
        "day log with a ranked project",
    );
    let label = "day.plan";
    for setup in [
        &PLAN_PAGES_OFF,
        &PLAN_ONE_MINUTE,
        &PLAN_SAME,
        &PLAN_NO_ROOM,
        &PLAN_ZONE,
    ] {
        let home = prepare_setup(setup);
        for args in [
            &["day", "plan"][..],
            &["day", "plan", "--date", "2026-11-20"],
            &["day", "plan", "--date", ""],
        ] {
            assert_same(&home, args, true, &format!("{label} in {}", setup.id));
        }
    }
    for setup in [&PLAN_ZONE, &PLAN_PAGES_OFF, &PLAN_TASKS] {
        let home = prepare_setup(setup);
        for date in ["2026-11-23", "2026-06-15", "20261121", "2026-W48"] {
            assert_same(&home, &["day", "plan", "--date", date], true, date);
        }
    }
}

#[test]
fn afternoon_day_plan_matches_python() {
    strict(NOW);
    for setup in [&PLAN_TASKS, &PLAN_PAGES_OFF] {
        let mut home = prepare_setup(setup);
        with_env(&mut home, "CAREERBREW_NOW", "2026-11-20T15:00:01");
        assert_same(&home, &["day", "plan"], true, setup.id);
    }
    let mut home = prepare_setup(&PLAN_PAGES_OFF);
    with_env(&mut home, "CAREERBREW_NOW", "2026-11-20T15:00:01");
    for date in ["2026-11-20", "2026-11-23"] {
        assert_same(&home, &["day", "plan", "--date", date], true, date);
    }
}

#[test]
fn day_plan_refuses_what_it_cannot_match() {
    strict(NOW);
    let label = "day.plan";
    // Run pages on (the default): the native run writes the same page.
    assert_same(&prepare_setup(&PLAIN), &["day", "plan"], true, label);
    assert_same(&prepare_setup(&PLAN_SEALED), &["day", "plan"], true, label);
    assert_same(
        &prepare_setup(&PLAN_OTHER_SETTING),
        &["day", "plan"],
        true,
        label,
    );
    // An impossible day raises in Python.
    let utc = prepare_setup(&PLAN_PAGES_OFF);
    native_refuses(&utc, &["day", "plan", "--date", "2026-02-30"], label);
}

/// A page file the run cannot replace refuses before the plan file and the
/// `day.plan` event row.
#[test]
fn day_plan_refuses_a_read_only_page_before_it_writes() {
    strict(NOW);
    let home = prepare_setup(&PLAIN);
    for name in ["latest.html", "latest.json"] {
        restore(&home);
        let page = home.data.join("out/reports").join(name);
        std::fs::create_dir_all(page.parent().unwrap()).unwrap();
        std::fs::write(&page, "{}").unwrap();
        let mut mode = std::fs::metadata(&page).unwrap().permissions();
        mode.set_readonly(true);
        std::fs::set_permissions(&page, mode).unwrap();
        let mut before = Vec::new();
        walk(&home.data, &home.data, &mut before);
        let got = observe_current(&home, &["day", "plan"], &Side::Native);
        assert_eq!(got.code, Some(64), "{name}: served");
        assert!(got.stdout.is_empty() && got.events.is_empty(), "{name}");
        let mut after = got.files;
        before.sort();
        after.sort();
        assert_eq!(after, before, "{name}: wrote");
    }
}

/// The comparison sees a difference the handlers must not hide: an
/// answer after work end and one with free minutes differ in stdout, and
/// a stored plan and a built one differ in files and events.
#[test]
fn the_planner_comparison_detects_a_planted_difference() {
    strict(NOW);
    let late = observe(&prepare_setup(&PLAN_LATE), &["day", "next"], &Side::Native);
    let open = observe(&prepare_setup(&PLAIN), &["day", "next"], &Side::Python);
    assert_ne!(late.stdout, open.stdout);
    let stored = observe(
        &prepare_setup(&PLAN_STORED),
        &["day", "next"],
        &Side::Native,
    );
    assert_eq!(stored.stdout, open.stdout);
    assert_ne!(stored.files, open.files);
    assert_ne!(stored.events, open.events);
}

const SAY_HOME: Setup = Setup {
    id: "say-terms",
    cli: &[],
    files: &[(".plaintext", ""), SAY_TERMS],
};

const SAY_PLAN: Setup = Setup {
    id: "say-plan",
    cli: &[],
    files: &[
        (".plaintext", ""),
        ("settings.yaml", "run_pages: false\ntimezone: Etc/UTC\n"),
        SAY_TERMS,
    ],
};

/// One running loop, and a term (`pass running`) that matches across the
/// line break between two `say` texts of `day loop status`.
const SAY_LOOP: Setup = Setup {
    id: "say-loop",
    cli: &[&["day", "loop", "add", "--kind", "cron", "--id", "c1"]],
    files: &[
        (".plaintext", ""),
        ("sensitive-terms.txt", "pass running\nloop\n"),
    ],
};

/// Every command prints through `say`: with terms to redact, the native
/// lines are Python's lines. A `--json` text printed with `print` stays as
/// it is.
#[test]
fn lines_are_redacted_as_say_does() {
    strict(NOW);
    let home = prepare_setup(&SAY_HOME);
    let native = |home: &Home, args: &[&str]| observe(home, args, &Side::Native).stdout;
    let cases: [(&[&str], &str); 13] = [
        (
            &["day", "wrap"],
            "[REDACTED]: 17:00; end 17:30. Explicit careerbrew day end ends now, including while held.\n",
        ),
        (&["day", "question", "list"], "[REDACTED]: 0 open\n"),
        // An `error:` line is one `say` text too.
        (
            &["day", "question", "close", "q-missing"],
            "error: [REDACTED] question q-missing (see: careerbrew day question list) (breaks US-104)\n",
        ),
        (
            &["day", "loop", "status"],
            "watch [REDACTED]: 0 measured pass(es), every 300 s; next pass at not armed; re-arm: careerbrew day [REDACTED] pass\n0 [REDACTED](s) running; end of day: careerbrew day [REDACTED] end\n",
        ),
        (
            &["day", "loop", "add", "--kind", "cron", "--id", "c9", "--step", "standup"],
            "[REDACTED] cron c9: end of day checks it stopped (careerbrew day [REDACTED] end)\n",
        ),
        (
            &["day", "loop", "end"],
            "end of day: 0 stopped, 0 [REDACTED](s) running\n",
        ),
        (
            &["day", "history"],
            "work day [REDACTED] 2026-11-14 to 2026-11-20: 0 day(s), 0 step(s)\n",
        ),
        (
            &["work", "promise", "scan"],
            "[REDACTED]s: 0 new from 0 sent message(s) still kept\n",
        ),
        (&["day", "suggestions"], "no plugin [REDACTED]s\n"),
        (
            &["day", "accept-all", "grp-0000000000"],
            "[REDACTED] [REDACTED] grp-0000000000 (see: careerbrew day inbox)\n",
        ),
        (
            &["day", "handoff", "show"],
            "[REDACTED]: none from an earlier day\n",
        ),
        (
            &["day", "handoff", "add", "nowhere", "text"],
            "error: unknown section 'nowhere'; use one of: calendar, prs, waiting, [REDACTED], [REDACTED]s, unverified, lessons, gotchas, projects (breaks US-85)\n",
        ),
        (
            &["day", "next"],
            "next: 510 min free and [REDACTED]: review a PR or clear your inbox.\n",
        ),
    ];
    for (args, line) in cases {
        assert!(assert_same(&home, args, true, "say-terms"), "{args:?}");
        assert_eq!(native(&home, args), line, "{args:?}");
    }
    for args in [
        &["day", "wrap", "--json"][..],
        &["day", "loop", "status", "--json"],
        &["day", "handoff", "show", "--json"],
    ] {
        assert!(assert_same(&home, args, true, "say-terms json"), "{args:?}");
        assert!(!native(&home, args).contains("[REDACTED]"), "{args:?}");
    }
    let plan = prepare_setup(&SAY_PLAN);
    assert!(assert_same(&plan, &["day", "plan"], true, "say-plan"));
    assert_eq!(
        native(&plan, &["day", "plan"]),
        "[REDACTED] 2026-11-20: 0 meeting(s), 510 free min, 408 focus min, estimates x1.0\n"
    );
    // Read and write commands redact each say message separately.
    let running = prepare_setup(&SAY_LOOP);
    assert_same(
        &running,
        &["day", "loop", "status"],
        true,
        "say-loop status",
    );
    assert!(assert_same(
        &running,
        &["day", "loop", "end"],
        true,
        "say-loop end"
    ));
    assert_eq!(
        native(&running, &["day", "loop", "end"]),
        "  still running cron c1 (since 09:00 on 2026-11-20): stop it with its own tool, then careerbrew day [REDACTED] stop --id c1\nend of day: 0 stopped, 1 [REDACTED](s) running\n"
    );
}

#[test]
fn a_plugin_without_a_business_grant_is_served() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "guard-16-plugin",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-acme"]],
        files: &[(".plaintext", ""), ("settings.yaml", "timezone: Etc/UTC\n")],
    });
    for args in [
        &["day", "question", "list"][..],
        &["day", "handoff", "show"][..],
    ] {
        assert!(assert_same(&home, args, true, "plugin home"), "{args:?}");
    }
}

#[test]
fn a_plugin_that_grants_business_reading_matches_python() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "guard-16-grant",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-1249-business"]],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            ("day/work-2026-11-20.json", QUESTIONS_TODAY),
        ],
    });
    for args in [
        &["day", "question", "list"][..],
        &["day", "question", "list", "--json"],
        &["day", "question", "close", "q-aaaa1111"],
    ] {
        assert!(assert_same(&home, args, true, "plugin grant"));
        assert_same_tty(&home, args, "terminal and plugin grant");
    }
}

#[test]
fn a_plugin_that_grants_business_reading_shows_handoff_promises() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "handoff-business-grant",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-1249-business"]],
        files: PROMISES.files,
    });
    let args = &["day", "handoff", "show", "--today", "--json"];
    let (want, _) = compare_live(&home, args, true, "handoff with policy grant");
    assert!(want.stdout.contains("Send the synthetic report"));
    assert_same(
        &home,
        &["day", "handoff", "done", "promise-aaaa1111"],
        true,
        "close a handoff promise with a plugin",
    );
}

/// Private terms that occur in the stored text of the terminal reads (#1420).
const TERMINAL_FILES: &[(&str, &str)] = &[
    ("settings.yaml", "timezone: Etc/UTC\n"),
    ("sensitive-terms.txt", "Synthetic\nzeta\n"),
    (
        "work/sessions.json",
        r#"{"claims": [{"at": "2026-11-20T08:00:00+00:00", "resource": "slack-draft:C999/1", "session": "sess-7", "until": "2026-11-21T23:00:00+00:00"}], "sessions": [{"day": "2026-11-20", "ended": "", "id": "sess-7", "project": "synth", "started": "2026-11-20T08:00:00+00:00"}]}"#,
    ),
    (
        "work/agents/events.jsonl",
        "{\"agent\": \"bot\", \"at\": \"2026-11-19T12:00:00+00:00\", \"project\": \"synth\", \"run\": \"r-1\", \"status\": \"running\", \"title\": \"Synthetic step\", \"url\": \"https://example.com/r1\"}\n",
    ),
    (
        "drafts/c283d17aeab8d626409a5aa3.txt",
        "Saved reply for the Synthetic chat.\n",
    ),
    ("work/team.yaml", "team:\n- name: Synthetic Sam\n  chat: U0SAM\n"),
    (
        "day/work-2026-11-20.json",
        "{\"day\": \"2026-11-20\", \"handled\": {}, \"questions\": [{\"closed\": \"\", \"closedAt\": \"\", \"createdAt\": \"2026-11-20T08:10:00+00:00\", \"id\": \"q-aaaa1111\", \"options\": [\"yes\", \"no\"], \"pick\": \"no\", \"recheck\": \"\", \"source\": \"agent\", \"step\": \"inbox\", \"text\": \"Synthetic ask\"}], \"rows\": []}",
    ),
    (
        "day/inbox.json",
        r#"{"items": [{"data": {"project": "Synthetic"}, "decided_at": "2026-11-19T11:00:00+00:00", "id": "source-1", "kind": "source", "status": "dismissed", "type": "proposal"}]}"#,
    ),
];

#[test]
fn terminal_reads_redact_private_terms_as_python_does() {
    strict(NOW);
    let full = prepare_setup(&Setup {
        id: "tty-terms",
        cli: &[&["machine", "set", "personal"], &["data", "encrypt"]],
        files: TERMINAL_FILES,
    });
    for args in [
        &["draft", "show", "chat:a1"][..],
        &["work", "claim", "list"],
        &["work", "agent", "show"],
        &["work", "agent", "show", "--json"],
        &["work", "team", "list"],
        &["day", "question", "list"],
        &["signals"],
        &["signals", "--json"],
        &["data", "show", "work/team.yaml"],
    ] {
        assert_same_tty(&full, args, &format!("terms {args:?}"));
    }
    // `day history` serves only a home with nothing else for the plan to read.
    let history = prepare_setup(&Setup {
        id: "tty-terms-history",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            ("sensitive-terms.txt", "zeta\n"),
            (
                "day/work-history.json",
                "{\"days\": {\"2026-11-19\": {\"/zeta\": {\"seconds\": 3700, \"status\": \"failed\"}}}}",
            ),
        ],
    });
    for args in [&["day", "history"][..], &["day", "history", "--json"]] {
        assert_same_tty(&history, args, &format!("terms history {args:?}"));
    }
}

/// `work session list` and `work promise list` on a terminal (#1420).
/// A home with these files for one terminal list case. `Setup` holds static
/// slices, so each case leaks its own small list.
fn list_home(id: &'static str, files: &[(&'static str, String)]) -> Home {
    let mut all = vec![("settings.yaml", "timezone: Etc/UTC\n")];
    for (name, text) in files {
        all.push((*name, Box::leak(text.clone().into_boxed_str())));
    }
    prepare_setup(&Setup {
        id,
        cli: &[&["machine", "set", "personal"], &["data", "encrypt"]],
        files: Box::leak(all.into_boxed_slice()),
    })
}

fn tty_sessions(handoff: &str) -> (&'static str, String) {
    // Two rows with one day and one start time: the stored order decides.
    let rows: Vec<_> = ["sess-7", "sess-8"]
        .iter()
        .map(|id| {
            serde_json::json!({"day": "2026-11-20", "ended": "", "handoff": handoff, "id": id,
                "project": "synth-zeta", "started": "2026-11-20T08:00:00+00:00"})
        })
        .collect();
    (
        "work/sessions.json",
        serde_json::json!({"claims": [], "sessions": rows}).to_string(),
    )
}

fn tty_promise(title: &str, to: &str, project: &str, promise: &str) -> (&'static str, String) {
    (
        "work/projects.yaml",
        format!(
            "projects:\n  promise-synth:\n    kind: promise\n    title: {title}\n{project}    promise:\n      to: {to}\n      due: '2026-11-19'\n      made_at: '2026-11-10T09:00:00+00:00'\n{promise}"
        ),
    )
}

#[test]
fn terminal_session_lists_keep_order_and_long_or_broken_handoffs() {
    strict(NOW);
    let long = "Synthetic zeta ".repeat(600);
    for (id, handoff) in [
        ("tty-sessions-long", long.as_str()),
        (
            "tty-sessions-break",
            "Synthetic first line\nzeta second line",
        ),
    ] {
        let home = list_home(id, &[tty_sessions(handoff)]);
        assert_same_tty(&home, &["work", "session", "list"], id);
        assert_same_tty(&home, &["work", "session", "list", "--json"], id);
    }
    let empty = list_home("tty-sessions-none", &[]);
    for args in [
        &["work", "session", "list"][..],
        &["work", "session", "list", "--json"],
    ] {
        assert_same_tty(&empty, args, &format!("no sessions {args:?}"));
    }
}

#[test]
fn promises_match_python_on_a_clock_change_day() {
    strict(NOW);
    let mut home = prepare_setup(&PROMISES);
    std::fs::write(
        home._dir.path().join("snap/data/settings.yaml"),
        "timezone: America/New_York\n",
    )
    .unwrap();
    with_env(&mut home, "CAREERBREW_NOW", "2026-11-01T10:20:00");
    for args in [
        &["work", "promise", "list", "--json"][..],
        &[
            "work",
            "promise",
            "step",
            "promise-aaaa1111",
            "research",
            "Read the synthetic note",
        ],
        &["work", "promise", "done", "promise-aaaa1111"],
    ] {
        assert_same(&home, args, true, "local promise date at clock change");
    }
}

#[test]
fn terminal_promise_lists_match_python_with_pasted_whitespace() {
    strict(NOW);
    for (id, title, to) in [
        ("tty-promise-break", "\"Synthetic\\npromise\"", "Sam"),
        ("tty-promise-tab", "Synthetic", "\"Sam\\tExample\""),
    ] {
        let home = list_home(id, &[tty_promise(title, to, "", "")]);
        assert_same_tty(&home, &["work", "promise", "list"], id);
        assert_same_tty(&home, &["work", "promise", "list", "--json"], id);
    }
}

#[test]
fn terminal_promise_lists_cover_odd_titles_closed_rows_and_none() {
    strict(NOW);
    let number = list_home("tty-promise-number", &[tty_promise("7", "Sam", "", "")]);
    for args in [
        &["work", "promise", "list"][..],
        &["work", "promise", "list", "--json"],
    ] {
        native_tty_refusal(&number, args, &format!("number title {args:?}"));
    }
    let untitled = list_home("tty-promise-untitled", &[tty_promise("''", "Sam", "", "")]);
    let closed = list_home(
        "tty-promise-closed",
        &[tty_promise(
            "Synthetic zeta promise",
            "Sam",
            "    archived_at: '2026-11-18T09:00:00+00:00'\n",
            "      closed: done\n",
        )],
    );
    let none = list_home("tty-promise-none", &[]);
    for (home, label) in [
        (&untitled, "empty title"),
        (&closed, "closed"),
        (&none, "none"),
    ] {
        for args in [
            &["work", "promise", "list"][..],
            &["work", "promise", "list", "--json"],
            &["work", "promise", "list", "--all"],
            &["work", "promise", "list", "--all", "--json"],
        ] {
            assert_same_tty(home, args, &format!("{label} {args:?}"));
        }
    }
}

const TERMINAL_LIST_FILES: &[(&str, &str)] = &[
    ("settings.yaml", "timezone: Etc/UTC\n"),
    ("sensitive-terms.txt", "zeta\n"),
    (
        "work/sessions.json",
        r#"{"claims": [], "sessions": [{"day": "2026-11-20", "ended": "", "handoff": "Synthetic zeta handoff", "id": "sess-7", "project": "synth-zeta", "started": "2026-11-20T08:00:00+00:00"}]}"#,
    ),
    (
        "work/projects.yaml",
        "projects:\n  promise-synth:\n    kind: promise\n    title: Synthetic zeta promise\n    promise:\n      to: Sam Example\n      due: '2026-11-19'\n      made_at: '2026-11-10T09:00:00+00:00'\n",
    ),
];

const TERMINAL_LISTS: &[&[&str]] = &[
    &["work", "session", "list"],
    &["work", "promise", "list"],
    &["work", "promise", "list", "--json"],
];

#[test]
fn terminal_lists_print_pythons_full_form() {
    strict(NOW);
    let full = prepare_setup(&Setup {
        id: "tty-lists",
        cli: &[&["machine", "set", "personal"], &["data", "encrypt"]],
        files: TERMINAL_LIST_FILES,
    });
    for args in TERMINAL_LISTS {
        assert_same_tty(&full, args, &format!("lists {args:?}"));
    }
}

#[test]
fn terminal_lists_refuse_with_a_plugin_or_without_utf8() {
    strict(NOW);
    let plugin = prepare_setup(&Setup {
        id: "tty-lists-plugin",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-acme"]],
        files: TERMINAL_LIST_FILES,
    });
    let mut latin = prepare_setup(&Setup {
        id: "tty-lists-latin",
        cli: &[&["machine", "set", "personal"], &["data", "encrypt"]],
        files: TERMINAL_LIST_FILES,
    });
    with_env(&mut latin, "LC_ALL", "en_US.ISO8859-1");
    for args in TERMINAL_LISTS {
        assert_same_tty(&plugin, args, &format!("plugin {args:?}"));
        native_tty_refusal(&latin, args, &format!("latin-1 {args:?}"));
    }
}

#[test]
fn day_log_show_in_a_terminal_matches_python() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "tty-day-log-show",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: America/New_York\n"),
        ],
    });
    assert_same_tty(&home, &["day", "log", "--show"], "day log --show");
}

const TERMINAL_PROOF_ROWS: &str = concat!(
    r#"{"claim": "Synthetic zeta claim – café", "co_owners": ["Synthetic Peer", "Sam"], "end": "2026-09-02", "history": [], "id": "p1", "metric": "CPU fell 5%", "metric_scope": "one fixture", "project": "Beta", "role": "led", "round": 1, "sources": [{"fetched_at": "2026-09-03T09:30:00+00:00", "snapshot": "abc", "url": "https://example.com/a"}], "start": "2026-09-01", "status": "merged", "verdict": "pass"}"#,
    "\n",
    r#"{"claim": "Synthetic claim", "co_owners": [], "end": "", "history": [], "id": "p2", "metric": "", "metric_scope": "", "project": "Beta", "role": "co-led", "round": 1, "sources": [], "start": "", "status": "open", "verdict": "pass"}"#,
    "\n",
    r#"{"claim": "Synthetic claim", "co_owners": [], "end": "2026-11-02", "history": [], "id": "p3", "metric": "", "metric_scope": "", "project": "Alpha", "role": "executed", "round": 1, "sources": [], "start": "2026-10-22", "status": "shipped", "verdict": "pass"}"#,
    "\n",
    r#"{"claim": "Synthetic claim", "co_owners": [], "end": "2026-09-02", "history": [], "id": "p4", "metric": "", "metric_scope": "", "project": "", "role": "led", "round": 1, "sources": [], "start": "2026-09-01", "status": "shipped", "verdict": "pass"}"#,
    "\n",
    r#"{"claim": "Synthetic claim", "co_owners": [], "end": "2026-09-02", "history": [], "id": "p5", "metric": "", "metric_scope": "", "project": "Alpha", "retired": {"at": "2026-10-01", "reason": "old"}, "role": "led", "round": 1, "sources": [], "start": "2026-09-01", "status": "merged", "verdict": "unjudged"}"#,
    "\n",
);

const TERMINAL_PROOF_FILES: &[(&str, &str)] = &[
    ("settings.yaml", "timezone: Etc/UTC\n"),
    ("sensitive-terms.txt", "zeta\n"),
    ("work/proofs/records.jsonl", TERMINAL_PROOF_ROWS),
];

const TERMINAL_PROOFS: &[&[&str]] = &[
    &["work", "proofs", "list"],
    &["work", "proofs", "list", "--json", "--retired"],
    &["work", "proofs", "view", "promo"],
    &["work", "proofs", "view", "monthly"],
    &["work", "proofs", "view", "monthly", "--json"],
    &["work", "proofs", "view", "linkedin"],
    &["work", "proofs", "view", "linkedin", "--json"],
    &["work", "proofs", "view", "promo", "--json"],
    &["work", "proofs", "list", "--month", "2026-09"],
    &["work", "proofs", "view", "monthly", "--month", "2026-09"],
];

/// A home with these proof rows and terms for one terminal case.
fn proof_home(id: &'static str, rows: &str, terms: &'static str) -> Home {
    let files = Box::leak(Box::new([
        ("settings.yaml", "timezone: Etc/UTC\n"),
        ("sensitive-terms.txt", terms),
        (
            "work/proofs/records.jsonl",
            &*Box::leak(rows.to_owned().into_boxed_str()),
        ),
    ]));
    prepare_setup(&Setup {
        id,
        cli: &[&["machine", "set", "personal"], &["data", "encrypt"]],
        files,
    })
}

/// One well-formed proof with `field` replaced, or removed for null.
fn proof_with(field: &str, value: serde_json::Value) -> String {
    let mut row = serde_json::json!({"id": "p1", "claim": "Synthetic claim", "project": "Beta",
        "status": "merged", "role": "led", "start": "2026-09-01", "end": "2026-09-02",
        "verdict": "pass", "round": 1, "metric": "CPU fell 5%", "metric_scope": "one fixture",
        "co_owners": [], "history": [],
        "sources": [{"url": "https://example.com/a", "fetched_at": "2026-09-03T09:30:00+00:00"}]});
    let map = row.as_object_mut().unwrap();
    if value.is_null() {
        map.remove(field);
    } else {
        map.insert(field.into(), value);
    }
    format!("{row}\n")
}

#[test]
fn terminal_proofs_refuse_a_field_of_the_wrong_shape() {
    strict(NOW);
    use serde_json::json;
    for (id, field, value) in [
        ("tty-proof-no-claim", "claim", json!(null)),
        ("tty-proof-no-scope", "metric_scope", json!(null)),
        ("tty-proof-owner-text", "co_owners", json!("Sam")),
        ("tty-proof-owner-number", "co_owners", json!([7])),
        (
            "tty-proof-url",
            "sources",
            json!([{"url": 7, "fetched_at": "2026-09-03T09:30:00+00:00"}]),
        ),
        (
            "tty-proof-fetched",
            "sources",
            json!([{"url": "https://example.com/a"}]),
        ),
    ] {
        let home = proof_home(id, &proof_with(field, value), "zeta\n");
        native_tty_refusal(&home, &["work", "proofs", "list"], id);
    }
}

#[test]
fn terminal_proofs_cover_an_empty_store_and_a_term_across_lines() {
    strict(NOW);
    let empty = proof_home("tty-proof-none", "", "zeta\n");
    for args in TERMINAL_PROOFS {
        assert_same_tty(&empty, args, &format!("no proofs {args:?}"));
    }
    // Python redacts the whole row at once, and this term spans its lines.
    let split = proof_home(
        "tty-proof-split",
        &proof_with("claim", serde_json::json!("Synthetic zeta\nomega")),
        "zeta omega\n",
    );
    for args in [
        &["work", "proofs", "list"][..],
        &["work", "proofs", "view", "promo"],
    ] {
        native_tty_refusal(&split, args, &format!("split term {args:?}"));
    }
}

#[test]
fn terminal_proofs_print_pythons_full_form() {
    strict(NOW);
    let full = prepare_setup(&Setup {
        id: "tty-proofs",
        cli: &[&["machine", "set", "personal"], &["data", "encrypt"]],
        files: TERMINAL_PROOF_FILES,
    });
    for args in TERMINAL_PROOFS {
        assert_same_tty(&full, args, &format!("proofs {args:?}"));
    }
}

#[test]
fn terminal_proofs_follow_plugin_redaction_and_refuse_without_utf8() {
    strict(NOW);
    let plugin = prepare_setup(&Setup {
        id: "tty-proofs-plugin",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-acme"]],
        files: TERMINAL_PROOF_FILES,
    });
    let mut latin = prepare_setup(&Setup {
        id: "tty-proofs-latin",
        cli: &[&["machine", "set", "personal"], &["data", "encrypt"]],
        files: TERMINAL_PROOF_FILES,
    });
    with_env(&mut latin, "LC_ALL", "en_US.ISO8859-1");
    for args in TERMINAL_PROOFS {
        assert_same_tty(&plugin, args, &format!("plugin {args:?}"));
        native_tty_refusal(&latin, args, &format!("latin-1 {args:?}"));
    }
}

/// The terminal uses Python's visibility decision even in a plugin home.
/// Data show still redacts the plugin's sensitive terms.
#[test]
fn terminal_reads_follow_plugin_support() {
    strict(NOW);
    let plugin = prepare_setup(&Setup {
        id: "tty-reads-plugin",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-acme"]],
        files: TERMINAL_FILES,
    });
    for args in [
        &["work", "team", "list"][..],
        &["day", "question", "list"],
        &["day", "results", "--date", "2026-11-20"],
    ] {
        assert_same_tty(&plugin, args, &format!("plugin {args:?}"));
    }
    assert_same_tty(
        &plugin,
        &["day", "history"],
        "history with unrelated records",
    );
    let history = prepare_setup(&Setup {
        id: "tty-plugin-history",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-acme"]],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            ("day/work-history.json", "{\"days\": {\"2026-11-19\": {\"/zeta\": {\"seconds\": 60, \"status\": \"failed\"}}}}"),
        ],
    });
    assert_same_tty(
        &history,
        &["day", "history"],
        "history in a plugin terminal",
    );
    assert_same_tty(&plugin, &["signals"], "signals in the owner terminal");
    assert_same_tty(
        &plugin,
        &["draft", "show", "chat:a1"],
        "draft in the owner terminal",
    );
    for args in [&["work", "claim", "list"][..], &["work", "agent", "show"]] {
        assert_same_tty(&plugin, args, "plugin terminal work record");
    }
    let term = concat!("PROJECT", "ZEBRA");
    std::fs::write(
        plugin._dir.path().join("snap/data/work/team.yaml"),
        format!("team:\n- name: {term}\n"),
    )
    .unwrap();
    let args = ["data", "show", "work/team.yaml"];
    assert_same_tty(&plugin, &args, "plugin terms in terminal data show");
    let shown = observe_tty(&plugin, &args, &Side::Native);
    assert_eq!(shown.code, Some(0));
    assert!(shown.stdout.contains("[REDACTED]"));
    assert!(!shown.stdout.contains(term));
}

// Keep the process-wide clock, key and data folder out of sibling tests.
fn in_goal_home(name: &str, edit: impl FnOnce(&careerbrew_vault::transfer::Context)) {
    if std::env::var("CB_GOAL_CASE").as_deref() == Ok(name) {
        edit(&careerbrew_vault::transfer::Context::from_env().unwrap());
        return;
    }
    let home = prepare_setup(&Setup {
        id: "goal-interleave",
        cli: &[],
        files: &[(".plaintext", ""), ("settings.yaml", "{}\n")],
    });
    let mut cmd = std::process::Command::new(std::env::current_exe().unwrap());
    base(&mut cmd, &home);
    let output = cmd
        .args(["--exact", name, "--nocapture"])
        .env("CB_GOAL_CASE", name)
        .env("CAREERBREW_NOW", "2026-12-07T09:00:00+00:00")
        .env("TZ", "UTC")
        .output()
        .unwrap();
    assert!(
        output.status.success() && String::from_utf8_lossy(&output.stdout).contains("1 passed"),
        "{output:?}"
    );
}

#[test]
fn keeping_the_onsite_preserves_a_late_long_term_goal() {
    in_goal_home(
        "keeping_the_onsite_preserves_a_late_long_term_goal",
        |ctx| {
            let path = ctx.root.join("goals.yaml");
            let queue =
                "queue: [{id: onsite, title: Onsite, kind: interview, date: '2026-12-14'}]\n";
            std::fs::write(&path, queue).unwrap();
            let goal = serde_json::json!({"title":"Learn graphs","kind":"learn","topics":["graphs"],"minutes_per_day":30});
            careerbrew_web::goals_act::set_owner_goal(
                ctx,
                &repo(),
                &goal,
                |edit| {
                    assert_eq!(edit.kept["id"], "onsite");
                    assert!(edit.replaced.is_null(), "kept and replaced the same goal");
                    // Model an older writer that does not take the directory lock.
                    std::fs::write(
                        &path,
                        format!("{queue}long_term: [{{id: later, text: Teach graphs}}]\n"),
                    )
                    .unwrap();
                },
                || {},
            )
            .unwrap()
            .unwrap();
            let saved = careerbrew_setup::value::yaml_read(&std::fs::read_to_string(path).unwrap())
                .unwrap();
            assert_eq!(saved["long_term"][0]["text"], "Teach graphs");
            assert_eq!(saved["queue"][0]["title"], "Onsite");
            assert_eq!(saved["queue"][1]["title"], "Learn graphs");
            assert_eq!(saved["history"], serde_json::json!([]));
        },
    );
}

#[test]
fn goal_replan_uses_the_queue_saved_by_a_second_writer() {
    in_goal_home(
        "goal_replan_uses_the_queue_saved_by_a_second_writer",
        |ctx| {
            let path = ctx.root.join("goals.yaml");
            let goal = serde_json::json!({"title":"Learn graphs","kind":"learn","topics":["graphs"],"minutes_per_day":30});
            let other = "queue: [{id: later, title: Later review, kind: learn, date: '2026-12-07', minutes_per_day: 30}]\n";
            let answer = careerbrew_web::goals_act::set_owner_goal(
                ctx,
                &repo(),
                &goal,
                |_| {},
                || {
                    assert!(std::fs::read_to_string(&path)
                        .unwrap()
                        .contains("Learn graphs"));
                    std::fs::write(&path, other).unwrap();
                },
            )
            .unwrap()
            .unwrap();
            assert!(
                answer.starts_with("upcoming goal set: Later review."),
                "{answer}"
            );
            assert_eq!(std::fs::read_to_string(path).unwrap(), other);
            let text = std::fs::read_to_string(ctx.root.join("day/plan-2026-12-07.json")).unwrap();
            let plan: serde_json::Value = serde_json::from_str(&text).unwrap();
            assert_eq!(plan["schedule"][0]["task"], "goal:review", "{plan}");
        },
    );
}

#[test]
fn goal_replan_includes_a_task_added_at_save() {
    in_goal_home("goal_replan_includes_a_task_added_at_save", |ctx| {
        let goal = serde_json::json!({"title":"Learn graphs","kind":"learn","topics":["graphs"],"minutes_per_day":30});
        let add_task = || {
            let yaml = std::fs::read_to_string(ctx.root.join("goals.yaml")).unwrap();
            assert!(yaml.contains("Learn graphs"));
            let dir = std::fs::File::open(&ctx.root).unwrap();
            assert!(matches!(
                dir.try_lock(),
                Err(std::fs::TryLockError::WouldBlock)
            ));
            std::fs::create_dir_all(ctx.root.join("work")).unwrap();
            std::fs::write(
                ctx.root.join("work/tasks.yaml"),
                "tasks:\n- {id: t001, title: Synthetic task, status: open, estimate_h: 0.5}\n",
            )
            .unwrap();
        };
        careerbrew_web::goals_act::set_owner_goal(ctx, &repo(), &goal, |_| {}, add_task)
            .unwrap()
            .unwrap();
        let text = std::fs::read_to_string(ctx.root.join("day/plan-2026-12-07.json")).unwrap();
        let plan: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(
            plan["schedule"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|block| block["task"] == "t001")
                .count(),
            1,
            "{plan}"
        );
    });
}

/// Owner edits replan today. Compare each step, including intermediate
/// history, saved plan bytes and both events, in the same synthetic home.
#[test]
fn owner_goal_edits_preserve_the_nearer_plan() {
    strict(NOW);
    const ONSITE: &[&str] = &[
        "goals",
        "set",
        "Onsite",
        "--kind",
        "interview",
        "--date",
        "2026-12-14",
    ];
    const SEARCH: &[&str] = &[
        "goals",
        "set",
        "Staff engineer",
        "--kind",
        "job-search",
        "--date",
        "2027-06-01",
    ];
    const EDIT: &[&str] = &[
        "goals",
        "set",
        "Staff engineer",
        "--kind",
        "job-search",
        "--date",
        "2027-07-01",
    ];
    const LATER: &[&str] = &[
        "goals",
        "set",
        "Staff engineer",
        "--kind",
        "job-search",
        "--date",
        "2027-08-01",
    ];
    const SOONER: &[&str] = &[
        "goals",
        "set",
        "Staff engineer",
        "--kind",
        "job-search",
        "--date",
        "2026-12-10",
    ];
    const LEARN: &[&str] = &["goals", "set", "Learn graphs", "--kind", "learn"];
    let mut home = prepare_setup(&PLAIN);
    as_test_owner(&mut home);
    with_env(&mut home, "CAREERBREW_NOW", "2026-12-07T09:00");
    with_env(&mut home, "TZ", "UTC");
    let run = |side: &Side, steps: &[&[&str]]| {
        restore(&home);
        steps
            .iter()
            .map(|args| {
                let seen = observe_current(&home, args, side);
                assert_eq!(seen.code, Some(0), "{args:?} {seen:?}");
                assert!(seen.stdout.contains("Today re-planned:"));
                assert!(home.data.join("day/plan-2026-12-07.json").is_file());
                oracle::result(&seen)
            })
            .collect::<Vec<_>>()
    };
    let check = |steps: &[&[&str]],
                 expected: &[(&str, &str, Option<&str>)],
                 history: &[&str],
                 message: &str| {
        let python = python_side(&home, steps.last().unwrap(), || {
            json!(run(&Side::Python, steps))
        });
        if oracle::recording() {
            assert_eq!(json!(run(&Side::Console, steps)), python);
        }
        assert_eq!(json!(run(&Side::Native, steps)), python);
        let last = python.as_array().unwrap().last().unwrap();
        assert!(last["stdout"].as_str().unwrap().contains(message));
        let raw = std::fs::read_to_string(home.data.join("goals.yaml")).unwrap();
        let saved = careerbrew_setup::value::from_canon(
            &careerbrew_vault::json_yaml::yaml_read(&raw).unwrap(),
        );
        let queue = saved["queue"].as_array().unwrap();
        assert_eq!(queue.len(), expected.len());
        for (goal, &(title, kind, date)) in queue.iter().zip(expected) {
            assert_eq!(goal["title"], title);
            assert_eq!(goal["kind"], kind);
            assert_eq!(goal["date"].as_str(), date);
        }
        let prior = saved["history"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["title"].as_str().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(prior, history);
    };
    let onsite = ("Onsite", "interview", Some("2026-12-14"));
    let search = |date| ("Staff engineer", "job-search", Some(date));
    let kept = "Onsite stays current until 2026-12-14";
    check(
        &[ONSITE, SEARCH],
        &[onsite, search("2027-06-01")],
        &[],
        &format!("Staff engineer. {kept}"),
    );
    check(
        &[ONSITE, LEARN],
        &[onsite, ("Learn graphs", "learn", None)],
        &[],
        kept,
    );
    check(
        &[SEARCH, ONSITE],
        &[onsite],
        &["Staff engineer"],
        "upcoming goal set: Onsite. It replaced: Staff engineer",
    );
    check(
        &[SEARCH, EDIT],
        &[search("2027-07-01")],
        &[],
        "upcoming goal set: Staff engineer. Today",
    );
    check(
        &[ONSITE, SEARCH, LATER],
        &[onsite, search("2027-08-01")],
        &[],
        kept,
    );
    check(
        &[ONSITE, SEARCH, SOONER],
        &[search("2026-12-10")],
        &["Onsite"],
        "It replaced: Onsite",
    );
}

#[test]
fn owner_goal_handover_leaves_the_queue_and_plan_alone() {
    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "goal-calendar",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("day/calendars.yaml", "calendars: [{name: example}]\n"),
        ],
    });
    as_test_owner(&mut home);
    restore(&home);
    let mut before = Vec::new();
    walk(&home.data, &home.data, &mut before);
    before.sort();
    let seen = observe_current(&home, &["goals", "set", "Learn graphs"], &Side::Native);
    assert_eq!(seen.code, Some(64));
    assert_eq!(seen.files, before);
    assert!(seen.stdout.is_empty() && seen.events.is_empty());
}

/// Owner input through a pipe needs the switch and the marked home (#1462).
fn as_test_owner(home: &mut Home) {
    with_env(home, "CAREERBREW_TEST_OWNER", "1");
    common::mark_test_owner(&home._dir.path().join("snap/data"));
}

fn sealed_goal_home() -> (Home, String) {
    let mut home = prepare_setup(&Setup {
        id: "sealed-goal",
        cli: &[],
        files: &[("settings.yaml", "{}\n")],
    });
    as_test_owner(&mut home);
    with_env(&mut home, "TZ", "UTC");
    let snap = home._dir.path().join("snap");
    let key = careerbrew_vault::synthetic::key_for_data(
        &snap.join("data"),
        &snap.join("home/backup.key"),
        true,
    )
    .unwrap();
    (home, key)
}

#[test]
fn owner_goal_and_plan_stay_sealed() {
    strict(NOW);
    let (home, key) = sealed_goal_home();
    let run = |side: &Side| {
        let seen = observe(
            &home,
            &[
                "goals",
                "set",
                "Learn graphs",
                "--kind",
                "learn",
                "--minutes",
                "30",
                "--topics",
                "graphs, trees",
            ],
            side,
        );
        assert_eq!(seen.code, Some(0), "{seen:?}");
        let files = ["goals.yaml", "day/plan-2026-11-20.json"].map(|name| {
            let bytes = std::fs::read(home.data.join(name)).unwrap();
            assert!(bytes.starts_with(careerbrew_vault::MAGIC));
            careerbrew_vault::open(Some(&key), &bytes).unwrap()
        });
        (oracle::result(&seen), files)
    };
    let python = python_side(&home, &["goals-set"], || json!(run(&Side::Python)));
    // Intentional difference #3337: the sealed 30-minute plan drops
    // mistake review. Compare every decrypted byte and both sealed sizes.
    let mut expected = python.clone();
    let bytes: Vec<u8> = serde_json::from_value(expected[1][1].clone()).unwrap();
    let mut plan: Value = serde_json::from_slice(&bytes).unwrap();
    let last = plan["schedule"].as_array_mut().unwrap().pop().unwrap();
    assert_eq!(last["task"], "goal:mistakes");
    expected[1][1] = json!(serde_json::to_vec_pretty(&plan).unwrap());
    let result = &mut expected[0];
    result["events"][1] = json!(result["events"][1]
        .as_str()
        .unwrap()
        .replace(r#"tasks": 4;"#, r#"tasks": 3;"#));
    result["files"][0] = json!("day/plan-2026-11-20.json 1425");
    result["stdout"] = json!(result["stdout"]
        .as_str()
        .unwrap()
        .replace("4 study block(s)", "3 study block(s)"));
    assert_eq!(json!(run(&Side::Native)), expected);
    if oracle::recording() {
        assert_eq!(json!(run(&Side::Console)), python);
    }
}

fn assert_goal_lock_held(root: &std::path::Path) {
    let other = std::fs::File::open(root).unwrap();
    assert!(
        matches!(other.try_lock(), Err(std::fs::TryLockError::WouldBlock)),
        "goal writer must hold the directory lock"
    );
}

#[test]
#[should_panic(expected = "goal writer must hold the directory lock")]
fn unlocked_goal_directory_fails_the_writer_probe() {
    let home = tempfile::tempdir().unwrap();
    assert_goal_lock_held(home.path());
}

#[test]
fn long_term_save_preserves_a_late_queue_edit() {
    in_goal_home("long_term_save_preserves_a_late_queue_edit", |ctx| {
        let path = ctx.root.join("goals.yaml");
        std::fs::write(&path, "long_term: []\nqueue: []\nhistory: []\n").unwrap();
        let before_save = || {
            // A legacy writer ignores the directory lock during list validation.
            std::fs::write(
                &path,
                concat!(
                    "long_term: []\n",
                    "queue: [{id: latest, title: Graphs, kind: learn}]\n",
                    "history: [{id: earlier, title: Trees, kind: learn}]\n",
                ),
            )
            .unwrap();
        };
        let count =
            careerbrew_web::goals_act::append_owner_goal(ctx, "Study", None, || {}, before_save)
                .unwrap()
                .unwrap();
        assert_eq!(count, 1);
        let saved =
            careerbrew_setup::value::yaml_read(&std::fs::read_to_string(path).unwrap()).unwrap();
        assert_eq!(saved["queue"][0]["id"], "latest");
        assert_eq!(saved["history"][0]["id"], "earlier");
        assert_eq!(saved["long_term"][0]["text"], "Study");
    });
}

/// Appending a long-term goal leaves the schedule and queue alone. The
/// owner sees the input count even if the writer drops a blank entry.
#[test]
fn long_term_append_preserves_a_concurrent_queue_edit() {
    in_goal_home(
        "long_term_append_preserves_a_concurrent_queue_edit",
        |ctx| {
            let path = ctx.root.join("goals.yaml");
            std::fs::write(&path, "long_term: []\nqueue: []\nhistory: []\n").unwrap();
            let edit = || {
                // A complete replacement, just as another goals command would do.
                let other = ctx.root.join("other.yaml");
                std::fs::write(
                    &other,
                    concat!(
                        "long_term: [{id: prior, text: Prior}]\n",
                        "queue: [{id: study, kind: learn, title: Graphs}]\n",
                        "history: [{id: earlier, kind: learn, title: Trees}]\n"
                    ),
                )
                .unwrap();
                std::fs::rename(other, &path).unwrap();
            };
            let count =
                careerbrew_web::goals_act::append_owner_goal(ctx, "Study", None, edit, || {
                    assert_goal_lock_held(&ctx.root)
                })
                .unwrap()
                .unwrap();
            assert_eq!(count, 2);
            let text = std::fs::read_to_string(path).unwrap();
            let saved = careerbrew_setup::value::yaml_read(&text).unwrap();
            assert_eq!(saved["queue"][0]["id"], "study");
            assert_eq!(saved["history"][0]["id"], "earlier");
            assert_eq!(saved["long_term"][0]["text"], "Prior");
            assert_eq!(saved["long_term"][1]["text"], "Study");
        },
    );
}

#[test]
fn long_term_owner_edits_leave_the_plan_alone() {
    strict(NOW);
    const PLAN: &str = "day/plan-2026-11-20.json";
    const SAVED: &str = "long_term:\n- id: first\n  text: Keep studying\n  by: null\nqueue: [{id: soon, title: Soon, date: '2026-11-27'}]\nhistory: [{id: past, title: Past}]\n";
    const ADD: &[&str] = &[
        "goals",
        "add-long-term",
        "  Learn   graphs ",
        "--by",
        "2027-06-30",
    ];
    let mut h = prepare_setup(&Setup {
        id: "long-term",
        cli: &[],
        files: &[(".plaintext", ""), (PLAN, "{}\n")],
    });
    as_test_owner(&mut h);
    let (new, _) = compare_live(&h, ADD, true, "new long-term list");
    assert_eq!(new.code, Some(0));
    assert_eq!(new.stdout, "long-term goals: 1\n");
    let seed =
        |text: &str| std::fs::write(h._dir.path().join("snap/data/goals.yaml"), text).unwrap();
    seed(SAVED);
    for (args, expected) in [(ADD, 2), (&["goals", "add-long-term", "   "][..], 1)] {
        let (seen, _) = compare_live(&h, args, true, "append to the owner's list");
        assert_eq!(seen.code, Some(0));
        assert_eq!(seen.stdout, "long-term goals: 2\n");
        let count = format!(r#"items": {expected};"#);
        assert!(seen
            .events
            .iter()
            .any(|row| row.contains("goals.update") && row.contains(&count)));
        assert!(!seen.events.iter().any(|row| row.contains("day.plan")));
        assert_eq!(std::fs::read_to_string(h.data.join(PLAN)).unwrap(), "{}\n");
        let yaml = std::fs::read_to_string(h.data.join("goals.yaml")).unwrap();
        let saved = careerbrew_setup::value::from_canon(
            &careerbrew_vault::json_yaml::yaml_read(&yaml).unwrap(),
        );
        assert_eq!(saved["queue"][0]["id"], "soon");
        assert_eq!(saved["history"][0]["id"], "past");
        assert_eq!(saved["long_term"].as_array().unwrap().len(), expected);
        assert_eq!(saved["long_term"][0]["text"], "Keep studying");
        if expected == 2 {
            assert_eq!(saved["long_term"][1]["text"], "Learn graphs");
            assert_eq!(saved["long_term"][1]["by"], "2027-06-30");
        }
    }
    // The native program answers an impossible date itself and keeps the list;
    // `step_handover_2767_learning` compares the sentence with Python.
    let bad = ["goals", "add-long-term", "Learn", "--by", "2027-02-29"];
    let seen = observe(&h, &bad, &Side::Native);
    assert_eq!(seen.code, Some(2), "{seen:?}");
    assert_eq!(seen.stdout, "error: by must be a date like 2026-11-05\n");
    let kept = std::fs::read_to_string(h.data.join("goals.yaml")).unwrap();
    assert_eq!(kept, SAVED);
    seed("long_term: {}\n");
    assert_refused_unwritten(&h, ADD, "malformed saved list");
}

#[test]
fn long_term_goals_stay_sealed() {
    strict(NOW);
    let (home, key) = sealed_goal_home();
    let run = |side: &Side| {
        let seen = observe(&home, &["goals", "add-long-term", "Learn graphs"], side);
        assert_eq!(seen.code, Some(0));
        let bytes = std::fs::read(home.data.join("goals.yaml")).unwrap();
        assert!(bytes.starts_with(careerbrew_vault::MAGIC));
        (
            oracle::result(&seen),
            careerbrew_vault::open(Some(&key), &bytes).unwrap(),
        )
    };
    let python = python_side(&home, &["add-long-term"], || json!(run(&Side::Python)));
    assert_eq!(json!(run(&Side::Native)), python);
    if oracle::recording() {
        assert_eq!(json!(run(&Side::Console)), python);
    }
}

#[test]
fn question_list_json_in_a_terminal_matches_python() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "tty-question-list",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            (
                "day/work-2026-11-20.json",
                r#"{"day":"2026-11-20","handled":{},"rows":[],"questions":[{"id":"q-aaaa1111","step":"inbox","source":"agent","text":"Synthetic prompt","createdAt":"2026-11-20T08:10:00+00:00","closed":"","closedAt":"","options":[],"pick":"later","recheck":""}]}"#,
            ),
        ],
    });
    assert_same_tty(
        &home,
        &["day", "question", "list", "--json"],
        "question list --json",
    );
}

#[test]
fn a_business_grant_serves_inbox_and_wrap_commands_like_python() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "grant-inbox",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-1249-business"]],
        files: &[(".plaintext", ""), ("day/inbox.json", INBOX)],
    });
    for args in [
        &["day", "suggestions"][..],
        &["day", "dismiss", "goal-cccc0000"][..],
        &["day", "wrap", "--at", "15:00"][..],
        &["day", "loop"][..],
    ] {
        assert_same(&home, args, true, "plugin grant");
    }
}

#[test]
fn grouped_actions_under_a_business_grant_match_python() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "grant-grouped",
        cli: &[
            &["plugin", "add", "tests/fixtures/plugin-1249-business"],
            &[
                "work",
                "task",
                "Synthetic idea 1",
                "--source",
                "agent",
                "--why",
                "same reason",
            ],
            &[
                "work",
                "task",
                "Synthetic idea 2",
                "--source",
                "agent",
                "--why",
                "same reason",
            ],
            &[
                "work",
                "task",
                "Synthetic idea 3",
                "--source",
                "agent",
                "--why",
                "same reason",
            ],
            &[
                "work",
                "task",
                "Synthetic idea 4",
                "--source",
                "agent",
                "--why",
                "same reason",
            ],
            &[
                "work",
                "task",
                "Synthetic idea 5",
                "--source",
                "agent",
                "--why",
                "same reason",
            ],
        ],
        files: &[(".plaintext", "")],
    });
    let listed = observe(&home, &["day", "inbox"], &Side::Python);
    let at = listed
        .stdout
        .find("grp-")
        .unwrap_or_else(|| panic!("no group: {listed:?}"));
    let group = &listed.stdout[at..at + 14];
    for sub in ["accept-all", "dismiss-all"] {
        assert_same(&home, &["day", sub, group], true, "grouped preview");
        assert_same(
            &home,
            &["day", sub, group, "--yes", "--count", "5"],
            true,
            "grouped action",
        );
    }
}
