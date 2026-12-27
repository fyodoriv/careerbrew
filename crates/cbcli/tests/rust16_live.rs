// Named exception to clippy.toml: a test checks that a written stamp is strict RFC 3339 (#2095).
#![allow(clippy::disallowed_methods)]
//! Native watch-loop controls and pinned end-of-day comparisons.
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
fn day_loop_saves_wrap_and_ends_at_the_pinned_clock() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "pinned-wrap-clock",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", HOURS),
            ("day/loops.json", r#"{"next_at":"2026-11-20T16:40+00:00"}"#),
        ],
    });
    let catch_up = |at| {
        let got = observe_configured(
            &home,
            &["day", "loop", "catch-up", "--json"],
            &Side::Native,
            |cmd| {
                cmd.env("CAREERBREW_NOW", at)
                    .env("CAREERBREW_NATIVE_PYTHON", "/nonexistent");
            },
        );
        assert_eq!(got.code, Some(1), "{got:?}");
        let row: serde_json::Value = serde_json::from_str(&got.stdout).unwrap();
        assert_eq!(saved(&home, "day/loops.json")["catchup"]["status"], "done");
        row
    };
    let record = "day/work-2026-11-20.json";
    let before = catch_up("2026-11-20T16:50:00+00:00");
    assert_eq!(before["pass"]["wrap_up"]["phase"], "work");
    assert_eq!(before["pass"]["wrap_up"]["started"], false);
    assert_eq!(before["pass"]["next_at"], "2026-11-20T16:51+00:00");
    assert!(!home.data.join(record).exists());

    let during = catch_up("2026-11-20T17:15:00+00:00");
    assert_eq!(during["pass"]["wrap_up"]["phase"], "wrap-up");
    assert_eq!(during["pass"]["wrap_up"]["started"], true);
    let day = saved(&home, record);
    assert_eq!(day["wrapup"]["at"], "2026-11-20T17:15+00:00");
    assert!(day.get("end").is_none());

    let after = catch_up("2026-11-20T17:31:00+00:00");
    assert_eq!(after["pass"]["wrap_up"]["phase"], "ended");
    assert_eq!(after["pass"]["wrap_up"]["ended"], true);
    let ended = saved(&home, record);
    assert_eq!(ended["wrapup"], day["wrapup"]);
    assert_eq!(ended["end"]["by"], "clock");
    assert_eq!(ended["end"]["at"], "2026-11-20T17:31+00:00");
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

#[test]
fn day_loop_keeps_the_cycle_receipt_after_a_zone_change() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "zone-change-after-cycle",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("day/loops.json", r#"{"next_at":"2026-11-01T16:55-05:00"}"#),
        ],
    });
    let steps = r#"run_pages: false
work_end: '17:30'
work_wrap_minutes: 30
work_steps:
- step: /move-zone
  cycle: /bin/sh -c 'echo once >> "$CAREERBREW_HOME/cycle-runs" && /bin/mv "$CAREERBREW_HOME/new-clock.yaml" "$CAREERBREW_HOME/settings.yaml"'
  watch: [file:~/synthetic-watch-input]
"#;
    for (file, zone) in [
        ("settings.yaml", "Etc/UTC"),
        ("new-clock.yaml", "America/New_York"),
    ] {
        std::fs::write(home.data.join(file), format!("timezone: {zone}\n{steps}")).unwrap();
    }
    let run = |at| {
        let got = observe_configured(
            &home,
            &["day", "loop", "catch-up", "--json"],
            &Side::Native,
            |cmd| {
                cmd.env("CAREERBREW_NOW", at)
                    .env("CAREERBREW_NATIVE_PYTHON", "/nonexistent");
            },
        );
        assert_eq!(got.code, Some(1), "{got:?}");
        serde_json::from_str::<serde_json::Value>(&got.stdout).unwrap()
    };
    let wrapped = run("2026-11-01T17:15:00-05:00");
    assert_eq!(wrapped["pass"]["steps"][0]["result"], "ok");
    assert_eq!(wrapped["pass"]["wrap_up"]["started"], true);
    let first = saved(&home, "day/loops.json");
    assert_eq!(first["last"]["at"], "2026-11-01T17:15-05:00");
    assert!(first["inputs"]["/move-zone"].is_string());
    assert_eq!(first["catchup"]["status"], "done");
    let record = "day/work-2026-11-01.json";
    assert_eq!(
        saved(&home, record)["wrapup"]["at"],
        "2026-11-01T17:15-05:00"
    );

    let ended = run("2026-11-01T17:31:00-05:00");
    assert_eq!(ended["pass"]["steps"][0]["result"], "unchanged");
    assert_eq!(ended["pass"]["wrap_up"]["ended"], true);
    assert_eq!(saved(&home, record)["end"]["at"], "2026-11-01T17:31-05:00");
    assert_eq!(
        std::fs::read_to_string(home.data.join("cycle-runs")).unwrap(),
        "once\n"
    );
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
    let args = &["day", "loop", "pass", "--json"];
    let expected = oracle::reference(serde_json::json!(oracle::start(&home, args)), |side| {
        serde_json::json!(measure(side))
    });
    assert_eq!(serde_json::json!(measure(Side::Native)), expected);
}

#[test]
fn day_loop_ends_a_wrapped_day_with_a_configured_cycle() {
    assert_clock_end(ClockEndHome::ConfiguredCycle);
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
            let expected = oracle::reference_dispatch(input, measure);
            assert_eq!(measure(Side::Native), expected);
        }
    }
}
