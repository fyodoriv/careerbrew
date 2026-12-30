//! Parity cases for the `rust-17` native handlers: "day.results",
//! "work.promise.list", and (wave 8) the others named below.
//!
//! Read cases include sealed homes. Confirmation cases use a pseudo-terminal.
mod common;
#[path = "common/linked_day.rs"]
mod linked_day;
use linked_day::{linked_home, RESULTS};
#[path = "common/oracle.rs"]
mod oracle;
use oracle::assert_same;
#[path = "common/seed.rs"]
pub mod seed;
use seed::prepare_setup;
#[path = "common/terminal.rs"]
mod terminal;
use terminal::assert_same_tty;
use terminal::observe_tty;

use common::*;

const NOW: &str = "2026-11-20T09:00:00";

const PROJECTS: &str = "projects:
  p-one:
    kind: promise
    promise:
      due: '2026-11-19'
      made_at: '2026-11-18T10:00:00+00:00'
      steps:
        draft: done
        research: done
  p-two:
    kind: promise
    archived_at: '2026-11-19'
    sources:
    - kind: chat
      ref: https://example.com/b
    promise:
      closed: dropped
      due: '2026-11-21'
      steps:
        status: x
        draft: y
        research: z
  w-three:
    kind: work
    title: Other synthetic work
";

const EMPTY: Setup = Setup {
    id: "empty",
    cli: &[],
    files: &[],
};

const DAY_ROWS: Setup = Setup {
    id: "day-rows",
    cli: &[],
    files: &[
        ("day/2026-11-20.jsonl", RESULTS),
        (
            "day/2026-11-19.jsonl",
            "{\"id\": \"e\", \"kind\": \"page\"}\n",
        ),
    ],
};

const DAY_ROWS_SEALED: Setup = Setup {
    id: "day-rows-sealed",
    cli: &[&["machine", "set", "personal"], &["data", "encrypt"]],
    files: &[("day/2026-11-20.jsonl", RESULTS)],
};

const ODD_BREAK: Setup = Setup {
    id: "odd-break",
    cli: &[],
    files: &[(
        "day/2026-11-20.jsonl",
        "{\"id\": \"a\", \"kind\": \"pr\"}\r\n",
    )],
};

const PROMISES: Setup = Setup {
    id: "promises",
    cli: &[
        &[
            "work",
            "promise",
            "add",
            "Send the synthetic report",
            "--due",
            "2026-11-18",
            "--to",
            "Sam Example",
        ],
        &[
            "work",
            "promise",
            "add",
            "Review the demo",
            "--due",
            "2026-11-25",
        ],
        &[
            "work",
            "promise",
            "add",
            "Look into the thing",
            "--link",
            "https://example.com/t/1",
        ],
        &[
            "work",
            "promise",
            "add",
            "Old synthetic one",
            "--due",
            "2026-11-10",
        ],
    ],
    files: &[],
};

const PROMISE_RECORDS: Setup = Setup {
    id: "promise-records",
    cli: &[],
    files: &[(".plaintext", ""), ("work/projects.yaml", PROJECTS)],
};

const PROMISE_SEALED: Setup = Setup {
    id: "promise-sealed",
    cli: &[&["machine", "set", "personal"], &["data", "encrypt"]],
    files: &[("work/projects.yaml", PROJECTS)],
};

/// An unquoted YAML date reads as a date, which Python prints as that text.
const PROMISE_DATE: Setup = Setup {
    id: "promise-date",
    cli: &[],
    files: &[(
        "work/projects.yaml",
        "projects:\n  p-one:\n    kind: promise\n    promise:\n      due: 2026-11-19\n",
    )],
};

const REDACTION: Setup = Setup {
    id: "redaction-input",
    cli: &[],
    // A profile that is not a map stops Python's `say`: the native side
    // must refuse, and the console script then gives Python's result.
    files: &[("profile.yaml", "- one\n- two\n")],
};

fn refuses(home: &Home, args: &[&str], label: &str) {
    assert_same(home, args, false, label);
}

#[test]
fn day_results_matches_python() {
    strict(NOW);
    let label = "day.results";
    for setup in [&EMPTY, &DAY_ROWS, &DAY_ROWS_SEALED] {
        let home = prepare_setup(setup);
        for args in [
            &["day", "results"][..],
            &["day", "results", "--show"],
            &["day", "results", "--date", "2026-11-19"],
            &["day", "results", "--date", "2026-11-20", "--show"],
        ] {
            assert_same(&home, args, true, &format!("{label} in {}", setup.id));
        }
    }
}

#[test]
fn day_results_refuses_what_it_cannot_match() {
    strict(NOW);
    let label = "day.results";
    let empty = prepare_setup(&EMPTY);
    // `date.fromisoformat` reads this basic form; only the plain form is served.
    refuses(&empty, &["day", "results", "--date", "20261119"], label);
    // Year 0: chrono reads it, `date.fromisoformat` raises.
    refuses(&empty, &["day", "results", "--date", "0000-01-01"], label);
    assert_same(&prepare_setup(&ODD_BREAK), &["day", "results"], true, label);
    refuses(&prepare_setup(&REDACTION), &["day", "results"], label);
}

#[test]
fn results_leave_week_dates_to_python() {
    strict(NOW);
    let home = prepare_setup(&EMPTY);
    let args = ["day", "results", "--date", "2026-W47-4"];
    common::assert_refused_unwritten(&home, &args, "week date");
}

#[test]
fn damaged_results_report_recovery_without_rewriting_the_log() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "results-torn-line",
        cli: &[],
        files: &[(
            "day/2026-11-20.jsonl",
            "{\"id\":\"first\",\"kind\":\"pr\"}\n{",
        )],
    });
    let before = observe(&home, &["--version"], &Side::Native);
    let result = observe(&home, &["day", "results", "--show"], &Side::Native);
    assert_eq!(result.code, Some(2));
    assert!(result.stdout.contains("Restore the day results log"));
    assert_eq!(result.files, before.files);
}

#[test]
fn work_promise_list_matches_python() {
    strict(NOW);
    let label = "work.promise.list";
    for setup in [&EMPTY, &PROMISES, &PROMISE_RECORDS, &PROMISE_SEALED] {
        let home = prepare_setup(setup);
        for args in [
            &["work", "promise", "list"][..],
            &["work", "promise", "list", "--json"],
            &["work", "promise", "list", "--all"],
            &["work", "promise", "list", "--all", "--json"],
        ] {
            assert_same(&home, args, true, &format!("{label} in {}", setup.id));
        }
    }
}

#[test]
fn work_promise_list_refuses_what_it_cannot_match() {
    strict(NOW);
    let label = "work.promise.list";
    assert_same(
        &prepare_setup(&PROMISE_DATE),
        &["work", "promise", "list"],
        true,
        label,
    );
    refuses(
        &prepare_setup(&REDACTION),
        &["work", "promise", "list"],
        label,
    );
}

/// Negative control: the comparison sees a real difference. A home with
/// promises and an empty one list different rows.
#[test]
fn the_rust17_comparison_detects_a_planted_difference() {
    strict(NOW);
    let empty = observe(
        &prepare_setup(&EMPTY),
        &["work", "promise", "list"],
        &Side::Native,
    );
    let some = oracle::control(&prepare_setup(&PROMISES), &["work", "promise", "list"]);
    assert_ne!(empty, some);
    assert_eq!(empty.stdout, "promises: none open\n");
    let none = observe(&prepare_setup(&EMPTY), &["day", "results"], &Side::Native);
    let rows = oracle::control(&prepare_setup(&DAY_ROWS), &["day", "results"]);
    assert_ne!(none.stdout, rows.stdout);
}

// ---------- wave 8: "day.pm-sent", "work.promise.outcomes",
// "work.promise.stats", "work.promise.accept" ----------

const SENT: &str = "Today\n- shipped the synthetic thing\n\nTomorrow\n- review the demo\n";

const PM_EMPTY: Setup = Setup {
    id: "pm-empty",
    cli: &[],
    files: &[(".plaintext", ""), ("sent.txt", SENT)],
};

const PM_SEALED: Setup = Setup {
    id: "pm-sealed",
    cli: &[&["machine", "set", "personal"], &["data", "encrypt"]],
    files: &[("sent.txt", SENT)],
};

const PM_FALSY_SHOWN: Setup = Setup {
    id: "pm-falsy-shown",
    cli: &[],
    files: &[
        (".plaintext", ""),
        ("sent.txt", SENT),
        ("day/pm-shown-2026-11-20.json", "{}"),
        ("day/pm-shown-2026-11-19.json", "[]"),
    ],
};

const PM_SHOWN: Setup = Setup {
    id: "pm-shown",
    cli: &[],
    files: &[
        (".plaintext", ""),
        ("sent.txt", SENT),
        (
            "day/pm-shown-2026-11-20.json",
            "{\"raw\": \"Synthetic: one\", \"shown\": \"Synthetic: one\"}",
        ),
    ],
};

const PM_BAD_TEXT: Setup = Setup {
    id: "pm-bad-text",
    cli: &[],
    files: &[(".plaintext", ""), ("sent.txt", "\u{fffd}")],
};

