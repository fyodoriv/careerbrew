//! `day run` on the owner's terminal: the text form with each row's summary
//! and the unredacted `--json`, compared with the recorded answers of the
//! Python CLI under a pseudo-terminal.
mod common;
#[path = "common/day_home.rs"]
mod day_home;
#[path = "common/oracle.rs"]
mod oracle;
#[path = "common/terminal.rs"]
mod terminal;

use common::*;
use oracle::{prepare_setup, sign_files};
use terminal::assert_same_tty;

const FORMS: [&[&str]; 2] = [&["day", "run", "--json"], &["day", "run"]];

/// Synthetic rows with every text a person can set, and an open question.
const ROWS: &[&[&str]] = &[
    &[
        "day",
        "update",
        "/synth-plain",
        "--status",
        "running",
        "--summary",
        "synthetic summary, caf\u{e9}",
        "--link",
        "https://example.com/synthetic",
    ],
    &[
        "day",
        "update",
        "/synth-browse",
        "--status",
        "blocked",
        "--needs-you",
        "synthetic ask",
    ],
    &[
        "day",
        "question",
        "add",
        "/synth-plain",
        "synthetic question?",
        "--option",
        "a",
        "--option",
        "b",
        "--pick",
        "a",
        "--recheck",
        "true",
    ],
];

const FILES: &[(&str, &str)] = &[
    (".plaintext", ""),
    (
        "settings.yaml",
        "timezone: Etc/UTC\nwork_steps:\n- step: /synth-browse\n  uses: [browser:shared]\n- /synth-plain\n",
    ),
];

#[test]
fn day_run_serves_the_owner_terminal() {
    strict("2026-11-20T09:00:00");
    for (id, cli) in [("day-run-tty-plan", &[][..]), ("day-run-tty-rows", ROWS)] {
        let mut h = prepare_setup(&Setup {
            id,
            cli,
            files: FILES,
        });
        day_home::day_tools(&mut h);
        sign_files(&mut h, &["launcher-bin/careerbrew"]);
        for args in FORMS {
            assert_same_tty(&h, args, id);
        }
    }
}
