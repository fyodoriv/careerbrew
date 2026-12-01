//! rust-28a native handlers: "open" and "notify.open" (no id) against a
//! running web app, with a process-level harness: a free port, the Python
//! server started once by Python's own `careerbrew open`, a fake browser that
//! logs each link, and a stop guard that ends the server even when a check
//! fails. Every case that would start a server refuses (exit 64).
mod common;

use common::*;
use std::path::{Path, PathBuf};
use std::process::Command;

const ZONE: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\n");
/// Keeps the data folder plaintext, so the test can read the server's pid.
const PLAIN: (&str, &str) = (".plaintext", "");

fn free_port() -> u16 {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.local_addr().unwrap().port()
}

/// A browser that logs each link it gets and exits 0 (`tests/e2e/lib.sh`).
fn fake_browser(dir: &Path) -> (PathBuf, PathBuf) {
    let log = dir.join("browser.log");
    let bin = dir.join("fake-browser");
    std::fs::write(
        &bin,
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$1\" >> '{}'\nexit 0\n",
            log.display()
        ),
    )
    .unwrap();
    let done = Command::new("/bin/chmod")
        .arg("+x")
        .arg(&bin)
        .output()
        .unwrap();
    assert!(done.status.success());
    (bin, log)
}

/// Stops the server `day/web.json` tracks when the test ends.
struct Server(PathBuf);

impl Drop for Server {
    fn drop(&mut self) {
        let text = std::fs::read_to_string(self.0.join("day/web.json")).unwrap_or_default();
        let pid = text
            .split("\"pid\":")
            .nth(1)
            .map(|rest| {
                rest.trim_start()
                    .chars()
                    .take_while(char::is_ascii_digit)
                    .collect::<String>()
            })
            .unwrap_or_default();
        if !pid.is_empty() {
            let _ = Command::new("/bin/kill").arg(&pid).output();
        }
    }
}

struct Run {
    code: Option<i32>,
    stdout: String,
    links: Vec<String>,
    events: Vec<String>,
}

fn lines(path: &Path) -> Vec<String> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

/// One run with the fake browser: Python (`CAREERBREW_NATIVE=off`) or the
/// native binary. Returns only what this run added to the logs.
fn run(home: &Home, browser: &(PathBuf, PathBuf), args: &[&str], native: bool) -> Run {
    let events_path = home.data.join("logs/events.jsonl");
    let links_before = lines(&browser.1).len();
    let events_before = lines(&events_path).len();
    let mut cmd = if native {
        let mut cmd = Command::new(BIN);
        cmd.args(args);
        base(&mut cmd, home);
        cmd
    } else {
        let mut cmd = python(home, args);
        cmd.env("CAREERBREW_NATIVE", "off");
        cmd
    };
    let out = cmd.env("BROWSER", &browser.0).output().unwrap();
    Run {
        code: out.status.code(),
        stdout: String::from_utf8(out.stdout).unwrap(),
        links: lines(&browser.1)[links_before..].to_vec(),
        // The server and its warmer write to the same log at any time: keep
        // only the command's own rows.
        events: lines(&events_path)[events_before..]
            .iter()
            .filter(|row| row.contains("\"cli."))
            .map(|row| normalize(row))
            .collect(),
    }
}

fn same(home: &Home, browser: &(PathBuf, PathBuf), args: &[&str], label: &str) {
    let want = run(home, browser, args, false);
    let got = run(home, browser, args, true);
    assert_ne!(got.code, Some(64), "{label}: refused natively");
    assert_eq!(want.code, got.code, "{label}: exit code");
    assert_eq!(want.stdout, got.stdout, "{label}: stdout");
    assert_eq!(want.links, got.links, "{label}: browser links");
    assert_eq!(want.links.len(), 1, "{label}: one link each");
    assert_eq!(want.events, got.events, "{label}: events");
}

#[test]
fn open_and_notify_open_reuse_the_running_web_app() {
    let port = free_port().to_string();
    let setting = Box::leak(format!("serve_port: {port}\ntimezone: Etc/UTC\n").into_boxed_str());
    let files: &'static [(&'static str, &'static str)] =
        Box::leak(vec![("settings.yaml", &*setting), PLAIN].into_boxed_slice());
    let h = prepare_setup(&Setup {
        id: "rust28a-open",
        cli: &[],
        files,
    });
    let browser = fake_browser(&h.home);
    let _server = Server(h.data.clone());
    // Python starts the server once and records it; every later run reuses it.
    let first = run(&h, &browser, &["open"], false);
    assert_eq!(first.code, Some(0), "start: {}", first.stdout);
    same(&h, &browser, &["open"], "open");
    same(
        &h,
        &browser,
        &["open", "--view", "dashboard"],
        "open --view",
    );
    same(
        &h,
        &browser,
        &["open", "--view", "/week/"],
        "open --view slashes",
    );
    same(&h, &browser, &["notify", "open"], "notify.open");
}

