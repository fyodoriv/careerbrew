//! Parity cases for rust-28l: `"work.focus"`, `"day.pm-grade"` and
//! `"day.send"` in a home used day after day.
//!
//! Such a home holds `settings.yaml` (work hours, work days, the PM title,
//! the send route), tasks an agent added with a reason, yesterday's plan
//! (carried tasks go first) and `estimate_ratio` rows in `metrics.jsonl`
//! (estimates grow by the calibration). Each case builds a synthetic home,
//! then compares the native binary and the console script with Python:
//! stdout, exit code, data-root files and event rows. All cases live in one
//! test: `strict` sets the clock for the whole test binary.
mod common;

use common::*;

const FORMS: &[&[&str]] = &[
    &["work", "focus"],
    &["day", "pm-grade"],
    &["day", "pm-grade", "--json"],
    &["day", "send"],
    &["day", "send", "--via", "slack"],
    &["day", "send", "--via", "email"],
];

/// Work hours 08:00 to 16:00, Monday to Thursday, an email route, and
/// settings these commands never read.
const SETTINGS: &str = "work_start: '08:00'
work_end: '16:00'
work_days: [0, 1, 2, 3]
pm_report_title: Synthetic team update
pm_send_via: email
pm_email: pm@example.com
serve_port: 8799
notify_events: false
";

/// Tasks as the CLI writes them: a source, a reason, an added time and
/// empty links. Agent tasks carry their own ratio.
const TASKS: &str = "tasks:
- id: t001
  title: Ship the synthetic billing export
  impact: 5
  urgency: 3
  estimate_h: 2
  competencies: [delivery]
  due: '2026-12-08'
  status: open
  source: user
  why: ''
  added_at: '2026-11-28T09:00:00'
  links: []
- id: t002
  title: Write a design doc for the synthetic cache
  impact: 4
  urgency: 2
  estimate_h: 1.5
  status: open
  source: agent
  why: the synthetic cache misses
  added_at: '2026-11-28T09:05:00'
  links: []
- id: t003
  title: Review the synthetic teammate's change
  impact: 3
  estimate_h: 0.5
  status: open
  source: agent
  why: a synthetic review request
  links: []
- id: t004
  title: Migrate the synthetic queue
  impact: 4
  urgency: 4
  estimate_h: 3
  status: open
- id: t005
  title: Finished synthetic chore
  status: done
  source: user
  estimate_h: 1
  actual_h: 2
  done_at: '2026-11-27T15:00:00'
- id: t006
  title: Small synthetic fix
  impact: 2
  urgency: 5
  estimate_h: 0.25
  status: open
  source: agent
  why: ''
";

/// Three agent rows (median 2.0) and two user rows: everyone's median 1.8.
const METRICS: &str = r#"{"metric": "estimate_ratio", "value": 1.5, "at": "2026-11-20T10:00:00", "task": "a1", "source": "agent"}
{"metric": "estimate_ratio", "value": 2.0, "at": "2026-11-21T10:00:00", "task": "a2", "source": "agent"}
{"metric": "estimate_ratio", "value": 2.5, "at": "2026-11-22T10:00:00", "task": "a3", "source": "agent"}
{"metric": "estimate_ratio", "value": 1.2, "at": "2026-11-23T10:00:00", "task": "u1", "source": "user"}
{"metric": "estimate_ratio", "value": 1.8, "at": "2026-11-24T10:00:00", "task": "u2"}
{"metric": "other", "value": 9.0}
"#;

/// Yesterday's plan for Thursday 2026-12-03: t004 and t003 carry over.
const YESTERDAY: &str = r#"{"day": "2026-12-02", "schedule": [{"task": "t004", "start": "08:00"}, {"task": "t003", "start": "11:00"}]}"#;

/// A home used day after day.
const HOME: &[(&str, &str)] = &[
    ("settings.yaml", SETTINGS),
    ("work/tasks.yaml", TASKS),
    ("metrics.jsonl", METRICS),
    ("day/plan-2026-12-02.json", YESTERDAY),
];

