//! Recorded controls for the registry census. Each home changes one saved input.
mod common;
#[path = "common/day_home.rs"]
mod day_home;
#[path = "common/oracle.rs"]
mod oracle;
use common::*;

fn check(id: &'static str, file: &'static str, text: &'static str, commands: &[&[&str]]) {
    strict("2026-12-03T10:00:00");
    let mut h = oracle::prepare_setup(&Setup {
        id,
        cli: &[],
        files: Box::leak(Box::new([(".plaintext", ""), (file, text)])),
    });
    day_home::day_tools(&mut h);
    for args in commands {
        if id == "invalid-team" {
            // Keep Python's status and words. The damaged setting must not emit cli.error.
            let expected = if oracle::recording() {
                let result = oracle::result(&observe(&h, args, &Side::Python));
                oracle::record(
                    &oracle::next_case(),
                    serde_json::json!({"start":oracle::start(&h,args),"args":args,"label":id,"served":true,"python":result}),
                );
                result
            } else {
                oracle::replay_case(&h, args, id)["python"].take()
            };
            let native = observe(&h, args, &Side::Native);
            let actual = oracle::result(&native);
            for field in ["code", "stdout", "files"] {
                assert_eq!(actual[field], expected[field]);
            }
            assert!(native.events.is_empty());
        } else {
            assert!(oracle::assert_same(&h, args, true, id));
        }
    }
}

#[test]
fn settings_have_command_specific_effects() {
    let send = &["day", "send"][..];
    let email = &["day", "send", "--via", "email"][..];
    let grade = &["day", "pm-grade"][..];
    let run = &["day", "run"][..];
    let plan = &["day", "plan"][..];
    for (id, text, commands) in [
        (
            "unknown",
            "synthetic_unknown: 1\n",
            &[send, email, run, plan][..],
        ),
        ("truthy-pages", "run_pages: 1\n", &[plan, run]),
        ("empty-mail", "pm_email:\n", &[plan]),
        ("unused-limit", "agent_keep_days: yes\n", &[plan]),
        ("invalid-team", "selected_team: 3\n", &[plan]),
        (
            "unknown-ladder",
            "ladder: synthetic-ladder\n",
            &[&["work", "gaps"]],
        ),
        (
            "unknown-level",
            "target_level: synthetic-level\n",
            &[&["work", "plan"]],
        ),
        ("unused-hour", "work_start: 480\n", &[run]),
        (
            "missing-ladder",
            "ladder: synthetic-ladder\n",
            &[grade, send, email, run, plan],
        ),
        (
            "missing-level",
            "target_level: synthetic-level\n",
            &[grade, send],
        ),
        (
            "missing-team",
            "selected_team: synthetic-team\n",
            &[send, run],
        ),
        ("missing-role", "role: synthetic-role\n", &[send, run]),
        ("title", "pm_report_title: 3\n", &[email]),
        ("single-priority", "project_priority: sample\n", &[plan]),
        ("empty-zone", "timezone:\n", &[send]),
        ("boolean", "backup_targets: yes\n", &[run]),
    ] {
        check(id, "settings.yaml", text, commands);
    }
}

#[test]
fn work_records_keep_unknown_fields() {
    check(
        "task-key",
        "work/tasks.yaml",
        "synthetic_unknown: 1\n",
        &[&["day", "plan"]],
    );
    check(
        "source-key",
        "work/sources.yaml",
        "synthetic_unknown: 1\n",
        &[&["work", "collect"]],
    );
    check(
        "connector-key",
        "work/connectors.yaml",
        "synthetic_unknown: 1\n",
        &[&["connectors", "list"]],
    );
    check(
        "connector-field",
        "work/connectors.yaml",
        "connectors:\n- {kind: slack, token: 'env:CB_SYNTHETIC', synthetic_unknown: 1}\n",
        &[&["connectors", "list"]],
    );
    check(
        "team-key",
        "work/team.yaml",
        "synthetic_unknown: 1\n",
        &[&["work", "team", "list"]],
    );
}

