//! Recorded controls for the registry census. Each home changes one saved input.
mod common;
#[path = "common/day_home.rs"]
mod day_home;
#[path = "common/oracle.rs"]
mod oracle;
#[allow(dead_code)]
#[path = "common/refresh.rs"]
mod refresh;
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
    ("day start", "work_signin_probe"),
    ("day start --json", "work_signin_probe"),
    ("work standup", "standup_days standup_time standup_tz standup_window standup_minutes standup_proof_minutes standup_me"),
    ("notify status", "project_priority notify_events notify_min_priority notify_quiet_hours notify_daily_cap notify_batch_minutes notify_snooze_minutes notify_backend"),
    ("day send", "pm_send_via"),
    ("day send --via email","pm_email pm_report_title"),
    ("day send --yes --text sample","pm_slack"),
    ("day inbox", "questions_per_day inbox_group_min inbox_expire_done"),
    ("work agent show", "agent_keep_days agent_quiet_minutes"),
    ("work session list --json", "work_session_cap"),
    ("work claim take browser:sample --session sample", "work_claim_minutes"),
    ("work live status", "feed_tool_sources live_source_max_age_minutes"),
    ("work gaps", "pro_data_url"),
    ("work collect", "project_memory_sync"),
    ("ops status", "jobs_scan_daily"),
    ("indie run --json", "indie_roots indie_repos indie_session_model indie_session_effort"),
    ("indie review", "indie_agent_time_command"),
    ("start --no-watch --no-web", "metrics_share"),
    ("start --no-watch --no-refresh", "start_web serve_port web_server"),
    ("start --no-web --no-refresh", "start_watch"),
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

// Conversion, normal YAML, and the reason a command may not expose the
// result. A control with no observable difference is never counted as proof.
fn rule(command: &str, key: &str) -> (&'static str, &'static str, &'static str) {
    match key {
        "work_end" if command == "day wrap" => ("time.fromisoformat(str(x))", "'17:30'", ""),
        "work_end" | "work_start" => ("hour, minute = map(int, x.split(':'))", "'09:00'", ""),
        "work_days" => ("weekday in x", "[0,1,2,3,4]", ""),
        "work_steps" => ("validate(x, 'settings')", "[]", ""),
        "work_step_timeout" => ("step.timeout or x", "30", ""),
        "project_priority" if command == "notify status" => (
            "not read",
            "[demo]",
            "Notification status only reads notification settings.",
        ),
        "work_checkouts" | "project_priority" => ("iterate x or []", "[]", ""),
        "work_signin_probe" if command == "day start --json" => {
            ("shlex.split(x) if x else no probe", "'true'", "")
        }
        "work_signin_probe" => (
            "x or ''",
            "'true'",
            "No browser step needs a sign-in probe in this home.",
        ),
        "work_slow_percent" => ("int(x)", "200", ""),
        "work_wrap_minutes" | "work_claim_minutes" => ("int(x)", "30", ""),
        "work_session_cap" => ("int(x)", "3", ""),
        "agent_keep_days" => ("int(x)", "7", ""),
        "agent_quiet_minutes" => ("int(x)", "60", ""),
        "run_pages" | "notify_events" | "start_watch" | "start_web" => ("bool(x)", "true", ""),
        "selected_team" => ("validate team name without conversion", "'sample'", ""),
        "ladder" => ("lookup by x", "generic-swe", ""),
        "target_level" => (
            "compare level with x",
            "senior",
            "No tasks qualify for a promotion bonus.",
        ),
        "timezone" => ("ZoneInfo(x) if x else local", "Etc/UTC", ""),
        "standup_time" => ("map(int, str(x).split(':'))", "'10:00'", ""),
        "standup_days" => ("{int(d) for d in x or []}", "[0,1,2,3,4]", ""),
        "standup_window" => ("str(x or 'previous-day')", "previous-day", ""),
        "standup_tz" => ("str(x or '') or local zone", "Etc/UTC", ""),
        "standup_minutes" | "standup_proof_minutes" => ("int(x)", "15", ""),
        "standup_me" => ("{str(m).lower() for m in x or []}", "[me]", ""),
        "notify_min_priority"
        | "notify_daily_cap"
        | "notify_batch_minutes"
        | "notify_snooze_minutes" => ("int(x)", "5", ""),
        "notify_backend" => (
            "str(x)",
            "auto",
            "The isolated PATH has no notification backend.",
        ),
        "notify_quiet_hours" => ("str(x or '')", "'19:00-08:00'", ""),
        "pm_send_via" => ("str(x) == 'email'", "email", ""),
        "pm_slack" => ("str(x or '').strip()", "'#sample'", ""),
        "pm_email" => ("str(x)", "'a@example.com'", ""),
        "pm_report_title" => ("str(x)", "'Daily update'", ""),
        "questions_per_day" | "inbox_group_min" => ("int(x)", "5", ""),
        "inbox_expire_done" => (
            "bool(x)",
            "true",
            "There is no completed suggestion to expire.",
        ),
        "feed_tool_sources" => ("iterate x and split each binding", "[]", ""),
        "live_source_max_age_minutes" => (
            "timedelta(minutes=x)",
            "15",
            "No live acquisition has a timestamp to compare.",
        ),
        "pro_data_url" => (
            "str(x or '')",
            "'https://example.com'",
            "An empty assessment has no report link.",
        ),
        "project_memory_sync" => ("bool(x)", "false", "There is no project memory to sync."),
        "jobs_scan_daily" => (
            "bool(x)",
            "false",
            "Operations status depends on installed tools.",
        ),
        "indie_roots" | "indie_repos" => (
            "str(x).split(',')",
            "'sample'",
            "There is no checkout in the synthetic home.",
        ),
        "indie_session_model" => ("str(x)", "opus", ""),
        "indie_session_effort" => ("str(x)", "low", ""),
        "indie_agent_time_command" => (
            "str(x or '')",
            "'true'",
            "No active project requests tool time.",
        ),
        "metrics_share" => ("bool(x)", "false", "The home has no metrics consent."),
        "serve_port" => ("int(x)", "8765", ""),
        "web_server" => (
            "not read",
            "native",
            "The pinned server chooses by build availability, ignoring the saved kind.",
        ),
        _ => panic!("missing conversion for {key}"),
    }
}

