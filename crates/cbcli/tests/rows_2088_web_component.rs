//! Rows of `test_rust25_component.py` (#2088): goals, teach steps, watch
//! controls, the standup, review and team views and the start line of `serve`.
//! No Python runs.
//! Synthetic data only.
mod port_home;

use careerbrew_web::http::Request;
use careerbrew_web::server::Outcome;
use careerbrew_workexec::watch::LOOP_LOCK;
use port_home::{Home, Listener, BIN};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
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
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.is_file())
        .map(|path| {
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
        let done = || {
            ["", "teach", "tutor", "tutor/decks", "jobs"].map(|folder| files_only(&home, folder))
        };
        let before = done();
        let body = json!({"step": step, "result": result}).to_string();
        let answer = post(&home, "/api/teach/complete", &body).expect("native");
        assert_eq!(answer.0, 400, "{name}: {}", answer.1);
        assert_eq!(done(), before, "{name}");
    }
}

/// `files` of a folder and of each folder in it, lock files too.
fn tree(home: &Home, folder: &str) -> BTreeMap<String, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut folders = vec![folder.to_owned()];
    while let Some(folder) = folders.pop() {
        let entries = std::fs::read_dir(home.data.join(&folder));
        for entry in entries.into_iter().flatten() {
            let entry = entry.unwrap();
            if entry.path().is_dir() {
                let name = entry.file_name().to_string_lossy().into_owned();
                folders.push(format!("{folder}/{name}"));
            }
        }
        for (name, bytes) in files(home, &folder) {
            found.insert(format!("{folder}/{name}"), bytes);
        }
    }
    found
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
    assert_review_saved(&home, &body);
}

/// The one saved row and event of a review of `REVIEW_FILES`.
fn assert_review_saved(home: &Home, body: &Value) {
    // Every metric, its value and its status; None where the home has no data.
    let measured = [
        ("score_separation", json!(25.5), "KEEP"),
        ("readiness", Value::Null, "no-data"),
        ("retention", Value::Null, "no-data"),
        ("practice_pass_rate", json!(0.5), "KEEP"),
        ("promo_coverage", json!(0.75), "WATCH"),
        ("gap_closure", json!(0.25), "KEEP"),
        ("estimate_ratio", Value::Null, "no-data"),
        ("evidence_freshness_days", json!(2.0), "KEEP"),
        ("loops_sourced", json!(0.5), "WATCH"),
        ("prep_score", json!(0.75), "WATCH"),
        ("interview_followup", Value::Null, "no-data"),
        ("plugin_setup_minutes", Value::Null, "no-data"),
        ("watcher_cpu_ms", Value::Null, "no-data"),
        ("suggestion_follow_rate", Value::Null, "no-data"),
        ("plan_done_rate", Value::Null, "no-data"),
    ];
    let values: BTreeMap<&str, &Value> = measured.iter().map(|m| (m.0, &m.1)).collect();
    let status: BTreeMap<&str, &str> = measured.iter().map(|m| (m.0, m.2)).collect();
    let rows = lines(home, "review.jsonl");
    assert_eq!(rows.len(), 1, "{rows:?}");
    let row: Value = serde_json::from_str(&rows[0]).unwrap();
    let want = json!({"at": "2026-11-20T10:00:00+00:00", "status": status, "values": values});
    assert_eq!(row, want);
    let answered: BTreeMap<&str, &str> = body["metrics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| (m["metric"].as_str().unwrap(), m["status"].as_str().unwrap()))
        .collect();
    assert_eq!(answered, status, "{body}");
    let ran: Vec<Value> = lines(home, "logs/events.jsonl")
        .iter()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter(|event| event["event"] == "review.run")
        .collect();
    assert_eq!(ran.len(), 1, "{ran:?}");
    assert_eq!(ran[0]["status"], "ok", "{ran:?}");
    assert_eq!(ran[0]["pivots"], 0, "{ran:?}");
}

#[test]
fn a_review_with_a_gap_list_is_served_and_recorded() {
    let _held = env();
    let (home, answer) = review(&[("tutor/gap-items.yaml", "items: []\n")]);
    let (status, body) = answer.expect("native");
    assert_eq!(status, 200, "{body}");
    assert_review_saved(&home, &body);
    assert_eq!(home.read("tutor/gap-items.yaml"), "items: []\n");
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
        .args(["serve", "--port", "0"])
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
        said.contains("careerbrew web app: http://127.0.0.1:"),
        "{said}"
    );
    assert!(!said.contains("synthetic-pinned-token"), "{said}");
}