#[test]
fn invalid_wrap_hour_is_private_and_writes_no_event() {
    strict("2026-12-03T10:00:00");
    let h = oracle::prepare_setup(&Setup {
        id: "private-hour",
        cli: &[],
        files: &[(".plaintext", ""), ("settings.yaml", "work_end: 987654\n")],
    });
    assert_damage(&h,&["day","wrap"],"error: settings.yaml, line 1: work_end must be HH:MM, for example 09:00 (fix: careerbrew config set work_end \"08:00\"). Nothing was changed.");
}

#[test]
fn numeric_work_hours_stop_planning_before_writes() {
    strict("2026-12-03T10:00:00");
    for args in [
        &["day", "send"][..],
        &["day", "plan"],
        &["day", "pm-grade"],
        &["work", "focus"],
    ] {
        let h = oracle::prepare_setup(&Setup {
            id: "numeric-hour",
            cli: &[],
            files: &[(".plaintext", ""), ("settings.yaml", "work_start: 480\n")],
        });
        assert_damage(&h,args,"error: settings.yaml, line 1: work_start must be HH:MM, for example 09:00 (fix: careerbrew config set work_start \"08:00\"). Nothing was changed.");
    }
}

#[test]
fn a_repair_uses_the_original_settings_and_rechecks_the_saved_file() {
    strict("2026-12-03T10:00:00");
    let h = oracle::prepare_setup(&Setup {
        id: "unquoted-time",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "agent_keep_days: yes\nwork_start: 8:00\n"),
        ],
    });
    assert_damage(&h, &["day","plan"], "error: settings.yaml, line 2: work_start must be HH:MM, for example 09:00 (fix: careerbrew config set work_start \"08:00\"). Nothing was changed.");
    assert_eq!(
        observe(&h, &["config", "set", "work_start", "08:00"], &Side::Native).code,
        Some(0)
    );
    assert_eq!(
        observe_current(&h, &["day", "plan"], &Side::Native).code,
        Some(0)
    );
    assert_damage(&h,&["work","agent","show"], "error: settings.yaml, line 1: agent_keep_days must be a whole number from 1 to 90 (fix: careerbrew config set agent_keep_days 7). Nothing was changed.");
}

#[test]
fn a_scalar_checkout_cannot_refresh_one_directory_per_letter() {
    strict("2026-12-03T10:00:00");
    let h = oracle::prepare_setup(&Setup {
        id: "scalar-checkout",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "work_checkouts: sample\n"),
        ],
    });
    for args in [&["day", "run", "--json"][..], &["day", "start"]] {
        assert_damage(&h, args, "error: settings.yaml, line 1: work_checkouts must be a list containing careerbrew (its own checkout) or full paths such as ~/apps/notes (fix: careerbrew config set work_checkouts careerbrew). Nothing was changed.");
    }
}

// Each row runs the actual consumer, not config show. A zero in a clock
// field and a zero in a window field need not have the same meaning.
const READERS: &[(&str, &str)] = &[
    ("day wrap", "work_end work_wrap_minutes"),
    ("day plan", "work_start work_end work_days run_pages selected_team ladder target_level project_priority timezone"),
    ("day run --json", "work_steps work_checkouts work_step_timeout work_slow_percent"),
    ("day start --json", "work_signin_probe"),
    ("work standup", "standup_days standup_time standup_tz standup_window standup_minutes standup_proof_minutes standup_me"),
    ("notify status", "notify_events notify_min_priority notify_quiet_hours notify_daily_cap notify_batch_minutes notify_snooze_minutes notify_backend"),
    ("day send", "pm_send_via pm_email pm_slack pm_report_title"),
    ("day inbox", "questions_per_day inbox_group_min inbox_expire_done"),
    ("work agent show", "agent_keep_days agent_quiet_minutes"),
    ("work session list", "work_session_cap"),
    ("work claim take topic --session sample", "work_claim_minutes"),
    ("work live status", "feed_tool_sources live_source_max_age_minutes"),
    ("work gaps", "pro_data_url"),
    ("work collect", "project_memory_sync"),
    ("ops status", "jobs_scan_daily"),
    ("indie run --json", "indie_roots indie_repos indie_session_model indie_session_effort"),
    ("indie review", "indie_agent_time_command"),
    ("start --no-watch --no-web", "metrics_share"),
    ("start --no-watch --no-web --no-refresh", "start_watch start_web serve_port web_server"),
];
const VALUES: &[&str] = &[
    "0",
    "1",
    "3",
    "17",
    "yes",
    r#""""#,
    "null",
    "[]",
    "{}",
    r#""sample""#,
];

