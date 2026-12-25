//! A byte-order mark at the start of a saved work file (#2175).
//!
//! PyYAML drops one mark, so one mark changes no answer. With two it stops,
//! or reads the second mark into the first key. The native reader then hands
//! over before the first write.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
use oracle::assert_same;
#[path = "common/seed.rs"]
pub mod seed;
use seed::prepare_setup;

use common::*;

const NOW: &str = "2026-11-20T09:00:00";

/// Two open promises, as `store.write_yaml` saves them.
macro_rules! ledger {
    () => {
        "projects:\n  promise-aaaa1111:\n    incarnation_id: '00000000000000000000000000000000'\n    created_at: '2026-11-19T10:00:00+00:00'\n    memory: ''\n    stale_after_days: 14\n    sources:\n    - kind: url\n      ref: https://example.com/t/1\n      checked_at: null\n      status: ''\n      reference: true\n    tasks: []\n    kind: promise\n    title: Send the synthetic report\n    promise:\n      event: ''\n      to: Sam\n      due: '2026-11-21'\n      made_at: '2026-11-19T10:00:00+00:00'\n      steps: {}\n"
    };
}

macro_rules! tasks {
    () => {
        "tasks:\n- id: t1\n  title: Write the synthetic plan\n  status: todo\n  created_at: '2026-11-19T10:00:00+00:00'\n"
    };
}

const LEDGER_ONE: Setup = Setup {
    id: "ledger-one-mark",
    cli: &[],
    files: &[
        (".plaintext", ""),
        ("work/projects.yaml", concat!("\u{feff}", ledger!())),
        ("work/tasks.yaml", tasks!()),
    ],
};

const TASKS_ONE: Setup = Setup {
    id: "tasks-one-mark",
    cli: &[],
    files: &[
        (".plaintext", ""),
        ("work/projects.yaml", ledger!()),
        ("work/tasks.yaml", concat!("\u{feff}", tasks!())),
    ],
};

const LEDGER_TWO: Setup = Setup {
    id: "ledger-two-marks",
    cli: &[],
    files: &[
        (".plaintext", ""),
        ("work/projects.yaml", concat!("\u{feff}\u{feff}", ledger!())),
        ("work/tasks.yaml", tasks!()),
    ],
};

const TASKS_TWO: Setup = Setup {
    id: "tasks-two-marks",
    cli: &[],
    files: &[
        (".plaintext", ""),
        ("work/projects.yaml", ledger!()),
        ("work/tasks.yaml", concat!("\u{feff}\u{feff}", tasks!())),
    ],
};

/// The promise, handoff, project list and day commands.
const READS: &[&[&str]] = &[
    &["work", "promise", "list"],
    &["day", "handoff", "show"],
    &["work", "project", "list"],
    &["day", "next"],
    &["day", "plan"],
    &["day", "log"],
];

#[test]
fn one_mark_on_the_project_ledger_matches_python() {
    strict(NOW);
    let home = prepare_setup(&LEDGER_ONE);
    for args in READS {
        assert_same(&home, args, true, "one mark on projects.yaml");
    }
}

#[test]
fn one_mark_on_the_task_list_matches_python() {
    strict(NOW);
    let home = prepare_setup(&TASKS_ONE);
    for args in [
        &["day", "next"][..],
        &["day", "plan"],
        &["day", "log"],
        &["day", "end"],
    ] {
        assert_same(&home, args, true, "one mark on tasks.yaml");
    }
}

/// Exit 64 with no output, no event and no changed file.
fn hands_over(setup: &Setup, cases: &[&[&str]]) {
    strict(NOW);
    let home = prepare_setup(setup);
    let saved = observe(&home, &["--version"], &Side::Native).files;
    for args in cases {
        let seen = observe(&home, args, &Side::Native);
        assert_eq!(seen.code, Some(64), "{}: {args:?}", setup.id);
        assert_eq!(seen.stdout, "", "{}: {args:?}", setup.id);
        assert!(seen.events.is_empty(), "{}: {args:?}", setup.id);
        assert_eq!(seen.files, saved, "{}: {args:?} wrote", setup.id);
    }
}

#[test]
fn two_marks_on_the_project_ledger_hand_over_before_a_write() {
    hands_over(&LEDGER_TWO, READS);
    hands_over(
        &LEDGER_TWO,
        &[
            &["work", "promise", "done", "promise-aaaa1111"],
            &["work", "project", "add", "other"],
            &["day", "end"],
        ],
    );
}

#[test]
fn two_marks_on_the_task_list_hand_over_before_a_write() {
    hands_over(
        &TASKS_TWO,
        &[
            &["day", "next"],
            &["day", "plan"],
            &["day", "log"],
            &["day", "end"],
        ],
    );
}
