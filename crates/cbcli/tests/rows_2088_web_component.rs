//! Rows of `test_rust25_component.py` (#2088): goals, refused teach steps, watch
//! requests, the review view and the start line of `serve`. No Python runs.
//! Synthetic data only.
mod port_home;

use careerbrew_web::http::Request;
use careerbrew_web::server::Outcome;
use port_home::{Home, BIN};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read};
use std::process::{Command, Stdio};
use std::sync::{Mutex, MutexGuard};

const NOW: &str = "2026-11-20T10:00";

/// `front` sets the process environment.
fn env() -> MutexGuard<'static, ()> {
    static ENV: Mutex<()> = Mutex::new(());
    ENV.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The status and body of one POST, None where Rust does not serve it.
fn post(home: &Home, target: &str, body: &str) -> Option<(u16, Value)> {
    let request = Request {
        method: "POST".into(),
        target: target.into(),
        headers: vec![
            ("Host".into(), "127.0.0.1:4173".into()),
            ("X-Careerbrew-Token".into(), "synthetic-token".into()),
            ("Content-Type".into(), "application/json".into()),
            ("Content-Length".into(), body.len().to_string()),
        ],
        http09: false,
    };
    match home.front(NOW).handle(&request, body.as_bytes()) {
        Outcome::Answer(response) => {
            let body = serde_json::from_slice(&response.body).unwrap_or_default();
            Some((response.status, body))
        }
        Outcome::Forward(_) => None,
    }
}

/// Each file of one data folder with its bytes.
fn files(home: &Home, folder: &str) -> BTreeMap<String, Vec<u8>> {
    let Ok(entries) = std::fs::read_dir(home.data.join(folder)) else {
        return BTreeMap::new();
    };
    entries
        .map(|entry| {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            (name, std::fs::read(&path).unwrap_or_default())
        })
        .collect()
}

#[test]
fn grow_and_company_goals_are_served() {
    let _held = env();
    for (kind, company) in [
        ("grow", "null"),
        ("interview", "gitlab"),
        ("interview", "Synthetic Example Co"),
    ] {
        let goals = format!(
            "queue:\n- id: loop\n  kind: {kind}\n  title: Practice the loop\n  date: '2026-11-30'\n  company: {company}\n  topics: []\n  minutes_per_day: 90\n"
        );
        let home = Home::new(&[("goals.yaml", &goals)]);
        let (status, body) = home.get(NOW, "/api/goals").expect("native");
        assert_eq!(status, 200, "{company}: {body}");
        assert!(body.to_string().contains("Practice the loop"), "{body}");
    }
}

#[test]
fn a_refused_teach_step_is_400_and_writes_nothing() {
    let _held = env();
    let decided = r#"[{"id": "ap1", "title": "Send the draft", "detail": "", "by": "agent", "at": "2026-11-20T08:00:00+00:00", "status": "approved", "note": "", "decided_at": "2026-11-20T09:00:00+00:00"}]"#;
    for (name, files_in, step, result) in [
        (
            "blank drill",
            &[][..],
            json!({"kind": "drill", "drill": {"id": "any", "criteria": []}}),
            json!({"answer": "   ", "met": []}),
        ),
        (
            "decided approval",
            &[("approvals.json", decided)][..],
            json!({"kind": "approve", "approval": {"id": "ap1"}}),
            json!({"decision": "approved"}),
        ),
    ] {
        let home = Home::new(files_in);
        let done = || ["", "teach", "tutor", "jobs"].map(|folder| files_only(&home, folder));
        let before = done();
        let body = json!({"step": step, "result": result}).to_string();
        let answer = post(&home, "/api/teach/complete", &body).expect("native");
        assert_eq!(answer.0, 400, "{name}: {}", answer.1);
        assert_eq!(done(), before, "{name}");
    }
}

/// `files` without the lock files, which a refused step may leave.
fn files_only(home: &Home, folder: &str) -> BTreeMap<String, Vec<u8>> {
    let mut found = files(home, folder);
    found.retain(|name, _| !name.ends_with(".lock"));
    found
}

