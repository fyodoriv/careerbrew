//! Every value that `config set` or `telemetry on` accepts also works in the
//! day commands (#3082). Each case runs `day start`, `day check`, `day update`
//! and `day render`, and expects the exit codes of the same day without the
//! setting. Python read a hand-written work step or a time zone differently in
//! places: docs/rust-migration.md names these intentional differences.
mod common;

use common::*;

const NOW: &str = "2026-11-20T11:00:00";

const BASE: &[(&str, &str)] = &[
    ("ladder", "generic-swe"),
    ("target_level", "senior"),
    ("backup_targets", "[~/Backups/careerbrew]"),
    ("start_web", "false"),
    ("start_watch", "false"),
    ("work_steps", "[/alpha]"),
];

const DAY: &[&[&str]] = &[
    &["day", "start"],
    &["day", "check"],
    &["day", "update", "/alpha", "--status", "done"],
    &["day", "render"],
];

fn home(settings: &[(&str, &str)], codex: Option<&str>) -> Home {
    let h = day_tools(prepare_setup(&Setup {
        id: "day-settings-3082",
        cli: &[],
        files: &[(".plaintext", "")],
    }));
    let mut text: String = BASE
        .iter()
        .filter(|(key, _)| settings.iter().all(|(own, _)| own != key))
        .chain(settings)
        .map(|(key, value)| format!("{key}: {value}\n"))
        .collect();
    text.push('\n');
    std::fs::create_dir_all(&h.data).unwrap();
    std::fs::write(h.data.join("settings.yaml"), text).unwrap();
    if let Some(codex) = codex {
        std::fs::create_dir_all(h.home.join(".codex")).unwrap();
        std::fs::write(h.home.join(".codex/config.toml"), codex).unwrap();
    }
    h
}

fn run(h: &Home, args: &[&str]) -> (i32, String) {
    let out = native_command(h, args)
        .env("CAREERBREW_NOW", NOW)
        .env("TZ", "UTC")
        .output()
        .unwrap();
    let mut said = String::from_utf8_lossy(&out.stdout).into_owned();
    said.push_str(&String::from_utf8_lossy(&out.stderr));
    (out.status.code().unwrap(), said)
}

/// The exit code and output of each day command, in order.
fn day(h: &Home) -> Vec<(i32, String)> {
    DAY.iter().map(|args| run(h, args)).collect()
}

/// The day commands that a setting or a file changes.
fn changed(plain: &[(i32, String)], h: &Home, label: &str) -> Vec<String> {
    day(h)
        .iter()
        .zip(plain)
        .zip(DAY)
        .filter(|((got, want), _)| got.0 != want.0)
        .map(|((got, want), args)| {
            format!(
                "{label}: {args:?} gave {}, not {}: {}",
                got.0, want.0, got.1
            )
        })
        .collect()
}

fn plain_day() -> Vec<(i32, String)> {
    let plain = day(&home(&[], None));
    for ((code, said), args) in plain.iter().zip(DAY) {
        assert_ne!(*code, 64, "{args:?}: {said}");
    }
    plain
}

fn all_work(cases: &[&[(&str, &str)]]) {
    let plain = plain_day();
    let failed: Vec<String> = cases
        .iter()
        .flat_map(|case| changed(&plain, &home(case, None), &format!("{case:?}")))
        .collect();
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

#[test]
fn the_day_runs_with_usage_data_on_or_off() {
    all_work(&[
        &[("telemetry_consent", "'yes'")],
        &[("telemetry_consent", "'no'")],
        &[("telemetry_consent", "yes")],
    ]);
}

#[test]
fn the_day_runs_in_a_time_zone_that_is_not_the_computers() {
    all_work(&[
        &[("timezone", "Asia/Tokyo")],
        &[("timezone", "Europe/Berlin")],
        &[("timezone", "America/New_York")],
    ]);
}

#[test]
fn the_day_runs_with_each_work_step_field() {
    all_work(&[
        &[("work_steps", "[{step: /alpha, operator_turn: true}]")],
        &[("work_steps", "[{step: /alpha, operatorTurn: false}]")],
        &[("work_steps", "[{step: /alpha, long_running: true}]")],
        &[("work_steps", "[{step: /alpha, longRunning: false}]")],
        &[("work_steps", "[{step: /alpha, timeout: 1440}]")],
        &[(
            "work_steps",
            "[/alpha, {step: /beta, teams: [core], oncall: true}]",
        )],
        &[("work_steps", "[{step: /alpha, uses: ['browser:sample']}]")],
        &[("work_steps", "[{step: /alpha, about: Say what changed}]")],
    ]);
}

#[test]
fn the_day_runs_with_each_end_of_a_setting_range() {
    all_work(&[
        &[("work_step_timeout", "1")],
        &[("work_step_timeout", "1440")],
        &[("work_slow_percent", "110")],
        &[("work_slow_percent", "1000")],
        &[("work_start", "'00:00'"), ("work_end", "'23:59'")],
        &[("work_wrap_minutes", "0")],
        &[("work_wrap_minutes", "240")],
        &[("work_days", "[0, 6]")],
        &[("agent_keep_days", "1")],
        &[("agent_keep_days", "90")],
        &[("work_session_cap", "1")],
        &[("work_session_cap", "20")],
        &[("live_source_max_age_minutes", "1")],
        &[("live_source_max_age_minutes", "10080")],
        &[("run_pages", "false")],
        &[("run_pages", "true")],
        &[("project_priority", "[alpha]")],
        &[("feed_tool_sources", "[alpha]")],
        &[("pm_report_title", "Weekly")],
    ]);
}

#[test]
fn a_codex_settings_file_may_hold_any_letter() {
    let ascii = "# a note - cafe\nmodel = \"sample\"\n";
    let other = "# a note \u{2014} caf\u{e9}\nmodel = \"sample\"\n";
    let plain = day(&home(&[], Some(ascii)));
    let failed = changed(&plain, &home(&[], Some(other)), "non-ASCII");
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

#[test]
fn a_loop_pass_names_a_hand_written_setting_it_cannot_read() {
    for (key, value) in [
        ("work_steps", "sample"),
        ("work_step_timeout", "yes"),
        ("work_end", "8:00"),
        ("work_wrap_minutes", "yes"),
        ("work_days", "sample"),
    ] {
        let h = home(&[(key, value)], None);
        let (code, said) = run(&h, &["day", "loop", "pass"]);
        assert!(code != 0 && code != 64, "{key}: {code} {said}");
        assert!(
            said.contains("settings.yaml, line ") && said.contains(&format!("{key} must be")),
            "{key}: {said}"
        );
    }
}
