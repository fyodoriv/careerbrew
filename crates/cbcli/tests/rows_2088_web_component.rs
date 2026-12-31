//! Web component contracts (#2088, #2276). Each home owns its saved records.
//! Only the practice runner executes submitted exercise code.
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
        assert_eq!(body["upcoming"]["title"], "Practice the loop", "{body}");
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
        // `web_rows_server.rs` checks an odd version and an odd pid.
        (r#"{"state": "on", "running": true, "version": 2}"#, "pause"),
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
    let answer = post(&home, "/api/watch/off", "{}").expect("native");
    let watcher = json!({"watcher": {"reloads": 0, "state": "off", "running": false}});
    assert_eq!(answer, (200, watcher));
    let stored: Value = serde_json::from_str(&home.read("day/watch.json")).unwrap();
    let full = json!({"reloads": 0, "cpu_history": [], "state": "off", "version": 2});
    assert_eq!(stored, full);
}

#[test]
fn watch_on_rejects_a_bad_start_before_changing_the_saved_day() {
    let _held = env();
    let home = Home::new(&[
        (
            "settings.yaml",
            "# work_start: '09:00'\nwork_end: '１７:３０'\nwork_start: '２４:００'\n",
        ),
        ("day/watch.json", r#"{"state":"off"}"#),
        (
            "day/plan-2026-11-20.json",
            r#"{"schedule":[{"task":"t1","reason":"scheduled"}]}"#,
        ),
    ]);
    let before = files(&home, "day");
    let answer = post(&home, "/api/watch/on", "{}").expect("native");
    assert_eq!(
        answer,
        (
            400,
            json!({"error": "error: settings.yaml, line 3: work_start is not a time (fix: set work_start to a quoted time such as '09:00'). Nothing was changed."})
        )
    );
    assert_eq!(files(&home, "day"), before);
}

#[test]
fn web_on_starts_a_stopped_watcher_with_the_native_loop() {
    let _held = env();
    let home = Home::new(&[("day/watch.json", r#"{"state": "off", "version": 2}"#)]);
    check_start(&home, "/api/watch/on");
}

#[test]
fn web_resume_starts_a_missing_loop_after_restart() {
    // Intentional difference from Python (#3212). The button starts a real loop.
    let _held = env();
    let home = Home::new(&[("day/watch.json", r#"{"state": "paused"}"#)]);
    check_start(&home, "/api/watch/resume");
}

fn check_start(home: &Home, path: &str) {
    std::env::set_var("CAREERBREW_MODEL_SERVERS", "");
    let answer = post(home, path, "{}").expect("native");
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
    assert_eq!(answer.1["watcher"]["state"], "on");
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
    assert_review_saved(&home, &body);
}

fn records(home: &Home, name: &str) -> Vec<Value> {
    lines(home, name)
        .iter()
        .map(|row| serde_json::from_str(row).unwrap())
        .collect()
}

/// The one saved row and event of a review of `REVIEW_FILES`.
fn assert_review_saved(home: &Home, body: &Value) {
    // Every metric, its value and its status; None where the home has no data.
    let measured = [
        ("score_separation", json!(25.5), "KEEP"),
        ("readiness", Value::Null, "no-data"),
        ("retention", Value::Null, "no-data"),
        // Intentional difference #3344. Only the onsite has a result.
        ("practice_pass_rate", json!(1.0), "KEEP"),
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
    // The tracker maps Interview to onsite. One of two target companies
    // has a sourced loop. Both prep runs count, including the hidden file.
    let rows = records(home, "review.jsonl");
    let want = json!({"at": "2026-11-20T10:00:00+00:00", "status": status, "values": values});
    assert_eq!(rows, [want]);
    let answered: Vec<Value> = body["metrics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| json!([m["metric"], m["value"], m["status"]]))
        .collect();
    let shown: Vec<Value> = measured.iter().map(|m| json!([m.0, m.1, m.2])).collect();
    assert_eq!(answered, shown, "{body}");
    let ran: Vec<Value> = records(home, "logs/events.jsonl")
        .into_iter()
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
        .env(
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(&home.data),
        )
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
    assert!(
        body["rows"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["title"] == "Billing cleanup"),
        "{body}"
    );
}

#[test]
fn the_team_and_plugin_values_reach_the_views() {
    let _held = env();
    let home = team_home();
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
    for (key, expected) in [
        ("ladder", json!("demo-eng")),
        ("target_level", json!("staff")),
        ("standup_days", json!([0, 2, 4])),
        ("standup_time", json!("08:30")),
        ("standup_minutes", json!(20)),
        ("standup_tz", json!("Europe/Paris")),
        ("standup_me", json!(["sam"])),
        ("standup_window", json!("since-last")),
    ] {
        assert_eq!(setting(key), Some((expected, json!("plugin"))), "{key}");
    }
    let standup = view("/api/standup");
    let work = view("/api/work");
    let promo = &work["promo"];
    assert_eq!(promo["ladder"], "demo-eng", "{promo}");
    assert_eq!(promo["level"], "staff");
    let ids: Vec<_> = promo["competencies"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| &row["id"])
        .collect();
    assert_eq!(
        ids,
        [
            "shipping",
            "quality",
            "impact",
            "design",
            "ownership",
            "leadership",
            "collaboration"
        ]
    );
    assert_eq!(
        standup["window"]["start"], "2026-11-20T08:30:00+01:00",
        "{standup}"
    );
    assert_eq!(setting("project_priority"), priority);
    assert_eq!(view("/api/feed/asks")["overdue_hours"], 2);
    let ranked = view("/api/priority");
    let projects = ranked["projects"].as_array().unwrap().iter();
    let names: Vec<&Value> = projects.map(|project| &project["name"]).collect();
    assert_eq!(names, ["beta", "alpha"], "{ranked}");
}

/// A team home with two proposals to act on.
fn team_home() -> Home {
    let asks: String = [(1, "alpha task question"), (2, "beta question")]
        .iter()
        .map(|(n, title)| {
            json!({"id": format!("slack:{n}"), "source": "slack", "kind": "dm", "at": "2026-11-19T09:00:00+00:00", "title": title, "actor": "sam", "to_me": true, "triage": "act", "personal": false}).to_string() + "\n"
        })
        .collect();
    let ladder = include_str!("../../../knowledge/ladders/generic-swe.yaml")
        .replace("id: generic-swe", "id: demo-eng")
        .replace("- id: delivery", "- id: shipping");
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
            "name: demo\nversion: '1'\nteam_settings: teams.yaml\nsettings_defaults: {work_start: '08:00', work_end: '11:30', work_wrap_minutes: 45, feed_ask_overdue_hours: 2, target_level: staff, ladder: demo-eng, pm_report_title: Team update, notify_min_priority: 2, standup_time: '08:30', standup_days: [0, 2, 4], standup_minutes: 20, standup_proof_minutes: 5, standup_window: since-last, standup_me: [sam], standup_tz: Europe/Paris}\n",
        ),
        (
            "plugins/demo/teams.yaml",
            "team-a: {project_priority: [beta, alpha], work_days: [0, 1, 2, 3, 4, 5]}\n",
        ),
        ("ladders/demo-eng.yaml", &ladder),
        ("work/tasks.yaml", "tasks:\n- id: t001\n  status: open\n  title: alpha task\n- id: t002\n  status: open\n  title: beta fix\n"),
        ("work/feed/events.jsonl", &asks),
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
        if path == "/api/drill/voice" {
            let attempts = records(&home, "tutor/attempts.jsonl");
            assert_eq!(attempts.len(), 1);
            for row in [&attempts[0], &answer["row"]] {
                assert_eq!(row["item"], "arrays-two-pointers-1");
                assert_eq!(row["topic"], "data structures");
                assert_eq!(row["round"], "coding");
                assert_eq!(row["graded_by"], "voice-typed");
                assert_eq!(row["score"], 0.8);
                assert_eq!(row["rating"], "good");
                assert_eq!(
                    row["met"],
                    json!(["approach", "clarify", "complexity", "correct"])
                );
                assert_eq!(row["missed"], json!(["test"]));
                assert_eq!(row["seconds"], 90);
                assert_eq!(row["at"], "2026-11-20T10:00:00+00:00");
            }
            // One of three items in one of six staff topics.
            assert_eq!(
                records(&home, "tutor/readiness.jsonl"),
                [json!({
                    "at":"2026-11-20T10:00:00+00:00","readiness":0.045
                })]
            );
        }
    }
    let goals = careerbrew_setup::value::yaml_read(&home.read("goals.yaml")).unwrap();
    assert_eq!(goals["queue"].as_array().unwrap().len(), 1);
    assert_eq!(
        goals["queue"][0],
        json!({"kind":"promotion","id":"close-the-synthetic-gap","title":"Close the synthetic gap","date":"2027-02-01","minutes_per_day":30,"topics":[],"company":null,"set_at":"2026-11-20T10:00:00+00:00"})
    );
    let plan: Value = serde_json::from_str(&home.read("day/plan-2026-11-20.json")).unwrap();
    // The team leaves 90 minutes. The goal splits into two 15-minute
    // blocks with a five-minute break. Neither regular task fits.
    assert_eq!(
        plan,
        json!({
            "day":"2026-11-20","free_minutes":90,"focus_minutes":72,"calibration":1.0,
            "calendar_connected":false,"calendar_errors":[],"meetings":[],
            "unplaced":["t002","t001"],
            "schedule":[
                {"task":"goal:promotion","title":"Promotion: close one gap",
                 "start":"2026-11-20T10:00+00:00","end":"2026-11-20T10:15+00:00",
                 "carry_over":false,"goal":true,"reason":"your promotion case"},
                {"task":"goal:cards","title":"Flashcards: due reviews, then new cards",
                 "start":"2026-11-20T10:20+00:00","end":"2026-11-20T10:35+00:00",
                 "carry_over":false,"goal":true,"reason":"your promotion case"}
            ]
        })
    );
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
        .env(
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(&home.data),
        )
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

/// `run` gets the process number, the port and the token of one server.
fn with_server<T>(home: &Home, run: impl FnOnce(u32, u16, &str) -> T) -> T {
    let server = serve(home);
    run(server.0.id(), server.1, TOKEN)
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
    let mut mismatches = Vec::new();
    for (path, answer) in served(&home, &paths) {
        let status = answer
            .split(' ')
            .nth(1)
            .and_then(|code| code.parse::<u16>().ok());
        let expected = match path.as_ref() {
            "/api/reports/no-such-report" | "/api/library/no-such-page" => 404,
            _ => 200,
        };
        if status != Some(expected) {
            mismatches.push((path, status));
        }
    }
    assert!(mismatches.is_empty(), "{mismatches:?}");
}

fn ordered(mut raw: &str, keys: &[&str]) {
    for key in keys {
        raw = raw
            .split_once(&format!("\"{key}\":"))
            .unwrap_or_else(|| panic!("missing {key} in {raw}"))
            .1;
    }
}

fn view(home: &Home, path: &str) -> (String, Value) {
    let request = Request {
        method: "GET".into(),
        target: path.into(),
        headers: vec![
            ("Host".into(), "127.0.0.1:4173".into()),
            ("X-Careerbrew-Token".into(), "synthetic-token".into()),
        ],
        http09: false,
    };
    let Outcome::Answer(response) = home.front(NOW).handle(&request, b"") else {
        panic!("{path} forwarded")
    };
    assert_eq!(response.status, 200);
    let raw = String::from_utf8(response.body).unwrap();
    let body = serde_json::from_str(&raw).unwrap();
    (raw, body)
}

#[test]
fn local_drill_and_standup_keep_the_planted_words_in_their_fields() {
    let _held = env();
    let home = Home::new(&[("sensitive-terms.txt", "sorted\npointers\n")]);
    let (_, drill) = view(&home, "/api/drill");
    assert!(drill["item"]["prompt"].as_str().unwrap().contains("sorted"));
    let text = "I assume the array is sorted. Two pointers beat brute force.";
    let typed = json!({"item":"arrays-two-pointers-1","text":text});
    let (status, answer) = post(&home, "/api/drill/voice", &typed.to_string()).unwrap();
    assert_eq!(status, 200);
    assert_eq!(answer["transcript"], text);
    for id in ["standup-notes", "standup-proofs"] {
        let home = standup_case(id, &[("sensitive-terms.txt", "search\n")]);
        let (raw, body) = view(&home, "/api/standup");
        assert!(body["rows"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["title"] == "Faster search"));
        ordered(
            &raw,
            &[
                "window",
                "start",
                "end",
                "rows",
                "title",
                "status",
                "owner",
                "keys",
                "groups",
                "updated",
                "counts",
                "feed_health",
            ],
        );
    }
}

const DECK:&str="cards:\n- id: c1\n  question: Why add jitter?\n  answer: Spread out.\n  topic: systems\n  weight: 1.0e-05\n  scale: 1.0e+16\n  source: {title: Notes, at: today}\n";
const LEARNED: &str = r#"{"c1":{"card_id":1,"state":2,"step":null,"stability":12.0,"difficulty":5.0,"due":"2026-11-20T09:00:00+00:00","last_review":"2026-11-08T09:00:00+00:00"}}"#;
const APPROVAL: &str = r#"[{"id":"ap1","title":"Send the draft","detail":"","by":"agent","at":"2026-11-20T08:00:00+00:00","status":"pending","note":""}]"#;
const JOB: &str = r#"{"tiers":{"practice":[{"posting_id":"100","company":"Example Widgets","role":"Engineer","url":"https://jobs.example.com/100","fit":1e-05}]}}"#;

fn study_home(kind: &str) -> Home {
    let home = standup_case("teach-exercise", &[]);
    if kind != "exercise" {
        home.write("teach/state.json", "{}");
    }
    match kind {
        "card" | "validate" => {
            home.write("tutor/decks/mine.yaml", DECK);
            home.write("tutor/card-state.json", LEARNED);
        }
        "approve" => home.write("approvals.json", APPROVAL),
        "resume" => home.write("jobs/strategy.json", JOB),
        _ => {}
    }
    home
}

#[test]
fn teach_keeps_stored_records_and_step_key_order() {
    let _held = env();
    for kind in ["exercise", "approve", "card", "resume"] {
        let home = study_home(kind);
        if kind == "resume" {
            let empty = home.base.join("empty");
            std::fs::create_dir(&empty).unwrap();
            std::env::set_var("CAREERBREW_EXERCISES", &empty);
            std::env::set_var("CAREERBREW_PUBLIC_CARDS", &empty);
        }
        let (raw, body) = view(&home, "/api/teach");
        if kind == "resume" {
            std::env::remove_var("CAREERBREW_EXERCISES");
            std::env::remove_var("CAREERBREW_PUBLIC_CARDS");
        }
        let step = &body["step"];
        assert_eq!(step["kind"], kind, "{raw}");
        ordered(
            &raw,
            &[
                "step",
                "kind",
                "title",
                "why",
                "started",
                "summary",
                "steps",
                "minutes",
                "by_kind",
                "mistake_repeat_rate",
                "rules_version",
            ],
        );
        match kind {
            "exercise" => ordered(
                &raw,
                &[
                    "exercise",
                    "id",
                    "pattern",
                    "difficulty",
                    "title",
                    "statement",
                    "starter",
                    "hints",
                    "tests",
                ],
            ),
            "approve" => {
                assert_eq!(step["approval"]["id"], "ap1");
                ordered(
                    &raw,
                    &[
                        "approval", "id", "title", "detail", "by", "at", "status", "note",
                    ],
                );
            }
            "card" => {
                assert_eq!(step["card"]["weight"], 1e-5);
                ordered(
                    &raw,
                    &[
                        "card", "id", "question", "answer", "topic", "weight", "scale", "source",
                    ],
                );
                assert!(raw.contains("1e-05") && raw.contains("1e+16"));
            }
            _ => {
                assert_eq!(step["job"]["fit"], 1e-5);
                ordered(
                    &raw,
                    &["job", "posting_id", "company", "role", "url", "fit"],
                );
                assert!(raw.contains("1e-05"));
            }
        }
    }
}

#[test]
fn a_new_approval_or_repeat_does_not_discard_an_open_lesson() {
    let _held = env();
    for (kind, path, record) in [
        (
            "approve",
            "approvals.json",
            APPROVAL.replace("08:00:00", "09:55:00"),
        ),
        (
            "mistake",
            "tutor/mistakes.jsonl",
            json!({
                "at":"2026-11-20T09:55:00Z", "repeat":true, "kind":"concept",
                "pattern":"sets", "tip":"Check the empty list."
            })
            .to_string(),
        ),
    ] {
        for skip in [false, true] {
            let home = study_home("lesson");
            let (_, opened) = view(&home, "/api/teach");
            let mut step = opened["step"].clone();
            check_lesson(&step);
            // The timer uses wall time. The pinned clock says 10:00 at submission.
            step["started"] = json!((chrono::Utc::now() - chrono::Duration::minutes(10))
                .to_rfc3339_opts(chrono::SecondsFormat::Secs, false));
            home.write(path, &record);
            let interrupt = view(&home, "/api/teach").1["step"].clone();
            assert_eq!(interrupt["kind"], kind);
            if skip {
                let other = json!({"step": interrupt, "result":{"skip":true}}).to_string();
                let (status, saved) = post(&home, "/api/teach/complete", &other).unwrap();
                assert_eq!(status, 200, "{saved}");
            }
            let body = json!({"step":step, "result":{"confirmed":true,"explanation":"Use a set."}})
                .to_string();
            let submit = || post(&home, "/api/teach/complete", &body).expect("native");
            let (status, answer) = submit();
            assert_eq!(status, 200, "{kind}: {answer}");
            assert_eq!(answer["next"]["kind"], kind);
            assert_eq!(submit().0, 400);
            let explanations = records(&home, "teach/explanations.jsonl");
            assert_eq!(explanations.len(), 1);
            assert_eq!(explanations[0]["text"], "Use a set.");
            let rows = records(&home, "teach/steps.jsonl");
            assert_eq!(rows.len(), 1 + usize::from(skip));
            let lesson = rows.last().unwrap();
            assert_eq!(lesson["kind"], "lesson");
            if skip {
                // Both saves use the same pinned instant.
                assert_eq!(lesson["seconds"], 0);
            }
        }
    }
}

#[test]
fn web_exercise_skip_needs_no_python() {
    // #3381: change PATH only in this test's child process. The synthetic
    // checkout also keeps a developer's virtual environment out of the test.
    if std::env::var_os("CB_TEST_TEACH_SKIP").is_none() {
        let checkout = tempfile::tempdir().unwrap();
        let knowledge = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../knowledge");
        std::os::unix::fs::symlink(knowledge, checkout.path().join("knowledge")).unwrap();
        let child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "web_exercise_skip_needs_no_python"])
            .env_clear()
            .env("CB_TEST_TEACH_SKIP", "1")
            .env("CAREERBREW_NATIVE_REPO", checkout.path())
            .env("PATH", checkout.path())
            .output()
            .unwrap();
        assert!(
            child.status.success() && String::from_utf8_lossy(&child.stdout).contains("1 passed"),
            "{child:?}"
        );
        return;
    }
    let home = study_home("exercise");
    let step = view(&home, "/api/teach").1["step"].clone();
    assert_eq!(
        careerbrew_teacher::teacher::first_id(&step),
        "exercise:contains-duplicate"
    );
    let submit = |result: Value| {
        let body = json!({"step":step, "result":result}).to_string();
        post(&home, "/api/teach/complete", &body).expect("native completion")
    };
    let spec = careerbrew_setup::value::yaml_read(include_str!(
        "../../../knowledge/exercises/001-contains-duplicate.yaml"
    ))
    .unwrap();
    let (status, body) = submit(json!({"code":spec["solution"]}));
    assert_eq!(status, 400, "{body}");
    assert_eq!(
        body["error"],
        format!(
            "bad request: {}",
            careerbrew_exercises::runner::NO_PRACTICE_PYTHON
        )
    );
    // Intentional difference (#3381): reject mixed input instead of silently skipping.
    assert_eq!(submit(json!({"skip":true,"code":spec["solution"]})).0, 400);
    let (status, body) = submit(json!({"skip":true}));
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["message"], "Skipped for now.");
    let rows = records(&home, "teach/steps.jsonl");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["ref"], "contains-duplicate");
    assert_eq!(rows[0]["outcome"], "skipped");
    assert_eq!(rows[0]["seconds"], 0);
    assert!(!home.data.join("tutor/exercise-attempts.jsonl").exists());
    assert_eq!(submit(json!({"skip":true})).0, 400);
}

#[test]
fn an_open_exercise_survives_an_unrelated_skip_but_not_its_own() {
    let _held = env();
    let home = study_home("exercise");
    let skip = |step: &Value| {
        let body = json!({"step":step, "result":{"skip":true}}).to_string();
        post(&home, "/api/teach/complete", &body).unwrap()
    };
    let exercise = view(&home, "/api/teach").1["step"].clone();
    assert_eq!(exercise["kind"], "exercise");
    home.write("approvals.json", APPROVAL);
    assert_eq!(skip(&view(&home, "/api/teach").1["step"]).0, 200);
    assert_eq!(skip(&exercise).0, 200);
    assert_eq!(skip(&exercise).0, 400);
    let rows = records(&home, "teach/steps.jsonl");
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[1]["ref"], exercise["exercise"]["id"]);
    assert_eq!(rows[1]["seconds"], 0);
}

#[test]
fn a_view_cannot_pair_an_old_exercise_with_a_new_occurrence() {
    let _held = env();
    let home = study_home("exercise");
    let path = home.data.join(".teach-complete.lock");
    let _lock = careerbrew_vault::lock::acquire_exact(&path).unwrap();
    let first = view(&home, "/api/teach").1["step"].clone();
    assert_eq!(first["exercise"]["id"], "contains-duplicate");
    assert!(first.get("id").is_none());
    home.write("teach/steps.jsonl",
        "{\"kind\":\"exercise\",\"outcome\":\"fail\",\"ref\":\"contains-duplicate\",\"at\":\"2026-11-20T09:00:00Z\",\"seconds\":60}\n");
    home.write("tutor/exercise-attempts.jsonl",
        "{\"exercise\":\"contains-duplicate\",\"correct\":false,\"at\":\"2026-11-20T09:00:00Z\",\"score\":0.0,\"seconds\":60}\n");
    let retry = view(&home, "/api/teach").1["step"].clone();
    assert_eq!(retry["attempts"], 1);
    assert_eq!(retry["exercise"]["id"], first["exercise"]["id"]);
    assert_eq!(retry["id"], "exercise:contains-duplicate#1");

    let other = study_home("exercise");
    std::fs::create_dir(other.data.join(".teach-complete.lock")).unwrap();
    let offered = view(&other, "/api/teach").1["step"].clone();
    assert_eq!(offered["exercise"]["id"], first["exercise"]["id"]);
    assert!(offered.get("id").is_none());
}

#[test]
fn an_empty_exercise_override_declines_the_post_without_saving() {
    let _held = env();
    let home = study_home("lesson");
    let step = view(&home, "/api/teach").1["step"].clone();
    let body = json!({"step": step, "result":{"confirmed":true}}).to_string();
    std::env::set_var("CAREERBREW_EXERCISES", "");
    let response = post(&home, "/api/teach/complete", &body);
    std::env::remove_var("CAREERBREW_EXERCISES");
    assert!(response.is_none(), "{response:?}");
    assert!(!home.data.join("teach/steps.jsonl").exists());
}

#[test]
fn a_skipped_hour_uses_zero_growth_minutes() {
    let _held = env();
    let home = Home::new(&[
        ("settings.yaml", "timezone: UTC\n"),
        ("goals.yaml", "queue:\n- {id: g, kind: grow, title: Study, topics: [ai engineering], minutes_per_day: 90}\n"),
        ("teach/steps.jsonl", "{\"kind\":\"lesson\",\"outcome\":\"skipped\",\"at\":\"2026-11-20T09:00:00Z\",\"seconds\":3600}\n"),
    ]);
    let lane = view(&home, "/api/growth").1["lane"].clone();
    assert_eq!(lane["minutes"], 90, "{lane}");
    assert_eq!(lane["minutes_left"], 90, "{lane}");
    home.write("teach/steps.jsonl", "{\"kind\":\"lesson\",\"outcome\":\"confirmed\",\"at\":\"2026-11-20T09:00:00Z\",\"seconds\":3600}\n");
    assert_eq!(view(&home, "/api/growth").1["lane"]["minutes_left"], 30);
}

#[test]
fn done_can_be_submitted_after_the_budget_is_spent() {
    let _held = env();
    let home = study_home("done");
    home.write("teach/steps.jsonl", "{\"kind\":\"lesson\",\"outcome\":\"confirmed\",\"at\":\"2026-11-20T09:00:00Z\",\"seconds\":7200}\n");
    let step = view(&home, "/api/teach").1["step"].clone();
    assert_eq!(step["kind"], "done", "{step}");
    let body = json!({"step":step,"result":{}}).to_string();
    let (status, answer) = post(&home, "/api/teach/complete", &body).unwrap();
    assert_eq!(status, 200, "{answer}");
    assert_eq!(answer["next"]["kind"], "done");
    let rows = records(&home, "teach/steps.jsonl");
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[1]["kind"], "done");
}

#[test]
fn teach_completion_records_one_outcome_and_returns_the_next_step() {
    let _held = env();
    let validate = json!({"kind":"validate","card":{"id":"c1","mode":"new"}});
    let lesson = json!({"kind":"lesson","pattern":"arrays and hashing"});
    let resume = json!({"kind":"resume","tier":"practice","job":{"company":"Example Widgets","posting_id":"100"}});
    for (step, result, outcome) in [
        (json!({"kind":"goal"}), json!({}), "done"),
        (json!({"kind":"done"}), json!({}), "done"),
        (
            json!({"kind":"mistake","mistake":{"at":"2026-11-19T08:00:00+00:00","tip":"Check the empty list."}}),
            json!({}),
            "done",
        ),
        (
            json!({"kind":"card","card":{"id":"c1"}}),
            json!({"rating":"good"}),
            "good",
        ),
        (
            validate.clone(),
            json!({"decision":"fix","answer":"Spread the load."}),
            "fix",
        ),
        (validate.clone(), json!({"decision":"drop"}), "drop"),
        (validate, json!({"decision":"keep"}), "keep"),
        (
            lesson.clone(),
            json!({"confirmed":true,"explanation":"one\u{1c}two\u{1f} three"}),
            "confirmed",
        ),
        (
            lesson.clone(),
            json!({"confirmed":true,"explanation":"  one  two   three  "}),
            "confirmed",
        ),
        (lesson, json!({"confirmed":false}), "not-yet"),
        (
            json!({"kind":"approve","approval":{"id":"ap1"}}),
            json!({"decision":"approved","note":" Go. "}),
            "approved",
        ),
        (resume.clone(), json!({"sent":false}), "skipped"),
        (resume, json!({"sent":true}), "sent"),
    ] {
        let kind = step["kind"].as_str().unwrap();
        let home = study_home(kind);
        // #1454: make each posted item current. A due card would precede
        // validation, and a pending lesson would precede a job.
        match kind {
            "goal" => home.write("goals.yaml", "queue: []\n"),
            "mistake" => home.write("tutor/mistakes.jsonl",
                "{\"at\":\"2026-11-19T08:00:00+00:00\",\"repeat\":true,\"kind\":\"concept\",\"pattern\":\"sets\",\"tip\":\"Check the empty list.\"}\n"),
            "validate" | "resume" => {
                let empty = home.base.join("empty");
                std::fs::create_dir(&empty).unwrap();
                std::env::set_var("CAREERBREW_EXERCISES", &empty);
                std::env::set_var("CAREERBREW_PUBLIC_CARDS", &empty);
                if kind == "validate" {
                    home.write("tutor/card-state.json", "{}");
                    home.write("settings.yaml", "timezone: UTC\ncards_new_per_day: 0\n");
                }
            }
            _ => {}
        }
        if kind != "done" {
            let offered = view(&home, "/api/teach").1["step"].clone();
            assert_eq!(
                careerbrew_teacher::teacher::first_id(&offered),
                careerbrew_teacher::teacher::first_id(&step),
                "{offered}"
            );
        }
        let body = json!({"step":step,"result":result}).to_string();
        std::env::set_var("CAREERBREW_EVENTS", "on");
        let response = post(&home, "/api/teach/complete", &body);
        std::env::remove_var("CAREERBREW_EVENTS");
        let (status, answer) = response.expect("native");
        // Intentional difference (#1454). The learner still has time left.
        if kind == "done" {
            assert_eq!(status, 400, "{body}: {answer}");
            assert!(answer["error"].as_str().unwrap().contains("current step"));
            assert!(!home.data.join("teach/steps.jsonl").exists());
            continue;
        }
        assert_eq!(status, 200, "{body}: {answer}");
        assert!(answer["message"].is_string());
        let (_, current) = view(&home, "/api/teach");
        if matches!(kind, "resume" | "validate") {
            std::env::remove_var("CAREERBREW_EXERCISES");
            std::env::remove_var("CAREERBREW_PUBLIC_CARDS");
        }
        assert_eq!(answer["next"]["kind"], current["step"]["kind"]);
        for next in [&answer["next"], &current["step"]] {
            if outcome == "confirmed" {
                assert_eq!(next["kind"], "exercise", "{next}");
                assert_eq!(next["exercise"]["id"], "contains-duplicate");
            } else if kind == "goal" || matches!(kind, "resume" | "validate") {
                assert!(next["title"].is_string());
            } else {
                check_lesson(next);
            }
        }
        let steps = records(&home, "teach/steps.jsonl");
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0]["kind"], kind);
        assert_eq!(steps[0]["outcome"], outcome);
        let events = records(&home, "logs/events.jsonl");
        for (event, status) in [("teach.step", outcome), ("web.act", "ok")] {
            let statuses: Vec<_> = events
                .iter()
                .filter(|r| r["event"] == event)
                .map(|r| &r["status"])
                .collect();
            assert_eq!(statuses, [status], "{events:?}");
        }
        let state: Value = serde_json::from_str(&home.read("teach/state.json")).unwrap();
        match outcome {
            "confirmed" => assert_eq!(
                records(&home, "teach/explanations.jsonl")[0]["text"],
                "one two three"
            ),
            "not-yet" => assert_eq!(records(&home, "tutor/mistakes.jsonl")[0]["kind"], "concept"),
            "approved" => assert_eq!(
                serde_json::from_str::<Value>(&home.read("approvals.json")).unwrap()[0]["status"],
                "approved"
            ),
            "skipped" => assert_eq!(state["skipped_jobs"], json!(["100"])),
            "sent" => assert_eq!(
                records(&home, "jobs/applications.jsonl")[0]["tier"],
                "practice"
            ),
            "drop" => assert_eq!(state["dropped_cards"], json!(["c1"])),
            "fix" => assert_eq!(
                careerbrew_setup::value::yaml_read(&home.read("tutor/decks/mine.yaml")).unwrap()
                    ["cards"][0]["answer"],
                "Spread the load."
            ),
            "keep" => assert_eq!(state["validated_cards"], json!(["c1"])),
            "done" if kind == "mistake" => assert_eq!(state["last_alarm"], step["mistake"]["at"]),
            _ => {}
        }
    }
}

