//! Commands whose documented handovers escaped the ledger (#3490).
mod common;

use common::{native_checkout, native_command, prepare_setup, strict, Setup};

#[test]
fn backup_rejects_a_named_user_and_day_start_accepts_the_port() {
    strict("2026-11-30T09:00:00");
    for (args, settings, code, words) in [
        (
            &["backup", "create"][..],
            "backup_targets: ['~nonexistent3490/test']\n",
            2,
            "paths starting with ~name/ are unsupported",
        ),
        (
            &["day", "start", "--update-only"][..],
            "serve_port: 8123\n",
            1,
            "updated: no",
        ),
    ] {
        let home = prepare_setup(&Setup {
            id: "command-settings",
            cli: &[],
            files: &[(".plaintext", "")],
        });
        std::fs::write(home.data.join("settings.yaml"), settings).unwrap();
        // No Git executable or network access for the update check.
        let out = native_command(&home, args)
            .env("PATH", &home.home)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(code), "{out:?}");
        assert!(
            String::from_utf8_lossy(&out.stdout).contains(words),
            "{out:?}"
        );
    }
}

#[test]
fn standalone_planners_redact_across_legacy_line_breaks() {
    strict("2026-11-30T09:00:00");
    for (verb, words) in [
        ("plan", "09:00-10:00  [REDACTED]"),
        ("next", "next: Work on [REDACTED] now"),
    ] {
        let home = prepare_setup(&Setup {
            id: "legacy-lines",
            cli: &[],
            files: &[
                (".plaintext", ""),
                ("settings.yaml", "timezone: UTC\nrun_pages: false\n"),
                (
                    "work/tasks.yaml",
                    "tasks: [{id: \"two\\nlines\", title: Test}]\n",
                ),
                ("sensitive-terms.txt", "twolines\n"),
            ],
        });
        let out = native_command(&home, &["day", verb]).output().unwrap();
        assert_eq!(out.status.code(), Some(0), "{out:?}");
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(
            text.contains(words) && !text.contains("two\nlines"),
            "{text}"
        );
    }
}

#[test]
fn next_redacts_a_saved_multiline_reason() {
    strict("2026-11-30T09:00:00");
    let home = prepare_setup(&Setup {
        id: "saved-reason",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: UTC\nrun_pages: false\n"),
            ("work/tasks.yaml", "tasks: [{id: t001, title: Test}]\n"),
            ("sensitive-terms.txt", "twolines\n"),
            (
                "day/plan-2026-11-30.json",
                r#"{"schedule":[{"task":"t001","reason":"two\nlines","start":"2026-11-30T09:00:00","end":"2026-11-30T10:00:00"}]}"#,
            ),
        ],
    });
    let out = native_command(&home, &["day", "next"]).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("why: [REDACTED]"),
        "{out:?}"
    );
}

#[test]
fn start_accepts_dated_pm_records() {
    strict("2026-11-30T09:00:00");
    for (path, content) in [
        ("day/pm-2026-11-30.md", "Draft\n"),
        ("day/pm-sent-2026-11-30.md", "Draft\n"),
        ("day/pm-sending-2026-11-30.json", "{}"),
    ] {
        let mut home = prepare_setup(&Setup {
            id: "dated-update",
            cli: &[],
            files: &[
                (".plaintext", ""),
                ("settings.yaml", "timezone: UTC\nrun_pages: false\n"),
            ],
        });
        native_checkout(&mut home);
        std::fs::create_dir_all(home.data.join("day")).unwrap();
        let file = home.data.join(path);
        std::fs::write(&file, content).unwrap();
        let out = native_command(&home, &["start", "--no-refresh", "--no-web", "--no-watch"])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(0), "{path}: {out:?}");
        assert!(String::from_utf8_lossy(&out.stdout).contains("data root:"));
        assert_eq!(std::fs::read_to_string(file).unwrap(), content);
    }
}

#[test]
fn empty_week_stops_focus_but_measure_can_report_no_data() {
    strict("2026-11-30T09:00:00");
    let home = prepare_setup(&Setup {
        id: "empty-week",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: UTC\nwork_days: []\n"),
        ],
    });
    for (verb, code, words) in [
        (
            "focus",
            1,
            "No workdays are set. Add at least one day to work_days",
        ),
        (
            "measure",
            0,
            "days_behind no data\ndays_behind_reason days_behind: no workday outcome recorded",
        ),
    ] {
        let out = native_command(&home, &["work", verb]).output().unwrap();
        assert_eq!(out.status.code(), Some(code), "{verb}: {out:?}");
        assert!(
            String::from_utf8_lossy(&out.stdout).contains(words),
            "{verb}: {out:?}"
        );
    }
}