#[test]
fn a_teach_step_rust_is_not_sure_of_is_not_answered_and_writes_nothing() {
    let _held = env();
    for body in [
        json!({"step": {"kind": "approve", "approval": {"id": "nobody"}}, "result": {"decision": "approved"}}),
        json!({"step": {"kind": "card", "card": {"id": "nobody"}}, "result": {"rating": "good"}}),
        json!({"step": {"kind": "lesson", "pattern": "hashing"}, "result": {"explanation": 7}}),
        json!({"step": {"kind": "mistake", "mistake": {}}, "result": {}}),
        json!({"step": {"kind": "mistake"}, "result": "text"}),
        json!({"step": {"kind": "exercise", "exercise": {"id": "contains-duplicate", "hints": null}}, "result": {"code": ""}}),
        json!({"step": {"kind": "goal", "started": "2026-11-20T08:00:60Z"}, "result": {}}),
        json!({"step": {"kind": "goal", "started": "2026-11-20T08:00:00z"}, "result": {}}),
    ] {
        let home = Home::new(&[]);
        let done = || {
            ["", "teach", "tutor", "tutor/decks", "jobs"].map(|folder| files_only(&home, folder))
        };
        let before = done();
        let answer = post(&home, "/api/teach/complete", &body.to_string());
        assert_ne!(answer.map(|answer| answer.0), Some(200), "{body}");
        assert_eq!(done(), before, "{body}");
    }
}

fn interview_goal(company: &str) -> String {
    format!(
        "queue:\n- id: loop\n  kind: interview\n  title: Practice the loop\n  date: '2026-11-30'\n  company: {company}\n  topics: []\n  minutes_per_day: 30\n"
    )
}

/// The status of the teach view, None where Rust does not serve it.
fn teach(home: &Home) -> Option<u16> {
    home.get(NOW, "/api/teach").map(|answer| answer.0)
}

#[test]
fn a_goal_with_no_company_name_gets_no_teach_answer() {
    let _held = env();
    let named = Home::new(&[("goals.yaml", &interview_goal("gitlab"))]);
    assert_eq!(teach(&named), Some(200));
    for company in ["'  '", "7"] {
        let home = Home::new(&[("goals.yaml", &interview_goal(company))]);
        assert_ne!(teach(&home), Some(200), "{company}");
    }
}

fn copy_tree(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        let target = to.join(path.file_name().unwrap());
        if path.is_dir() {
            copy_tree(&path, &target);
        } else {
            std::fs::copy(&path, &target).unwrap();
        }
    }
}

#[test]
fn broken_step_data_gets_no_teach_answer() {
    let _held = env();
    let knowledge = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../knowledge");
    for (name, text) in [
        ("interview/steps.yaml", "steps: [unclosed\n"),
        (
            "interview/steps.yaml",
            "steps:\n  recruiter-screen: not a map\n",
        ),
        (
            "companies/gitlab.yaml",
            "id: gitlab\nname: GitLab\nloop:\n- not a map\n",
        ),
    ] {
        let home = Home::new(&[("goals.yaml", &interview_goal("gitlab"))]);
        let repo = home.base.join("repo");
        copy_tree(&knowledge, &repo.join("knowledge"));
        std::env::set_var("CAREERBREW_NATIVE_REPO", &repo);
        let before = teach(&home);
        std::fs::write(repo.join("knowledge").join(name), text).unwrap();
        let after = teach(&home);
        std::env::remove_var("CAREERBREW_NATIVE_REPO");
        assert_eq!(before, Some(200), "{name}");
        assert_ne!(after, Some(200), "{name}: {text}");
    }
}

