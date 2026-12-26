//! Refusals of two inputs that no recorded case covered (#2088): a
//! `work_steps` setting that is not a text in `day render`, and task hours
//! outside 0.05 to 200. The Python answers are recorded on Linux. Synthetic
//! data only.
mod common;
#[allow(dead_code)]
#[path = "common/oracle.rs"]
mod oracle;

use common::*;
use oracle::{assert_same, prepare_setup};

const NOW: &str = "2026-11-30T09:00:00+00:00";
const PLAIN: (&str, &str) = (".plaintext", "");
const TASK: (&str, &str) = (
    "work/tasks.yaml",
    "tasks:\n- {id: t001, title: Synthetic task, status: open, source: user, impact: 3, urgency: 3, estimate_h: 1, competencies: []}\n",
);

fn home(id: &'static str, settings: &'static str) -> Home {
    prepare_setup(&Setup {
        id,
        cli: &[],
        files: vec![PLAIN, ("settings.yaml", settings), TASK].leak(),
    })
}

#[test]
fn day_render_refuses_a_step_list_that_is_no_list() {
    strict(NOW);
    for (id, settings) in [
        ("steps-int", "timezone: Etc/UTC\nwork_steps: 5\n"),
        ("steps-zero", "timezone: Etc/UTC\nwork_steps: 0\n"),
        ("steps-bool", "timezone: Etc/UTC\nwork_steps: true\n"),
        ("steps-map", "timezone: Etc/UTC\nwork_steps: {step: /x}\n"),
    ] {
        assert_same(&home(id, settings), &["day", "render"], true, id);
    }
}

#[test]
fn task_hours_outside_the_range_are_refused() {
    strict(NOW);
    let h = home("task-hours", "timezone: Etc/UTC\n");
    for hours in ["1e-9", "1e6"] {
        let given = format!("--hours={hours}");
        assert_same(&h, &["work", "task", "x", &given], true, "task hours");
        assert_same(&h, &["work", "done", "t001", hours], true, "done hours");
    }
}

/// A negative or endless number gets the same words, not the argument
/// reader's own.
#[test]
fn task_hours_that_are_no_size_are_refused() {
    strict(NOW);
    let h = home("task-hours-size", "timezone: Etc/UTC\n");
    for hours in ["-1", "nan", "inf", "1e400"] {
        let given = format!("--hours={hours}");
        assert_same(&h, &["work", "task", "x", &given], true, "task hours");
        assert_same(&h, &["work", "done", "t001", hours], true, "done hours");
        assert_same(&h, &["work", "task-set", "t001", &given], true, "set hours");
    }
}
