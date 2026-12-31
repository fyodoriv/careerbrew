//! Parity cases for the `rust-25` native handlers (`src/steps/rust25.rs`):
//! each served route key runs in fresh synthetic homes on both sides, plus
//! cases the handler must refuse and one negative control.
//! Python answers are recorded in the pinned tree (#2247).
mod common;
#[path = "common/oracle.rs"]
mod oracle;
use careerbrew_vault::{canon::Canon, store::Store, synthetic::key_for_data};
use common::{assert_stopped_unwritten, observe_current, strict, Home, Observed, Setup, Side};
use oracle::{assert_same, compare_live};
use serde_json::json;
use std::path::Path;

// Python answers are recorded (#2247). Only the pinned recorder starts
// Python and the console script. A replay runs the native binary.

/// The observation in the form that a recording holds.
fn normal(seen: &Observed) -> Observed {
    oracle::observed(oracle::result(seen))
}

/// One side's run, then what `read` finds after it. A recording keeps both
/// for Python. A replay reads them back and starts no Python. A macro, so
/// that the value's type needs no `serde` bound.
macro_rules! seen_then {
    ($home:expr, $args:expr, $side:expr, $read:expr) => {{
        let (home, args, side): (&Home, &[&str], &Side) = ($home, $args, $side);
        let run = || {
            let mut seen = normal(&common::observe(home, args, side));
            let value = $read(&mut seen);
            (seen, value)
        };
        if matches!(side, Side::Python) {
            let key = oracle::next_case();
            let inputs = json!([oracle::start(home, args), args]);
            let mut live = None;
            let saved = oracle::answer(&key, inputs, || {
                let (seen, value) = run();
                let row = json!([oracle::result(&seen), value]);
                live = Some(value);
                row
            });
            let value = match live {
                Some(value) => value,
                None => serde_json::from_value(saved[1].clone()).unwrap(),
            };
            (oracle::observed(saved[0].clone()), value)
        } else {
            run()
        }
    }};
}

fn observe(home: &Home, args: &[&str], side: &Side) -> Observed {
    seen_then!(home, args, side, |_: &mut Observed| ()).0
}

fn prepare_setup(setup: &Setup) -> Home {
    let mut home = oracle::prepare_setup(setup);
    // A recording runs Python from a pinned tree. Name the built checkout, so
    // the native binary and the console script share its knowledge folder.
    common::native_checkout(&mut home);
    if !setup
        .cli
        .iter()
        .any(|args| args.starts_with(&["plugin", "add"]))
    {
        return home;
    }
    // A recorded plugin install keeps `<repo>` for the checkout. Name it
    // again, so the commands after it can read the plugin's source. Its
    // generated install times come from the real clock. Keep explicit
    // fixture times, which the metrics cases use as inputs.
    let source = common::repo().display().to_string();
    home.aliases.push((source.clone(), "<repo>"));
    let lock = home.data.join("plugins.lock.json");
    if let Ok(mut text) = std::fs::read_to_string(&lock) {
        let before = text.clone();
        text = text.replace("<repo>", &source);
        let held: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
        for entry in held["plugins"]
            .as_object()
            .into_iter()
            .flat_map(|m| m.values())
        {
            for field in ["installed_at", "first_installed_at"] {
                if let Some(at) = entry[field].as_str() {
                    text = text.replace(at, "2026-11-19T09:00:00+00:00");
                }
            }
        }
        if text != before {
            std::fs::write(&lock, text).unwrap();
            common::keep(&home);
        }
    }
    home
}

const NOW: &str = "2026-11-20T09:00:00";

const CORPORATE: (&str, &str) = ("machine.yaml", "role: corporate\n");

/// A profile that is not a map stops Python's `say`: the native side must
/// refuse, and the console script then gives Python's result.
const ODD_PROFILE: (&str, &str) = ("profile.yaml", "- one\n- two\n");

/// Terms that match the words these commands print.
const SAY_TERMS: (&str, &str) = (
    "sensitive-terms.txt",
    "careerbrew\ntrials\nalpha\ntarget\nhypothesis\nbookmark\nbaseline\nrecorded\nbatch the merges\n",
);

/// A goal and three income rows, written by the Python CLI (sealed when
/// the vault is on): 2026-10 is 25.05% of the target, 2026-09 33.3%.
const INCOME: &[&[&str]] = &[
    &[
        "indie",
        "goal",
        "--yes",
        "--monthly",
        "1000",
        "--by",
        "2027-06-30",
    ],
    &[
        "indie", "income", "--yes", "--month", "2026-10", "--amount", "250",
    ],
    &[
        "indie", "income", "--yes", "--month", "2026-09", "--amount", "333",
    ],
    &[
        "indie", "income", "--yes", "--month", "2026-10", "--amount", "0.5",
    ],
];

/// Two synthetic bets: `alpha` is complete and has two PIVOT readings in a
/// row, `beta` is a proposed bet with nothing filled in.
const BETS: (&str, &str) = (
    "indie/bets.yaml",
    "bets:\n  beta:\n    path: /nonexistent/beta\n    origin: ''\n    kind: ''\n    hypothesis: ''\n    metric: ''\n    success: null\n    pivot: null\n    higher_is_better: true\n    measure: ''\n    state: proposed\n    decided_at: ''\n  alpha:\n    path: /nonexistent/alpha\n    origin: ''\n    kind: product\n    hypothesis: synthetic devs pay for a widget\n    metric: users\n    success: 10.0\n    pivot: 2.0\n    higher_is_better: true\n    measure: ''\n    state: active\n    decided_at: '2026-11-01T09:00:00+00:00'\n    decided_readings: 1\n",
);

/// A bet with a stored measure command and both lines.
const BETS_STORED: (&str, &str) = (
    "indie/bets.yaml",
    "bets:\n  alpha:\n    path: /nonexistent/alpha\n    origin: ''\n    kind: product\n    hypothesis: synthetic devs pay for a widget\n    metric: users\n    success: 10.0\n    pivot: 2.0\n    higher_is_better: true\n    measure: echo 5\n    state: active\n    decided_at: ''\n",
);

const MEASURES: (&str, &str) = (
    "indie/measures.jsonl",
    "{\"at\": \"2026-11-02T09:00:00+00:00\", \"bet\": \"alpha\", \"status\": \"KEEP\", \"value\": 12.0}\n{\"at\": \"2026-11-09T09:00:00+00:00\", \"bet\": \"alpha\", \"status\": \"PIVOT\", \"value\": 1.0}\n{\"at\": \"2026-11-16T09:00:00+00:00\", \"bet\": \"alpha\", \"status\": \"PIVOT\", \"value\": 1.5}\n{\"at\": \"2026-11-16T09:00:00+00:00\", \"bet\": \"gone\", \"status\": \"WATCH\", \"value\": 4}\n",
);

/// A bet with a first reading date and readings before it; the baseline row does not count (issue #353).
const BETS_FIRST: (&str, &str) = (
    "indie/bets.yaml",
    "bets:\n  alpha:\n    path: /nonexistent/alpha\n    origin: ''\n    kind: product\n    hypothesis: synthetic devs pay for a widget\n    metric: users\n    success: 10.0\n    pivot: 2.0\n    higher_is_better: true\n    measure: ''\n    first_reading: '2026-11-10'\n    state: active\n    decided_at: ''\n",
);

const MEASURES_EARLY: (&str, &str) = (
    "indie/measures.jsonl",
    "{\"at\": \"2026-11-01T09:00:00+00:00\", \"baseline\": true, \"bet\": \"alpha\", \"status\": \"WATCH\", \"value\": 0.0}\n{\"at\": \"2026-11-02T09:00:00+00:00\", \"bet\": \"alpha\", \"status\": \"PIVOT\", \"value\": 0.0}\n{\"at\": \"2026-11-09T09:00:00+00:00\", \"bet\": \"alpha\", \"status\": \"PIVOT\", \"value\": 1.0}\n{\"at\": \"2026-11-16T09:00:00+00:00\", \"bet\": \"alpha\", \"status\": \"KEEP\", \"value\": 12.0}\n",
);

/// Two trials: a closed indie one and an open work one (non-ASCII text).
const TRIALS: (&str, &str) = (
    "peer/experiments.jsonl",
    "{\"baseline\": 1.5, \"change\": \"batch the merges\", \"closed\": \"2026-11-10T09:00:00+00:00\", \"id\": \"x-indie-1\", \"lesson\": \"\", \"metric\": \"hours_per_outcome\", \"side\": \"indie\", \"started\": \"2026-11-01T09:00:00+00:00\", \"value\": 1.2, \"verdict\": \"KEEP\"}\n{\"baseline\": 0.25, \"change\": \"check the gate first, trié\", \"closed\": \"\", \"id\": \"x-work-1\", \"lesson\": \"L-indie-1\", \"metric\": \"step_fail_rate\", \"side\": \"work\", \"started\": \"2026-11-18T09:00:00+00:00\", \"value\": null, \"verdict\": \"\"}\n",
);

fn refuses(setup: &Setup, args: &[&str], label: &str) {
    let home = prepare_setup(setup);
    assert!(
        !assert_same(&home, args, false, label),
        "{label}: {args:?} served"
    );
}

/// A corporate machine: Python's role error, natively.
fn serves(setup: &Setup, args: &[&str], label: &str) {
    let home = prepare_setup(setup);
    assert!(
        assert_same(&home, args, true, label),
        "{label}: {args:?} handed over"
    );
    assert_eq!(observe(&home, args, &Side::Native).code, Some(2), "{label}");
}

/// A damaged record: one plain line, exit 2, and no output.
fn stops(setup: &Setup, args: &[&str], label: &str) {
    let home = prepare_setup(setup);
    let seen = observe(&home, args, &Side::Native);
    assert_eq!(seen.code, Some(2), "{label}: {args:?}");
    assert!(seen.stdout.is_empty(), "{label}: {args:?}");
}

/// Each saving command, in a plaintext home, writes and prints what Python does.
fn assert_saves(id: &'static str, files: &[(&'static str, &'static str)], commands: &[&[&str]]) {
    let mut all = vec![(".plaintext", ""), ("settings.yaml", "timezone: Etc/UTC\n")];
    all.extend_from_slice(files);
    let home = prepare_setup(&Setup {
        id,
        cli: &[],
        files: Box::leak(all.into_boxed_slice()),
    });
    for args in commands {
        assert_same(&home, args, true, id);
    }
}

#[test]
fn web_rotate_token_matches_python() {
    strict(NOW);
    // Route key: "web.rotate-token".
    let home = prepare_setup(&Setup {
        id: "rotate",
        cli: &[],
        files: &[],
    });
    assert_same(
        &home,
        &["web", "rotate-token"],
        true,
        "web.rotate-token confirm",
    );
    let terms = Setup {
        id: "rotate-terms",
        cli: &[],
        files: &[ODD_PROFILE],
    };
    refuses(
        &terms,
        &["web", "rotate-token"],
        "web.rotate-token redaction",
    );
}

fn stored_web_token(home: &Home) -> (String, String) {
    let path = careerbrew_web::token::web_token_path(&home.data);
    let sealed = std::fs::read(&path).unwrap();
    assert!(sealed.starts_with(b"gAAAAA") || sealed.starts_with(b"CBV1\n"));
    let keys = |create| key_for_data(&home.data, Path::new(&home.key), create);
    let store = Store::new(&home.data, true, &keys);
    let Canon::Map(fields) = store.read_json(&path, Canon::Null, false).unwrap() else {
        panic!("expected a sealed token record");
    };
    let field = |name: &str| {
        fields
            .iter()
            .find_map(|(key, value)| match (key, value) {
                (Canon::Str(key), Canon::Str(value)) if key == name => Some(value.clone()),
                _ => None,
            })
            .expect("token record field is present")
    };
    let token = field("token");
    assert!(careerbrew_web::token::token_shape(&token));
    (token, field("created"))
}

#[test]
fn web_rotate_token_confirmed_matches_python_and_replaces_the_sealed_token() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "rotate-confirmed",
        cli: &[],
        files: &[("settings.yaml", "web_token_max_days: 21\n")],
    });
    let args = &["web", "rotate-token", "--yes"];
    let read = |_: &mut Observed| stored_web_token(&home).1;
    let (python, python_created) = seen_then!(&home, args, &Side::Python, read);
    assert_eq!(python.code, Some(0));
    let native = observe(&home, args, &Side::Native);
    assert_eq!(native.code, Some(0), "confirmed rotation must run natively");
    assert_eq!(native, python);
    assert!(native.stdout.contains("the new token lasts 21 days"));
    let (previous_token, native_created) = stored_web_token(&home);
    assert_eq!(native_created, python_created);
    assert!(!native.stdout.contains(&previous_token));

    let lock = std::fs::File::open(home.data.join("day/web.lock")).unwrap();
    lock.lock().unwrap();
    // A busy lock makes the rotation wait, as Python's does.
    let release = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(1));
        assert!(lock.unlock().is_ok());
    });
    let next = observe_current(&home, args, &Side::Native);
    release.join().unwrap();
    assert_eq!(next.code, Some(0));
    assert_eq!(next.events.len(), 2 * native.events.len());
    let (next_token, _) = stored_web_token(&home);
    assert!(next_token != previous_token);
    assert!(!next.stdout.contains(&next_token));
}

#[test]
fn indie_goal_matches_python() {
    strict(NOW);
    // Route key: "indie.goal".
    let home = prepare_setup(&Setup {
        id: "goal",
        cli: INCOME,
        files: &[],
    });
    assert_same(
        &home,
        &["indie", "goal", "--monthly", "2", "--json"],
        true,
        "indie.goal without confirmation",
    );
    assert_same(&home, &["indie", "goal"], true, "indie.goal set");
    assert_same(&home, &["indie", "goal", "--json"], true, "indie.goal json");
    assert_same(
        &home,
        &["indie", "goal", "--yes", "--monthly", "0"],
        true,
        "indie.goal zero target",
    );
    let empty = prepare_setup(&Setup {
        id: "goal-empty",
        cli: &[],
        files: &[],
    });
    assert_same(&empty, &["indie", "goal"], true, "indie.goal not set");
    assert_same(
        &empty,
        &["indie", "goal", "--json"],
        true,
        "indie.goal unset json",
    );
    let plain = prepare_setup(&Setup {
        id: "goal-plain",
        cli: &[],
        files: &[
            ("indie/goal.yaml", "monthly: 800\nby: null\n"),
            (
                "indie/income.jsonl",
                "{\"amount\": 100, \"bet\": \"\", \"month\": \"2026-09\"}\n",
            ),
        ],
    });
    assert_same(&plain, &["indie", "goal"], true, "indie.goal no record");
    assert_same(
        &plain,
        &["indie", "goal", "--json"],
        true,
        "indie.goal plain json",
    );
    assert_saves(
        "goal-write",
        &[],
        &[
            &["indie", "goal", "--yes", "--monthly", "1200"],
            &[
                "indie",
                "goal",
                "--yes",
                "--monthly",
                "99.5",
                "--by",
                "20271231",
                "--json",
            ],
            &[
                "indie",
                "goal",
                "--yes",
                "--monthly",
                "100000000000000000000",
                "--by",
                "2027-W52-5",
            ],
            &[
                "indie",
                "goal",
                "--yes",
                "--monthly",
                "1000",
                "--by",
                "2027-13-01",
            ],
            &[
                "indie",
                "goal",
                "--yes",
                "--monthly",
                "1000",
                "--by",
                "soon",
            ],
        ],
    );
    // 12.5 of 1000 is 1.25%: an exact tie for round(..., 1).
    let tie = prepare_setup(&Setup {
        id: "goal-tie",
        cli: &[
            &["indie", "goal", "--yes", "--monthly", "1000"],
            &[
                "indie", "income", "--yes", "--month", "2026-10", "--amount", "12.5",
            ],
        ],
        files: &[],
    });
    assert_same(&tie, &["indie", "goal"], true, "indie.goal tie");
    serves(
        &Setup {
            id: "goal-corp",
            cli: &[],
            files: &[CORPORATE],
        },
        &["indie", "goal"],
        "indie.goal corporate",
    );
    stops(
        &Setup {
            id: "goal-bad",
            cli: &[],
            files: &[("indie/goal.yaml", "monthly: '900'\n")],
        },
        &["indie", "goal"],
        "indie.goal text target",
    );
}

#[test]
fn indie_income_matches_python() {
    strict(NOW);
    // Route key: "indie.income".
    let home = prepare_setup(&Setup {
        id: "income",
        cli: INCOME,
        files: &[],
    });
    assert_same(
        &home,
        &[
            "indie", "income", "--month", "2026-10", "--amount", "0", "--json",
        ],
        true,
        "indie.income without confirmation",
    );
    assert_same(&home, &["indie", "income"], true, "indie.income recorded");
    assert_same(
        &home,
        &["indie", "income", "--json"],
        true,
        "indie.income json",
    );
    assert_same(
        &home,
        &["indie", "income", "--yes", "--amount", "5"],
        true,
        "indie.income no month",
    );
    assert_same(
        &home,
        &[
            "indie", "income", "--yes", "--month", "2026-13", "--amount", "5",
        ],
        true,
        "indie.income bad month",
    );
    assert_same(
        &home,
        &[
            "indie", "income", "--yes", "--month", "2026-10", "--amount", "5", "--bet", "nobody",
        ],
        true,
        "indie.income unknown bet",
    );
    let empty = prepare_setup(&Setup {
        id: "income-empty",
        cli: &[],
        files: &[],
    });
    assert_same(&empty, &["indie", "income"], true, "indie.income none");
    assert_saves(
        "income-write",
        &[BETS, MEASURES],
        &[
            &[
                "indie", "income", "--yes", "--month", "2026-10", "--amount", "5",
            ],
            &[
                "indie", "income", "--yes", "--month", "2026-09", "--amount", "0.25", "--bet",
                "alpha", "--json",
            ],
        ],
    );
    // A sealed home stays sealed and holds the row Python writes.
    let sealed = prepare_setup(&Setup {
        id: "income-sealed",
        cli: INCOME,
        files: &[],
    });
    let args = &[
        "indie", "income", "--yes", "--month", "2026-08", "--amount", "7",
    ];
    let read = || {
        let path = sealed.data.join("indie/income.jsonl");
        assert!(std::fs::read(&path)
            .unwrap()
            .starts_with(careerbrew_vault::MAGIC));
        let keys = |create| key_for_data(&sealed.data, Path::new(&sealed.key), create);
        Store::new(&sealed.data, true, &keys)
            .read_text(&path, None, false)
            .unwrap()
            .unwrap()
    };
    let (python, expected) = seen_then!(&sealed, args, &Side::Python, |_: &mut Observed| read());
    let native = observe(&sealed, args, &Side::Native);
    assert_eq!(native.code, Some(0));
    assert_eq!(native.stdout, python.stdout);
    assert_eq!(read(), expected);
    stops(
        &Setup {
            id: "income-bad-row",
            cli: &[],
            files: &[(
                "indie/income.jsonl",
                "{\"amount\": \"7\", \"month\": \"2026-10\"}\n",
            )],
        },
        &["indie", "income"],
        "indie.income text amount",
    );
}

#[test]
fn indie_bets_matches_python() {
    strict(NOW);
    // Route key: "indie.bets".
    let home = prepare_setup(&Setup {
        id: "bets",
        cli: &[],
        files: &[BETS, MEASURES],
    });
    assert_same(&home, &["indie", "bets"], true, "indie.bets text");
    assert_same(&home, &["indie", "bets", "--json"], true, "indie.bets json");
    let early = prepare_setup(&Setup {
        id: "bets-early",
        cli: &[],
        files: &[BETS_FIRST, MEASURES_EARLY],
    });
    assert_same(
        &early,
        &["indie", "bets", "--json"],
        true,
        "indie.bets early readings json",
    );
    let empty = prepare_setup(&Setup {
        id: "bets-empty",
        cli: &[],
        files: &[],
    });
    assert_same(&empty, &["indie", "bets"], true, "indie.bets none");
    assert_same(
        &empty,
        &["indie", "bets", "--json"],
        true,
        "indie.bets none json",
    );
    // A damaged bet stops with one plain line.
    let damaged = prepare_setup(&Setup {
        id: "bets-no-state",
        cli: &[],
        files: &[(
            "indie/bets.yaml",
            "bets:\n  gamma:\n    path: /nonexistent/gamma\n",
        )],
    });
    let stopped = observe(&damaged, &["indie", "bets"], &Side::Native);
    assert_eq!(stopped.code, Some(2));
    assert!(stopped.stdout.is_empty());
    // A term that matches across two lines hides nothing: one `say` each.
    let across = prepare_setup(&Setup {
        id: "bets-across",
        cli: &[],
        files: &[BETS, ("sensitive-terms.txt", "measure bets\n")],
    });
    assert_same(&across, &["indie", "bets"], true, "indie.bets across lines");
    refuses(
        &Setup {
            id: "bets-terms",
            cli: &[],
            files: &[BETS, ODD_PROFILE],
        },
        &["indie", "bets"],
        "indie.bets redaction",
    );
    serves(
        &Setup {
            id: "bets-corp",
            cli: &[],
            files: &[BETS, CORPORATE],
        },
        &["indie", "bets"],
        "indie.bets corporate",
    );
}

/// An undo keeps the reading's place, so a past decision still points at the
/// same reading. The decision came after two readings; the second is undone.
const UNDONE_ONE: (&str, &str) = (
    "indie/measures.jsonl",
    "{\"at\": \"2026-11-02T09:00:00+00:00\", \"bet\": \"alpha\", \"status\": \"PIVOT\", \"value\": 1.0}\n{\"bet\": \"alpha\", \"removed\": true}\n{\"at\": \"2026-11-09T09:00:00+00:00\", \"bet\": \"alpha\", \"status\": \"PIVOT\", \"value\": 1.0}\n",
);

