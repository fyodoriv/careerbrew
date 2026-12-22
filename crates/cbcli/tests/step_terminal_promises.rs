//! Live PTY comparisons until the hosted recorder saves these answers.
mod common;
#[path = "common/terminal_writes.rs"]
mod terminal_writes;
use common::{prepare_setup, strict, Setup, Side};

const NOW: &str = "2026-11-20T09:00:00+00:00";
const HOME: Setup = Setup {
    id: "tty-promises",
    cli: &[],
    files: &[
        (".plaintext", ""),
        ("settings.yaml", "timezone: Etc/UTC\n"),
        ("sensitive-terms.txt", "quillstone\n"),
        ("work/projects.yaml", "projects:\n  promise-quillstone:\n    kind: promise\n    title: Synthetic task\n    promise:\n      steps: {}\n"),
    ],
};
const WRITES: &[&[&str]] = &[
    &["work", "promise", "done", "promise-quillstone"],
    &["work", "promise", "dropped", "promise-quillstone"],
    &[
        "work",
        "promise",
        "step",
        "promise-quillstone",
        "research",
        "checked the sample",
    ],
];

#[test]
fn promise_writes_match_python_and_redact_the_name() {
    strict(NOW);
    let home = prepare_setup(&HOME);
    for args in WRITES {
        common::assert_same_tty(&home, args, args[2]);
        let result = common::observe_tty(&home, args, &Side::Native);
        assert_eq!(result.code, Some(0));
        assert!(result.stdout.contains("[REDACTED]"));
        assert!(!result.stdout.contains("quillstone"));
        assert!(!result.events.is_empty());
        let mut missing = args.to_vec();
        missing[3] = "promise-missing";
        common::assert_same_tty(&home, &missing, "unknown promise");
    }
}

#[test]
fn terminal_refusals_leave_projects_and_locks_untouched() {
    strict(NOW);
    terminal_writes::check_refusals(&HOME, WRITES);
}

#[test]
fn a_corporate_terminal_keeps_the_same_confirmation() {
    strict(NOW);
    let home = prepare_setup(&HOME);
    std::fs::write(
        home._dir.path().join("snap/data/machine.yaml"),
        "role: corporate\n",
    )
    .unwrap();
    for args in WRITES {
        common::assert_same_tty(&home, args, "corporate promise");
    }
}
