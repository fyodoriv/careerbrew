//! `careerbrew start` in a home in daily use (#1835): parity with the Python
//! CLI in synthetic homes with tasks, goals and open inbox items.
//!
//! Its own suite, so the answers record on Linux.
mod common;
// Refresh supplies its own comparison for clock and usage fields.
#[allow(dead_code)]
#[path = "common/oracle.rs"]
mod oracle;
#[allow(dead_code)]
#[path = "common/refresh.rs"]
mod refresh;

use common::*;
use refresh::*;

const NOW: &str = "2026-11-30T09:00:00";
const PLAIN: (&str, &str) = (".plaintext", "");
const ARGS: &[&str] = &["start", "--no-watch", "--no-web"];

const USED_TASKS: (&str, &str) = (
    "work/tasks.yaml",
    "tasks:\n- id: t1\n  title: Ship the parser cleanup\n  status: open\n  due: '2026-11-27'\n  estimate_h: 2\n  source: user\n- id: t2\n  title: Synthetic follow-up\n  status: open\n  source: user\n",
);
const USED_QUESTION: (&str, &str) = (
    "day/inbox.json",
    "{\"items\": [{\"id\": \"q1\", \"type\": \"question\", \"kind\": \"competency\", \"text\": \"Synthetic?\", \"status\": \"open\"}]}",
);
const USED_GOALS: (&str, &str) = (
    "goals.yaml",
    "queue:\n- {id: g1, kind: learn, title: Synthetic graphs, topics: [graphs], minutes_per_day: 90}\n",
);

/// The pinned Python runs from another checkout than the built program.
fn used(
    id: &'static str,
    cli: &'static [&'static [&'static str]],
    files: &'static [(&'static str, &'static str)],
) -> Home {
    let mut h = home(Setup { id, cli, files }, false);
    native_checkout(&mut h);
    h
}

/// A home in daily use: the refresh is the watcher's work turn and the page
/// lists the overdue task and the open inbox items.
#[test]
fn a_start_in_a_used_home_is_like_python() {
    strict(NOW);
    for (id, files) in [
        ("rust29f-used-tasks", &[PLAIN, USED_TASKS][..]),
        (
            "rust29f-used-question",
            &[PLAIN, USED_TASKS, USED_QUESTION][..],
        ),
        ("rust29f-used-goals", &[PLAIN, USED_TASKS, USED_GOALS][..]),
    ] {
        let h = used(id, &[&["init"]], files);
        same(&h, ARGS, false, id);
    }
    // The second start of the day: the log and the cursors are there.
    let again = used(
        "rust29f-used-again",
        &[&["init"], ARGS],
        &[PLAIN, USED_TASKS],
    );
    same(&again, ARGS, false, "used again");
}

/// Without the refresh the page lists the same items, with no Python.
#[test]
fn a_start_in_a_used_home_with_no_refresh_is_like_python() {
    strict(NOW);
    let h = used(
        "rust29f-used-no-refresh",
        &[&["init"]],
        &[PLAIN, USED_TASKS, USED_QUESTION],
    );
    let args = &["start", "--no-watch", "--no-web", "--no-refresh"];
    oracle::assert_same(&h, args, true, "used no refresh");
}

/// The native day log refuses goals with no task list, so nothing is written.
#[test]
fn a_start_with_goals_and_no_task_list_goes_to_python() {
    strict(NOW);
    let h = used(
        "rust29f-used-goals-only",
        &[&["init"]],
        &[PLAIN, USED_GOALS],
    );
    assert_refused_unwritten(&h, ARGS, "goals and no task list");
}
