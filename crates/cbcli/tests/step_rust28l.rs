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
#[path = "common/oracle.rs"]
mod oracle;
#[path = "common/seed.rs"]
mod seed;
use oracle::assert_same;
use seed::prepare_setup;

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
            if now.starts_with("2026-12-04") && !oracle::recording() {
                // #817: Thursday has no plan. Wednesday's unfinished review
                // and migration now lead Friday's focus and Monday's queue.
                let mut expected = oracle::replay_case(&home, args, "rust28l-home");
                if *args == ["work", "focus"] {
                    let stdout = expected["python"]["stdout"].as_str().unwrap();
                    expected["python"]["stdout"] = serde_json::json!(stdout
                        .replace("Right now: t006", "Right now: t003")
                        .replace("Today: t006", "Today: t003")
                        .replace("This week: t001", "This week: t004"));
                    let got = observe(&home, args, &Side::Native);
                    oracle::compare(&expected, &got, true, "Friday focus");
                } else {
                    if *args == ["day", "send"] {
                        let sent = observe(&home, args, &Side::Native);
                        assert_eq!(sent.code, Some(0));
                        assert!(sent.stdout.contains("review%20the%20synthetic"));
                        assert!(sent.stdout.contains("migrate%20the%20synthetic"));
                    }
                    // Compare the recorded PM output with the same no-carry
                    // state by supplying an explicitly empty Thursday plan.
                    restore(&home);
                    let extra = "day/plan-2026-12-03.json";
                    let empty = br#"{"schedule":[]}"#;
                    std::fs::write(home.data.join(extra), empty).unwrap();
                    let mut got = observe_current(&home, args, &Side::Native);
                    let row = file_line(extra, empty);
                    let index = got.files.iter().position(|f| f == &row).unwrap();
                    got.files.remove(index);
                    oracle::compare(&expected, &got, true, "Friday PM without carry");
                }
                continue;
            }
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

    // Since rust-29g a Slack channel and a zone name are served too.
    const WIDE: &[(&str, &[(&str, &str)])] = &[
        (
            "rust28l-pm-slack",
            &[
                ("settings.yaml", "pm_slack: '#synthetic'\n"),
                ("work/tasks.yaml", TASKS),
            ],
        ),
        (
            "rust28l-timezone",
            &[("settings.yaml", "timezone: Etc/UTC\n")],
        ),
    ];
    for &(id, files) in WIDE {
        let home = prepare_setup(&Setup {
            id,
            cli: &[],
            files,
        });
        for args in FORMS {
            assert!(assert_same(&home, args, true, id));
        }
    }

    // Whole-number ratios: Python keeps an `int` median, and writes it
    // without a point. A `true` counts as 1, a `false` not at all.
    const WHOLE: &[(&str, &[(&str, &str)])] = &[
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
            "rust28l-mixed-ratios",
            &[
                ("work/tasks.yaml", TASKS),
                (
                    "metrics.jsonl",
                    "{\"metric\": \"estimate_ratio\", \"value\": 3, \"source\": \"agent\"}\n\
                     {\"metric\": \"estimate_ratio\", \"value\": true}\n\
                     {\"metric\": \"estimate_ratio\", \"value\": false}\n\
                     {\"metric\": \"estimate_ratio\", \"value\": 2.5}\n",
                ),
            ],
        ),
        (
            "rust28l-large-ratio",
            &[
                ("work/tasks.yaml", TASKS),
                (
                    "metrics.jsonl",
                    "{\"metric\": \"estimate_ratio\", \"value\": 40}\n",
                ),
            ],
        ),
    ];
    for &(id, files) in WHOLE {
        let home = prepare_setup(&Setup {
            id,
            cli: &[],
            files,
        });
        for args in FORMS {
            assert!(assert_same(&home, args, true, id));
        }
    }

    // Compare settings with a default home, and retain unrelated hand-overs.
    const SHAPES: &[(&str, &[(&str, &str)])] = &[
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
    for &(id, files) in SHAPES {
        let home = prepare_setup(&Setup {
            id,
            cli: &[],
            files,
        });
        for args in FORMS {
            // `work focus` names only task ids, so links never change it. A
            // home with no task gets an empty plan, with or without the ladder.
            // A setting that careerbrew does not know changes nothing for `work
            // focus` and the grade.
            let reads_known_settings_only =
                id == "rust28l-unknown-key" && ["focus", "pm-grade"].contains(&args[1]);
            if reads_known_settings_only
                || ["rust28l-links", "rust28l-ladder"].contains(&id) && args[0] == "work"
            {
                assert!(assert_same(&home, args, true, id));
                continue;
            }
            // A task with a link is drafted too (#3071). Python has no
            // recorded answer for it here.
            if id == "rust28l-links" {
                let code = observe(&home, args, &Side::Native).code;
                assert_ne!(code, Some(64), "{id}: {args:?}");
                continue;
            }
            match id {
                "rust28l-int-start" => {
                    restore(&home);
                    assert_damage(
                        &home,
                        args,
                        r#"error: settings.yaml, line 1: work_start must be HH:MM, for example 09:00 (fix: careerbrew config set work_start "08:00"). Nothing was changed."#,
                    );
                }
                "rust28l-ladder" if args[1] == "pm-grade" => {
                    let got = observe(&home, args, &Side::Native);
                    assert_eq!(got.code, Some(2));
                    assert_eq!(got.stdout,"error: unknown ladder synthetic-ladder; have ['generic-swe'] (breaks US-88)\n");
                    assert!(got.files.iter().any(|f| f.starts_with("day/log-")));
                }
                "rust28l-unknown-key" | "rust28l-ladder" => {
                    let mut got = observe(&home, args, &Side::Native);
                    assert_eq!(
                        got.code,
                        Some(if args.last() == Some(&"email") { 0 } else { 2 })
                    );
                    restore(&home);
                    // A missing ladder omits the grade from the saved log. Compare
                    // against another missing ladder, not the installed default.
                    let control = if id == "rust28l-ladder" {
                        assert!(!got
                            .events
                            .iter()
                            .any(|event| event.contains("work.ladder_grade")));
                        assert!(got.files.iter().any(|file| file.starts_with("day/log-")));
                        "ladder: other\n"
                    } else {
                        "{}\n"
                    };
                    std::fs::write(home.data.join("settings.yaml"), control).unwrap();
                    let mut default = observe_current(&home, args, &Side::Native);
                    for result in [&mut got, &mut default] {
                        result.files.retain(|f| !f.starts_with("settings.yaml "));
                    }
                    assert_eq!(oracle::result(&got), oracle::result(&default));
                }
                _ => assert_refused(&home, args, id),
            }
        }
    }

    a_home_built_by_the_cli_is_served();
}