#[test]
fn startup_refresh_without_tasks_accepts_default_knowledge_at_every_step() {
    strict("2026-11-30T09:00:00");
    let mut home = prepare_setup(&Setup {
        id: "startup-refresh-no-tasks",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: UTC\nrun_pages: false\n"),
        ],
    });
    native_checkout(&mut home);
    assert!(!home.data.join("work/tasks.yaml").exists());
    let out = native_command(&home, &["start", "--no-web", "--no-watch"])
        .env("CAREERBREW_EXTRA_KNOWLEDGE", "1")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let events = std::fs::read_to_string(home.data.join("logs/events.jsonl")).unwrap();
    assert!(events.contains("\"day.inbox\""), "{events}");
    assert!(!events.contains("\"day.source.error\""), "{events}");
}

#[test]
fn explicit_default_knowledge_keeps_the_day_native() {
    strict("2026-11-30T09:00:00");
    for (command, code, words) in [
        ("day log", 0, "log for "),
        ("day send", 2, "not sent: add --yes"),
        ("day pm-grade", 0, "ladder generic-swe"),
        ("day plan", 0, "plan for "),
        ("day next", 0, "next:"),
        ("day end", 0, "PM draft"),
        ("work focus", 0, "Right now:"),
        ("start --no-refresh --no-web --no-watch", 0, "data root:"),
        ("start --no-web --no-watch", 0, "data root:"),
    ] {
        for draft in [false, true] {
            if draft && command != "start --no-web --no-watch" {
                continue;
            }
            let mut home = prepare_setup(&Setup {
                id: "explicit-knowledge",
                cli: &[],
                files: &[
                    (".plaintext", ""),
                    ("settings.yaml", "timezone: UTC\nrun_pages: false\n"),
                    ("work/tasks.yaml", "tasks: [{id: t001, title: Check}]\n"),
                ],
            });
            native_checkout(&mut home);
            if draft {
                std::fs::create_dir_all(home.data.join("day")).unwrap();
                std::fs::write(home.data.join("day/pm-2026-11-30.md"), "Draft\n").unwrap();
            }
            let args = command.split_whitespace().collect::<Vec<_>>();
            let out = native_command(&home, &args)
                .env("CAREERBREW_EXTRA_KNOWLEDGE", "1")
                .output()
                .unwrap();
            assert_eq!(out.status.code(), Some(code), "{command}: {out:?}");
            assert!(
                String::from_utf8_lossy(&out.stdout).contains(words),
                "{command}: {out:?}"
            );
        }
    }
}

#[test]
fn watcher_names_invalid_quiet_hours() {
    strict("2026-11-30T09:00:00");
    let mut home = prepare_setup(&Setup {
        id: "watch-quiet-hours",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "settings.yaml",
                "timezone: UTC\nnotify_quiet_hours: '25:00-08:00'\n",
            ),
        ],
    });
    native_checkout(&mut home);
    let out = native_command(&home, &["day", "watch", "once"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("notify_quiet_hours must be HH:MM-HH:MM"),
        "{out:?}"
    );
}

#[test]
fn corporate_weekly_metrics_include_readiness() {
    strict("2026-11-30T09:00:00");
    let mut home = prepare_setup(&Setup {
        id: "weekly-readiness",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: UTC\n"),
            ("machine.yaml", "role: corporate\n"),
        ],
    });
    native_checkout(&mut home);
    let out = native_command(&home, &["metrics", "weekly", "--dry-run"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let text = String::from_utf8_lossy(&out.stdout);
    for key in ["readiness_passed", "readiness_total"] {
        assert!(text.contains(key), "{text}");
    }
}

#[test]
fn day_plan_ignores_malformed_send_impact_fields() {
    strict("2026-11-30T09:00:00");
    let home = prepare_setup(&Setup {
        id: "plan-impact",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: UTC\nrun_pages: false\n"),
            (
                "work/tasks.yaml",
                "tasks: [{id: t001, title: Test, expected_impact: wrong, measured_impact: [1]}]\n",
            ),
        ],
    });
    let out = native_command(&home, &["day", "plan"]).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("09:00-10:00  t001"),
        "{out:?}"
    );
}