fn set_one(h: &Home, key: &str, value: &str) {
    restore(h);
    std::fs::write(h.data.join("settings.yaml"), format!("{key}: {value}\n")).unwrap();
}

#[test]
fn saved_setting_reader_table() {
    use serde_json::json;
    strict("2026-12-03T10:00:00");
    let mut h = oracle::prepare_setup(&Setup {
        id: "settings-table",
        cli: &[],
        files: &[(".plaintext", "")],
    });
    day_home::day_tools(&mut h);
    let inputs = json!([oracle::start(&h, &[]), READERS, VALUES]);
    let table = oracle::answer("settings-table", inputs, || {
        let mut rows = json!({});
        for &(command, keys) in READERS {
            let args = command.split_whitespace().collect::<Vec<_>>();
            for key in keys.split_whitespace() {
                for value in VALUES {
                    set_one(&h, key, value);
                    let output = python(&h, &args)
                        .env("CAREERBREW_NATIVE", "off")
                        .output()
                        .unwrap();
                    let traceback = String::from_utf8_lossy(&output.stderr).contains("Traceback");
                    let result = observation(&h, output);
                    let mut row = json!({"code":result.code,"traceback":traceback});
                    // Startup and status summaries include live process information.
                    if !traceback
                        && !matches!(
                            command,
                            "ops status"
                                | "start --no-watch --no-web"
                                | "start --no-watch --no-web --no-refresh"
                                | "indie review"
                        )
                    {
                        row["output"] = json!(careerbrew_day::sha256_hex(&result.stdout));
                    }
                    rows[command][key][*value] = row;
                }
            }
        }
        rows
    });
    let mut differences = vec![];
    for &(command, keys) in READERS {
        let args = command.split_whitespace().collect::<Vec<_>>();
        for key in keys.split_whitespace() {
            for &value in VALUES {
                let row = &table[command][key][value];
                set_one(&h, key, value);
                let before = data_tree(&h.data);
                let native = observe_current(&h, &args, &Side::Native);
                let case = format!("{command} {key}={value}");
                // A boolean used as a count and a path split into letters are
                // unsafe even if the reference happened to finish successfully.
                let count = matches!(
                    careerbrew_purevec::setting_type(key),
                    Some(careerbrew_purevec::SettingType::Number { .. })
                ) && !matches!(
                    key,
                    "work_step_timeout"
                        | "work_claim_minutes"
                        | "live_source_max_age_minutes"
                        | "work_session_cap"
                        | "serve_port"
                );
                let unsafe_value =
                    count && value == "yes" || key == "work_checkouts" && value == r#""sample""#;
                // The reference quotes the offending text in conversion errors.
                let private_error = row["code"] == 2
                    && (count
                        || matches!(
                            key,
                            "work_start"
                                | "work_end"
                                | "standup_time"
                                | "standup_tz"
                                | "timezone"
                                | "notify_quiet_hours"
                        )
                        || key == "standup_days" && value == r#""sample""#);
                if row["traceback"] == true || unsafe_value || private_error {
                    if native.code != Some(1)
                        || !native.stdout.is_empty()
                        || !native.events.is_empty()
                        || data_tree(&h.data) != before
                    {
                        differences.push(format!(
                            "{case}: expected clean stop, got {:?}",
                            native.code
                        ));
                    }
                } else if json!(native.code) != row["code"]
                    || row["output"]
                        .as_str()
                        .is_some_and(|digest| careerbrew_day::sha256_hex(&native.stdout) != digest)
                {
                    differences.push(format!(
                        "{case}: expected {}, got {:?}, output {}",
                        row["code"],
                        native.code,
                        careerbrew_day::sha256_hex(&native.stdout)
                    ));
                }
            }
        }
    }
    assert!(differences.is_empty(), "{}", differences.join("\n"));
}