const UNDONE_TWO: (&str, &str) = (
    "indie/measures.jsonl",
    "{\"at\": \"2026-11-02T09:00:00+00:00\", \"bet\": \"alpha\", \"status\": \"PIVOT\", \"value\": 1.0}\n{\"bet\": \"alpha\", \"removed\": true}\n{\"at\": \"2026-11-09T09:00:00+00:00\", \"bet\": \"alpha\", \"status\": \"PIVOT\", \"value\": 1.0}\n{\"at\": \"2026-11-16T09:00:00+00:00\", \"bet\": \"alpha\", \"status\": \"PIVOT\", \"value\": 1.5}\n",
);

#[test]
fn undone_readings_keep_their_place_as_python_does() {
    strict(NOW);
    for (id, measures, held) in [
        ("undone-one", UNDONE_ONE, false),
        ("undone-two", UNDONE_TWO, true),
    ] {
        let home = prepare_setup(&Setup {
            id,
            cli: &[],
            files: &[("settings.yaml", "timezone: Etc/UTC\n"), (".plaintext", "")],
        });
        plant(&home, measures.0, measures.1);
        plant(
            &home,
            "indie/bets.yaml",
            &format!(
                "bets:\n  alpha:\n    path: {}\n    origin: ''\n    kind: product\n    hypothesis: synthetic devs pay\n    metric: users\n    success: 10.0\n    pivot: 2.0\n    higher_is_better: true\n    measure: echo 1\n    state: active\n    decided_at: ''\n    decided_readings: 2\n",
                home.data.join("indie").display()
            ),
        );
        assert_same(
            &home,
            &["indie", "bets", "--json"],
            true,
            "undone indie.bets",
        );
        let bets = observe(&home, &["indie", "bets"], &Side::Native);
        assert_eq!(bets.stdout.contains(" HELD"), held, "{id}");
        assert_same(&home, &["indie", "run"], true, "undone indie.run");
    }
}

#[test]
fn indie_bet_matches_python() {
    strict(NOW);
    // Route key: "indie.bet".
    let home = prepare_setup(&Setup {
        id: "bet",
        cli: &[],
        files: &[BETS],
    });
    assert_same(
        &home,
        &["indie", "bet", "nobody"],
        true,
        "indie.bet unknown",
    );
    assert_same(
        &home,
        &["indie", "bet", "nobody", "--kind", "product", "--json"],
        true,
        "indie.bet unknown with fields",
    );
    for args in [
        &["indie", "bet", "alpha"][..],
        &["indie", "bet", "alpha", "--json"],
        &["indie", "bet", "beta"],
        &["indie", "bet", "beta", "--json"],
    ] {
        assert_same(&home, args, true, "indie.bet show");
    }
}

/// Every field, typed number and error of `indie bet` as Python saves it.
#[test]
fn indie_bet_saves_as_python_does() {
    strict(NOW);
    assert_saves(
        "bet-save",
        &[BETS],
        &[
            &[
                "indie",
                "bet",
                "beta",
                "--kind",
                "product",
                "--hypothesis",
                "  synthetic   devs pay, tri\u{e9} ",
                "--metric",
                "users",
                "--success",
                "10",
                "--pivot",
                "2.5",
                "--measure",
                "echo '5 users'",
                "--lower-is-better",
                "--first-reading",
                "20270301",
                "--deadline",
                "2027-W09-1",
                "--goal",
                "synthetic goal",
                "--users",
                "5",
                "--mrr",
                "20.5",
            ],
            &[
                "indie",
                "bet",
                "alpha",
                "--kind",
                "product",
                "--users-command",
                "echo 3",
                "--mrr-stripe",
                "env:SYNTHETIC",
                "--json",
            ],
            &["indie", "bet", "alpha", "--users", "7"],
            &["indie", "bet", "beta", "--first-reading", "soon"],
            &["indie", "bet", "beta", "--deadline", "2027-02-30"],
            &["indie", "bet", "beta", "--mrr-stripe", "plain"],
            &["indie", "bet", "beta", "--measure", "echo '5"],
            &["indie", "bet", "beta", "--measure", "cd x"],
            &["indie", "bet", "beta", "--measure", "echo 1 | cat"],
            &["indie", "bet", "beta", "--measure", "echo ~/x"],
            &["indie", "bet", "beta", "--mrr-command", "echo \"a"],
        ],
    );
}

/// #393: no shell reads the saved command, so a home path would fail at each
/// reading. It is refused when it is saved. Python refuses `~` only: the
/// `$HOME` forms are an intentional difference (docs/rust-migration.md).
#[test]
fn a_measure_with_a_home_path_is_refused_when_it_is_saved() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "bet-home-path",
        cli: &[],
        files: &[BETS_STORED],
    });
    let save = |command: &str| {
        let args = ["indie", "bet", "alpha", "--measure", command, "--yes"];
        observe(&home, &args, &Side::Native)
    };
    let bets = || std::fs::read_to_string(home.data.join(BETS_STORED.0)).unwrap();
    for (command, name) in [
        ("node ~/x.mjs", "~"),
        ("node $HOME/x.mjs", "$HOME"),
        ("node \"$HOME/x.mjs\"", "$HOME"),
        ("node ${HOME}/x.mjs", "$HOME"),
        ("node x.mjs --out=$HOME", "$HOME"),
        ("node x.mjs --out=\"$HOME/result\"", "$HOME"),
        ("node x.mjs '--out=${HOME}'", "$HOME"),
        // `-c` is a script only for a shell, and only right after the flag.
        ("node x.mjs -c \"$HOME/settings\"", "$HOME"),
        ("sh -c true $HOME/x", "$HOME"),
        // An escaped space joins words, in the check as in the argument list.
        ("node a\\ b\\ c\\ d $HOME/x", "$HOME"),
    ] {
        let got = save(command);
        assert_ne!(got.code, Some(0), "{command}: {}", got.stdout);
        let want = format!("replace {name} with an absolute or repo-relative path");
        assert!(got.stdout.contains(&want), "{command}: {}", got.stdout);
        assert_eq!(bets(), BETS_STORED.1, "{command}: the bet changed");
    }
    // A shell reads the script after `-c`, and a longer name is another one.
    for command in [
        "sh -c '$HOME/x'",
        "sh -c $HOME/bin/metric",
        "bash -lc '$HOME/bin/metric'",
        "/bin/zsh -ec \"${HOME}/bin/metric\"",
        "env dash -c $HOME/bin/metric",
        "ksh -c '$HOME/bin/metric'",
        "node a\\ b\\ c\\ d",
        "node x.mjs '$HOMEPAGE'",
    ] {
        let got = save(command);
        assert_eq!(got.code, Some(0), "{command}: {}", got.stdout);
    }
}

/// Only the owner changes a stored command or line (issue #1230). Python
/// refuses too, so each case requires the native binary itself to answer.
#[test]
fn indie_bet_change_without_yes_refuses_natively() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "bet-stored",
        cli: &[],
        files: &[BETS_STORED],
    });
    for (flag, value) in [
        ("--measure", "echo 9"),
        ("--success", "11"),
        ("--pivot", "4"),
    ] {
        let args = [
            "indie", "bet", "alpha", flag, value, "--users", "5", "--mrr", "20",
        ];
        assert_same(&home, &args, true, "indie.bet change without --yes");
        let native = observe(&home, &args, &Side::Native);
        assert_eq!(native.code, Some(2), "{flag}");
        let bets = std::fs::read_to_string(home.data.join(BETS_STORED.0)).unwrap();
        assert_eq!(bets, BETS_STORED.1, "{flag}: the bet changed");
        assert!(
            !home.data.join("indie/facts.jsonl").exists(),
            "{flag}: a typed number was saved"
        );
    }
    // An unchanged value is no change.
    assert_saves(
        "bet-unchanged",
        &[BETS_STORED],
        &[&[
            "indie",
            "bet",
            "alpha",
            "--measure",
            " echo  5 ",
            "--success",
            "10",
        ]],
    );
}

#[test]
fn indie_decide_matches_python() {
    strict(NOW);
    // Route key: "indie.decide".
    let home = prepare_setup(&Setup {
        id: "decide",
        cli: &[],
        files: &[BETS, MEASURES],
    });
    assert_same(
        &home,
        &["indie", "decide", "alpha", "pause"],
        true,
        "indie.decide no yes",
    );
    assert_same(
        &home,
        &["indie", "decide", "nobody", "kill", "--yes"],
        true,
        "indie.decide unknown",
    );
    assert_same(
        &home,
        &["indie", "decide", "beta", "activate", "--yes"],
        true,
        "indie.decide lacks",
    );
}

/// A home with one complete proposed bet, `alpha`, whose repo folder exists
/// and whose measure command is `command`.
fn proposed_home(id: &'static str, plain: bool, command: &str) -> Home {
    let files: &[(&str, &str)] = if plain {
        &[(".plaintext", ""), ("settings.yaml", "timezone: Etc/UTC\n")]
    } else {
        &[("settings.yaml", "timezone: Etc/UTC\n")]
    };
    let mut home = prepare_setup(&Setup {
        id,
        cli: &[],
        files: Box::leak(files.to_vec().into_boxed_slice()),
    });
    // Replay uses a narrow PATH. Keep the fixture's measure commands
    // available without loading any tools from the host PATH.
    common::fake_tools(
        &mut home,
        &[
            ("echo", r#"printf '%s\n' "$*""#),
            ("false", "exit 1"),
            ("true", "exit 0"),
        ],
    );
    plant(&home, "repo/keep", "");
    plant(
        &home,
        "indie/bets.yaml",
        &format!(
            "bets:\n  alpha:\n    path: {}\n    origin: ''\n    kind: product\n    hypothesis: synthetic devs pay\n    metric: users\n    success: 10.0\n    pivot: 2.0\n    higher_is_better: true\n    measure: {command}\n    state: proposed\n    decided_at: ''\n",
            home.data.join("repo").display()
        ),
    );
    home
}

/// A new project record holds a random id, so its file is compared as text
/// without the id line, and the rest as usual.
fn assert_same_but_project_id(home: &Home, args: &[&str], plain: bool, label: &str) {
    let run = |side: &Side| {
        seen_then!(home, args, side, |seen: &mut Observed| {
            seen.files
                .retain(|file| !file.starts_with("work/projects.yaml "));
            plain.then(|| {
                std::fs::read_to_string(home.data.join("work/projects.yaml"))
                    .unwrap_or_default()
                    .lines()
                    .filter(|line| !line.contains("incarnation_id"))
                    .collect::<Vec<_>>()
                    .join("\n")
            })
        })
    };
    assert_eq!(run(&Side::Native), run(&Side::Python), "{label}: {args:?}");
}

#[test]
fn indie_decide_saves_as_python_does() {
    strict(NOW);
    for (id, plain, command) in [
        ("decide-plain", true, "echo 5"),
        ("decide-sealed", false, "echo 12"),
        ("decide-fails", true, "'false'"),
        ("decide-words", true, "echo many"),
        ("decide-missing", true, "synthetic-no-such-tool"),
        ("decide-silent", true, "'true'"),
    ] {
        let home = proposed_home(id, plain, command);
        for decision in ["activate", "persevere", "pause", "pivot", "kill"] {
            let args = ["indie", "decide", "alpha", decision, "--yes"];
            assert_same_but_project_id(&home, &args, plain, id);
        }
    }
}

#[test]
fn indie_measure_matches_python() {
    strict(NOW);
    // Route key: "indie.measure".
    let home = prepare_setup(&Setup {
        id: "measure",
        cli: &[],
        files: &[BETS],
    });
    assert_same(
        &home,
        &["indie", "measure", "alpha", "--value", "0", "--json"],
        true,
        "indie.measure without confirmation",
    );
    assert_same(
        &home,
        &["indie", "measure", "nobody"],
        true,
        "indie.measure unknown",
    );
    assert_same(
        &home,
        &["indie", "measure", "beta", "--json"],
        true,
        "indie.measure no command",
    );
}

#[test]
fn indie_measure_names_the_gain_rows_and_repair() {
    strict(NOW);
    let home = proposed_home(
        "measure-gain-rows",
        true,
        &format!("'{} career gains --confirmed'", common::BIN),
    );
    plant(&home, "sensitive-terms.txt", "CANARY-GAIN-7Q\n");
    let row = json!({"id":"CANARY-GAIN-7Q","stage":"reply","tool":"careerbrew",
        "day":"2026-11-01","evidence_kind":"event","state":"pending"});
    plant(&home, "career/gains.jsonl", &format!("{row}\n{row}\n"));
    let reason = "career/gains.jsonl uses one gain id more than once, in rows 1 and 2, so give each gain a unique id with `careerbrew data edit career/gains.jsonl`.";
    for (args, prefix) in [
        (&["indie", "measure", "alpha"][..], ""),
        (
            &["indie", "decide", "alpha", "activate", "--yes"][..],
            "bet alpha cannot be active yet: its baseline reading failed: ",
        ),
    ] {
        let out = common::native_command(&home, args).output().unwrap();
        assert_eq!(out.status.code(), Some(2), "{out:?}");
        assert!(out.stderr.is_empty());
        assert_eq!(String::from_utf8(out.stdout).unwrap(), format!("error: {prefix}the measure command of alpha failed (exit 1): no reading recorded. The command said: {reason} (breaks US-112)\n"));
        assert!(!home.data.join("indie/measures.jsonl").exists());
    }
}

#[test]
fn only_gains_forwards_a_redacted_error_line() {
    strict(NOW);
    for (id, command, stderr, suffix) in [
        ("measure-other", "other", true, ""),
        ("measure-impostor", "other career gains", true, ""),
        ("measure-subcommand", "careerbrew career gain", true, ""),
        (
            "measure-stderr",
            "careerbrew career gains",
            true,
            ". The command said: first [REDACTED]",
        ),
        (
            "measure-stdout",
            "careerbrew career gains",
            false,
            ". The command said: fallback [REDACTED]",
        ),
    ] {
        let mut home = proposed_home(id, true, command);
        if !suffix.is_empty() {
            plant(&home, "sensitive-terms.txt", "CANARY-GAIN-7Q\n");
        }
        let mut script = String::from("echo 'error: fallback CANARY-GAIN-7Q'\necho 'notice' >&2\n");
        if stderr {
            script.push_str("echo 'error: first CANARY-GAIN-7Q' >&2\necho 'error: second' >&2\n");
        }
        script.push_str("exit 3");
        common::fake_tools(&mut home, &[("careerbrew", &script), ("other", &script)]);
        let out = common::native_command(&home, &["indie", "measure", "alpha", "--json"])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(2), "{out:?}");
        assert!(out.stderr.is_empty());
        assert_eq!(String::from_utf8(out.stdout).unwrap(), format!("error: the measure command of alpha failed (exit 3): no reading recorded{suffix} (breaks US-112)\n"));
        assert!(!home.data.join("indie/measures.jsonl").exists());
        let events = std::fs::read_to_string(home.data.join("logs/events.jsonl")).unwrap();
        assert!(!events.contains("CANARY") && !events.contains("no reading recorded"));
    }
}

#[test]
fn indie_measure_saves_as_python_does() {
    strict(NOW);
    for (id, plain, command) in [
        ("measure-plain", true, "echo 1"),
        ("measure-sealed", false, "echo 1_000"),
        ("measure-fails", true, "'false'"),
        ("measure-words", true, "echo many"),
    ] {
        let home = proposed_home(id, plain, command);
        for flags in [
            &[][..],
            &["--json"],
            &["--value", "3", "--yes"],
            &["--value", "11", "--yes", "--json"],
        ] {
            let mut args = vec!["indie", "measure", "alpha"];
            args.extend_from_slice(flags);
            assert_same(&home, &args, true, id);
        }
    }
    // Held, and a first reading that is not due yet.
    assert_saves(
        "measure-held",
        &[BETS_STORED, MEASURES],
        &[&["indie", "measure", "alpha", "--value", "1", "--yes"]],
    );
    let later = proposed_home("measure-later", true, "echo 1");
    let first = "2027-03-31";
    let set = ["indie", "bet", "alpha", "--first-reading", first];
    assert_same(&later, &set, true, "first reading date");
    assert_saves(
        "measure-early",
        &[(
            "indie/bets.yaml",
            "bets:\n  alpha:\n    path: ''\n    first_reading: '2027-03-31'\n    state: active\n",
        )],
        &[&["indie", "measure", "alpha", "--value", "1", "--yes"]],
    );
}

#[test]
fn indie_measure_remove_last_matches_python() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "measure-remove-last",
        cli: &[&["indie", "measure", "alpha", "--value", "1", "--yes"]],
        files: &[BETS],
    });
    let args = &["indie", "measure", "alpha", "--remove-last", "--yes"];
    let python = observe(&home, args, &Side::Python);
    assert_eq!(python.code, Some(0));
    let native = observe(&home, args, &Side::Native);
    assert_eq!(native.code, Some(0), "undo must run natively");
    assert_eq!(native, python);
    assert_eq!(native.stdout, "bet alpha: removed latest reading\n");
    let path = home.data.join(MEASURES.0);
    assert!(std::fs::read(&path)
        .unwrap()
        .starts_with(careerbrew_vault::MAGIC));
    let keys = |create| key_for_data(&home.data, Path::new(&home.key), create);
    let store = Store::new(&home.data, true, &keys);
    assert_eq!(
        store.read_text(&path, None, false).unwrap().unwrap(),
        "{\"bet\": \"alpha\", \"removed\": true}\n"
    );
}

#[test]
fn indie_measure_remove_last_preserves_other_rows_and_requires_confirmation() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "measure-remove-last-history",
        cli: &[],
        files: &[BETS, MEASURES, (".plaintext", "")],
    });
    for (bet, flags) in [
        ("alpha", &["--remove-last"][..]),
        ("nobody", &["--remove-last", "--yes"][..]),
        ("beta", &["--remove-last", "--yes"][..]),
    ] {
        let mut args = vec!["indie", "measure", bet];
        args.extend_from_slice(flags);
        assert_same(&home, &args, true, "undo error");
        assert_eq!(
            std::fs::read_to_string(home.data.join(MEASURES.0)).unwrap(),
            MEASURES.1
        );
    }
    let args = &[
        "indie",
        "measure",
        "alpha",
        "--remove-last",
        "--yes",
        "--json",
    ];
    assert_same(&home, args, true, "undo in JSON");
    let mut expected: Vec<_> = MEASURES.1.lines().collect();
    let marker = "{\"bet\": \"alpha\", \"removed\": true}";
    expected[2] = marker;
    assert_eq!(
        std::fs::read_to_string(home.data.join(MEASURES.0)).unwrap(),
        expected.join("\n") + "\n"
    );
    let next = observe_current(&home, args, &Side::Native);
    assert_eq!(next.code, Some(0));
    assert_eq!(next.stdout, "{\"bet\": \"alpha\", \"removed\": true}\n");
    expected[1] = marker;
    assert_eq!(
        std::fs::read_to_string(home.data.join(MEASURES.0)).unwrap(),
        expected.join("\n") + "\n"
    );
}

// Intentional difference from Python (#3371). A reused ID cannot copy an ask.
#[test]
fn indie_end_matches_a_question_to_the_session_open_at_creation() {
    strict("2026-11-20T08:00:00+00:00");
    let home = prepare_setup(&Setup {
        id: "end-reused",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            BETS,
        ],
    });
    let run = |hour: u8, args: &[&str]| {
        let mut cmd = std::process::Command::new(common::BIN);
        common::base(&mut cmd, &home);
        let done = cmd
            .env(
                "CAREERBREW_NOW",
                format!("2026-11-20T{hour:02}:00:00+00:00"),
            )
            .args(args)
            .output()
            .unwrap();
        assert!(done.status.success(), "{args:?}: {done:?}");
        done.stdout
    };
    for project in ["alpha", "beta"] {
        run(8, &["work", "project", "add", project]);
    }
    run(9, &["work", "session", "open", "alpha", "--id", "s1"]);
    run(
        10,
        &["work", "session", "ask", "s1", "A?", "--recheck", "true"],
    );
    run(11, &["work", "session", "handoff", "s1", "A"]);
    run(11, &["work", "session", "end", "s1"]);
    run(12, &["work", "session", "open", "beta", "--id", "s1"]);
    let check = |hour, beta: u64| {
        let report: serde_json::Value =
            serde_json::from_slice(&run(hour, &["indie", "end", "--json"])).unwrap();
        let rows = report["days"].as_array().unwrap();
        assert_eq!(rows.len(), 2);
        for (name, count) in [("alpha", 1), ("beta", beta)] {
            let row = rows.iter().find(|row| row["bet"] == name).unwrap();
            assert_eq!(row["asks"], count, "{report}");
        }
        assert_eq!(
            rows.iter()
                .map(|r| r["asks"].as_u64().unwrap())
                .sum::<u64>(),
            1 + beta
        );
    };
    check(13, 0);
    run(
        14,
        &["work", "session", "ask", "s1", "B?", "--recheck", "true"],
    );
    check(15, 1);
}