fn sent_args<'a>(home: &'a str, extra: &[&'a str]) -> Vec<&'a str> {
    let mut args = vec!["day", "pm-sent", home];
    args.extend_from_slice(extra);
    args
}

#[test]
fn day_pm_sent_with_no_shown_draft_matches_python() {
    strict(NOW);
    let label = "day.pm-sent";
    for setup in [&PM_EMPTY, &PM_SEALED, &PM_FALSY_SHOWN] {
        let home = prepare_setup(setup);
        let file = home.data.join("sent.txt").display().to_string();
        for extra in [
            &[][..],
            &["--day", "2026-11-19"],
            &["--day", "2026-11-18"],
            // Python does not check the day; any plain form is served.
            &["--day", "2026-13-45"],
        ] {
            let args = sent_args(&file, extra);
            assert_same(&home, &args, true, &format!("{label} in {}", setup.id));
        }
    }
}

#[test]
fn shown_draft_learns_once_and_emits_only_counts() {
    strict(NOW);
    let home = prepare_setup(&PM_SHOWN);
    let file = home.data.join("sent.txt").display().to_string();
    let args = sent_args(&file, &[]);
    let run = |side: &Side| {
        let mut observed = observe(&home, &args, side);
        assert_eq!(observed.code, Some(0), "{observed:?}");
        let path = home.data.join("work/projects.yaml");
        let load = || std::fs::read_to_string(&path).unwrap();
        let before = load();
        let data = careerbrew_vault::json_yaml::yaml_read(&before).unwrap();
        let mut rows = careerbrew_setup::value::from_canon(&data);
        let projects = rows["projects"].as_object_mut().unwrap();
        assert_eq!(projects.len(), 1);
        let id = projects.values_mut().next().unwrap()["incarnation_id"].take();
        let id = id.as_str().unwrap();
        assert!(
            id.len() == 32
                && id.as_bytes()[12] == b'4'
                && b"89ab".contains(&id.as_bytes()[16])
                && id.bytes().all(|c| c.is_ascii_hexdigit())
        );
        observed
            .files
            .retain(|f| !f.starts_with("work/projects.yaml "));
        assert_eq!(
            observed
                .events
                .iter()
                .filter(|line| line.contains("work.promise"))
                .count(),
            1
        );
        assert!(observed.events.iter().all(|line| !line.contains("demo")));
        let mut command = match side {
            Side::Native => {
                let mut cmd = std::process::Command::new(BIN);
                base(&mut cmd, &home);
                cmd.args(&args);
                cmd
            }
            Side::Python | Side::Console => python(&home, &args),
        };
        match side {
            Side::Python => command.env("CAREERBREW_NATIVE", "off"),
            Side::Console => command.env("CAREERBREW_NATIVE_BIN", BIN),
            Side::Native => &mut command,
        };
        let output = command.output().unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(load(), before);
        let log = std::fs::read_to_string(home.data.join("logs/events.jsonl")).unwrap();
        assert_eq!(log.matches("work.promise").count(), 1);
        (observed, rows, output.stdout)
    };
    let probe = |side| {
        let (result, rows, output) = run(side);
        serde_json::json!([oracle::result(&result), rows, output])
    };
    let expected = oracle::answer(
        &format!("shown-draft/{}", oracle::next_case()),
        oracle::start(&home, &args),
        || {
            let answer = probe(&Side::Python);
            assert_eq!(probe(&Side::Console), answer);
            answer
        },
    );
    assert_eq!(probe(&Side::Native), expected);
}

#[test]
fn day_pm_sent_refuses_what_it_cannot_match() {
    strict(NOW);
    let label = "day.pm-sent";
    let shown = prepare_setup(&PM_SHOWN);
    let file = shown.data.join("sent.txt").display().to_string();
    // Another day of the same home has no shown draft: served.
    assert_same(
        &shown,
        &sent_args(&file, &["--day", "2026-11-19"]),
        true,
        label,
    );
    let empty = prepare_setup(&PM_EMPTY);
    let file = empty.data.join("sent.txt").display().to_string();
    refuses(&empty, &sent_args(&file, &["--day", "yesterday"]), label);
    let missing = empty.data.join("missing.txt").display().to_string();
    refuses(&empty, &sent_args(&missing, &[]), label);
    refuses(&empty, &sent_args("~/sent.txt", &[]), label);
    let bad = prepare_setup(&PM_BAD_TEXT);
    let path = bad.data.join("sent.txt");
    std::fs::write(&path, [0xff_u8, 0xfe, 0x00]).unwrap();
    let snap = bad
        .home
        .parent()
        .unwrap()
        .with_file_name("snap")
        .join("data/sent.txt");
    std::fs::write(snap, [0xff_u8, 0xfe, 0x00]).unwrap();
    refuses(&bad, &sent_args(&path.display().to_string(), &[]), label);
    let redacted = prepare_setup(&REDACTION);
    refuses(&redacted, &sent_args("/dev/null", &[]), label);
}

#[test]
fn pm_sent_preserves_existing_text_and_receipt_if_history_is_damaged() {
    strict(NOW);
    let home = prepare_setup(&PM_SHOWN);
    let file = home.data.join("sent.txt");
    let argv = sent_args(file.to_str().unwrap(), &[]);
    restore(&home);
    for (name, content) in [
        ("pm-sent-2026-11-20.md", "Earlier synthetic update"),
        (
            "pm-sent-receipt-2026-11-20.json",
            r#"{"id":"slack:C123:1234.5678"}"#,
        ),
        ("pm-edits.jsonl", "{"),
    ] {
        std::fs::write(home.data.join("day").join(name), content).unwrap();
    }
    let before = observe_current(&home, &["--version"], &Side::Native);
    let result = observe_current(&home, &argv, &Side::Native);
    assert_eq!(result.code, Some(2), "{result:?}");
    assert!(result
        .stdout
        .contains("Restore the PM draft, receipt, or edit history"));
    assert_eq!(result.files, before.files);
}

/// Decisions with no safe day and observations Python skips without a
/// sent-day read; plus promises for the stats window.
const DECISIONS: &str = "projects:
  p-a:
    kind: promise
    archived_at: '2026-11-19T10:00:00+00:00'
    promise:
      source: pm-update
      closed: done
      due: '2026-11-19'
      made_at: '2026-11-18T00:00:00'
      pm_decision:
        day: not-a-day
        state: moved
        due: '2026-11-21'
  p-b:
    kind: promise
    promise:
      source: pm-update
      due: 2026-11-19
      made_at: '2026-11-17T00:00:00'
      pm_decision:
        state: other
        day: '2026-02-30'
  p-c:
    kind: promise
    archived_at: '2026-11-19'
    promise:
      made_at: '2026-11-10T08:00:00+00:00'
      closed: dropped
      pm_observation:
        day: '2026-11-19'
        state: done
  p-d:
    kind: promise
    promise:
      made_at: '2026-11-19T23:30:00Z'
      pm_moved: true
      due: '2026-11-20'
      pm_observation:
        day: bad
        state: moved
  p-e:
    kind: promise
    archived_at: '2026-11-20T08:00:00+00:00'
    promise:
      made_at: '2026-11-15'
      closed: done
      due: '2026-11-18'
  p-f:
    kind: promise
    archived_at: '2026-11-20T08:00:00+00:00'
    promise:
      made_at: '2026-11-16T12:00:00+00:00'
      closed: done
      original_due: '2026-11-25'
      due: '2026-11-10'
  p-g:
    kind: promise
    archived_at: '2026-11-20T08:00:00+00:00'
    promise:
      made_at: '2026-11-19T12:00:00+00:00'
      closed: done
      manual_kept_day: '2026-11-19'
      due: ''
  p-h:
    kind: promise
    promise:
      made_at: '2026-11-19T12:00:00+00:00'
      pm_removed: true
  p-i:
    kind: promise
    promise:
      made_at: ''
  p-j:
    kind: promise
    promise:
      made_at: '2026-12-01T00:00:00'
  w-k:
    kind: work
    title: Other synthetic work
    promise:
      made_at: '2026-11-19T00:00:00'
";

const DECISION_HOME: Setup = Setup {
    id: "decisions",
    cli: &[],
    files: &[(".plaintext", ""), ("work/projects.yaml", DECISIONS)],
};

const DECISION_SEALED: Setup = Setup {
    id: "decisions-sealed",
    cli: &[&["machine", "set", "personal"], &["data", "encrypt"]],
    files: &[("work/projects.yaml", DECISIONS)],
};

const DECISION_ZONE: Setup = Setup {
    id: "decisions-tokyo",
    cli: &[],
    files: &[
        (".plaintext", ""),
        ("settings.yaml", "timezone: Asia/Tokyo\n"),
        ("work/projects.yaml", DECISIONS),
    ],
};

/// An open record with a current-day observation: Python reads the sent
/// text under the sent-day lock.
const OBSERVED: Setup = Setup {
    id: "observed",
    cli: &[],
    files: &[(
        "work/projects.yaml",
        "projects:\n  p-one:\n    kind: promise\n    promise:\n      pm_observation:\n        day: '2026-11-19'\n        state: done\n",
    )],
};

/// A decision with a safe day: Python compares its receipt revision.
const DECIDED: Setup = Setup {
    id: "decided",
    cli: &[],
    files: &[(
        "work/projects.yaml",
        "projects:\n  p-one:\n    kind: promise\n    promise:\n      pm_decision:\n        day: '2026-11-19'\n        state: done\n",
    )],
};

/// A made_at form Python reads that is not served.
const ODD_STAMP: Setup = Setup {
    id: "odd-stamp",
    cli: &[],
    files: &[(
        "work/projects.yaml",
        "projects:\n  p-one:\n    kind: promise\n    promise:\n      made_at: '2026-11-19 09:00:00'\n",
    )],
};

const RECEIPT_PROJECTS: &str = "projects:
  p-moved:
    kind: promise
    promise:
      made_at: '2026-11-18T09:00:00'
      pm_observation: {day: '2026-11-19', revision: '0123456789abcdef0123456789abcdef', state: moved, due: '2026-11-20'}
  p-done:
    kind: promise
    title: Synthetic hidden title
    promise:
      made_at: '2026-11-18T09:00:00'
      pm_observation: {day: '2026-11-19', revision: '0123456789abcdef0123456789abcdef', state: done, due: ''}
  p-missing:
    kind: promise
    promise:
      made_at: '2026-11-18T09:00:00'
      pm_observation: {day: '2026-11-19', revision: '0123456789abcdef0123456789abcdef', state: not-mentioned, due: ''}
  p-ambiguous:
    kind: promise
    promise:
      made_at: '2026-11-18T09:00:00'
      pm_observation: {day: '2026-11-19', revision: '0123456789abcdef0123456789abcdef', state: ambiguous, due: ''}
  p-stale:
    kind: promise
    promise:
      pm_observation: {day: '2026-11-19', revision: 'ffffffffffffffffffffffffffffffff', state: done, due: ''}
";

const SAVED_PM: (&str, &str) = ("day/pm-sent-2026-11-19.md", "Today\n- Ship the sample\n");
const RECEIPT: (&str, &str) = (
    "day/pm-sent-receipt-2026-11-19.json",
    r#"{"id":"slack:D291:123.456"}"#,
);
const BINDING: (&str, &str) = (
    "day/pm-sent-outcome-2026-11-19.json",
    r#"{"digest":"cc035c30bd53b844e0a737f8","revision":"0123456789abcdef0123456789abcdef"}"#,
);
const SENT_LOCK: (&str, &str) = ("day/.pm-sent-2026-11-19.lock", "");
const FEED_LOCK: (&str, &str) = ("work/feed/.lock", "");
const OBSERVATIONS: (&str, &str) = ("work/projects.yaml", RECEIPT_PROJECTS);
const EDIT: (&str, &str) = (
    "work/feed/originals.jsonl",
    r#"{"id":"slack:D291:123.456","text":"Edited sample"}
{"id":"slack:D292:123.456","text":"Other recipient"}
"#,
);
const MESSAGE: (&str, &str) = (
    "work/feed/events.jsonl",
    r#"{"id":"slack:D291:123.456","source":"slack","actor":"me","at":"2026-11-19T12:00:00Z"}
"#,
);
const ACCEPTED: (&str,&str) = ("work/projects.yaml", "projects:
  p-kept:
    kind: promise
    archived_at: '2026-11-20'
    promise:
      made_at: '2026-11-18T09:00:00'
      due: '2026-11-19'
      closed: done
      pm_decision: {day: '2026-11-19', revision: '0123456789abcdef0123456789abcdef', state: done}
  p-accepted:
    kind: promise
    promise:
      made_at: '2026-11-18T09:00:00'
      pm_moved: true
      pm_decision: {day: '2026-11-19', revision: '0123456789abcdef0123456789abcdef', state: moved}
      pm_observation: {day: '2026-11-19', revision: '0123456789abcdef0123456789abcdef', state: moved, due: '2026-11-20'}
");

#[test]
fn receipt_bound_outcomes_and_stats_match_python() {
    strict(NOW);
    for (setup, actionable) in [
        (
            Setup {
                id: "receipt",
                cli: &[],
                files: &[
                    SENT_LOCK,
                    FEED_LOCK,
                    OBSERVATIONS,
                    SAVED_PM,
                    RECEIPT,
                    BINDING,
                    EDIT,
                    (
                        "work/feed/events.jsonl",
                        r#"{"id":"slack:D292:123.456","source":"slack","actor":"me","at":"2026-11-19T12:00:00Z"}
"#,
                    ),
                ],
            },
            true,
        ),
        (
            Setup {
                id: "sealed-receipt",
                cli: &[&["machine", "set", "personal"], &["data", "encrypt"]],
                files: &[
                    SENT_LOCK,
                    FEED_LOCK,
                    OBSERVATIONS,
                    SAVED_PM,
                    RECEIPT,
                    BINDING,
                ],
            },
            true,
        ),
        (
            Setup {
                id: "edited",
                cli: &[],
                files: &[
                    SENT_LOCK,
                    FEED_LOCK,
                    OBSERVATIONS,
                    SAVED_PM,
                    RECEIPT,
                    BINDING,
                    MESSAGE,
                    EDIT,
                ],
            },
            false,
        ),
        (
            Setup {
                id: "manual",
                cli: &[],
                files: &[
                    SENT_LOCK,
                    FEED_LOCK,
                    OBSERVATIONS,
                    SAVED_PM,
                    BINDING,
                    MESSAGE,
                    EDIT,
                ],
            },
            false,
        ),
        (
            Setup {
                id: "accepted",
                cli: &[],
                files: &[SENT_LOCK, FEED_LOCK, ACCEPTED, SAVED_PM, RECEIPT, BINDING],
            },
            false,
        ),
        (
            Setup {
                id: "wrong-binding",
                cli: &[],
                files: &[
                    SENT_LOCK,
                    FEED_LOCK,
                    OBSERVATIONS,
                    SAVED_PM,
                    BINDING,
                    (RECEIPT.0, r#"{"id":"slack:D292:123.456"}"#),
                ],
            },
            false,
        ),
    ] {
        let home = prepare_setup(&setup);
        for args in [
            &["work", "promise", "outcomes"][..],
            &["work", "promise", "outcomes", "--json"],
            &["work", "promise", "stats", "--days", "7", "--json"],
        ] {
            assert_same(&home, args, true, setup.id);
        }
        let result = observe(
            &home,
            &["work", "promise", "outcomes", "--json"],
            &Side::Native,
        );
        assert_eq!(
            result.stdout.matches("pm-outcome-").count(),
            if actionable { 2 } else { 0 },
            "{}",
            setup.id
        );
        assert!(!result.stdout.contains("Synthetic hidden title"));
        assert!(!result.stdout.contains("p-stale"));
    }
}

#[test]
fn stale_decisions_and_missing_locks_stay_on_python() {
    strict(NOW);
    for setup in [
        Setup {
            id: "accepted-edit",
            cli: &[],
            files: &[
                SENT_LOCK, FEED_LOCK, ACCEPTED, SAVED_PM, RECEIPT, BINDING, MESSAGE, EDIT,
            ],
        },
        Setup {
            id: "missing-lock",
            cli: &[],
            files: &[OBSERVATIONS, SAVED_PM, RECEIPT, BINDING],
        },
    ] {
        let home = prepare_setup(&setup);
        for args in [
            &["work", "promise", "outcomes", "--json"][..],
            &["work", "promise", "stats", "--days", "7"],
        ] {
            if setup.id == "missing-lock" {
                assert_same(&home, args, true, setup.id);
                observe(&home, args, &Side::Native);
                assert!(home.data.join(SENT_LOCK.0).is_file());
                assert!(home.data.join(FEED_LOCK.0).is_file());
            } else {
                refuses(&home, args, setup.id);
            }
        }
    }
}

#[test]
fn work_promise_outcomes_matches_python() {
    strict(NOW);
    let label = "work.promise.outcomes";
    for setup in [
        &EMPTY,
        &PROMISES,
        &PROMISE_RECORDS,
        &PROMISE_SEALED,
        &DECISION_HOME,
        &DECISION_SEALED,
    ] {
        let home = prepare_setup(setup);
        for args in [
            &["work", "promise", "outcomes"][..],
            &["work", "promise", "outcomes", "--json"],
        ] {
            assert_same(&home, args, true, &format!("{label} in {}", setup.id));
        }
    }
}

#[test]
fn work_promise_outcomes_refuses_what_it_cannot_match() {
    strict(NOW);
    let label = "work.promise.outcomes";
    for setup in [&OBSERVED, &DECIDED, &REDACTION] {
        refuses(
            &prepare_setup(setup),
            &["work", "promise", "outcomes", "--json"],
            label,
        );
    }
}

#[test]
fn work_promise_stats_matches_python() {
    strict(NOW);
    let label = "work.promise.stats";
    for setup in [
        &EMPTY,
        &PROMISES,
        &PROMISE_RECORDS,
        &DECISION_HOME,
        &DECISION_SEALED,
        &DECISION_ZONE,
    ] {
        let home = prepare_setup(setup);
        for args in [
            &["work", "promise", "stats", "--days", "1"][..],
            &["work", "promise", "stats", "--days", "2", "--json"],
            &["work", "promise", "stats", "--days", "5"],
            &["work", "promise", "stats", "--days", "7", "--json"],
            &["work", "promise", "stats", "--days", "30"],
            &["work", "promise", "stats", "--days", "3660", "--json"],
            &["work", "promise", "stats", "--days", "0"],
            &["work", "promise", "stats", "--days", "3661", "--json"],
        ] {
            assert_same(&home, args, true, &format!("{label} in {}", setup.id));
        }
    }
}

#[test]
fn work_promise_stats_refuses_what_it_cannot_match() {
    strict(NOW);
    let label = "work.promise.stats";
    for setup in [&OBSERVED, &DECIDED, &ODD_STAMP, &REDACTION] {
        refuses(
            &prepare_setup(setup),
            &["work", "promise", "stats", "--days", "30"],
            label,
        );
    }
}

/// Both outcome actions answer with a JSON object in a new home, served
/// natively (from `test_issue_389_baseline.py`).
#[test]
fn outcome_actions_are_available() {
    strict(NOW);
    let home = prepare_setup(&EMPTY);
    for args in [
        &["work", "promise", "outcomes", "--json"][..],
        &["work", "promise", "stats", "--days", "7", "--json"],
    ] {
        let seen = observe(&home, args, &Side::Native);
        assert_eq!(seen.code, Some(0), "{args:?}: {seen:?}");
        let value: serde_json::Value = serde_json::from_str(&seen.stdout).unwrap();
        assert!(value.is_object(), "{args:?}: {}", seen.stdout);
    }
}

#[test]
fn work_promise_accept_without_yes_matches_python() {
    strict(NOW);
    let label = "work.promise.accept";
    for setup in [&EMPTY, &DECISION_HOME] {
        let home = prepare_setup(setup);
        for args in [
            &["work", "promise", "accept", "pm-synthetic"][..],
            &["work", "promise", "accept", "pm-resolution-synthetic"],
        ] {
            assert_same(&home, args, true, &format!("{label} in {}", setup.id));
        }
    }
}

#[test]
fn corrected_decision_options_are_bound_to_the_current_receipt() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "corrected",
        cli: &[],
        files: &[
            (".plaintext", ""),
            SENT_LOCK,
            FEED_LOCK,
            SAVED_PM,
            RECEIPT,
            BINDING,
            (
                "work/projects.yaml",
                "projects:
  original:
    kind: promise
    archived_at: '2026-11-19T14:00:00+00:00'
    promise:
      source: pm-update
      pm_day: '2026-11-18'
      identity_digest: synthetic
      due: '2026-11-19'
      closed: done
      pm_decision:
        day: '2026-11-19'
        revision: ffffffffffffffffffffffffffffffff
        state: done
        due: ''
        accepted_at: '2026-11-19T14:00:00+00:00'
",
            ),
        ],
    });
    for args in [
        &["work", "promise", "outcomes"][..],
        &["work", "promise", "outcomes", "--json"],
    ] {
        assert_same(&home, args, true, "corrected decision");
        let got = observe(&home, args, &Side::Native);
        assert_eq!(got.stdout.matches("pm-resolution-").count(), 3);
        if args.last() != Some(&"--json") {
            continue;
        }
        let rows: serde_json::Value = serde_json::from_str(&got.stdout).unwrap();
        for choice in rows["outcomes"][0]["resolutions"].as_array().unwrap() {
            let id = choice["id"].as_str().unwrap();
            let confirm = ["work", "promise", "accept", id, "--yes"];
            let run = |side: &Side| {
                let mut result = if matches!(side, Side::Native) {
                    common::native_terminal(&home, &confirm)
                } else {
                    common::observe_tty(&home, &confirm, side)
                };
                assert_eq!(result.code, Some(0), "{result:?}");
                // The two YAML writers use different key orders. Compare
                // every key and value, including the full decision history.
                let text = std::fs::read_to_string(home.data.join("work/projects.yaml")).unwrap();
                let data = careerbrew_vault::json_yaml::yaml_read(&text).unwrap();
                let saved = careerbrew_setup::value::from_canon(&data);
                assert_eq!(
                    saved["projects"]["original"]["promise"]["pm_decision_history"][0]
                        ["resolution"],
                    choice["choice"]
                );
                result
                    .files
                    .retain(|f| !f.starts_with("work/projects.yaml "));
                (result, saved)
            };
            let probe = |side| {
                let (result, rows) = run(side);
                serde_json::json!([oracle::result(&result), rows])
            };
            let expected = oracle::answer(
                &format!("resolution/{}", oracle::next_case()),
                oracle::start(&home, &confirm),
                || {
                    let answer = probe(&Side::Python);
                    assert_eq!(probe(&Side::Console), answer);
                    answer
                },
            );
            assert_eq!(probe(&Side::Native), expected);
            assert_same(&home, &confirm, true, "a pipe cannot resolve a correction");
        }
    }
}

