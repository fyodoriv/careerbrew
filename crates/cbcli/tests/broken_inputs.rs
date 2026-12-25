//! Live Python and Rust on damaged copies of each input file (#2073).
//! One test per command, so nextest runs the commands side by side.
//! A known difference is a row of `broken_inputs/known.csv` with its issue.
mod common;
#[path = "common/damage.rs"]
mod damage;
#[path = "python_need/home.rs"]
mod home;
#[path = "python_need/used.rs"]
mod used;

use common::Home;
use damage::{Case, Difference};

const NOW: &str = "2026-12-03T10:00:00";

/// The commands, each in the used home. Add a command here when its used-home
/// row in `config/handover-ledger.csv` turns `done`.
const CASES: &[Case] = &[
    Case {
        command: "signals",
        args: &["signals"],
    },
    Case {
        command: "work.feed.pull",
        args: &["work", "feed", "pull"],
    },
    Case {
        command: "cards.grade",
        args: &["cards", "grade", "mine-085dc80f98", "good"],
    },
    Case {
        command: "cards.review",
        args: &["cards", "review", "--count", "3"],
    },
    Case {
        command: "draft.fit",
        args: &[
            "draft",
            "fit",
            "--thread",
            "{home}/thread.json",
            "--draft",
            "{home}/draft.txt",
        ],
    },
    Case {
        command: "learn.list",
        args: &["learn", "list"],
    },
    Case {
        command: "work.feed.transcript",
        args: &["work", "feed", "transcript", "{home}/session.jsonl"],
    },
    Case {
        command: "work.live.status",
        args: &["work", "live", "status"],
    },
    Case {
        command: "work.proofs.save",
        args: &["work", "proofs", "save", "--file", "{home}/proofs.json"],
    },
];

/// The files the arguments name, written into the home folder.
const INPUTS: &[(&str, &str)] = &[
    (
        "thread.json",
        r#"{"messages": [{"ts": "1", "text": "Could you rename the flag?", "mine": false}]}"#,
    ),
    ("draft.txt", "Could you rename it before we merge?\n"),
    (
        "session.jsonl",
        include_str!("../../../tests/fixtures/transcripts/feed-cycle.jsonl"),
    ),
    (
        "proofs.json",
        r#"[{"claim":"Built a test suite!","project":"Sample","date":"2026-11-19","status":"merged","role":"led","verdict":"pass","round":2}]"#,
    ),
];

fn used_home() -> Home {
    let mut h = home::snapshot(false);
    used::fill(&h);
    for (name, text) in INPUTS {
        std::fs::write(h.home.join(name), text).unwrap();
    }
    common::with_env(&mut h, "TZ", "America/New_York");
    // The rows of `init` would count as a write of every command.
    let _ = std::fs::remove_file(h.data.join("logs/events.jsonl"));
    let live = h.home.parent().unwrap();
    let snap = live.with_file_name("snap");
    std::fs::remove_dir_all(&snap).unwrap();
    common::copy_tree(live, &snap);
    h
}

/// `command,file,damage,issue` rows. A `*` damage covers every damage of
/// the file.
const KNOWN: &str = include_str!("broken_inputs/known.csv");

fn covers(row: &str, found: &Difference) -> bool {
    let mut fields = row.splitn(4, ',');
    fields.next() == Some(found.command)
        && fields.next() == Some(found.file.as_str())
        && fields.next().is_some_and(|d| d == "*" || d == found.damage)
}

fn check(command: &str) {
    common::strict(NOW);
    let case = CASES.iter().find(|c| c.command == command).unwrap();
    let started = std::time::Instant::now();
    let (cases, found) = damage::run(case, 2, &used_home);
    println!(
        "{command}: {cases} damaged copies, {} differences, {:.0}s",
        found.len(),
        started.elapsed().as_secs_f64()
    );
    let known: Vec<&str> = KNOWN
        .lines()
        .skip(1)
        .filter(|row| row.split(',').next() == Some(command))
        .collect();
    let new: Vec<String> = found
        .iter()
        .filter(|d| !known.iter().any(|row| covers(row, d)))
        .map(Difference::row)
        .collect();
    let gone: Vec<&&str> = known
        .iter()
        .filter(|row| !found.iter().any(|d| covers(row, d)))
        .collect();
    assert!(
        new.is_empty(),
        "new differences on damaged files:\n\
         | command | file | damage | Python | Rust |\n|---|---|---|---|---|\n{}",
        new.join("\n")
    );
    assert!(gone.is_empty(), "remove these known.csv rows: {gone:?}");
}

macro_rules! commands {
    ($($test:ident: $command:literal,)*) => {
        $(
            #[test]
            fn $test() {
                check($command);
            }
        )*
        const TESTED: &[&str] = &[$($command),*];
    };
}

commands! {
    signals: "signals",
    work_feed_pull: "work.feed.pull",
    cards_grade: "cards.grade",
    cards_review: "cards.review",
    draft_fit: "draft.fit",
    learn_list: "learn.list",
    work_feed_transcript: "work.feed.transcript",
    work_live_status: "work.live.status",
    work_proofs_save: "work.proofs.save",
}

#[test]
fn every_done_used_home_row_is_covered() {
    let ledger =
        std::fs::read_to_string(common::repo().join("config/handover-ledger.csv")).unwrap();
    let listed: Vec<&str> = CASES.iter().map(|c| c.command).collect();
    assert_eq!(listed, TESTED, "a command of CASES has no test");
    let done: Vec<&str> = ledger
        .lines()
        .filter(|row| row.contains("(census home used)") && row.contains(",done,"))
        .flat_map(|row| row.split(',').next().unwrap().split(';'))
        .collect();
    assert!(!done.is_empty());
    for command in done {
        assert!(
            listed.contains(&command),
            "add {command} to CASES in crates/cbcli/tests/broken_inputs.rs"
        );
    }
}
