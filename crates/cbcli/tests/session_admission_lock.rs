//! Exercise session admission in the hosted native CLI part.
use careerbrew_sessions::sessions::open_session_with_loop;
use careerbrew_vault::lock::{acquire_exact, lock_path};
use std::fs;
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::time::Duration;

#[test]
fn session_open_waits_for_the_loop_lock_then_refuses_the_conflict() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path().canonicalize().unwrap();
    // This test has its own process because the stores read the environment.
    std::env::set_var(
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(&root),
    );
    std::env::set_var("HOME", root.join("home"));
    std::env::set_var("CAREERBREW_ENCRYPT", "off");
    std::env::set_var("CAREERBREW_EVENTS", "off");
    std::env::set_var("CAREERBREW_NOW", "2026-11-20T09:00:00+00:00");
    fs::create_dir_all(root.join("work")).unwrap();
    fs::create_dir_all(root.join("day")).unwrap();
    let projects = root.join("work/projects.yaml");
    let sessions = root.join("work/sessions.json");
    let loops = root.join("day/loops.json");
    let project_bytes = b"projects:\n  synthetic:\n    title: Synthetic project\n";
    let session_bytes = br#"{"sessions":[],"claims":[]}"#;
    let loop_bytes = br#"{"passes":[],"inputs":{},"loops":[{"kind":"monitor","id":"conflict","step":"","day":"2026-11-20","started":"2026-11-20T08:00+00:00","stopped":""}]}"#;
    fs::write(&projects, project_bytes).unwrap();
    fs::write(&sessions, session_bytes).unwrap();
    fs::write(&loops, loop_bytes).unwrap();
    let lock = acquire_exact(&lock_path(&loops)).unwrap();
    let (entering, entered) = channel();
    let (send, receive) = channel();
    let worker = std::thread::spawn(move || {
        entering.send(()).unwrap();
        send.send(open_session_with_loop(&root, "synthetic", "conflict"))
            .unwrap();
    });
    entered.recv_timeout(Duration::from_secs(5)).unwrap();
    let pending = receive.recv_timeout(Duration::from_millis(250));
    drop(lock);
    assert!(
        matches!(pending, Err(RecvTimeoutError::Timeout)),
        "session admission returned while another owner held the loop lock"
    );
    let error = receive
        .recv_timeout(Duration::from_secs(5))
        .unwrap()
        .expect_err("the running monitor owns this loop ID");
    worker.join().unwrap();
    assert_eq!(error.class, "WatchError");
    assert!(error.message.contains("session loop id conflicts"));
    assert_eq!(fs::read(projects).unwrap(), project_bytes);
    assert_eq!(fs::read(sessions).unwrap(), session_bytes);
    assert_eq!(fs::read(loops).unwrap(), loop_bytes);
}