#[test]
fn confirmed_outcomes_match_python_only_on_a_terminal() {
    strict(NOW);
    const FILE: (&str, &str) = (
        "work/projects.yaml",
        "projects:
  sample:
    kind: promise
    promise:
      due: '2026-11-19'
      pm_observation:
        day: '2026-11-19'
        revision: 0123456789abcdef0123456789abcdef
        state: done
        due: ''
  next:
    kind: promise
    promise:
      due: '2026-11-19'
      pm_observation:
        day: '2026-11-19'
        revision: 0123456789abcdef0123456789abcdef
        state: moved
        due: '2026-11-20'
",
    );
    let home = prepare_setup(&Setup {
        id: "confirmed",
        cli: &[],
        files: &[
            (".plaintext", ""),
            FILE,
            SENT_LOCK,
            FEED_LOCK,
            SAVED_PM,
            RECEIPT,
            BINDING,
        ],
    });
    let observed = oracle::control(&home, &["work", "promise", "outcomes", "--json"]);
    let rows: serde_json::Value = serde_json::from_str(&observed.stdout).unwrap();
    let rows = rows["outcomes"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    for row in rows {
        let id = row["id"].as_str().unwrap();
        assert!(id.starts_with("pm-outcome-"));
        let args = ["work", "promise", "accept", id, "--yes"];
        assert_eq!(observe_tty(&home, &args, &Side::Python).code, Some(0));
        assert_same_tty(&home, &args, "confirmed proposal");
        assert_same(&home, &args, true, "pipe cannot confirm");
        assert_eq!(observe(&home, &args, &Side::Native).code, Some(2));
    }
    assert_same_tty(
        &home,
        &["work", "promise", "accept", "pm-outcome-stale", "--yes"],
        "stale proposal",
    );
}

#[test]
fn work_promise_accept_refuses_what_it_cannot_match() {
    strict(NOW);
    let label = "work.promise.accept";
    refuses(
        &prepare_setup(&REDACTION),
        &["work", "promise", "accept", "pm-synthetic"],
        label,
    );
}

/// Negative control for wave 8: the comparison sees a planted difference.
#[test]
fn the_wave8_comparison_detects_a_planted_difference() {
    strict(NOW);
    let none = observe(
        &prepare_setup(&EMPTY),
        &["work", "promise", "outcomes", "--json"],
        &Side::Native,
    );
    let some = oracle::control(
        &prepare_setup(&DECISION_HOME),
        &["work", "promise", "outcomes", "--json"],
    );
    assert_eq!(none.stdout, "{\"outcomes\": []}\n");
    assert_ne!(none.stdout, some.stdout);
    let few = observe(
        &prepare_setup(&EMPTY),
        &["work", "promise", "stats", "--days", "30"],
        &Side::Native,
    );
    let many = oracle::control(
        &prepare_setup(&DECISION_HOME),
        &["work", "promise", "stats", "--days", "30"],
    );
    assert_ne!(few.stdout, many.stdout);
}

// ---------- wave 10: "learn.answer", "learn.start", "learn.tour.add",
// "learn.replay.list", "learn.replay.start", "learn.replay.check" ----------

const LEARN_CONCEPTS: &str = "concepts:\n  - {id: queue, section: core, title: The queue, cites: [file:readme], questions: [{bloom: understand, prompt: \"Why a queue?\", answer: Decoupling.}, {bloom: apply, prompt: \"Enqueue twice?\", answer: Runs twice.}]}\n  - {id: worker, section: core, title: The worker, prereqs: [queue], cites: [file:readme], questions: [{bloom: apply, prompt: \"What pulls jobs?\", answer: The worker.}]}\n  - {id: deploy, section: ops, title: Deploys, cites: [file:readme], questions: [{bloom: analyze, prompt: \"How to ship?\", answer: make ship.}]}\n";

const LEARN_START: &[&str] = &["learn", "start", "alpha", "--file", "readme:README.md"];

const PLAIN: &[(&str, &str)] = &[(".plaintext", "")];

/// Writes files under the home's HOME, runs more Python setup, and takes
/// the snapshot again.
fn learn_extend(home: &Home, files: &[(&str, &str)], steps: &[Vec<String>]) {
    for (name, text) in files {
        let path = home.home.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    if !steps.is_empty() {
        let steps_json = serde_json::to_string(steps)
            .unwrap()
            .replace(home.home.to_str().unwrap(), "<home>");
        seed::seed(home, serde_json::json!([files, steps_json]), || {
            for (i, args) in steps.iter().enumerate() {
                let args: Vec<&str> = args.iter().map(String::as_str).collect();
                let done = seed::fixture_command(home, &args, i).output().unwrap();
                assert!(done.status.success(), "setup {args:?}: {done:?}");
            }
        });
    }
    let _ = std::fs::remove_file(home.data.join("logs/events.jsonl"));
    let live = home.home.parent().unwrap().to_path_buf();
    let snap = live.with_file_name("snap");
    std::fs::remove_dir_all(&snap).unwrap();
    copy_tree(&live, &snap);
}

fn owned(args: &[&str]) -> Vec<String> {
    args.iter().map(|arg| (*arg).to_owned()).collect()
}

// A checkout name and a commit that stay fixed across pinned archives.
fn sample_repo(home: &Home) -> std::path::PathBuf {
    let path = home._dir.path().join("sample");
    std::fs::create_dir(&path).unwrap();
    for args in [
        &["init", "--template=", "-q", "-b", "main"][..],
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "--allow-empty",
            "-qm",
            "chore: create the sample repository",
        ],
    ] {
        let mut git = std::process::Command::new("git");
        base(&mut git, home);
        assert!(git
            .current_dir(&path)
            .args(args)
            .env("GIT_AUTHOR_DATE", "2026-11-20T09:00:00Z")
            .env("GIT_COMMITTER_DATE", "2026-11-20T09:00:00Z")
            .output()
            .unwrap()
            .status
            .success());
    }
    path
}

fn home_path(home: &Home, name: &str) -> String {
    home.home.join(name).to_str().unwrap().to_owned()
}

fn answer_args<'a>(
    concept: &'a str,
    result: &'a str,
    confidence: &'a str,
    level: &'a str,
    mode: &'a str,
) -> Vec<String> {
    owned(&[
        "learn",
        "answer",
        "alpha",
        concept,
        "--result",
        result,
        "--confidence",
        confidence,
        "--level",
        level,
        "--mode",
        mode,
    ])
}