fn check_lesson(next: &Value) {
    assert_eq!(next["kind"], "lesson", "{next}");
    assert_eq!(next["pattern"], "arrays and hashing");
    assert_eq!(next["title"], "Lesson: arrays and hashing");
}

#[test]
fn exercise_completion_saves_the_grade_and_unlocks_the_solution_on_try_three() {
    let _held = env();
    let spec = careerbrew_setup::value::yaml_read(include_str!(
        "../../../knowledge/exercises/001-contains-duplicate.yaml"
    ))
    .unwrap();
    let solution = spec["solution"].as_str().unwrap();
    // Keep only the final return for a wrong answer. Rename the argument
    // in the signature to trigger an exception on every input.
    let wrong = format!(
        "{}\n{}\n",
        spec["signature"].as_str().unwrap(),
        solution.lines().last().unwrap()
    );
    let broken = solution.replacen("nums", "unused", 1);
    for (code, prior, problem, passed, score) in [
        (solution, 0, None, 5, 1.0),
        (&wrong, 0, Some("wrong-answer"), 3, 0.42),
        (&broken, 0, Some("exception"), 0, 0.0),
        (&wrong, 2, Some("wrong-answer"), 3, 0.42),
    ] {
        for confirmed in [false, true] {
            let home = study_home("exercise");
            if !confirmed {
                // The retired completion cases submitted directly, before a lesson.
                std::fs::remove_file(home.data.join("teach/state.json")).unwrap();
            }
            let id = "contains-duplicate";
            if prior == 2 {
                let failed: String = [7, 8]
                    .iter()
                    .map(|hour| {
                        let at = format!("2026-11-19T0{hour}:00:00+00:00");
                        let row =
                            json!({"exercise":id,"at":at,"correct":false,"score":0.0,"seconds":60});
                        row.to_string() + "\n"
                    })
                    .collect();
                home.write("tutor/exercise-attempts.jsonl", &failed);
            }
            if confirmed {
                assert_eq!(view(&home, "/api/teach").1["step"]["exercise"]["id"], id);
            }
            let body = json!({"step":{"kind":"exercise","exercise":{"id":id,"hints":[]}},"result":{"code":code}});
            std::env::set_var("CAREERBREW_EVENTS", "on");
            let response = post(&home, "/api/teach/complete", &body.to_string());
            std::env::remove_var("CAREERBREW_EVENTS");
            let (status, answer) = response.expect("native");
            // #1454: submitting before the lesson is no longer allowed.
            if !confirmed {
                assert_eq!(status, 400, "{answer}");
                assert!(answer["error"].as_str().unwrap().contains("current step"));
                assert!(!home.data.join("teach/steps.jsonl").exists());
                continue;
            }
            assert_eq!(status, 200, "{answer}");
            let attempts = records(&home, "tutor/exercise-attempts.jsonl");
            assert_eq!(attempts.len(), prior + 1);
            let row = &attempts[prior];
            assert_eq!(row["exercise"], id);
            assert_eq!(row["code"], code);
            assert_eq!(row["total"], 5);
            assert_eq!(row["first"], prior == 0);
            // Intentional difference (#1454). The current step supplies
            // the unlocked hints even if the form sends an empty list.
            assert_eq!(row["hints"], prior);
            for grade in [row, &answer["result"]["grade"]] {
                assert_eq!(grade["correct"], problem.is_none(), "{answer}");
                assert_eq!(grade["passed"], passed, "{answer}");
                assert_eq!(grade["score"], score, "{answer}");
            }
            let mistakes = records(&home, "tutor/mistakes.jsonl");
            assert_eq!(mistakes.len(), usize::from(problem.is_some()), "{answer}");
            if let Some(kind) = problem {
                assert_eq!(mistakes[0]["kind"], kind, "{answer}");
                assert_eq!(mistakes[0]["source"], id);
                assert_eq!(mistakes[0]["repeat"], false);
                assert_eq!(mistakes[0]["tip"], spec["pitfalls"][kind]);
                let deck =
                    careerbrew_setup::value::yaml_read(&home.read("tutor/decks/mistakes.yaml"))
                        .unwrap();
                assert_eq!(deck["cards"].as_array().unwrap().len(), 1);
                assert_eq!(deck["cards"][0]["answer"], spec["pitfalls"][kind]);
            }
            let steps = records(&home, "teach/steps.jsonl");
            assert_eq!(steps.len(), 1);
            assert_eq!(steps[0]["kind"], "exercise");
            let outcome = if problem.is_none() { "pass" } else { "fail" };
            assert_eq!(steps[0]["outcome"], outcome);
            let events = records(&home, "logs/events.jsonl");
            for (event, expected) in [
                ("exercise.submit", outcome),
                ("teach.step", outcome),
                ("web.act", "ok"),
            ] {
                let statuses: Vec<_> = events
                    .iter()
                    .filter(|row| row["event"] == event)
                    .map(|row| &row["status"])
                    .collect();
                assert_eq!(statuses, [expected]);
            }
            let state: Value = serde_json::from_str(&home.read("teach/state.json")).unwrap();
            assert_eq!(state["confirmed_patterns"], json!(["arrays and hashing"]));
            let retry = problem.is_some() && prior == 0;
            let (_, current) = view(&home, "/api/teach");
            for next in [&answer["next"], &current["step"]] {
                assert_eq!(next["kind"], "exercise", "{next}");
                assert_eq!(
                    next["exercise"]["id"],
                    if retry {
                        "contains-duplicate"
                    } else {
                        "valid-anagram"
                    }
                );
                assert_eq!(
                    next["title"],
                    if retry {
                        "Any value twice?"
                    } else {
                        "Same letters, new order"
                    }
                );
                assert_eq!(next["attempts"], usize::from(retry));
                assert_eq!(
                    next["exercise"]["hints"].as_array().unwrap().len(),
                    usize::from(retry)
                );
            }
            if prior == 2 {
                assert_eq!(state["retry_later"], json!([id]));
            } else {
                assert!(state["retry_later"].as_array().is_none_or(Vec::is_empty));
            }
            if retry {
                assert!(answer["result"]["solution"].is_null());
            } else {
                assert_eq!(answer["result"]["solution"], solution);
            }
        }
    }
}

