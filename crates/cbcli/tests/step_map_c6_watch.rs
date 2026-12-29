//! Part C of the unit test map (#2088): `test_issue_264.py`, the one work-day
//! watch loop. Synthetic data only; no Python runs.

mod port_home;

use careerbrew_workexec::watch;
use port_home::Home;
use serde_json::{json, Value};
use std::fs;
use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};

const NOW: &str = "2026-10-29T09:00:00+00:00";
const NEXT_DAY: &str = "2026-10-30T09:00:00+00:00";

/// Points this process at `home` for a test that calls the engine itself.
/// The guard keeps two such tests apart.
fn in_process(home: &Home) -> MutexGuard<'static, ()> {
    static ENV: Mutex<()> = Mutex::new(());
    let guard = ENV.lock().unwrap_or_else(PoisonError::into_inner);
    home.front(NOW);
    guard
}

fn home(files: &[(&str, &str)]) -> Home {
    let mut all = vec![("settings.yaml", "timezone: Etc/UTC\nnotify_events: false\n")];
    all.extend_from_slice(files);
    Home::new(&all)
}

/// A home whose settings declare these watched steps.
fn steps(steps: Value) -> Home {
    let settings =
        json!({"timezone": "Etc/UTC", "notify_events": false, "work_steps": steps}).to_string();
    Home::new(&[("settings.yaml", &settings)])
}

fn run(home: &Home, now: &str, args: &[&str]) -> (i32, String) {
    let (code, out, err) = home.run_with(now, &[], args);
    (code, out + &err)
}

/// One `day loop pass`: its exit code and JSON.
fn pass(home: &Home) -> (i32, Value) {
    let (code, out, err) = home.run_with(NOW, &[], &["day", "loop", "pass", "--json"]);
    let value = serde_json::from_str(&out).unwrap_or_else(|_| panic!("{out}{err}"));
    (code, value)
}

fn result<'a>(pass: &'a Value, step: &str) -> &'a Value {
    let rows = pass["steps"].as_array().unwrap();
    rows.iter().find(|row| row["step"] == step).unwrap()
}

fn status(home: &Home, now: &str) -> Value {
    home.json(now, &["day", "loop", "status", "--json"])
}

fn column(rows: &Value, key: &str) -> Vec<String> {
    let rows = rows.as_array().unwrap().iter();
    rows.map(|row| row[key].as_str().unwrap().to_owned())
        .collect()
}

fn count(marker: &Path) -> usize {
    fs::read_to_string(marker).map_or(0, |text| text.lines().count())
}

/// One pass of the loop engine that takes `seconds` and ends at 09:00.
// Named exception to clippy.toml: a fixed stamp written here.
#[allow(clippy::disallowed_methods)]
fn measured(home: &Home, seconds: f64, restart: bool) -> Value {
    let mut ticks = [0.0, seconds].into_iter();
    watch::run_pass_with(
        &home.data,
        || {
            Ok(watch::PassInputs {
                steps: &[],
                live: json!({"status": "ok"}),
            })
        },
        &mut || ticks.next().unwrap(),
        &mut |_, _| unreachable!("no step has a cycle"),
        restart,
        watch::PassFinish {
            wall: &mut || chrono::DateTime::parse_from_rfc3339(NOW).unwrap().into(),
            tick: &mut || Ok(json!({})),
            review: None,
            min_seconds: watch::MIN_SECONDS,
        },
    )
    .unwrap()
}

#[test]
fn a_pass_that_starts_while_one_runs_is_skipped() {
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("ran");
    let home =
        steps(json!([{"step": "/repo-watch", "cycle": format!("touch {}", marker.display())}]));
    let held = watch::try_pass_lock(&home.data).unwrap().unwrap();
    let (code, got) = pass(&home);
    assert_eq!(code, 0, "{got}");
    assert_eq!(
        (&got["status"], &got["reason"]),
        (&json!("skipped"), &json!("previous cycle running"))
    );
    let (code, said) = run(&home, NOW, &["day", "loop", "pass"]);
    assert!(
        code == 0 && said.contains("skipped: previous cycle running"),
        "{said}"
    );
    assert!(!marker.exists(), "a skipped pass runs no step cycle");
    drop(held);
    // No feed is declared, so the pass that runs reports a failure.
    assert_eq!(pass(&home).1["status"], "failed");
    assert!(marker.exists());
}