/// A started project with imported concepts and some answers.
fn learn_studied(id: &'static str, files: &'static [(&'static str, &'static str)]) -> Home {
    let home = prepare_setup(&Setup {
        id,
        cli: &[LEARN_START],
        files,
    });
    let concepts = home_path(&home, "in/concepts.yaml");
    learn_extend(
        &home,
        &[("in/concepts.yaml", LEARN_CONCEPTS)],
        &[
            owned(&["learn", "concepts", "alpha", &concepts]),
            answer_args("queue", "correct", "high", "understand", "teach"),
            answer_args("queue", "correct", "medium", "apply", "quiz"),
            answer_args("worker", "wrong", "high", "apply", "teach"),
        ],
    );
    home
}

// Intentional difference (#3349). Every new answer carries a subject.
// Compare the bytes of all the old fields, including the sealed case.
fn compare_answer(home: &Home, args: &[&str], label: &str) {
    if oracle::recording() {
        assert_same(home, args, true, label);
        return;
    }
    let case = oracle::replay_case(home, args, label);
    let mut got = observe(home, args, &Side::Native);
    if got.code == Some(0) {
        let rel = "learn/alpha/log.jsonl";
        let raw = std::fs::read(home.data.join(rel)).unwrap();
        let key = raw.starts_with(careerbrew_vault::MAGIC).then(|| {
            careerbrew_vault::synthetic::key_for_data(
                &home.data,
                std::path::Path::new(&home.key),
                false,
            )
            .unwrap()
        });
        let plain = key
            .as_ref()
            .map(|k| careerbrew_vault::open(Some(k), &raw).unwrap())
            .unwrap_or(raw);
        let rows = String::from_utf8(plain).unwrap();
        let last: serde_json::Value = serde_json::from_str(rows.lines().last().unwrap()).unwrap();
        let title = match args[3] {
            "queue" => "The queue",
            "worker" => "The worker",
            "deploy" => "Deploys",
            _ => unreachable!(),
        };
        let hash = careerbrew_learn::project::subject(&serde_json::json!({"title":title}));
        assert_eq!(last["subject"], hash);
        let old = rows.replace(&format!(r#", "subject": "{hash}""#), "");
        let bytes = match key {
            Some(k) => careerbrew_vault::seal(&k, old.as_bytes()).unwrap(),
            None => old.into_bytes(),
        };
        *got.files
            .iter_mut()
            .find(|line| line.starts_with(rel))
            .unwrap() = file_line(rel, &bytes);
    }
    oracle::compare(&case, &got, true, label);
}

#[test]
fn learn_answer_pretest_matches_python() {
    strict(NOW);
    let home = learn_studied("answer-plain", PLAIN);
    let pre = |concept: &'static str, result: &'static str, confidence: &'static str| {
        vec![
            "learn",
            "answer",
            "alpha",
            concept,
            "--result",
            result,
            "--confidence",
            confidence,
            "--level",
            "understand",
            "--mode",
            "pretest",
        ]
    };
    let cases: Vec<(&str, Vec<&str>)> = vec![
        ("learn.answer", pre("deploy", "dontknow", "low")),
        ("learn.answer misconception", pre("deploy", "wrong", "high")),
        // Mastered before: the pretest schedules its retests.
        ("learn.answer mastered", pre("queue", "partial", "medium")),
        ("learn.answer worker", pre("worker", "correct", "high")),
        (
            "learn.answer seconds",
            [
                pre("deploy", "correct", "low"),
                vec!["--seconds", "12", "--kind", "mcq"],
            ]
            .concat(),
        ),
        ("learn.answer unknown", pre("nothing", "correct", "low")),
        ("learn.answer new project", {
            let mut args = pre("queue", "correct", "low");
            args[2] = "Beta Two";
            args
        }),
    ];
    for (label, args) in cases {
        compare_answer(&home, &args, label);
    }
    let sealed = learn_studied("answer-sealed", &[]);
    compare_answer(
        &sealed,
        &[
            "learn",
            "answer",
            "alpha",
            "deploy",
            "--result",
            "correct",
            "--confidence",
            "high",
            "--level",
            "apply",
            "--mode",
            "pretest",
        ],
        "learn.answer sealed",
    );
}

// A wrong answer on a card that exists is rated "again": FSRS adds no random
// part to it, so two Python runs write the same card.
#[test]
fn learn_graded_answers_match_python() {
    strict(NOW);
    let home = learn_studied("answer-graded", PLAIN);
    for (label, concept, mode, level) in [
        ("learn.answer quiz", "queue", "quiz", "apply"),
        ("learn.answer teach", "worker", "teach", "understand"),
        ("learn.answer graded unknown", "nothing", "quiz", "apply"),
    ] {
        let args = answer_args(concept, "wrong", "high", level, mode);
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        compare_answer(&home, &args, label);
    }
}

#[test]
fn learn_start_matches_python() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "start-plain",
        cli: &[LEARN_START],
        files: PLAIN,
    });
    learn_extend(
        &home,
        &[
            ("README.md", "# Synthetic queue\n"),
            ("in/notes.txt", "Synthetic notes.\nSecond line.\n"),
            ("in/page", "Synthetic page.\n"),
            ("in/gone.md", "Synthetic, to be consumed.\n"),
        ],
        &[],
    );
    let readme = format!("readme:{}", home_path(&home, "README.md"));
    let notes = home_path(&home, "in/notes.txt");
    let page = home_path(&home, "in/page");
    let gone = home_path(&home, "in/gone.md");
    let doc = format!("guide:{notes}");
    let web = format!("https://example.com/a:{page}");
    let ctx = format!("ticket:{gone}");
    let changed = format!("readme:{notes}");
    let cases: Vec<(&str, Vec<&str>)> = vec![
        (
            "learn.start",
            vec!["learn", "start", "alpha", "--doc", &doc, "--web", &web],
        ),
        (
            "learn.start same",
            vec!["learn", "start", "alpha", "--file", &readme],
        ),
        (
            "learn.start changed",
            vec!["learn", "start", "alpha", "--file", &changed],
        ),
        ("learn.start no sources", vec!["learn", "start", "alpha"]),
        (
            "learn.start new",
            vec!["learn", "start", "Beta Two", "--file", &readme],
        ),
        (
            "learn.start consume",
            vec!["learn", "start", "alpha", "--context", &ctx, "--consume"],
        ),
        ("learn.start none at all", vec!["learn", "start", "gamma"]),
    ];
    for (label, args) in cases {
        assert_same(&home, &args, true, label);
    }
    // No sources and no project: the error, in a sealed folder too.
    let sealed = prepare_setup(&Setup {
        id: "start-sealed",
        cli: &[LEARN_START],
        files: &[],
    });
    // Its own page: the size of a sealed copy is in the answer, so the README
    // of the checkout would make each edit of it fail here. The text differs
    // from the setup's page, so the command has something to write.
    learn_extend(
        &sealed,
        &[("README.md", "# Another synthetic queue\n")],
        &[],
    );
    let readme = format!("readme:{}", home_path(&sealed, "README.md"));
    assert_same(
        &sealed,
        &["learn", "start", "gamma"],
        true,
        "learn.start sealed error",
    );
    assert_same(
        &sealed,
        &["learn", "start", "alpha", "--file", &readme],
        true,
        "learn.start sealed write",
    );
    // A repo source asks git for its commit.
    let repo = sample_repo(&home);
    let repo = repo.to_str().unwrap();
    for (label, path) in [
        ("learn.start repo", repo.to_owned()),
        ("learn.start repo missing", format!("{repo}-gone")),
    ] {
        assert_same(
            &home,
            &["learn", "start", "alpha", "--repo", &path],
            true,
            label,
        );
    }
    refuses(
        &home,
        &["learn", "start", "alpha", "--file", "nolabel"],
        "learn.start bad spec",
    );
}