#[test]
fn indie_end_matches_python() {
    strict(NOW);
    // Route key: "indie.end".
    let home = prepare_setup(&Setup {
        id: "end",
        cli: &[],
        files: &[BETS],
    });
    assert_same(
        &home,
        &["indie", "end", "--hours", "alpha=x"],
        true,
        "indie.end bad hours",
    );
    assert_same(
        &home,
        &["indie", "end", "--hours", "alpha=1.5", "--hours", "beta"],
        true,
        "indie.end no value",
    );
    for args in [
        &["indie", "end", "--hours", "alpha=nan"][..],
        &["indie", "end"],
        &["indie", "end", "--hours", "alpha=1.5"],
        &[
            "indie",
            "end",
            "--hours",
            "alpha=1",
            "--hours",
            "alpha=2.345",
            "--json",
        ],
        &["indie", "end", "--hours", "beta=25"],
        &["indie", "end", "--hours", "alpha=1", "--hours", "nobody=1"],
    ] {
        assert_same(&home, args, true, "indie.end save");
    }
    // The open-session command generates a new record ID. Seed both identities
    // so the recording checks the same session and its measured time.
    let session = prepare_setup(&Setup {
        id: "end-session",
        cli: &[&["data", "encrypt"]],
        files: &[
            BETS,
            (
                "work/projects.yaml",
                "projects:\n  alpha:\n    incarnation_id: '11111111111111111111111111111111'\n    created_at: '2026-11-20T09:00:00+00:00'\n    memory: ''\n    stale_after_days: 7\n    sources: []\n    tasks: []\n",
            ),
            (
                "work/sessions.json",
                r#"{"sessions":[{"id":"sess-1","record_id":"22222222222222222222222222222222","project":"alpha","project_incarnation":"11111111111111111111111111111111","day":"2026-11-20","started":"2026-11-20T08:30:00+00:00","ended":"","handoff":"","handoff_link":"","handoff_id":""}],"claims":[]}"#,
            ),
        ],
    });
    assert_same(&session, &["indie", "end"], true, "indie.end session");
    assert_same(
        &session,
        &["indie", "end", "--hours", "alpha=2", "--json"],
        true,
        "indie.end session hours",
    );
}

#[test]
fn peer_experiment_matches_python() {
    strict(NOW);
    // Route key: "peer.experiment".
    let home = prepare_setup(&Setup {
        id: "peer",
        cli: &[],
        files: &[TRIALS],
    });
    for (args, label) in [
        (&["peer", "experiment"][..], "peer.experiment list"),
        (
            &["peer", "experiment", "--json"][..],
            "peer.experiment json",
        ),
        (
            &["peer", "experiment", "--side", "work"][..],
            "peer.experiment work",
        ),
        (
            &["peer", "experiment", "--side", "indie", "--json"][..],
            "peer.experiment indie json",
        ),
        (
            &["peer", "experiment", "--start", "try the batch order"][..],
            "peer.experiment start no side",
        ),
        (
            &[
                "peer",
                "experiment",
                "--side",
                "work",
                "--start",
                "short",
                "--metric",
                "step_minutes",
            ][..],
            "peer.experiment short change",
        ),
        (
            &[
                "peer",
                "experiment",
                "--side",
                "indie",
                "--start",
                "try a new order",
                "--metric",
                "hours_per_outcome",
                "--lesson",
                "L-indie-2",
            ][..],
            "peer.experiment own lesson",
        ),
        (
            &[
                "peer",
                "experiment",
                "--side",
                "work",
                "--start",
                "try the batch order",
                "--metric",
                "step_minutes",
            ][..],
            "peer.experiment open trial",
        ),
        (
            &[
                "peer",
                "experiment",
                "--side",
                "indie",
                "--start",
                "try the batch order",
                "--metric",
                "bogus",
            ][..],
            "peer.experiment bad metric",
        ),
        (
            &["peer", "experiment", "--close"][..],
            "peer.experiment close no side",
        ),
        (
            &["peer", "experiment", "--side", "indie", "--close"][..],
            "peer.experiment close none open",
        ),
        (
            &["peer", "experiment", "--side", "work", "--close"][..],
            "peer.experiment close too soon",
        ),
    ] {
        assert_same(&home, args, true, label);
    }
    let empty = prepare_setup(&Setup {
        id: "peer-empty",
        cli: &[],
        files: &[],
    });
    assert_same(
        &empty,
        &["peer", "experiment"],
        true,
        "peer.experiment empty",
    );
    stops(
        &Setup {
            id: "peer-bad-row",
            cli: &[],
            files: &[(
                "peer/experiments.jsonl",
                "{\"id\": 7, \"side\": \"indie\"}\n",
            )],
        },
        &["peer", "experiment"],
        "peer.experiment bad row",
    );
}

/// Negative control: two sides list different trials, so the comparison
/// sees a planted difference.
#[test]
fn the_comparison_detects_a_planted_difference() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "control",
        cli: &[],
        files: &[TRIALS],
    });
    let a = observe(
        &home,
        &["peer", "experiment", "--side", "indie"],
        &Side::Native,
    );
    let b = observe(
        &home,
        &["peer", "experiment", "--side", "work"],
        &Side::Python,
    );
    assert_eq!(a.code, Some(0));
    assert_ne!(a, b);
    assert!(a.stdout.starts_with("  x-indie-1"));
}

/// Writes a file into the home and into the snapshot each run restores.
fn plant(home: &Home, rel: &str, text: &str) {
    let snap = home.home.parent().unwrap().with_file_name("snap");
    for root in [home.data.clone(), snap.join("data")] {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
}

/// Bets for `indie scan`: two whose folders do not exist and one whose
/// empty path is the current folder (`Path("")`).
const SCAN_BETS: (&str, &str) = (
    "indie/bets.yaml",
    "bets:\n  beta:\n    path: /nonexistent/beta\n    state: proposed\n  alpha:\n    path: /nonexistent/alpha\n    state: active\n  gamma:\n    path: ''\n    state: proposed\n",
);

/// Roots under the synthetic data folder (HOME is its sibling).
const SCAN_ROOTS: (&str, &str) = (
    "settings.yaml",
    "indie_roots: ' ~/../data/roots , ~/nothere,'\n",
);

/// Folders `found_repos` skips: a nested folder with no repo, a hidden
/// repo, a repo inside a `.noindex` group, and a linked worktree's child.
const SCAN_TREE: &[(&str, &str)] = &[
    SCAN_BETS,
    SCAN_ROOTS,
    ("roots/group/sub/notes.txt", "synthetic\n"),
    ("roots/.hidden/.git/HEAD", "ref: refs/heads/main\n"),
    (
        "roots/old.noindex/inner/.git/HEAD",
        "ref: refs/heads/main\n",
    ),
    ("roots/wt/.git", "gitdir: /nonexistent/wt\n"),
    ("roots/wt/child/.git/HEAD", "ref: refs/heads/main\n"),
];

/// Keep the synthetic checkout in the live home and the restore snapshot.
fn git_repo(home: &Home, folder: &str, origin: Option<&str>) {
    let snap = home.home.parent().unwrap().with_file_name("snap");
    for root in [home.data.clone(), snap.join("data")] {
        let path = root.join(folder);
        std::fs::create_dir_all(&path).unwrap();
        let git = |args: &[&str]| {
            let done = std::process::Command::new("git")
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .arg("-C")
                .arg(&path)
                .args(args)
                .output()
                .unwrap();
            assert!(done.status.success(), "git {args:?}");
        };
        git(&["init", "-q", "-b", "main", "--template="]);
        if let Some(origin) = origin {
            git(&["remote", "add", "origin", origin]);
        }
    }
}

#[test]
fn indie_run_picks_a_failing_pull_request_as_python_does() {
    strict(NOW);
    // Route key: "indie.run".
    const SETTINGS: &str = "timezone: Etc/UTC\nrun_pages: false\nindie_roots: /nonexistent/roots\nindie_red_first: true\n";
    let mut home = prepare_setup(&Setup {
        id: "run-red-pr",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", SETTINGS),
            (
                "work/sources.yaml",
                "sources:\n- kind: github\n  user: me\n  token: env:SYNTHETIC_RED_TOKEN\n",
            ),
        ],
    });
    let pr = |number: u32, repo: &str, state: &str| {
        format!(
            r#"{{"number":{number},"state":"OPEN","viewerDidAuthor":true,"repository":{{"nameWithOwner":"{repo}"}},"commits":{{"nodes":[{{"commit":{{"statusCheckRollup":{{"state":"{state}"}}}}}}]}}}}"#
        )
    };
    let recorded = home._dir.path().join("red-pr-fixtures");
    home.oracle_inputs.push(recorded.clone());
    std::fs::create_dir_all(recorded.join("api.github.com")).unwrap();
    std::fs::write(
        recorded.join("api.github.com/graphql.json"),
        format!(
            r#"{{"data":{{"search":{{"nodes":[{},{},{}]}}}}}}"#,
            pr(3, "me/other", "FAILURE"),
            pr(4, "me/red", "SUCCESS"),
            pr(7, "Me/Red", "ERROR")
        ),
    )
    .unwrap();
    common::with_env(
        &mut home,
        "CAREERBREW_HTTP_FIXTURES",
        recorded.to_str().unwrap(),
    );
    common::with_env(&mut home, "SYNTHETIC_RED_TOKEN", "synthetic");
    let mut bets = String::from("bets:\n");
    for (bet, origin) in [
        ("red", "git@github.com:me/red.git"),
        ("green", "https://github.com/me/green"),
        ("local", "/nonexistent/origin"),
    ] {
        let path = home.data.join("repos").join(bet);
        bets.push_str(&format!(
            "  {bet}:\n    path: {}\n    state: active\n    kind: product\n    hypothesis: Users will pay for the demo\n    metric: users\n    success: 10\n    pivot: 2\n    measure: echo 5\n",
            path.display()
        ));
        git_repo(&home, &format!("repos/{bet}"), Some(origin));
    }
    plant(&home, "indie/bets.yaml", &bets);
    let (shown, _) = compare_live(&home, &["indie", "run"], true, "indie.run red pull request");
    assert!(shown.stdout.contains("fix failing checks on PR #7"));
    let (shown, _) = compare_live(
        &home,
        &["indie", "run", "--json"],
        true,
        "indie.run red pull request json",
    );
    let plan: serde_json::Value = serde_json::from_str(&shown.stdout).unwrap();
    let bets = plan["bets"].as_array().unwrap();
    assert_eq!(bets.len(), 3);
    for bet in bets {
        match bet["bet"].as_str().unwrap() {
            "red" => assert_eq!(
                bet["next"],
                json!({"kind": "red_pr", "number": 7, "do": "fix failing checks on PR #7"})
            ),
            "green" | "local" => assert_eq!(bet["next"]["kind"], "plan"),
            name => panic!("unexpected bet {name}"),
        }
    }
    plant(
        &home,
        "settings.yaml",
        &SETTINGS.replace("indie_red_first: true", "indie_red_first: false"),
    );
    let (shown, _) = compare_live(
        &home,
        &["indie", "run", "--json"],
        true,
        "indie.run without red pull request priority",
    );
    let plan: serde_json::Value = serde_json::from_str(&shown.stdout).unwrap();
    let red = plan["bets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|bet| bet["bet"] == "red")
        .unwrap();
    assert_eq!(red["next"]["kind"], "plan");
}

#[test]
fn indie_scan_matches_python() {
    strict(NOW);
    // Route key: "indie.scan".
    let empty = prepare_setup(&Setup {
        id: "scan-empty",
        cli: &[],
        files: &[],
    });
    assert_same(&empty, &["indie", "scan"], true, "indie.scan empty");
    let bets = prepare_setup(&Setup {
        id: "scan-bets",
        cli: &[],
        files: &[SCAN_BETS],
    });
    assert_same(&bets, &["indie", "scan"], true, "indie.scan default roots");
    assert_same(
        &bets,
        &["indie", "scan", "--json"],
        true,
        "indie.scan default roots json",
    );
    let tree = prepare_setup(&Setup {
        id: "scan-tree",
        cli: &[],
        files: SCAN_TREE,
    });
    assert_same(
        &tree,
        &["indie", "scan"],
        true,
        "indie.scan skipped folders",
    );
    assert_same(
        &tree,
        &["indie", "scan", "--json"],
        true,
        "indie.scan skipped folders json",
    );
    // Real checkouts: two new repos (one in a non-ASCII group, one a second
    // clone of the same origin, which is skipped) and one moved bet.
    let repos = prepare_setup(&Setup {
        id: "scan-repo",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "indie/bets.yaml",
                "bets:\n  alpha:\n    path: /nonexistent/alpha\n    state: active\n    hypothesis: a long synthetic sentence that PyYAML folds because it is far wider than eighty columns of text\n    success: 10.0\n",
            ),
            SCAN_ROOTS,
        ],
    });
    for (folder, origin) in [
        ("roots/alpha", Some("https://example.com/me/alpha.git")),
        (
            "roots/Проект/new-thing",
            Some("https://example.com/me/new.git"),
        ),
        ("roots/twin", Some("https://example.com/me/alpha.git")),
        ("roots/local_only", None),
    ] {
        git_repo(&repos, folder, origin);
    }
    let saved = |side: &Side| {
        seen_then!(&repos, &["indie", "scan"], side, |seen: &mut Observed| {
            assert_eq!(seen.code, Some(0));
            common::portable(
                std::fs::read_to_string(repos.data.join("indie/bets.yaml")).unwrap(),
                &repos.aliases,
            )
        })
    };
    let python = saved(&Side::Python);
    let native = saved(&Side::Native);
    assert_eq!(native, python, "indie.scan saves the found repos");
    assert!(native.0.stdout.contains("new: "));
    assert_same(
        &repos,
        &["indie", "scan", "--json"],
        true,
        "indie.scan repos json",
    );
    assert_same(&repos, &["indie", "run"], true, "indie.run with new repos");
    stops(
        &Setup {
            id: "scan-odd-roots",
            cli: &[],
            files: &[("settings.yaml", "indie_roots: 5\n")],
        },
        &["indie", "scan"],
        "indie.scan roots not text",
    );
    serves(
        &Setup {
            id: "scan-corporate",
            cli: &[],
            files: &[CORPORATE],
        },
        &["indie", "scan"],
        "indie.scan corporate",
    );
    refuses(
        &Setup {
            id: "scan-terms",
            cli: &[],
            files: &[SCAN_BETS, ODD_PROFILE],
        },
        &["indie", "scan"],
        "indie.scan redaction",
    );
}

#[test]
fn indie_scan_skips_a_file_with_a_control_character() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "scan-icon-file",
        cli: &[],
        files: &[(".plaintext", "")],
    });
    git_repo(&home, "apps/alpha", None);
    plant(&home, "apps/Icon\r", "");
    plant(
        &home,
        "settings.yaml",
        &format!(
            "timezone: Etc/UTC\nindie_roots: {}\n",
            home.data.join("apps").display()
        ),
    );
    let done = observe(&home, &["indie", "scan"], &Side::Native);
    assert_eq!(done.code, Some(0), "{done:?}");
    assert!(done.stdout.contains("alpha"), "{done:?}");
}

#[test]
fn indie_run_behind_a_proxy_still_prints_the_plan() {
    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "run-red-pr-proxy",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "settings.yaml",
                "timezone: Etc/UTC\nrun_pages: false\nindie_roots: /nonexistent/roots\nindie_red_first: true\n",
            ),
            (
                "work/sources.yaml",
                "sources:\n- kind: github\n  user: me\n  token: env:SYNTHETIC_RED_TOKEN\n",
            ),
        ],
    });
    git_repo(&home, "repos/red", Some("https://github.com/me/red"));
    let bet = format!(
        "bets:\n  red:\n    path: {}\n    state: active\n",
        home.data.join("repos/red").display()
    );
    plant(&home, "indie/bets.yaml", &bet);
    common::with_env(&mut home, "SYNTHETIC_RED_TOKEN", "synthetic");
    // Nothing listens on port 1, so no request leaves the machine.
    common::with_env(&mut home, "HTTPS_PROXY", "http://127.0.0.1:1");
    let done = observe(&home, &["indie", "run"], &Side::Native);
    assert_eq!(done.code, Some(0), "{done:?}");
    assert!(done.stdout.contains("red"), "{done:?}");
    common::with_env(&mut home, "HTTPS_PROXY", "ftp://127.0.0.1:1");
    let noted = common::native_terminal(&home, &["indie", "run"]);
    assert_eq!(noted.code, Some(0), "{noted:?}");
    assert!(
        noted
            .stdout
            .contains("failing pull requests were not checked"),
        "{noted:?}"
    );
}