const PROJECT: &str = "projects:\n  demo: {title: Demo}\n";
const SESSION: &str = r#"{"claims":[],"sessions":[{"day":"2026-12-03","ended":"","id":"sample","project":"demo","started":"2026-12-03T09:00:00+00:00"}]}"#;

fn cases(command: &str, key: &str) -> Vec<&'static str> {
    let mut values = VALUES.to_vec();
    values.push("false");
    if key == "work_end" && command == "day wrap" {
        values.push(r#""1730""#);
    }
    if key == "work_wrap_minutes" {
        values.push("3.0");
    }
    if matches!(
        key,
        "standup_days"
            | "standup_me"
            | "project_priority"
            | "work_days"
            | "feed_tool_sources"
            | "work_checkouts"
    ) {
        values.push(r#""01234""#);
    }
    let normal = rule(command, key).1;
    if !values.contains(&normal) {
        values.push(normal);
    }
    values
}

fn prefix_for(command: &str, key: &str) -> &'static str {
    match (command, key) {
        ("day start", "work_signin_probe") => "work_steps: [sample]\n",
        ("day start --json", "work_signin_probe") => {
            "work_steps: [{step: sample, uses: [browser:sample]}]\n"
        }
        _ => "",
    }
}

fn set_one(h: &Home, command: &str, key: &str, value: &str, port: u16) -> Option<std::fs::File> {
    use std::fs;
    restore(h);
    let mut prefix = prefix_for(command, key);
    let mut lock = None;
    if key == "work_claim_minutes" {
        fs::create_dir_all(h.data.join("work")).unwrap();
        fs::write(h.data.join("work/projects.yaml"), PROJECT).unwrap();
        fs::write(h.data.join("work/sessions.json"), SESSION).unwrap();
    }
    if matches!(
        key,
        "start_web" | "start_watch" | "serve_port" | "web_server"
    ) {
        prefix = "run_pages: false\n";
        let day = h.data.join("day");
        fs::create_dir_all(&day).unwrap();
        if key == "start_watch" {
            let file = fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(day.join("watch.lock"))
                .unwrap();
            file.lock().unwrap();
            lock = Some(file);
        } else {
            fs::write(day.join("web-token.json"), refresh::TOKEN).unwrap();
            fs::write(
                day.join("web.json"),
                format!(r#"{{"pid":1,"port":{port},"kind":"native"}}"#),
            )
            .unwrap();
        }
    }
    fs::write(
        h.data.join("settings.yaml"),
        format!("{prefix}{key}: {value}\n"),
    )
    .unwrap();
    lock
}

fn output_digest(key: &str, text: &str) -> String {
    let stable = match key {
        "start_watch" => text
            .lines()
            .find(|s| s.contains("day watcher:"))
            .unwrap_or("off"),
        "start_web" | "web_server" | "serve_port" => text
            .lines()
            .find(|s| s.contains("web app:"))
            .unwrap_or("off"),
        _ => text,
    };
    careerbrew_day::sha256_hex(stable)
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
    let port = refresh::fake_web();
    let mut fixtures = vec![];
    for &(command, keys) in READERS {
        for key in keys.split_whitespace() {
            fixtures.push(json!([
                command,
                key,
                prefix_for(command, key),
                rule(command, key),
                cases(command, key)
            ]));
        }
    }
    let inputs = json!([
        oracle::start(&h, &[]),
        fixtures,
        PROJECT,
        SESSION,
        refresh::TOKEN
    ]);
    let table = oracle::answer("settings-table", inputs, || {
        let mut rows = json!({});
        for &(command, keys) in READERS {
            let args = command.split_whitespace().collect::<Vec<_>>();
            for key in keys.split_whitespace() {
                let (conversion, normal, reason) = rule(command, key);
                let mut answers = json!({});
                for value in cases(command, key) {
                    let _lock = set_one(&h, command, key, value, port);
                    let output = python(&h, &args)
                        .env("CAREERBREW_NATIVE", "off")
                        .output()
                        .unwrap();
                    let traceback = String::from_utf8_lossy(&output.stderr).contains("Traceback");
                    let result = observation(&h, output);
                    let mut row = json!({"code":result.code,"traceback":traceback});
                    if !traceback
                        && !matches!(
                            key,
                            "jobs_scan_daily" | "metrics_share" | "indie_agent_time_command"
                        )
                    {
                        row["output"] = json!(output_digest(key, &result.stdout));
                    }
                    answers[value] = row;
                }
                let observed = answers
                    .as_object()
                    .unwrap()
                    .values()
                    .any(|row| row != &answers[normal]);
                let why = if observed { "" } else { reason };
                rows[command][key] =
                    json!({"conversion":conversion,"normal":normal,"reason":why,"answers":answers});
            }
        }
        rows
    });

    assert!(table.is_object());
}
