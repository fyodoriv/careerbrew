//! The seven commands of the eval cases that the program used to hand over,
//! against recorded Python answers (#2440). The evals run them on an empty
//! home, so each runs there and in a plain one.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
use common::*;

const NOW: &str = "2026-11-30T09:00:00+00:00";

#[test]
fn the_eval_commands_answer_as_python() {
    strict(NOW);
    let extra = "tests/fixtures/standup/extra.json";
    let proof = "tests/fixtures/standup/proof.json";
    let commands: [(&str, &[&str], i32); 9] = [
        ("config", &["config"], 0),
        ("extra", &["work", "standup", "--extra", extra], 2),
        ("proof", &["work", "standup", "--proof", proof], 2),
        (
            "literal token",
            &["connect", "slack", "--ref", "xoxp-literal"],
            2,
        ),
        (
            "non-empty folder",
            &["plugin", "new", "Example Org", "--dir", ".", "--no-prompt"],
            2,
        ),
        (
            "handled kind",
            &["day", "update", "/careerbrew", "--handled", "branch:main"],
            2,
        ),
        (
            "handled space",
            &["day", "update", "/careerbrew", "--handled", "pr:a b"],
            2,
        ),
        (
            // The step check comes before the value check.
            "handled step",
            &["day", "update", "/no-such-step", "--handled", "branch:main"],
            2,
        ),
        (
            "unknown session",
            &[
                "work",
                "agent",
                "event",
                "bot",
                "x",
                "--session",
                "no-such-session",
            ],
            2,
        ),
    ];
    for (id, files) in [
        ("eval-empty", &[][..]),
        (
            "eval-plain",
            &[(".plaintext", ""), ("settings.yaml", "timezone: Etc/UTC\n")][..],
        ),
    ] {
        let mut home = oracle::prepare_setup(&Setup {
            id,
            cli: &[],
            files,
        });
        // The pinned console script names its own, older checkout.
        native_checkout(&mut home);
        for (label, args, code) in commands {
            let (seen, _) = oracle::compare_live(&home, args, true, label);
            assert_eq!(seen.code, Some(code), "{id} {label}: {}", seen.stdout);
        }
    }
}