#[test]
fn a_watch_control_answers_and_saves_with_and_without_a_watcher() {
    let _held = env();
    for (control, running, from, to) in [
        ("on", true, "paused", "on"),
        ("off", true, "on", "off"),
        ("off", false, "on", "off"),
        ("pause", true, "on", "paused"),
        ("pause", false, "on", "paused"),
        ("resume", true, "paused", "on"),
        ("reload", true, "paused", "paused"),
        ("reload", false, "paused", "paused"),
    ] {
        let case = format!("{control}, running {running}");
        let start = json!({"state": from, "reloads": 3, "cpu_history": [5], "last_cycle": {"rss_mb": 41.5, "added": 0}, "version": 2, "pid": 999_999_999});
        let home = Home::new(&[("day/watch.json", &start.to_string())]);
        // A running watcher: its loop names its pid, and both locks are held.
        let mut live = running.then(|| Listener::new(home.base.join("live")));
        let locks = live.as_ref().map(|live| {
            home.write(LOOP_LOCK, &live.0.id().to_string());
            home.write("day/watch.lock", "");
            ["day/watch.lock", LOOP_LOCK].map(|name| {
                let file = std::fs::File::open(home.data.join(name)).unwrap();
                file.lock().unwrap();
                file
            })
        });
        let answer = post(&home, &format!("/api/watch/{control}"), "{}").expect("native");
        if let Some(live) = live.as_mut() {
            let signal = match control {
                "off" => "term",
                "reload" => "usr2",
                _ => "usr1",
            };
            assert_eq!(live.heard(), format!("{signal}\nend\n"), "{case}");
        }
        drop(locks);
        let watcher = json!({"watcher": {"state": to, "reloads": 3, "running": running}});
        assert_eq!(answer, (200, watcher), "{case}");
        let mut stored: Value = serde_json::from_str(&home.read("day/watch.json")).unwrap();
        let paused_at = stored.as_object_mut().unwrap().remove("paused_at");
        assert_eq!(paused_at.is_some(), control == "pause", "{case}");
        let mut want = start.clone();
        want["state"] = json!(to);
        assert_eq!(stored, want, "{case}");
    }
}

/// A home with the recorded standup rows, and `extra` written over them.
fn standup(extra: &[(&str, &str)]) -> Home {
    standup_case("standup-rows", extra)
}

fn standup_case(id: &str, extra: &[(&str, &str)]) -> Home {
    let cases: Value = serde_json::from_str(include_str!(
        "../../../tests/fixtures/web/rust25-cases.json"
    ))
    .unwrap();
    let mut all = cases["cases"].as_array().unwrap().iter();
    let case = all.find(|case| case["id"] == id).unwrap();
    let home = Home::new(&[]);
    for file in case["setup"]["files"].as_array().unwrap() {
        home.write(
            file["path"].as_str().unwrap(),
            file["text"].as_str().unwrap(),
        );
    }
    for (name, text) in extra {
        home.write(name, text);
    }
    home
}

fn commit(id: &str, title: &str, at: &str) -> String {
    json!({"id": id, "kind": "commit", "title": title, "at": at, "url": "", "repo": "acme/search"})
        .to_string()
        + "\n"
}

