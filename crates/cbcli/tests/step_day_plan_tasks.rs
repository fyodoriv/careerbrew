//! `day plan` with a task list (#1710). A file of its own: `strict` sets
//! the clock of the whole test process, so each test takes `CLOCK`.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
#[path = "common/terminal.rs"]
mod terminal;

use common::*;
use oracle::{assert_same, prepare_setup};
use serde_json::json;
use std::sync::{Mutex, MutexGuard, PoisonError};
use terminal::assert_same_tty;

static CLOCK: Mutex<()> = Mutex::new(());

fn pinned() -> MutexGuard<'static, ()> {
    let guard = CLOCK.lock().unwrap_or_else(PoisonError::into_inner);
    strict("2026-11-30T10:00:00");
    guard
}

/// Two tasks and one that does not fit today, with a sensitive word.
const PLAN_TASK_LIST: &str = "tasks:
- id: t001
  title: Synthetic refactor in café
  estimate_h: 2
- id: t002
  title: Synthetic zeta review
  estimate_h: 1
- id: t003
  title: Synthetic very large task
  estimate_h: 40
";

/// A home as `init` leaves it: encrypted, with run pages on.
#[test]
fn a_task_day_plan_writes_the_same_run_page() {
    let _clock = pinned();
    for (id, files) in [
        (
            "rust28c-plan-page-sealed",
            &[("work/tasks.yaml", PLAN_TASK_LIST)][..],
        ),
        (
            "rust28c-plan-page-terms",
            &[
                (".plaintext", ""),
                ("profile.yaml", "sensitive: [zeta]\n"),
                ("work/tasks.yaml", PLAN_TASK_LIST),
            ][..],
        ),
    ] {
        let home = prepare_setup(&Setup {
            id,
            cli: &[],
            files,
        });
        assert_same(&home, &["day", "plan"], true, id);
        assert_same_tty(&home, &["day", "plan"], id);
    }
    // With run pages off, a terminal prints each title.
    let lines = prepare_setup(&Setup {
        id: "rust28c-plan-titles",
        cli: &[],
        files: &[
            ("settings.yaml", "run_pages: false\n"),
            ("work/tasks.yaml", PLAN_TASK_LIST),
        ],
    });
    assert_same(&lines, &["day", "plan"], true, "hidden titles");
    assert_same_tty(&lines, &["day", "plan"], "titles on a terminal");
}

/// The first run writes a run page. The second run reads the same home.
#[test]
fn a_day_plan_with_saved_project_sources_matches_python() {
    let _clock = pinned();
    let home = prepare_setup(&Setup {
        id: "rust28c-plan-project-sources",
        cli: &[],
        files: &[
            ("settings.yaml", "run_pages: false\n"),
            ("work/tasks.yaml", PLAN_TASK_LIST),
            (
                "work/projects.yaml",
                "projects:\n  alpha:\n    tasks: []\n    sources: [{kind: url, ref: 'https://example.com/notes', checked_at: null}]\n",
            ),
        ],
    });
    assert_same(
        &home,
        &["day", "plan"],
        true,
        "plan with saved project sources",
    );
}

#[test]
fn a_dated_plan_keeps_the_saved_blocks_when_only_the_clock_changes() {
    let _clock = pinned();
    let mut home = prepare_setup(&Setup {
        id: "dated-plan-keeps-blocks",
        cli: &[&["day", "plan"]],
        files: &[
            ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n"),
            (".plaintext", ""),
            (
                "work/tasks.yaml",
                "tasks: [{id: t1, title: Synthetic review, estimate_h: 1}]\n",
            ),
        ],
    });
    let day = "2026-11-30";
    let path = home.data.join(format!("day/plan-{day}.json"));
    let original = std::fs::read(&path).unwrap();
    common::with_env(&mut home, "CAREERBREW_NOW", "2026-12-01T10:00:00");
    assert_same(
        &home,
        &["day", "plan", "--date", day],
        true,
        "a dated plan keeps its saved Monday block",
    );
    assert_eq!(std::fs::read(path).unwrap(), original);
}

#[test]
fn a_second_task_day_plan_in_the_same_home_is_served() {
    let _clock = pinned();
    let home = prepare_setup(&Setup {
        id: "rust28c-plan-twice",
        cli: &[],
        files: &[("work/tasks.yaml", PLAN_TASK_LIST)],
    });
    let twice = |side: &Side| {
        restore(&home);
        let first = observe_current(&home, &["day", "plan"], side);
        let second = observe_current(&home, &["day", "plan"], side);
        (first, second)
    };
    let native = twice(&Side::Native);
    assert_ne!(native.1.code, Some(64), "the second run was refused");
    let args = ["day", "plan"];
    let inputs = json!([
        oracle::start(&home, &args),
        oracle::portable_args(&home, &args)
    ]);
    let python = oracle::answer("day-plan-twice", inputs, || {
        let (first, second) = twice(&Side::Python);
        json!([oracle::result(&first), oracle::result(&second)])
    });
    assert_eq!(
        json!([oracle::result(&native.0), oracle::result(&native.1)]),
        python
    );
}

/// A sensitive term split over two lines of a title would print, so a
/// terminal hands over before the first write.
#[test]
fn a_task_title_of_two_lines_stays_with_python_on_a_terminal() {
    let _clock = pinned();
    let home = prepare_setup(&Setup {
        id: "rust28c-plan-two-lines",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("profile.yaml", "sensitive: [synthetic zeta]\n"),
            (
                "work/tasks.yaml",
                "tasks:\n- {id: t001, title: \"Synthetic\\nzeta review\", estimate_h: 1}\n",
            ),
        ],
    });
    // Off a terminal no title prints, so the list itself is served.
    assert_same(&home, &["day", "plan"], true, "two-line title, piped");
    native_tty_refusal(&home, &["day", "plan"], "two-line title");
    assert!(!home.data.join("day/plan-2026-11-30.json").exists());
    assert!(!home.data.join("out/reports").exists());
}

/// An older task's `due` that is no date: Python plans with it and prints it.
#[test]
fn a_day_plan_keeps_an_older_task_with_an_invalid_due_date() {
    let _clock = pinned();
    const TASKS: &str = "tasks:
- id: t001
  title: Synthetic legacy date
  impact: 3
  urgency: 3
  estimate_h: 1
  due: notadate
- id: t002
  title: Synthetic due tomorrow
  impact: 3
  urgency: 3
  estimate_h: 1
  due: '2026-12-01'
";
    let home = prepare_setup(&Setup {
        id: "rust28c-plan-old-due",
        cli: &[],
        files: &[
            ("settings.yaml", "run_pages: false\n"),
            ("work/tasks.yaml", TASKS),
        ],
    });
    for args in [&["day", "plan"], &["day", "next"]] {
        assert_same(&home, args, false, "invalid due date");
    }
}
