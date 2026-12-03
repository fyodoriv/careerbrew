//! rust-28j native start with the watcher and the web app
//! (`careerbrew start --no-refresh`): parity with the Python CLI in
//! synthetic homes. The clock is pinned before work hours (07:00 on a
//! Monday), so a watcher a test starts waits and never runs a cycle.
//!
//! The usual second run (a watcher that holds its lock and a tracked web
//! app that answers) has no Python on the native side
//! (`CAREERBREW_NATIVE_PYTHON` names a missing file). A run that must start
//! the watcher loop or the server needs the checkout's Python for that
//! child, as `open` does (`step_rust28a.rs`).
mod common;

use common::*;
use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

const NOW: &str = "2026-11-30T07:00:00";
const PLAIN: (&str, &str) = (".plaintext", "");
const INIT: &[&str] = &["init"];
const TOKEN: &str =
    "{\n  \"created\": \"2026-11-29T07:00:00+00:00\",\n  \"token\": \"synthetic_token_0123456789abcdef\"\n}";

fn leak(text: String) -> &'static str {
    Box::leak(text.into_boxed_str())
}

fn free_port() -> u16 {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.local_addr().unwrap().port()
}

/// A stand-in for a running careerbrew web app: every request gets
/// `200 {"ok": true}`, which is all `server._ping` checks.
fn fake_web() -> u16 {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else {
                continue;
            };
            std::thread::spawn(move || {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                let mut got = Vec::new();
                let mut buf = [0u8; 4096];
                while !got.windows(4).any(|w| w == b"\r\n\r\n") {
                    match stream.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => got.extend_from_slice(&buf[..n]),
                    }
                }
                let body = b"{\"ok\": true}";
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(body);
            });
        }
    });
    port
}

/// A home after `init` and `config set serve_port <port>`, plus `files`.
fn home(id: &'static str, port: u16, files: Vec<(&'static str, &'static str)>) -> Home {
    let port = leak(port.to_string());
    let set: &'static [&'static str] =
        Box::leak(vec!["config", "set", "serve_port", port].into_boxed_slice());
    let cli: &'static [&'static [&'static str]] = Box::leak(vec![INIT, set].into_boxed_slice());
    let files: &'static [(&'static str, &'static str)] = Box::leak(files.into_boxed_slice());
    let mut h = prepare_setup(&Setup { id, cli, files });
    with_env(&mut h, "CAREERBREW_NATIVE_PYTHON", "/nonexistent/python");
    h
}

/// A tracked web app that answers: its token and `day/web.json`.
fn tracked(port: u16) -> Vec<(&'static str, &'static str)> {
    vec![
        PLAIN,
        ("day/web-token.json", TOKEN),
        (
            "day/web.json",
            leak(format!("{{\n  \"pid\": 1,\n  \"port\": {port}\n}}")),
        ),
    ]
}

/// `observe`, with `day/watch.lock` held by this test process while the
/// command runs: to `watch.running()` a watcher is running.
fn observe_locked(home: &Home, args: &[&str], side: &Side) -> Observed {
    restore(home);
    let day = home.data.join("day");
    std::fs::create_dir_all(&day).unwrap();
    let lock = OpenOptions::new()
        .create(true)
        .append(true)
        .open(day.join("watch.lock"))
        .unwrap();
    lock.lock().unwrap();
    let output = match side {
        Side::Python => python(home, args)
            .env("CAREERBREW_NATIVE", "off")
            .output()
            .unwrap(),
        Side::Console => python(home, args)
            .env("CAREERBREW_NATIVE_BIN", BIN)
            .output()
            .unwrap(),
        Side::Native => {
            let mut cmd = Command::new(BIN);
            cmd.args(args);
            base(&mut cmd, home);
            cmd.output().unwrap()
        }
    };
    lock.unlock().unwrap();
    let mut files = Vec::new();
    walk(&home.data, &home.data, &mut files);
    files.sort();
    let events = std::fs::read_to_string(home.data.join("logs/events.jsonl"))
        .unwrap_or_default()
        .lines()
        .map(normalize)
        .collect();
    Observed {
        code: output.status.code(),
        stdout: String::from_utf8(output.stdout).unwrap(),
        files,
        events,
    }
}

/// A second start: the tracked web app answers, so both sides reuse it and
/// add its step to the page. No Python on the native side.
#[test]
fn start_reuses_a_running_web_app_like_python() {
    strict(NOW);
    let port = fake_web();
    let h = home("rust28j-web", port, tracked(port));
    assert_same(
        &h,
        &["start", "--no-watch", "--no-refresh"],
        true,
        "web reuse",
    );
}

/// The usual second run: the watcher holds its lock (it gets `state: on`)
/// and the web app answers. No Python on the native side.
#[test]
fn start_wakes_a_running_watcher_and_reuses_the_web_app_like_python() {
    strict(NOW);
    let port = fake_web();
    let h = home("rust28j-both", port, tracked(port));
    for args in [
        &["start", "--no-refresh"][..],
        &["start", "--no-web", "--no-refresh"][..],
    ] {
        let want = observe_locked(&h, args, &Side::Python);
        assert_eq!(want.code, Some(0), "{args:?}: {}", want.stdout);
        let direct = observe_locked(&h, args, &Side::Native);
        assert_eq!(direct, want, "{args:?} natively");
        let console = observe_locked(&h, args, &Side::Console);
        assert_eq!(console, want, "{args:?} via the console script");
    }
}