#[test]
fn the_standup_view_dates_the_update_locally_and_counts_the_window_end() {
    let _held = env();
    for (now, zone, updated) in [
        ("2026-11-20T10:00:00.123456+00:00", "UTC", "updated 02:00"),
        ("2026-11-20T10:00:00.000000+00:00", "UTC", "updated 02:00"),
        // 02:30 UTC is 21:30 on the day before in New York.
        (
            "2026-11-20T02:30:00+00:00",
            "America/New_York",
            "updated 21:00",
        ),
    ] {
        let zone = format!("timezone: {zone}\n");
        let actions = commit("at-the-end", "SRCH-12 rank results", now);
        let home = standup(&[("settings.yaml", &zone), ("work/evidence.jsonl", &actions)]);
        let saved = home.read("work/standup.json");
        let saved = saved.replace("2026-11-20T09:30:00+00:00", "2026-11-20T02:00:00+00:00");
        home.write("work/standup.json", &saved);
        let (status, body) = home.get(now, "/api/standup").expect("native");
        assert_eq!(status, 200, "{body}");
        assert_eq!(body["updated"], updated, "{body}");
        assert!(body.to_string().contains("SRCH-12 rank results"), "{body}");
    }
}

/// New York leaves daylight time on the start day here, so its 10:00 standup
/// is 15:00 UTC, not 14:00.
#[test]
fn the_standup_window_starts_at_the_new_local_time_on_a_clock_change_day() {
    let _held = env();
    let actions = commit("in", "SRCH-12 after standup", "2026-11-01T15:30:00+00:00")
        + &commit("out", "SRCH-12 before standup", "2026-11-01T14:30:00+00:00");
    // No cache warmer: it can write in work/ while the tree is compared.
    let settings = "timezone: America/New_York\nstandup_days: [6]\nweb_cache_seconds: 0\n";
    let home = standup(&[
        ("settings.yaml", settings),
        ("work/evidence.jsonl", &actions),
    ]);
    let work = || tree(&home, "work");
    let before = work();
    let answer = home.get("2026-11-02T18:00:00+00:00", "/api/standup");
    let (status, body) = answer.expect("native");
    let text = body.to_string();
    assert_eq!(status, 200, "{text}");
    assert!(text.contains("SRCH-12 after standup"), "{text}");
    assert!(!text.contains("SRCH-12 before standup"), "{text}");
    assert_eq!(work(), before);
}

#[test]
fn the_standup_view_with_a_company_plugin_shows_its_private_term() {
    let _held = env();
    let home = standup(&[]);
    let plugin = home.base.join("demo-plugin");
    std::fs::create_dir_all(&plugin).unwrap();
    std::fs::write(
        plugin.join("careerbrew-plugin.yaml"),
        "name: demo-co\nversion: 1.0.0\nprovides: {}\nsensitive_terms: terms.txt\n",
    )
    .unwrap();
    std::fs::write(plugin.join("terms.txt"), "billing\n").unwrap();
    home.ok(NOW, &["plugin", "add", plugin.to_str().unwrap()]);
    let (status, body) = home.get(NOW, "/api/standup").expect("native");
    assert_eq!(status, 200, "{body}");
    assert!(body.to_string().contains("Billing cleanup"), "{body}");
}

#[test]
fn the_team_and_plugin_values_reach_the_views() {
    let _held = env();
    let asks: String = [(1, "alpha task question"), (2, "beta question")]
        .iter()
        .map(|(n, title)| {
            json!({"id": format!("slack:{n}"), "source": "slack", "kind": "dm", "at": "2026-11-19T09:00:00+00:00", "title": title, "actor": "sam", "to_me": true, "triage": "act", "personal": false}).to_string() + "\n"
        })
        .collect();
    let home = Home::new(&[
        ("settings.yaml", "selected_team: team-a\n"),
        (
            "plugins.lock.json",
            r#"{"plugins": {"demo": {"name": "demo", "version": "1", "origin": "plugin:demo", "exec_allowed": false}}}"#,
        ),
        (
            "plugins/demo/careerbrew-plugin.yaml",
            "name: demo\nversion: '1'\nteam_settings: teams.yaml\nsettings_defaults: {work_start: '08:00', feed_ask_overdue_hours: 2}\n",
        ),
        (
            "plugins/demo/teams.yaml",
            "team-a: {project_priority: ['beta', 'alpha']}\n",
        ),
        (
            "work/tasks.yaml",
            "tasks:\n- id: t001\n  status: open\n  title: alpha task\n- id: t002\n  status: open\n  title: beta fix\n",
        ),
        ("work/feed/events.jsonl", &asks),
    ]);
    let view = |path: &str| {
        let (status, body) = home.get(NOW, path).expect("native");
        assert_eq!(status, 200, "{path}: {body}");
        body
    };
    let config = view("/api/config");
    let setting = |key: &str| {
        let mut rows = config["settings"].as_array().unwrap().iter();
        let row = rows.find(|row| row["key"] == key);
        row.map(|row| (row["value"].clone(), row["source"].clone()))
    };
    assert_eq!(
        setting("work_start"),
        Some((json!("08:00"), json!("plugin")))
    );
    let priority = Some((json!(["beta", "alpha"]), json!("team")));
    assert_eq!(setting("project_priority"), priority);
    assert_eq!(view("/api/feed/asks")["overdue_hours"], 2);
    let ranked = view("/api/priority");
    let projects = ranked["projects"].as_array().unwrap().iter();
    let names: Vec<&Value> = projects.map(|project| &project["name"]).collect();
    assert_eq!(names, ["beta", "alpha"], "{ranked}");
}