const TOUR_OK: &str = r#"{"repo": "src", "title": "A tour", "steps": [{"file": "main.txt", "line": 2, "description": "Synthetic step.", "concept": "queue"}, {"file": "main.txt", "line": 1, "description": "Another step."}]}"#;

const TOUR_BAD: &str = r#"{"repo": "src", "title": " ", "steps": [{"file": "none.txt", "line": 1, "description": "x"}, {"file": "main.txt", "line": 9, "description": "", "concept": "nothing"}, {"line": 1}, {"file": "main.txt", "line": true, "description": "x"}]}"#;

#[test]
fn learn_tour_approve_and_export_match_python() {
    strict(NOW);
    let home = learn_studied("tour-present", PLAIN);
    let src = home_path(&home, "src");
    learn_extend(
        &home,
        &[("src/main.txt", "first\nsecond\n")],
        &[owned(&["learn", "start", "alpha", "--repo", &src])],
    );
    let tour = r#"{"repo": "src", "title": "A tour \u00e9", "approved": null, "steps": [{"file": "main.txt", "line": 2, "description": "Synthetic \u2713 step.", "concept": "queue"}, {"file": "main.txt", "line": 1, "description": "Another step."}]}"#;
    let approved = r#"{"repo": "src", "title": "Approved", "approved": {"by": "Rev", "sha": "0000000000000000000000000000000000000000", "at": "2026-11-20T09:00:00+00:00"}, "steps": [{"file": "main.txt", "line": 1, "description": "One."}]}"#;
    let tours = home.data.join("learn/alpha/tours");
    std::fs::create_dir_all(&tours).unwrap();
    std::fs::write(tours.join("intro.json"), tour).unwrap();
    std::fs::write(tours.join("old.json"), approved).unwrap();
    learn_extend(&home, &[], &[]);
    let cases: [(&str, &[&str]); 3] = [
        (
            "learn.tour.export unreviewed",
            &["learn", "tour", "export", "alpha", "intro"],
        ),
        (
            "learn.tour.export stale",
            &["learn", "tour", "export", "alpha", "old"],
        ),
        (
            "learn.tour.approve",
            &["learn", "tour", "approve", "alpha", "intro", "--by", "Rev"],
        ),
    ];
    for (label, args) in cases {
        assert_same(&home, args, true, label);
    }
}

#[test]
fn learn_tour_add_matches_python() {
    strict(NOW);
    let home = learn_studied("tour-add", PLAIN);
    let src = home_path(&home, "src");
    learn_extend(
        &home,
        &[
            ("src/main.txt", "first\r\nsecond\rthird\u{2028}fourth\n"),
            ("in/ok.json", TOUR_OK),
            ("in/bad.json", TOUR_BAD),
            ("in/other.json", r#"{"repo": "elsewhere", "steps": []}"#),
            (
                "in/approved.json",
                r#"{"approved": {"by": "x"}, "repo": "src", "title": "T", "steps": [{"file": "main.txt", "line": 1, "description": "d"}]}"#,
            ),
        ],
        &[owned(&["learn", "start", "alpha", "--repo", &src])],
    );
    let file = |name: &str| home_path(&home, &format!("in/{name}.json"));
    let (ok, bad, other, approved) = (file("ok"), file("bad"), file("other"), file("approved"));
    let cases: Vec<(&str, Vec<&str>)> = vec![
        (
            "learn.tour.add",
            vec!["learn", "tour", "add", "alpha", "intro", &ok],
        ),
        (
            "learn.tour.add problems",
            vec!["learn", "tour", "add", "alpha", "intro", &bad],
        ),
        (
            "learn.tour.add other repo",
            vec!["learn", "tour", "add", "alpha", "intro", &other],
        ),
        (
            "learn.tour.add no repo",
            vec!["learn", "tour", "add", "Beta Two", "intro", &ok],
        ),
        (
            "learn.tour.add bad name",
            vec!["learn", "tour", "add", "alpha", "Bad_Name", &ok],
        ),
        (
            "learn.tour.add approved",
            vec![
                "learn",
                "tour",
                "add",
                "alpha",
                "two",
                &approved,
                "--consume",
            ],
        ),
    ];
    for (label, args) in cases {
        assert_same(&home, &args, true, label);
    }
}

#[test]
fn learn_tour_add_refuses_what_it_cannot_match() {
    strict(NOW);
    let home = learn_studied("tour-refuse", PLAIN);
    learn_extend(
        &home,
        &[
            ("in/dup.json", r#"{"repo": "a", "repo": "b", "steps": []}"#),
            ("in/float.json", r#"{"repo": "a", "steps": [], "x": 1.5}"#),
            ("in/list.json", "[]"),
        ],
        &[],
    );
    for name in ["dup", "float", "list"] {
        let file = home_path(&home, &format!("in/{name}.json"));
        refuses(
            &home,
            &["learn", "tour", "add", "alpha", "intro", &file],
            "learn.tour.add odd",
        );
    }
}

#[test]
fn learn_replay_errors_match_python() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "replay-errors",
        cli: &[LEARN_START],
        files: &[],
    });
    let cases: [(&str, &[&str]); 5] = [
        ("learn.replay.list", &["learn", "replay", "list", "alpha"]),
        (
            "learn.replay.list new",
            &["learn", "replay", "list", "Beta Two", "--json"],
        ),
        (
            "learn.replay.start",
            &["learn", "replay", "start", "alpha", "7"],
        ),
        (
            "learn.replay.check",
            &["learn", "replay", "check", "alpha", "7"],
        ),
        (
            "learn.replay.check new",
            &["learn", "replay", "check", "gamma", "3"],
        ),
    ];
    for (label, args) in cases {
        assert_same(&home, args, true, label);
    }
    refuses(
        &home,
        &["learn", "replay", "check", "alpha", "1", "--bogus"],
        "learn.replay.check flag",
    );
}

/// Adds two squash-merged PRs to the sample repository: one with a test file
/// and one without.
fn merged_repo(home: &Home) -> std::path::PathBuf {
    let path = sample_repo(home);
    for (files, subject) in [
        (
            &[("src/add.py", "A = 1\n"), ("tests/test_add.py", "B = 2\n")][..],
            "feat: add numbers (#7)",
        ),
        (&[("notes.md", "# Synthetic\n")][..], "docs: add notes (#8)"),
    ] {
        for (name, text) in files {
            let file = path.join(name);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        }
        for args in [
            &["add", "-A"][..],
            &[
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "commit",
                "-qm",
                subject,
            ],
        ] {
            let mut git = std::process::Command::new("git");
            base(&mut git, home);
            assert!(git
                .current_dir(&path)
                .args(args)
                .env("GIT_AUTHOR_DATE", "2026-11-20T09:00:00Z")
                .env("GIT_COMMITTER_DATE", "2026-11-20T09:00:00Z")
                .output()
                .unwrap()
                .status
                .success());
        }
    }
    path
}

#[test]
fn learn_replay_with_a_repo_matches_python() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "replay-repo",
        cli: &[LEARN_START],
        files: PLAIN,
    });
    let repo = merged_repo(&home);
    let repo = repo.to_str().unwrap();
    let cases: [(&str, &[&str]); 4] = [
        (
            "learn.replay.list repo",
            &["learn", "replay", "list", "alpha", "--repo", repo],
        ),
        (
            "learn.replay.list json",
            &["learn", "replay", "list", "alpha", "--repo", repo, "--json"],
        ),
        (
            "learn.replay.start unknown",
            &["learn", "replay", "start", "alpha", "99", "--repo", repo],
        ),
        (
            "learn.replay.start no test",
            &["learn", "replay", "start", "alpha", "8", "--repo", repo],
        ),
    ];
    for (label, args) in cases {
        assert_same(&home, args, true, label);
    }
}

#[test]
fn learn_replay_check_runs_the_task_command() {
    strict(NOW);
    for (id, task, label) in [
        (
            "replay-pass",
            r#"{"dir": "/", "cmd": ["/usr/bin/true"], "tests": ["tests/test_add.py"]}"#,
            "learn.replay.check pass",
        ),
        (
            "replay-fail",
            r#"{"dir": "/", "cmd": ["/usr/bin/false"], "tests": []}"#,
            "learn.replay.check fail",
        ),
    ] {
        let home = prepare_setup(&Setup {
            id,
            cli: &[LEARN_START],
            files: PLAIN,
        });
        let folder = home.data.join("learn/alpha/replay");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("7.json"), task).unwrap();
        learn_extend(&home, &[], &[]);
        // Intentional difference (#3349): neither legacy command has
        // evidence that any test failed. Never award or log a grade.
        let args = ["learn", "replay", "check", "alpha", "7"];
        if oracle::recording() {
            assert_same(&home, &args, true, label);
            continue;
        }
        let old = oracle::replay_case(&home, &args, label);
        assert_eq!(
            old["python"]["code"],
            if id == "replay-pass" { 0 } else { 1 }
        );
        let got = observe(&home, &args, &Side::Native);
        assert!(
            got.stdout.contains("No failing test was recorded"),
            "{got:?}"
        );
        assert_ne!(got.code, Some(0));
        assert_eq!(
            std::fs::read_to_string(folder.join("7.json")).unwrap(),
            task
        );
        assert!(!folder.with_extension("jsonl").exists());
    }
}