#[test]
fn indie_run_reads_declared_issue_queues_as_python_does() {
    strict(NOW);
    // Route key: "indie.run".
    let mut home = prepare_setup(&Setup {
        id: "run-issues",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "settings.yaml",
                "timezone: Etc/UTC\nrun_pages: false\nindie_roots: /nonexistent/roots\n",
            ),
        ],
    });
    let issue = |number: u32, labels: &str, body: &str| {
        format!(r#"{{"number":{number},"labels":[{labels}],"body":{body}}}"#)
    };
    let page = [
        issue(3, r#"{"name":"priority/P2"}"#, r#""- **ID**: later""#),
        issue(
            5,
            r#"{"name":"priority/P3"}"#,
            r#""- **ID**: mine\r\n- **Bet**: queue\r\n""#,
        ),
        issue(1, r#"{"name":"blocked"}"#, "null"),
        issue(2, "", r#""- **Blocked by**: x""#),
        issue(4, "", "null"),
    ]
    .join(",");
    common::fake_tools(
        &mut home,
        &[(
            "gh",
            &format!(
                "case \"$*\" in\n*repos/me/broken/*) exit 1;;\n*repos/me/empty/*) echo '[[]]';;\n*) cat <<'JSON'\n[[{page}]]\nJSON\n;;\nesac"
            ),
        )],
    );
    let mut bets = String::from("bets:\n");
    for (bet, origin, file, config) in [
        (
            "queue",
            Some("git@github.com:me/queue.git"),
            "Agentfile.yaml",
            "task_backend: github-issues\n",
        ),
        (
            "other",
            Some("https://github.com/me/other"),
            ".tasksmd.json",
            "{\"backend\": \"github-issues\"}",
        ),
        (
            "empty",
            None,
            ".agents/tasks.config.yaml",
            "task_backend: github-issues\nrepo: me/empty\n",
        ),
        (
            "broken",
            None,
            "Agentfile.yaml",
            "task_backend: github-issues\nrepo: me/broken\n",
        ),
        (
            "noslug",
            None,
            "Agentfile.yaml",
            "task_backend: github-issues\n",
        ),
        ("plainfile", None, "Agentfile.yaml", "task_backend: jira\n"),
        ("notyaml", None, "Agentfile.yaml", "a: [\n"),
    ] {
        let folder = home.data.join("repos").join(bet);
        bets.push_str(&format!(
            "  {bet}:\n    path: {}\n    state: active\n",
            folder.display()
        ));
        if let Some(origin) = origin {
            bets.push_str(&format!("    origin: {origin}\n"));
        }
        plant(&home, &format!("repos/{bet}/{file}"), config);
        plant(
            &home,
            &format!("repos/{bet}/TASKS.md"),
            "## P1\n\n- [ ] one\n  - **ID**: from-file\n",
        );
    }
    for (bet, extra) in [
        (
            "unmeasured",
            "    state: active\n    kind: product\n    hypothesis: h\n    metric: m\n    success: 2\n    pivot: 1\n    first_reading: '2999-01-01'\n",
        ),
        ("asleep", "    state: killed\n"),
        ("fresh", "    state: proposed\n    measure: echo 1\n"),
    ] {
        let folder = home.data.join("repos").join(bet);
        bets.push_str(&format!(
            "  {bet}:\n    path: {}\n{extra}",
            folder.display()
        ));
        plant(&home, &format!("repos/{bet}/note.txt"), "x");
    }
    bets.push_str("  gone:\n    path: /nonexistent/gone\n    state: active\n");
    // Python does not expand `~` here, so the folder is gone.
    bets.push_str("  away:\n    path: ~/away-repo\n    state: proposed\n");
    plant(&home, "indie/bets.yaml", &bets);
    plant(&home, "indie/goal.yaml", "monthly: 100\nby: '2999-12-31'\n");
    assert_same(&home, &["indie", "run"], true, "indie.run issue queues");
    assert_same(
        &home,
        &["indie", "run", "--json"],
        true,
        "indie.run json plan",
    );
    plant(
        &home,
        "settings.yaml",
        "timezone: Etc/UTC\nrun_pages: false\nindie_roots: /nonexistent/roots\nindie_red_first: false\nindie_session_model: gone\nindie_session_effort: Low\n",
    );
    assert_same(
        &home,
        &["indie", "run", "--json"],
        true,
        "indie.run json plan with stale session settings",
    );
}

// ---------- changes ----------

const PLAIN: (&str, &str) = (".plaintext", "");

/// A synthetic user ladder: a date, a float, non-ASCII text and an
/// `origin` key that the hash leaves out.
const LADDER: (&str, &str) = (
    "ladders/synthetic.yaml",
    "id: synthetic-ladder\nname: Synthetic ladder é\norigin: elsewhere\nsince: 2026-01-02\nlevels: [one, two]\ncompetencies:\n  - id: craft\n    name: Craft ✓\n    weight: 0.5\n    signals: {tags: [quality], keywords: [widget*]}\n    expect: {one: 1, two: 3}\n    descriptions: {two: Builds synthetic widgets}\n",
);

/// A stale snapshot: every ladder and company counts as added.
const STALE: (&str, &str) = (
    "changes/snapshot.json",
    "{\"companies\": {}, \"ladders\": {}, \"pages\": {}, \"plugins\": {}}",
);

/// A snapshot that holds no section yet (`null`): a first run.
const NULL_SNAPSHOT: (&str, &str) = ("changes/snapshot.json", "null");

const BASELINE: &[&[&str]] = &[&["changes"]];

#[test]
fn changes_matches_python() {
    strict(NOW);
    // Route key: "changes".
    for (id, cli, files, label) in [
        (
            "changes-first",
            &[] as &[&[&str]],
            &[PLAIN] as &[(&str, &str)],
            "changes first run",
        ),
        ("changes-again", BASELINE, &[PLAIN], "changes unchanged"),
        (
            "changes-empty-plugin-lock",
            &[],
            &[PLAIN, ("plugins.lock.json", r#"{"plugins":{}}"#)],
            "changes with an empty plugin lock",
        ),
        (
            "changes-sealed-again",
            BASELINE,
            &[],
            "changes unchanged sealed",
        ),
        (
            "changes-ladder-first",
            &[],
            &[PLAIN, LADDER],
            "changes user ladder first run",
        ),
        (
            "changes-ladder-again",
            BASELINE,
            &[PLAIN, LADDER],
            "changes user ladder unchanged",
        ),
        (
            "changes-null",
            &[],
            &[PLAIN, NULL_SNAPSHOT],
            "changes null snapshot",
        ),
    ] {
        let home = prepare_setup(&Setup { id, cli, files });
        assert_same(&home, &["changes"], true, label);
    }
}

/// `changes --fetch`: the source pages of a pipeline company are fetched,
/// hashed and compared as Python does it (recorded pages, no network).
#[test]
fn changes_fetches_pipeline_pages_like_python() {
    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "changes-pages",
        cli: BASELINE,
        files: &[
            PLAIN,
            (
                "jobs/strategy.json",
                r#"{"tiers": {"a": [{"company": "Stripe"}]}}"#,
            ),
        ],
    });
    let fixtures = home._dir.path().join("page-http");
    let page = |name: &str, body: &str| {
        let path = fixtures.join("stripe.com").join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, body).unwrap();
    };
    page("jobs.html", "<h1>Synthetic jobs</h1>");
    page("jobs_culture.html", "<p>Synthetic culture</p>");
    common::with_env(
        &mut home,
        "CAREERBREW_HTTP_FIXTURES",
        fixtures.to_str().unwrap(),
    );
    // The third source has no recorded page: both sides skip it. New pages
    // only join the snapshot.
    assert_same(&home, &["changes", "--fetch"], true, "changes first pages");
    // A stored hash that differs, and a page that is no longer read.
    let snap = home._dir.path().join("snap").join("data");
    for root in [home.data.clone(), snap] {
        let path = root.join("changes/snapshot.json");
        let text = std::fs::read_to_string(&path).unwrap();
        let mut value: serde_json::Value = serde_json::from_str(&text).unwrap();
        value["pages"] = serde_json::json!({
            "stripe-stripe-jobs": "0000000000000000",
            "gone-source": "1111111111111111",
        });
        std::fs::write(&path, value.to_string()).unwrap();
    }
    let seen = observe(&home, &["changes", "--fetch"], &Side::Native);
    assert!(
        seen.stdout.contains("changed: page stripe-stripe-jobs"),
        "{}",
        seen.stdout
    );
    assert_same(&home, &["changes", "--fetch"], true, "changes changed page");
    // A cited page that stops to answer.
    std::fs::remove_file(fixtures.join("stripe.com").join("jobs_culture.html")).unwrap();
    assert_same(&home, &["changes", "--fetch"], true, "changes page gone");
}

/// A home with a baseline, a Stripe pipeline and recorded pages.
fn pages_home(
    id: &'static str,
    cli: &'static [&'static [&'static str]],
    plain: bool,
) -> common::Home {
    let strategy = (
        "jobs/strategy.json",
        r#"{"tiers": {"a": [{"company": "Stripe"}], "b": [], "c": {}, "d": ""}}"#,
    );
    let files: &[(&str, &str)] = if plain {
        Box::leak(Box::new([PLAIN, strategy]))
    } else {
        Box::leak(Box::new([strategy]))
    };
    let mut home = prepare_setup(&Setup { id, cli, files });
    let fixtures = home._dir.path().join("page-http").join("stripe.com");
    std::fs::create_dir_all(&fixtures).unwrap();
    std::fs::write(fixtures.join("jobs.html"), "<h1>Synthetic jobs</h1>").unwrap();
    std::fs::write(
        fixtures.join("jobs_culture.html"),
        "<p>Synthetic culture</p>",
    )
    .unwrap();
    let root = home._dir.path().join("page-http");
    common::with_env(
        &mut home,
        "CAREERBREW_HTTP_FIXTURES",
        root.to_str().unwrap(),
    );
    home
}

/// Intentional difference from Python (#3288). Only visible page content
/// can establish or replace a research baseline.
#[test]
fn changes_skips_unreadable_first_pages_and_keeps_saved_research() {
    strict(NOW);
    let home = pages_home("changes-page-metadata", &[], true);
    let page = home._dir.path().join("page-http/stripe.com/jobs.html");
    let fetch = || {
        common::native_command(&home, &["changes", "--fetch"])
            .output()
            .unwrap()
    };
    let hidden = r#"<script type="application/ld+json">{"name":"Synthetic"}</script>"#;
    std::fs::write(&page, hidden).unwrap();
    let first = fetch();
    let second = fetch();
    for attempt in [&first, &second] {
        let warning = String::from_utf8_lossy(&attempt.stderr);
        assert!(
            warning.contains("stripe-stripe-jobs") && warning.contains("no readable text"),
            "{warning}"
        );
    }
    std::fs::write(&page, "Synthetic jobs").unwrap();
    let good = fetch();
    assert!(good.status.success(), "{good:?}");
    let snapshot = home.data.join("changes/snapshot.json");
    let hash = || {
        serde_json::from_slice::<serde_json::Value>(&std::fs::read(&snapshot).unwrap()).unwrap()
            ["pages"]["stripe-stripe-jobs"]
            .clone()
    };
    let saved = hash();
    assert!(saved.is_string());
    let results = [hidden, "<html><head><title>Jobs</title></head></html>"].map(|body| {
        std::fs::write(&page, body).unwrap();
        (fetch().status.code(), hash() == saved)
    });
    assert_eq!(
        (first.status.code(), second.status.code(), results),
        (Some(0), Some(0), [(Some(2), true); 2])
    );
}

#[test]
fn changes_migrates_legacy_hashes_and_keeps_unreadable_pages() {
    strict(NOW);
    let home = pages_home("changes-hidden-scripts", &[], true);
    let fetch = || {
        common::native_command(&home, &["changes", "--fetch"])
            .output()
            .unwrap()
    };
    let path = home.data.join("changes/snapshot.json");
    let snapshot =
        || serde_json::from_slice::<serde_json::Value>(&std::fs::read(&path).unwrap()).unwrap();
    let first = fetch();
    assert!(first.status.success(), "{first:?}");
    let mut old = snapshot();
    let id = "stripe-stripe-jobs";
    let before = old["pages"][id].clone();
    assert!(before.is_string());
    old["pages"][id] = json!(&careerbrew_day::sha256_hex("Synthetic jobs boot()")[..16]);
    std::fs::write(&path, old.to_string()).unwrap();
    let pages = home._dir.path().join("page-http/stripe.com");
    std::fs::write(
        pages.join("jobs.html"),
        "<h1>Synthetic jobs</h1><script>boot()</script>",
    )
    .unwrap();
    let migrated = fetch();
    assert!(
        migrated.status.success()
            && String::from_utf8_lossy(&migrated.stdout).starts_with("no changes"),
        "{migrated:?}"
    );
    assert_eq!(snapshot()["pages"][id], before);
    std::fs::write(pages.join("jobs.html"), "<script>boot()</script>").unwrap();
    std::fs::write(pages.join("jobs_culture.html"), "New culture").unwrap();
    let out = fetch();
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stderr).contains(id), "{out:?}");
    let changes = String::from_utf8_lossy(&out.stdout);
    assert!(
        !changes.contains("removed: page")
            && changes.contains("changed: page stripe-stripe-jobs-culture"),
        "{out:?}"
    );
    assert_eq!(snapshot()["pages"][id], before);
}

#[test]
fn an_offline_changes_check_preserves_fetched_page_hashes() {
    strict(NOW);
    let home = pages_home("changes-offline-pages", BASELINE, true);
    let fetched = observe(&home, &["changes", "--fetch"], &Side::Native);
    assert_eq!(fetched.code, Some(0), "{fetched:?}");
    let path = home.data.join("changes/snapshot.json");
    let before = std::fs::read_to_string(&path).unwrap();
    let snapshot: serde_json::Value = serde_json::from_str(&before).unwrap();
    assert_eq!(snapshot["pages"].as_object().unwrap().len(), 2);
    let offline = observe_current(&home, &["changes"], &Side::Native);
    assert_eq!(offline.code, Some(0), "{offline:?}");
    assert!(offline.stdout.starts_with("no changes"), "{offline:?}");
    assert_eq!(std::fs::read_to_string(path).unwrap(), before);
    assert!(!home.data.join("prep/stale.json").exists());
}

/// The demo plugin, a Stripe pipeline and recorded pages (#1835).
/// A source page to fetch goes through the proxy that `urllib` picks. The
/// stand-in proxy refuses the tunnel, so both sides leave each page out.
#[test]
fn changes_fetch_sends_its_pages_through_the_proxy_like_python() {
    use std::io::{BufRead, BufReader, Write};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    strict(NOW);
    // `urllib` sends CONNECT to the proxy's host whatever its scheme says, so
    // a SOCKS scheme asks the same stand-in (#2274).
    for (id, scheme) in [
        ("changes-pages-proxy", "http"),
        ("changes-pages-proxy-socks", "socks5"),
    ] {
        let mut home = prepare_setup(&Setup {
            id,
            cli: BASELINE,
            files: &[
                PLAIN,
                (
                    "jobs/strategy.json",
                    r#"{"tiers": {"a": [{"company": "Stripe"}]}}"#,
                ),
            ],
        });
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = listener.local_addr().unwrap();
        home.aliases.push((address.to_string(), "<proxy>"));
        let proxy = format!("{scheme}://{address}");
        common::with_env(&mut home, "https_proxy", &proxy);
        let tunnels = Arc::new(AtomicUsize::new(0));
        let seen = Arc::clone(&tunnels);
        // The thread ends with the test process.
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let mut reader = BufReader::new(&stream);
                let mut line = String::new();
                if reader.read_line(&mut line).is_err() {
                    continue;
                }
                if line.starts_with("CONNECT stripe.com:443 ") {
                    seen.fetch_add(1, Ordering::SeqCst);
                }
                while !line.trim().is_empty() {
                    line.clear();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 {
                        break;
                    }
                }
                let _ = stream.write_all(
                    b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                );
            }
        });
        let native = observe(&home, &["changes", "--fetch"], &Side::Native);
        assert_eq!(native.code, Some(0), "{native:?}");
        assert!(
            tunnels.load(Ordering::SeqCst) > 0,
            "no tunnel was asked for"
        );
        assert_same(
            &home,
            &["changes", "--fetch"],
            true,
            "changes proxied pages",
        );
    }
}

fn plugin_pages_home(id: &'static str, report: bool) -> common::Home {
    let mut files = DEMO_PLUGIN.to_vec();
    files.push((
        "jobs/strategy.json",
        r#"{"tiers": {"a": [{"company": "Stripe"}]}}"#,
    ));
    if report {
        files.push((
            "career-ops/reports/1-stripe.md",
            "# Evaluation: Stripe \u{2014} Engineer\n\n**Score:** 3.6/5\n",
        ));
    }
    let mut home = prepare_setup(&Setup {
        id,
        cli: &[],
        files: Box::leak(files.into_boxed_slice()),
    });
    let fixtures = home._dir.path().join("page-http").join("stripe.com");
    std::fs::create_dir_all(&fixtures).unwrap();
    std::fs::write(fixtures.join("jobs.html"), "<h1>Synthetic jobs</h1>").unwrap();
    let root = home._dir.path().join("page-http");
    common::with_env(
        &mut home,
        "CAREERBREW_HTTP_FIXTURES",
        root.to_str().unwrap(),
    );
    home
}

/// Changes one stored page hash in the home.
fn move_page(home: &common::Home) {
    let path = home.data.join("changes/snapshot.json");
    let text = std::fs::read_to_string(&path).unwrap();
    let mut value: serde_json::Value = serde_json::from_str(&text).unwrap();
    value["pages"] = serde_json::json!({"stripe-stripe-jobs": "0000000000000000"});
    std::fs::write(&path, value.to_string()).unwrap();
}

/// With a plugin, the pages are fetched and compared as without one.
#[test]
fn changes_fetches_pages_in_a_plugin_home_like_python() {
    strict(NOW);
    let home = plugin_pages_home("changes-plugin-pages", false);
    assert_same(&home, &["changes", "--fetch"], true, "plugin first pages");
    let first = observe(&home, &["changes", "--fetch"], &Side::Native);
    assert_eq!(first.code, Some(0), "{first:?}");
    let records = home.data.join("research/pages");
    assert!(records.is_dir(), "no page was saved");
}

/// A plugin that limits the hosts stops the fetch of another host.
#[test]
fn changes_keeps_the_plugin_host_limit_like_python() {
    strict(NOW);
    let home = plugin_pages_home("changes-plugin-hosts", false);
    plant(
        &home,
        "plugins/demo/careerbrew-plugin.yaml",
        "name: demo\nversion: '1'\nprovides:\n  knowledge: ['company-*.yaml']\npolicy:\n  allowed_hosts: [example.com]\n",
    );
    assert_same(&home, &["changes", "--fetch"], true, "a limited host");
    assert!(!home.data.join("research/pages").exists());
}

/// A page change in a plugin home rebuilds the job strategy as Python does
/// (#2274): neither reads a company file of the plugin.
#[test]
fn changes_rebuilds_the_strategy_in_a_plugin_home_like_python() {
    strict(NOW);
    let home = plugin_pages_home("changes-plugin-report", true);
    let first = observe(&home, &["changes", "--fetch"], &Side::Native);
    assert_eq!(first.code, Some(0), "{first:?}");
    move_page(&home);
    let saved = home._dir.path().join("snap/data/changes");
    std::fs::create_dir_all(&saved).unwrap();
    std::fs::copy(
        home.data.join("changes/snapshot.json"),
        saved.join("snapshot.json"),
    )
    .unwrap();
    let args = ["changes", "--fetch"];
    let label = "plugin strategy";
    if oracle::recording() {
        assert_same(&home, &args, true, label);
        return;
    }
    // Intentional difference #3344. The rebuilt strategy has no ended
    // interviews in any tier. Python stored zero for all three missing rates.
    let case = oracle::replay_case(&home, &args, label);
    let mut got = common::observe(&home, &args, &Side::Native);
    let path = "jobs/strategy.json";
    let text = std::fs::read_to_string(home.data.join(path)).unwrap();
    let empty = r#""pass_rates": {
    "dream": {
      "loops": 0,
      "pass_rate": null
    },
    "practice": {
      "loops": 0,
      "pass_rate": null
    },
    "target": {
      "loops": 0,
      "pass_rate": null
    }
  }"#;
    assert_eq!(text.matches(empty).count(), 1, "{path}");
    let text = common::portable(text, &home.aliases);
    let observed = common::file_line(path, text.as_bytes());
    let entry = got
        .files
        .iter_mut()
        .find(|line| **line == observed)
        .unwrap();
    let recorded = text.replacen(empty, &empty.replace("null", "0.0"), 1);
    *entry = common::file_line(path, recorded.as_bytes());
    oracle::compare(&case, &got, true, label);
}

/// A `/` in a ladder name is a folder of the document: `paths.sub` makes it
/// (src/careerbrew/paths.py:35), and so does the binary (#2274).
#[test]
fn changes_ladder_replan_writes_a_name_with_a_slash_like_python() {
    strict(NOW);
    let mut home = ladder_home(&[
        PLAIN,
        (
            "ladders/named.yaml",
            "id: a/b\nname: Synthetic ladder\nlevels: [one]\ncompetencies:\n  - id: craft\n    name: Craft\n    weight: 1\n    signals: {tags: [quality]}\n    expect: {one: 1}\n",
        ),
        ("settings.yaml", "ladder: a/b\ntarget_level: one\n"),
    ]);
    common::with_env(&mut home, "CAREERBREW_LLM", "off");
    assert_same(&home, &["changes"], true, "a slash in a ladder name");
}

/// Python prints a text field with `str()`, so a list or a decimal number
/// shows as Python writes it (src/careerbrew/work/promo.py:185, :198).
#[test]
fn changes_ladder_replan_prints_a_list_or_a_decimal_field_like_python() {
    strict(NOW);
    let mut home = ladder_home(&[
        PLAIN,
        (
            "ladders/listed.yaml",
            "id: listed\nname: Synthetic ladder\nlevels: [one]\ncompetencies:\n  - id: craft\n    name: Craft\n    weight: 1\n    signals: {tags: [quality]}\n    expect: {one: 1}\n    how_to_close:\n      - Lead one synthetic project\n      - Write: it's \"done\"\n      - [2.5, 3, true, null]\n      - 1.0e+16\n      - {Reviews: \"the user's need\"}\n      - {2027: x}\n      - {b: 1, a: 2}\n    descriptions: {one: 2.0}\n    examples: {one: {looks_like: [1.5, [a, b]], scope: team}, two: {looks_like: [{3: a, 4: b}]}}\n",
        ),
        ("settings.yaml", "ladder: listed\ntarget_level: one\n"),
    ]);
    common::with_env(&mut home, "CAREERBREW_LLM", "off");
    assert_same(&home, &["changes"], true, "a list and a decimal field");
}

/// Python multiplies by the weight (src/careerbrew/work/promo.py:120), so a
/// text one stops it; one sentence names the ladder file first.
#[test]
fn changes_ladder_replan_names_a_field_python_stops_on() {
    strict(NOW);
    let mut home = ladder_home(&[
        PLAIN,
        (
            "ladders/heavy.yaml",
            "id: heavy\nname: Synthetic ladder\nlevels: [one]\ncompetencies:\n  - id: craft\n    name: Craft\n    weight: heavy\n    signals: {tags: [quality]}\n    expect: {one: 1}\n",
        ),
        ("settings.yaml", "ladder: heavy\ntarget_level: one\n"),
    ]);
    common::with_env(&mut home, "CAREERBREW_LLM", "off");
    assert_stopped_unwritten(&home, &["changes"], "a weight in text");
    let said = said(&home, &["changes"]);
    assert!(said.contains("ladders/heavy.yaml"), "{said}");
    assert_python_fails(&home, &["changes"]);
}

const FORMS_EVIDENCE: (&str, &str) = (
    "work/evidence.jsonl",
    "{\"title\":\"Shipped synthetic feature\",\"at\":\"2026-11-19T10:30:00+00:00\",\"tags\":[\"delivery\",\"quality\"]}\n",
);

/// A native stop stands only where Python fails too.
fn assert_python_fails(home: &Home, args: &[&str]) {
    let python = observe(home, args, &Side::Python);
    assert_ne!(python.code, Some(0), "Python serves it: {python:?}");
}

/// The standard error of a native run, which `Observed` leaves out.
fn said(home: &Home, args: &[&str]) -> String {
    let path = home._dir.path().join("said");
    let file = std::fs::File::create(&path).unwrap();
    common::restore(home);
    common::observe_configured(home, args, &Side::Native, |command| {
        command.stderr(file);
    });
    std::fs::read_to_string(path).unwrap()
}

/// Ladder fields in other forms that Python accepts are read the same way.
#[test]
fn changes_ladder_replan_reads_other_field_forms_like_python() {
    strict(NOW);
    let mut home = ladder_home(&[
        PLAIN,
        (
            "ladders/forms.yaml",
            "id: forms\nname: Synthetic ladder\nlevels: [one]\ncompetencies:\n  - id: métier\n    name: Craft\n    weight: true\n    signals: {tags: quality, keywords: ab}\n    expect: {one: ' 2 '}\n    effort: '1.5'\n    how_to_close:\n    descriptions: {one: 7}\n    examples: {one: {looks_like: [1, true], doesnt_look_like: ''}}\n",
        ),
        ("settings.yaml", "ladder: forms\ntarget_level: one\n"),
        FORMS_EVIDENCE,
    ]);
    common::with_env(&mut home, "CAREERBREW_LLM", "off");
    assert_same(&home, &["changes"], true, "other ladder forms");
}

/// A number is an id too: Python sorts numbers as numbers, 2 before 10.
#[test]
fn changes_ladder_replan_sorts_number_ids_as_python_does() {
    strict(NOW);
    let home = one_competency(
        "id: one\nname: Synthetic ladder\nlevels: [one]\ncompetencies:\n  - {id: 10, name: Craft, weight: 1, signals: {}, expect: {one: 1}}\n  - {id: 2, name: Mentoring, weight: 1, signals: {}, expect: {one: 1}}\n  - {id: delivery, name: Delivery, weight: 3, signals: {}, expect: {one: 1}}\n",
    );
    assert_same(&home, &["changes"], true, "number ids");
}

const ONE_HEAD: &str = "id: one\nname: Synthetic ladder\nlevels: [one]\ncompetencies:\n";

const ONE_ROW: &str = "  - {id: craft, name: Craft, weight: 1, signals: {}, expect: {one: 1}}\n";