#[test]
fn render_refuses_nontext_work_day_fields() {
    strict("2026-11-30T09:00:00");
    let home = prepare_setup(&Setup {
        id: "render-text-fields",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: UTC\nrun_pages: false\n"),
        ],
    });
    std::fs::create_dir_all(home.data.join("day")).unwrap();
    let file = home.data.join("day/work-2026-11-30.json");
    for field in ["summary", "link", "step"] {
        let mut day = serde_json::json!({
            "day": "2026-11-30", "handled": {}, "rows": [{
                "step": "/careerbrew", "status": "done", "at": "2026-11-30T08:15:00+00:00",
                "seconds": 900, "summary": "Note", "link": ""
            }]
        });
        day["rows"][0][field] = 42.into();
        let saved = day.to_string();
        std::fs::write(&file, &saved).unwrap();
        let out = native_command(&home, &["day", "render"]).output().unwrap();
        assert_eq!(out.status.code(), Some(64), "{field}: {out:?}");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), saved);
    }
}

#[test]
fn saved_due_dates_keep_the_python_log_on_start_and_day_log() {
    let records: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/day_log.json")).unwrap();
    let case = records["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "tasks")
        .unwrap();
    strict(case["now"].as_str().unwrap());
    // Both dates are beyond the Python fixture's urgency and risk windows.
    // The planned task must still appear in the same place in the full log.
    for due in ["20261210", "2026-W50-2"] {
        let mut tasks: serde_json::Value =
            serde_json::from_str(case["files"]["work/tasks.yaml"].as_str().unwrap()).unwrap();
        tasks["tasks"][2]["due"] = due.into();
        for args in [
            &["day", "log"][..],
            &["start", "--no-web", "--no-watch", "--no-refresh"],
            &["start", "--no-web", "--no-watch"],
        ] {
            let mut home = prepare_setup(&Setup {
                id: "saved-due-log",
                cli: &[],
                files: &[
                    (".plaintext", ""),
                    // The recorded day log has no inbox questions. Keep a refresh
                    // from adding promotion questions for the four fixture tasks.
                    (
                        "settings.yaml",
                        "timezone: America/New_York\nrun_pages: false\nquestions_per_day: 0\n",
                    ),
                    ("work/tasks.yaml", ""),
                ],
            });
            native_checkout(&mut home);
            std::fs::write(home.data.join("work/tasks.yaml"), tasks.to_string()).unwrap();
            let out = native_command(&home, args).output().unwrap();
            assert_eq!(out.status.code(), Some(0), "{due} {args:?}: {out:?}");
            let log = std::fs::read_to_string(home.data.join("day/log-2026-11-05.md")).unwrap();
            assert!(
                log.contains("- t003 Read the cache paper (added by agent: see #9)"),
                "{log}"
            );
            assert_eq!(log, case["log"].as_str().unwrap(), "{due} {args:?}");
        }
    }
}

#[test]
fn saved_due_dates_work_for_unsaved_historical_logs_and_planner_commands() {
    strict("2026-12-04T09:00:00");
    for due in ["20261203", "2026-W49-4"] {
        for (command, code) in [
            ("day log --date 2026-12-03", 0),
            ("work focus", 0),
            ("day pm-grade", 0),
            ("day send", 2),
            ("day watch once", 0),
            ("start --no-web --no-watch", 0),
        ] {
            let mut home = prepare_setup(&Setup {
                id: "dated-due-log",
                cli: &[],
                files: &[
                    (".plaintext", ""),
                    (
                        "settings.yaml",
                        "timezone: UTC\nrun_pages: false\nquestions_per_day: 0\n",
                    ),
                    ("work/tasks.yaml", ""),
                ],
            });
            native_checkout(&mut home);
            let tasks =
                serde_json::json!({"tasks": [{"id": "t001", "title": "Draft notes", "due": due}]});
            std::fs::write(home.data.join("work/tasks.yaml"), tasks.to_string()).unwrap();
            assert!(!home.data.join("day/log-2026-12-03.md").exists());
            let args = command.split_whitespace().collect::<Vec<_>>();
            let out = native_command(&home, &args).output().unwrap();
            assert_eq!(out.status.code(), Some(code), "{due} {command}: {out:?}");
            if command == "work focus" {
                assert!(out.stdout.starts_with(b"Right now: t001\n"), "{out:?}");
                // Focus saves the plan. Render its log in the same home.
                let log = native_command(&home, &["day", "log"]).output().unwrap();
                assert_eq!(log.status.code(), Some(0), "{log:?}");
            }
            let (path, expected) = if command.starts_with("day log") {
                ("day/log-2026-12-03.md", "- t001 Draft notes")
            } else {
                (
                    "day/log-2026-12-04.md",
                    "- Nothing left for 2026-12-07: today's plan holds every open task.",
                )
            };
            let log = std::fs::read_to_string(home.data.join(path)).unwrap();
            assert!(
                log.lines().any(|line| line == expected),
                "{due} {command}: {log}"
            );
        }
    }
}
