//! One process owns one synthetic event log. No live Python or external services.
mod common;
use careerbrew_web::server::{serve_one, State};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::Command;
use std::sync::atomic::Ordering;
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
fn only_real_forwards_are_counted_and_only_registered_names_survive() {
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

    // The loopback handler only acknowledges delivery. No real account is used.
    let backend = TcpListener::bind("127.0.0.1:0").unwrap();
    front
        .backend
        .store(backend.local_addr().unwrap().port(), Ordering::SeqCst);
    let handler = std::thread::spawn(move || {
        for _ in 0..4 {
            let (mut socket, _) = backend.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut bytes = Vec::new();
            while !bytes.ends_with(b"\r\n\r\n") {
                let mut byte = [0];
                socket.read_exact(&mut byte).unwrap();
                bytes.push(byte[0]);
            }
            socket.read_exact(&mut [0; 2]).unwrap();
            socket
                .write_all(b"HTTP/1.0 200 OK\r\nContent-Length: 2\r\n\r\n{}")
                .unwrap();
        }
    });
    assert!(request(&front, "/api/inbox/secret?private_value", "{}").contains("200 OK"));
    assert!(request(&front, "/api/other_secret", "{}").contains("200 OK"));
    // A malformed object goes to Python even though the route is native.
    assert!(request(&front, "/api/config", "{!").contains("200 OK"));
    std::env::set_var("CAREERBREW_EVENTS", "off");
    assert!(request(&front, "/api/inbox/disabled", "{}").contains("200 OK"));
    handler.join().unwrap();
    let raw = std::fs::read_to_string(&path).unwrap();
    assert_eq!(raw.lines().count(), 3);
    for word in ["secret", "private_value", "disabled", "/api/", "synthetic"] {
        assert!(!raw.contains(word));
    }
    let counts = table(&home);
    assert_eq!(counts.matches("web.post.inbox.item webroute 1").count(), 2);
    assert_eq!(counts.matches("web.post.config webguard 1").count(), 2);
    assert_eq!(counts.matches("web.other unmapped 1").count(), 2);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), raw);

    let mut log = std::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap();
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
    eprintln!("10,003 event rows including CLI startup: {elapsed:?}");
    assert!(elapsed < Duration::from_secs(1), "{elapsed:?}");
}