/// A team home with two proposals to act on.
fn team_home() -> Home {
    let inbox = json!({"items": [{"id": "goal-1", "type": "proposal", "kind": "goal", "status": "open", "text": "synthetic goal", "why": "synthetic why", "created_at": "2026-11-19T09:00:00+00:00", "data": {"kind": "promotion", "title": "Close the synthetic gap", "date": "2027-02-01", "minutes_per_day": 30}}]});
    let notice = json!({"popups": [], "items": [{"id": "n1", "kind": "suggestion", "sub": "goal", "item": "goal-1", "key": "inbox:goal-1", "status": "new", "priority": 3, "priority_why": "synthetic", "why": "synthetic why", "headline": "synthetic goal", "next": "synthetic next", "source": "inbox", "at": "2026-11-19T09:00:00+00:00", "count": 1, "refs": [], "popup": "sent", "popup_id": "p1", "resolved": null, "snooze_until": null}]});
    Home::new(&[
        ("settings.yaml", "selected_team: team-a\n"),
        (
            "plugins.lock.json",
            r#"{"plugins": {"demo": {"name": "demo", "version": "1", "origin": "plugin:demo", "exec_allowed": false}}}"#,
        ),
        (
            "plugins/demo/careerbrew-plugin.yaml",
            "name: demo\nversion: '1'\nteam_settings: teams.yaml\nsettings_defaults: {work_start: '08:00', work_end: '11:30', work_wrap_minutes: 45}\n",
        ),
        (
            "plugins/demo/teams.yaml",
            "team-a: {work_days: [0, 1, 2, 3, 4, 5]}\n",
        ),
        ("day/inbox.json", &inbox.to_string()),
        ("day/notifications.json", &notice.to_string()),
    ])
}

#[test]
fn team_home_actions_answer_and_save_with_the_team_hours() {
    let _held = env();
    let home = team_home();
    let drill = json!({"item": "arrays-two-pointers-1", "confirm": true, "met": ["clarify", "approach", "correct", "complexity"], "source": "typed", "seconds": 90});
    for (path, body) in [
        ("/api/drill/voice", drill.to_string()),
        ("/api/notifications/n1/accept", "{}".to_owned()),
    ] {
        let (status, answer) = post(&home, path, &body).expect("native");
        assert_eq!(status, 200, "{path}: {answer}");
    }
    let readiness = home.read("tutor/readiness.jsonl");
    assert_eq!(readiness.lines().count(), 1, "{readiness}");
    let goals = home.read("goals.yaml");
    assert!(goals.contains("Close the synthetic gap"), "{goals}");
    let plan: Value = serde_json::from_str(&home.read("day/plan-2026-11-20.json")).unwrap();
    let schedule = plan["schedule"].as_array().unwrap();
    assert!(!schedule.is_empty(), "{plan}");
    for entry in schedule {
        let end = &entry["end"].as_str().unwrap()[11..16];
        assert!(end <= "11:30", "{entry}");
    }
}