/// Replay selects the override, checkout interpreter, or PATH interpreter.
/// The test name keeps the key for the recorded project setup.
#[test]
fn learn_replay_start_takes_the_checkouts_python_or_stops_first() {
    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "replay-python",
        cli: &[LEARN_START],
        files: PLAIN,
    });
    let repo = merged_repo(&home);
    let args = [
        "learn",
        "replay",
        "start",
        "alpha",
        "7",
        "--repo",
        repo.to_str().unwrap(),
    ];
    let replay = home.data.join("learn/alpha/replay");
    // A project venv can import the unmodified project, so skip it.
    let project_bin = repo.join(".venv/bin");
    std::fs::create_dir_all(&project_bin).unwrap();
    std::os::unix::fs::symlink("/usr/bin/true", project_bin.join("python")).unwrap();
    let checkout = home._dir.path().join("native-only");
    std::fs::create_dir(&checkout).unwrap();
    with_env(
        &mut home,
        "CAREERBREW_NATIVE_REPO",
        checkout.to_str().unwrap(),
    );
    let path_bin = home._dir.path().join("replay-bin");
    std::fs::create_dir(&path_bin).unwrap();
    std::os::unix::fs::symlink("/usr/bin/git", path_bin.join("git")).unwrap();
    home.path = path_bin.to_str().unwrap().to_owned();
    let refused = observe(&home, &args, &Side::Native);
    assert_eq!(refused.code, Some(2), "{refused:?}");
    assert!(
        refused.stdout.contains("--python /opt/tests/bin/python3"),
        "{}",
        refused.stdout
    );
    assert!(!replay.join("7").exists() && !replay.join("7.json").exists());

    // PATH may include the learned environment through a directory alias.
    let alias = home._dir.path().join("project-bin");
    std::os::unix::fs::symlink(&project_bin, &alias).unwrap();
    let selected = home._dir.path().join("selected");
    std::fs::create_dir(&selected).unwrap();
    let path_python = selected.join("python3");
    if std::env::var_os("CB_REPLAY_USED").is_none() {
        // Model pytest installed with pip --user. Isolated mode and -s hide it.
        let user_base = home._dir.path().join("user-site");
        std::fs::create_dir(&user_base).unwrap();
        std::fs::write(user_base.join("pytest"), "").unwrap();
        with_env(&mut home, "PYTHONUSERBASE", user_base.to_str().unwrap());
        common::fake_tools(
            &mut home,
            &[
                ("forbidden", r#"echo ran > "$HOME/project-ran""#),
                ("unsuitable", r#"echo checked > "$HOME/probed"; exit 1"#),
                (
                    "usable",
                    r#"
if [ "$*" != "-m pytest --version" ]; then echo 'FAILED tests/test_add.py::test_add'; exit 1; fi
[ "$PWD" = / ] && [ -z "$CAREERBREW_HOME$CAREERBREW_KEY_FILE$PYTHONHOME$PYTHONPATH" ] || exit 1
[ -z "$PYTHONNOUSERSITE" ] && [ -f "$PYTHONUSERBASE/pytest" ] || exit 1
[ "$*" = "-m pytest --version" ]"#,
                ),
            ],
        );
        let bin = home._dir.path().join("fake-bin");
        for (tool, dir) in [
            ("forbidden", &project_bin),
            ("unsuitable", &path_bin),
            ("usable", &selected),
        ] {
            std::os::unix::fs::symlink(bin.join(tool), dir.join("python3")).unwrap();
        }
        home.path = std::env::join_paths([&alias, &path_bin, &selected])
            .unwrap()
            .into_string()
            .unwrap();
    }
    let runner = failing_runner(&mut home);
    // Starting a replay records the interpreter for subsequent checks.
    let check = |args: &[&str], python: &std::path::Path| {
        let started = observe(&home, args, &Side::Native);
        assert_eq!(started.code, Some(0), "{started:?}");
        let task: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(replay.join("7.json")).unwrap()).unwrap();
        assert_eq!(task["cmd"][0], python.to_str().unwrap());
    };
    if std::env::var_os("CB_REPLAY_USED").is_none() {
        check(&args, &path_python);
        assert!(!home.home.join("project-ran").exists());
        assert!(home.home.join("probed").exists());
    }
    let venv = checkout.join(".venv/bin");
    std::fs::create_dir_all(&venv).unwrap();
    let checkout_python = venv.join("python");
    std::os::unix::fs::symlink(&runner, &checkout_python).unwrap();
    // Start now executes the selected program. Like the PATH probe above,
    // exercise the python-named symlink in the ordinary CLI suite. The
    // recorded replay forbids even a shell fixture at that executable path.
    if std::env::var_os("CB_REPLAY_USED").is_none() {
        check(&args, &checkout_python);
    }
    let explicit = [args.as_slice(), &["--python", runner.to_str().unwrap()]].concat();
    check(&explicit, &runner);
}

/// The PR's tests never see the owner's data folder or key path, and get no
/// clock the command was not started with.
#[test]
fn learn_replay_check_hides_the_data_folder_from_the_tests() {
    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "replay-env",
        cli: &[LEARN_START],
        files: PLAIN,
    });
    let out = home.home.join("child-env");
    let folder = home.data.join("learn/alpha/replay");
    std::fs::create_dir_all(&folder).unwrap();
    let task = serde_json::json!({
        "dir": "/",
        "cmd": ["/bin/sh", "-c", "/usr/bin/env > \"$1\"; echo 'PASSED tests/test_add.py::test_add'", "sh", out],
        "failed_test": careerbrew_learn::digest("tests/test_add.py::test_add"),
        "tests": [],
    });
    std::fs::write(folder.join("7.json"), task.to_string()).unwrap();
    learn_extend(&home, &[], &[]);
    with_env(&mut home, "CAREERBREW_KEY_FILE", "/synthetic/key");
    with_env(&mut home, "CAREERBREW_NOW", "2026-11-20T09:00:00");
    let got = observe(
        &home,
        &["learn", "replay", "check", "alpha", "7"],
        &Side::Native,
    );
    assert_eq!(got.code, Some(0), "{got:?}");
    let seen = std::fs::read_to_string(&out).unwrap();
    let ours = seen
        .lines()
        .filter(|line| line.starts_with("CAREERBREW_"))
        .collect::<Vec<_>>();
    assert_eq!(ours, ["CAREERBREW_NOW=2026-11-20T09:00:00"]);
}

/// Negative control: the comparison sees a difference when one exists.
#[test]
fn a_different_learn_home_gives_a_different_observation() {
    strict(NOW);
    let empty = prepare_setup(&Setup {
        id: "learn-control-empty",
        cli: &[],
        files: PLAIN,
    });
    let staged = prepare_setup(&Setup {
        id: "learn-control-staged",
        cli: &[LEARN_START],
        files: PLAIN,
    });
    let args = ["learn", "start", "alpha"];
    let want = oracle::control(&empty, &args);
    let got = observe(&staged, &args, &Side::Native);
    assert_eq!(got.code, Some(0));
    assert_ne!(got.stdout, want.stdout);
    assert_ne!(got.files, want.files);
}

/// Terms these commands print.
const SAY_HOME: Setup = Setup {
    id: "say-terms",
    cli: &[],
    files: &[
        (".plaintext", ""),
        (
            "sensitive-terms.txt",
            "wrap up\npromise\nhandoff\nloop\nquestions\nresults\nplan for\nsynthetic\nnothing fits\nhistory\nsuggestion\ngroup\ntour\nalpha\nno open\ndraft\nstaged\ntitles hidden\nrecorded\n",
        ),
    ],
};

/// Every command prints through `say`: with terms to redact, the native
/// lines are Python's lines. A `--json` text printed with `print` stays as
/// it is.
#[test]
fn lines_are_redacted_as_say_does() {
    strict(NOW);
    let home = prepare_setup(&SAY_HOME);
    learn_extend(&home, &[("README.md", "# Synthetic queue\n")], &[]);
    let readme = format!("readme:{}", home_path(&home, "README.md"));
    let native = |args: &[&str]| observe(&home, args, &Side::Native).stdout;
    let cases: [(&[&str], &str); 7] = [
        (
            &["day", "results"],
            "[REDACTED] of 2026-11-20: 0 item(s): none\n",
        ),
        (
            &["day", "results", "--show"],
            "[REDACTED] of 2026-11-20: 0 item(s): none\n[REDACTED]: stdout is not a terminal and no plugin policy allows agents to read business data\n",
        ),
        (&["work", "promise", "list"], "[REDACTED]s: none open\n"),
        (
            &["work", "promise", "outcomes"],
            "PM [REDACTED] outcomes: 0\n",
        ),
        (
            &["work", "promise", "accept", "pm-synthetic"],
            "PM [REDACTED] acceptance needs owner confirmation\n",
        ),
        // The `error:` line of `cli.main` is one `say` text too.
        (
            &["learn", "replay", "check", "alpha", "7"],
            "error: 'no replay task #7 in [REDACTED]; start it with `careerbrew learn replay start [REDACTED] 7`'\n",
        ),
        // Two `say` texts after the write: each one is redacted inside.
        (
            &["learn", "start", "alpha", "--file", &readme],
            "[REDACTED]: 1 source(s) [REDACTED]; changed: file:readme; unchanged: 0\nnext: write notes (careerbrew learn note [REDACTED] <section>/<note>.md --set FILE), then careerbrew learn concepts [REDACTED] FILE\n",
        ),
    ];
    for (args, line) in cases {
        assert!(assert_same(&home, args, true, "say-terms"), "{args:?}");
        assert_eq!(native(args), line, "{args:?}");
    }
    let json = ["work", "promise", "list", "--json"];
    assert!(assert_same(&home, &json, true, "say-terms json"));
    assert!(!native(&json).contains("[REDACTED]"));
}

#[test]
fn installed_plugin_policy_preserves_hidden_work_views() {
    strict(NOW);
    let h = prepare_setup(&Setup {
        id: "rust17-plugin-policy",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-acme"]],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            ("day/2026-11-20.jsonl", RESULTS),
            ("work/projects.yaml", PROJECTS),
        ],
    });
    for args in [
        &["day", "results", "--show"][..],
        &["work", "promise", "list", "--json"],
        &["work", "promise", "outcomes"],
        &["work", "promise", "stats"],
    ] {
        assert_same(&h, args, true, "installed plugin denies business display");
    }
    let got = observe(&h, &["day", "results", "--show"], &Side::Native);
    assert!(got.stdout.contains("titles hidden"));
    assert!(!got.stdout.contains("Synthetic one"));
}

#[test]
fn plugin_business_grant_defers_work_views_before_writing() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "rust17-plugin-grant",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-1249-business"]],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            ("day/2026-11-20.jsonl", RESULTS),
            ("work/projects.yaml", PROJECTS),
        ],
    });
    for args in [
        &["day", "results", "--show"][..],
        &["work", "promise", "list"],
    ] {
        assert_same(
            &home,
            args,
            args[0] == "work",
            "plugin grants business reading",
        );
        restore(&home);
        let mut before = Vec::new();
        walk(&home.data, &home.data, &mut before);
        before.sort();
        let got = observe_current(&home, args, &Side::Native);
        assert_eq!(got.files, before);
    }
}

#[test]
fn promise_outcomes_and_stats_redact_installed_plugin_terms() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "rust17-plugin-promise-terms",
        cli: &[&[
            "plugin",
            "add",
            "tests/fixtures/plugin-1249-rubric-override",
        ]],
        files: DECISION_HOME.files,
    });
    for (args, term) in [
        (&["work", "promise", "outcomes"][..], "p-a"),
        (&["work", "promise", "stats", "--days", "7"][..], "made:"),
    ] {
        assert_same(&home, args, true, "promise text uses plugin terms");
        let got = observe(&home, args, &Side::Native);
        assert!(got.stdout.contains("[REDACTED]"), "{got:?}");
        assert!(!got.stdout.contains(term), "{got:?}");
    }
}