#[test]
fn open_and_notify_open_refuse_when_they_would_start_or_write() {
    let h = prepare_setup(&Setup {
        id: "rust28a-refuse",
        cli: &[],
        files: &[ZONE, PLAIN],
    });
    // No server yet: Python must start it.
    assert_refused(&h, &["open"], "open with no server");
    assert_refused(&h, &["notify", "open"], "notify.open with no server");
    // A run page, and a notification id that is marked read first.
    assert_refused(&h, &["open", "--report", "latest"], "open --report");
    assert_refused(&h, &["notify", "open", "n1"], "notify.open id");
}

#[test]
fn start_and_checkup_hand_over_to_python_with_the_same_output() {
    let h = prepare_setup(&Setup {
        id: "rust28a-handoff",
        cli: &[],
        files: &[ZONE, PLAIN],
    });
    assert_same(
        &h,
        &["start", "--no-watch", "--no-web", "--no-refresh"],
        true,
        "start",
    );
    assert_same(&h, &["checkup", "--offline"], true, "checkup");
}

/// The first lines `serve` prints, up to its stop hint; the server is then
/// stopped. Python and the native hand-over print the same lines.
fn serve_lines(home: &Home, port: &str, native: bool) -> Vec<String> {
    use std::io::BufRead;
    let mut cmd = if native {
        let mut cmd = Command::new(BIN);
        cmd.args(["serve", "--port", port]);
        base(&mut cmd, home);
        cmd
    } else {
        let mut cmd = python(home, &["serve", "--port", port]);
        cmd.env("CAREERBREW_NATIVE", "off");
        cmd
    };
    let mut child = cmd
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let reader = std::io::BufReader::new(child.stdout.take().unwrap());
    let mut out = Vec::new();
    for line in reader.lines() {
        let line = line.unwrap();
        let last = line.contains("Ctrl-C stops it");
        out.push(line);
        if last {
            break;
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    out
}

#[test]
fn serve_hands_over_to_the_python_server() {
    let h = prepare_setup(&Setup {
        id: "rust28a-serve",
        cli: &[],
        files: &[ZONE, PLAIN],
    });
    let want_port = free_port().to_string();
    let want = serve_lines(&h, &want_port, false);
    let port = free_port().to_string();
    let got = serve_lines(&h, &port, true);
    assert!(!got.is_empty(), "serve: no output natively");
    let normalize = |lines: &[String], port: &str| -> Vec<String> {
        lines.iter().map(|l| l.replace(port, "PORT")).collect()
    };
    assert_eq!(
        normalize(&want, &want_port),
        normalize(&got, &port),
        "serve"
    );
}

#[test]
fn a_missing_python_refuses_the_hand_over() {
    let h = prepare_setup(&Setup {
        id: "rust28a-nopython",
        cli: &[],
        files: &[ZONE, PLAIN],
    });
    for args in [
        vec!["start", "--no-watch"],
        vec!["serve"],
        vec!["checkup", "--offline"],
    ] {
        let mut cmd = Command::new(BIN);
        cmd.args(&args);
        base(&mut cmd, &h);
        let out = cmd
            .env("CAREERBREW_NATIVE_PYTHON", "/nonexistent/python")
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(64), "{args:?}");
        assert!(out.stdout.is_empty(), "{args:?}");
    }
}
//! rust-28a native handlers: "open" and "notify.open" (no id) against a
//! running web app, with a process-level harness: a free port, the Python
//! server started once by Python's own `careerbrew open`, a fake browser that
//! logs each link, and a stop guard that ends the server even when a check
//! fails. Every case that would start a server refuses (exit 64).
mod common;

use common::*;
use std::path::{Path, PathBuf};
use std::process::Command;

const ZONE: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\n");
/// Keeps the data folder plaintext, so the test can read the server's pid.
const PLAIN: (&str, &str) = (".plaintext", "");

fn free_port() -> u16 {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.local_addr().unwrap().port()
}

/// A browser that logs each link it gets and exits 0 (`tests/e2e/lib.sh`).
fn fake_browser(dir: &Path) -> (PathBuf, PathBuf) {
    let log = dir.join("browser.log");
    let bin = dir.join("fake-browser");
    std::fs::write(
        &bin,
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$1\" >> '{}'\nexit 0\n",
            log.display()
        ),
    )
    .unwrap();
    let done = Command::new("/bin/chmod")
        .arg("+x")
        .arg(&bin)
        .output()
        .unwrap();
    assert!(done.status.success());
    (bin, log)
}

