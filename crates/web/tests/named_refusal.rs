//! #2268: a web read with no Python names its one cause.

use careerbrew_vault::transfer::Context;
use careerbrew_web::server::{serve_one, State};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;

/// The whole answer of one `GET` through the server's own dispatch.
fn get(state: &State, listener: &TcpListener, target: &str) -> String {
    let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    write!(
        client,
        "GET {target} HTTP/1.1\r\nHost: 127.0.0.1:4173\r\n\
         X-Careerbrew-Token: synthetic\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    serve_one(state, listener.accept().unwrap().0);
    let mut answer = String::new();
    client.read_to_string(&mut answer).unwrap();
    answer
}

// One test owns this binary's environment.
#[test]
fn a_web_read_names_the_one_cause_of_its_refusal() {
    let home = tempfile::tempdir().unwrap();
    let root = home.path().join("data");
    std::fs::create_dir_all(root.join("work")).unwrap();
    std::fs::write(root.join(".plaintext"), "").unwrap();
    std::env::set_var("HOME", home.path());
    std::env::set_var("CAREERBREW_HOME", &root);
    std::env::set_var("CAREERBREW_KEY_FILE", home.path().join("synthetic.key"));
    std::env::set_var("CAREERBREW_NOW", "2026-11-20T09:00");
    std::env::set_var("TZ", "UTC");
    let state = State::new(
        Context::from_env().unwrap(),
        4173,
        Some("synthetic".into()),
        PathBuf::new(),
    );
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();

    let zone = "timezone: Etc/UTC\n";
    for (target, settings, file, body, cause) in [
        (
            "/api/goals",
            zone,
            "goals.yaml",
            "queue:\n- {id: g1, kind: interview, date: \"2027-13-45\"}\n",
            "saved goal has an invalid date",
        ),
        (
            "/api/work",
            "timezone: Etc/UTC\nproject_priority: alpha\n",
            "goals.yaml",
            "goals: []\n",
            "Project priority is saved as text",
        ),
        (
            "/api/work",
            "timezone: Etc/UTC\nselected_team: 7\n",
            "goals.yaml",
            "goals: []\n",
            "selected team is saved as a number",
        ),
        (
            "/api/work",
            zone,
            "work/evidence.jsonl",
            "{\"id\":\"a\",\"at\":\"2026-11-19T10:00:00\"}\n",
            "evidence timestamp has no offset",
        ),
    ] {
        std::fs::write(root.join("settings.yaml"), settings).unwrap();
        std::fs::write(root.join(file), body).unwrap();
        let answer = get(&state, &listener, target);
        // Python answers 500 for a warm view that fails (#1995).
        let status = if target == "/api/work" { 500 } else { 502 };
        assert!(
            answer.starts_with(&format!("HTTP/1.0 {status}")),
            "{target}: {answer}"
        );
        assert!(answer.contains(cause), "{target}: {answer}");
        assert!(!answer.contains("Possible causes"), "{target}: {answer}");
    }

    // A day count that is no number is the caller's mistake, in Python's words.
    std::fs::write(root.join("settings.yaml"), zone).unwrap();
    let answer = get(&state, &listener, "/api/week?days=soon");
    assert!(answer.starts_with("HTTP/1.0 400"), "{answer}");
    assert!(
        answer.contains("bad request: invalid literal for int() with base 10: 'soon'"),
        "{answer}"
    );

    // Python reads these inputs, so no one row is the cause.
    for (target, goal_date) in [
        ("/api/week?days=%D9%A3", "2027-12-31"),
        ("/api/goals", "20271231"),
        ("/api/goals", "2027-W50-1"),
    ] {
        std::fs::write(root.join("settings.yaml"), zone).unwrap();
        let goals = format!("queue:\n- {{id: g1, kind: interview, date: \"{goal_date}\"}}\n");
        std::fs::write(root.join("goals.yaml"), goals).unwrap();
        let answer = get(&state, &listener, target);
        assert!(answer.starts_with("HTTP/1.0 502"), "{target}: {answer}");
        assert!(answer.contains("Possible causes"), "{goal_date}: {answer}");
    }
}
