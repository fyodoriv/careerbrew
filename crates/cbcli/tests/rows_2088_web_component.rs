//! Rows of `test_rust25_component.py` (#2088): goals, teach steps, watch
//! controls, the standup, review and team views and the start line of `serve`.
//! No Python runs.
//! Synthetic data only.
mod port_home;

use careerbrew_web::http::Request;
use careerbrew_web::server::Outcome;
use port_home::{Home, BIN};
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
        let done = || ["", "teach", "tutor", "jobs"].map(|folder| files_only(&home, folder));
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
        // A held watcher lock and no loop file: it runs, and gets no signal.
        let lock = running.then(|| {
            let file = std::fs::File::create(home.data.join("day/watch.lock")).unwrap();
            file.lock().unwrap();
            file
        });
        let answer = post(&home, &format!("/api/watch/{control}"), "{}").expect("native");
        drop(lock);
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
    let cases: Value = serde_json::from_str(include_str!(
        "../../../tests/fixtures/web/rust25-cases.json"
    ))
    .unwrap();
    let mut all = cases["cases"].as_array().unwrap().iter();
    let case = all.find(|case| case["id"] == "standup-rows").unwrap();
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
    let settings = "timezone: America/New_York\nstandup_days: [6]\n";
    let home = standup(&[
        ("settings.yaml", settings),
        ("work/evidence.jsonl", &actions),
    ]);
    let work = || files_only(&home, "work");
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

/// The status of each GET from one `serve` process: some views run the CLI
/// beside the server, which an in-process front does not have.
fn served(home: &Home, paths: &[&str]) -> Vec<(String, String)> {
    let token = "synthetic-served-token";
    let mut child = Command::new(BIN)
        .args(["serve", "--port", "0"])
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", &home.base)
        .env("TZ", "UTC")
        .env("CAREERBREW_HOME", &home.data)
        .env("CAREERBREW_KEY_FILE", home.base.join("backup.key"))
        .env("CAREERBREW_NOW", NOW)
        .env("CAREERBREW_SERVE_TOKEN", token)
        .env("CAREERBREW_MODEL_SERVERS", "")
        .env("CAREERBREW_NATIVE_PYTHON", "/nonexistent/python")
        .env("DO_NOT_TRACK", "1")
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut out = BufReader::new(child.stdout.take().unwrap());
    let mut line = String::new();
    out.read_line(&mut line).unwrap();
    let port = line.split_once("http://127.0.0.1:").and_then(|(_, rest)| {
        let port = rest.split('/').next()?;
        port.parse::<u16>().ok()
    });
    let answers = paths
        .iter()
        .map(|path| {
            let answer = port.and_then(|port| {
                let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).ok()?;
                let request = format!(
                    "GET {path} HTTP/1.0\r\nHost: 127.0.0.1:{port}\r\nX-Careerbrew-Token: {token}\r\n\r\n"
                );
                stream.write_all(request.as_bytes()).ok()?;
                let mut answer = Vec::new();
                stream.read_to_end(&mut answer).ok()?;
                Some(String::from_utf8_lossy(&answer).into_owned())
            });
            ((*path).to_owned(), answer.unwrap_or_default())
        })
        .collect();
    let _ = child.kill();
    let _ = child.wait();
    answers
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
        assert!(status.is_some_and(|code| code < 500), "{path}: {answer}");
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
