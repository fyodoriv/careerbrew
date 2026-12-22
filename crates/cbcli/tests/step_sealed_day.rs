//! `day` commands in an encrypted home as `careerbrew init` leaves it:
//! empty source lists and the default settings.
mod common;
#[path = "common/oracle.rs"]
mod oracle;

use common::{strict, Home, Setup};
use std::fs;

const NOW: &str = "2026-11-20T09:00:00";
const WORK: &str = "day/work-2026-11-20.json";
const PLAN: &str = "day/plan-2026-11-20.json";
const QUESTIONS: &str = r#"{"day":"2026-11-20","handled":{},"rows":[],"questions":[{"id":"q1","step":"/careerbrew","text":"is the page up?","recheck":"https://example.com/x","createdAt":"2026-11-20T08:00:00+00:00"}]}"#;

const CASES: &[(&[&str], &str)] = &[
    (&["day", "check"], WORK),
    (&["day", "check", "--json"], WORK),
    (
        &["day", "update", "/careerbrew", "--status", "running"],
        WORK,
    ),
    (&["day", "next"], PLAN),
    (&["day", "question", "add", "/careerbrew", "q"], WORK),
    (
        &[
            "day",
            "question",
            "add",
            "/careerbrew",
            "approve the synthetic banner colour",
            "--recheck",
            "https://example.org/banner",
        ],
        WORK,
    ),
    (&["day", "question", "recheck"], WORK),
    (&["day", "question", "recheck", "--json"], WORK),
    (
        &[
            "day",
            "question",
            "stamp",
            "q1",
            "--evidence",
            "https://example.com/e",
        ],
        WORK,
    ),
    (&["day", "question", "check-text", "is the page up?"], WORK),
];

/// The files `careerbrew init` writes, sealed as it seals them.
/// The planner, and a second ask with a recheck, hand a seeded day to
/// Python: those cases seed none.
fn home(day_file: bool) -> Home {
    let h = oracle::prepare_setup(&Setup {
        id: "sealed-day",
        cli: &[],
        files: &[(
            "settings.yaml",
            "timezone: Etc/UTC\nladder: generic-swe\ntarget_level: senior\nbackup_targets: [~/Backups/careerbrew]\n",
        )],
    });
    let snap = h._dir.path().join("snap");
    let root = snap.join("data");
    let key = careerbrew_vault::synthetic::key_for_data(&root, &snap.join("home/backup.key"), true)
        .unwrap();
    for (file, text) in [
        ("day/calendars.yaml", "calendars: []\n"),
        ("mail.yaml", "accounts: []\n"),
        ("work/sources.yaml", "sources: []\n"),
        (
            if day_file { WORK } else { "day/calendars.yaml" },
            if day_file {
                QUESTIONS
            } else {
                "calendars: []\n"
            },
        ),
    ] {
        let path = root.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, careerbrew_vault::seal(&key, text.as_bytes()).unwrap()).unwrap();
    }
    h
}

#[test]
fn day_commands_match_python_in_an_init_home() {
    strict(NOW);
    for &(args, file) in CASES {
        oracle::assert_same(
            &home(file == WORK && !args.contains(&"--recheck")),
            args,
            true,
            file,
        );
    }
}