#[test]
fn the_interval_is_1_2_times_the_median_cycle_time() {
    for (passes, want) in [
        (vec![], watch::DEFAULT_SECONDS),
        (vec![1080.0], 1296),
        (vec![600.0, 1080.0, 1200.0], 1296),
        (vec![2.0], watch::MIN_SECONDS),
        (vec![99999.0], watch::MAX_SECONDS),
    ] {
        assert_eq!(watch::interval(&passes), want, "{passes:?}");
    }
}

#[test]
fn each_pass_measures_itself_and_a_skipped_one_is_not_measured() {
    let home = home(&[]);
    let _env = in_process(&home);
    let first = measured(&home, 600.0, true);
    assert_eq!(
        (&first["seconds"], &first["interval"]),
        (&json!(600.0), &json!(720))
    );
    assert_eq!(first["next_at"], "2026-10-29T09:12+00:00");
    let held = watch::try_pass_lock(&home.data).unwrap().unwrap();
    assert_eq!(measured(&home, 1.0, true)["status"], "skipped");
    drop(held);
    assert_eq!(status(&home, NOW)["passes"], json!([600.0]));
    measured(&home, 1080.0, true);
    assert_eq!(measured(&home, 1200.0, true)["interval"], 1296);
    assert_eq!(status(&home, NOW)["passes"], json!([600.0, 1080.0, 1200.0]));
    for _ in 1..watch::WINDOW {
        measured(&home, 60.0, true);
    }
    // Only the last `WINDOW` passes count.
    assert_eq!(measured(&home, 60.0, true)["interval"], 72);
    let (_, said) = run(&home, NOW, &["day", "loop", "status"]);
    assert!(said.contains("next pass at 09:02"), "{said}");
    assert!(said.contains("re-arm: careerbrew day loop pass"), "{said}");
}

#[test]
fn the_run_loop_re_arms_itself_and_stops_at_end_of_day() {
    let home = home(&[]);
    let _env = in_process(&home);
    // `day loop end` below runs on the real clock, so this process does too.
    std::env::remove_var("CAREERBREW_NOW");
    let mut slept = Vec::new();
    let passes = watch::run_with(
        &home.data,
        |_| Ok(measured(&home, 100.0, false)),
        |seconds| {
            slept.push(seconds);
            if slept.iter().sum::<u64>() == 150 {
                // The real clock: the engine dates its end marker check by it.
                assert_eq!(run(&home, "", &["day", "loop", "end"]).0, 0);
            }
            Ok(())
        },
        Some(5),
    )
    .unwrap();
    assert_eq!((passes, slept.iter().sum::<u64>()), (2, 150));
    assert!(slept.iter().all(|seconds| *seconds <= 5), "{slept:?}");
    assert_eq!(status(&home, NOW)["running"], json!([]));
    // The loop's own pass never clears end of day; a pass by hand does.
    assert_eq!(measured(&home, 1.0, false), json!({"status": "ended"}));
    assert_eq!(status(&home, NOW)["running"], json!([]));
    assert_eq!(pass(&home).1["status"], "failed");
    assert_eq!(column(&status(&home, NOW)["running"], "id"), ["day-loop"]);
}