#[test]
fn cached_views_still_check_auth_and_refresh_after_changes() {
    let _held = env();
    let home = Home::new(&[]);
    let front = home.front(NOW);
    let check = |target: &str, token: &str, body: &str, expected, cache: Option<&str>| {
        let method = if body.is_empty() { "GET" } else { "POST" };
        let request = Request {
            method: method.into(),
            target: target.into(),
            headers: vec![
                ("Host".into(), "127.0.0.1:4173".into()),
                ("X-Careerbrew-Token".into(), token.into()),
                ("Content-Length".into(), body.len().to_string()),
            ],
            http09: false,
        };
        let Outcome::Answer(answer) = front.handle(&request, body.as_bytes()) else {
            panic!("forwarded {target}")
        };
        assert_eq!(answer.status, expected, "{target}");
        assert_eq!(answer.header("X-Careerbrew-Cache"), cache, "{target}");
    };
    let token = "synthetic-token";
    let asks = "/api/feed/asks?limit=5";
    let projects = "/api/work/projects";
    let config = "/api/config";
    let bad = r#"{"key":"no_such_setting","value":"1"}"#;
    let get = |path: &str, cache: &str| check(path, token, "", 200, Some(cache));
    get("/api/feed/asks", "miss");
    get("/api/feed/asks", "hit");
    get(asks, "miss");
    check(asks, "wrong-token", "", 401, None);
    get(asks, "hit");
    get(projects, "miss");
    get(projects, "hit");
    check(config, "wrong-token", bad, 401, None);
    check(
        "/api/timing",
        token,
        r#"{"saves":"pm_update","step":"copy","seconds":2}"#,
        200,
        None,
    );
    get(asks, "hit");
    check(config, token, bad, 400, None);
    for path in [projects, asks] {
        get(path, "miss");
        get(path, "hit");
    }
    home.write("synthetic-cache-input.txt", "changed");
    get(asks, "miss");
    get(asks, "hit");
    check(
        config,
        token,
        r#"{"key":"web_cache_seconds","value":"0"}"#,
        200,
        None,
    );
    get(asks, "miss");
    get(asks, "miss");
}

