//! `GET /api/jobs/search` on the native front (#1356): the body and the cache
//! header equal the recorded answers of the Python handler, and a home with a
//! part that is not ported forwards. Record again with
//! `the hosted oracle-drivers recording`.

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

fn home(recorded: &Value, case: &Value) -> Home {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let sealed = case["sealed"] == true;
    let mut files = case["files"].as_object().unwrap().clone();
    if !sealed {
        files.insert(".plaintext".into(), json!(""));
    }
    for (name, text) in &files {
        write(&data, name, text.as_str().unwrap());
    }
    if sealed {
        let key = dir.path().join("key");
        let keys = |create| careerbrew_vault::synthetic::key_for_data(&data, &key, create);
        let store = careerbrew_vault::store::Store::new(&data, true, &keys);
        careerbrew_vault::bulk::encrypt_all(&store).unwrap();
    }
    // Sealing rewrites files. Apply fixture times to the final state.
    for (name, seconds) in recorded["mtimes"]
        .as_object()
        .unwrap()
        .iter()
        .chain(case["mtimes"].as_object().into_iter().flatten())
    {
        let path = data.join(name);
        if path.exists() {
            set_mtime(&path, seconds.as_u64().unwrap());
        }
    }
    Home { dir, data }
}

fn set_mtime(path: &Path, seconds: u64) {
    let time = SystemTime::UNIX_EPOCH + Duration::from_secs(seconds);
    fs::File::open(path).unwrap().set_modified(time).unwrap();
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
        (
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(home.data.clone().into_os_string()),
        ),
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
    ask_path(state, PATH)
}

