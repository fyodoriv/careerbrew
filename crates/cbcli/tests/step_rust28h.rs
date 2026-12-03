//! rust-28h native bare start (`careerbrew start --no-watch --no-web
//! --no-refresh`): parity with the Python CLI in synthetic homes. The
//! native side has no Python to hand over to (`CAREERBREW_NATIVE_PYTHON`
//! names a missing file), so a refusal shows as exit 64.
mod common;

use common::*;

const NOW: &str = "2026-11-30T09:00:00";
const PLAIN: (&str, &str) = (".plaintext", "");
const ARGS: &[&str] = &["start", "--no-watch", "--no-web", "--no-refresh"];

/// Plain tasks: one overdue, one due tomorrow, one with no due day.
const TASKS: &str = "tasks:
- id: t001
  title: Ship the synthetic billing export
  impact: 5
  urgency: 3
  estimate_h: 2
  due: '2026-11-27'
  status: open
- id: t002
  title: Write a design doc for the synthetic cache
  impact: 4
  urgency: 2
  estimate_h: 1.5
  due: '2026-12-01'
  status: open
- id: t003
  title: Mentor a synthetic teammate on code review
  impact: 3
  estimate_h: 0.5
  status: open
";

fn home(
    id: &'static str,
    cli: &'static [&'static [&'static str]],
    files: &'static [(&'static str, &'static str)],
) -> Home {
    let mut h = prepare_setup(&Setup { id, cli, files });
    with_env(&mut h, "CAREERBREW_NATIVE_PYTHON", "/nonexistent/python");
    h
}

/// A new data folder: `init` copies the examples, the day log is built
/// and the run page is written; the same files, page and two lines.
#[test]
fn start_inits_a_new_home_like_python() {
    strict(NOW);
    let h = home("rust28h-new", &[], &[PLAIN]);
    assert_same(&h, ARGS, true, "start");
}

/// The same with encryption at rest (no `.plaintext`): sizes only.
#[test]
fn start_inits_an_encrypted_home_like_python() {
    strict(NOW);
    let h = home("rust28h-sealed", &[], &[]);
    assert_same(&h, ARGS, true, "start");
}

/// A second run: no init, today's plan and log are kept, and the page of
/// the same pinned second takes its write number.
#[test]
fn start_again_keeps_the_plan_and_numbers_the_page_like_python() {
    strict(NOW);
    let h = home("rust28h-again", &[ARGS], &[PLAIN]);
    assert_same(&h, ARGS, true, "start");
}

/// A task list with an overdue task: a blocker on the page and in the
/// summary, a planned count, and a blocked status.
#[test]
fn start_shows_overdue_tasks_like_python() {
    strict(NOW);
    let h = home(
        "rust28h-tasks",
        &[&["init"]],
        &[PLAIN, ("work/tasks.yaml", TASKS)],
    );
    assert_same(&h, ARGS, true, "start");
}

/// Python runs the rest: an edited example file, a file `init` does not
/// write, and a start that would run the watcher.
#[test]
fn start_refuses_what_it_cannot_match() {
    strict(NOW);
    let edited = home(
        "rust28h-edited",
        &[&["init"]],
        &[PLAIN, ("settings.yaml", "timezone: Etc/UTC\n")],
    );
    assert_same(&edited, ARGS, false, "start");
    assert_refused(&edited, ARGS, "start edited settings");
    let other = home(
        "rust28h-other",
        &[],
        &[PLAIN, ("goals.yaml", "goals: []\n")],
    );
    assert_refused(&other, ARGS, "start other file");
    let watch = home("rust28h-watch", &[], &[PLAIN]);
    assert_refused(
        &watch,
        &["start", "--no-web", "--no-refresh"],
        "start watch",
    );
}
