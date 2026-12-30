// Named exception to clippy.toml: a test checks that a written stamp is strict RFC 3339 (#2095).
#![allow(clippy::disallowed_methods)]
//! Native watch-loop resume and pinned growth at day end.
mod common;
#[path = "common/oracle.rs"]
mod oracle;

use common::*;

const NOW: &str = "2026-11-20T09:00:00";
const HOURS: &str =
    "timezone: Etc/UTC\nrun_pages: false\nwork_end: '17:30'\nwork_wrap_minutes: 30\n";

fn saved(home: &Home, rel: &str) -> serde_json::Value {
    serde_json::from_slice(&std::fs::read(home.data.join(rel)).unwrap()).unwrap()
}

#[test]
fn day_loop_resume_runs_only_the_next_pass_with_the_new_settings() {
    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "resume-after-settings-change",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", HOURS),
            (
                "day/loops.json",
                r#"{"passes":[1,2,3,4],"next_at":"2026-11-20T17:10+00:00","last":{"at":"2026-11-20T17:09+00:00"}}"#,
            ),
        ],
    });
    with_env(&mut home, "CAREERBREW_WATCH_RESUME_COUNT", "4");
    with_env(&mut home, "CAREERBREW_NOW", "2026-11-20T17:31:00+00:00");
    with_env(&mut home, "CAREERBREW_NATIVE_PYTHON", "/nonexistent");
    std::fs::write(home.data.join("settings.yaml"), format!("{HOURS}work_steps:\n- step: /new-cycle\n  cycle: /bin/sh -c 'echo new >> \"$CAREERBREW_HOME/cycle-runs\"'\n")).unwrap();
    let done = observe_current(&home, &["day", "loop", "run"], &Side::Native);
    assert_eq!(done.code, Some(0), "{done:?}");
    assert_eq!(done.stdout, "watch loop ended after 5 pass(es)\n");
    assert_eq!(
        std::fs::read_to_string(home.data.join("cycle-runs")).unwrap(),
        "new\n"
    );
    let state = saved(&home, "day/loops.json");
    let passes = state["passes"].as_array().unwrap();
    assert_eq!(passes.len(), 5);
    assert_eq!(
        passes[..4],
        serde_json::json!([1, 2, 3, 4]).as_array().unwrap()[..]
    );
    assert_eq!(passes[4], state["last"]["seconds"]);
    assert_eq!(state["last"]["results"]["/new-cycle"], "ok");
    assert_eq!(state["ended"], "2026-11-20T17:31+00:00");
}

#[test]
fn a_stopped_loop_resumed_after_closing_never_looks_up_the_calendar() {
    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "resume-ended-after-close",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", HOURS),
            ("day/loops.json", r#"{"ended":"2026-11-20T17:30+00:00"}"#),
            (
                "day/calendars.yaml",
                "calendars: [{kind: ics, url: 'op://synthetic/calendar/url'}]\n",
            ),
        ],
    });
    with_env(&mut home, "CAREERBREW_NOW", "2026-11-20T17:31:00+00:00");
    with_env(&mut home, "CAREERBREW_NATIVE_PYTHON", "/nonexistent");
    fake_tools(
        &mut home,
        &[("op", "echo started >> \"$HOME/op.log\"; exit 1")],
    );
    let args = &["day", "loop", "run"];
    let done = observe_configured(&home, args, &Side::Native, |cmd| {
        cmd.env("CAREERBREW_WATCH_RESUME_COUNT", "4");
    });
    assert_eq!(done.code, Some(0), "{done:?}");
    assert_eq!(done.stdout, "watch loop ended after 4 pass(es)\n");
    assert!(!home.home.join("op.log").exists());
    assert!(!home.data.join("day/work-2026-11-20.json").exists());

    // A fresh start clears the stop and uses the same link through the claim.
    let fresh = observe_current(&home, args, &Side::Native);
    assert_eq!(fresh.code, Some(0), "{fresh:?}");
    assert_eq!(fresh.stdout, "watch loop ended after 1 pass(es)\n");
    assert_eq!(
        std::fs::read_to_string(home.home.join("op.log")).unwrap(),
        "started\n"
    );
    assert_eq!(
        saved(&home, "day/work-2026-11-20.json")["end"]["by"],
        "clock"
    );
}

#[test]
fn day_loop_resume_keeps_an_end_marker() {
    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "resume-ended",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", HOURS),
            (
                "day/loops.json",
                r#"{"ended":"2026-11-20T09:00+00:00","next_at":"2026-11-20T08:00+00:00","passes":[1,2,3,4]}"#,
            ),
        ],
    });
    with_env(&mut home, "CAREERBREW_WATCH_RESUME_COUNT", "4");
    with_env(&mut home, "CAREERBREW_NATIVE_PYTHON", "/nonexistent");
    let state = home.data.join("day/loops.json");
    let before = std::fs::read(&state).unwrap();
    let done = observe_current(&home, &["day", "loop", "run"], &Side::Native);
    assert_eq!(done.code, Some(0), "{done:?}");
    assert_eq!(done.stdout, "watch loop ended after 4 pass(es)\n");
    assert_eq!(std::fs::read(&state).unwrap(), before);
    assert!(!done.events.iter().any(|row| row.contains("workday.loop")));
}