fn result_home(zone: &str, day: &str, rows: &str) -> Home {
    prepare_step(
        &Setup {
            id: "local-result-times",
            cli: &[],
            files: &[(".plaintext", "")],
        },
        tempfile::tempdir().unwrap(),
        |home, _| {
            let dir = home.data.join("day");
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(
                home.data.join("settings.yaml"),
                format!("timezone: {zone}\n"),
            )
            .unwrap();
            std::fs::write(dir.join(format!("{day}.jsonl")), rows).unwrap();
        },
    )
}

#[test]
fn result_titles_use_the_configured_zone_on_a_terminal() {
    strict(NOW);
    for (zone, at, expected) in [
        ("Etc/GMT+4", "2026-10-30T14:11:00Z", "10:11"),
        ("Etc/GMT+3", "2026-12-01T14:11:00+00:00", "11:11"),
        ("Asia/Kolkata", "2026-10-30T14:11:00Z", "19:41"),
        ("Etc/GMT+4", "2026-10-30T10:11:00", "10:11"),
        ("Etc/GMT+4", "2026-10-30T10:11:00-04:00", "10:11"),
    ] {
        let day = &at[..10];
        let row = serde_json::json!({"id":"pr-1","kind":"pr","at":at,"title":"Synthetic change"});
        let home = result_home(zone, day, &format!("{row}\n"));
        let seen = native_terminal(&home, &["day", "results", "--date", day, "--show"]);
        assert_eq!(seen.code, Some(0), "{zone} {at}");
        assert!(
            seen.stdout
                .contains(&format!("- {expected} [pr] Synthetic change")),
            "{seen:?}"
        );
    }
}

#[test]
fn results_sort_by_instant_and_keep_undated_rows_private_on_a_pipe() {
    strict(NOW);
    let home = result_home(
        "Etc/GMT+4",
        "2026-10-30",
        r#"{"id":"note-1","kind":"note","at":"2026-10-30T10:12:00","title":"Later note"}
{"id":"pr-1","kind":"pr","at":"2026-10-30T14:11:00Z","title":"Earlier change"}
{"id":"missing","kind":"note","title":"Undated result"}
{"id":"bad","kind":"note","at":"not-a-date","title":"Malformed date result"}
"#,
    );
    let args = ["day", "results", "--date", "2026-10-30", "--show"];
    let hidden = observe(&home, &args, &Side::Native);
    assert_eq!(hidden.code, Some(0));
    assert!(hidden.stdout.contains("titles hidden"));
    for title in [
        "Earlier change",
        "Later note",
        "Undated result",
        "Malformed date result",
    ] {
        assert!(!hidden.stdout.contains(title));
    }
    let shown = native_terminal(&home, &args);
    assert_eq!(shown.code, Some(0));
    assert_eq!(
        shown.stdout.lines().skip(1).collect::<Vec<_>>(),
        [
            "-  [note] Undated result",
            "-  [note] Malformed date result",
            "- 10:11 [pr] Earlier change",
            "- 10:12 [note] Later note",
        ]
    );
}

#[test]
fn results_defer_dates_outside_python_years() {
    strict(NOW);
    for (zone, at) in [
        ("Etc/GMT-14", "9999-12-30T23:30:00-23:59"),
        ("Etc/GMT+12", "0001-01-02T00:30:00+23:59"),
    ] {
        let day = &at[..10];
        let row = serde_json::json!({"id":"note","kind":"note","title":"Synthetic title","at":at});
        let home = result_home(zone, day, &format!("{row}\n"));
        let seen = native_terminal(&home, &["day", "results", "--date", day, "--show"]);
        assert_eq!(seen.code, Some(64), "{zone} {at} {seen:?}");
        // The PTY joins stdout and stderr. The refusal prints only the
        // route diagnostic, never a title or partial result.
        assert!(seen.stdout.ends_with("native: unsupported day.results\n"));
        assert!(
            seen.stdout
                .lines()
                .all(|line| line.starts_with("refused: ")
                    || line == "native: unsupported day.results")
        );
        assert!(seen.events.is_empty(), "{seen:?}");
    }
}

#[test]
fn results_sort_the_repeated_hour_by_instant() {
    strict(NOW);
    let home = result_home(
        "America/Toronto",
        "2026-11-01",
        r#"{"kind":"note","title":"Later","at":"2026-11-01T01:15:00-05:00"}
{"kind":"note","title":"Earlier","at":"2026-11-01T01:45:00-04:00"}
"#,
    );
    let seen = native_terminal(&home, &["day", "results", "--date", "2026-11-01", "--show"]);
    assert_eq!(seen.code, Some(0), "{seen:?}");
    assert_eq!(
        seen.stdout.lines().skip(1).collect::<Vec<_>>(),
        ["- 01:45 [note] Earlier", "- 01:15 [note] Later"]
    );
}

#[test]
fn results_resolve_colon_like_empty_tz_and_warn_once_on_a_bad_zone() {
    strict(NOW);
    let run = |tz: &str| {
        let mut home = result_home(
            "''",
            "2026-11-20",
            r#"{"kind":"note","title":"Synthetic","at":"2026-11-20T08:00:00Z"}
"#,
        );
        with_env(&mut home, "TZ", tz);
        let seen = native_terminal(&home, &["day", "results", "--show"]);
        assert_eq!(seen.code, Some(0), "{seen:?}");
        seen.stdout
    };
    // The memory crate also runs the colon-only lookup with Toronto
    // as the machine zone, even when the host itself is on UTC.
    assert_eq!(run(":"), run(""));
    assert!(run(":America/Toronto").contains("- 03:00 [note] Synthetic"));
    let invalid = run("Invalid/Zone");
    assert_eq!(
        invalid
            .matches("cannot read this machine's time zone")
            .count(),
        1,
        "{invalid}"
    );
    assert!(invalid.contains("- 08:00 [note] Synthetic"));
}

#[test]
fn successful_results_create_the_day_folder() {
    strict(NOW);
    let home = prepare_step(
        &Setup {
            id: "no-day-dir",
            cli: &[],
            files: &[(".plaintext", ""), ("settings.yaml", "timezone: Etc/UTC\n")],
        },
        tempfile::tempdir().unwrap(),
        |_, _| {},
    );
    assert!(!home.data.join("day").exists());
    let seen = observe(&home, &["day", "results"], &Side::Native);
    assert_eq!(seen.code, Some(0), "{seen:?}");
    assert!(home.data.join("day").is_dir());
}

#[test]
fn a_terminal_defers_full_question_json_and_repeated_pm_labels() {
    strict(NOW);
    let home = prepare_step(
        &Setup {
            id: "terminal-full-records",
            cli: &[],
            files: &[
                (".plaintext", ""),
                ("settings.yaml", "timezone: Etc/UTC\n"),
                (
                    "day/work-2026-11-20.json",
                    r#"{"day":"2026-11-20","handled":{},"rows":[],"questions":[{"id":"q-aaaa1111","step":"inbox","source":"agent","text":"Synthetic prompt","createdAt":"2026-11-20T08:10:00+00:00","closed":"","closedAt":"","options":[],"pick":"later","recheck":""}]}"#,
                ),
                (
                    "day/pm-edits.jsonl",
                    r#"{"day":"2026-11-17","draft":"Alpha: did a thing.\nBeta: other work.","shown":"Alpha: did a thing.\nBeta: other work.","body":"Beta: other work."}
{"day":"2026-11-18","draft":"Alpha: did more.\nBeta: more work.","shown":"Alpha: did more.\nBeta: more work.","body":"Beta: more work."}
"#,
                ),
            ],
        },
        tempfile::tempdir().unwrap(),
        |_, _| {},
    );
    for (args, route, marker) in [
        (
            &["day", "question", "list", "--json"][..],
            "day.question.list",
            "q-aaaa1111",
        ),
        (&["signals"], "signals", "- PM update"),
    ] {
        // A pipe must reach the populated branch for both fixtures.
        let piped = observe(&home, args, &Side::Native);
        assert_eq!(piped.code, Some(0), "{piped:?}");
        assert!(piped.stdout.contains(marker), "{piped:?}");
        let seen = native_terminal(&home, args);
        if route == "signals" {
            assert_eq!(seen.code, Some(0), "{seen:?}");
            assert!(
                seen.stdout.contains("leaves out the Alpha line"),
                "{seen:?}"
            );
            assert!(!piped.stdout.contains("Alpha"), "{piped:?}");
        } else {
            // step_rust16 compares this form with Python.
            assert_eq!(seen.code, Some(0), "{seen:?}");
            assert!(seen.stdout.contains(marker), "{seen:?}");
        }
    }
}

#[test]
fn a_linked_sealed_day_log_never_creates_a_replacement_key() {
    linked_results(false);
}

#[test]
fn linked_settings_cannot_create_a_key_during_clock_setup() {
    linked_results(true);
}

fn linked_results(linked_settings: bool) {
    use std::{fs, path::Path};
    let disk = tempfile::tempdir().unwrap();
    let original = disk.path().join("original.key");
    let log = disk.path().join("results/2026-11-20.jsonl");
    let mut home = linked_home(disk.path(), linked_settings, false);
    let original_settings = fs::read(home.data.join("settings.yaml")).unwrap();
    let before = fs::read(&log).unwrap();
    let args = ["day", "results", "--date", "2026-11-20", "--show"];
    let missing = native_terminal(&home, &args);
    assert!(!Path::new(&home.key).exists(), "a read created a new key");
    assert_eq!(missing.code, Some(2));
    assert!(missing.stdout.contains("restore the key"));
    assert!(!missing.stdout.contains("Synthetic"));
    assert!(fs::read(&log).unwrap() == before);
    assert!(fs::read(home.data.join("settings.yaml")).unwrap() == original_settings);

    with_env(&mut home, "CAREERBREW_KEY_FILE", original.to_str().unwrap());
    let restored = native_terminal(&home, &args);
    assert_eq!(restored.code, Some(0));
    assert!(restored.stdout.contains("Synthetic one"));
    assert!(!Path::new(&home.key).exists());
    assert!(fs::read(&log).unwrap() == before);
    assert!(fs::read(home.data.join("settings.yaml")).unwrap() == original_settings);
}

/// Names and keys out of name order: a sorted write would move them.
const ORDER_PROJECTS: (&str, &str) = (
    "work/projects.yaml",
    "projects:
  zeta:
    title: Zeta
    tasks: []
    sources:
    - status: ''
      ref: SYN-1
      kind: tracker
      checked_at: null
    memory: notes.md
  sample:
    promise:
      pm_observation:
        state: done
        revision: 0123456789abcdef0123456789abcdef
        due: ''
        day: '2026-11-19'
      due: '2026-11-19'
    kind: promise
    sources: []
  alpha:
    parent: zeta
    sources: []
    memory: few.md
",
);

/// Fresh project identities differ on each run.
fn without_ids(text: &str) -> String {
    text.split_inclusive(|c: char| !c.is_ascii_alphanumeric())
        .map(|part| {
            let word = part.trim_end_matches(|c: char| !c.is_ascii_alphanumeric());
            if word.len() == 32 && word.bytes().all(|b| b.is_ascii_hexdigit()) {
                part.replacen(word, "ID", 1)
            } else {
                part.to_owned()
            }
        })
        .collect()
}

