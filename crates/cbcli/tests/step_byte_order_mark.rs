//! A byte-order mark at the start of a saved work file (#2175).
//!
//! PyYAML drops one mark, so one mark changes no answer. With two, what
//! PyYAML does depends on its loader and on the shape of the text. The native
//! command then hands over before the first write.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
#[path = "common/seed.rs"]
pub mod seed;
use seed::prepare_setup;

use common::*;

const NOW: &str = "2026-11-20T09:00:00";

/// The native answer, files and events are those of the recorded Python run.
/// The pinned console script is left out: it logs a hand-over for `day log`.
/// The work record of `day end` is left out too: it holds the minute of the
/// real clock.
fn same_as_python(home: &Home, args: &[&str], label: &str) {
    let mut want = oracle::control(home, args);
    let mut seen = observe(home, args, &Side::Native);
    for files in [&mut want.files, &mut seen.files] {
        files.retain(|file| !file.starts_with("day/work-"));
    }
    assert_eq!(seen, want, "{label}: {args:?}");
}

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
        same_as_python(&home, args, "one mark on projects.yaml");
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
        same_as_python(&home, args, "one mark on tasks.yaml");
    }
}

/// The data files. A command may make an empty lock file before it reads.
fn records(mut files: Vec<String>) -> Vec<String> {
    files.retain(|file| !file.split(' ').next().unwrap_or("").ends_with(".lock"));
    files
}

/// Exit 64 with no output, no event and no changed data file.
fn hands_over(setup: &Setup, cases: &[&[&str]]) {
    strict(NOW);
    hands_over_in(&prepare_setup(setup), setup.id, cases);
}

/// `hands_over` in a prepared home, at the clock of the caller.
fn hands_over_in(home: &Home, id: &str, cases: &[&[&str]]) {
    let saved = records(observe(home, &["--version"], &Side::Native).files);
    for args in cases {
        let seen = observe(home, args, &Side::Native);
        assert_eq!(seen.code, Some(64), "{id}: {args:?}");
        assert_eq!(seen.stdout, "", "{id}: {args:?}");
        assert!(seen.events.is_empty(), "{id}: {args:?}");
        assert_eq!(records(seen.files), saved, "{id}: {args:?} wrote");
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

/// Callers that had their own words for a file they could not read.
macro_rules! marked {
    ($id:literal, $file:literal, $text:literal) => {
        Setup {
            id: $id,
            cli: &[],
            files: &[
                (".plaintext", ""),
                ($file, concat!("\u{feff}\u{feff}", $text)),
            ],
        }
    };
}

#[test]
fn two_marks_do_not_refuse_the_corporate_switch() {
    let goals = marked!("marked-goals", "goals.yaml", "queue: []\n");
    hands_over(&goals, &[&["machine", "set", "corporate"]]);
}

/// These commands stop on a damaged goals file with a line that names it. A
/// file with two marks is not damaged: PyYAML may read it.
#[test]
fn two_marks_on_the_goals_hand_over_the_day_commands() {
    let goals = marked!("marked-day-goals", "goals.yaml", "queue: []\n");
    hands_over(
        &goals,
        &[
            &["day", "start"],
            &["day", "run"],
            &["day", "next"],
            &["day", "plan"],
            &["day", "log"],
            &["day", "end"],
        ],
    );
}

/// After work hours `day next` reads only the projects, and printed its hours
/// line over goals the native command could not read. PyYAML may read them,
/// with a meeting later that evening.
#[test]
fn two_marks_on_the_goals_hand_over_day_next_after_work() {
    strict("2026-11-20T19:00:00");
    let goals = marked!("marked-evening-goals", "goals.yaml", "queue: []\n");
    hands_over_in(&prepare_setup(&goals), goals.id, &[&["day", "next"]]);

    let later = Setup {
        id: "marked-evening-meeting",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("goals.yaml", "\u{feff}\u{feff}queue: []\n"),
            (
                "day/calendars.yaml",
                "calendars: [{kind: ics, path: ~/sample.ics}]\n",
            ),
        ],
    };
    let home = prepare_setup(&later);
    std::fs::write(
        home.home.join("sample.ics"),
        "BEGIN:VCALENDAR\nVERSION:2.0\nPRODID:synthetic\nBEGIN:VEVENT\nUID:m1\n\
         SUMMARY:Sample sync\nDTSTART:20261120T200000Z\nDTEND:20261120T203000Z\n\
         END:VEVENT\nEND:VCALENDAR\n",
    )
    .unwrap();
    hands_over_in(&home, later.id, &[&["day", "next"]]);
}

#[test]
fn two_marks_do_not_refuse_a_new_story() {
    let stories = marked!("marked-stories", "prep/stories.yaml", "stories: []\n");
    hands_over(&stories, &[&["prep", "story", "Synthetic"]]);
}

#[test]
fn two_marks_do_not_call_the_own_offers_invalid() {
    let offers = marked!("marked-offers", "jobs/market.yaml", "as_of: '2026-11-01'\n");
    hands_over(&offers, &[&["jobs", "market"]]);
}

#[test]
fn two_marks_do_not_call_the_task_list_damaged() {
    let list = marked!(
        "marked-tasks",
        "work/tasks.yaml",
        "tasks:\n  - {id: t1, title: Write the synthetic plan, status: todo}\n"
    );
    hands_over(&list, &[&["work", "task-set", "t1", "--impact", "3"]]);
}

#[test]
fn two_marks_do_not_stop_the_list_of_keys() {
    let settings = marked!(
        "marked-settings",
        "settings.yaml",
        "timezone: Europe/Paris\n"
    );
    hands_over(&settings, &[&["data", "show", "settings.yaml", "--keys"]]);
}

/// `data edit` needs a terminal, and other refusals name it as the fix.
#[test]
fn two_marks_do_not_throw_away_an_edit() {
    strict(NOW);
    let mut home = prepare_setup(&LEDGER_TWO);
    home.env.push(("EDITOR".into(), "true".into()));
    let saved = records(observe(&home, &["--version"], &Side::Native).files);
    let seen = native_terminal(&home, &["data", "edit", "work/projects.yaml"]);
    assert_eq!(seen.code, Some(64), "{}", seen.stdout);
    assert_eq!(records(seen.files), saved, "data edit wrote");
}

/// The time zone check before every `notify` command reads the settings and
/// hands over. This case keeps it so.
#[test]
fn two_marks_do_not_refuse_a_notification_action() {
    let settings = marked!("marked-notify", "settings.yaml", "timezone: Europe/Paris\n");
    hands_over(&settings, &[&["notify", "act", "n1", "read"]]);
}

#[test]
fn two_marks_on_the_agentbrew_registry_hand_over_a_connector_repair() {
    strict(NOW);
    let home = prepare_setup(&TASKS_ONE);
    let folder = home.home.join(".config/agentbrew");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        folder.join("state.yaml"),
        "\u{feff}\u{feff}mcpServers: []\n",
    )
    .unwrap();
    let seen = observe_current(&home, &["day", "start", "--fix", "--yes"], &Side::Native);
    assert_eq!(seen.code, Some(64), "{}", seen.stdout);
    assert_eq!(seen.stdout, "");
}