/// Python keys the gap of `id: 10` by the number, so the text tag `'10'` of a
/// task earns no bonus, and the saved plan must say so.
#[test]
fn changes_replan_gives_a_text_tag_no_bonus_for_a_number_id() {
    strict(NOW);
    let mut home = ladder_home(&[
        PLAIN,
        (
            "ladders/generic-swe.yaml",
            "id: generic-swe\nname: Synthetic ladder\nlevels: [senior]\ncompetencies:\n  - {id: 10, name: Craft, weight: 3, signals: {}, expect: {senior: 1}}\n  - {id: delivery, name: Delivery, weight: 1, signals: {}, expect: {senior: 1}}\n",
        ),
        (
            "work/tasks.yaml",
            "tasks:\n  - {id: t1, title: Synthetic first task, status: open, competencies: ['10']}\n  - {id: t2, title: Synthetic second task, status: open, competencies: [delivery]}\n",
        ),
    ]);
    common::with_env(&mut home, "CAREERBREW_LLM", "off");
    common::with_env(&mut home, "TZ", "UTC");
    assert_same(&home, &["changes"], true, "text tag beside a number id");
    assert_same(&home, &["day", "plan"], true, "text tag beside a number id");
    // `work plan` hands a ladder with a number id to Python (#2274).
    let served = assert_same(&home, &["work", "plan"], false, "number id work plan");
    assert!(!served, "work plan served a ladder with a number id");
}

/// `validate_ladder` refuses each of these, and `cli.main` prints its line.
#[test]
fn changes_names_a_ladder_field_as_python_does() {
    strict(NOW);
    let fields = [
        "id: craft",
        "name: Craft",
        "weight: 1",
        "signals: {}",
        "expect: {one: 1}",
    ];
    let row = |fields: &[&str]| format!("{ONE_HEAD}  - {{{}}}\n", fields.join(", "));
    let mut cases = Vec::new();
    for lacking in 0..fields.len() {
        let mut kept = fields.to_vec();
        kept.remove(lacking);
        cases.push(row(&kept));
    }
    cases.push(row(&["id: 7", "name: Craft"]));
    let mut level = fields;
    level[4] = "expect: {two: 1}";
    cases.push(row(&level));
    let mut described = fields.to_vec();
    described.push("descriptions: words");
    cases.push(row(&described));
    cases.push("id: one\ncompetencies: [1]\n".to_owned());
    for ladder in cases {
        let home = one_competency(Box::leak(format!("{ONE_HEAD}{ONE_ROW}").into_boxed_str()));
        // After the setup, which Python cannot run on a ladder it refuses.
        std::fs::write(home._dir.path().join("snap/data/ladders/one.yaml"), &ladder).unwrap();
        assert_same(&home, &["changes"], true, &ladder);
    }
}

/// Python stops on each of these after it read the ladder.
#[test]
fn changes_ladder_replan_stops_on_a_field_python_stops_on() {
    strict(NOW);
    let text_weight = ONE_ROW.replace("weight: 1", "weight: '2'");
    let number_id = ONE_ROW.replace("id: craft", "id: 7");
    for (word, rows) in [
        ("weight", text_weight),
        ("number id", format!("{ONE_ROW}{number_id}")),
    ] {
        let ladder = format!("{ONE_HEAD}{rows}");
        let home = one_competency(Box::leak(ladder.clone().into_boxed_str()));
        assert_stopped_unwritten(&home, &["changes"], &ladder);
        let said = said(&home, &["changes"]);
        assert!(said.contains(word), "{ladder}: {said}");
        assert_python_fails(&home, &["changes"]);
    }
}

/// Python writes a replan through a linked output, and so does the binary.
#[cfg(unix)]
#[test]
fn changes_replan_writes_through_linked_outputs_like_python() {
    strict(NOW);
    let mut home = ladder_home(&[PLAIN, LADDER]);
    common::with_env(&mut home, "CAREERBREW_LLM", "off");
    let snap = home._dir.path().join("snap");
    let data = snap.join("data");
    std::fs::create_dir_all(snap.join("kept-out")).unwrap();
    std::fs::write(snap.join("kept-metrics"), "").unwrap();
    std::os::unix::fs::symlink("../kept-out", data.join("out")).unwrap();
    std::os::unix::fs::symlink("../kept-metrics", data.join("metrics.jsonl")).unwrap();
    assert_same(&home, &["changes"], true, "linked outputs");
}

/// A saved mark of another company, which the run must keep.
const SEEDED_MARK: &str =
    r#"{"otherco": {"at": "2026-01-01", "company": "OtherCo", "reason": "company changed"}}"#;

/// A replanning home whose snapshot also holds a page that a shipped company
/// cites and no check finds: the run marks that company's prep stale.
fn cited_page_home(sealed: bool) -> common::Home {
    let mut home = if sealed {
        sealed_replan_home(SEALED_REPLAN, &SEALED_FIXTURES)
    } else {
        ladder_home(&[PLAIN, LADDER])
    };
    common::with_env(&mut home, "CAREERBREW_LLM", "off");
    edit_snapshot(&home, |snapshot| {
        snapshot["pages"] = serde_json::json!({"stripe-stripe-jobs": "1111111111111111"});
    });
    home
}

/// Move a folder and link to it from its original path.
#[cfg(unix)]
fn link_folder(home: &common::Home, name: &str, target: &str) {
    let data = home._dir.path().join("snap/data");
    let kept = data.join(target);
    if data.join(name).exists() {
        std::fs::rename(data.join(name), &kept).unwrap();
    } else {
        std::fs::create_dir_all(&kept).unwrap();
    }
    std::os::unix::fs::symlink(target, data.join(name)).unwrap();
}

/// A file after a run: whether it is a link, whether it is sealed, its text.
fn state(home: &common::Home, rel: &str) -> (bool, bool, String) {
    let path = home.data.parent().unwrap().join(rel);
    let link = path.symlink_metadata().unwrap().is_symlink();
    let raw = std::fs::read(&path).unwrap();
    let key = std::fs::read_to_string(&home.key).ok();
    let sealed = raw.starts_with(careerbrew_vault::MAGIC) || raw.starts_with(b"gAAAAA");
    let plain = careerbrew_vault::open(key.as_deref().map(str::trim), &raw).unwrap();
    (link, sealed, String::from_utf8(plain).unwrap())
}

/// Run an explicit fetch and read back the files it changed through links.
fn fetch_states(home: &Home, rels: &[&str]) -> Vec<(bool, bool, String)> {
    let seen = observe(home, &["changes", "--fetch"], &Side::Native);
    assert_eq!(seen.code, Some(0), "{seen:?}");
    rels.iter().map(|rel| state(home, rel)).collect()
}

/// A linked changes or prep folder keeps the vault policy of its target.
#[cfg(unix)]
#[test]
fn changes_replan_writes_through_linked_folders_like_python() {
    strict(NOW);
    for (sealed, inside) in [(false, false), (true, false), (true, true)] {
        let home = cited_page_home(sealed);
        let base = if inside { "data/" } else { "" };
        let parent = if inside { "" } else { "../" };
        link_folder(&home, "changes", &format!("{parent}kept-changes"));
        link_folder(&home, "prep", &format!("{parent}kept-prep"));
        let got = fetch_states(
            &home,
            &[
                &format!("{base}kept-prep/stale.json"),
                &format!("{base}kept-changes/snapshot.json"),
                &format!("{base}kept-changes/events.jsonl"),
            ],
        );
        for (_, encrypted, _) in &got {
            assert_eq!(
                *encrypted,
                sealed && inside,
                "sealed home: {sealed}, inside: {inside}"
            );
        }
        assert!(got[0].2.contains("\"stripe\""), "{got:?}");
        assert!(!got[1].2.contains("1111111111111111"), "{got:?}");
        assert!(got[2].2.contains("stripe-stripe-jobs"), "{got:?}");
        for name in ["changes", "prep"] {
            let link = home.data.join(name).symlink_metadata().unwrap();
            assert!(link.is_symlink(), "{name} stays a link");
        }
    }
}

/// Python reads a linked `prep/stale.json` and renames the new file over the
/// link, so the target keeps the old marks. So does the binary.
#[cfg(unix)]
#[test]
fn changes_replan_writes_over_a_linked_mark_file_like_python() {
    strict(NOW);
    let home = cited_page_home(false);
    let snap = home._dir.path().join("snap");
    std::fs::create_dir_all(snap.join("data/prep")).unwrap();
    std::fs::write(snap.join("kept-stale"), SEEDED_MARK).unwrap();
    std::os::unix::fs::symlink("../../kept-stale", snap.join("data/prep/stale.json")).unwrap();
    let got = fetch_states(&home, &["data/prep/stale.json", "kept-stale"]);
    let (link, _, marks) = &got[0];
    assert!(!link, "the new file replaces the link");
    for name in ["\"otherco\"", "\"stripe\""] {
        assert!(marks.contains(name), "{marks}");
    }
    assert_eq!(got[1].2, SEEDED_MARK);
}

/// Python stops on a broken `out` link (src/careerbrew/paths.py:35).
#[cfg(unix)]
#[test]
fn changes_replan_stops_on_a_broken_output_link() {
    strict(NOW);
    let mut home = ladder_home(&[PLAIN, LADDER]);
    common::with_env(&mut home, "CAREERBREW_LLM", "off");
    let data = home._dir.path().join("snap/data");
    std::os::unix::fs::symlink("../gone/out", data.join("out")).unwrap();
    assert_stopped_unwritten(&home, &["changes"], "a broken output link");
    assert_python_fails(&home, &["changes"]);
}

/// Python stops on a proxy port that is not a number (`InvalidURL` out of
/// src/careerbrew/connectors.py:131, caught by no caller), so the run stops
/// before its first request and names the setting.
#[test]
fn changes_fetch_stops_on_a_proxy_address_nothing_can_use() {
    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "changes-bad-proxy",
        cli: BASELINE,
        files: &[
            PLAIN,
            (
                "jobs/strategy.json",
                r#"{"tiers": {"a": [{"company": "Stripe"}]}}"#,
            ),
        ],
    });
    common::with_env(&mut home, "https_proxy", "http://proxy.example.com:port");
    assert_stopped_unwritten(&home, &["changes", "--fetch"], "a bad proxy");
    let said = said(&home, &["changes", "--fetch"]);
    assert!(said.contains("https_proxy"), "{said}");
    assert_python_fails(&home, &["changes", "--fetch"]);
}

/// `urllib` never reads the port of a proxy for a bypassed host
/// (src/careerbrew/connectors.py:131), so only a redirect could reach the bad
/// value: the run hands over.
#[test]
fn changes_fetch_keeps_a_bad_proxy_that_every_page_bypasses() {
    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "changes-bypassed-proxy",
        cli: BASELINE,
        files: &[
            PLAIN,
            (
                "jobs/strategy.json",
                r#"{"tiers": {"a": [{"company": "Stripe"}]}}"#,
            ),
        ],
    });
    common::with_env(&mut home, "https_proxy", "http://proxy.example.com:port");
    // Every domain of a source, and not the made-up `.invalid` one.
    common::with_env(&mut home, "no_proxy", "com,io,org,dev,net,ai,co");
    common::assert_refused_unwritten(&home, &["changes", "--fetch"], "a bypassed bad proxy");
}

/// A ladder with one competency, for the current home.
fn one_competency(ladder: &'static str) -> common::Home {
    let files = vec![
        PLAIN,
        ("ladders/one.yaml", ladder),
        ("settings.yaml", "ladder: one\ntarget_level: one\n"),
    ];
    let mut home = ladder_home(Box::leak(files.into_boxed_slice()));
    common::with_env(&mut home, "CAREERBREW_LLM", "off");
    home
}

#[test]
fn changes_rejects_nonfinite_weight_before_writing() {
    strict(NOW);
    for weight in [".nan", ".inf"] {
        let ladder = format!(
            "id: one\nname: Synthetic ladder\nlevels: [one]\ncompetencies:\n  - id: craft\n    name: Craft\n    weight: {weight}\n    signals: {{tags: [quality]}}\n    expect: {{one: 1}}\n"
        );
        let home = one_competency(Box::leak(ladder.into_boxed_str()));
        common::restore(&home);
        common::assert_damage(&home, &["changes"], "error: ladders/one.yaml, line 7: invalid ladder field weight (fix: restore it from a backup). Nothing was changed.");
        let path = home.data.join("ladders/one.yaml");
        std::fs::write(
            &path,
            std::fs::read_to_string(&path).unwrap().replace(weight, "1"),
        )
        .unwrap();
        assert_eq!(
            observe_current(&home, &["changes"], &Side::Native).code,
            Some(0)
        );
    }
}

#[test]
fn changes_rejects_invalid_text_fields() {
    strict(NOW);
    let home = one_competency("id: one\nname: Synthetic ladder\nlevels: [one]\ncompetencies:\n  - id: craft\n    name: Craft\n    weight: 1\n    signals: {tags: [quality]}\n    expect: {one: 1}\n    how_to_close: {2027: x, 9: y}\n");
    for (from, to, key, line) in [
        ("one", "x/../one", "id", 1),
        ("[one]", "[x/../one]", "levels", 3),
    ] {
        common::restore(&home);
        let path = home.data.join("ladders/one.yaml");
        let text = std::fs::read_to_string(&path)
            .unwrap()
            .replace("how_to_close: {2027: x, 9: y}", "how_to_close: restore");
        let text = if key == "levels" {
            text.replace("one]", "x/../one]")
                .replace("{one:", "{x/../one:")
        } else {
            text.replacen(from, to, 1)
        };
        std::fs::write(path, text).unwrap();
        let settings = if key == "levels" {
            "ladder: one\ntarget_level: x/../one"
        } else {
            "ladder: x/../one\ntarget_level: one"
        };
        std::fs::write(home.data.join("settings.yaml"), settings).unwrap();
        common::assert_damage(
            &home,
            &["changes"],
            &format!("error: ladders/one.yaml, line {line}: invalid ladder field {key} (fix: restore it from a backup). Nothing was changed."),
        );
    }

    common::restore(&home);
    let path = home.data.join("ladders/one.yaml");
    let original = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, original.replace("9: y", "label: y")).unwrap();
    common::assert_damage(&home, &["changes"], "error: ladders/one.yaml, line 10: invalid ladder field how_to_close (fix: restore it from a backup). Nothing was changed.");
    std::fs::write(path, original).unwrap();
    assert_eq!(
        observe_current(&home, &["changes"], &Side::Native).code,
        Some(0)
    );
}

#[test]
fn changes_prints_numeric_guidance_in_yaml_order_and_sorts_the_snapshot() {
    strict(NOW);
    for guidance in [
        "{2027: x, 9: y}",
        "{2.5: a, true: b, -3: c, false: d}",
        "{true: first, 1.0: second, 1: last, 5: next}",
        "[{9007199254740993: x, 9007199254740992.0: y}]",
    ] {
        let ladder = format!("{ONE_HEAD}  - id: craft\n    name: Craft\n    weight: 1\n    signals: {{tags: [quality]}}\n    expect: {{one: 1}}\n    how_to_close: {guidance}\n");
        let home = one_competency(ladder.leak());
        assert_same(&home, &["changes"], true, guidance);
        assert!(home.data.join("out/promo-one-one.md").is_file());
    }
}

#[test]
fn changes_compares_decimal_ids_and_dated_guidance_with_python() {
    strict(NOW);
    let home = one_competency(concat!(
        "id: one\nname: Synthetic ladder\nlevels: [one]\ncompetencies:\n",
        "  - {id: 10, name: Craft, weight: 1, signals: {}, expect: {one: 1}, how_to_close: 2026-01-01}\n",
        "  - id: 2.5\n    name: Mentoring\n    weight: 1\n    signals: {}\n    expect: {one: 1}\n",
        "    descriptions: {one: 2026-01-01 10:00:00}\n    examples: {one: {looks_like: [2026-01-02]}}\n",
    ));
    assert_same(&home, &["changes"], true, "decimal ids and dated guidance");
}

#[test]
fn changes_preserves_imported_competency_ids_and_guidance() {
    strict(NOW);
    let mut home = common::prepare_setup(&Setup {
        id: "imported-guidance",
        cli: &[],
        files: &[
            PLAIN,
            STALE,
            ("settings.yaml", "ladder: one\ntarget_level: one\n"),
        ],
    });
    common::with_env(&mut home, "CAREERBREW_LLM", "off");
    let src = home._dir.path().join("source.yaml");
    for (id, field) in [
        ("1.5", "how_to_close: practice"),
        ("craft", "how_to_close: 2026-01-01"),
        ("craft", "how_to_close: 2026-01-01 10:00:00"),
        ("craft", "descriptions: {one: 2026-01-01 10:00:00}"),
        (
            "craft",
            "examples: {one: {looks_like: [2026-01-01 10:00:00]}}",
        ),
        ("craft", "examples: {one: {looks_like: 2026-01-01}}"),
    ] {
        common::restore(&home);
        std::fs::write(&src, format!("id: one\nname: Synthetic ladder\nlevels: [one]\ncompetencies:\n  - id: {id}\n    name: Craft\n    weight: 1\n    signals: {{tags: [quality]}}\n    expect: {{one: 1}}\n    {field}\n")).unwrap();
        let imported = observe_current(
            &home,
            &["ladder", "import", src.to_str().unwrap()],
            &Side::Native,
        );
        assert_eq!(imported.code, Some(0), "{field}");
        assert!(home.data.join("ladders/one.yaml").is_file());
        let before = common::data_tree(&home.data);
        let changes = observe_current(&home, &["changes"], &Side::Native);
        if field == "examples: {one: {looks_like: 2026-01-01}}" {
            // Python iterates examples. A date alone is not iterable.
            assert_eq!(changes.code, Some(2));
            assert!(changes.stdout.is_empty());
            assert_eq!(common::data_tree(&home.data), before);
        } else {
            assert_eq!(changes.code, Some(0), "{field}");
            let doc = std::fs::read_to_string(home.data.join("out/promo-one-one.md")).unwrap();
            if id == "craft" {
                assert!(doc.contains("2026-01-01"), "{field}");
            } else {
                assert!(changes.stdout.contains("top gap now 1.5"));
            }
        }
    }
}

/// Every input a fetch run needs is read before the first request, so a
/// hand-over never follows a saved page or a `research.page` event.
#[test]
fn changes_fetch_hands_over_before_the_first_request() {
    strict(NOW);
    let home = pages_home("changes-pages-checks", BASELINE, true);
    let seen = observe(&home, &["changes", "--fetch"], &Side::Native);
    assert_eq!(seen.code, Some(0), "{seen:?}");
    let data = &home.data;
    let records = || -> Vec<(std::path::PathBuf, Vec<u8>)> {
        let mut out: Vec<_> = std::fs::read_dir(data.join("research/pages"))
            .into_iter()
            .flatten()
            .map(|entry| entry.unwrap().path())
            .map(|path| (path.clone(), std::fs::read(path).unwrap_or_default()))
            .collect();
        out.sort();
        out
    };
    let saved = records();
    assert_eq!(saved.len(), 2, "{saved:?}");
    let snapshot = data.join("changes/snapshot.json");
    let text = std::fs::read_to_string(&snapshot).unwrap();
    let mut moved: serde_json::Value = serde_json::from_str(&text).unwrap();
    moved["pages"]["stripe-stripe-jobs"] = "0000000000000000".into();
    let mut listed = moved.clone();
    listed["pages"] = serde_json::json!([]);
    let strategy = data.join("jobs/strategy.json");
    let second = saved[1].0.clone();
    let stale = data.join("prep/stale.json");
    let log = data.join("changes/events.jsonl");
    std::fs::create_dir_all(data.join("prep")).unwrap();
    let cases: [(&std::path::Path, String); 6] = [
        (&second, "{".into()),
        (&stale, "[1]".into()),
        (&snapshot, listed.to_string()),
        (&strategy, r#"{"tiers": {"a": null}}"#.into()),
        (&strategy, r#"{"tiers": {"a": false}}"#.into()),
        (&strategy, "[1]".into()),
    ];
    for (path, broken) in cases {
        let old = std::fs::read(path).ok();
        std::fs::write(&snapshot, moved.to_string()).unwrap();
        std::fs::write(path, &broken).unwrap();
        run_broken(&home, &records, &format!("{} {broken}", path.display()));
        match old {
            Some(old) => std::fs::write(path, old).unwrap(),
            None => std::fs::remove_file(path).unwrap(),
        }
    }
    std::fs::write(&snapshot, moved.to_string()).unwrap();
    std::fs::create_dir_all(&log).unwrap();
    run_broken(&home, &records, "events log is a folder");
}

/// One broken home: the native run hands over and saves no page. It runs the
/// binary on the home as it is, without restoring it.
fn run_broken(
    home: &common::Home,
    records: &dyn Fn() -> Vec<(std::path::PathBuf, Vec<u8>)>,
    label: &str,
) {
    // The clock and the pages are fixed, so a second save writes the same
    // bytes: its `research.page` event tells it apart.
    let fetched = || {
        std::fs::read_to_string(home.data.join("logs/events.jsonl"))
            .unwrap_or_default()
            .matches("research.page")
            .count()
    };
    let (before, events) = (records(), fetched());
    let mut cmd = std::process::Command::new(common::BIN);
    cmd.args(["changes", "--fetch"]);
    common::base(&mut cmd, home);
    let out = cmd.output().unwrap();
    assert_eq!(out.status.code(), Some(64), "{label}: {out:?}");
    assert_eq!(records(), before, "{label}: a page was saved");
    assert_eq!(fetched(), events, "{label}: a page was fetched");
}

/// A snapshot that cannot be written after the pages are saved is an error,
/// not a hand-over.
#[test]
fn changes_fetch_says_an_unwritable_snapshot() {
    use std::os::unix::fs::PermissionsExt;
    strict(NOW);
    let home = pages_home("changes-pages-readonly", &[], true);
    let folder = home.data.join("changes");
    std::fs::create_dir_all(&folder).unwrap();
    let mode = |bits| std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(bits));
    mode(0o500).unwrap();
    let mut cmd = std::process::Command::new(common::BIN);
    cmd.args(["changes", "--fetch"]);
    common::base(&mut cmd, &home);
    let out = cmd.output().unwrap();
    mode(0o700).unwrap();
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(
        said.contains("could not save the changes snapshot"),
        "{said}"
    );
}

/// A sealed home: both sides print the same and save the same snapshot.
#[test]
fn changes_fetch_in_a_sealed_home_matches_python() {
    strict(NOW);
    let home = pages_home("changes-pages-sealed", SEALED_GOAL, false);
    let run = |side: Side| {
        let (seen, plain) =
            seen_then!(&home, &["changes", "--fetch"], &side, |_: &mut Observed| {
                let key = std::fs::read_to_string(&home.key).unwrap();
                let raw = std::fs::read(home.data.join("changes/snapshot.json")).unwrap();
                assert!(raw.starts_with(careerbrew_vault::MAGIC));
                let plain = careerbrew_vault::open(Some(key.trim()), &raw).unwrap();
                common::before_784_snapshot(std::str::from_utf8(&plain).unwrap())
            });
        (seen.code, seen.stdout, plain)
    };
    let python = run(Side::Python);
    assert_eq!(run(Side::Native), python);
}

/// One refusal case: setup id, setup commands, files, argv, label.
type Case<'a> = (
    &'a str,
    &'a [&'a [&'a str]],
    &'a [(&'a str, &'a str)],
    &'a [&'a str],
    &'a str,
);