#[test]
fn a_home_used_day_after_day_is_served() {
    // A Thursday (a workday here) inside, before and after the hours, a
    // Friday (not a workday here) and a Monday.
    for now in [
        "2026-12-03T10:00:00",
        "2026-12-03T07:30:00",
        "2026-12-03T16:30:00",
        "2026-12-03T15:50:00",
        "2026-12-04T10:00:00",
        "2026-11-30T09:00:00",
    ] {
        strict(now);
        let home = prepare_setup(&Setup {
            id: "rust28l-home",
            cli: &[],
            files: HOME,
        });
        for args in FORMS {
            assert!(assert_same(&home, args, true, "rust28l-home"));
        }
    }

    strict("2026-12-03T10:00:00");
    // The default settings with only the tasks, the ratios and the plan.
    let home = prepare_setup(&Setup {
        id: "rust28l-defaults",
        cli: &[],
        files: &[
            ("work/tasks.yaml", TASKS),
            ("metrics.jsonl", METRICS),
            ("day/plan-2026-12-02.json", YESTERDAY),
        ],
    });
    for args in FORMS {
        assert!(assert_same(&home, args, true, "rust28l-defaults"));
    }

    // Settings saved encrypted by `config set`, then a second run that
    // keeps today's plan, log and shown draft.
    let home = prepare_setup(&Setup {
        id: "rust28l-config-set",
        cli: &[
            &["config", "set", "work_start", "08:30"],
            &["config", "set", "work_end", "17:00"],
            &["work", "focus"],
        ],
        files: &[("work/tasks.yaml", TASKS)],
    });
    for args in FORMS {
        assert!(assert_same(&home, args, true, "rust28l-config-set"));
    }

    // With no Python to hand over to, the native binary still serves it.
    let mut home = prepare_setup(&Setup {
        id: "rust28l-no-python",
        cli: &[],
        files: &[("settings.yaml", SETTINGS), ("work/tasks.yaml", TASKS)],
    });
    with_env(&mut home, "CAREERBREW_NATIVE_PYTHON", "/nonexistent");
    for args in FORMS {
        assert!(assert_same(&home, args, true, "rust28l-no-python"));
    }

    // What this port could read differently goes to Python.
    const REFUSED: &[(&str, &[(&str, &str)])] = &[
        (
            "rust28l-pm-slack",
            &[
                ("settings.yaml", "pm_slack: '#synthetic'\n"),
                ("work/tasks.yaml", TASKS),
            ],
        ),
        (
            "rust28l-ladder",
            &[("settings.yaml", "ladder: synthetic-ladder\n")],
        ),
        (
            "rust28l-int-start",
            &[("settings.yaml", "work_start: 480\n")],
        ),
        (
            "rust28l-unknown-key",
            &[("settings.yaml", "synthetic_unknown: 1\n")],
        ),
        (
            "rust28l-timezone",
            &[("settings.yaml", "timezone: Etc/UTC\n")],
        ),
        (
            "rust28l-int-ratio",
            &[
                ("work/tasks.yaml", TASKS),
                (
                    "metrics.jsonl",
                    "{\"metric\": \"estimate_ratio\", \"value\": 2}\n",
                ),
            ],
        ),
        (
            "rust28l-plan-no-task",
            &[
                ("work/tasks.yaml", TASKS),
                (
                    "day/plan-2026-12-02.json",
                    "{\"schedule\": [{\"start\": \"08:00\"}]}",
                ),
            ],
        ),
        (
            "rust28l-links",
            &[(
                "work/tasks.yaml",
                "tasks:\n- id: t001\n  title: Synthetic work\n  links: ['https://example.com/a']\n",
            )],
        ),
    ];
    for &(id, files) in REFUSED {
        let home = prepare_setup(&Setup {
            id,
            cli: &[],
            files,
        });
        for args in FORMS {
            // `work focus` names only task ids, so links never change it.
            if id == "rust28l-links" && args[0] == "work" {
                continue;
            }
            assert_refused(&home, args, id);
        }
    }
}