#[test]
fn end_of_day_stops_each_loop_that_careerbrew_owns() {
    let dir = tempfile::tempdir().unwrap();
    let inbox = dir.path().join("chat.json");
    fs::write(&inbox, "{}").unwrap();
    let sources = format!(
        "sources:\n- {{name: chat, kind: chat, adapter: file, inbox: '{}'}}\n",
        inbox.display()
    );
    let home = home(&[
        ("work/live-sources.yaml", &sources),
        ("work/live/state.json", r#"{"running": true}"#),
    ]);
    pass(&home);
    let add = [
        "day",
        "loop",
        "add",
        "--kind",
        "cron",
        "--id",
        "cron-7f3a",
        "--step",
    ];
    home.ok(NOW, &[&add[..], &["/repo-watch"]].concat());
    let mut kinds = column(&status(&home, NOW)["running"], "kind");
    kinds.sort();
    assert_eq!(kinds, ["cron", "live-feed", "watch"]);
    let (code, said) = run(&home, NOW, &["day", "loop", "end"]);
    assert_eq!(code, 1, "{said}");
    assert!(
        said.contains("careerbrew day loop stop --id cron-7f3a"),
        "{said}"
    );
    let state: Value = serde_json::from_str(&home.read("work/live/state.json")).unwrap();
    assert_eq!(state["running"], false);
    assert_eq!(column(&status(&home, NOW)["running"], "id"), ["cron-7f3a"]);
    home.ok(NOW, &["day", "loop", "stop", "--id", "cron-7f3a"]);
    let (code, said) = run(&home, NOW, &["day", "loop", "end"]);
    assert!(code == 0 && said.contains("0 loop(s) running"), "{said}");
    assert_eq!(status(&home, NOW)["running"], json!([]));
}

#[test]
fn a_loop_left_from_an_earlier_day_is_stale_but_our_own_is_replaced() {
    let home = home(&[]);
    pass(&home);
    home.ok(
        NOW,
        &["day", "loop", "add", "--kind", "monitor", "--id", "mon-1"],
    );
    assert_eq!(
        status(&home, NEXT_DAY)["stale"],
        json!(["day-loop", "mon-1"])
    );
    let (_, said) = run(&home, NEXT_DAY, &["day", "loop", "pass"]);
    assert!(said.contains("survived an earlier day: mon-1"), "{said}");
    assert!(
        said.contains("careerbrew day loop stop --id mon-1"),
        "{said}"
    );
    assert!(!said.contains("earlier day: day-loop"), "{said}");
    let running = status(&home, NEXT_DAY)["running"].clone();
    let own = running.as_array().unwrap().iter();
    let days: Vec<_> = own.filter(|row| row["id"] == "day-loop").collect();
    assert_eq!(days.len(), 1);
    assert_eq!(days[0]["day"], "2026-10-30");
    let (_, out) = run(&home, NEXT_DAY, &["day", "loop", "end", "--json"]);
    let ended: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(column(&ended["running"], "id"), ["mon-1"]);
    home.ok(NEXT_DAY, &["day", "loop", "stop", "--id", "mon-1"]);
    assert_eq!(status(&home, NEXT_DAY)["stale"], json!([]));
}

#[test]
fn the_day_watcher_is_recorded_and_stopped_at_end_of_day() {
    let home = home(&[("day/watch.json", r#"{"state": "on"}"#)]);
    let lock = fs::File::create(home.data.join("day/watch.lock")).unwrap();
    lock.lock().unwrap();
    // Like a watcher: it gives the lock up once the state says off.
    let state = home.data.join("day/watch.json");
    let watcher = std::thread::spawn(move || {
        let _lock = lock;
        let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while std::time::Instant::now() < until {
            if fs::read_to_string(&state).is_ok_and(|text| text.contains("off")) {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        false
    });
    pass(&home);
    let ids = column(&status(&home, NOW)["running"], "id");
    assert!(ids.contains(&watch::WATCHER_ID.to_owned()), "{ids:?}");
    home.ok(NOW, &["day", "loop", "end"]);
    assert!(watcher.join().unwrap(), "the watcher was not told to stop");
    assert_eq!(status(&home, NOW)["running"], json!([]));
}

#[test]
fn a_bad_loop_record_is_refused() {
    let home = home(&[]);
    for (kind, id, word) in [("daemon", "x", "kind"), ("cron", "has space", "id")] {
        let error = watch::add(&home.data, kind, id, "", "").unwrap_err();
        assert!(error.message.contains(word), "{}", error.message);
    }
    let (code, said) = run(&home, NOW, &["day", "loop", "stop", "--id", "never-added"]);
    assert!(code != 0 && said.contains("no running loop"), "{said}");
    assert_eq!(status(&home, NOW)["running"], json!([]));
}

#[test]
fn a_step_runs_when_a_watched_input_changed_and_always_without_one() {
    let dir = tempfile::tempdir().unwrap();
    let [seen, always, input] = ["seen", "always", "input"].map(|name| dir.path().join(name));
    let cycle = |marker: &Path| format!("sh -c 'echo x >> {}'", marker.display());
    let home = steps(json!([
        {"step": "/repo-watch", "cycle": cycle(&seen), "watch": [format!("file:{}", input.display())]},
        {"step": "/plain", "cycle": cycle(&always)},
    ]));
    // The input is written only where its text changes: a write moves its time.
    for (write, want) in [("a", "ok"), ("", "unchanged"), ("bb", "ok")] {
        if !write.is_empty() {
            fs::write(&input, write).unwrap();
        }
        assert_eq!(result(&pass(&home).1, "/repo-watch")["result"], want);
    }
    assert_eq!((count(&seen), count(&always)), (2, 3));
}

#[test]
fn the_pass_checks_the_live_feed_and_runs_a_started_one() {
    let dir = tempfile::tempdir().unwrap();
    let (marker, inbox) = (dir.path().join("ran"), dir.path().join("chat.json"));
    fs::write(&inbox, r#"{"messages": []}"#).unwrap();
    let cycle = format!("sh -c 'echo x >> {}'", marker.display());
    let home = steps(json!([{"step": "/triage", "cycle": cycle, "watch": ["feed:chat"]}]));
    let cycles = || {
        let text = fs::read_to_string(home.data.join("work/live/state.json"));
        let state: Value = serde_json::from_str(&text.unwrap_or("{}".into())).unwrap();
        state["cycles"].as_u64().unwrap_or(0)
    };
    assert_eq!(pass(&home).1["live"]["status"], "failed");
    let _env = in_process(&home);
    let health = careerbrew_live::health::snapshot(&home.data).unwrap();
    assert_eq!(health["status"], "missing");
    assert_eq!(cycles(), 0, "an unconfigured feed is never cycled");
    let sources = format!(
        "sources:\n- {{name: chat, kind: chat, adapter: file, inbox: '{}'}}\n",
        inbox.display()
    );
    home.write("work/live-sources.yaml", &sources);
    home.write("work/live/state.json", r#"{"running": true}"#);
    pass(&home);
    assert_eq!(cycles(), 1);
    assert_eq!(result(&pass(&home).1, "/triage")["result"], "unchanged");
    assert_eq!(cycles(), 2);
    let message = json!({"messages": [{"ts": "1761728400.0001", "channel": "C1",
        "user": "U1", "text": "synthetic ping"}]});
    fs::write(&inbox, message.to_string()).unwrap();
    let (_, got) = pass(&home);
    assert_eq!(result(&got, "/triage")["result"], "ok", "{got}");
    let lock = fs::File::create(home.data.join("work/live/.cycle.lock")).unwrap();
    lock.lock().unwrap();
    assert_eq!(pass(&home).1["live"]["status"], "skipped");
    assert_eq!(cycles(), 3);
}

#[test]
fn a_cycle_runs_with_its_watch_phase_off_and_a_failed_one_is_named() {
    let dir = tempfile::tempdir().unwrap();
    let seen = dir.path().join("env");
    let cycle = format!(
        "sh -c 'echo zq-canary-$((4+5)); echo $CAREERBREW_WATCH_PHASE > {}'",
        seen.display()
    );
    let home = steps(json!([
        {"step": "/checkup", "cycle": cycle},
        {"step": "/repo-watch", "cycle": "sh -c 'exit 4'"},
    ]));
    let (code, said) = run(&home, NOW, &["day", "loop", "pass"]);
    assert_eq!(code, 1, "{said}");
    assert!(said.contains("/repo-watch failed: exit 4"), "{said}");
    assert_eq!(fs::read_to_string(seen).unwrap(), "skip\n");
    assert!(!said.contains("zq-canary-9"), "{said}");
    // The loop record holds no output of a cycle.
    assert!(!home.read("day/loops.json").contains("zq-canary-9"));
}

#[test]
fn a_plugin_cycle_runs_only_after_allow_exec() {
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("ran");
    let manifest = format!(
        "name: watch-co\nversion: 1.0.0\nwork_steps:\n- step: /repo-watch\n  cycle: touch {}\n",
        marker.display()
    );
    fs::write(dir.path().join("careerbrew-plugin.yaml"), manifest).unwrap();
    for (allow, want) in [(&[][..], "blocked"), (&["--allow-exec"][..], "ok")] {
        let home = home(&[]);
        let add = ["plugin", "add", dir.path().to_str().unwrap()];
        home.ok(NOW, &[&add[..], allow].concat());
        let (_, got) = pass(&home);
        let row = result(&got, "/repo-watch");
        assert_eq!(row["result"], want, "{got}");
        assert_eq!(marker.exists(), want == "ok");
        if want == "blocked" {
            assert!(
                row["why"].as_str().unwrap().contains("--allow-exec"),
                "{got}"
            );
        }
    }
}

#[test]
fn a_bad_cycle_or_watch_input_is_refused() {
    for (raw, want) in [
        (
            json!({"step": "/a", "cycle": ""}),
            "`cycle` must be a command",
        ),
        (json!({"step": "/a", "cycle": "x\ny"}), "one line"),
        (
            json!({"step": "/a", "cycle": "echo 'open"}),
            "unclosed quote",
        ),
        (
            json!({"step": "/a", "watch": ["url:https://x"]}),
            "repo:, feed:, or file:",
        ),
        (json!({"step": "/a", "watch": "file:a b"}), "no spaces"),
    ] {
        let error = careerbrew_workday::steps::entry(&raw, "settings").unwrap_err();
        assert!(error.message.contains(want), "{}", error.message);
    }
}

#[test]
fn an_agent_sees_that_a_step_has_a_cycle_not_its_command() {
    let dir = tempfile::tempdir().unwrap();
    let manifest = json!({"name": "watch-co", "version": "1.0.0", "work_steps": [
        {"step": "/repo-watch", "cycle": "check-internal-host",
         "review_ask_cycle": "review-inventory internal-review-repo",
         "watch": ["repo:~/apps/internal-repo"]}]});
    fs::write(
        dir.path().join("careerbrew-plugin.yaml"),
        manifest.to_string(),
    )
    .unwrap();
    let home = home(&[]);
    home.ok(NOW, &["init"]);
    let add = ["plugin", "add", dir.path().to_str().unwrap()];
    home.ok(NOW, &[&add[..], &["--allow-exec"]].concat());
    let out = home.ok(NOW, &["day", "run", "--json"]);
    for private in [
        "check-internal-host",
        "internal-repo",
        "internal-review-repo",
    ] {
        assert!(!out.contains(private), "{out}");
    }
    let plan: Value = serde_json::from_str(&out).unwrap();
    let step = result(&plan, "/repo-watch");
    assert_eq!(
        (&step["cycle"], &step["review_ask_cycle"], &step["watch"]),
        (&json!(true), &json!(true), &json!(["repo"]))
    );
    assert!(plan["watch"]
        .as_str()
        .unwrap()
        .contains("careerbrew day loop pass"));
    assert!(column_text(&plan["end_of_day"]).contains("careerbrew day loop end"));
}

fn column_text(lines: &Value) -> String {
    let lines = lines.as_array().unwrap().iter();
    lines.filter_map(Value::as_str).collect()
}

// #57: an agent wakes up for each `day loop pass`, so its wait has a floor.
#[test]
fn a_pass_asks_an_agent_to_wait_ten_minutes_or_the_setting() {
    for (settings, want) in [("", 600), ("work_loop_min_seconds: 120\n", 120)] {
        let settings = format!("timezone: Etc/UTC\nnotify_events: false\n{settings}");
        let home = home(&[("settings.yaml", &settings)]);
        let _env = in_process(&home);
        let (_, got) = pass(&home);
        assert_eq!(got["interval"], json!(want), "{got}");
        assert_eq!(status(&home, NOW)["interval"], json!(want));
        // The bare home has no live feed, so the exit code is not 0.
        let (_, said) = run(&home, NOW, &["day", "loop", "pass"]);
        assert!(said.contains("the lower limit for an agent"), "{said}");
        // A loop that waits by itself keeps the measured time, and its
        // result keeps the fields of a pass with no lower limit.
        let own = measured(&home, 1.0, true);
        assert_eq!(own["interval"], 60);
        assert!(own.get("floored").is_none(), "{own}");
    }
}

#[test]
fn a_late_catch_up_asks_an_agent_to_wait_ten_minutes() {
    let home = home(&[
        ("settings.yaml", "timezone: Etc/UTC\nnotify_events: false\n"),
        ("day/loops.json", r#"{"next_at":"2026-10-29T08:00+00:00"}"#),
    ]);
    let (_, out, err) = home.run_with(NOW, &[], &["day", "loop", "catch-up", "--json"]);
    let got: Value = serde_json::from_str(&out).unwrap_or_else(|_| panic!("{out}{err}"));
    assert_eq!(got["pass"]["interval"], 600, "{got}");
}

// `day loop run` can live past midnight or a sleep: its record stays.
#[test]
fn day_start_keeps_the_watch_record_while_the_run_loop_lives() {
    let home = home(&[(
        "settings.yaml",
        "timezone: Etc/UTC\nnotify_events: false\nwork_checkouts: []\n",
    )]);
    home.run("2026-10-28T09:00:00+00:00", &["day", "loop", "pass"]);
    let _env = in_process(&home);
    watch::run_from(
        &home.data,
        None,
        |_| Ok(json!({"status": "ok", "interval": 5})),
        |_| {
            let start = home.json(NOW, &["day", "start", "--json"]);
            assert!(start.get("earlier_loops").is_none(), "{start}");
            assert_eq!(column(&status(&home, NOW)["running"], "id"), ["day-loop"]);
            Ok(())
        },
        Some(1),
    )
    .unwrap();
    // The loop is gone now, so the next start closes its record.
    let start = home.json(NOW, &["day", "start", "--json"]);
    assert_eq!(start["earlier_loops"]["ended"], json!(["day-loop"]));
}

// A loop that sleeps must not hold the lock that day records are saved under
// (#3298): `day plan` waited for the loop's whole life.
#[test]
fn day_plan_finishes_while_the_run_loop_lives() {
    let home = home(&[(
        "settings.yaml",
        "timezone: Etc/UTC\nnotify_events: false\nrun_pages: false\n",
    )]);
    home.run(NOW, &["day", "loop", "pass"]);
    let _env = in_process(&home);
    watch::run_from(
        &home.data,
        None,
        |_| Ok(json!({"status": "ok", "interval": 5})),
        |_| {
            // Checked first: a held folder would hang the command below.
            let folder = fs::File::open(home.data.join("day")).unwrap();
            assert!(folder.try_lock().is_ok(), "the loop holds the day folder");
            drop(folder);
            let (code, out) = run(&home, NOW, &["day", "plan", "--date", "2027-01-05"]);
            assert_eq!(
                (code, out.as_str()),
                (0, "plan for 2027-01-05: 0 meeting(s), 510 free min, 408 focus min, estimates x1.0\n")
            );
            Ok(())
        },
        Some(1),
    )
    .unwrap();
}

#[test]
fn day_start_keeps_loops_that_still_run() {
    let rows: Vec<_> = [
        ("live-feed", "live-feed"),
        ("day-watcher", "day-watcher"),
        ("agent", "r-live"),
    ]
    .iter()
    .map(|(kind, id)| {
        json!({"kind": kind, "id": id, "step": "", "day": "2026-10-28",
               "started": "2026-10-28T09:00+00:00", "stopped": ""})
    })
    .collect();
    let loops = json!({ "loops": rows }).to_string();
    let home = home(&[
        (
            "settings.yaml",
            "timezone: Etc/UTC\nnotify_events: false\nwork_checkouts: []\n",
        ),
        ("work/live/state.json", r#"{"running": true}"#),
        ("day/loops.json", &loops),
    ]);
    home.ok(
        "2026-10-28T09:00:00+00:00",
        &["work", "agent", "event", "bot", "a step", "--run", "r-live"],
    );
    // A live day watcher holds this lock.
    let watcher = fs::File::create(home.data.join("day/watch.lock")).unwrap();
    watcher.lock().unwrap();
    let start = home.json(NOW, &["day", "start", "--json"]);
    assert!(start.get("earlier_loops").is_none(), "{start}");
    let mut left = column(&status(&home, NOW)["running"], "id");
    left.sort();
    assert_eq!(left, ["day-watcher", "live-feed", "r-live"]);
}

// #57: `day start` closes the loops of earlier days, and keeps what a
// session or today's caller still owns.
#[test]
fn day_start_closes_the_loops_of_earlier_days() {
    const BEFORE: &str = "2026-10-28T09:00:00+00:00";
    let home = home(&[(
        "settings.yaml",
        "timezone: Etc/UTC\nnotify_events: false\nwork_checkouts: []\n",
    )]);
    home.ok(BEFORE, &["work", "project", "add", "alpha"]);
    home.ok(
        BEFORE,
        &["work", "session", "open", "alpha", "--id", "s-alpha"],
    );
    // Only a pass makes the watch loop. Its own result is not under test.
    home.run(BEFORE, &["day", "loop", "pass"]);
    for (kind, id) in [
        ("cron", "c-old"),
        ("monitor", "m-again"),
        ("session", "s-alpha"),
    ] {
        home.ok(BEFORE, &["day", "loop", "add", "--kind", kind, "--id", id]);
    }
    for (kind, id) in [("monitor", "m-again"), ("cron", "c-new")] {
        home.ok(NOW, &["day", "loop", "add", "--kind", kind, "--id", id]);
    }
    let start = home.json(NOW, &["day", "start", "--json"]);
    assert_eq!(
        start["earlier_loops"]["ended"],
        json!(["day-loop"]),
        "{start}"
    );
    assert_eq!(start["earlier_loops"]["archived"], json!(["cron:c-old"]));
    let mut left = column(&status(&home, NOW)["running"], "id");
    left.sort();
    assert_eq!(left, ["c-new", "m-again", "s-alpha"]);
    // A second start finds nothing, so it says nothing about loops.
    let again = home.json(NOW, &["day", "start", "--json"]);
    assert!(again.get("earlier_loops").is_none(), "{again}");
}
