//! Bad planner input over HTTP, and the one build the Dashboard blocks share.

use careerbrew_vault::transfer::Context;
use careerbrew_web::http::Request;
use careerbrew_web::server::{Outcome, State};
use std::path::PathBuf;

/// The status of a native answer, or None for a hand-over to Python.
fn send(state: &State, method: &str, target: &str, body: &str) -> Option<u16> {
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
    match state.handle(&request, body.as_bytes()) {
        Outcome::Answer(answer) => Some(answer.status),
        Outcome::Forward(_) => None,
    }
}

// One test owns this binary's environment.
#[test]
fn bad_input_is_refused_and_the_planner_blocks_share_one_build() {
    let home = tempfile::tempdir().unwrap();
    let root = home.path().join("data");
    std::fs::create_dir_all(root.join("work")).unwrap();
    std::fs::create_dir_all(root.join("day")).unwrap();
    std::fs::write(root.join(".plaintext"), "").unwrap();
    std::fs::write(root.join("settings.yaml"), "timezone: Etc/UTC\n").unwrap();
    let tasks = root.join("work/tasks.yaml");
    let task = "tasks:\n- {id: t001, title: Synthetic, impact: 3, urgency: 3, estimate_h: 1, \
                competencies: [], status: open}\n";
    std::fs::write(&tasks, task).unwrap();
    std::env::set_var("HOME", home.path());
    std::env::set_var("CAREERBREW_HOME", &root);
    std::env::set_var("CAREERBREW_KEY_FILE", home.path().join("synthetic.key"));
    std::env::set_var("CAREERBREW_NOW", "2026-11-20T09:00");
    std::env::set_var("CAREERBREW_EVENTS", "on");
    std::env::set_var("TZ", "UTC");
    let state = State::new(
        Context::from_env().unwrap(),
        4173,
        Some("synthetic".into()),
        PathBuf::new(),
    );

    // Blocks asked for at once: one build, so one `day.plan` row.
    std::thread::scope(|scope| {
        for block in ["today", "week", "month"] {
            let state = &state;
            scope.spawn(move || {
                let target = format!("/api/focus/{block}");
                assert_eq!(send(state, "GET", &target, ""), Some(200), "{block}");
            });
        }
    });
    let events = std::fs::read_to_string(root.join("logs/events.jsonl")).unwrap();
    assert_eq!(events.matches("\"day.plan\"").count(), 1, "{events}");
    // Another block name gets a native 404.
    assert_eq!(send(&state, "GET", "/api/focus/forever", ""), Some(404));

    for (target, body, want) in [
        (
            "/api/tasks",
            r#"{"title":"x","due":"next week"}"#,
            Some(400),
        ),
        // Eight characters, as `YYYYMMDD` has, and no date.
        ("/api/tasks", r#"{"title":"x","due":"notadate"}"#, Some(400)),
        ("/api/tasks/t001/done", r#"{"hours":-3}"#, Some(400)),
        ("/api/tasks/t001/done", r#"{"hours":0}"#, Some(400)),
        // A body that is not an object is refused, as in Python.
        ("/api/tasks", "[]", Some(400)),
    ] {
        assert_eq!(send(&state, "POST", target, body), want, "{target} {body}");
    }
    assert_eq!(std::fs::read_to_string(&tasks).unwrap(), task);
    assert_eq!(send(&state, "GET", "/api/week?days=abc", ""), Some(400));
    // An older task's due date that is not a date does not stop the planner.
    std::fs::write(&tasks, task.replace("open}", "open, due: notadate}")).unwrap();
    assert_eq!(send(&state, "GET", "/api/week", ""), Some(200));
    assert_eq!(send(&state, "GET", "/api/today", ""), Some(200));
    // A date written without dashes is a date to Python, and the planner reads it too.
    std::fs::write(&tasks, task.replace("open}", "open, due: '20261121'}")).unwrap();
    assert_eq!(send(&state, "GET", "/api/week", ""), Some(200));
}