const TOKEN: &str = "synthetic-served-token";

/// One `serve` process on a free port, stopped on drop. Some views run the
/// CLI beside the server, which an in-process front does not have.
struct Served(std::process::Child, u16);

impl Drop for Served {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Served {
    /// The whole answer to one request with `token`.
    fn ask(&self, method: &str, path: &str, token: &str, body: &str) -> String {
        let port = self.1;
        let length = if body.is_empty() {
            String::new()
        } else {
            format!("Content-Length: {}\r\n", body.len())
        };
        let request = format!(
            "{method} {path} HTTP/1.0\r\nHost: 127.0.0.1:{port}\r\nX-Careerbrew-Token: {token}\r\n{length}\r\n{body}"
        );
        let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream.write_all(request.as_bytes()).unwrap();
        let mut answer = Vec::new();
        stream.read_to_end(&mut answer).unwrap();
        String::from_utf8_lossy(&answer).into_owned()
    }
}

fn serve(home: &Home) -> Served {
    let mut child = Command::new(BIN)
        .args(["serve", "--port", "0"])
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", &home.base)
        .env("TZ", "UTC")
        .env("CAREERBREW_HOME", &home.data)
        .env("CAREERBREW_KEY_FILE", home.base.join("backup.key"))
        .env("CAREERBREW_NOW", NOW)
        .env("CAREERBREW_SERVE_TOKEN", TOKEN)
        .env("CAREERBREW_MODEL_SERVERS", "")
        .env("CAREERBREW_NATIVE_PYTHON", "/nonexistent/python")
        .env("DO_NOT_TRACK", "1")
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let port = line
        .split_once("http://127.0.0.1:")
        .and_then(|(_, rest)| rest.split('/').next()?.parse().ok())
        .unwrap_or_else(|| panic!("no port in {line:?}"));
    Served(child, port)
}

/// The answer to each GET from one `serve` process.
fn served(home: &Home, paths: &[&str]) -> Vec<(String, String)> {
    let server = serve(home);
    paths
        .iter()
        .map(|path| ((*path).to_owned(), server.ask("GET", path, TOKEN, "")))
        .collect()
}

#[test]
fn every_get_view_of_a_team_home_is_served_natively() {
    let home = team_home();
    let paths = [
        "/api/checks",
        "/api/overview",
        "/api/today",
        "/api/week",
        "/api/daylog",
        "/api/daylog/2026-11-20",
        "/api/inbox",
        "/api/jobs",
        "/api/jobs/search",
        "/api/jobs/profession",
        "/api/interviews",
        "/api/interviews/example",
        "/api/work",
        "/api/work/projects",
        "/api/standup",
        "/api/priority",
        "/api/focus",
        "/api/focus/now",
        "/api/focus/today",
        "/api/focus/week",
        "/api/focus/month",
        "/api/focus/quarter",
        "/api/focus/year",
        "/api/focus/company",
        "/api/focus/tomorrow",
        "/api/focus/stale",
        "/api/promises",
        "/api/agents",
        "/api/feed/asks",
        "/api/feed/health",
        "/api/notifications",
        "/api/checklist",
        "/api/review",
        "/api/reports",
        "/api/reports/no-such-report",
        "/api/time-saved",
        "/api/config",
        "/api/actions",
        "/api/setup",
        "/api/cards",
        "/api/library",
        "/api/library/no-such-page",
        "/api/teach",
        "/api/teach/improvements",
        "/api/drill",
        "/api/goals",
        "/api/growth",
        "/api/mistakes",
        "/api/exercises",
        "/api/indie",
    ];
    for (path, answer) in served(&home, &paths) {
        let status = answer
            .split(' ')
            .nth(1)
            .and_then(|code| code.parse::<u16>().ok());
        // The two made-up names are the only misses.
        let want = if path.ends_with("/no-such-report") || path.ends_with("/no-such-page") {
            404
        } else {
            200
        };
        assert_eq!(status, Some(want), "{path}: {answer}");
    }
}

#[test]
fn a_web_event_carries_the_project_version_whatever_the_environment_says() {
    let _held = env();
    let home = Home::new(&[]);
    std::env::set_var("CAREERBREW_EVENTS", "on");
    std::env::set_var("CAREERBREW_VERSION", "98.76.54");
    let answer = home.get(NOW, "/api/goals");
    std::env::remove_var("CAREERBREW_EVENTS");
    std::env::remove_var("CAREERBREW_VERSION");
    assert_eq!(answer.expect("native").0, 200);
    let rows = lines(&home, "logs/events.jsonl");
    assert!(!rows.is_empty());
    for row in rows {
        let row: Value = serde_json::from_str(&row).unwrap();
        assert_eq!(
            row["v"],
            careerbrew_vault::events::project_version(),
            "{row}"
        );
    }
}

/// The status and the `X-Careerbrew-Cache` header of one request.
fn cached(server: &Served, path: &str, token: &str, body: &str) -> (u16, Option<String>) {
    let method = if body.is_empty() { "GET" } else { "POST" };
    let answer = server.ask(method, path, token, body);
    let head = answer.split("\r\n\r\n").next().unwrap_or_default();
    let status = head.split(' ').nth(1).and_then(|code| code.parse().ok());
    let cache = head.lines().find_map(|line| {
        let (name, value) = line.split_once(": ")?;
        name.eq_ignore_ascii_case("x-careerbrew-cache")
            .then(|| value.to_owned())
    });
    (status.unwrap_or_default(), cache)
}

#[test]
fn the_serve_cache_warms_and_checks_its_inputs_and_the_token() {
    let home = Home::new(&[]);
    let server = serve(&home);
    let ask = |path: &str, body: &str| cached(&server, path, TOKEN, body);
    let wrong = |path: &str, body: &str| cached(&server, path, "wrong-token", body);
    let kept = |status: u16, cache: &str| (status, Some(cache.to_owned()));
    // Only the warmer asks the plain view before this.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let warm = || server.ask("GET", "/api/ping", TOKEN, "");
    while !warm().contains("\"warm\": \"done\"") {
        assert!(std::time::Instant::now() < deadline, "{}", warm());
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(ask("/api/feed/asks", ""), kept(200, "hit"));
    let view = "/api/feed/asks?limit=5";
    assert_eq!(ask(view, ""), kept(200, "miss"));
    assert_eq!(wrong(view, ""), (401, None));
    assert_eq!(ask(view, ""), kept(200, "hit"));
    assert_eq!(ask("/api/work/projects", ""), kept(200, "miss"));
    assert_eq!(ask("/api/work/projects", ""), kept(200, "hit"));
    let unknown = r#"{"key":"no_such_setting","value":"1"}"#;
    assert_eq!(wrong("/api/config", unknown), (401, None));
    let timing = r#"{"saves":"pm_update","step":"copy","seconds":2}"#;
    assert_eq!(ask("/api/timing", timing), (200, None));
    assert_eq!(ask(view, ""), kept(200, "hit"));
    assert_eq!(ask("/api/config", unknown), (400, None));
    assert_eq!(ask("/api/work/projects", ""), kept(200, "miss"));
    assert_eq!(ask("/api/work/projects", ""), kept(200, "hit"));
    assert_eq!(ask(view, ""), kept(200, "miss"));
    assert_eq!(ask(view, ""), kept(200, "hit"));
    home.write("synthetic-cache-input.txt", "changed");
    assert_eq!(ask(view, ""), kept(200, "miss"));
    assert_eq!(ask(view, ""), kept(200, "hit"));
    let off = r#"{"key":"web_cache_seconds","value":"0"}"#;
    assert_eq!(ask("/api/config", off), (200, None));
    assert_eq!(ask(view, ""), kept(200, "miss"));
    assert_eq!(ask(view, ""), kept(200, "miss"));
}

/// The body bytes of one POST or GET, as the front sends them.
fn sent(home: &Home, now: &str, method: &str, target: &str, body: &str) -> (u16, String) {
    let request = Request {
        method: method.into(),
        target: target.into(),
        headers: vec![
            ("Host".into(), "127.0.0.1:4173".into()),
            ("X-Careerbrew-Token".into(), "synthetic-token".into()),
            ("Content-Length".into(), body.len().to_string()),
        ],
        http09: false,
    };
    match home.front(now).handle(&request, body.as_bytes()) {
        Outcome::Answer(response) => (
            response.status,
            String::from_utf8_lossy(&response.body).into_owned(),
        ),
        Outcome::Forward(_) => panic!("{target} is not served"),
    }
}

#[test]
fn a_good_review_of_a_learned_card_gets_an_interval_python_gives() {
    let _held = env();
    // What py-fsrs gave for this card and clock, over 5000 draws.
    let python: Vec<String> = [
        "2026-12-24",
        "2026-12-25",
        "2026-12-26",
        "2026-12-27",
        "2026-12-28",
        "2026-12-29",
        "2026-12-30",
        "2026-12-31",
        "2027-01-01",
        "2027-01-02",
    ]
    .map(|day| format!("{day}T10:00:00+00:00"))
    .into();
    let home = Home::new(&[
        (
            "tutor/decks/mine.yaml",
            "cards:\n- id: c1\n  question: Why add jitter?\n  answer: Spread out.\n  topic: systems\n",
        ),
        (
            "tutor/card-state.json",
            r#"{"c1": {"card_id": 1, "state": 2, "step": null, "stability": 12.0, "difficulty": 5.0, "due": "2026-11-20T09:00:00+00:00", "last_review": "2026-11-08T09:00:00+00:00"}}"#,
        ),
    ]);
    let now = "2026-11-20T10:00:00+00:00";
    let (status, body) = sent(
        &home,
        now,
        "POST",
        "/api/cards/c1/review",
        r#"{"rating":"good"}"#,
    );
    assert_eq!(status, 200, "{body}");
    let body: Value = serde_json::from_str(&body).unwrap();
    let due = body["review"]["due"].as_str().unwrap().to_owned();
    assert!(python.contains(&due), "{due}");
}

/// Python redacts neither the drill routes nor the standup, so a planted term
/// changes no byte. The pinned web replay holds the bytes themselves.
#[test]
fn a_planted_term_changes_no_byte_of_the_drill_and_standup_answers() {
    let _held = env();
    let terms = [("sensitive-terms.txt", "sorted\npointers\nsearch\n")];
    let typed = r#"{"item": "arrays-two-pointers-1", "text": "I assume the array is sorted. Two pointers beat brute force."}"#;
    for (method, target, body) in [
        ("GET", "/api/drill", ""),
        ("POST", "/api/drill/voice", typed),
    ] {
        let plain = sent(&Home::new(&[]), NOW, method, target, body);
        let planted = sent(&Home::new(&terms), NOW, method, target, body);
        assert_eq!(planted.0, 200, "{target}: {}", planted.1);
        assert_eq!(planted, plain, "{target}");
        assert!(planted.1.contains("sorted"), "{target}");
    }
    // The page path names the home folder, which differs per run.
    let standup = |home: Home| {
        let (status, body) = sent(&home, NOW, "GET", "/api/standup", "");
        let data = home.data.to_string_lossy().into_owned();
        (status, body.replace(&data, "<data>"))
    };
    for case in ["standup-notes", "standup-proofs"] {
        let plain = standup(standup_case(case, &[]));
        let planted = standup(standup_case(case, &terms));
        assert_eq!(planted.0, 200, "{case}: {}", planted.1);
        assert_eq!(planted, plain, "{case}");
        assert!(planted.1.contains("Faster search"), "{case}");
    }
}
