//! Study blocks in `day plan`, `day next` and `work focus` (#1256): the
//! upcoming goal's blocks follow the prep gates, ahead of the tasks. The
//! cases with a changed clock or zone live in the same test: `strict` sets the
//! clock for the whole test binary.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
use common::{assert_refused, observe, strict, Setup, Side};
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
/// A dated goal ahead of a later one.
const LEARN: (&str, &str) = (
    "goals.yaml",
    "queue:
- {id: g1, kind: learn, title: Synthetic graphs, date: '2026-12-11', topics: [graphs, sql], minutes_per_day: 90}
- {id: g2, kind: custom, title: Synthetic later, date: '2027-02-01'}
",
);
const AI: (&str, &str) = (
    "goals.yaml",
    "queue:\n- {id: g, kind: job-search, title: Synthetic, topics: [ai engineering]}\n",
);
/// A kept plan whose study block ended before the clock: `day next` passes it.
const ENDED: (&str, &str) = (
    "day/plan-2026-11-30.json",
    "{\"schedule\": [{\"task\": \"goal:cards\", \"title\": \"Synthetic cards\", \"reason\": \"your learning topics\", \"start\": \"2026-11-30T09:00\", \"end\": \"2026-11-30T09:30\"}, {\"task\": \"t002\", \"title\": \"Write a design doc for the synthetic cache\", \"reason\": \"impact 3\", \"start\": \"2026-11-30T09:35\", \"end\": \"2026-11-30T10:35\"}]}\n",
);
/// Two projects link one task, in an order that is not the sorted one; an
/// archive mark of `false`; event times Python reads and `fromisoformat` of a
/// time would not.
const EDITED: (&str, &str) = (
    "work/projects.yaml",
    "projects:
  synthetic-zulu:
    memory: ''
    created_at: '2026-11-01T09:00:00+00:00'
    stale_after_days: 7
    sources: []
    kind: prep
    archived_at: false
    event_on: '2026-12-01T9:00'
    tasks: [t001]
  synthetic-alpha:
    memory: ''
    created_at: '2026-11-01T09:00:00+00:00'
    stale_after_days: 7
    sources: []
    kind: prep
    archived_at: 0
    event_on: '2026-12-01T09:00:00'
    tasks: [t001, t002]
  synthetic-bare:
    memory: ''
    created_at: '2026-11-01T09:00:00+00:00'
    stale_after_days: 7
    sources: []
    kind: prep
    event_on: '2026-12-01T'
    tasks: []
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
const RATIOS: (&str, &str) = (
    "metrics.jsonl",
    "{\"metric\": \"estimate_ratio\", \"value\": 2, \"task\": \"t001\"}
{\"metric\": \"estimate_ratio\", \"value\": 2, \"task\": \"t001\"}
{\"metric\": \"estimate_ratio\", \"value\": 1.5, \"task\": \"t001\"}
{\"metric\": \"estimate_ratio\", \"value\": 4, \"task\": \"t002\"}
{\"metric\": \"estimate_ratio\", \"value\": 4, \"task\": \"t002\"}
{\"metric\": \"estimate_ratio\", \"value\": 4, \"task\": \"t002\"}
",
);

fn serve(id: &'static str, files: &'static [(&'static str, &'static str)]) {
    let home = prepare_setup(&Setup {
        id,
        cli: &[],
        files,
    });
    for args in FORMS {
        assert_same(&home, args, true, id);
    }
}

fn refuse(id: &'static str, files: &'static [(&'static str, &'static str)]) {
    let home = prepare_setup(&Setup {
        id,
        cli: &[],
        files,
    });
    for args in FORMS {
        assert_refused(&home, args, id);
    }
}

#[test]
fn study_blocks_follow_the_gates() {
    strict("2026-11-30T10:00:00");
    serve("study-none", &[PLAIN, SETTINGS, TASKS]);
    serve("study-learn", &[PLAIN, SETTINGS, TASKS, LEARN]);
    serve("study-gates", &[PLAIN, SETTINGS, TASKS, LEARN, EVENT]);
    // `09:00:00` is a time Python cannot place on its own day: the week view
    // hands over, the day's plan and next step do not.
    for (id, files) in [
        (
            "edited-projects",
            &[PLAIN, SETTINGS, TASKS, EDITED, RATIOS][..],
        ),
        ("edited-study", &[PLAIN, SETTINGS, TASKS, LEARN, EDITED][..]),
    ] {
        let home = prepare_setup(&Setup {
            id,
            cli: &[],
            files,
        });
        for args in &FORMS[..2] {
            assert_same(&home, args, true, id);
        }
        assert_refused(&home, &["work", "focus"], id);
    }
    serve(
        "study-kinds",
        &[
            PLAIN,
            SETTINGS,
            TASKS,
            (
                "goals.yaml",
                "queue:\n- {id: g, kind: interview, title: Synthetic loop}\n",
            ),
        ],
    );
    serve(
        "study-goal-day",
        &[
            PLAIN,
            SETTINGS,
            TASKS,
            (
                "goals.yaml",
                "queue:\n- {id: g, kind: promotion, title: Synthetic case, date: '2026-11-30'}\n",
            ),
        ],
    );
    serve("study-ended", &[PLAIN, SETTINGS, TASKS, LEARN, ENDED]);

    let kept = prepare_setup(&Setup {
        id: "study-kept",
        cli: &[&["day", "plan"]],
        files: &[PLAIN, SETTINGS, TASKS, LEARN],
    });
    assert_same(&kept, &["day", "next"], true, "study-kept");

    serve("study-ai", &[PLAIN, SETTINGS, TASKS, AI]);

    // A date with no quotes: Python stops with an error, so native refuses it.
    let unquoted = prepare_setup(&Setup {
        id: "study-unquoted-date",
        cli: &[],
        files: &[
            PLAIN,
            SETTINGS,
            TASKS,
            (
                "goals.yaml",
                "queue:\n- {id: g, kind: learn, title: Synthetic, date: 2026-12-11}\n",
            ),
        ],
    });
    let plan = observe(&unquoted, &["day", "plan"], &Side::Native);
    assert_eq!(plan.code, Some(2), "{}", plan.stdout);

    // A company with no researched loop plans from the default rounds.
    serve(
        "study-company",
        &[
            PLAIN,
            SETTINGS,
            TASKS,
            (
                "goals.yaml",
                "queue:\n- {id: g, kind: interview, title: Synthetic, company: Example}\n",
            ),
        ],
    );
    // Python takes the minutes from a text too.
    serve(
        "study-minutes-text",
        &[
            PLAIN,
            SETTINGS,
            TASKS,
            (
                "goals.yaml",
                "queue:\n- {id: g, kind: learn, title: Synthetic, minutes_per_day: '45'}\n",
            ),
        ],
    );
    refuse(
        "projects-wrong-type",
        &[
            PLAIN,
            SETTINGS,
            TASKS,
            (
                "work/projects.yaml",
                "projects:\n  synthetic:\n    sources: []\n    kind: prep\n    event_on: 5\n    tasks: []\n",
            ),
        ],
    );

    // A zone that is not UTC, on the week the clocks go forward there.
    strict("2027-03-13T10:00:00");
    serve("study-zone-eve", &[PLAIN, ZONE, TASKS, GRAPHS]);
    strict("2027-03-14T09:00:00");
    serve("study-clock-change", &[PLAIN, ZONE, TASKS, GRAPHS]);
    // Work from 01:00: the first block crosses the hour that the clock skips.
    strict("2027-03-14T00:30:00");
    serve("block-over-the-change", &[PLAIN, NIGHT, TASKS]);
}

/// A goal with no date.
const GRAPHS: (&str, &str) = (
    "goals.yaml",
    "queue:\n- {id: g, kind: learn, title: Synthetic, topics: [graphs]}\n",
);

const ZONE: (&str, &str) = (
    "settings.yaml",
    "run_pages: false\ntimezone: America/Toronto\nwork_days: [0, 1, 2, 3, 4, 5, 6]\n",
);

const NIGHT: (&str, &str) = (
    "settings.yaml",
    "run_pages: false\ntimezone: America/Toronto\nwork_start: '01:00'\nwork_days: [0, 1, 2, 3, 4, 5, 6]\n",
);
