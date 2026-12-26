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

const GROW_GOAL: &str = "queue:\n- id: loop\n  kind: interview\n  title: Practice the loop\n  date: '2026-11-30'\n  company: Example Widgets\n  topics: []\n  minutes_per_day: 30\n- id: g1\n  kind: grow\n  title: Grow into AI engineering\n  topics: [ai engineering]\n  minutes_per_day: 30\n  set_at: '2026-10-01T09:00:00+00:00'\n";

const GROW_TASKS: &str = "tasks:\n- {id: t001, title: Add LLM timeouts and retries, status: done, actual_h: 1.0, done_at: '2026-11-20T08:00:00'}\n- {id: t002, title: Fix the login redirect, status: done, actual_h: 3.0, done_at: '2026-11-20T08:00:00'}\n- {id: t003, title: Add vector search to the docs, status: open, estimate_h: 2.0, due: '2026-11-20'}\n";

// This file builds one of the homes. The recorded suite builds the others.
#[allow(dead_code)]
#[derive(PartialEq)]
enum ClockEndHome {
    GrowGoal,
    Empty,
    RunningWatcher,
    RunningFeed,
    ConfiguredCycle,
}

/// A stand-in watcher loop: it holds the loop file's lock and ends on SIGTERM.
fn watcher_loop(data: &std::path::Path) -> (std::fs::File, std::process::Child) {
    use std::io::{BufRead, Write};
    let mut child = std::process::Command::new("/bin/sh")
        .args(["-c", "trap 'exit 0' TERM; echo ready; read x; exit 3"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut ready = String::new();
    std::io::BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut ready)
        .unwrap();
    assert_eq!(ready, "ready\n");
    let mut lock = std::fs::File::create(data.join("day/watch.loop.lock")).unwrap();
    write!(lock, "{}", child.id()).unwrap();
    lock.lock().unwrap();
    (lock, child)
}

/// The loop got SIGTERM. Without one it ends on the closed input with 3.
fn assert_signalled((lock, mut child): (std::fs::File, std::process::Child)) {
    drop(child.stdin.take());
    assert_eq!(child.wait().unwrap().code(), Some(0));
    drop(lock);
}

/// A day record with `end.pm.updated_at` masked. That field is the minute the
/// day log was written, so the two sides of a comparison can differ in it. The
/// value must still match the log of the run that saved the record.
fn mask_log_time(record: &str, log: &std::path::Path) -> String {
    let day: serde_json::Value = serde_json::from_str(record).unwrap();
    let Some(end) = day.get("end") else {
        return record.to_owned();
    };
    let written: chrono::DateTime<chrono::Utc> =
        std::fs::metadata(log).unwrap().modified().unwrap().into();
    let written = written.format("%Y-%m-%dT%H:%M%:z").to_string();
    assert_eq!(end["pm"]["updated_at"], written);
    record.replace(&format!("\"{written}\""), "\"log mtime\"")
}

fn assert_clock_end(fixture: ClockEndHome) {
    strict(NOW);
    let watcher_running = fixture == ClockEndHome::RunningWatcher;
    let mut home = prepare_setup(&Setup {
        id: "due-native-end",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n"),
            (
                "day/work-2026-11-20.json",
                r#"{"wrap_control":{"at":"08:25"},"wrapup":{"at":"2026-11-20T08:25+00:00","reminded":"off"},"rows":[],"handled":{}}"#,
            ),
        ],
    });
    match fixture {
        ClockEndHome::Empty | ClockEndHome::RunningWatcher => {
            with_env(&mut home, "CAREERBREW_NATIVE_PYTHON", "/nonexistent")
        }
        ClockEndHome::GrowGoal => {
            with_env(&mut home, "CAREERBREW_NATIVE_PYTHON", "/nonexistent");
            with_env(&mut home, "CAREERBREW_NATIVE_BIN", BIN);
            let data = home._dir.path().join("snap/data");
            std::fs::create_dir_all(data.join("work")).unwrap();
            std::fs::write(data.join("goals.yaml"), GROW_GOAL).unwrap();
            std::fs::write(data.join("work/tasks.yaml"), GROW_TASKS).unwrap();
        }
        ClockEndHome::RunningFeed => {}
        ClockEndHome::ConfiguredCycle => {
            // A watch cycle is supported by the pass, but the end planner
            // does not accept a cycle in its work step settings.
            std::fs::write(
                home._dir.path().join("snap/data/settings.yaml"),
                "timezone: Etc/UTC\nrun_pages: false\nwork_steps:\n- step: /synthetic-cycle\n  cycle: /bin/true\n",
            )
            .unwrap();
        }
    }
    if fixture == ClockEndHome::RunningFeed {
        let work = home._dir.path().join("snap/data/work");
        std::fs::create_dir_all(work.join("live")).unwrap();
        std::fs::write(
            work.join("live-sources.yaml"),
            "sources:\n- name: chat\n  kind: chat\n  adapter: file\n  inbox: /nonexistent/synthetic-inbox.json\n",
        )
        .unwrap();
        std::fs::write(
            work.join("live/state.json"),
            r#"{"running":true,"cycles":0,"cursors":{},"seen":{}}"#,
        )
        .unwrap();
        with_env(&mut home, "CAREERBREW_NATIVE_PYTHON", "/nonexistent");
    }
    let measure = |side| {
        restore(&home);
        let watch_state = home.data.join("day/watch.json");
        let looping = watcher_running.then(|| watcher_loop(&home.data));
        let watcher = watcher_running.then(|| {
            // An older watcher holds the lifetime lock and reads the stop
            // state. Stand in for that watcher without signalling a process.
            let lock = std::fs::File::create(home.data.join("day/watch.lock")).unwrap();
            lock.lock().unwrap();
            std::fs::write(&watch_state, r#"{"state":"on"}"#).unwrap();
            let state = watch_state.clone();
            std::thread::spawn(move || {
                let _lock = lock;
                let timeout = std::time::Instant::now() + std::time::Duration::from_secs(5);
                while std::time::Instant::now() < timeout {
                    let saved = std::fs::read_to_string(&state).unwrap();
                    let row: serde_json::Value = serde_json::from_str(&saved).unwrap();
                    if row["state"] == "off" {
                        return true;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                false
            })
        });
        let args = &["day", "loop", "pass", "--json"];
        let got = observe_current(&home, args, &side);
        let stopped = watcher.map(|handle| handle.join().unwrap());
        assert_eq!(stopped, watcher_running.then_some(true));
        if let Some(looping) = looping {
            assert_signalled(looping);
        }
        let output: serde_json::Value =
            serde_json::from_str(&got.stdout).unwrap_or_else(|e| panic!("{e}: {got:?}"));
        // A running feed reports what its cycle found; a stopped one is failed.
        if fixture != ClockEndHome::RunningFeed {
            assert_eq!(got.code, Some(1), "{got:?}");
            assert_eq!(output["live"]["status"], "failed");
        }
        assert_eq!(output["wrap_up"]["ended"], true, "{got:?}");
        let path = home.data.join("day/work-2026-11-20.json");
        let saved = |name| std::fs::read_to_string(home.data.join(name)).unwrap();
        let first = std::fs::read_to_string(&path).unwrap();
        let log = home.data.join("day/log-2026-11-20.md");
        let day: serde_json::Value = serde_json::from_str(&mask_log_time(&first, &log)).unwrap();
        assert_eq!(day["end"]["by"], "clock");
        assert_eq!(day["end"]["pm"]["updated_at"], "log mtime");
        let loops: serde_json::Value = serde_json::from_str(&saved("day/loops.json")).unwrap();
        assert_eq!(loops["ended"], "2026-11-20T09:00+00:00");
        assert_eq!(loops["passes"].as_array().unwrap().len(), 1);
        if watcher_running {
            let watcher = loops["loops"]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row["kind"] == "day-watcher")
                .unwrap();
            assert_eq!(watcher["stopped"], "2026-11-20T09:00+00:00");
        }
        let feed = (fixture == ClockEndHome::RunningFeed).then(|| {
            let state: serde_json::Value =
                serde_json::from_str(&saved("work/live/state.json")).unwrap();
            assert_eq!(state["running"], false);
            (
                got.code,
                output["live"]["status"].clone(),
                state["cycles"].clone(),
            )
        });
        let growth = std::fs::read_to_string(home.data.join("growth/days.jsonl")).ok();
        assert_eq!(growth.is_some(), fixture == ClockEndHome::GrowGoal);
        let repeat = observe_current(&home, args, &side);
        let events: Vec<_> = repeat
            .events
            .into_iter()
            .filter(|row| row.contains("workday.end"))
            .collect();
        assert_eq!(events.len(), 1);
        assert_eq!(std::fs::read_to_string(path).unwrap(), first);
        (
            day,
            saved("day/handoff-2026-11-20.json"),
            saved("day/log-2026-11-20.md"),
            output["wrap_up"].clone(),
            events,
            watcher_running.then(|| std::fs::read_to_string(watch_state).unwrap()),
            feed,
            growth,
        )
    };
    assert_eq!(measure(Side::Native), measure(Side::Python));
}

#[test]
fn day_loop_ends_a_wrapped_day_with_a_configured_cycle() {
    assert_clock_end(ClockEndHome::ConfiguredCycle);
}

// Live: `day end` prints the write time of a file that it has just made.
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
    with_env(&mut home, "CAREERBREW_NATIVE_BIN", BIN);
    for args in [&["day", "end"][..], &["day", "end", "--json"][..]] {
        let (got, _) = compare_live(&home, args, true, "a first end with a grow goal");
        assert!(got
            .files
            .iter()
            .any(|f| f.starts_with("growth/days.jsonl ")));
        assert!(got.events.iter().any(|row| row.contains("growth.day")));
    }
    restore(&home);
    let first = observe_current(&home, &["day", "end"], &Side::Native);
    assert_eq!(first.code, Some(0), "{first:?}");
    // The ended day is where the next runs start.
    std::fs::remove_file(home.data.join("logs/events.jsonl")).unwrap();
    let live = home.home.parent().unwrap();
    let snap = live.with_file_name("snap");
    std::fs::remove_dir_all(&snap).unwrap();
    common::copy_tree(live, &snap);
    for args in [&["day", "end"][..], &["day", "end", "--json"][..]] {
        let (got, _) = compare_live(&home, args, true, "a repeated end with a grow goal");
        assert!(got.events.iter().any(|row| row.contains("growth.day")));
    }
}
