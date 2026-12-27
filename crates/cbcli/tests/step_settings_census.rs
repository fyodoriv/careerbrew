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
        assert!(oracle::assert_same(&h, args, true, id));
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
