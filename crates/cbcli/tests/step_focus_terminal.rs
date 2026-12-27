//! `work focus` on the owner's terminal (#1634): the native binary prints
//! each title and why as live Python does, on synthetic homes. One test:
//! `strict` sets the clock for the whole test binary.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
#[path = "common/terminal.rs"]
mod terminal;
use common::{native_tty_refusal, strict, with_env, Home, Setup};

use oracle::prepare_setup;
use terminal::assert_same_tty;

const FOCUS: &[&str] = &["work", "focus"];

const PLAIN: (&str, &str) = (".plaintext", "");
const SETTINGS: (&str, &str) = (
    "settings.yaml",
    "run_pages: false\ntimezone: UTC\nwork_days: [0, 1, 2, 3, 4, 5, 6]\n",
);
const WEEKDAYS: (&str, &str) = (
    "settings.yaml",
    "run_pages: false\ntimezone: UTC\nwork_start: '08:00'\nwork_end: '13:00'\nwork_days: [0, 1, 2, 3]\n",
);
/// Due today, overdue by one and two days, due soon, later in the month, a
/// large task, stored competencies and one a title gives.
const TASKS: (&str, &str) = (
    "work/tasks.yaml",
    "tasks:
- id: t001
  title: Ship the synthetic billing export
  impact: 5
  estimate_h: 3
  due: '2026-11-30'
  competencies: [delivery, impact]
- id: t002
  title: Write a design doc for the synthetic café cache
  impact: 4
  estimate_h: 2.5
- id: t003
  title: Review the synthetic change
  estimate_h: 0.3333333
  due: '2026-11-29'
- id: t004
  title: Migrate the synthetic queue
  urgency: 1.5
  estimate_h: 7
- id: t005
  title: Tidy the synthetic notes
  impact: 1
  estimate_h: 4
  due: '2026-11-28'
- id: t006
  title: Answer the synthetic survey
  estimate_h: 6
  due: '2026-12-02'
- id: t007
  title: Plan the synthetic offsite
  estimate_h: 6
  due: '2026-12-20'
",
);
const ONE: (&str, &str) = (
    "work/tasks.yaml",
    "tasks:\n- {id: t001, title: Ship the synthetic export, estimate_h: 1}\n",
);
/// Nothing fits the free time, and the task is too big for one day.
const HUGE: (&str, &str) = (
    "work/tasks.yaml",
    "tasks:\n- {id: t001, title: Rebuild the synthetic platform, estimate_h: 40}\n",
);
const RATIOS: (&str, &str) = (
    "metrics.jsonl",
    "{\"metric\": \"estimate_ratio\", \"value\": 2, \"task\": \"t001\"}
{\"metric\": \"estimate_ratio\", \"value\": 1.5, \"task\": \"t002\"}
{\"metric\": \"estimate_ratio\", \"value\": 1.5, \"task\": \"t003\"}
",
);
const EVENT: (&str, &str) = (
    "work/projects.yaml",
    "projects:
  synthetic-loop:
    memory: ''
    created_at: '2026-11-01T09:00:00+00:00'
    stale_after_days: 7
    sources: []
    kind: prep
    event_on: '2026-12-01T14:00'
    tasks: [t001]
",
);
const LEARN: (&str, &str) = (
    "goals.yaml",
    "queue:\n- {id: g, kind: job-search, title: Synthetic, topics: [ai engineering]}\n",
);
/// A kept study block that is still open, with its own title and reason.
const KEPT: (&str, &str) = (
    "day/plan-2026-11-30.json",
    "{\"schedule\": [{\"task\": \"goal:cards\", \"title\": \"Synthetic kept cards\", \"reason\": \"a synthetic kept reason\", \"start\": \"2026-11-30T10:00\", \"end\": \"2026-11-30T11:00\"}]}\n",
);
const UNTITLED: (&str, &str) = (
    "day/plan-2026-11-30.json",
    "{\"schedule\": [{\"task\": \"goal:cards\", \"reason\": \"a synthetic kept reason\", \"start\": \"2026-11-30T10:00\", \"end\": \"2026-11-30T11:00\"}]}\n",
);
const TERMS: (&str, &str) = ("sensitive-terms.txt", "zorble quix\nbilling\n");
/// A private word that a title breaks over two lines.
const SPLIT: (&str, &str) = (
    "work/tasks.yaml",
    "tasks:\n- {id: t001, title: \"Ship zorble\\nquix\", estimate_h: 1}\n",
);
const CALENDARS: (&str, &str) = (
    "day/calendars.yaml",
    "calendars:\n- {kind: ics, path: ~/work.ics}\n",
);

fn home(id: &'static str, files: &'static [(&'static str, &'static str)]) -> Home {
    prepare_setup(&Setup {
        id,
        cli: &[],
        files,
    })
}

fn same(id: &'static str, files: &'static [(&'static str, &'static str)]) {
    assert_same_tty(&home(id, files), FOCUS, id);
}

/// A home whose calendar holds one event from `start` to `end` (UTC).
fn meeting(id: &'static str, start: &str, end: &str) {
    let mut home = home(id, &[PLAIN, SETTINGS, ONE, CALENDARS]);
    let ics = format!(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:synthetic\r\nBEGIN:VEVENT\r\nUID:synthetic\r\n\
         DTSTART:{start}\r\nDTEND:{end}\r\nSUMMARY:Synthetic review\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
    );
    // Each run restores the home from `snap`, so the file goes to both.
    let snap = home.home.parent().unwrap().with_file_name("snap");
    for dir in [home.home.clone(), snap.join("home")] {
        std::fs::write(dir.join("work.ics"), &ics).unwrap();
    }
    home.oracle_inputs.push(snap.join("home/work.ics"));
    assert_same_tty(&home, FOCUS, id);
}

#[test]
fn the_terminal_form_matches_python() {
    strict("2026-11-30T10:00:00");
    same("tty-focus-tasks", &[PLAIN, SETTINGS, TASKS]);
    same("tty-focus-ratios", &[PLAIN, WEEKDAYS, TASKS, RATIOS]);
    same("tty-focus-none", &[PLAIN, SETTINGS]);
    same("tty-focus-huge", &[PLAIN, SETTINGS, HUGE]);
    same("tty-focus-gates", &[PLAIN, SETTINGS, TASKS, EVENT]);
    same("tty-focus-study", &[PLAIN, SETTINGS, TASKS, LEARN]);
    same(
        "tty-focus-kept-study",
        &[PLAIN, SETTINGS, TASKS, LEARN, KEPT],
    );
    same("tty-focus-terms", &[PLAIN, SETTINGS, TASKS, TERMS]);
    same("tty-focus-split-term", &[PLAIN, SETTINGS, SPLIT, TERMS]);
    // Python's piped run keeps today's plan, with its prep gate first.
    let kept = prepare_setup(&Setup {
        id: "tty-focus-kept-gate",
        cli: &[FOCUS],
        files: &[PLAIN, SETTINGS, TASKS, EVENT],
    });
    assert_same_tty(&kept, FOCUS, "tty-focus-kept-gate");
    meeting("tty-focus-meeting", "20261130T093000Z", "20261130T103000Z");
    meeting("tty-focus-prepare", "20261130T100400Z", "20261130T110000Z");

    // Python stops on a kept block with no title.
    let untitled = home(
        "tty-focus-untitled",
        &[PLAIN, SETTINGS, TASKS, LEARN, UNTITLED],
    );
    let message = "error: day/plan-2026-11-30.json, item 1, key title: invalid title (fix: restore it from a backup). Nothing was changed.";
    common::assert_damage(&untitled, FOCUS, message);
    let before = common::data_tree(&untitled.data);
    let terminal = common::terminal_current(&untitled, FOCUS);
    assert_eq!(terminal.code, Some(1));
    assert_eq!(terminal.stdout, format!("{message}\n"));
    assert_eq!(common::data_tree(&untitled.data), before);
    // Python cannot print a title where stdout is not UTF-8.
    let mut latin = home("tty-focus-latin", &[PLAIN, SETTINGS, TASKS]);
    with_env(&mut latin, "LC_ALL", "en_US.ISO8859-1");
    native_tty_refusal(&latin, FOCUS, "latin-1");
    let mut knowledge = home("tty-focus-knowledge", &[PLAIN, SETTINGS, TASKS]);
    with_env(&mut knowledge, "CAREERBREW_EXTRA_KNOWLEDGE", "/synthetic");
    native_tty_refusal(&knowledge, FOCUS, "extra knowledge");
    // A plugin's policy decides what a terminal shows.
    let plugin = prepare_setup(&Setup {
        id: "tty-focus-plugin",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-acme"]],
        files: &[PLAIN, SETTINGS, TASKS],
    });
    assert_same_tty(&plugin, FOCUS, "a plugin on the owner's terminal");

    let mut after = home("tty-focus-after-hours", &[PLAIN, SETTINGS, TASKS]);
    with_env(&mut after, "CAREERBREW_NOW", "2026-11-30T18:00:00");
    assert_same_tty(&after, FOCUS, "tty-focus-after-hours");
}
