//! Cases of `tests/unit/test_time_saved.py` (#2075). Synthetic data only.

use careerbrew_reports::time_saved;
use careerbrew_vault::transfer::Context;
use careerbrew_web::http::Request;
use careerbrew_web::server::{Outcome, State};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Command;

const NOW: &str = "2026-10-26T09:00:00";

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

/// A synthetic plain home.
fn home() -> tempfile::TempDir {
    let temp = tempfile::tempdir().unwrap();
    put(temp.path(), ".plaintext", "");
    put(temp.path(), "settings.yaml", "timezone: Etc/UTC\n");
    temp
}

fn put(home: &Path, name: &str, text: &str) {
    let path = home.join("data").join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn read(home: &Path, name: &str) -> String {
    std::fs::read_to_string(home.join("data").join(name)).unwrap_or_default()
}

fn log(home: &Path, rows: &[Value]) {
    let text: String = rows.iter().map(|row| format!("{row}\n")).collect();
    put(home, "logs/events.jsonl", &text);
}

fn run(home: &Path, events: &str, args: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
        .args(args)
        .current_dir(repo())
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", home)
        .env(
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(home.join("data")),
        )
        .env("CAREERBREW_KEY_FILE", home.join("synthetic.key"))
        .env("CAREERBREW_EVENTS", events)
        .env("CAREERBREW_LLM", "off")
        .env("CAREERBREW_NOW", NOW)
        .env("DO_NOT_TRACK", "1")
        .env("TZ", "UTC")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stdout).into_owned();
    assert_eq!(
        out.status.code(),
        Some(0),
        "{args:?}: {said}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    said
}

fn metrics(home: &Path, which: &str) -> (Value, String) {
    let text = run(home, "off", &["metrics", which, "--json"]);
    let value = serde_json::from_str(&text).unwrap_or_else(|e| panic!("{e}: {text}"));
    (value, text)
}

fn cli_run(ts: &str, command: &str, saves: &str, status: &str, ms: i64) -> Value {
    json!({"ts": ts, "event": "cli.run", "command": command, "saves": saves, "status": status, "ms": ms})
}

fn web(ts: &str, saves: &str, step: &str, seconds: f64) -> Value {
    json!({"ts": ts, "event": "web.timing", "saves": saves, "step": step, "seconds": seconds})
}

#[test]
fn an_unset_baseline_is_an_estimate_and_a_recorded_one_is_measured() {
    let temp = home();
    let (minutes, kind) = time_saved::baseline(&json!({}), "standup");
    assert_eq!(minutes, 10.0);
    assert!(kind.starts_with("estimate, "), "{kind}");
    let (before, _) = metrics(temp.path(), "time-saved");
    assert_eq!(before["baselines"]["standup"]["minutes"], json!(10.0));
    let kind = before["baselines"]["standup"]["kind"].as_str().unwrap();
    assert!(kind.starts_with("estimate, "), "{kind}");

    run(temp.path(), "off", &["time", "baseline", "standup", "12"]);
    let (after, _) = metrics(temp.path(), "time-saved");
    assert_eq!(
        after["baselines"]["standup"],
        json!({"minutes": 12.0, "kind": "measured"})
    );
}

#[test]
fn minutes_saved_are_the_baseline_minus_the_run_time_per_week() {
    let temp = home();
    run(temp.path(), "off", &["time", "baseline", "standup", "12"]);
    log(
        temp.path(),
        &[
            cli_run(
                "2026-10-20T15:00:00Z",
                "work.standup",
                "standup",
                "ok",
                60000,
            ),
            cli_run(
                "2026-10-21T15:00:00Z",
                "work.standup",
                "standup",
                "ok",
                120000,
            ),
            cli_run("2026-10-27T15:00:00Z", "day.plan", "day_plan", "ok", 30000),
            cli_run(
                "2026-10-27T16:00:00Z",
                "day.plan",
                "day_plan",
                "fail",
                30000,
            ),
            json!({"ts": "2026-10-27T16:00:00Z", "event": "cli.run", "command": "config.show", "status": "ok", "ms": 1000}),
        ],
    );
    let (data, _) = metrics(temp.path(), "time-saved");
    let weeks: Vec<&Value> = data["weeks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|week| &week["week"])
        .collect();
    assert_eq!(weeks, [&json!("2026-W43"), &json!("2026-W44")], "{data}");
    assert_eq!(data["weeks"][0]["minutes_saved"], json!(21.0));
    assert_eq!(data["weeks"][1]["minutes_saved"], json!(9.5));
    assert_eq!(data["runs_total"], json!(3));
    assert_eq!(data["measured_baselines"], json!(1));
}

#[test]
fn a_cli_run_of_an_action_logs_its_action_and_whole_milliseconds() {
    let temp = home();
    put(
        temp.path(),
        "settings.yaml",
        "run_pages: false\ntimezone: Etc/UTC\n",
    );
    run(temp.path(), "on", &["day", "plan"]);
    let rows: Vec<Value> = read(temp.path(), "logs/events.jsonl")
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let row = rows
        .iter()
        .rev()
        .find(|row| row["event"] == "cli.run" && row["command"] == "day.plan")
        .unwrap_or_else(|| panic!("{rows:?}"));
    assert_eq!(row["saves"], "day_plan");
    assert!(row["ms"].is_i64() || row["ms"].is_u64(), "{row}");
}

#[test]
fn the_output_holds_numbers_and_ids_only() {
    let temp = home();
    log(
        temp.path(),
        &[cli_run(
            "2026-10-20T15:00:00Z",
            "work.standup",
            "standup",
            "ok",
            60000,
        )],
    );
    let (data, text) = metrics(temp.path(), "time-saved");
    assert_eq!(data["runs_total"], json!(1), "{data}");
    assert!(!text.contains("private") && !text.contains('/'), "{text}");
}

#[test]
fn field_totals_count_timed_runs_and_errors_under_a_salted_label() {
    let temp = home();
    log(
        temp.path(),
        &[
            json!({"ts": "2026-10-20T15:00:00Z", "event": "cli.run", "command": "config.show", "status": "ok"}),
            cli_run(
                "2026-10-21T15:00:00Z",
                "work.standup",
                "standup",
                "ok",
                60000,
            ),
            json!({"ts": "2026-10-21T16:00:00Z", "event": "cli.run", "command": "day.plan", "status": "fail", "ms": 2000}),
            json!({"ts": "2026-10-21T17:00:00Z", "event": "cli.error", "command": "day.plan", "error": "ValueError"}),
        ],
    );
    let (data, text) = metrics(temp.path(), "field");
    assert_eq!(
        (&data["runs"], &data["runs_ok"], &data["runs_failed"]),
        (&json!(3), &json!(1), &json!(2)),
        "{data}"
    );
    assert_eq!(data["since"], "2026-10-21");
    assert_eq!(data["success_rate"], json!(33.3));
    assert_eq!(data["minutes_saved"], json!(9.0));
    let machine = data["machine"].as_str().unwrap();
    assert!(
        machine.starts_with("m-") && machine.len() == 12,
        "{machine}"
    );
    let (again, _) = metrics(temp.path(), "field");
    assert_eq!(again["machine"], data["machine"]);
    let node = Command::new("/usr/bin/uname").arg("-n").output().unwrap();
    let node = String::from_utf8(node.stdout).unwrap();
    assert!(!node.trim().is_empty());
    assert!(!text.contains(node.trim()), "the host name is in {text}");
}

#[test]
fn field_totals_with_no_runs_say_so() {
    let temp = home();
    log(temp.path(), &[]);
    let (data, _) = metrics(temp.path(), "field");
    assert_eq!(data["runs"], json!(0), "{data}");
    assert_eq!(data.get("success_rate"), Some(&Value::Null), "{data}");
    assert_eq!(data.get("since"), Some(&Value::Null), "{data}");
}

#[test]
fn every_web_run_of_the_update_and_standup_has_the_owners_time() {
    let temp = home();
    log(
        temp.path(),
        &[
            web("2026-10-26T14:00:00Z", "pm_update", "open", 0.4),
            web("2026-10-26T14:03:00Z", "pm_update", "copy", 180.0),
            web("2026-10-26T15:00:00Z", "standup", "open", 0.2),
            web("2026-10-26T15:02:00Z", "standup", "copy", 120.0),
            web("2026-10-27T14:00:00Z", "pm_update", "open", 0.3),
            web("2026-10-27T14:04:00Z", "pm_update", "send", 240.0),
            web("2026-10-27T16:00:00Z", "inbox", "accept", 30.0),
        ],
    );
    let (data, _) = metrics(temp.path(), "time-saved");
    assert_eq!(data["weeks"].as_array().unwrap().len(), 1, "{data}");
    let actions = &data["weeks"][0]["actions"];
    let (pm, standup, inbox) = (
        &actions["pm_update"],
        &actions["standup"],
        &actions["inbox"],
    );
    assert_eq!(pm["runs"], json!(2), "{data}");
    assert_eq!(pm["runs_web"], json!(2));
    assert_eq!(pm["minutes_spent"], json!(7.0));
    assert_eq!(pm["time"], "web");
    assert_eq!(standup["runs"], json!(1));
    assert_eq!(standup["minutes_spent"], json!(2.0));
    assert_eq!(standup["time"], "web");
    assert_eq!(pm["minutes_saved"], json!(23.0));
    assert_eq!(inbox["runs"], json!(1));
    assert_eq!(inbox["minutes_spent"], json!(0.5));
    assert_eq!(
        pm["opened"],
        json!(2),
        "an open is counted but is not a run"
    );
}

#[test]
fn a_cli_run_keeps_its_cli_time_and_says_so() {
    let temp = home();
    log(
        temp.path(),
        &[
            cli_run(
                "2026-10-26T15:00:00Z",
                "work.standup",
                "standup",
                "ok",
                60000,
            ),
            web("2026-10-26T16:00:00Z", "pm_update", "copy", 120.0),
            cli_run("2026-10-27T15:00:00Z", "day.send", "pm_update", "ok", 6000),
        ],
    );
    let (data, _) = metrics(temp.path(), "time-saved");
    let actions = &data["weeks"][0]["actions"];
    assert_eq!(actions["standup"]["time"], "cli", "{data}");
    assert_eq!(actions["pm_update"]["time"], "web+cli");
    assert_eq!(actions["pm_update"]["runs_cli"], json!(1));
    assert_eq!(actions["pm_update"]["runs_web"], json!(1));
    assert_eq!(actions["pm_update"]["minutes_spent"], json!(2.1));
}

/// The web routes, in one test: the server reads this process's environment.
#[test]
fn the_web_timing_post_and_the_dashboard_read() {
    let temp = home();
    std::env::set_var("HOME", temp.path());
    std::env::set_var(
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(temp.path().join("data")),
    );
    std::env::set_var("CAREERBREW_KEY_FILE", temp.path().join("synthetic.key"));
    std::env::set_var("CAREERBREW_NOW", NOW);
    std::env::set_var("CAREERBREW_EVENTS", "on");
    std::env::set_var("DO_NOT_TRACK", "1");
    let state = State::new(
        Context::from_env().unwrap(),
        4173,
        Some("synthetic".into()),
        repo().join("web/dist"),
    );
    let send = |method: &str, target: &str, body: &str| {
        let request = Request {
            method: method.into(),
            target: target.into(),
            headers: vec![
                ("Host".into(), "127.0.0.1:4173".into()),
                ("X-Careerbrew-Token".into(), "synthetic".into()),
                ("Content-Length".into(), body.len().to_string()),
            ],
            http09: false,
        };
        let Outcome::Answer(reply) = state.handle(&request, body.as_bytes()) else {
            panic!("{target} handed over");
        };
        let cache = reply
            .header("X-Careerbrew-Cache")
            .unwrap_or_default()
            .to_owned();
        let value: Value = serde_json::from_slice(&reply.body).unwrap_or(Value::Null);
        (reply.status, value, cache)
    };
    let events = || read(temp.path(), "logs/events.jsonl");

    // One accepted post writes one content-free row.
    let (status, value, _) = send(
        "POST",
        "/api/timing",
        r#"{"saves": "standup", "step": "copy", "seconds": 61.25}"#,
    );
    assert_eq!((status, value), (200, json!({"logged": true})));
    let written = events();
    assert_eq!(written.lines().count(), 1, "{written}");
    let mut row: Value = serde_json::from_str(written.trim()).unwrap();
    let fields = row.as_object_mut().unwrap();
    fields.remove("ts");
    fields.remove("v");
    assert_eq!(
        row,
        json!({"event": "web.timing", "saves": "standup", "step": "copy", "seconds": 61.2})
    );

    for bad in [
        r#"{"saves": "lunch", "step": "copy", "seconds": 1}"#,
        r#"{"saves": "standup", "step": "paste", "seconds": 1}"#,
        r#"{"saves": "standup", "step": "copy", "seconds": -1}"#,
        r#"{"saves": "standup", "step": "copy", "seconds": true}"#,
        r#"{"saves": "standup", "step": "copy", "seconds": "Shipped the billing ledger"}"#,
        r#"{"saves": "standup", "step": "copy", "seconds": 90000}"#,
    ] {
        let (status, value, _) = send("POST", "/api/timing", bad);
        assert_eq!(status, 400, "{bad}: {value}");
    }
    assert_eq!(events().lines().count(), 1, "{}", events());

    // A timing post keeps every cached view; an owner's change drops them.
    // The first build may make folders, so ask until the answer is cached.
    let cached = (0..4).any(|_| {
        let (status, value, cache) = send("GET", "/api/focus", "");
        assert_eq!(status, 200, "{value}");
        cache == "hit"
    });
    assert!(cached, "the view was never cached");
    let (status, _, _) = send(
        "POST",
        "/api/timing",
        r#"{"saves": "pm_update", "step": "open", "seconds": 0.5}"#,
    );
    assert_eq!(status, 200);
    let (_, _, cache) = send("GET", "/api/focus", "");
    assert_eq!(cache, "hit", "a timing post cleared the view cache");
    send("POST", "/api/tasks/t999/done", r#"{"hours": 1}"#);
    let (_, _, cache) = send("GET", "/api/focus", "");
    assert_eq!(cache, "miss", "the control: a change clears the cache");

    // The dashboard block reads the weekly minutes and writes no file.
    log(
        temp.path(),
        &[web("2026-10-26T14:03:00Z", "pm_update", "copy", 180.0)],
    );
    #[cfg(target_os = "linux")]
    let bytes = || {
        std::fs::read_to_string("/proc/thread-self/io")
            .unwrap()
            .split_whitespace()
            .nth(1)
            .unwrap()
            .parse::<usize>()
            .unwrap()
    };
    #[cfg(target_os = "linux")]
    let (before, size) = {
        let rows = "{\"event\":\"web.api\"}\n".repeat(65536) + &events();
        put(temp.path(), "logs/events.jsonl", &rows);
        (bytes(), rows.len())
    };
    let (status, data, _) = send("GET", "/api/time-saved", "");
    #[cfg(target_os = "linux")]
    {
        let read = bytes() - before;
        assert!(
            (size..size + size / 2).contains(&read),
            "read {read} bytes for {size}"
        );
    }
    assert_eq!(status, 200, "{data}");
    assert_eq!(data["this_week"], "2026-W44");
    let last = data["weeks"].as_array().unwrap().last().unwrap();
    assert_eq!(last["week"], "2026-W44", "{data}");
    assert_eq!(last["start"], "2026-10-26");
    assert_eq!(last["minutes_saved"], json!(12.0));
    assert!(!temp.path().join("data/out/time-saved.json").exists());
}
