//! `GET /api/jobs/search` on the native front (#1356): the body and the cache
//! header equal the recorded answers of the Python handler, and a home with a
//! part that is not ported forwards. Record again with
//! `uv run python tests/oracles/record_jobs_search.py`.

use careerbrew_vault::transfer::Context;
use careerbrew_web::http::Request;
use careerbrew_web::server::{Outcome, State};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

const TOKEN: &str = "synthetic-token";
const PORT: u16 = 4173;
const PATH: &str = "/api/jobs/search";

struct Home {
    dir: tempfile::TempDir,
    data: PathBuf,
}

fn home(recorded: &Value, files: &Value, sealed: bool) -> Home {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let mut files = files.as_object().unwrap().clone();
    if !sealed {
        files.insert(".plaintext".into(), json!(""));
    }
    for (name, text) in &files {
        write(&data, name, text.as_str().unwrap());
    }
    for (name, seconds) in recorded["mtimes"].as_object().unwrap() {
        let path = data.join(name);
        if path.exists() {
            let time = SystemTime::UNIX_EPOCH + Duration::from_secs(seconds.as_u64().unwrap());
            fs::File::open(path).unwrap().set_modified(time).unwrap();
        }
    }
    let key = dir.path().join("key");
    if sealed {
        let keys = |create| careerbrew_vault::synthetic::key_for_data(&data, &key, create);
        let store = careerbrew_vault::store::Store::new(&data, true, &keys);
        careerbrew_vault::bulk::encrypt_all(&store).unwrap();
    }
    Home { dir, data }
}

fn write(data: &Path, name: &str, text: &str) {
    let path = data.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// The variables are process-wide, so one test runs every case.
fn front(recorded: &Value, now: &str, home: &Home) -> State {
    let root = home.dir.path();
    for (name, value) in [
        ("HOME", root.join("home").into_os_string()),
        ("CAREERBREW_HOME", home.data.clone().into_os_string()),
        ("CAREERBREW_KEY_FILE", root.join("key").into_os_string()),
        ("CAREERBREW_NOW", now.into()),
        ("TZ", recorded["zone"].as_str().unwrap().into()),
        ("DO_NOT_TRACK", "1".into()),
    ] {
        std::env::set_var(name, value);
    }
    State::new(
        Context::from_env().unwrap(),
        PORT,
        Some(TOKEN.into()),
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/dist"),
    )
}

/// The status, body and cache header; None when the front forwards.
fn ask(state: &State) -> Option<(u16, String, String)> {
    let request = Request {
        method: "GET".into(),
        target: PATH.into(),
        headers: vec![
            ("Host".into(), format!("127.0.0.1:{PORT}")),
            ("X-Careerbrew-Token".into(), TOKEN.into()),
        ],
        http09: false,
    };
    match state.handle(&request, b"") {
        Outcome::Answer(response) => {
            let cache = response
                .headers
                .iter()
                .find(|(name, _)| name == "X-Careerbrew-Cache")
                .map(|(_, value)| value.clone())
                .unwrap_or_default();
            let body = String::from_utf8(response.body).unwrap();
            Some((response.status, body, cache))
        }
        Outcome::Forward(_) => None,
    }
}

/// The server logs each answered read; the view itself must log nothing.
fn only_read_rows(home: &Home, name: &str) {
    let log = fs::read_to_string(home.data.join("logs/events.jsonl")).unwrap_or_default();
    for line in log.lines() {
        let row: Value = serde_json::from_str(line).unwrap();
        let event = row["event"].as_str().unwrap();
        assert!(["web.api", "web.view"].contains(&event), "{name}: {event}");
    }
}

#[test]
fn the_command_center_answers_like_python_or_forwards() {
    let recorded: Value = serde_json::from_str(include_str!("fixtures/jobs_search.json")).unwrap();
    let cases = recorded["cases"].as_array().unwrap();
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let home = home(&recorded, &case["files"], case["sealed"] == true);
        let state = front(&recorded, case["now"].as_str().unwrap(), &home);
        if case["native"] == false {
            assert_eq!(ask(&state), None, "{name}");
            assert!(!home.data.join("logs/events.jsonl").exists(), "{name}");
            continue;
        }
        let want = case["want"].as_str().unwrap();
        for cache in ["miss", "hit"] {
            assert_eq!(
                ask(&state),
                Some((200, want.to_owned(), cache.to_owned())),
                "{name}"
            );
        }
        only_read_rows(&home, name);
        if case["files"]["jobs/strategy.json"].is_null() {
            assert!(!home.data.join("jobs/strategy.json").exists(), "{name}");
            assert!(!home.data.join("out/strategy.md").exists(), "{name}");
        }
    }

    let filled = &cases.iter().find(|case| case["name"] == "filled").unwrap()["files"];
    for (name, file, text) in [
        (
            "a switch file",
            "out/reports/job-switch-2026-11-01.json",
            "{}",
        ),
        (
            "a news script",
            "out/reports/job-trends-2026-11-01.html",
            "<script>raw text</script>",
        ),
        (
            "an unreadable tracker shape",
            "career-ops/data/applications.md",
            "\u{1c}",
        ),
        ("tutor clocks", "tutor/cards.json", "{}"),
        ("a teach log", "teach/steps.jsonl", ""),
        (
            "a date Python cannot compare",
            "goals.yaml",
            "queue: [{kind: job-search, date: 2027-01-01}]\n",
        ),
        (
            "a target in text",
            "jobs/target.yaml",
            "notice_weeks: '2'\n",
        ),
        (
            "a row with no company",
            "jobs/applications.jsonl",
            "{\"stage\": \"applied\"}\n",
        ),
        (
            "an old baseline funnel",
            "jobs/search.json",
            "{\"baseline_funnel\": {}}",
        ),
        (
            "pay in text",
            "jobs/preferences-2027.yaml",
            "current_pay_cad_year: '1'\ncurrent_hours_week: 40\n",
        ),
    ] {
        let home = home(&recorded, filled, false);
        write(&home.data, file, text);
        let now = cases[0]["now"].as_str().unwrap();
        assert_eq!(ask(&front(&recorded, now, &home)), None, "{name}");
        assert!(!home.data.join("logs/events.jsonl").exists(), "{name}");
    }
}