/// #2006: each project writer keeps the order of the saved file and puts new
/// names and keys at the end, so the file is Python's byte for byte.
#[test]
fn project_writers_keep_the_order_of_the_file() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "file-order",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ORDER_PROJECTS,
            // More than 20 new references and a link, then one new reference.
            (
                "notes.md",
                "# Synthetic working notes\n- links: sample\n- trackers: SYN-2 SYN-3 SYN-4 SYN-5 SYN-6 SYN-7 SYN-8 SYN-9 SYN-10 SYN-11 SYN-12 SYN-13 SYN-14 SYN-15 SYN-16 SYN-17 SYN-18 SYN-19 SYN-20 SYN-21 SYN-22 SYN-23 SYN-24\n",
            ),
            ("few.md", "- tracker: ABC-1\n"),
            (
                "day/pm-shown-2026-11-20.json",
                "{\"raw\": \"Synthetic: one\", \"shown\": \"Synthetic: one\"}",
            ),
            (
                "sent.txt",
                "Tomorrow\n- Send the sample report\n- Fix the zebra build\n- Ask about the apple budget\n",
            ),
            SENT_LOCK,
            FEED_LOCK,
            SAVED_PM,
            RECEIPT,
            BINDING,
        ],
    });
    let listed = oracle::control(&home, &["work", "promise", "outcomes", "--json"]);
    let listed: serde_json::Value = serde_json::from_str(&listed.stdout).unwrap();
    let id = listed["outcomes"][0]["id"].as_str().unwrap().to_owned();
    let sent = home.data.join("sent.txt").display().to_string();
    let writers: [(&[&str], bool); 4] = [
        (&["work", "project", "sync"], false),
        (
            &["work", "project", "update", "alpha", "team", "New line"],
            false,
        ),
        (&["day", "pm-sent", &sent], false),
        (&["work", "promise", "accept", &id, "--yes"], true),
    ];
    for (args, terminal) in writers {
        let probe = |side: &Side| {
            let result = match (terminal, side) {
                (false, side) => observe(&home, args, side),
                (true, Side::Native) => common::native_terminal(&home, args),
                (true, side) => common::observe_tty(&home, args, side),
            };
            assert_eq!(result.code, Some(0), "{args:?} {result:?}");
            let text = std::fs::read_to_string(home.data.join(ORDER_PROJECTS.0)).unwrap();
            serde_json::json!(without_ids(&text))
        };
        let expected = oracle::answer(
            &format!("order/{}", oracle::next_case()),
            oracle::start(&home, args),
            || {
                let answer = probe(&Side::Python);
                assert_eq!(probe(&Side::Console), answer);
                answer
            },
        );
        assert_eq!(probe(&Side::Native), expected, "{args:?}");
    }
}

/// #2904, audit rows 14 to 16: a `--doc` path that Python rewrites before it
/// reads it, a missing file, and one source given twice. A relative path is
/// read in the folder of the checkout.
#[test]
fn learn_start_reads_sources_as_python_does() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "start-paths",
        cli: &[LEARN_START],
        files: PLAIN,
    });
    learn_extend(
        &home,
        &[
            ("n.md", "Synthetic home note.\n"),
            ("in/n.md", "Synthetic note.\n"),
            ("x/n.md", "Another synthetic note.\n"),
        ],
        &[],
    );
    let at = |name: &str| format!("a:{}", home_path(&home, name));
    let (dot, up, one, two) = (
        at("in/./n.md"),
        at("in/../x/n.md"),
        at("in/n.md"),
        at("x/n.md"),
    );
    let other = format!("b:{}", home_path(&home, "x/n.md"));
    let start = |rest: &[&'static str], docs: &[&str]| {
        let mut args: Vec<String> = owned(&["learn", "start", "alpha"]);
        for doc in docs {
            args.push("--doc".to_owned());
            args.push((*doc).to_owned());
        }
        args.extend(owned(rest));
        args
    };
    let cases: [(&str, Vec<String>); 9] = [
        ("learn.start dot", start(&["--consume"], &[&dot])),
        ("learn.start up", start(&[], &[&up])),
        ("learn.start home", start(&[], &["a:~/n.md"])),
        ("learn.start relative", start(&[], &["a:./LICENSE"])),
        ("learn.start missing", start(&[], &["a:missing.md"])),
        (
            "learn.start missing later",
            start(&["--consume"], &[&other, "a:./missing.md"]),
        ),
        ("learn.start twice", start(&[], &[&one, &one])),
        ("learn.start one key", start(&[], &[&one, &two])),
        (
            "learn.start consumed twice",
            start(&["--consume"], &[&one, &dot]),
        ),
    ];
    for (label, args) in cases {
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        assert_same(&home, &args, true, label);
    }
}

/// #2904, audit rows 17 and 18: a tour file with CRLF line ends, a missing
/// file and a byte order mark.
#[test]
fn learn_tour_add_reads_the_file_as_python_does() {
    strict(NOW);
    let home = learn_studied("tour-read", PLAIN);
    let src = home_path(&home, "src");
    let crlf = TOUR_OK.replace(", \"", ",\r\n\"");
    let bom = format!("\u{feff}{TOUR_OK}");
    learn_extend(
        &home,
        &[
            ("src/main.txt", "first\nsecond\n"),
            ("in/crlf.json", &crlf),
            ("in/bom.json", &bom),
        ],
        &[owned(&["learn", "start", "alpha", "--repo", &src])],
    );
    let crlf = home_path(&home, "in/crlf.json");
    let bom = home_path(&home, "in/bom.json");
    for (label, file) in [
        ("learn.tour.add crlf", crlf.as_str()),
        ("learn.tour.add missing", "./no-such-tour.json"),
        ("learn.tour.add bom", bom.as_str()),
    ] {
        assert_same(
            &home,
            &["learn", "tour", "add", "alpha", "intro", file, "--consume"],
            true,
            label,
        );
    }
}

/// #2904, audit row 19: Python prints the `repr` of a `KeyError` message,
/// which keeps letters outside ASCII.
#[test]
fn learn_answer_names_outside_ascii_match_python() {
    strict(NOW);
    let home = learn_studied("answer-names", PLAIN);
    for (label, project, concept) in [
        ("learn.answer concept", "alpha", "na\u{ef}ve-queue"),
        ("learn.answer project", "Proj\u{e9}t", "queue"),
        ("learn.answer quote", "alpha", "it's\u{200b}"),
    ] {
        let args = [
            "learn",
            "answer",
            project,
            concept,
            "--result",
            "wrong",
            "--confidence",
            "high",
            "--level",
            "apply",
            "--mode",
            "quiz",
        ];
        assert_same(&home, &args, true, label);
    }
}

// Intentional differences from Python (#3215). No recorded setup or answers.
fn preservation_home() -> Home {
    strict(NOW);
    prepare_step(
        &Setup {
            id: "learn-preservation",
            cli: &[],
            files: PLAIN,
        },
        tempfile::tempdir().unwrap(),
        |_, _| {},
    )
}

fn failing_runner(home: &mut Home) -> std::path::PathBuf {
    fake_tools(
        home,
        &[(
            "failure",
            "echo 'FAILED tests/test_add.py::test_add'; exit 1",
        )],
    );
    home._dir.path().join("fake-bin/failure")
}

#[test]
fn replay_start_preserves_the_solution() {
    let mut home = preservation_home();
    let runner = failing_runner(&mut home);
    let repo = merged_repo(&home);
    let args = [
        "learn",
        "replay",
        "start",
        "alpha",
        "7",
        "--repo",
        repo.to_str().unwrap(),
        "--python",
        runner.to_str().unwrap(),
    ];
    assert_eq!(observe(&home, &args, &Side::Native).code, Some(0));
    let dir = home.data.join("learn/alpha/replay/7");
    let files = [dir.join("tests/test_add.py"), dir.join("solution.txt")];
    for path in &files {
        std::fs::write(path, "my work").unwrap();
    }
    let resumed = observe_current(&home, &args, &Side::Native);
    assert!(resumed.stdout.contains("restart"), "{resumed:?}");
    for path in files {
        assert_eq!(std::fs::read(path).unwrap(), b"my work");
    }
}

fn import_docs(
    home: &Home,
    repo: Option<&std::path::Path>,
    docs: &[&str],
    consume: bool,
) -> Observed {
    let mut args = vec!["learn", "start", "languages"];
    if let Some(path) = repo {
        args.extend(["--repo", path.to_str().unwrap()]);
    }
    for doc in docs {
        args.extend(["--doc", *doc]);
    }
    if consume {
        args.push("--consume");
    }
    observe_current(home, &args, &Side::Native)
}

#[test]
fn consuming_colliding_labels_keeps_both_originals() {
    let home = preservation_home();
    let repo = sample_repo(&home);
    let cpp = home.home.join("cpp.md");
    let cs = home.home.join("csharp.md");
    std::fs::write(&cpp, "C++ notes").unwrap();
    std::fs::write(&cs, "C# notes").unwrap();
    for source in [None, Some(repo.as_path())] {
        let result = import_docs(
            &home,
            source,
            &[
                &format!("C++:{}", cpp.display()),
                &format!("C#:{}", cs.display()),
            ],
            true,
        );
        assert!(result.stdout.contains("distinct labels"), "{result:?}");
        assert_eq!(std::fs::read(&cpp).unwrap(), b"C++ notes");
        assert_eq!(std::fs::read(&cs).unwrap(), b"C# notes");
    }
}

#[test]
fn stale_manifest_cannot_consume_the_last_copy() {
    for with_repo in [false, true] {
        let home = preservation_home();
        let repo = with_repo.then(|| sample_repo(&home));
        let path = home.home.join("design.md");
        let label = format!("Design:{}", path.display());
        std::fs::write(&path, "notes").unwrap();
        let start = |consume| import_docs(&home, repo.as_deref(), &[&label], consume);
        assert_eq!(start(false).code, Some(0));
        let saved = home.data.join("learn/languages/inputs/doc/design.md");
        std::fs::remove_file(&saved).unwrap();
        for corrupt in [false, true] {
            if corrupt {
                std::fs::write(&saved, "other").unwrap();
            }
            assert_eq!(start(true).code, Some(2));
            assert_eq!(std::fs::read(&path).unwrap(), b"notes");
        }
        std::fs::write(&saved, "notes").unwrap();
        assert_eq!(start(true).code, Some(0));
        assert!(!path.exists());
        assert_eq!(std::fs::read(&saved).unwrap(), b"notes");
    }
}

#[test]
fn repository_import_rejects_invalid_utf8_before_writing() {
    let home = preservation_home();
    let repo = sample_repo(&home);
    let path = home.home.join("design.txt");
    let bytes = b"caf\xe9\n";
    std::fs::write(&path, bytes).unwrap();
    let result = import_docs(
        &home,
        Some(&repo),
        &[&format!("Design:{}", path.display())],
        true,
    );
    assert!(result.stdout.contains("UTF-8"), "{result:?}");
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    assert!(!home
        .data
        .join("learn/languages/inputs/doc/design.txt")
        .exists());
}