/// Stops the server `day/web.json` tracks when the test ends.
struct Server(PathBuf);

impl Drop for Server {
    fn drop(&mut self) {
        let text = std::fs::read_to_string(self.0.join("day/web.json")).unwrap_or_default();
        let pid = text
            .split("\"pid\":")
            .nth(1)
            .map(|rest| {
                rest.trim_start()
                    .chars()
                    .take_while(char::is_ascii_digit)
                    .collect::<String>()
            })
            .unwrap_or_default();
        if !pid.is_empty() {
            let _ = Command::new("/bin/kill").arg(&pid).output();
        }
    }
}

struct Run {
    code: Option<i32>,
    stdout: String,
    links: Vec<String>,
    events: Vec<String>,
}

fn lines(path: &Path) -> Vec<String> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

/// One run with the fake browser: Python (`CAREERBREW_NATIVE=off`) or the
/// native binary. Returns only what this run added to the logs.
fn run(home: &Home, browser: &(PathBuf, PathBuf), args: &[&str], native: bool) -> Run {
    let events_path = home.data.join("logs/events.jsonl");
    let links_before = lines(&browser.1).len();
    let events_before = lines(&events_path).len();
    let mut cmd = if native {
        let mut cmd = Command::new(BIN);
        cmd.args(args);
        base(&mut cmd, home);
        cmd
    } else {
        let mut cmd = python(home, args);
        cmd.env("CAREERBREW_NATIVE", "off");
        cmd
    };
    let out = cmd.env("BROWSER", &browser.0).output().unwrap();
    Run {
        code: out.status.code(),
        stdout: String::from_utf8(out.stdout).unwrap(),
        links: lines(&browser.1)[links_before..].to_vec(),
        // The server and its warmer write to the same log at any time: keep
        // only the command's own rows.
        events: lines(&events_path)[events_before..]
            .iter()
            .filter(|row| row.contains("\"cli."))
            .map(|row| normalize(row))
            .collect(),
    }
}

fn same(home: &Home, browser: &(PathBuf, PathBuf), args: &[&str], label: &str) {
    let want = run(home, browser, args, false);
    let got = run(home, browser, args, true);
    assert_ne!(got.code, Some(64), "{label}: refused natively");
    assert_eq!(want.code, got.code, "{label}: exit code");
    assert_eq!(want.stdout, got.stdout, "{label}: stdout");
    assert_eq!(want.links, got.links, "{label}: browser links");
    assert_eq!(want.links.len(), 1, "{label}: one link each");
    assert_eq!(want.events, got.events, "{label}: events");
}

#[test]
fn open_and_notify_open_reuse_the_running_web_app() {
    let port = free_port().to_string();
    let setting = Box::leak(format!("serve_port: {port}\ntimezone: Etc/UTC\n").into_boxed_str());
    let files: &'static [(&'static str, &'static str)] =
        Box::leak(vec![("settings.yaml", &*setting), PLAIN].into_boxed_slice());
    let h = prepare_setup(&Setup {
        id: "rust28a-open",
        cli: &[],
        files,
    });
    let browser = fake_browser(&h.home);
    let _server = Server(h.data.clone());
    // Python starts the server once and records it; every later run reuses it.
    let first = run(&h, &browser, &["open"], false);
    assert_eq!(first.code, Some(0), "start: {}", first.stdout);
    same(&h, &browser, &["open"], "open");
    same(
        &h,
        &browser,
        &["open", "--view", "dashboard"],
        "open --view",
    );
    same(
        &h,
        &browser,
        &["open", "--view", "/week/"],
        "open --view slashes",
    );
    same(&h, &browser, &["notify", "open"], "notify.open");
}

#[test]
fn open_and_notify_open_refuse_when_they_would_start_or_write() {
    let h = prepare_setup(&Setup {
        id: "rust28a-refuse",
        cli: &[],
        files: &[ZONE, PLAIN],
    });
    // No server yet: Python must start it.
    assert_refused(&h, &["open"], "open with no server");
    assert_refused(&h, &["notify", "open"], "notify.open with no server");
    // A run page, and a notification id that is marked read first.
    assert_refused(&h, &["open", "--report", "latest"], "open --report");
    assert_refused(&h, &["notify", "open", "n1"], "notify.open id");
}