/// The day the CLI builds the home (a Wednesday) and the compared day (a
/// Thursday).
const BEFORE: &str = "2026-12-02T10:00:00";
const TODAY: &str = "2026-12-03T10:00:00";

/// Runs one CLI command on the setup home at `now`; returns stdout.
/// `owner` makes `work task` add the task directly, as a terminal run does.
fn setup_run(home: &Home, now: &str, owner: bool, args: &[&str]) -> String {
    let mut cmd = oracle::setup_command(home, args);
    cmd.env("CAREERBREW_NOW", now);
    if owner {
        common::mark_test_owner(&home.data);
        cmd.env("CAREERBREW_TEST_OWNER", "1");
    }
    let done = cmd.output().unwrap();
    assert!(done.status.success(), "setup {args:?}: {done:?}");
    String::from_utf8(done.stdout).unwrap()
}

// Build the complete command list before asking for a saved home. The
// inbox id comes from the previous command and varies between recordings.
type Step = (&'static str, bool, Vec<&'static str>);

fn run(steps: &mut Vec<Step>, owner: bool, args: &[&'static str]) {
    steps.push((BEFORE, owner, args.to_vec()));
}

fn agent_task(steps: &mut Vec<Step>, args: &[&'static str], decide: Option<&'static str>) {
    let mut argv = vec!["work", "task"];
    argv.extend_from_slice(args);
    argv.extend_from_slice(&["--source", "agent"]);
    run(steps, false, &argv);
    if let Some(verb) = decide {
        run(steps, false, &["day", verb, "<inbox>"]);
    }
}

/// Keeps the home as the CLI left it: every compared run starts from it.
fn snapshot(home: &Home) {
    let _ = std::fs::remove_file(home.data.join("logs/events.jsonl"));
    let live = home.home.parent().unwrap();
    let snap = live.with_file_name("snap");
    std::fs::remove_dir_all(&snap).unwrap();
    copy_tree(live, &snap);
}

/// A home the CLI built over a day of use: owner and agent tasks (one
/// agent task still waits in the inbox), two finished tasks with their
/// estimate ratios, the focus, the next step, the PM grade and one
/// watcher cycle (its state, checkpoints, inbox questions and change
/// snapshot). `today` also runs the next step and the focus early on the
/// compared day, so today's plan, log and suggestion row exist too.
/// `dismiss` adds one more agent task the owner dismisses.
fn cli_home(id: &'static str, today: bool, dismiss: bool) -> Home {
    let home = prepare_setup(&Setup {
        id,
        cli: &[],
        files: &[],
    });
    let mut steps = Vec::new();
    run(&mut steps, false, &["config", "set", "work_end", "17:00"]);
    run(
        &mut steps,
        true,
        &[
            "work",
            "task",
            "Ship the synthetic billing export",
            "--impact",
            "5",
            "--hours",
            "2",
            "--competencies",
            "delivery",
            "--due",
            "2026-12-08",
        ],
    );
    run(
        &mut steps,
        true,
        &[
            "work",
            "task",
            "Migrate the synthetic queue",
            "--impact",
            "4",
            "--urgency",
            "4",
            "--hours",
            "3",
        ],
    );
    agent_task(
        &mut steps,
        &[
            "Write a design doc for the synthetic cache",
            "--impact",
            "4",
            "--urgency",
            "2",
            "--hours",
            "1.5",
            "--why",
            "the synthetic cache misses",
        ],
        Some("accept"),
    );
    agent_task(
        &mut steps,
        &[
            "Review the synthetic teammate's change",
            "--hours",
            "0.5",
            "--why",
            "a synthetic review request",
        ],
        Some("accept"),
    );
    agent_task(
        &mut steps,
        &["Small synthetic fix", "--why", "a synthetic lint warning"],
        None,
    );
    agent_task(
        &mut steps,
        &[
            "Tidy the synthetic notes",
            "--hours",
            "1",
            "--why",
            "a synthetic mess",
        ],
        Some("accept"),
    );
    run(
        &mut steps,
        true,
        &["work", "task", "Finished synthetic chore", "--hours", "1"],
    );
    // t006 is the agent's tidy task and t007 the chore: one ratio each.
    run(&mut steps, false, &["work", "done", "t006", "1.5"]);
    run(&mut steps, false, &["work", "done", "t007", "2"]);
    if dismiss {
        agent_task(
            &mut steps,
            &["Odd synthetic idea", "--why", "a synthetic hunch"],
            Some("dismiss"),
        );
    }
    run(&mut steps, false, &["work", "focus"]);
    run(&mut steps, false, &["day", "next"]);
    // The watcher first: with no day log yet it rebuilds the inbox (a goal
    // proposal, competency questions) and writes the log.
    run(&mut steps, false, &["day", "watch", "once"]);
    run(&mut steps, false, &["day", "pm-grade"]);
    if today {
        steps.push(("2026-12-03T09:00:00", false, vec!["day", "next"]));
        steps.push(("2026-12-03T09:00:00", false, vec!["work", "focus"]));
    }
    // The web app's and the notifier's state, which these commands never
    // read.
    let extras = [
        ("day/web.json", "{\"pid\": 1, \"port\": 8799}"),
        ("day/notifications.json", "{\"items\": []}"),
    ];
    seed::seed(&home, serde_json::json!([id, steps, extras]), || {
        let mut last = String::new();
        for (at, owner, args) in &steps {
            let mut argv: Vec<&str> = args.to_vec();
            if argv.last() == Some(&"<inbox>") {
                let inbox = last
                    .split_once("(inbox ")
                    .and_then(|(_, rest)| rest.split_once(';'))
                    .expect("previous task did not return an inbox id")
                    .0;
                *argv.last_mut().unwrap() = inbox;
            }
            last = setup_run(&home, at, *owner, &argv);
        }
        for (rel, text) in extras {
            std::fs::write(home.data.join(rel), text).unwrap();
        }
    });
    snapshot(&home);
    home
}

/// Every data-root file after one run, with sealed files decrypted, so
/// the comparison covers what an encrypted file holds, not only its size.
fn opened(home: &Home, args: &[&str], native: bool) -> Vec<(String, String)> {
    restore(home);
    let done = if native {
        let mut cmd = std::process::Command::new(BIN);
        cmd.args(args);
        base(&mut cmd, home);
        cmd.output().unwrap()
    } else {
        python(home, args)
            .env("CAREERBREW_NATIVE", "off")
            .output()
            .unwrap()
    };
    assert_ne!(done.status.code(), Some(64), "{args:?}: {done:?}");
    std::env::set_var(
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(&home.data),
    );
    std::env::set_var("HOME", &home.home);
    std::env::set_var("CAREERBREW_KEY_FILE", &home.key);
    let ctx = careerbrew_vault::transfer::Context::from_env().unwrap();
    let store = ctx.store();
    let mut rels = Vec::new();
    collect(&home.data, &home.data, &mut rels);
    rels.sort();
    rels.into_iter()
        .filter(|rel| rel != "logs/events.jsonl")
        // Intentional difference (#3234): the empty locks of record writers.
        .filter(|rel| {
            let size = std::fs::symlink_metadata(home.data.join(rel))
                .unwrap()
                .len();
            size > 0 || !PUBLICATION_LOCKS.contains(&rel.as_str())
        })
        .map(|rel| {
            let bytes = store.read_bytes(&home.data.join(&rel), false).unwrap();
            let text = String::from_utf8_lossy(&bytes.unwrap_or_default()).into_owned();
            (rel, text)
        })
        .collect()
}

fn collect(root: &std::path::Path, dir: &std::path::Path, out: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            collect(root, &path, out);
        } else {
            out.push(path.strip_prefix(root).unwrap().display().to_string());
        }
    }
}