#[test]
fn changes_refuses_what_python_must_run() {
    strict(NOW);
    // Route key: "changes".
    // No saved company has a source page, so there is nothing to download.
    let fetch = prepare_setup(&Setup {
        id: "changes-fetch",
        cli: BASELINE,
        files: &[PLAIN],
    });
    assert_same(&fetch, &["changes", "--fetch"], true, "changes --fetch");
    let cases: &[Case] = &[(
        "changes-terms",
        &[],
        &[PLAIN, ODD_PROFILE],
        &["changes"],
        "changes redaction",
    )];
    for (id, cli, files, args, label) in cases {
        refuses(&Setup { id, cli, files }, args, label);
    }
    // An empty ladder section triggers a replan for each ladder.
    let stale = prepare_setup(&Setup {
        id: "changes-stale",
        cli: BASELINE,
        files: &[PLAIN],
    });
    edit_snapshot(&stale, |snapshot| {
        snapshot["ladders"] = serde_json::json!({});
    });
    let seen = observe(&stale, &["changes"], &Side::Native);
    assert_eq!(seen.code, Some(0), "{seen:?}");
    assert!(seen.stdout.starts_with("added: ladder "), "{seen:?}");
}

/// A sealed goal written first: the key exists before `changes` runs.
const SEALED_GOAL: &[&[&str]] = &[&[
    "indie",
    "goal",
    "--yes",
    "--monthly",
    "1000",
    "--by",
    "2027-06-30",
]];

/// The decrypted snapshot and the key file mode after one run of `side`.
fn sealed_baseline(home: &common::Home, side: Side) -> (String, u32) {
    use std::os::unix::fs::PermissionsExt;
    let read = |seen: &mut Observed| {
        assert_eq!(seen.code, Some(0));
        let key = std::fs::read_to_string(&home.key).unwrap();
        let mode = std::fs::metadata(&home.key).unwrap().permissions().mode() & 0o777;
        let raw = std::fs::read(home.data.join("changes/snapshot.json")).unwrap();
        assert!(raw.starts_with(careerbrew_vault::MAGIC));
        let plain = careerbrew_vault::open(Some(key.trim()), &raw).unwrap();
        (
            common::before_784_snapshot(std::str::from_utf8(&plain).unwrap()),
            mode,
        )
    };
    seen_then!(home, &["changes"], &side, read).1
}

#[test]
fn changes_sealed_baseline_matches_python() {
    strict(NOW);
    // Route key: "changes". No key yet, then a key from an earlier write.
    for (id, cli) in [
        ("changes-sealed-first", &[] as &[&[&str]]),
        ("changes-sealed-keyed", SEALED_GOAL),
    ] {
        let home = prepare_setup(&Setup {
            id,
            cli,
            files: &[],
        });
        assert_eq!(std::path::Path::new(&home.key).exists(), !cli.is_empty());
        assert_same(&home, &["changes"], true, id);
        let python = sealed_baseline(&home, Side::Python);
        assert_eq!(python.1, 0o600);
        assert_eq!(sealed_baseline(&home, Side::Native), python);
    }
}

/// A lost key with sealed data: the native run refuses before any write.
#[test]
fn changes_sealed_baseline_refuses_without_the_key() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "changes-sealed-lost-key",
        cli: SEALED_GOAL,
        files: &[],
    });
    let args = &["changes"];
    let snap = home._dir.path().join("snap");
    std::fs::remove_file(snap.join("home/backup.key")).unwrap();
    let data = snap.join("data");
    let mut before = Vec::new();
    common::walk(&data, &data, &mut before);
    before.sort();
    let native = observe(&home, args, &Side::Native);
    assert_eq!(native.code, Some(64));
    assert!(native.stdout.is_empty() && native.events.is_empty());
    assert_eq!(native.files, before);
    assert!(!std::path::Path::new(&home.key).exists());
}

/// Negative control: a ladder added after the baseline is a change, so the
/// native side must not answer "no changes".
#[test]
fn changes_negative_control_new_ladder_is_a_change() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "changes-control",
        cli: BASELINE,
        files: &[PLAIN],
    });
    // `observe` restores the home from its snapshot copy: add the ladder there.
    let snap = home
        .home
        .parent()
        .unwrap()
        .with_file_name("snap")
        .join("data");
    std::fs::create_dir_all(snap.join("ladders")).unwrap();
    std::fs::write(snap.join(LADDER.0), LADDER.1).unwrap();
    let (python, _) = compare_live(&home, &["changes"], true, "a new ladder");
    assert!(python.stdout.starts_with("added: ladder synthetic-ladder"));
}

/// Rewrites the stored snapshot of a prepared home (sealed when the home is).
fn edit_snapshot(home: &common::Home, edit: impl FnOnce(&mut serde_json::Value)) {
    let path = home._dir.path().join("snap/data/changes/snapshot.json");
    let key = std::fs::read_to_string(&home.key).ok();
    let key = key.as_deref().map(str::trim);
    let raw = std::fs::read(&path).unwrap();
    let plain = careerbrew_vault::open(key, &raw).unwrap();
    let mut prev: serde_json::Value = serde_json::from_slice(&plain).unwrap();
    edit(&mut prev);
    let edited = prev.to_string().into_bytes();
    let bytes = match key {
        Some(key) => careerbrew_vault::seal(key, &edited).unwrap(),
        None => edited,
    };
    std::fs::write(path, bytes).unwrap();
}

fn pivot_home(files: &'static [(&'static str, &'static str)]) -> common::Home {
    pivot_home_after(BASELINE, files)
}

/// `pivot_home` with its own setup commands (the last one is the baseline).
fn pivot_home_after(
    cli: &'static [&'static [&'static str]],
    files: &'static [(&'static str, &'static str)],
) -> common::Home {
    let home = prepare_setup(&Setup {
        id: "changes-pivot",
        cli,
        files,
    });
    edit_snapshot(&home, |prev| {
        prev["pages"] = serde_json::json!({
            "aboutamazon-amazon-ceo-andy-jassy-s-upda": "old",
            "unknown-source": "old"
        });
    });
    home
}

#[test]
fn an_explicit_fetch_applies_page_removals() {
    strict(NOW);
    for files in [
        &[PLAIN] as &[(&str, &str)],
        &[
            PLAIN,
            (
                "prep/stale.json",
                r#"{"other":{"company":"Other"},"gitlab":{}}"#,
            ),
            ("changes/events.jsonl", "{\"kind\": \"earlier\"}\n"),
        ],
    ] {
        let home = pivot_home(files);
        check_pivot_writes(home, &["prep/stale.json", "changes/snapshot.json"], 0);
    }
}

fn check_pivot_writes(mut home: common::Home, expected: &[&str], strategies: usize) {
    let trace = home._dir.path().join("writes");
    common::with_env(
        &mut home,
        "CAREERBREW_RUST13_WRITE_TRACE",
        trace.to_str().unwrap(),
    );
    let first = observe(&home, &["changes", "--fetch"], &Side::Native);
    assert_eq!(first.code, Some(0));
    assert!(first.stdout.contains("prep marked stale for Amazon;"));
    assert!(first.stdout.contains("prep marked stale for no company;"));
    let again = common::observe_current(&home, &["changes", "--fetch"], &Side::Native);
    assert_eq!(again.code, Some(0));
    assert!(again.stdout.starts_with("no changes"));
    assert_eq!(first.files, again.files);
    let writes = std::fs::read_to_string(trace).unwrap();
    let paths: Vec<_> = writes
        .lines()
        .map(|line| {
            std::path::Path::new(line)
                .strip_prefix(&home.data)
                .unwrap()
                .to_str()
                .unwrap()
        })
        .collect();
    assert_eq!(paths, expected);
    for run in [first, again] {
        assert_eq!(
            run.events
                .iter()
                .filter(|e| e.contains("jobs.strategy"))
                .count(),
            strategies
        );
        assert_eq!(
            run.events
                .iter()
                .filter(|e| e.contains("changes.pivot"))
                .count(),
            1
        );
    }
}

const REPORT: (&str, &str) = (
    "career-ops/reports/007-synthetic-co.md",
    "# Evaluation: Synthetic Co — Staff Engineer\n**Score:** 4/5\n",
);

#[test]
fn a_changed_company_rebuilds_strategy_and_marks_prep_stale() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "changes-company-strategy",
        cli: BASELINE,
        files: &[PLAIN, REPORT, ("jobs/chosen.json", r#"{"7":"target"}"#)],
    });
    edit_snapshot(&home, |prev| {
        let (_, hash) = prev["companies"]
            .as_object_mut()
            .unwrap()
            .iter_mut()
            .next()
            .unwrap();
        *hash = "old".into();
    });
    let seen = observe(&home, &["changes"], &Side::Native);
    assert_eq!(seen.code, Some(0), "{seen:?}");
    assert!(seen.stdout.starts_with("changed: company "), "{seen:?}");
    assert_eq!(
        seen.events
            .iter()
            .filter(|e| e.contains("jobs.strategy"))
            .count(),
        1
    );
    assert!(std::fs::read_to_string(home.data.join("out/strategy.md"))
        .unwrap()
        .contains("Synthetic Co"));
    let marks: serde_json::Value =
        serde_json::from_slice(&std::fs::read(home.data.join("prep/stale.json")).unwrap()).unwrap();
    let marks = marks.as_object().unwrap();
    assert_eq!(marks.len(), 1);
    assert_eq!(marks.values().next().unwrap()["reason"], "company changed");
    let again = observe_current(&home, &["changes"], &Side::Native);
    assert_eq!(again.code, Some(0), "{again:?}");
    assert!(again.stdout.starts_with("no changes"), "{again:?}");
    assert_eq!(again.files, seen.files);
}

#[test]
fn changes_rebuilds_strategy_for_each_removed_page() {
    strict(NOW);
    let home = pivot_home(&[
        PLAIN,
        REPORT,
        ("jobs/chosen.json", r#"{"7":"target"}"#),
        ("jobs/strategy.json", "{}"),
        ("out/strategy.md", "old"),
    ]);
    let seen = observe(&home, &["changes", "--fetch"], &Side::Native);
    assert_eq!(seen.code, Some(0), "{seen:?}");
    assert!(std::fs::read_to_string(home.data.join("out/strategy.md"))
        .unwrap()
        .contains("Synthetic Co"));
    check_pivot_writes(
        home,
        &[
            "jobs/strategy.json",
            "prep/stale.json",
            "jobs/strategy.json",
            "changes/snapshot.json",
        ],
        2,
    );
}

#[test]
fn changes_pivot_refuses_before_updating_snapshot() {
    strict(NOW);
    for files in [
        &[PLAIN, REPORT, ("jobs/chosen.json", r#"{"7":"invalid"}"#)] as &[(&str, &str)],
        &[PLAIN, REPORT, CORPORATE],
        &[PLAIN, ("prep/stale.json", "[1]")],
        &[],
    ] {
        let home = pivot_home(files);
        let mut before = Vec::new();
        let data = home._dir.path().join("snap/data");
        if files.is_empty() {
            std::fs::write(data.join("changes/events.jsonl"), "CBV1\nbroken").unwrap();
        }
        common::walk(&data, &data, &mut before);
        before.sort();
        let native = observe(&home, &["changes", "--fetch"], &Side::Native);
        assert_eq!(native.code, Some(64));
        assert!(native.stdout.is_empty() && native.events.is_empty());
        assert_eq!(native.files, before);
    }
}

#[test]
fn changes_sealed_pivot_preserves_encryption_and_content() {
    strict(NOW);
    for files in [&[] as &[(&str, &str)], &[REPORT]] {
        let home = pivot_home(files);
        let mut paths = vec![
            "data/changes/snapshot.json",
            "data/prep/stale.json",
            "data/changes/events.jsonl",
        ];
        if !files.is_empty() {
            paths.push("data/jobs/strategy.json");
        }
        let saved = fetch_states(&home, &paths);
        assert!(saved.iter().all(|(_, sealed, _)| *sealed));
        let snapshot: serde_json::Value = serde_json::from_str(&saved[0].2).unwrap();
        assert_eq!(snapshot["pages"], json!({}));
        let marks: serde_json::Value = serde_json::from_str(&saved[1].2).unwrap();
        assert!(marks
            .as_object()
            .unwrap()
            .values()
            .any(|mark| mark["reason"] == "page removed"));
        assert_eq!(saved[2].2.lines().count(), 2);
        assert!(saved[2].2.lines().all(|line| {
            let row: serde_json::Value = serde_json::from_str(line).unwrap();
            row["kind"] == "page" && row["change"] == "removed"
        }));
        if !files.is_empty() {
            let strategy: serde_json::Value = serde_json::from_str(&saved[3].2).unwrap();
            assert!(strategy["tiers"].is_object());
        }
    }
}

fn native(home: &Home, args: &[&str]) -> String {
    observe(home, args, &Side::Native).stdout
}

/// A goal and two income rows: 2026-10 is 25.0% of the target.
const INCOME_TWO: &[&[&str]] = &[
    &[
        "indie",
        "goal",
        "--yes",
        "--monthly",
        "1000",
        "--by",
        "2027-06-30",
    ],
    &[
        "indie", "income", "--yes", "--month", "2026-10", "--amount", "250",
    ],
    &[
        "indie", "income", "--yes", "--month", "2026-09", "--amount", "333",
    ],
];

/// Every text line prints through `say`: with terms to redact, the native
/// lines are Python's lines. The `--json` text of an `indie` command is a
/// plain `print` and stays as it is; the JSON of `peer experiment` is a
/// `say` text and is redacted.
#[test]
fn lines_are_redacted_as_say_does() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "say-bets",
        cli: &[],
        files: &[BETS, MEASURES, TRIALS, SAY_TERMS],
    });
    let cases: [(&[&str], &str); 8] = [
        (
            &["web", "rotate-token"],
            "this signs out every open web app tab and [REDACTED] (they need a new link from `[REDACTED] open`); rerun with --yes to confirm\n",
        ),
        (
            &["indie", "goal"],
            "goal: not set. You type it (it stays encrypted, and is never printed): [REDACTED] indie goal --yes --monthly <amount> --by YYYY-MM-DD\n",
        ),
        // One `say` per bet, then the count line: the guarded form.
        (
            &["indie", "bets"],
            "  [REDACTED]                    active    product    PIVOT    HELD  lacks: measure\n  beta                     proposed  -          no-data   lacks: kind, [REDACTED], metric, success, pivot, measure\nbets: 2, 1 active, 1 waiting for a [REDACTED]\n",
        ),
        // An `error:` line is one `say` text.
        (
            &["indie", "bet", "nobody"],
            "error: no bet nobody ([REDACTED] indie bets; [REDACTED] indie scan finds new repos) (breaks US-112)\n",
        ),
        (
            &["indie", "decide", "alpha", "pause"],
            "error: a decision on a bet is the owner's: add --yes after the owner says so ([REDACTED] indie decide [REDACTED] pause --yes) (breaks US-112)\n",
        ),
        (
            &["indie", "scan"],
            "bets: 2 (0 new, 2 with no folder)\n",
        ),
        (
            &["peer", "experiment"],
            "  x-indie-1    hours_per_outcome    KEEP     [REDACTED]\n  x-work-1     step_fail_rate       open     check the gate first, tri\u{e9}\n[REDACTED]: 2, 1 open, 1 kept\n",
        ),
        (
            &["peer", "experiment", "--start", "try the batch order"],
            "error: --start needs --side and --metric (breaks US-113)\n",
        ),
    ];
    for (args, line) in cases {
        assert!(assert_same(&home, args, true, "say-bets"), "{args:?}");
        assert_eq!(native(&home, args), line, "{args:?}");
    }
    for args in [
        &["indie", "goal", "--json"][..],
        &["indie", "bets", "--json"],
        &["indie", "scan", "--json"],
    ] {
        assert!(assert_same(&home, args, true, "say-bets json"), "{args:?}");
        assert!(!native(&home, args).contains("[REDACTED]"), "{args:?}");
    }
    let json = ["peer", "experiment", "--json"];
    assert!(assert_same(&home, &json, true, "say-bets peer json"));
    let text = native(&home, &json);
    assert_eq!(text.matches("\"[REDACTED]\": ").count(), 2, "{text}");
    assert!(text.contains("\"change\": \"[REDACTED]\""), "{text}");
    let goal = prepare_setup(&Setup {
        id: "say-goal",
        cli: INCOME_TWO,
        files: &[SAY_TERMS],
    });
    let cases: [(&[&str], &str); 2] = [
        (
            &["indie", "goal"],
            "goal: set for 2027-06-30; 2026-10: 25.0% of the [REDACTED] (2 month(s) [REDACTED])\n",
        ),
        (
            &["indie", "income"],
            "income: 2 month(s) [REDACTED]; 2026-10: 25.0% of the [REDACTED]\n",
        ),
    ];
    for (args, line) in cases {
        assert!(assert_same(&goal, args, true, "say-goal"), "{args:?}");
        assert_eq!(native(&goal, args), line, "{args:?}");
    }
    let raw = ["indie", "income", "--json"];
    assert!(assert_same(&goal, &raw, true, "say-goal json"));
    assert!(!native(&goal, &raw).contains("[REDACTED]"));
    // The first run writes the baseline, then prints one `say` text.
    let plain = prepare_setup(&Setup {
        id: "say-changes",
        cli: &[],
        files: &[PLAIN, SAY_TERMS],
    });
    assert!(assert_same(&plain, &["changes"], true, "say-changes"));
    assert_eq!(
        native(&plain, &["changes"]),
        "no changes since the last check (the first run only records a [REDACTED])\n"
    );
}

// ---------- changes: ladder changes ----------

/// Saved settings that name a ladder no file defines.
const RETIRED: (&str, &str) = ("settings.yaml", "ladder: retired-ladder\n");

/// The same setting saved by the CLI (sealed when the vault is on), then
/// the baseline.
const RETIRED_SAVED: &[&[&str]] = &[&["config", "set", "ladder", "retired-ladder"], &["changes"]];

/// Saved settings whose target level the synthetic ladder lacks.
const NO_LEVEL: (&str, &str) = (
    "settings.yaml",
    "ladder: synthetic-ladder\ntarget_level: three\n",
);

/// Makes the stored ladders differ from the folder's: the user ladder (when
/// its file exists) is new, `generic-swe` changed and `former-ladder` is gone.
fn stale_ladders(prev: &mut serde_json::Value) {
    let ladders = prev["ladders"].as_object_mut().unwrap();
    ladders.remove("synthetic-ladder");
    *ladders.get_mut("generic-swe").unwrap() = "old".into();
    ladders.insert("former-ladder".into(), "old".into());
}

fn ladder_home(files: &'static [(&'static str, &'static str)]) -> common::Home {
    let home = prepare_setup(&Setup {
        id: "changes-ladders",
        cli: BASELINE,
        files,
    });
    edit_snapshot(&home, stale_ladders);
    home
}

/// `promo.assess` raises `LadderError` before it reads evidence: Python
/// writes no promotion document and no plan, and logs the error text.
#[test]
fn changes_ladder_attention_matches_python() {
    strict(NOW);
    // Route key: "changes". Added, changed and removed ladders in one run.
    for (files, error) in [
        (
            &[PLAIN, LADDER, RETIRED] as &[(&str, &str)],
            "unknown ladder retired-ladder; have ['generic-swe', 'synthetic-ladder']",
        ),
        (
            &[PLAIN, LADDER, NO_LEVEL],
            "level three not in ['one', 'two']",
        ),
    ] {
        let mut home = ladder_home(files);
        assert_same(&home, &["changes"], true, error);
        let trace = home._dir.path().join("writes");
        common::with_env(
            &mut home,
            "CAREERBREW_RUST13_WRITE_TRACE",
            trace.to_str().unwrap(),
        );
        let first = observe(&home, &["changes"], &Side::Native);
        assert_eq!(first.code, Some(0));
        assert_eq!(
            first.stdout,
            format!(
                "changed: ladder generic-swe -> ladder needs attention: {error}\n\
                 added: ladder synthetic-ladder -> ladder needs attention: {error}\n\
                 removed: ladder former-ladder -> ladder needs attention: {error}\n"
            )
        );
        assert!(!first
            .files
            .iter()
            .any(|file| file.starts_with("out/promo-") || file.starts_with("day/plan-")));
        let again = common::observe_current(&home, &["changes"], &Side::Native);
        assert_eq!(again.code, Some(0));
        assert!(again.stdout.starts_with("no changes"));
        assert_eq!(first.files, again.files);
        let writes = std::fs::read_to_string(trace).unwrap();
        let snapshot = home.data.join("changes/snapshot.json");
        assert_eq!(
            writes.lines().collect::<Vec<_>>(),
            [snapshot.to_str().unwrap()]
        );
        for run in [first, again] {
            let pivots: Vec<_> = run
                .events
                .iter()
                .filter(|e| e.contains("changes.pivot"))
                .collect();
            assert_eq!(pivots.len(), 1);
            assert!(pivots[0].contains("items\": 3"));
            assert!(!run.events.iter().any(|e| e.contains("work.promo")));
        }
    }
}