fn ask_path(state: &State, path: &str) -> Option<(u16, String, String)> {
    let request = Request {
        method: "GET".into(),
        target: path.into(),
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

fn assert_miss_then_hit(state: &State, body: &Value, name: &str) {
    // Intentional difference #3343: Python emitted 0.0 even without a sample.
    let mut want = body.as_str().unwrap().to_owned();
    let page: Value = serde_json::from_str(&want).unwrap();
    for (stage, key) in [
        ("applied", "applied-to-screen"),
        ("screen", "screen-to-onsite"),
        ("onsite", "onsite-to-offer"),
    ] {
        if page["pipeline"]["funnel"][stage] == 0 {
            want = want.replace(&format!("\"{key}\": 0.0"), &format!("\"{key}\": null"));
        }
    }
    // Intentional difference #3398: only one follow-up fits after prep and
    // the pivot warning. Replace just that action in the recorded bytes.
    let old = match page["next"][2]["id"].as_str() {
        Some("follow-up-acme widgets") => {
            r#"{"id": "follow-up-acme widgets", "do": "Follow up with Acme Widgets", "why": "applied with no change for 19 days", "command": "careerbrew jobs log 'Acme Widgets' target <stage>", "link": null}"#
        }
        Some("follow-up-quibblefrost inc.") => {
            r#"{"id": "follow-up-quibblefrost inc.", "do": "Follow up with Quibblefrost Inc.", "why": "applied with no change for 9 days", "command": "careerbrew ops mode followup", "link": null}"#
        }
        _ => "",
    };
    if !old.is_empty() {
        assert!(page["pipeline"]["live"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| {
                row["company"] == "O'Quib Labs"
                    && row["quiet_days"] == 31
                    && row["follow_up"] == true
            }));
        assert_eq!(want.matches(old).count(), 1);
        let longest = r#"{"id": "follow-up-o'quib labs", "do": "Follow up with O'Quib Labs", "why": "applied with no change for 31 days", "command": "careerbrew jobs log \"O'Quib Labs\" practice <stage>", "link": null}"#;
        want = want.replacen(old, longest, 1);
    }
    for cache in ["miss", "hit"] {
        assert_eq!(
            ask(state),
            Some((200, want.to_owned(), cache.to_owned())),
            "{name}: {cache}"
        );
    }
}

/// Python's recorded answer with the native resource and shortlist dates.
fn switch_answer(name: &str, recorded: &Value) -> Value {
    let link = r#""link": "https://example.com/book""#;
    let text = recorded.as_str().unwrap();
    assert!(text.contains(&format!("{link}}}")));
    let mut answer = text.replace(
        &format!("{link}}}"),
        &format!(r#"{link}, "checked": null}}"#),
    );
    // Intentional difference (#3346): on Nov 20 the companies are from
    // Nov 17. The Nov 19 file supplies only the plan and stays the repair target.
    if name == "borrow a shortlist" {
        let old = r#""switch": {"date": "2026-11-19", "days_old": 1,"#;
        assert!(answer.contains(old));
        answer = answer.replacen(old, r#""switch": {"date": "2026-11-17", "days_old": 3,"#, 1);
    }
    answer.into()
}

/// Intentional difference (#3273): when no job-switch file is read, the plan
/// part of the page names the reason too. Python named it in one part only.
fn with_plan_reason(recorded: &Value) -> Value {
    let mut text = recorded.as_str().unwrap().to_owned();
    let day = "the date in its name is not a real day, so it is not read";
    for reason in [
        "the file is not a version 1 job-switch object".to_owned(),
        format!("job-switch-2026-11-31.json: {day}"),
    ] {
        text = text.replace(
            &format!("\"problems\": [\"{reason}\"], \"plan_problems\": []"),
            &format!("\"problems\": [\"{reason}\"], \"plan_problems\": [\"{reason}\"]"),
        );
    }
    text.into()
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
        let home = home(&recorded, case);
        let strategy = home.data.join("jobs/strategy.json");
        let saved = fs::read(&strategy).ok();
        let state = front(&recorded, case["now"].as_str().unwrap(), &home);
        if case["native"] == false {
            // Python reads any depth; the native page names the file.
            let (status, body, _) = ask(&state).expect(name);
            assert_eq!(status, 200, "{name}");
            for said in [
                "\"file\": \"out/reports/job-switch-2026-11-10.json\"",
                "the file is not read: remove nesting deeper than 100 levels",
            ] {
                assert!(body.contains(said), "{name}: {body}");
            }
            only_read_rows(&home, name);
            continue;
        }
        assert_miss_then_hit(&state, &with_plan_reason(&case["want"]), name);
        if let Some(change) = case["change"].as_object() {
            let path = change["path"].as_str().unwrap();
            write(&home.data, path, change["text"].as_str().unwrap());
            set_mtime(&home.data.join(path), change["mtime"].as_u64().unwrap());
            assert_ne!(case["want"], change["want"], "{name}");
            assert_miss_then_hit(&state, &with_plan_reason(&change["want"]), name);
        }
        only_read_rows(&home, name);
        assert_eq!(fs::read(strategy).ok(), saved, "{name}");
        assert!(!home.data.join("out/strategy.md").exists(), "{name}");
    }

    let switch: Value = serde_json::from_str(include_str!("fixtures/jobs_switch.json")).unwrap();
    let plans = switch["cases"].as_array().unwrap();
    assert_eq!(plans.len(), 2);
    for case in plans {
        let name = case["name"].as_str().unwrap();
        let home = home(&switch, case);
        let state = front(&switch, case["now"].as_str().unwrap(), &home);
        assert_miss_then_hit(&state, &switch_answer(name, &case["want"]), name);
        only_read_rows(&home, name);
        for (path, before) in case["files"].as_object().unwrap() {
            assert_eq!(
                fs::read_to_string(home.data.join(path)).unwrap(),
                before.as_str().unwrap(),
                "{name}: {path}"
            );
        }
    }

    let filled = cases.iter().find(|case| case["name"] == "filled").unwrap();
    for (name, file, text) in [
        (
            "an unreadable tracker shape",
            "career-ops/data/applications.md",
            "\u{1c}",
        ),
        (
            "a row with no company",
            "jobs/applications.jsonl",
            "{\"stage\": \"applied\"}\n",
        ),
    ] {
        let home = home(&recorded, filled);
        write(&home.data, file, text);
        let now = cases[0]["now"].as_str().unwrap();
        assert_eq!(ask(&front(&recorded, now, &home)), None, "{name}");
        assert!(!home.data.join("logs/events.jsonl").exists(), "{name}");
    }
    a_date_without_quotes_is_that_date(&recorded, filled);
    practice_time_counts(&recorded, filled);
    // Pay saved as text counts, as Python reads it: 96000 / (40 x 48).
    let worded = home(&recorded, filled);
    write(
        &worded.data,
        "jobs/preferences-2027.yaml",
        "current_pay_cad_year: '96000'\ncurrent_hours_week: 40\n",
    );
    let now = cases[0]["now"].as_str().unwrap();
    let (status, body, _) = ask(&front(&recorded, now, &worded)).expect("pay in text is native");
    assert_eq!(status, 200);
    let want = "\"income_per_hour\": {\"value\": 50.0, \"why\": null}";
    assert!(body.contains(want), "{body}");
    switch_files_that_python_refuses(&recorded);
    // A saved funnel that is not four counts is dropped, as if the key were
    // absent; the CLI suite compares that with a live Python.
    let answers: Vec<String> = ["{\"baseline_funnel\": {}}", "{}"]
        .iter()
        .map(|text| {
            let home = home(&recorded, filled);
            write(&home.data, "jobs/search.json", text);
            let now = cases[0]["now"].as_str().unwrap();
            ask(&front(&recorded, now, &home))
                .expect("an old funnel is native")
                .1
        })
        .collect();
    assert_eq!(answers[0], answers[1]);
    let case = cases
        .iter()
        .find(|case| case["name"] == "career-ops refreshes a stale strategy")
        .unwrap();
    let home = home(&recorded, case);
    let state = front(&recorded, case["now"].as_str().unwrap(), &home);
    let path = home.data.join("jobs/strategy.json");
    let saved = fs::read(&path).unwrap();
    let saved_strategy: Value =
        serde_json::from_str(case["files"]["jobs/strategy.json"].as_str().unwrap()).unwrap();
    let (status, answer, _) = ask_path(&state, "/api/jobs").expect("new reports stay native");
    assert_eq!(status, 200);
    let answer: Value = serde_json::from_str(&answer).unwrap();
    assert_ne!(answer["strategy"], saved_strategy);
    assert!(answer["strategy"]["suggested"].is_object());
    assert_eq!(fs::read(path).unwrap(), saved);
}

/// A job-switch file that Python fails on forwards; bytes that are not UTF-8
/// read as the broken file that Python reports. Runs inside the one test,
/// because the front reads process-wide variables.
fn switch_files_that_python_refuses(recorded: &Value) {
    use std::os::unix::fs::PermissionsExt;
    let cases = recorded["cases"].as_array().unwrap();
    let case = |name: &str| cases.iter().find(|case| case["name"] == name).unwrap();
    let broken = case("switch broken JSON");
    let now = broken["now"].as_str().unwrap();
    let newest = "out/reports/job-switch-2026-11-10.json";

    let bytes = home(recorded, broken);
    fs::write(bytes.data.join(newest), b"\xff{").unwrap();
    assert_miss_then_hit(
        &front(recorded, now, &bytes),
        &with_plan_reason(&broken["want"]),
        "not UTF-8",
    );

    let borrowed = "switch borrows past a broken file";
    for (name, case, path) in [
        (
            "a locked newest file",
            case("switch with good files"),
            newest,
        ),
        (
            "a locked older file",
            case(borrowed),
            "out/reports/job-switch-2026-11-03.json",
        ),
    ] {
        let home = home(recorded, case);
        let path = home.data.join(path);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
        assert_eq!(ask(&front(recorded, now, &home)), None, "{name}");
        assert!(!home.data.join("logs/events.jsonl").exists(), "{name}");
    }

    let folder = home(recorded, case("switch with good files"));
    fs::remove_file(folder.data.join(newest)).unwrap();
    fs::create_dir(folder.data.join(newest)).unwrap();
    assert_eq!(ask(&front(recorded, now, &folder)), None, "a folder");

    // A second byte-order mark is named on the page; the reader drops only one.
    let says_mark = |home: &Home, file: &str, label: &str| {
        let (status, body, _) = ask(&front(recorded, now, home)).expect(label);
        assert_eq!(status, 200, "{label}");
        let mut line =
            format!("{file} holds a second byte-order mark, so it is not read: delete the mark");
        if file == "jobs/preferences-2027.yaml" {
            line = format!("income-per-hour: {line} (careerbrew data edit {file})");
        }
        // The quotes make this the whole line.
        assert!(body.contains(&format!("\"{line}\"")), "{label}: {body}");
    };
    let marked = home(recorded, case("target text weeks after a byte-order mark"));
    let target = marked.data.join("jobs/target.yaml");
    let text = fs::read_to_string(&target).unwrap();
    fs::write(&target, format!("\u{feff}{text}")).unwrap();
    says_mark(&marked, "jobs/target.yaml", "two marks");

    // A mark at the start of a later line, or before one setting.
    for file in [
        "jobs/target.yaml",
        "goals.yaml",
        "jobs/preferences-2027.yaml",
    ] {
        let case = case("target text weeks after a byte-order mark");
        for (name, text) in [
            ("a later line", "a: 1\n\u{feff}b: 2\n"),
            ("two marks", "\u{feff}\u{feff}a: 1\nb: 2\n"),
        ] {
            let home = home(recorded, case);
            let path = home.data.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, text).unwrap();
            says_mark(&home, file, &format!("{file}: {name}"));
        }
    }

    let sealed = home(recorded, case("switch encrypted"));
    fs::write(sealed.data.join(newest), b"CBV1\ndamaged").unwrap();
    assert_eq!(
        ask(&front(recorded, now, &sealed)),
        None,
        "a damaged sealed file"
    );
}

/// A person writes a goal date without quotes, and YAML reads it as a date.
/// The page then equals the page of the same date in quotes.
fn a_date_without_quotes_is_that_date(recorded: &Value, filled: &Value) {
    let now = recorded["cases"][0]["now"].as_str().unwrap();
    let page = |date: &str| {
        let home = home(recorded, filled);
        let goals = format!("queue: [{{kind: job-search, date: {date}}}]\n");
        write(&home.data, "goals.yaml", &goals);
        let answer = ask(&front(recorded, now, &home)).expect(date);
        only_read_rows(&home, date);
        let saved = fs::read_to_string(home.data.join("goals.yaml")).unwrap();
        assert_eq!(saved, goals, "{date}");
        answer
    };
    let (status, body, cache) = page("2027-01-01");
    assert_eq!((status, cache.as_str()), (200, "miss"), "{body}");
    let said: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(said["target"]["start"], "2027-01-01", "{body}");
    assert_eq!(said["target"]["weeks_left"], 6.0, "{body}");
    assert_eq!((status, body, cache), page("'2027-01-01'"));
}

/// Timed practice counts toward the week's search hours, and an empty deck
/// folder stays native.
fn practice_time_counts(recorded: &Value, filled: &Value) {
    let now = filled["now"].as_str().unwrap();
    let week = |rows: &str| {
        let home = home(recorded, filled);
        fs::create_dir_all(home.data.join("tutor/decks")).unwrap();
        write(&home.data, "teach/steps.jsonl", rows);
        let (status, body, _) = ask(&front(recorded, now, &home)).expect("practice is native");
        assert_eq!(status, 200);
        let body: Value = serde_json::from_str(&body).unwrap();
        body["hours"]["week"].as_f64().unwrap()
    };
    let lesson = json!({"kind": "lesson", "at": now, "seconds": 7200});
    assert_eq!(week(&format!("{lesson}\n")), week("") + 2.0);
}
