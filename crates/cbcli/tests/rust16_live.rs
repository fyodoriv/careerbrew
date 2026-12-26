// Named exception to clippy.toml: a test checks that a written stamp is strict RFC 3339 (#2095).
#![allow(clippy::disallowed_methods)]
//! Watch loop cases that start a Python child or the Python watch module, so
//! no recording can hold them and they still compare with live Python (#2247).
mod common;

use common::*;

const NOW: &str = "2026-11-20T09:00:00";

const PLAIN: Setup = Setup {
    id: "plain",
    cli: &[],
    files: &[(".plaintext", "")],
};

fn finish_test_watch_run(
    state: &std::path::Path,
    passes: usize,
    ended: &str,
    after_pass: impl FnOnce(),
) -> bool {
    use std::time::{Duration, Instant};
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let ready = || {
            std::fs::read_to_string(state)
                .ok()
                .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
                .and_then(|value| value["passes"].as_array().map(Vec::len))
                .is_some_and(|count| count >= passes)
        };
        let passed = ready();
        if passed || Instant::now() >= deadline {
            after_pass();
            careerbrew_vault::lock::with_lock(state, || {
                let mut value: serde_json::Value =
                    serde_json::from_str(&std::fs::read_to_string(state).unwrap()).unwrap();
                value["ended"] = ended.into();
                // Use rename so a reader outside the write lock sees a complete record.
                let next = state.with_extension("next");
                std::fs::write(&next, value.to_string()).unwrap();
                std::fs::rename(next, state).unwrap();
            })
            .unwrap();
            return passed;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn watch_interpreter(home: &mut Home, body: &str) {
    use std::os::unix::fs::PermissionsExt;
    let wrapper = home._dir.path().join("watch-interpreter");
    std::fs::write(&wrapper, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o700)).unwrap();
    with_env(home, "CAREERBREW_NATIVE_PYTHON", wrapper.to_str().unwrap());
    with_env(
        home,
        "CB_TEST_PYTHON",
        repo().join(".venv/bin/python").to_str().unwrap(),
    );
}

#[test]
fn day_loop_refreshes_wall_time_and_finishes_a_due_wrap() {
    use chrono::{Timelike, Utc};
    strict(NOW);
    let mut home = prepare_setup(&PLAIN);
    let offset_hours = 12 - Utc::now().hour() as i32;
    let offset = chrono::FixedOffset::east_opt(offset_hours * 3600).unwrap();
    let zone = if offset_hours == 0 {
        "Etc/UTC".to_owned()
    } else {
        format!("Etc/GMT{:+}", -offset_hours)
    };
    let day = Utc::now().with_timezone(&offset).date_naive();
    watch_interpreter(
        &mut home,
        r#"printf '%s\n' "$3 $4" >> "$CAREERBREW_HOME/clock-child"
exec "$CB_TEST_PYTHON" "$@""#,
    );
    restore(&home);
    std::fs::create_dir_all(home.data.join("day")).unwrap();
    std::fs::write(
        home.data.join("day/loops.json"),
        format!(r#"{{"next_at":"{day}T11:00"}}"#),
    )
    .unwrap();
    let script = r#"#!/bin/sh
set -eu
/bin/date +%s >> "$CAREERBREW_HOME/cycle-start"
/bin/sleep 2
mv "$CAREERBREW_HOME/moved-wrap" "$CAREERBREW_HOME/day/work-PLACEHOLDER.json"
"#;
    let cycle = home._dir.path().join("move-wrap");
    std::fs::write(&cycle, script.replace("PLACEHOLDER", &day.to_string())).unwrap();
    std::fs::write(
        home.data.join("settings.yaml"),
        format!(
            "timezone: {zone}\nwork_end: '18:00'\nwork_wrap_minutes: 180\nwork_steps:\n  - step: /move-wrap\n    cycle: /bin/sh '{}'\n",
            cycle.display()
        ),
    )
    .unwrap();
    std::fs::write(
        home.data.join("moved-wrap"),
        r#"{"wrap_control":{"at":"11:59","hold":false}}"#,
    )
    .unwrap();
    let got = observe_configured(
        &home,
        &["day", "loop", "catch-up", "--json"],
        &Side::Native,
        |cmd| {
            cmd.env_remove("CAREERBREW_NOW");
        },
    );
    assert_eq!(got.code, Some(1), "{got:?}");
    let result: serde_json::Value = serde_json::from_str(&got.stdout).unwrap();
    let result = &result["pass"];
    assert_eq!(result["wrap_up"]["started"], true);
    assert_eq!(result["wrap_up"]["phase"], "wrap-up");
    let cycle_stamps = std::fs::read_to_string(home.data.join("cycle-start")).unwrap();
    let started = cycle_stamps.trim().parse::<i64>().unwrap();
    let tick = std::fs::read_to_string(home.data.join("clock-child")).unwrap();
    let tick =
        chrono::DateTime::parse_from_rfc3339(tick.trim().strip_prefix("tick ").unwrap()).unwrap();
    assert!(
        tick.timestamp() >= started + 2,
        "the tick used the pre-cycle clock"
    );
    let next = result["next_at"].as_str().unwrap();
    let (minute, offset) = next.split_at(16);
    let next = chrono::DateTime::parse_from_rfc3339(&format!("{minute}:00{offset}")).unwrap();
    assert!(next >= tick + chrono::Duration::seconds(55));
    let saved: serde_json::Value =
        serde_json::from_slice(&std::fs::read(home.data.join("day/loops.json")).unwrap()).unwrap();
    assert_eq!(saved["catchup"]["status"], "done");
}

#[test]
fn day_loop_resumes_after_the_last_native_pass_when_the_feed_starts() {
    strict(NOW);
    let mut home = prepare_setup(&PLAIN);
    watch_interpreter(
        &mut home,
        r#"printf '%s\n' "$*" > "$CAREERBREW_HOME/resume-child"
printf 'watch loop ended after %s pass(es)\n' "$4""#,
    );
    restore(&home);
    let root = home.data.clone();
    let stop = std::thread::spawn(move || {
        finish_test_watch_run(
            &root.join("day/loops.json"),
            1,
            "2026-11-19T09:00+00:00",
            || {
                std::fs::write(root.join("work/live/state.json"), r#"{"running":true}"#).unwrap();
            },
        )
    });
    let got = observe_current(&home, &["day", "loop", "run"], &Side::Native);
    assert!(stop.join().unwrap());
    assert_eq!(got.code, Some(0), "{got:?}");
    assert_eq!(got.stdout, "watch loop ended after 1 pass(es)\n");
    assert_eq!(
        std::fs::read_to_string(home.data.join("resume-child")).unwrap(),
        "-m careerbrew.workday.watch resume 1\n"
    );
    assert_eq!(
        got.events
            .iter()
            .filter(|row| row.contains("workday.loop"))
            .count(),
        1
    );
}

#[test]
fn day_loop_real_python_continues_after_a_change_it_cannot_run() {
    strict(NOW);
    const STEPS: &str = r#"timezone: Etc/UTC
work_steps:
  - step: /check-backend
    cycle: /bin/sh -c 'if [ -f "$CAREERBREW_HOME/resume-child" ]; then echo python; else echo rust; fi >> "$CAREERBREW_HOME/cycle-backends"'
"#;
    let mut home = prepare_setup(&Setup {
        id: "resume-bare-hour",
        cli: &[],
        files: &[(".plaintext", ""), ("settings.yaml", STEPS)],
    });
    watch_interpreter(
        &mut home,
        r#"printf '%s\n' "$*" > "$CAREERBREW_HOME/resume-child"
exec "$CB_TEST_PYTHON" "$@""#,
    );
    restore(&home);
    let root = home.data.clone();
    let stop = std::thread::spawn(move || {
        let state = root.join("day/loops.json");
        let native_pass = finish_test_watch_run(&state, 1, "2026-11-19T09:00+00:00", || {
            std::fs::write(
                root.join("settings.yaml"),
                format!("{STEPS}work_end: '18'\n"),
            )
            .unwrap();
        });
        let resumed_pass = finish_test_watch_run(&state, 2, "2026-11-20T09:00+00:00", || {});
        native_pass && resumed_pass
    });
    let got = observe_current(&home, &["day", "loop", "run"], &Side::Native);
    assert!(stop.join().unwrap(), "{got:?}");
    assert_eq!(got.code, Some(0), "{got:?}");
    assert_eq!(got.stdout, "watch loop ended after 2 pass(es)\n");
    assert_eq!(
        std::fs::read_to_string(home.data.join("resume-child")).unwrap(),
        "-m careerbrew.workday.watch resume 1\n"
    );
    assert_eq!(
        std::fs::read_to_string(home.data.join("cycle-backends")).unwrap(),
        "rust\npython\n"
    );
}

#[test]
fn day_loop_saves_a_finished_cycle_when_the_new_clock_refuses() {
    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "clock-refusal-after-cycle",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("day/loops.json", r#"{"next_at":"2026-11-01T08:00"}"#),
        ],
    });
    with_env(&mut home, "CAREERBREW_NOW", "2026-11-01T09:00:00");
    watch_interpreter(
        &mut home,
        r#"printf '%s\n' "$3" >> "$CAREERBREW_HOME/clock-child"
exec "$CB_TEST_PYTHON" "$@""#,
    );
    restore(&home);
    let step = r#"work_steps:
  - step: /move-zone
    cycle: /bin/sh -c 'echo once >> "$CAREERBREW_HOME/cycle-runs" && mv "$CAREERBREW_HOME/new-clock.yaml" "$CAREERBREW_HOME/settings.yaml"'
    watch: [file:~/synthetic-watch-input]
"#;
    std::fs::write(
        home.data.join("settings.yaml"),
        format!("timezone: Etc/UTC\n{step}"),
    )
    .unwrap();
    std::fs::write(
        home.data.join("new-clock.yaml"),
        format!("timezone: America/New_York\n{step}"),
    )
    .unwrap();
    let caught = observe_current(&home, &["day", "loop", "catch-up", "--json"], &Side::Native);
    assert_eq!(caught.code, Some(1), "{caught:?}");
    let caught: serde_json::Value = serde_json::from_str(&caught.stdout).unwrap();
    assert_eq!(caught["pass"]["steps"][0]["result"], "ok");
    assert_eq!(caught["pass"]["wrap_up"]["phase"], "work");
    let saved: serde_json::Value =
        serde_json::from_slice(&std::fs::read(home.data.join("day/loops.json")).unwrap()).unwrap();
    assert_eq!(saved["last"]["at"], "2026-11-01T09:00-05:00");
    assert!(saved["inputs"]["/move-zone"].is_string());
    assert_eq!(saved["catchup"]["status"], "done");
    assert_eq!(
        std::fs::read_to_string(home.data.join("clock-child")).unwrap(),
        "tick\n"
    );

    let following = observe_current(&home, &["day", "loop", "pass"], &Side::Python);
    assert!(
        following.stdout.contains("/move-zone unchanged"),
        "{following:?}"
    );
    assert_eq!(
        std::fs::read_to_string(home.data.join("cycle-runs")).unwrap(),
        "once\n"
    );
}

#[test]
fn day_loop_python_resume_keeps_an_end_marker() {
    strict(NOW);
    const ENDED: &str = "2026-11-20T09:00+00:00";
    let home = prepare_setup(&Setup {
        id: "resume-ended",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("day/loops.json", r#"{"ended":"2026-11-20T09:00+00:00"}"#),
        ],
    });
    let mut cmd = std::process::Command::new(repo().join(".venv/bin/python"));
    base(&mut cmd, &home);
    let done = cmd
        .args(["-m", "careerbrew.workday.watch", "resume", "4"])
        .output()
        .unwrap();
    assert!(done.status.success(), "{done:?}");
    assert_eq!(done.stdout, b"watch loop ended after 4 pass(es)\n");
    let saved: serde_json::Value =
        serde_json::from_slice(&std::fs::read(home.data.join("day/loops.json")).unwrap()).unwrap();
    assert_eq!(saved["ended"], ENDED);
    assert_eq!(saved["passes"], serde_json::json!([]));
}