/// Ladder rows come first, as in `changes.check`, in a plaintext and an
/// encrypted folder.
#[test]
fn changes_ladder_attention_joins_company_and_page_pivots() {
    strict(NOW);
    for (cli, files) in [
        (BASELINE, &[PLAIN, RETIRED] as &[(&str, &str)]),
        (RETIRED_SAVED, &[]),
    ] {
        let home = pivot_home_after(cli, files);
        edit_snapshot(&home, |snapshot| {
            stale_ladders(snapshot);
            let companies = snapshot["companies"].as_object_mut().unwrap();
            let ids: Vec<_> = companies.keys().take(2).cloned().collect();
            companies.remove(&ids[0]);
            companies.insert(ids[1].clone(), "old".into());
            companies.insert("former-synthetic".into(), "old".into());
        });
        let seen = observe(&home, &["changes", "--fetch"], &Side::Native);
        assert_eq!(seen.code, Some(0), "{seen:?}");
        let kinds: Vec<_> = seen
            .stdout
            .lines()
            .map(|line| line.split_whitespace().nth(1).unwrap())
            .collect();
        assert_eq!(
            kinds,
            ["ladder", "ladder", "company", "company", "company", "page", "page"]
        );
        let stored = ["data/changes/snapshot.json", "data/changes/events.jsonl"]
            .map(|rel| state(&home, rel));
        assert!(stored
            .iter()
            .all(|(_, sealed, _)| *sealed == files.is_empty()));
        let snapshot: serde_json::Value = serde_json::from_str(&stored[0].2).unwrap();
        assert_eq!(snapshot["pages"], json!({}));
        let events: Vec<_> = stored[1]
            .2
            .lines()
            .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
            .collect();
        assert_eq!(
            events
                .iter()
                .map(|event| event["kind"].as_str().unwrap())
                .collect::<Vec<_>>(),
            kinds
        );
    }
}

/// Settings Python reads another way refuse before any write.
#[test]
fn changes_ladder_pivot_refuses_odd_settings() {
    strict(NOW);
    for files in [
        &[PLAIN, LADDER, ("settings.yaml", "ladder: 7\n")] as &[(&str, &str)],
        &[
            PLAIN,
            LADDER,
            (
                "settings.yaml",
                "ladder: retired-ladder\nselected_team: 7\n",
            ),
        ],
    ] {
        let home = ladder_home(files);
        let data = home._dir.path().join("snap/data");
        let mut before = Vec::new();
        common::walk(&data, &data, &mut before);
        before.sort();
        let native = observe(&home, &["changes"], &Side::Native);
        assert_eq!(native.code, Some(64));
        assert!(native.stdout.is_empty() && native.events.is_empty());
        assert_eq!(native.files, before);
    }
}

#[test]
fn changes_ladder_replan_matches_python() {
    strict(NOW);
    for files in [
        &[PLAIN, LADDER, ("sensitive-terms.txt", "top gap\n")] as &[(&str, &str)],
        &[
            PLAIN,
            LADDER,
            (
                "work/evidence.jsonl",
                "{\"title\":\"Shipped synthetic feature\",\"at\":\"2026-11-19T10:30:00+00:00\",\"tags\":[\"delivery\"]}\n",
            ),
        ] as &[(&str, &str)],
        &[
            PLAIN,
            LADDER,
            (
                "settings.yaml",
                "ladder: synthetic-ladder\ntarget_level: two\nwork_end: '16:00'\n",
            ),
        ],
    ] {
        let mut home = ladder_home(files);
        common::with_env(&mut home, "CAREERBREW_LLM", "off");
        common::with_env(&mut home, "TZ", "UTC");
        assert_same(&home, &["changes"], true, "offline ladder replan");
        let trace = home._dir.path().join("writes");
        common::with_env(&mut home, "CAREERBREW_RUST13_WRITE_TRACE", trace.to_str().unwrap());
        let first = observe(&home, &["changes"], &Side::Native);
        assert_eq!(first.code, Some(0));
        assert_eq!(first.stdout.matches("today's plan rebuilt").count(), 3);
        let metrics = std::fs::read_to_string(home.data.join("metrics.jsonl")).unwrap();
        assert_eq!(metrics.matches("promo_coverage").count(), 3);
        for event in ["work.promo", "day.plan"] {
            assert_eq!(
                first
                    .events
                    .iter()
                    .filter(|row| row.contains(event))
                    .count(),
                3
            );
        }
        let writes = std::fs::read_to_string(&trace).unwrap();
        let paths: Vec<_> = writes.lines().collect();
        assert_eq!(paths.len(), 2);
        assert!(paths[0].ends_with("/changes/snapshot.json"));
        assert!(paths[1].ends_with("/day/plan-2026-11-20.json"));
        let again = common::observe_current(&home, &["changes"], &Side::Native);
        assert_eq!(again.code, Some(0));
        assert!(again.stdout.starts_with("no changes"));
        assert_eq!(again.files, first.files);
        assert_eq!(std::fs::read_to_string(&trace).unwrap(), writes);
    }
}

/// A file that no day command reads does not stop a re-plan (#2168).
#[test]
fn changes_ladder_replan_ignores_unread_files_like_python() {
    strict(NOW);
    let tasks = "tasks:\n  - {id: t1, title: Synthetic task, status: todo}\n";
    let mut home = ladder_home(Box::leak(Box::new([
        PLAIN,
        LADDER,
        ("work/tasks.yaml", tasks),
        ("notes/own.txt", "synthetic\n"),
        ("work/own.bin", "synthetic\n"),
    ])));
    common::with_env(&mut home, "CAREERBREW_LLM", "off");
    common::with_env(&mut home, "TZ", "UTC");
    assert_same(&home, &["changes"], true, "replan beside unread files");
}

/// A ladder or level name with spaces and marks names the document as in
/// Python (#1835).
#[test]
fn changes_ladder_replan_takes_a_level_with_spaces_like_python() {
    strict(NOW);
    let mut home = ladder_home(&[
        PLAIN,
        (
            "ladders/named.yaml",
            "id: Synthetic (IC) ladder\nname: Synthetic ladder\nlevels: ['Staff Engineer, L6']\ncompetencies:\n  - id: craft\n    name: Craft\n    weight: 1\n    signals: {tags: [quality]}\n    expect: {'Staff Engineer, L6': 3}\n",
        ),
        (
            "settings.yaml",
            "ladder: Synthetic (IC) ladder\ntarget_level: Staff Engineer, L6\n",
        ),
    ]);
    common::with_env(&mut home, "CAREERBREW_LLM", "off");
    common::with_env(&mut home, "TZ", "UTC");
    assert_same(&home, &["changes"], true, "a level with spaces");
    let seen = observe(&home, &["changes"], &Side::Native);
    assert_eq!(seen.code, Some(0), "{seen:?}");
    assert!(home
        .data
        .join("out/promo-Synthetic (IC) ladder-Staff Engineer, L6.md")
        .is_file());
}

/// Python reads `window_months`, `expect` and `effort` with `int` and
/// `float`, so a ladder that writes them as text gives the same document.
#[test]
fn changes_ladder_replan_reads_numbers_written_as_text_like_python() {
    strict(NOW);
    let mut home = ladder_home(&[
        PLAIN,
        (
            "ladders/named.yaml",
            "id: text-ladder\nname: Synthetic ladder\nlevels: [one]\nwindow_months: '6'\ncompetencies:\n  - id: craft\n    name: Craft\n    weight: 1\n    signals: {tags: [quality]}\n    expect: {one: '3'}\n    effort: '1.5'\n",
        ),
        ("settings.yaml", "ladder: text-ladder\ntarget_level: one\n"),
        (
            "work/evidence.jsonl",
            "{\"title\":\"Shipped synthetic feature\",\"at\":\"2026-11-19T10:30:00+00:00\",\"tags\":[\"quality\"]}\n{\"title\":\"Older synthetic feature\",\"at\":\"2026-01-01T10:30:00+00:00\",\"tags\":[\"quality\"]}\n",
        ),
    ]);
    common::with_env(&mut home, "CAREERBREW_LLM", "off");
    common::with_env(&mut home, "TZ", "UTC");
    assert_same(&home, &["changes"], true, "numbers written as text");
}

#[test]
fn changes_ladder_replan_refuses_before_writing() {
    strict(NOW);
    for files in [
        &[PLAIN, LADDER, ("metrics.jsonl", "[1]\n")] as &[(&str, &str)],
        &[
            PLAIN,
            LADDER,
            ("work/evidence.jsonl", "{\"at\":\"2026-11-19T10:30:00\"}\n"),
        ],
    ] {
        let mut home = ladder_home(files);
        common::with_env(&mut home, "CAREERBREW_LLM", "off");
        common::with_env(&mut home, "TZ", "UTC");
        let data = home._dir.path().join("snap/data");
        let mut before = Vec::new();
        common::walk(&data, &data, &mut before);
        before.sort();
        let native = observe(&home, &["changes"], &Side::Native);
        assert_eq!(
            native.code,
            Some(if files[2].0 == "metrics.jsonl" { 64 } else { 1 })
        );
        assert!(native.stdout.is_empty() && native.events.is_empty());
        assert_eq!(native.files, before);
    }
}

// ---------- changes: a plugin change ----------

// ---------- changes: ladder replanning in a sealed home ----------

/// Seals plaintext fixtures of a prepared home with its key, so the run
/// reads ciphertext, as it does after `careerbrew config set` or `work note`.
fn seal_fixtures(home: &common::Home, rels: &[&str]) {
    let key = std::fs::read_to_string(&home.key).unwrap();
    for rel in rels {
        let path = home._dir.path().join("snap/data").join(rel);
        let raw = std::fs::read(&path).unwrap();
        assert!(!raw.starts_with(careerbrew_vault::MAGIC), "{rel}");
        std::fs::write(&path, careerbrew_vault::seal(key.trim(), &raw).unwrap()).unwrap();
    }
}

/// The records one replan writes. Each sealed record is decrypted; the
/// promotion document sits in `out/`, which is plaintext by design.
fn sealed_replan_records(home: &common::Home) -> Vec<Vec<u8>> {
    let key = std::fs::read_to_string(&home.key).unwrap();
    let mut out: Vec<Vec<u8>> = [
        "changes/snapshot.json",
        "changes/events.jsonl",
        "metrics.jsonl",
        "day/plan-2026-11-20.json",
    ]
    .iter()
    .map(|rel| {
        let raw = std::fs::read(home.data.join(rel)).unwrap();
        assert!(raw.starts_with(careerbrew_vault::MAGIC), "{rel} not sealed");
        careerbrew_vault::open(Some(key.trim()), &raw).unwrap()
    })
    .collect();
    out[0] = common::before_784_snapshot(std::str::from_utf8(&out[0]).unwrap()).into_bytes();
    let doc = std::fs::read(home.data.join("out/promo-synthetic-ladder-two.md")).unwrap();
    assert!(!doc.starts_with(careerbrew_vault::MAGIC));
    // An intentional difference (issue #5): the native document labels
    // each evidence line. Python wrote no label.
    let doc = String::from_utf8(doc).unwrap();
    out.push(doc.replace(" [self-reported]\n", "\n").into_bytes());
    out
}

const SEALED_REPLAN: &[(&str, &str)] = &[
    LADDER,
    (
        "settings.yaml",
        "ladder: synthetic-ladder\ntarget_level: two\nwork_end: '16:00'\n",
    ),
    (
        "work/evidence.jsonl",
        "{\"title\":\"Shipped synthetic feature\",\"at\":\"2026-11-19T10:30:00+00:00\",\"tags\":[\"delivery\",\"quality\"]}\n",
    ),
];

const SEALED_FIXTURES: [&str; 3] = [
    "ladders/synthetic.yaml",
    "settings.yaml",
    "work/evidence.jsonl",
];

fn sealed_replan_home(
    files: &'static [(&'static str, &'static str)],
    seal: &[&str],
) -> common::Home {
    let mut home = ladder_home(files);
    seal_fixtures(&home, seal);
    common::with_env(&mut home, "CAREERBREW_LLM", "off");
    common::with_env(&mut home, "TZ", "UTC");
    home
}

/// Added, changed and removed ladders replan natively in a sealed home with
/// the document, decrypted metrics, decrypted day plan and private pivot
/// rows Python writes.
#[test]
fn changes_ladder_replan_sealed_matches_python() {
    strict(NOW);
    let mut home = sealed_replan_home(SEALED_REPLAN, &SEALED_FIXTURES);
    assert!(assert_same(
        &home,
        &["changes"],
        true,
        "sealed ladder replan"
    ));
    let read = |_: &mut Observed| {
        let text = |raw: Vec<u8>| String::from_utf8(raw).unwrap();
        sealed_replan_records(&home)
            .into_iter()
            .map(text)
            .collect::<Vec<_>>()
    };
    let (_, python) = seen_then!(&home, &["changes"], &Side::Python, read);
    let python: Vec<Vec<u8>> = python.into_iter().map(String::into_bytes).collect();
    let first = observe(&home, &["changes"], &Side::Native);
    assert_eq!(first.code, Some(0));
    assert_eq!(first.stdout.matches("today's plan rebuilt").count(), 3);
    assert_eq!(sealed_replan_records(&home), python);
    let metrics = String::from_utf8(python[2].clone()).unwrap();
    assert_eq!(metrics.matches("promo_coverage").count(), 3);
    for event in ["work.promo", "day.plan"] {
        assert_eq!(
            first
                .events
                .iter()
                .filter(|row| row.contains(event))
                .count(),
            3
        );
    }
    // No plaintext copy of any private record outside `out/` and `logs/`.
    let mut seen = Vec::new();
    common::walk(&home.data, &home.data, &mut seen);
    for line in &seen {
        let rel = line.split(' ').next().unwrap();
        if rel.starts_with("out/") || rel.ends_with(".lock") {
            continue;
        }
        let raw = std::fs::read(home.data.join(rel)).unwrap();
        assert!(
            raw.starts_with(careerbrew_vault::MAGIC),
            "{rel} is plaintext"
        );
    }
    // Each record is written once per change, and a repeat writes nothing.
    let trace = home._dir.path().join("writes");
    common::with_env(
        &mut home,
        "CAREERBREW_RUST13_WRITE_TRACE",
        trace.to_str().unwrap(),
    );
    let first = observe(&home, &["changes"], &Side::Native);
    let writes = std::fs::read_to_string(&trace).unwrap();
    let count = |end: &str| writes.lines().filter(|path| path.ends_with(end)).count();
    assert_eq!(count("/changes/snapshot.json"), 1, "{writes}");
    assert_eq!(count("/metrics.jsonl"), 3, "{writes}");
    assert_eq!(count("/day/plan-2026-11-20.json"), 1, "{writes}");
    assert_eq!(count("/changes/events.jsonl"), 1, "{writes}");
    assert_eq!(writes.lines().count(), 6, "{writes}");
    let again = common::observe_current(&home, &["changes"], &Side::Native);
    assert_eq!(again.code, Some(0));
    assert!(again.stdout.starts_with("no changes"));
    assert_eq!(again.files, first.files);
    assert_eq!(std::fs::read_to_string(&trace).unwrap(), writes);
}

/// A terms file no longer sends a sealed replan to Python: the output is
/// redacted natively.
#[test]
fn changes_ladder_replan_sealed_with_terms_matches_python() {
    strict(NOW);
    let home = sealed_replan_home(
        &[LADDER, ("sensitive-terms.txt", "rebuilt\n")],
        &["ladders/synthetic.yaml"],
    );
    assert_same(&home, &["changes"], true, "sealed ladder replan with terms");
    let native = observe(&home, &["changes"], &Side::Native);
    assert!(native.stdout.contains("[REDACTED]"), "{}", native.stdout);
}

/// A sealed home with an input the native planner cannot read the way
/// Python does refuses before any write.
#[test]
fn changes_ladder_replan_sealed_refuses_before_writing() {
    strict(NOW);
    const FILES: &[(&str, &str)] = &[LADDER, ("metrics.jsonl", "[1]\n")];
    let home = sealed_replan_home(FILES, &["ladders/synthetic.yaml", "metrics.jsonl"]);
    let data = home._dir.path().join("snap/data");
    let mut before = Vec::new();
    common::walk(&data, &data, &mut before);
    before.sort();
    let native = observe(&home, &["changes"], &Side::Native);
    assert_eq!(native.code, Some(64));
    assert!(native.stdout.is_empty() && native.events.is_empty());
    assert_eq!(native.files, before);
}

/// A lost key with sealed data refuses before any write and before any read
/// can create a new key.
#[test]
fn changes_ladder_replan_sealed_refuses_without_the_key() {
    strict(NOW);
    let home = sealed_replan_home(SEALED_REPLAN, &SEALED_FIXTURES);
    let snap = home._dir.path().join("snap");
    std::fs::remove_file(snap.join("home/backup.key")).unwrap();
    let data = snap.join("data");
    let mut before = Vec::new();
    common::walk(&data, &data, &mut before);
    before.sort();
    let native = observe(&home, &["changes"], &Side::Native);
    assert_eq!(native.code, Some(64));
    assert!(native.stdout.is_empty() && native.events.is_empty());
    assert_eq!(native.files, before);
    assert!(!std::path::Path::new(&home.key).exists());
}

/// A hand-written plugin: company files under both names Python reads, and
/// terms that `checklist` and `peer status` print.
const DEMO_PLUGIN: &[(&str, &str)] = &[
    PLAIN,
    (
        "plugins.lock.json",
        r#"{"plugins":{"demo":{"name":"demo","version":"1","origin":"plugin:demo"}}}"#,
    ),
    (
        "plugins/demo/careerbrew-plugin.yaml",
        "name: demo\nversion: '1'\nsensitive_terms: terms.txt\nprovides:\n  knowledge: ['companies/*.yaml', 'company-*.yaml']\n",
    ),
    ("plugins/demo/terms.txt", "watcher\nfounder\n"),
    (
        "plugins/demo/companies/synthfolder.yaml",
        "loop:\n  - {step: screen}\nremote_policy: {kind: remote}\n",
    ),
    (
        "plugins/demo/company-synth.yaml",
        "id: SynthNamed\nloop:\n  - {step: onsite}\n",
    ),
];

/// Give both programs the same lessons and no Git history.
fn pin_peer_root(home: &mut Home) {
    let root = home._dir.path().join("peer-root");
    for (skill, lesson) in [
        ("careerbrew-indie", "- [L-indie-1] Keep sessions short\n"),
        ("careerbrew-work-day", "- [L-work-1] Check the result\n"),
    ] {
        let dir = root.join("skills").join(skill);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("LESSONS.md"), lesson).unwrap();
    }
    common::with_env(home, "CAREERBREW_PEER_ROOT", root.to_str().unwrap());
    home.oracle_inputs.push(root);
    common::fake_tools(home, &[("git", "exit 1")]);
}

fn peer_trial_home(setup: &Setup) -> Home {
    // Work history here is plaintext even when the trial record is sealed.
    let mut home = oracle::prepare_setup(setup);
    pin_peer_root(&mut home);
    home
}

/// Two open trials that ran long enough: one tries a peer lesson.
const RAN: (&str, &str) = (
    "peer/experiments.jsonl",
    "{\"baseline\": 1.5, \"change\": \"batch the merges\", \"closed\": \"\", \"id\": \"x-indie-1\", \"lesson\": \"L-work-1\", \"metric\": \"outcomes_per_week\", \"side\": \"indie\", \"started\": \"2026-11-01T09:00:00+00:00\", \"value\": null, \"verdict\": \"\"}\n{\"baseline\": 0.5, \"change\": \"check the gate first, tri\u{e9}\", \"closed\": \"\", \"id\": \"x-work-1\", \"lesson\": \"\", \"metric\": \"step_fail_rate\", \"side\": \"work\", \"started\": \"2026-11-10T09:00:00+00:00\", \"value\": null, \"verdict\": \"\"}\n",
);

/// Four step runs, one failed, one blocked.
const STEPS: (&str, &str) = (
    "day/work-history.json",
    "{\"days\": {\"2026-11-19\": {\"a\": {\"status\": \"done\", \"seconds\": 90}, \"b\": {\"status\": \"failed\"}}, \"2026-11-12\": {\"a\": {\"status\": \"done\", \"seconds\": 200}, \"b\": {\"status\": \"blocked\"}}}}",
);