#[test]
fn a_good_learned_review_saves_the_returned_whole_day_interval() {
    let _held = env();
    let home = study_home("card");
    let (status, answer) = post(&home, "/api/cards/c1/review", r#"{"rating":"good"}"#).unwrap();
    assert_eq!(status, 200);
    let due = answer["review"]["due"].as_str().unwrap();
    let state: Value = serde_json::from_str(&home.read("tutor/card-state.json")).unwrap();
    assert_eq!(state["c1"]["due"], due);
    // FSRS: stability 12, difficulty 5, 12 elapsed days. The new stability
    // rounds to 38 days. The 34..42 fuzz bounds permit 43 on rounding.
    let at = careerbrew_vault::clock::aware_at("2026-11-20T10:00:00+00:00").unwrap();
    assert!(
        (34..=43).any(|days| (at + chrono::Duration::days(days)).to_rfc3339() == due),
        "{due}"
    );
}

#[test]
fn prep_counts_and_ranked_draft_saves_are_native() {
    let _held = env();
    let home = standup_case("work-projects-prep", &[]);
    let (_, body) = view(&home, "/api/work/projects");
    assert_eq!(body["projects"][0]["prep"]["total"], 4);
    let cases: Value = serde_json::from_str(include_str!(
        "../../../tests/fixtures/web/rust25-cases.json"
    ))
    .unwrap();
    for (id, status) in [
        ("pm-draft-line-separator", 400),
        ("pm-draft-other-digits", 400),
        ("pm-draft-ranked", 200),
    ] {
        let home = Home::new(&[]);
        if status == 200 {
            home.write("settings.yaml", "project_priority: ['docs=*doc*']\n");
            home.write(
                "day/pm-shown-2026-11-20.json",
                r#"{"raw":"- shipped the synthetic doc","shown":"- shipped the synthetic doc"}"#,
            );
        }
        let case = cases["cases"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == id)
            .unwrap();
        let answer = post(&home, "/api/pm/draft", case["body"].as_str().unwrap()).expect("native");
        assert_eq!(answer.0, status, "{id}: {answer:?}");
        let saved = "day/pm-2026-11-20.md";
        if status == 200 {
            assert_eq!(home.read(saved), "- wrote the synthetic guide");
            let original = "- shipped the synthetic doc";
            let edited = "- wrote the synthetic guide";
            assert_eq!(
                records(&home, "day/pm-edits.jsonl"),
                [json!({
                    "day":"2026-11-20","draft":original,"shown":original,"body":edited,
                    "saved":"2026-11-20T10:00:00+00:00","from":"web",
                    "edit_rules":[{"day":"2026-11-20","change":"replace","before":original,
                        "after":edited,"rule":"keep the owner's replacement only when the same source facts recur"}]
                })]
            );
        } else {
            assert!(!home.data.join(saved).exists());
            assert!(!home.data.join("day/pm-edits.jsonl").exists());
        }
    }
}

#[test]
fn the_front_relays_invalid_goals_and_preserves_short_body_eof() {
    use std::net::TcpListener;
    use std::time::Duration;
    let _held = env();
    let home = Home::new(&[]);
    let state = home.front(NOW);
    for (method, declared, body, status) in [
        ("POST", 3, "[1]", 400),
        ("POST", 99, "[1]", 400),
        ("PUT", 0, "", 501),
    ] {
        let request = Request {
            method: method.into(),
            target: "/api/goals".into(),
            headers: vec![
                ("Host".into(), "127.0.0.1:4173".into()),
                ("X-Careerbrew-Token".into(), "synthetic-token".into()),
                ("Content-Length".into(), declared.to_string()),
            ],
            http09: false,
        };
        // The server answers these itself. The relay below stays for the rest.
        let Outcome::Answer(direct) = state.handle(&request, body.as_bytes()) else {
            panic!("{method} {declared} was handed over");
        };
        assert_eq!(direct.status, status, "{method} {declared}");
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let answer = format!("HTTP/1.0 {status} Error\r\nContent-Length: 0\r\n\r\n");
        std::thread::scope(|s| {
            let handler=s.spawn(||{
                let (mut stream,_)=listener.accept().unwrap();
                stream.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
                let expected=format!("{method} /api/goals HTTP/1.0\r\nX-Careerbrew-Token: synthetic-token\r\nContent-Length: {declared}\r\nHost: 127.0.0.1:{port}\r\n\r\n{body}");
                let mut received=vec![0;expected.len()];
                stream.read_exact(&mut received).unwrap();
                assert_eq!(received,expected.as_bytes());
                if declared>body.len(){assert_eq!(stream.read(&mut [0]).unwrap(),0);}
                stream.write_all(answer.as_bytes()).unwrap();
            });
            let reply = careerbrew_web::server::forward(port, &request, body.as_bytes()).unwrap();
            handler.join().unwrap();
            assert_eq!(reply, answer.as_bytes());
        });
        assert!(!home.data.join("goals.yaml").exists());
    }
}

#[test]
fn losing_the_answering_address_before_either_probe_spares_the_process() {
    use std::os::unix::fs::PermissionsExt;
    // Pass web_ready and the locked build check. Lose the address after
    // the trial or at either check in stop_answering.
    for present in [2, 3, 4] {
        let home = Home::new(&[]);
        with_server(&home, |pid, port, token| {
            home.write("settings.yaml", &format!("serve_port: {port}\n"));
            let state = json!({"kind":"native","pid":pid,"port":port,"build":"1-1"}).to_string();
            home.write("day/web.json", &state);
            home.write(
                "day/web-token.json",
                &json!({"token":token,"created":"2026-11-20T09:00:00+00:00"}).to_string(),
            );
            // A general listener still exists, but it no longer owns IPv4 loopback.
            let lsof = home.base.join("lsof");
            let script = format!(
                r#"#!/bin/sh
case "$*" in
  *-i4TCP@127.0.0.1:{port}*)
    echo probe >> "$HOME/probes"
    [ "$(wc -l < "$HOME/probes")" -le {present} ] || exit 1 ;;
esac
echo {pid}
"#
            );
            std::fs::write(&lsof, script).unwrap();
            std::fs::set_permissions(&lsof, std::fs::Permissions::from_mode(0o755)).unwrap();
            let path = format!("{}:/usr/bin:/bin:/usr/sbin", home.base.display());
            let (code, out, err) = home.run_with(
                NOW,
                &[("PATH", &path), ("BROWSER", "/usr/bin/true")],
                &["open"],
            );
            assert_ne!(code, 0, "{out} {err}");
            assert!(
                format!("{out}{err}")
                    .contains("cannot be proven yours and stopped, so it keeps running"),
                "{out} {err}"
            );
            assert_eq!(
                std::fs::read_to_string(home.base.join("probes"))
                    .unwrap()
                    .lines()
                    .count(),
                present + 1
            );
            assert_eq!(home.read("day/web.json"), state);
            assert!(std::net::TcpStream::connect(("127.0.0.1", port)).is_ok());
        });
    }
}

