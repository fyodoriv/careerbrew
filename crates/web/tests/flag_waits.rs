//! #3298: a report on an explanation waits for the other writers of the
//! reports, so it cannot be lost under a `cards publish`. Linux can see the
//! wait, so a route that takes no lock fails every time.
#![cfg(target_os = "linux")]

use careerbrew_vault::lock::acquire_exact;
use careerbrew_vault::transfer::Context;
use careerbrew_web::server::{serve_one, State};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How often this process has `lock` open.
fn open_count(lock: &Path) -> usize {
    std::fs::read_dir("/proc/self/fd")
        .unwrap()
        .filter_map(Result::ok)
        .filter(|fd| std::fs::read_link(fd.path()).is_ok_and(|to| to == lock))
        .count()
}

// One test owns this binary's environment.
#[test]
fn a_report_waits_for_the_writer_that_holds_the_reports() {
    let home = tempfile::tempdir().unwrap();
    let base = home.path().canonicalize().unwrap();
    let root = base.join("data");
    std::fs::create_dir_all(root.join("tutor")).unwrap();
    std::fs::write(root.join(".plaintext"), "").unwrap();
    std::fs::write(root.join("settings.yaml"), "timezone: Etc/UTC\n").unwrap();
    std::fs::write(
        root.join("tutor/private-explanations.yaml"),
        "cards:\n- {id: me-x, question: What is a synthetic x?}\n",
    )
    .unwrap();
    std::env::set_var("HOME", &base);
    std::env::set_var(
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(&root),
    );
    std::env::set_var("CAREERBREW_KEY_FILE", base.join("synthetic.key"));
    std::env::set_var("CAREERBREW_NOW", "2026-11-20T09:00");
    std::env::set_var("TZ", "UTC");
    let state = State::new(
        Context::from_env().unwrap(),
        4173,
        Some("synthetic".into()),
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../web/dist"),
    );
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let body = r#"{"note": "unclear"}"#;
    write!(
        client,
        "POST /api/explanations/me-x/flag HTTP/1.1\r\nHost: 127.0.0.1:4173\r\n\
         X-Careerbrew-Token: synthetic\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    let lock = root.join("tutor/.explanations.lock");
    let held = acquire_exact(&lock).unwrap();
    let flags = root.join("tutor/explanation-flags.json");
    std::thread::scope(|scope| {
        let server = scope.spawn(|| serve_one(&state, listener.accept().unwrap().0));
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut waiting = false;
        while !waiting && !server.is_finished() && Instant::now() < deadline {
            waiting = open_count(&lock) > 1;
            std::thread::yield_now();
        }
        // The other writer saves its report before it lets go.
        std::fs::write(&flags, r#"{"me-other": {"note": "wrong"}}"#).unwrap();
        drop(held);
        server.join().unwrap();
        assert!(waiting, "the report must wait for {lock:?}");
    });
    let mut answer = String::new();
    client.read_to_string(&mut answer).unwrap();
    assert!(answer.starts_with("HTTP/1.0 200"), "{answer}");
    let saved: serde_json::Value = serde_json::from_slice(&std::fs::read(&flags).unwrap()).unwrap();
    assert_eq!(saved["me-other"]["note"], "wrong", "{saved}");
    assert_eq!(saved["me-x"]["note"], "unclear", "{saved}");
}