const GROW_GOAL: &str = "queue:\n- id: loop\n  kind: interview\n  title: Practice the loop\n  date: '2026-11-30'\n  company: Example Widgets\n  topics: []\n  minutes_per_day: 30\n- id: g1\n  kind: grow\n  title: Grow into AI engineering\n  topics: [ai engineering]\n  minutes_per_day: 30\n  set_at: '2026-10-01T09:00:00+00:00'\n";

const GROW_TASKS: &str = "tasks:\n- {id: t001, title: Add LLM timeouts and retries, status: done, actual_h: 1.0, done_at: '2026-11-20T08:00:00'}\n- {id: t002, title: Fix the login redirect, status: done, actual_h: 3.0, done_at: '2026-11-20T08:00:00'}\n- {id: t003, title: Add vector search to the docs, status: open, estimate_h: 2.0, due: '2026-11-20'}\n";

/// A day record with `end.pm.updated_at` masked. That field is the minute the
/// day log was written, so the two sides of a comparison can differ in it. The
/// value must still match the log of the run that saved the record.
fn mask_log_time(record: &str, log: &std::path::Path) -> String {
    let day: serde_json::Value = serde_json::from_str(record).unwrap();
    let written: chrono::DateTime<chrono::Utc> =
        std::fs::metadata(log).unwrap().modified().unwrap().into();
    let written = written.format("%Y-%m-%dT%H:%M%:z").to_string();
    assert_eq!(day["end"]["pm"]["updated_at"], written);
    record.replace(&format!("\"{written}\""), "\"log mtime\"")
}

// The saved update minute follows the log mtime on each side.
#[test]
fn day_end_with_a_growth_goal_saves_the_counts_like_python() {
    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "end-grow-goal",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n"),
            ("goals.yaml", GROW_GOAL),
            ("work/tasks.yaml", GROW_TASKS),
        ],
    });
    // The native executable lives outside the pinned checkout. Give it a
    // fixture-relative path that signs the same way during record and replay.
    let program = home._dir.path().join("native-for-growth");
    std::os::unix::fs::symlink(BIN, &program).unwrap();
    with_env(
        &mut home,
        "CAREERBREW_NATIVE_BIN",
        program.to_str().unwrap(),
    );
    for repeat in [false, true] {
        for args in [&["day", "end"][..], &["day", "end", "--json"][..]] {
            let measure = |side| {
                restore(&home);
                if repeat {
                    let first = observe_current(&home, &["day", "end"], &side);
                    assert_eq!(first.code, Some(0), "{first:?}");
                    std::fs::remove_file(home.data.join("logs/events.jsonl")).unwrap();
                }
                let mut got = observe_current(&home, args, &side);
                assert_eq!(got.code, Some(0), "{got:?}");
                assert!(got
                    .files
                    .iter()
                    .any(|f| f.starts_with("growth/days.jsonl ")));
                assert!(got.events.iter().any(|row| row.contains("growth.day")));
                let rel = "day/work-2026-11-20.json";
                let day = std::fs::read_to_string(home.data.join(rel)).unwrap();
                let log = home.data.join("day/log-2026-11-20.md");
                let stamp: serde_json::Value = serde_json::from_str(&day).unwrap();
                let stamp = stamp["end"]["pm"]["updated_at"].as_str().unwrap();
                got.stdout = got.stdout.replace(stamp, "log mtime");
                let entry = got.files.iter_mut().find(|f| f.starts_with(rel)).unwrap();
                *entry = common::file_line(rel, mask_log_time(&day, &log).as_bytes());
                oracle::result(&got)
            };
            let input = serde_json::json!([oracle::start(&home, args), repeat]);
            let mut expected = oracle::reference_dispatch(input, measure);
            // Intentional difference #3337: all four observations now save
            // three study blocks and the task. Pin the revised log and plan.
            for file in expected["files"].as_array_mut().unwrap() {
                match file.as_str().unwrap() {
                    "day/log-2026-11-20.md 474 90bd877987627158" => {
                        *file = "day/log-2026-11-20.md 435 5d20dec9601585a7".into()
                    }
                    "day/plan-2026-11-20.json 2187 987ea2c01ffc2eaa" => {
                        *file = "day/plan-2026-11-20.json 1534 07e3b790b6269eff".into()
                    }
                    _ => {}
                }
            }
            for event in expected["events"].as_array_mut().unwrap() {
                let row = event.as_str().unwrap();
                if row.contains("day.plan") {
                    *event = row.replace(r#"tasks": 6;"#, r#"tasks": 4;"#).into();
                }
            }
            assert_eq!(measure(Side::Native), expected);
        }
    }
}
