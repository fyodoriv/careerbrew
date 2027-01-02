//! When the web front answers from memory and when it rebuilds (#117). One test:
//! it sets process variables. Synthetic data only.

use careerbrew_vault::transfer::Context;
use careerbrew_web::http::Request;
use careerbrew_web::server::{Outcome, State};
use std::fs;
use std::path::Path;
use std::time::Duration;

fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// The status, the cache header and the body of one request.
fn ask(state: &State, method: &str, target: &str) -> (u16, Option<String>, String) {
    ask_with_watch(state, method, target, false)
}

fn ask_with_watch(
    state: &State,
    method: &str,
    target: &str,
    watch: bool,
) -> (u16, Option<String>, String) {
    let mut request = Request {
        method: method.into(),
        target: target.into(),
        headers: vec![
            ("Host".into(), "127.0.0.1:8765".into()),
            ("X-Careerbrew-Token".into(), "synthetic".into()),
        ],
        http09: false,
    };
    if watch {
        request
            .headers
            .push(("X-Careerbrew-Watcher".into(), "1".into()));
    }
    let Outcome::Answer(answer) = state.handle(&request, b"") else {
        panic!("{method} {target} was forwarded");
    };
    let cache = answer.header("X-Careerbrew-Cache").map(str::to_owned);
    let body = String::from_utf8(answer.body).unwrap();
    (answer.status, cache, body)
}