#[test]
fn a_watch_state_rust_does_not_read_is_not_served_and_nothing_changes() {
    let _held = env();
    for (state, control) in [
        (r#"{"state": "on", "running": true, "version": 2}"#, "pause"),
        (r#"{"state": "on", "version": "2"}"#, "pause"),
        (r#"{"state": "on", "version": 2.0}"#, "pause"),
        (r#"{"state": "on", "pid": "7", "version": 2}"#, "off"),
        (r#"{"state": "on", "pid": -7, "version": 2}"#, "off"),
        (r#"{"state": "#, "pause"),
    ] {
        let home = Home::new(&[("day/watch.json", state)]);
        let before = files(&home, "day");
        let answer = post(&home, &format!("/api/watch/{control}"), "{}");
        assert_eq!(answer, None, "{state}");
        assert_eq!(files(&home, "day"), before, "{state}");
    }
}

#[test]
fn a_folder_as_the_loop_file_stops_every_web_control_unwritten() {
    let _held = env();
    let state = r#"{"state": "on", "version": 2}"#;
    let home = Home::new(&[("day/watch.json", state)]);
    std::fs::create_dir(home.data.join("day/watch.loop.lock")).unwrap();
    for control in ["off", "pause", "resume", "reload"] {
        let answer = post(&home, &format!("/api/watch/{control}"), "{}");
        assert_eq!(answer, None, "{control}");
        assert_eq!(home.read("day/watch.json"), state, "{control}");
    }
}

#[test]
fn an_old_state_file_gains_the_new_keys_on_the_first_web_write() {
    let _held = env();
    let home = Home::new(&[("day/watch.json", r#"{"state": "paused"}"#)]);
    let answer = post(&home, "/api/watch/resume", "{}").expect("native");
    let watcher = json!({"watcher": {"reloads": 0, "state": "on", "running": false}});
    assert_eq!(answer, (200, watcher));
    let stored: Value = serde_json::from_str(&home.read("day/watch.json")).unwrap();
    let full = json!({"reloads": 0, "cpu_history": [], "state": "on", "version": 2});
    assert_eq!(stored, full);
}

#[test]
fn web_on_starts_a_stopped_watcher_with_the_native_loop() {
    let _held = env();
    let home = Home::new(&[("day/watch.json", r#"{"state": "off", "version": 2}"#)]);
    std::env::set_var("CAREERBREW_MODEL_SERVERS", "");
    let answer = post(&home, "/api/watch/on", "{}").expect("native");
    let stored: Value = serde_json::from_str(&home.read("day/watch.json")).unwrap();
    let pid = stored["pid"].as_i64().unwrap_or_default();
    let holder = std::fs::read_to_string(home.data.join("day/watch.loop.lock"));
    // Stop the loop before any assert can fail.
    if let Ok(pid) = libc::pid_t::try_from(pid) {
        if pid > 0 {
            // SAFETY: `kill` takes two integers; `pid` is positive, so no group.
            unsafe { libc::kill(pid, libc::SIGTERM) };
            for _ in 0..200 {
                // SAFETY: signal 0 only asks whether the process is there.
                if unsafe { libc::kill(pid, 0) } != 0 {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
        }
    }
    assert_eq!(answer.0, 200, "{}", answer.1);
    assert_eq!(answer.1["watcher"]["running"], true, "{}", answer.1);
    assert_eq!(holder.unwrap(), pid.to_string());
}

const REVIEW_FILES: &[(&str, &str)] = &[
    (
        "goals.yaml",
        "metrics:\n  score_separation:\n    success: 20\n    pivot: 5\n    question: Do the scores separate?\n",
    ),
    (
        "jobs/strategy.json",
        r#"{"tiers": {"dream": [{"company": "gitlab"}], "target": [{"company": "Example Widgets"}]}}"#,
    ),
    (
        "jobs/applications.jsonl",
        "{\"company\": \"Example Shop\", \"tier\": \"practice\", \"stage\": \"screen\", \"at\": \"2026-11-01\"}\n",
    ),
    ("jobs/chosen.json", "{\"1\": \"practice\"}\n"),
    (
        "metrics.jsonl",
        "{\"metric\": \"promo_coverage\", \"value\": 0.5, \"at\": \"2026-11-10T09:00:00+00:00\"}\n{\"metric\": \"promo_coverage\", \"value\": 0.75, \"at\": \"2026-11-19T09:00:00+00:00\"}\n",
    ),
    (
        "work/evidence.jsonl",
        "{\"id\": \"e1\", \"at\": \"2026-11-18T09:00:00+00:00\"}\n",
    ),
    (
        "prep/gitlab.json",
        "{\"runs\": [{\"at\": \"2026-11-19T09:00:00\", \"score\": 0.5}]}\n",
    ),
    (
        "prep/.hidden.json",
        "{\"runs\": [{\"at\": \"2026-11-19T09:00:00+00:00\", \"score\": 1.0}]}\n",
    ),
    (
        "career-ops/data/applications.md",
        "| # | Date | Company | Role | Score | Status | Report |\n|---|---|---|---|---|---|---|\n| 1 | 2026-11-02 | Acme | Engineer | 4/5 | Interview | [1](reports/1-acme.md) |\n",
    ),
];

/// One `GET /api/review` of a home with the files above and `extra`.
fn review(extra: &[(&str, &str)]) -> (Home, Option<(u16, Value)>) {
    let home = Home::new(REVIEW_FILES);
    for (name, text) in extra {
        home.write(name, text);
    }
    let ops = home.base.join("career-ops");
    std::fs::create_dir_all(&ops).unwrap();
    std::fs::write(
        ops.join("calibrate.mjs"),
        "console.log(JSON.stringify({verdict: {kind: 'separates'}, bands: [{interviewRate: 10}, {interviewRate: 35.5}]}))\n",
    )
    .unwrap();
    std::env::set_var("CAREERBREW_CAREER_OPS_DIR", &ops);
    std::env::set_var("CAREERBREW_EVENTS", "on");
    let answer = home.get(NOW, "/api/review");
    std::env::remove_var("CAREERBREW_CAREER_OPS_DIR");
    std::env::remove_var("CAREERBREW_EVENTS");
    (home, answer)
}

fn lines(home: &Home, name: &str) -> Vec<String> {
    let text = std::fs::read_to_string(home.data.join(name)).unwrap_or_default();
    text.lines().map(str::to_owned).collect()
}

#[test]
fn the_web_review_answers_and_records_its_row_and_event() {
    let _held = env();
    let (home, answer) = review(&[]);
    let (status, body) = answer.expect("native");
    assert_eq!(status, 200, "{body}");
    let value = |metric: &str| {
        let rows = body["metrics"].as_array().unwrap();
        let row = rows.iter().find(|row| row["metric"] == metric);
        row.map(|row| row["value"].clone()).unwrap_or_default()
    };
    assert_eq!(value("score_separation"), 25.5, "{body}");
    assert_eq!(value("prep_score"), 0.75, "{body}");
    assert!(value("practice_pass_rate").is_number(), "{body}");
    assert!(value("loops_sourced").is_number(), "{body}");
    assert_eq!(lines(&home, "review.jsonl").len(), 1);
    let events = lines(&home, "logs/events.jsonl");
    let ran = events.iter().filter(|row| row.contains("review.run"));
    assert_eq!(ran.count(), 1, "{events:?}");
}

#[test]
fn a_review_with_a_gap_list_is_served_and_recorded() {
    let _held = env();
    let (home, answer) = review(&[("tutor/gap-items.yaml", "items: []\n")]);
    let (status, body) = answer.expect("native");
    assert_eq!(status, 200, "{body}");
    assert_eq!(lines(&home, "review.jsonl").len(), 1);
}

#[test]
fn a_review_rust_cannot_measure_writes_no_row() {
    let _held = env();
    let bad = "{\"metric\": \"promo_coverage\", \"value\": true, \"at\": \"2026-11-19T09:00:00+00:00\"}\n";
    let (home, answer) = review(&[("metrics.jsonl", bad)]);
    assert_ne!(answer.map(|answer| answer.0), Some(200));
    assert!(lines(&home, "review.jsonl").is_empty());
}

#[test]
fn serve_names_its_address_and_never_prints_a_pinned_token() {
    let token = "synthetic-pinned-token-never-printed";
    let home = Home::new(&[]);
    let mut child = Command::new(BIN)
        .args(["serve", "--port", "0", "--dist"])
        .arg(home.base.join("dist"))
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", &home.base)
        .env("CAREERBREW_HOME", &home.data)
        .env("CAREERBREW_KEY_FILE", home.base.join("backup.key"))
        .env("CAREERBREW_SERVE_TOKEN", token)
        .env("BROWSER", "/usr/bin/true")
        .env("DO_NOT_TRACK", "1")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut out = BufReader::new(child.stdout.take().unwrap());
    let mut said = String::new();
    out.read_line(&mut said).unwrap();
    let _ = child.kill();
    out.read_to_string(&mut said).unwrap();
    let mut stderr = child.stderr.take().unwrap();
    stderr.read_to_string(&mut said).unwrap();
    let _ = child.wait();
    assert!(
        said.contains("careerbrew web app (native): http://127.0.0.1:"),
        "{said}"
    );
    assert!(!said.contains("synthetic-pinned-token"), "{said}");
}