#[test]
fn peer_trials_start_and_close_as_python_does() {
    strict(NOW);
    let zone = ("settings.yaml", "timezone: Etc/UTC\n");
    let start = |side: &'static str, metric: &'static str, change: &'static str| {
        [
            "peer",
            "experiment",
            "--side",
            side,
            "--metric",
            metric,
            "--start",
            change,
        ]
    };
    for (id, plain) in [("peer-start", true), ("peer-start-sealed", false)] {
        let mut files = vec![zone, STEPS];
        if plain {
            files.push((".plaintext", ""));
        }
        let home = peer_trial_home(&Setup {
            id,
            cli: &[],
            files: Box::leak(files.into_boxed_slice()),
        });
        for (side, metric) in [
            ("work", "step_fail_rate"),
            ("work", "step_blocked_rate"),
            ("work", "step_minutes"),
            ("indie", "hours_per_outcome"),
            ("indie", "outcomes_per_week"),
        ] {
            let args = start(side, metric, "  try the   batch order ");
            assert_same(&home, &args, true, id);
            let mut json = args.to_vec();
            json.extend(["--lesson", "L-nobody-1", "--json"]);
            assert_same(&home, &json, true, id);
        }
        for lesson in ["L-indie-1", "L-indie-1] more", "L-indie 1", "L-indie-"] {
            let mut args = start("work", "step_minutes", "try the batch order").to_vec();
            args.extend(["--lesson", lesson, "--json"]);
            assert_same(&home, &args, true, id);
        }
    }
    for (id, plain) in [("peer-close", true), ("peer-close-sealed", false)] {
        let mut files = vec![zone, STEPS, RAN];
        if plain {
            files.push((".plaintext", ""));
        }
        let home = peer_trial_home(&Setup {
            id,
            cli: &[],
            files: Box::leak(files.into_boxed_slice()),
        });
        for side in ["indie", "work"] {
            let args = ["peer", "experiment", "--side", side, "--close"];
            assert_same(&home, &args, true, id);
            let json = ["peer", "experiment", "--side", side, "--close", "--json"];
            assert_same(&home, &json, true, id);
        }
    }
}

#[test]
fn plugin_company_files_and_printed_terms_match_python() {
    strict(NOW);
    let mut h = prepare_setup(&Setup {
        id: "plugin-demo",
        cli: &[],
        files: DEMO_PLUGIN,
    });
    pin_peer_root(&mut h);
    assert_same(&h, &["changes"], true, "plugin company files");
    let snapshot = std::fs::read_to_string(h.data.join("changes/snapshot.json")).unwrap();
    for id in ["synthfolder", "synthnamed"] {
        assert!(snapshot.contains(id), "{id} is not hashed: {snapshot}");
    }
    for (args, term) in [
        (&["checklist"][..], "watcher"),
        (&["peer", "status"][..], "founder"),
    ] {
        let (python, _) = compare_live(&h, args, true, "a printed plugin term");
        assert!(!python.stdout.contains(term), "{term}: {}", python.stdout);
    }
}

#[test]
fn plugin_reads_and_a_changed_plugin_match() {
    strict(NOW);
    let mut h = prepare_setup(&Setup {
        id: "indie-changes-plugin",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-acme"]],
        files: &[PLAIN],
    });
    pin_peer_root(&mut h);
    for args in [
        &["indie", "goal"][..],
        &["indie", "income"],
        &["indie", "bets"],
        &["peer", "experiment"],
        &["peer", "status"],
        &["peer", "status", "--json"],
        &["changes"],
    ] {
        assert_same(&h, args, true, "indie, peer and changes with a plugin");
    }
    // A term that the peer text prints: both sides must hide it.
    let snap = h._dir.path().join("snap/data");
    std::fs::write(snap.join("sensitive-terms.txt"), "founder\n").unwrap();
    assert_same(
        &h,
        &["peer", "status"],
        true,
        "peer text with a hidden word",
    );

    let changed = prepare_setup(&Setup {
        id: "changes-plugin-changed",
        cli: &[
            &["plugin", "add", "tests/fixtures/plugin-acme"],
            &["changes"],
        ],
        files: &[PLAIN],
    });
    assert_same(&changed, &["changes"], true, "unchanged plugin snapshot");
    // Another stored hash for the plugin's ladder: a change. No model is
    // reachable, so both sides write the fixed summary.
    let path = changed._dir.path().join("snap/data/changes/snapshot.json");
    let mut snapshot: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    for hash in snapshot["ladders"].as_object_mut().unwrap().values_mut() {
        *hash = "0000000000000000".into();
    }
    std::fs::write(&path, snapshot.to_string()).unwrap();
    assert_same(&changed, &["changes"], true, "change with a plugin");
}

#[test]
fn changes_serves_a_changed_plugin_and_defers_a_linked_one() {
    strict(NOW);
    let changed = prepare_setup(&Setup {
        id: "plugin-demo-changed",
        cli: &[&["changes"]],
        files: DEMO_PLUGIN,
    });
    let plugin = changed._dir.path().join("snap/data/plugins/demo");
    std::fs::write(plugin.join("note.txt"), "synthetic change\n").unwrap();
    assert_same(&changed, &["changes"], true, "a changed plugin folder");

    let linked = prepare_setup(&Setup {
        id: "plugin-demo-linked",
        cli: &[],
        files: DEMO_PLUGIN,
    });
    let plugin = linked._dir.path().join("snap/data/plugins/demo");
    std::os::unix::fs::symlink("terms.txt", plugin.join("linked.txt")).unwrap();
    common::assert_refused_unwritten(&linked, &["changes"], "a symlink in a plugin folder");
}

const SHARE_ID: (&str, &str) = (
    "metrics-share.json",
    "{\"machine_id\": \"0123456789abcdef\"}\n",
);

const DEMO_LOCK: (&str, &str) = (
    "plugins.lock.json",
    r#"{"plugins":{"demo":{"name":"demo","version":"1","origin":"plugin:demo","installed_at":"2026-11-19T08:00:00+00:00"}}}"#,
);

const DEMO_MANIFEST: (&str, &str) = (
    "plugins/demo/careerbrew-plugin.yaml",
    "name: demo\nversion: '1'\nsensitive_terms: terms.txt\n",
);

/// A plugin adds no outcome data to a fresh home, so the review and the
/// weekly metrics answer as Python does, also when its policy forbids
/// sharing.
#[test]
fn review_and_weekly_metrics_with_a_plugin_match_python() {
    strict(NOW);
    let fresh = prepare_setup(&Setup {
        id: "review-plugin",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-acme"]],
        files: &[PLAIN],
    });
    assert_same(&fresh, &["review"], true, "review fresh with a plugin");
    let weekly = prepare_setup(&Setup {
        id: "weekly-plugin",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-acme"]],
        files: &[PLAIN, SHARE_ID],
    });
    for args in [
        &["metrics", "weekly"][..],
        &["metrics", "weekly", "--dry-run"],
    ] {
        assert_same(&weekly, args, true, "weekly metrics with a plugin");
    }
    let forbidden = prepare_setup(&Setup {
        id: "weekly-plugin-forbids",
        cli: &[],
        files: &[
            PLAIN,
            SHARE_ID,
            ("settings.yaml", "timezone: Etc/UTC\nmetrics_share: true\n"),
            DEMO_LOCK,
            (
                "plugins/demo/careerbrew-plugin.yaml",
                "name: demo\nversion: '1'\npolicy:\n  metrics_share: false\n",
            ),
        ],
    });
    for args in [
        &["metrics", "weekly"][..],
        &["metrics", "weekly", "--dry-run"],
    ] {
        assert_same(&forbidden, args, true, "a plugin forbids sharing");
    }
}

#[test]
fn review_hides_a_plugin_term_in_the_output_and_keeps_it_on_the_page() {
    strict(NOW);
    let h = prepare_setup(&Setup {
        id: "review-plugin-term",
        cli: &[],
        files: &[
            PLAIN,
            DEMO_LOCK,
            DEMO_MANIFEST,
            ("plugins/demo/terms.txt", "metric\n"),
        ],
    });
    assert_same(&h, &["review"], true, "review with a plugin term");
    let native = observe(&h, &["review"], &Side::Native);
    let read = |name: &str| std::fs::read_to_string(h.data.join("out/reports").join(name)).unwrap();
    for text in [&native.stdout, &read("latest.json")] {
        assert!(text.contains("[REDACTED]"), "nothing hidden: {text}");
        assert!(!text.contains("outcome metric"), "the term shows: {text}");
    }
    assert!(read("latest.html").contains("outcome metric"));
}

#[test]
fn weekly_metrics_hide_a_plugin_term_in_the_note() {
    strict(NOW);
    let h = prepare_setup(&Setup {
        id: "weekly-plugin-term",
        cli: &[],
        files: &[
            PLAIN,
            SHARE_ID,
            DEMO_LOCK,
            DEMO_MANIFEST,
            ("plugins/demo/terms.txt", "nothing\n"),
        ],
    });
    for args in [
        &["metrics", "weekly"][..],
        &["metrics", "weekly", "--dry-run"],
    ] {
        assert_same(&h, args, true, "a plugin term in the note");
    }
}

/// A review that cannot be measured leaves `keep_share` out, as Python's
/// `except` does; the report is still written.
#[test]
fn weekly_metrics_skip_a_review_that_cannot_be_measured() {
    strict(NOW);
    let h = prepare_setup(&Setup {
        id: "weekly-bad-review",
        cli: &[],
        files: &[
            PLAIN,
            SHARE_ID,
            (
                "tutor/attempts.jsonl",
                "{\"item\": \"a\", \"score\": 1, \"at\": \"x\"}\n",
            ),
        ],
    });
    assert_same(
        &h,
        &["metrics", "weekly", "--dry-run"],
        true,
        "weekly metrics without a review",
    );
}

/// The plugin allows sharing, and one evidence row is its own: the review
/// row holds its setup time, and the weekly file is written.
#[test]
fn weekly_metrics_with_plugin_evidence_write_the_same_file() {
    strict(NOW);
    let h = prepare_setup(&Setup {
        id: "weekly-plugin-write",
        cli: &[],
        files: &[
            PLAIN,
            SHARE_ID,
            ("settings.yaml", "timezone: Etc/UTC\nmetrics_share: true\n"),
            DEMO_LOCK,
            ("plugins/demo/careerbrew-plugin.yaml", "name: demo\nversion: '1'\n"),
            (
                "work/evidence.jsonl",
                "{\"title\": \"Synthetic result\", \"at\": \"2026-11-18T10:00:00+00:00\", \"collected_at\": \"2026-11-19T09:00:00+00:00\", \"origin\": \"plugin:demo\"}\n",
            ),
        ],
    });
    assert_same(
        &h,
        &["metrics", "weekly"],
        true,
        "weekly write with a plugin",
    );
    let written = |side: &Side| {
        let read = |seen: &mut Observed| {
            assert_eq!(seen.code, Some(0), "{}", seen.stdout);
            let file = h
                .home
                .join(".local/share/careerbrew/metrics/weekly-2026-W47.json");
            std::fs::read_to_string(file).unwrap()
        };
        seen_then!(&h, &["metrics", "weekly"], side, read).1
    };
    let native = written(&Side::Native);
    assert_eq!(native, written(&Side::Python));
    assert!(native.contains("\"evidence_items\": 1"), "{native}");
    let _ = observe(&h, &["metrics", "weekly"], &Side::Native);
    let row = std::fs::read_to_string(h.data.join("review.jsonl")).unwrap();
    assert!(row.contains("\"plugin_setup_minutes\": 60.0"), "{row}");
}

/// A home with one active bet, `watcher`, which is also a plugin term.
fn indie_term_home(id: &'static str, settings: &'static str) -> Home {
    let files: &'static [(&'static str, &'static str)] = Box::leak(Box::new([
        ("settings.yaml", settings),
        PLAIN,
        DEMO_LOCK,
        DEMO_MANIFEST,
        ("plugins/demo/terms.txt", "watcher\n"),
    ]));
    let mut h = prepare_setup(&Setup {
        id,
        cli: &[],
        files,
    });
    common::fake_tools(
        &mut h,
        &[(
            "git",
            "case \"$3\" in\nremote) echo \"https://example.com/${2##*/}.git\" ;;\nlog) printf '%s\\t%s\\n' 2026-11-19T10:00:00+00:00 'feat: ship it' ;;\n*) exit 1 ;;\nesac",
        )],
    );
    let snap = h._dir.path().join("snap");
    for home in [h.home.clone(), snap.join("home")] {
        std::fs::create_dir_all(home.join("apps/watcher/.git")).unwrap();
    }
    let bets = format!(
        "bets:\n  watcher:\n    state: active\n    path: {}/apps/watcher\n    kind: product\n    hypothesis: h\n    metric: m\n    success: 10\n    pivot: 1\n    measure: echo 1\n",
        h.home.display()
    );
    for data in [h.data.clone(), snap.join("data")] {
        std::fs::create_dir_all(data.join("indie")).unwrap();
        std::fs::write(data.join("indie/bets.yaml"), &bets).unwrap();
    }
    h
}

#[test]
fn indie_run_with_a_plugin_matches_python() {
    strict(NOW);
    let fresh = prepare_setup(&Setup {
        id: "indie-run-plugin",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-acme"]],
        files: &[PLAIN, ("settings.yaml", "timezone: Etc/UTC\n")],
    });
    assert_same(&fresh, &["indie", "run"], true, "indie run with a plugin");

    let page = indie_term_home(
        "indie-run-term-page",
        "timezone: Etc/UTC\nindie_roots: ~/apps\n",
    );
    assert_same(&page, &["indie", "run"], true, "indie page with a term");
    let _ = observe(&page, &["indie", "run"], &Side::Native);
    let latest = std::fs::read_to_string(page.data.join("out/reports/latest.json")).unwrap();
    assert!(latest.contains("[REDACTED]"), "nothing hidden: {latest}");

    let text = indie_term_home(
        "indie-run-term-text",
        "timezone: Etc/UTC\nindie_roots: ~/apps\nrun_pages: false\n",
    );
    assert_same(&text, &["indie", "run"], true, "indie text with a term");
    let native = observe(&text, &["indie", "run"], &Side::Native);
    assert!(
        native.stdout.contains("[REDACTED]"),
        "nothing hidden: {}",
        native.stdout
    );
}

#[test]
fn indie_run_with_a_plugin_refuses_on_a_corporate_machine() {
    strict(NOW);
    let h = prepare_setup(&Setup {
        id: "indie-run-plugin-corporate",
        cli: &[],
        files: &[
            PLAIN,
            DEMO_LOCK,
            DEMO_MANIFEST,
            ("plugins/demo/terms.txt", "watcher\n"),
            ("machine.yaml", "role: corporate\n"),
        ],
    });
    for args in [&["indie", "run"][..], &["indie", "run", "--json"]] {
        // The refusal logs its error event, as Python does, and saves nothing.
        let python = observe(&h, args, &Side::Python);
        let native = observe(&h, args, &Side::Native);
        assert_eq!(native.code, Some(2), "{args:?}");
        assert_eq!(native.stdout, python.stdout, "{args:?}");
        assert!(!h.data.join("indie").exists(), "{args:?} saved a record");
    }
}

#[test]
fn review_prints_story_metrics_with_a_plugin() {
    strict(NOW);
    const SETTINGS: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n");
    const INSTALL: &[&[&str]] = &[&["plugin", "add", "tests/fixtures/plugin-acme"]];
    let fresh = prepare_setup(&Setup {
        id: "review-plugin-empty",
        cli: INSTALL,
        files: &[PLAIN, SETTINGS],
    });
    let check = |home: &Home, must_serve, label: &str| {
        let (result, _) = compare_live(home, &["review"], must_serve, label);
        assert_eq!(result.code, Some(0));
        result.stdout
    };
    // The name a person reads comes before the typed name (#2959).
    let has = |text: &str, status: &str, metric: &str, value: &str| {
        text.lines().any(|line| {
            let words: Vec<_> = line.split_whitespace().collect();
            let typed = format!("[{metric}]");
            let at = words.iter().position(|word| *word == typed);
            words.first() == Some(&status) && at.is_some_and(|at| words.get(at + 1) == Some(&value))
        })
    };
    let empty = check(&fresh, true, "review before the first task");
    for metric in [
        "loops_sourced",
        "prep_score",
        "interview_followup",
        "plugin_setup_minutes",
        "watcher_cpu_ms",
        "suggestion_follow_rate",
        "plan_done_rate",
    ] {
        assert!(has(&empty, "no-data", metric, "None"), "{empty}");
    }

    // Populated homes can still go to Python. Check the shipped console
    // command now and require the same answer when Rust takes over.
    let populated = prepare_setup(&Setup {
        id: "review-plugin-with-plan",
        cli: INSTALL,
        files: &[
            PLAIN, SETTINGS,
            ("work/tasks.yaml", "tasks:\n- id: t001\n  title: one\n  status: done\n  done_at: '2026-11-19T15:00:00+00:00'\n"),
            ("day/suggestions.jsonl", concat!(
                "{\"kind\":\"task\",\"task\":\"t001\",\"at\":\"2026-11-19T14:00:00+00:00\"}\n",
                "{\"plugin\":\"acme\",\"ref\":\"doc-1\",\"at\":\"2026-11-19T14:05:00+00:00\"}\n")),
            ("day/plan-2026-11-19.json", r#"{"schedule":[{"task":"t001"},{"task":"t009"}]}"#),
        ],
    });
    let rows = check(&populated, false, "review after a mixed suggestion log");
    for [status, metric, value] in [
        ["KEEP", "suggestion_follow_rate", "1.0"],
        ["WATCH", "plan_done_rate", "0.5"],
    ] {
        assert!(has(&rows, status, metric, value), "{rows}");
    }
}

/// A replan treats linked outputs as Python does and reads no day file that Python's
/// planner skips (#1995). One run lists every case that differs or is handed
/// over.
#[cfg(unix)]
#[test]
fn changes_replan_reads_linked_outputs_and_odd_day_files_like_python() {
    strict(NOW);
    const TASK: (&str, &str) = (
        "work/tasks.yaml",
        "tasks:\n- id: t001\n  title: Ship the synthetic export\n",
    );
    const ODD: &[(&str, &[(&str, &str)])] = &[
        ("sessions", &[("work/sessions.json", "{}")]),
        ("inbox", &[("day/inbox.json", "{\"items\": [1]}")]),
        ("handoff", &[("day/handoff-2026-11-20.json", "[]")]),
        ("pm-shown", &[("day/pm-shown-2026-11-20.json", "x")]),
        (
            "plan-row",
            &[(
                "day/plan-2026-11-20.json",
                "{\"schedule\": [{\"title\": 1}]}",
            )],
        ),
    ];
    const LINKED: &[&str] = &[
        "changes/snapshot.json",
        "changes/events.jsonl",
        "changes/.events.jsonl.lock",
        "work/.evidence.jsonl.lock",
        "work/evidence.jsonl",
        "out/promo-synthetic-ladder-one.md",
        "day/plan-2026-11-20.json",
        "logs/events.jsonl",
    ];
    let mut wrong = Vec::new();
    let mut check = |name: String, files: Vec<(&'static str, &'static str)>, link: Option<&str>| {
        let mut home = ladder_home(Box::leak(files.into_boxed_slice()));
        common::with_env(&mut home, "CAREERBREW_LLM", "off");
        if let Some(rel) = link {
            let snap = home._dir.path().join("snap");
            let file = snap.join("data").join(rel);
            let kept = snap.join("kept");
            if file.exists() {
                std::fs::rename(&file, &kept).unwrap();
            } else {
                std::fs::write(&kept, if rel.ends_with(".json") { "{}" } else { "" }).unwrap();
            }
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            // Relative: each run works on its own copy of the snapshot.
            let up = "../".repeat(rel.split('/').count());
            std::os::unix::fs::symlink(format!("{up}kept"), &file).unwrap();
        }
        let run = std::panic::AssertUnwindSafe(|| {
            assert_same(&home, &["changes"], true, &name);
            let Some(rel) = link else { return };
            // The file list follows links, so compare the link and its target.
            let after = |side: common::Side| {
                let read = |_: &mut Observed| {
                    let file = home.data.join(rel);
                    let linked = std::fs::symlink_metadata(file).unwrap().is_symlink();
                    let kept = std::fs::read(home.data.parent().unwrap().join("kept")).unwrap();
                    // Each log row holds its own time.
                    let kept = String::from_utf8_lossy(&kept);
                    let kept = if rel == "changes/snapshot.json" {
                        common::before_784_snapshot(&kept)
                    } else {
                        kept.into_owned()
                    };
                    (linked, (rel != "logs/events.jsonl").then_some(kept))
                };
                seen_then!(&home, &["changes"], &side, read).1
            };
            let want = after(common::Side::Python);
            assert_eq!(
                after(common::Side::Native),
                want,
                "{name}: the link and its target"
            );
        });
        if std::panic::catch_unwind(run).is_err() {
            wrong.push(name);
        }
    };
    for tasks in [false, true] {
        let mut base = vec![PLAIN, LADDER];
        if tasks {
            base.push(TASK);
        }
        check(format!("control, tasks {tasks}"), base.clone(), None);
        for (name, odd) in ODD {
            let mut files = base.clone();
            files.extend_from_slice(odd);
            if *name == "plan-row" {
                // A numeric title on a row with no task id is not a saved
                // planner output, even when an empty plan would overwrite it.
                let mut home = ladder_home(Box::leak(files.into_boxed_slice()));
                common::with_env(&mut home, "CAREERBREW_LLM", "off");
                common::restore(&home);
                common::assert_damage(
                    &home,
                    &["changes"],
                    "error: day/plan-2026-11-20.json, item 1, key title: invalid title (fix: restore it from a backup). Nothing was changed.",
                );
                std::fs::write(home.data.join(odd[0].0), r#"{"schedule":[]}"#).unwrap();
                assert_eq!(
                    observe_current(&home, &["changes"], &Side::Native).code,
                    Some(0)
                );
                continue;
            }
            check(format!("{name}, tasks {tasks}"), files, None);
        }
        for rel in LINKED {
            check(
                format!("linked {rel}, tasks {tasks}"),
                base.clone(),
                Some(rel),
            );
        }
    }
    assert!(wrong.is_empty(), "differ or handed over: {wrong:#?}");
}
