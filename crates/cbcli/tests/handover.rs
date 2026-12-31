//! One process owns one synthetic event log. No live Python or external services.
mod common;
use careerbrew_web::server::{serve_one, State};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::Command;
use std::time::{Duration, Instant};

fn request(front: &State, path: &str, body: &str) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    assert_eq!(body.len(), 2);
    write!(client, "POST {path} HTTP/1.0\r\nHost: 127.0.0.1:8765\r\nX-Careerbrew-Token: synthetic\r\nContent-Length: 2\r\n\r\n{body}").unwrap();
    serve_one(front, listener.accept().unwrap().0);
    let mut answer = String::new();
    client.read_to_string(&mut answer).unwrap();
    answer
}

fn table(home: &common::Home) -> String {
    let mut cmd = Command::new(common::BIN);
    common::base(&mut cmd, home);
    let output = cmd
        .args(["metrics", "field", "--handovers"])
        .output()
        .unwrap();
    assert!(output.status.success() && output.stderr.is_empty());
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn refusals_do_not_count_as_historical_handovers() {
    let home = common::prepare_setup(&common::Setup {
        id: "handover",
        cli: &[],
        files: &[],
    });
    std::env::set_var("HOME", &home.home);
    std::env::set_var("CAREERBREW_HOME", &home.data);
    std::env::set_var("CAREERBREW_KEY_FILE", &home.key);
    std::env::set_var("CAREERBREW_PAIR_KEY_FILE", home.home.join("pair"));
    std::env::set_var("CAREERBREW_EVENTS", "on");
    let front = State::new(
        careerbrew_vault::transfer::Context::from_env().unwrap(),
        8765,
        Some("synthetic".into()),
        home.home.join("dist"),
    );
    let path = home.data.join("logs/events.jsonl");
    assert_eq!(table(&home).matches("days): 0").count(), 2);
    assert!(request(&front, "/api/inbox/secret", "{}").contains("502"));
    assert!(!path.exists());

    assert!(request(&front, "/api/inbox/secret?private_value", "{}").contains("502"));
    for (path, input, status, message) in [
        ("/api/other_secret", "{}", "404 Not Found", "no such endpoint"),
        (
            "/api/config",
            "{!",
            "400 Bad Request",
            "bad request: Expecting property name enclosed in double quotes: line 1 column 2 (char 1)",
        ),
    ] {
        let answer = request(&front, path, input);
        let (head, body) = answer.split_once("\r\n\r\n").unwrap();
        assert_eq!(head.lines().next().unwrap(), format!("HTTP/1.0 {status}"));
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(body).unwrap(),
            serde_json::json!({"error": message})
        );
    }
    std::env::set_var("CAREERBREW_EVENTS", "off");
    assert!(request(&front, "/api/inbox/disabled", "{}").contains("502"));
    let raw = std::fs::read_to_string(&path).unwrap();
    let events: Vec<serde_json::Value> = raw
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["event"], "web.act");
    assert_eq!(events[0]["route"], "config");
    assert_eq!(events[0]["status"], "refused");
    for word in ["secret", "private_value", "disabled", "/api/", "synthetic"] {
        assert!(!raw.contains(word));
    }
    assert_eq!(table(&home).matches("days): 0").count(), 2);
    // A saved event from an older installation must still be counted.
    let mut log = std::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap();
    let mut old = events[0].clone();
    old["event"] = "web.python_handoff".into();
    old["command"] = "web.post.inbox.item".into();
    old["reason"] = "webguard".into();
    writeln!(log, "{old}").unwrap();
    let counts = table(&home);
    assert_eq!(counts.matches("web.post.inbox.item webguard 1").count(), 2);
    assert_eq!(counts.matches("days): 1").count(), 2);
    for _ in 0..10_000 {
        writeln!(
            log,
            r#"{{"event":"cli.run","command":"actions","status":"ok"}}"#
        )
        .unwrap();
    }
    let start = Instant::now();
    assert_eq!(table(&home), counts);
    let elapsed = start.elapsed();
    eprintln!("10,002 event rows including CLI startup: {elapsed:?}");
    assert!(elapsed < Duration::from_secs(1), "{elapsed:?}");
}