#[test]
fn a_view_is_reused_until_one_of_its_inputs_changes() {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let repo = manifest.parent().unwrap().parent().unwrap();
    let top = tempfile::tempdir().unwrap();
    let data = top.path().join("data");
    copy(&manifest.join("tests/week_view/home"), &data);
    let home = top.path().join("home");
    fs::create_dir_all(&home).unwrap();
    fs::copy(
        manifest.join("tests/week_view/cal.ics"),
        home.join("cal.ics"),
    )
    .unwrap();
    for (key, value) in [
        ("HOME", home.clone()),
        (
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(data.clone()),
        ),
        ("CAREERBREW_KEY_FILE", top.path().join("absent")),
        ("CAREERBREW_HTTP_FIXTURES", data.join("http")),
        ("CAREERBREW_NOW", "2026-11-20T09:20".into()),
        ("CAREERBREW_EVENTS", "on".into()),
        ("TZ", "UTC".into()),
        ("DO_NOT_TRACK", "1".into()),
    ] {
        std::env::set_var(key, value);
    }
    let settings = fs::read_to_string(data.join("settings.yaml")).unwrap();
    let set = |line: &str| {
        fs::write(data.join("settings.yaml"), format!("{settings}{line}\n")).unwrap();
    };
    let dist = repo.join("web/dist");
    let ctx = Context::from_env().unwrap();
    let state = State::new(ctx, 8765, Some("synthetic".into()), dist);
    let get = |target: &str| ask(&state, "GET", target);
    let cache = |target: &str| {
        let (status, cache, body) = get(target);
        assert_eq!(status, 200, "{target}: {body}");
        cache.unwrap_or_else(|| panic!("{target} has no cache header"))
    };
    let at = |now: &str| std::env::set_var("CAREERBREW_NOW", now);

    // Each query is its own entry.
    for target in ["/api/week?days=3", "/api/week?days=5"] {
        assert_eq!(cache(target), "miss", "{target}");
        assert_eq!(cache(target), "hit", "{target}");
    }
    // Views that count minutes key on the minute, the others on the day.
    assert_eq!(cache("/api/feed/asks"), "miss");
    assert_eq!(cache("/api/feed/asks"), "hit");
    cache("/api/work/projects");
    let planned = ["/api/week", "/api/focus/tomorrow"];
    for target in planned {
        cache(target);
        assert_eq!(cache(target), "hit", "{target}");
    }
    at("2026-11-20T09:21");
    assert_eq!(cache("/api/feed/asks"), "miss");
    for target in planned {
        assert_eq!(cache(target), "miss", "{target}: a new minute");
    }
    assert_eq!(cache("/api/work/projects"), "hit");
    at("2026-11-21T09:21");
    assert_eq!(cache("/api/work/projects"), "miss");

    // A POST clears the cache, a refused one too.
    assert_eq!(cache("/api/feed/asks"), "miss");
    assert_eq!(cache("/api/feed/asks"), "hit");
    ask(&state, "POST", "/api/actions/no.such.action");
    assert_eq!(cache("/api/feed/asks"), "miss");

    // Settings and data files are inputs.
    set("feed_ask_overdue_hours: 24");
    let (_, header, body) = get("/api/feed/asks");
    assert_eq!(header.as_deref(), Some("miss"));
    assert!(body.contains("\"overdue_hours\": 24"), "{body}");
    assert_eq!(cache("/api/feed/asks"), "hit");
    fs::write(data.join("work/synthetic-note.txt"), "new").unwrap();
    assert_eq!(cache("/api/feed/asks"), "miss");

    // The setting bounds the age of an entry, or turns the cache off.
    set("web_cache_seconds: 0");
    assert_eq!(cache("/api/feed/asks"), "miss");
    assert_eq!(cache("/api/feed/asks"), "miss");
    set("web_cache_seconds: 1");
    assert_eq!(cache("/api/feed/asks"), "miss");
    std::thread::sleep(Duration::from_millis(1100));
    assert_eq!(cache("/api/feed/asks"), "miss");
    set("web_cache_seconds: soon");
    assert_eq!(cache("/api/feed/asks"), "miss");
    assert_eq!(cache("/api/feed/asks"), "hit");

    // Reading a view writes nothing that the change poll would see.
    let version = || get("/api/changes").2;
    set("web_cache_seconds: 0");
    let views = [
        "/api/today",
        "/api/week?days=3",
        "/api/focus",
        "/api/work",
        "/api/work/projects",
        "/api/feed/asks",
    ];
    views.iter().for_each(|view| assert_eq!(get(view).0, 200));
    let before = version();
    views.iter().for_each(|view| assert_eq!(get(view).0, 200));
    assert_eq!(version(), before);

    // Errors and uncached views say nothing about a cache.
    let (status, header, _) = get("/api/daylog/not-a-date");
    assert_eq!((status, header), (400, None));
    assert_eq!(get("/api/overview").1, None);
    assert_eq!(get("/api/changes").1, None);

    // US-30: a watcher failure changes one bit, never the view version or the draft.
    let watch = data.join("day/watch.json");
    let original = version();
    let poll = || {
        // Legacy callers compare the entire answer, even on idle cycles.
        assert_eq!(version(), original);
        let body = ask_with_watch(&state, "GET", "/api/changes", true).2;
        let mut answer: serde_json::Value = serde_json::from_str(&body).unwrap();
        let flag = answer
            .as_object_mut()
            .unwrap()
            .remove("watch_reload_failed")
            .unwrap();
        assert_eq!(
            answer,
            serde_json::from_str::<serde_json::Value>(&original).unwrap()
        );
        flag
    };
    fs::write(&watch, r#"{"state":"on","reloads":1}"#).unwrap();
    assert_eq!(poll(), false);
    fs::write(&watch, r#"{"reload_error":"synthetic private reason"}"#).unwrap();
    assert_eq!(poll(), true);
    assert_eq!(poll(), true);
    let unknown = serde_json::Value::Null;
    for state in [
        "{",
        "[]",
        r#"{"version":"bad"}"#,
        r#"{"reload_error":[]}"#,
        r#"{"state":"paused","reloads":[],"reload_error":null}"#,
        r#"{"reloads":-1}"#,
        r#"{"pid":"unknown"}"#,
        r#"{"state":"broken"}"#,
        r#"{"last_cycle":[]}"#,
        r#"{"last_cycle":{"at":"bad"}}"#,
        r#"{"last_cycle":{"cpu_ms":[]}}"#,
    ] {
        fs::write(&watch, state).unwrap();
        assert_eq!(poll(), unknown, "{state}");
    }
    for state in [
        r#"{"reload_error":null}"#,
        r#"{"reloads":2}"#,
        r#"{"state":"paused","version":1}"#,
        r#"{"state":"off","pid":null,"last_cycle":null}"#,
    ] {
        fs::write(&watch, state).unwrap();
        assert_eq!(poll(), false, "{state}");
    }
    fs::remove_file(watch).unwrap();
    assert_eq!(poll(), unknown);

    // The events name the route and the cache use.
    let log = fs::read_to_string(data.join("logs/events.jsonl")).unwrap();
    let asks: Vec<bool> = log
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
        .filter(|row| row["event"] == "web.api" && row["route"] == "feed.asks")
        .map(|row| row["cached"].as_bool().unwrap())
        .take(2)
        .collect();
    assert_eq!(asks, [false, true]);

    // An empty feed lock is no view input; one with content is.
    let files =
        || careerbrew_web::version::files_version(&data, careerbrew_web::version::CHANGE_DIRS);
    fs::create_dir_all(data.join("work/feed")).unwrap();
    let before = files();
    fs::write(data.join("work/feed/.lock"), "").unwrap();
    assert_eq!(files(), before);
    fs::write(data.join("work/feed/.lock"), "synthetic content").unwrap();
    assert_ne!(files(), before);

    // A role change closes the job views at once, a cached one too.
    set("web_cache_seconds: 300");
    cache("/api/jobs/search");
    assert_eq!(cache("/api/jobs/search"), "hit");
    changed_interviews(&state, &data);
    fs::write(data.join("machine.yaml"), "role: corporate\n").unwrap();
    for target in [
        "/api/jobs/search",
        "/api/indie",
        "/api/interviews?changed=1",
    ] {
        let (status, _, body) = get(target);
        assert_eq!(status, 403, "{target}: {body}");
    }
}

// The reminder returns current links without caching the catalog or the prep history.
fn changed_interviews(state: &State, data: &Path) {
    let path = "/api/interviews?changed=1";
    let read = || ask(state, "GET", path);
    let names = || {
        let (status, cache, body) = read();
        assert_eq!(status, 200, "{body}");
        assert_eq!(cache, None);
        serde_json::from_str::<serde_json::Value>(&body).unwrap()
    };
    let marks = data.join("prep/stale.json");
    let none = serde_json::json!({"changed": []});
    assert_eq!(names(), none);
    assert!(!marks.exists());
    fs::create_dir_all(data.join("prep")).unwrap();
    fs::write(&marks, r#"{"summit":{"company":"Summit","reason":"private"},"meadow labs":{"company":"Meadow Labs","at":"2026-11-01"}}"#).unwrap();
    assert_eq!(
        names(),
        serde_json::json!({"changed": [{"name":"Meadow Labs","target":"Meadow Labs"}, {"name":"Summit","target":"Summit"}]})
    );
    let (status, _, catalog) = ask(state, "GET", "/api/interviews");
    assert_eq!(status, 200);
    let catalog: serde_json::Value = serde_json::from_str(&catalog).unwrap();
    assert!(catalog.get("changed").is_none());
    fs::write(&marks, r#"{"old name":{"reason":"changed"}}"#).unwrap();
    assert_eq!(
        names(),
        serde_json::json!({"changed": [{"name":"old name","target":"old name"}]})
    );
    for damaged in [
        "{",
        r#"{"meadow":{"reason":{}}}"#,
        r#"{"meadow":{"at":123}}"#,
        "[]",
        r#"{"meadow":{"company":"Elsewhere"}}"#,
        r#"{"meadow":false}"#,
    ] {
        fs::write(&marks, damaged).unwrap();
        assert_eq!(read().0, 500);
    }
    fs::write(&marks, "{}").unwrap();
    assert_eq!(names(), none);
    fs::remove_file(&marks).unwrap();
    std::os::unix::fs::symlink(data.join("outside.json"), &marks).unwrap();
    assert_eq!(read().0, 500);
    fs::remove_file(marks).unwrap();
    let prep = data.join("prep");
    fs::rename(&prep, data.join("linked-prep")).unwrap();
    std::os::unix::fs::symlink("linked-prep", &prep).unwrap();
    fs::remove_file(data.join(".plaintext")).unwrap();
    std::env::set_var("CAREERBREW_ENCRYPT", "on");
    let file = prep.join("stale.json");
    Context::from_env()
        .unwrap()
        .store()
        .write_text(&file, r#"{"meadow labs":{"company":"Meadow Labs"}}"#)
        .unwrap();
    assert!(fs::read(&file)
        .unwrap()
        .starts_with(careerbrew_vault::MAGIC));
    assert_eq!(names()["changed"].as_array().unwrap().len(), 1);
    fs::remove_file(&prep).unwrap();
    std::os::unix::fs::symlink(data.parent().unwrap(), &prep).unwrap();
    assert_eq!(read().0, 500);
    fs::remove_file(&prep).unwrap();
    fs::rename(data.join("linked-prep"), &prep).unwrap();
    fs::write(data.join(".plaintext"), "").unwrap();
    let log = fs::read_to_string(data.join("logs/events.jsonl")).unwrap();
    assert!(log.lines().any(|line| {
        let row: serde_json::Value = serde_json::from_str(line).unwrap();
        row["event"] == "web.api"
            && row["route"] == "interviews"
            && row["status"] == "error"
            && row["error"] == "valueerror"
    }));
    assert!(!log.contains("Meadow Labs"));

    let request = Request {
        method: "GET".into(),
        target: path.into(),
        headers: vec![("Host".into(), "127.0.0.1:8765".into())],
        http09: false,
    };
    let Outcome::Answer(answer) = state.handle(&request, b"") else {
        panic!("forwarded a guarded request");
    };
    assert_eq!(answer.status, 401);
    fs::write(data.join("machine.yaml"), "role: unknown").unwrap();
    assert_eq!(read().0, 403);
    fs::write(data.join("machine.yaml"), "role: [").unwrap();
    assert_eq!(read().0, 500);
}