#[test]
fn web_cache_actions_save_numbers_and_remove_an_existing_override() {
    for (action, values, expected) in [
        (
            "set",
            json!({"key":"web_cache_seconds","value":"45"}),
            json!({"web_cache_seconds":45}),
        ),
        (
            "set",
            json!({"key":"web_cache_seconds","value":50}),
            json!({"web_cache_seconds":50}),
        ),
        ("unset", json!({"key":"web_cache_seconds"}), json!({})),
    ] {
        let initial = if action == "unset" {
            "web_cache_seconds: 30\n"
        } else {
            "{}\n"
        };
        let home = Home::new(&[("settings.yaml", initial)]);
        with_server(&home, |_, port, token| {
            let body = json!({"values":values}).to_string();
            let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
            write!(stream,"POST /api/actions/config.{action} HTTP/1.0\r\nHost: 127.0.0.1:{port}\r\nX-Careerbrew-Token: {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",body.len()).unwrap();
            let mut raw = String::new();
            stream.read_to_string(&mut raw).unwrap();
            let (headers, reply) = raw.split_once("\r\n\r\n").unwrap();
            assert_eq!(headers.split_whitespace().nth(1), Some("200"), "{raw}");
            let done: Value = serde_json::from_str(reply).unwrap();
            assert_eq!(done["exit"], 0, "{done}");
        });
        let saved = careerbrew_setup::value::yaml_read(&home.read("settings.yaml")).unwrap();
        assert_eq!(saved, expected, "{action}: {values}");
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
