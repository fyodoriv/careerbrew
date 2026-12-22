//! Prep gates in `day plan`, `day next` and `work focus` (#1256): the open
//! gates of an event take today's first free minutes. All cases live in one
//! test: `strict` sets the clock for the whole test binary.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
use common::{strict, Setup};
use oracle::{assert_same, prepare_setup};

const FORMS: &[&[&str]] = &[&["day", "plan"], &["day", "next"], &["work", "focus"]];

const PLAIN: (&str, &str) = (".plaintext", "");
const SETTINGS: (&str, &str) = ("settings.yaml", "run_pages: false\n");
const TASKS: (&str, &str) = (
    "work/tasks.yaml",
    "tasks:
- id: t001
  title: Ship the synthetic billing export
  impact: 5
  estimate_h: 2
- id: t002
  title: Write a design doc for the synthetic cache
  estimate_h: 1
",
);
/// Two prep events on Tuesday 2026-12-01, one with a start time, and one on
/// Monday 2026-12-07.
const EVENTS: (&str, &str) = (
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
  synthetic-day:
    memory: ''
    created_at: '2026-11-01T09:00:00+00:00'
    stale_after_days: 7
    sources: []
    kind: prep
    event_on: '2026-12-01'
    tasks: []
  synthetic-later:
    memory: ''
    created_at: '2026-11-01T09:00:00+00:00'
    stale_after_days: 7
    sources: []
    kind: prep
    event_on: '2026-12-07T09:00'
    tasks: []
",
);
/// Three ratios of the linked task's project: its estimate grows by them.
const RATIOS: (&str, &str) = (
    "metrics.jsonl",
    "{\"metric\": \"estimate_ratio\", \"value\": 2, \"task\": \"t001\"}
{\"metric\": \"estimate_ratio\", \"value\": 2, \"task\": \"t001\"}
{\"metric\": \"estimate_ratio\", \"value\": 1.5, \"task\": \"t001\"}
",
);

#[test]
fn prep_gates_take_the_first_free_minutes() {
    // The day before the events; the event day in the morning, close to the
    // start and after it; a Friday before a Monday event; a Saturday.
    for now in [
        "2026-11-30T10:00:00",
        "2026-12-01T09:00:00",
        "2026-12-01T13:20:00",
        "2026-12-01T15:00:00",
        "2026-12-04T10:00:00",
        "2026-12-05T10:00:00",
    ] {
        strict(now);
        let home = prepare_setup(&Setup {
            id: "rust28c-gates",
            cli: &[],
            files: &[PLAIN, SETTINGS, TASKS, EVENTS],
        });
        for args in FORMS {
            assert_same(&home, args, true, "rust28c-gates");
        }
    }

    strict("2026-11-30T10:00:00");
    // `day next` reads the gate from the plan the day already keeps.
    let kept = prepare_setup(&Setup {
        id: "rust28c-gates-kept",
        cli: &[&["day", "plan"]],
        files: &[PLAIN, SETTINGS, TASKS, EVENTS],
    });
    assert_same(&kept, &["day", "next"], true, "rust28c-gates-kept");

    let calibrated = prepare_setup(&Setup {
        id: "rust28c-project-ratio",
        cli: &[],
        files: &[PLAIN, SETTINGS, TASKS, EVENTS, RATIOS],
    });
    assert_same(&calibrated, &["day", "plan"], true, "rust28c-project-ratio");
}