/// Python runs the rest: a refresh (the default), and a watcher or a web
/// app that must start when no checkout Python is there for the child.
#[test]
fn start_refuses_what_it_cannot_serve_alone() {
    strict(NOW);
    let port = free_port();
    let stale = home(
        "rust28j-stale",
        port,
        vec![
            PLAIN,
            ("day/web-token.json", TOKEN),
            (
                "day/web.json",
                leak(format!("{{\n  \"pid\": 1,\n  \"port\": {port}\n}}")),
            ),
        ],
    );
    assert_refused(&stale, &["start"], "refresh");
    assert_refused(&stale, &["start", "--no-watch"], "refresh no watch");
    assert_refused(&stale, &["start", "--no-refresh"], "start both");
    assert_refused(
        &stale,
        &["start", "--no-watch", "--no-refresh"],
        "start web",
    );
    assert_refused(
        &stale,
        &["start", "--no-web", "--no-refresh"],
        "start watcher",
    );
}

/// Stops what one start left running: the watcher (`day watch off`) and the
/// tracked web app, and waits until the port is free.
fn stop_all(h: &Home, port: u16) {
    let _ = python(h, &["day", "watch", "off"])
        .env("CAREERBREW_NATIVE", "off")
        .output();
    let text = std::fs::read_to_string(h.data.join("day/web.json")).unwrap_or_default();
    let pid: String = text
        .split("\"pid\":")
        .nth(1)
        .map(|rest| {
            rest.trim_start()
                .chars()
                .take_while(char::is_ascii_digit)
                .collect()
        })
        .unwrap_or_default();
    if !pid.is_empty() {
        let _ = Command::new("/bin/kill").arg(&pid).output();
    }
    for _ in 0..100 {
        if std::net::TcpStream::connect(("127.0.0.1", port)).is_err() {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

struct Stop<'a>(&'a Home, u16);

impl Drop for Stop<'_> {
    fn drop(&mut self) {
        stop_all(self.0, self.1);
    }
}

/// One full `start --no-refresh` in a new home: stdout, exit code, the run
/// summary and the event rows only the start writes (the watcher and server
/// children write theirs at their own pace).
fn first_start(h: &Home, side: &Side) -> (Option<i32>, String, String, Vec<String>) {
    restore(h);
    let args = ["start", "--no-refresh"];
    let out = match side {
        Side::Native => {
            let mut cmd = Command::new(BIN);
            cmd.args(args);
            base(&mut cmd, h);
            cmd.env("CAREERBREW_NATIVE_PYTHON", repo().join(".venv/bin/python"))
                .output()
                .unwrap()
        }
        _ => python(h, &args)
            .env("CAREERBREW_NATIVE", "off")
            .output()
            .unwrap(),
    };
    let summary =
        std::fs::read_to_string(h.data.join("out/reports/latest.json")).unwrap_or_default();
    // The started server warms its views and writes `day.plan` and
    // `day.log` rows at its own pace, so only rows the start alone writes
    // are compared.
    let own = ["web.token", "report.write", "cli.run"];
    let events = std::fs::read_to_string(h.data.join("logs/events.jsonl"))
        .unwrap_or_default()
        .lines()
        .map(normalize)
        .filter(|row| {
            own.iter()
                .any(|name| row.contains(&format!("event\": \"{name}\";")))
        })
        .collect();
    (
        out.status.code(),
        String::from_utf8(out.stdout).unwrap(),
        summary,
        events,
    )
}

fn watcher_pid(data: &Path) -> String {
    let text = std::fs::read_to_string(data.join("day/watch.json")).unwrap_or_default();
    text.split("\"pid\":")
        .nth(1)
        .map(|rest| {
            rest.trim_start()
                .chars()
                .take_while(char::is_ascii_digit)
                .collect()
        })
        .unwrap_or_default()
}

/// The first full start: no watcher, no token and no server yet. Both
/// sides write the first token, start the watcher loop and the server
/// (Python children by design), and print and record the same run.
#[test]
fn start_starts_the_watcher_and_the_web_app_like_python() {
    strict(NOW);
    let port = free_port();
    let h = home("rust28j-first", port, vec![PLAIN]);
    let want = {
        let _stop = Stop(&h, port);
        first_start(&h, &Side::Python)
    };
    assert_eq!(want.0, Some(0), "python: {}", want.1);
    let _stop = Stop(&h, port);
    let got = first_start(&h, &Side::Native);
    assert_eq!(got.0, want.0, "exit code");
    assert_eq!(got.1, want.1, "stdout");
    assert_eq!(got.2, want.2, "run summary");
    assert_eq!(got.3, want.3, "event rows");
    assert!(!watcher_pid(&h.data).is_empty(), "a recorded watcher");
    assert!(
        std::net::TcpStream::connect(("127.0.0.1", port)).is_ok(),
        "the started server answers"
    );
}