/// Homes the CLI itself built, compared on the next day: the native
/// binary must serve every form, alone too, and write the same decrypted
/// files as Python.
fn compare_opened(home: &Home, id: &str, args: &[&str]) {
    let key = format!("opened/{id}/{args:?}");
    let contents = |native| {
        let files = opened(home, args, native);
        let lines: Vec<_> = files
            .iter()
            .map(|(rel, text)| file_line(rel, text.as_bytes()))
            .collect();
        serde_json::json!(lines)
    };
    let expected = oracle::answer(&key, oracle::start(home, args), || contents(false));
    assert_eq!(contents(true), expected, "{id}: {args:?} decrypted files");
}

fn a_home_built_by_the_cli_is_served() {
    for (id, today) in [("rust28l-cli-home", false), ("rust28l-cli-today", true)] {
        strict(TODAY);
        let home = cli_home(id, today, false);
        for args in FORMS {
            assert!(assert_same(&home, args, true, id));
            compare_opened(&home, id, args);
        }
        let mut alone = cli_home("rust28l-cli-no-python", today, false);
        with_env(&mut alone, "CAREERBREW_NATIVE_PYTHON", "/nonexistent");
        for args in FORMS {
            assert!(assert_same(&alone, args, true, "rust28l-cli-no-python"));
        }
    }

    // A dismissed inbox item changes the signal weights, so the order of
    // the open questions: served since rust-29g.
    strict(TODAY);
    let home = cli_home("rust28l-cli-dismissed", false, true);
    for args in FORMS {
        assert!(assert_same(&home, args, true, "rust28l-cli-dismissed"));
        compare_opened(&home, "rust28l-cli-dismissed", args);
    }
}
