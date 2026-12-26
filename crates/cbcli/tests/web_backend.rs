//! The Rust server's Python handler: one child at most, whatever it does.
//! A shell script stands in for the interpreter and counts its starts.
use careerbrew_web::backend::{Backend, Limits};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicU16;
use std::sync::Arc;
use std::time::Duration;

fn handler(dir: &Path, body: &str) -> PathBuf {
    let path = dir.join("handler");
    std::fs::write(
        &path,
        format!("#!/bin/sh\necho start >> \"$0.starts\"\n{body}\n"),
    )
    .unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

fn starts(dir: &Path) -> usize {
    std::fs::read_to_string(dir.join("handler.starts"))
        .unwrap_or_default()
        .lines()
        .count()
}

fn backend(dir: &Path, body: &str, give_up: Duration) -> Backend {
    Backend::new(
        handler(dir, body),
        dir.to_owned(),
        Arc::new(AtomicU16::new(0)),
        Limits {
            wait: Duration::from_millis(300),
            give_up,
            retry_after: Duration::from_secs(30),
        },
    )
}

#[test]
fn a_slow_handler_is_started_once_and_then_stopped() {
    let dir = tempfile::tempdir().unwrap();
    let slow = backend(dir.path(), "exec /bin/sleep 30", Duration::from_secs(2));
    // Two requests at once, then one more: all wait for the same child.
    std::thread::scope(|scope| {
        let other = scope.spawn(|| slow.port());
        assert_eq!(slow.port(), 0);
        assert_eq!(other.join().unwrap(), 0);
    });
    assert_eq!(slow.port(), 0);
    assert_eq!(starts(dir.path()), 1);
    // Past the limit the child is stopped, and no new one starts at once.
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(slow.port(), 0);
    assert_eq!(slow.port(), 0);
    assert_eq!(starts(dir.path()), 1);
}

#[test]
fn a_handler_that_exits_at_once_is_not_started_again_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let dead = backend(dir.path(), "exit 3", Duration::from_secs(30));
    for _ in 0..5 {
        assert_eq!(dead.port(), 0);
    }
    assert_eq!(starts(dir.path()), 1);
}

#[test]
fn a_handler_that_answers_gives_its_port() {
    let dir = tempfile::tempdir().unwrap();
    let up = backend(
        dir.path(),
        "echo $$ > \"$CAREERBREW_HOME/handler.pid\"\necho 'careerbrew web app: http://127.0.0.1:4242/'\nexec /bin/sleep 30",
        Duration::from_secs(30),
    );
    assert_eq!(up.port(), 4242);
    assert_eq!(up.port(), 4242);
    assert_eq!(starts(dir.path()), 1);
    let pid = std::fs::read_to_string(dir.path().join("handler.pid")).unwrap();
    drop(up);
    let probe = std::process::Command::new("kill")
        .args(["-0", pid.trim()])
        .output()
        .unwrap();
    assert!(
        !probe.status.success(),
        "handler still alive after backend drop"
    );
}
