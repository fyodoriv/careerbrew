//! Day commands over saved files that a person writes by hand (#1995): each
//! one Python accepts is served natively, with the same output and files.
//! All cases live in one test: `strict` sets the clock for the whole binary.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
use common::{native_checkout, strict, Setup};
use oracle::{assert_same, prepare_setup};

const PLAIN: (&str, &str) = (".plaintext", "");
const SETTINGS: (&str, &str) = ("settings.yaml", "run_pages: false\n");
const TASKS: (&str, &str) = (
    "work/tasks.yaml",
    "tasks:\n- id: t001\n  title: Ship the synthetic billing export\n  impact: 5\n  estimate_h: 2\n",
);
const PLAN: &str = "day/plan-2026-11-30.json";

/// `day end` saves a record that differs between two runs, so `step_rust15`
/// compares it with Python live.
const ALL: &[&str] = &["next", "plan", "log"];

fn serve(
    id: &'static str,
    settings: (&'static str, &'static str),
    rel: &'static str,
    text: &'static str,
    commands: &[&str],
) {
    let mut home = prepare_setup(&Setup {
        id,
        cli: &[],
        files: Box::leak(Box::new([PLAIN, settings, TASKS, (rel, text)])),
    });
    // The recorder runs the pinned console; keep this build's own files.
    native_checkout(&mut home);
    for command in commands {
        assert_same(&home, &["day", command], true, id);
    }
}

#[test]
fn hand_written_day_files_are_served() {
    strict("2026-11-30T10:00:00");
    // The log has no quarter line for a level that the ladder lacks.
    let level = ("settings.yaml", "run_pages: false\ntarget_level: nope\n");
    serve(
        "log-unknown-level",
        level,
        "goals.yaml",
        "queue: []\n",
        &["log"],
    );

    // `goals.load` reads an empty file and other keys as no goals.
    serve("goals-empty", SETTINGS, "goals.yaml", "", ALL);
    serve("goals-other-key", SETTINGS, "goals.yaml", "extra: 1\n", ALL);

    // `next_step` builds again over an empty saved plan.
    serve("plan-empty-map", SETTINGS, PLAN, "{}", ALL);
    serve("plan-null", SETTINGS, PLAN, "null", ALL);
    serve("plan-empty-list", SETTINGS, PLAN, "[]", ALL);

    // `day plan` never reads the plan that it replaces.
    serve("plan-no-text", SETTINGS, PLAN, "", &["plan"]);
    serve(
        "plan-null-schedule",
        SETTINGS,
        PLAN,
        "{\"schedule\": null}",
        &["plan"],
    );
    serve(
        "plan-number-task",
        SETTINGS,
        PLAN,
        "{\"schedule\": [{\"task\": 1}]}",
        &["plan"],
    );

    // `day next` and `day plan` never list the inbox.
    let next_plan = &["next", "plan"];
    serve("inbox-no-text", SETTINGS, "day/inbox.json", "", next_plan);
    serve(
        "inbox-null-items",
        SETTINGS,
        "day/inbox.json",
        "{\"items\": null}",
        next_plan,
    );
    serve("inbox-null", SETTINGS, "day/inbox.json", "null", ALL);
}
