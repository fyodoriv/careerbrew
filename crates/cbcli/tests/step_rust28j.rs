//! rust-28j native start with the watcher and the web app
//! (`careerbrew start --no-refresh`): parity with the Python CLI in
//! synthetic homes. The clock is pinned before work hours (07:00 on a
//! Monday), so a watcher a test starts waits and never runs a cycle.
//!
//! The usual second run (a watcher that holds its lock and a tracked web
//! app that answers) has no Python on the native side
//! (`CAREERBREW_NATIVE_PYTHON` names a missing file). A run that must start
//! the server needs the checkout's Python for that child, as `open` does
//! (`step_rust28a.rs`). A watcher start needs it too, for the loop's turns.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
mod port_home;
#[path = "common/server.rs"]
mod server;
#[path = "common/telemetry_wire.rs"]
mod telemetry_wire;
use oracle::{assert_same, prepare_setup};

use common::*;
use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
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
    h.aliases.push((port.to_string(), "<port>"));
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

/// A token in `day/web.json` next to the stored one is not read and stays,
/// as in `server.start_background`. This suite's `start` cases cannot be
/// recorded on the runner, so the case asserts the native result.
#[test]
fn start_with_a_second_web_token_reuses_the_app() {
    strict(NOW);
    let port = fake_web();
    // The setup of `rust28j-web` is recorded; the second token comes after it.
    let h = home("rust28j-web", port, tracked(port));
    let second = format!(
        "{{\n  \"pid\": 1,\n  \"port\": {port},\n  \"token\": \"synthetic_old_token_0123456789\"\n}}"
    );
    std::fs::write(h.data.join("day/web.json"), second).unwrap();
    let args = &["start", "--no-watch", "--no-refresh"];
    let got = observe_current(&h, args, &Side::Native);
    assert_eq!(got.code, Some(0), "{}", got.stdout);
    let state = std::fs::read_to_string(h.data.join("day/web.json")).unwrap();
    assert!(state.contains("synthetic_old_token_0123456789"), "{state}");
    let token = std::fs::read_to_string(h.data.join("day/web-token.json")).unwrap();
    assert_eq!(token, TOKEN);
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
    let observed = observe_current(home, args, side);
    lock.unlock().unwrap();
    observed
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
    assert_same(&h, &["--no-watch", "--no-refresh"], true, "root web reuse");
}

fn home_with_native_web(port: u16, files: Vec<(&'static str, &'static str)>) -> Home {
    let set_port: &'static [&'static str] =
        Box::leak(vec!["config", "set", "serve_port", leak(port.to_string())].into_boxed_slice());
    let cli: &'static [&'static [&'static str]] = Box::leak(
        vec![INIT, set_port, &["config", "set", "web_server", "native"]].into_boxed_slice(),
    );
    let mut h = prepare_setup(&Setup {
        id: if files.len() == 1 {
            "rust25-native-web-missing"
        } else {
            "rust25-native-web-start"
        },
        cli,
        files: Box::leak(files.into_boxed_slice()),
    });
    h.aliases.push((port.to_string(), "<port>"));
    with_env(&mut h, "CAREERBREW_NATIVE_PYTHON", "/nonexistent/python");
    with_env(&mut h, "CAREERBREW_WEB_BIN", "/nonexistent/web-component");
    h
}

#[test]
fn start_reuses_the_tracked_native_web_front_like_python() {
    strict(NOW);
    let port = fake_web();
    let h = home_with_native_web(port, tracked(port));
    let args = &["start", "--no-watch", "--no-refresh"];
    assert_same(&h, args, true, "tracked native web front");
}

/// No web server can start: the native `start` says the fix, exits 2 and
/// writes nothing.
fn assert_no_server(h: &Home, args: &[&str]) {
    assert_stopped_unwritten(h, args, "no web server");
    let got = observe_current(h, args, &Side::Native);
    assert!(
        got.stdout.contains("No web server can start here"),
        "{args:?}: {}",
        got.stdout
    );
}

#[test]
fn start_refuses_a_missing_native_front_before_writing_a_token() {
    strict(NOW);
    let h = home_with_native_web(free_port(), vec![PLAIN]);
    assert_no_server(&h, &["start", "--no-watch", "--no-refresh"]);
    assert!(!h.data.join("day/web-token.json").exists());
    assert!(!h.data.join("day/web.json").exists());
}

/// `start` over a running server with an expired token renews it and keeps
/// the server. This process holds the port, so `lsof` names it.
#[test]
fn start_renews_an_expired_token_and_keeps_the_server() {
    strict(NOW);
    let port = fake_web();
    let mut h = home("rust28j-web", port, tracked(port));
    with_env(&mut h, "PATH", "/usr/bin:/bin:/usr/sbin");
    let file = h.data.join("day/web-token.json");
    std::fs::write(&file, TOKEN.replace("2026-11-29", "2026-01-01")).unwrap();
    // A renewal needs a server that could start.
    server::named_front_here(&mut h);
    let child = children_only(&h);
    with_env(&mut h, "CAREERBREW_NATIVE_PYTHON", child.to_str().unwrap());
    // The tracked server is the one of this build: the named front.
    let (_, front) = h
        .env
        .iter()
        .rfind(|(k, _)| k == "CAREERBREW_WEB_BIN")
        .unwrap();
    let meta = std::fs::metadata(front).unwrap();
    let changed = meta.modified().unwrap();
    let nanos = changed.duration_since(std::time::UNIX_EPOCH).unwrap();
    let build = format!("{}-{}", meta.len(), nanos.as_nanos());
    let pid = std::process::id();
    let state = format!(
        "{{\"build\": \"{build}\", \"kind\": \"native\", \"pid\": {pid}, \"port\": {port}}}"
    );
    std::fs::write(h.data.join("day/web.json"), &state).unwrap();
    let seen = observe_current(&h, &["start", "--no-watch", "--no-refresh"], &Side::Native);
    assert_eq!(seen.code, Some(0), "{}", seen.stdout);
    let saved = std::fs::read_to_string(&file).unwrap();
    assert!(
        !saved.contains("synthetic_token_0123456789abcdef"),
        "not renewed"
    );
    assert_eq!(
        std::fs::read_to_string(h.data.join("day/web.json")).unwrap(),
        state
    );
}

/// A port another program holds: the native `start` names it, exits 2 and
/// stops nothing. This process holds the port, so `lsof` names it.
#[test]
fn start_names_the_program_that_holds_the_web_port() {
    strict(NOW);
    let held = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = held.local_addr().unwrap().port();
    // A recorded setup: an id and its files must match one.
    let mut h = home("rust28j-dead-web", port, vec![PLAIN]);
    server::named_front_here(&mut h);
    with_env(&mut h, "PATH", "/usr/bin:/bin:/usr/sbin");
    let mut cmd = Command::new(BIN);
    cmd.args(["start", "--no-watch", "--no-refresh"]);
    base(&mut cmd, &h);
    let out = cmd
        .env("CAREERBREW_NATIVE_PYTHON", children_only(&h))
        .output()
        .unwrap();
    let said = String::from_utf8(out.stdout).unwrap();
    assert_eq!(out.status.code(), Some(2), "{said}");
    let want = format!(
        "pid {} uses it and is not a careerbrew server",
        std::process::id()
    );
    assert!(said.contains(&want), "{said}");
    let errors = telemetry_wire::properties(&h.data, "cli.error", &want);
    let last = errors.last().unwrap();
    assert_eq!(last["command"], "start");
    assert_eq!(last["error"], "runtimeerror");
    assert!(!h.data.join("day/web.json").exists());
}

/// Two starts on a home with no token: the second waits for `day/web.lock`, so
/// one token is made. The test holds the lock until both starts wait for it.
#[test]
fn two_starts_at_once_make_one_token() {
    strict(NOW);
    let port = free_port();
    let mut h = home("rust28j-dead-web", port, vec![PLAIN]);
    server::named_front_here(&mut h);
    with_env(&mut h, "PATH", "/usr/bin:/bin:/usr/sbin");
    std::fs::create_dir_all(h.data.join("day")).unwrap();
    let lock = h.data.join("day/web.lock");
    let held = std::fs::File::create(&lock).unwrap();
    held.lock().unwrap();
    let _stop = Stop(&h, port);
    let mut starts: Vec<_> = (0..2)
        .map(|_| {
            let mut cmd = Command::new(BIN);
            cmd.args(["start", "--no-watch", "--no-refresh"]);
            base(&mut cmd, &h);
            cmd.env("CAREERBREW_NATIVE_PYTHON", children_only(&h))
                .stdout(std::process::Stdio::piped())
                .spawn()
                .unwrap()
        })
        .collect();
    // Linux and macOS keep it in different folders.
    let lsof = ["/usr/bin/lsof", "/usr/sbin/lsof"]
        .into_iter()
        .find(|path| std::path::Path::new(path).exists())
        .expect("lsof");
    let waits = |pid: u32| {
        Command::new(lsof)
            .args(["-a", "-p", &pid.to_string()])
            .arg(&lock)
            .output()
            .unwrap()
            .status
            .success()
    };
    // A start that refuses never waits, so stop at its exit or after 60 s.
    let deadline = std::time::Instant::now() + Duration::from_secs(60);
    while std::time::Instant::now() < deadline {
        if starts.iter().all(|start| waits(start.id()))
            || starts.iter_mut().any(|s| s.try_wait().unwrap().is_some())
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(starts.iter_mut().all(|s| s.try_wait().unwrap().is_none()));
    assert!(!h.data.join("day/web-token.json").exists());
    drop(held);
    for start in starts {
        let out = start.wait_with_output().unwrap();
        let said = String::from_utf8_lossy(&out.stdout);
        assert_eq!(out.status.code(), Some(0), "{said}");
    }
    let events = std::fs::read_to_string(h.data.join("logs/events.jsonl")).unwrap();
    assert_eq!(events.matches("\"web.token\"").count(), 1, "{events}");
}

/// A web file with no token beside it: `start` settles the token and starts,
/// as `open` does, with nothing to delete first.
#[test]
fn start_settles_a_missing_token_like_open() {
    strict(NOW);
    for state in [
        r#"{"token":"synthetic_old_token_0123456789abcdef"}"#,
        r#"{"pid":999999,"port":1}"#,
    ] {
        let port = free_port();
        let mut h = home("rust28j-dead-web", port, vec![PLAIN]);
        server::named_front_here(&mut h);
        with_env(&mut h, "PATH", "/usr/bin:/bin:/usr/sbin");
        std::fs::create_dir_all(h.data.join("day")).unwrap();
        std::fs::write(h.data.join("day/web.json"), state).unwrap();
        let _stop = Stop(&h, port);
        let mut cmd = Command::new(BIN);
        cmd.args(["start", "--no-watch", "--no-refresh"]);
        base(&mut cmd, &h);
        let out = cmd
            .env("CAREERBREW_NATIVE_PYTHON", children_only(&h))
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stdout);
        assert_eq!(out.status.code(), Some(0), "{state}: {said}");
        assert!(h.data.join("day/web-token.json").exists(), "{state}");
        let saved = std::fs::read_to_string(h.data.join("day/web.json")).unwrap();
        assert!(!saved.contains("\"token\""), "{state}: {saved}");
    }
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
        &["--no-refresh"][..],
        &["--no-web", "--no-refresh"][..],
    ] {
        let saved = oracle::answer(&oracle::next_case(), oracle::start(&h, args), || {
            let want = observe_locked(&h, args, &Side::Python);
            assert_eq!(want.code, Some(0));
            assert_eq!(observe_locked(&h, args, &Side::Console), want);
            serde_json::json!([args, oracle::result(&want)])
        });
        assert_eq!(saved[0], serde_json::json!(args));
        let direct = observe_locked(&h, args, &Side::Native);
        assert_eq!(oracle::result(&direct), saved[1]);
    }
}

/// A stale tracked server and no server to start: each `start` says the fix.
#[test]
fn start_says_the_fix_when_it_cannot_serve() {
    strict(NOW);
    let port = free_port();
    let mut stale = home(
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
    // A start refuses only when the server it must start cannot run.
    with_env(
        &mut stale,
        "CAREERBREW_WEB_BIN",
        "/nonexistent/web-component",
    );
    for args in [
        &["start"][..],
        &["start", "--no-watch"],
        &["start", "--no-refresh"],
        &["start", "--no-watch", "--no-refresh"],
    ] {
        assert_no_server(&stale, args);
    }
}

/// Stops what one start left running: the watcher (`day watch off`) and the
/// tracked web app, and waits until the port is free.
fn stop_all(h: &Home, port: u16) {
    if oracle::recording() {
        let _ = python(h, &["day", "watch", "off"])
            .env("CAREERBREW_NATIVE", "off")
            .output();
    } else if let Ok(pid) = watcher_pid(&h.data).parse::<u32>() {
        if pid > 1 {
            let _ = Command::new("/bin/kill").arg(pid.to_string()).output();
        }
    }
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

/// The launcher rejects every command except the two expected children.
fn children_only(h: &Home) -> PathBuf {
    server::launcher(h)
}

fn hide(text: &str, names: &[&str]) -> String {
    let mut out = String::new();
    for line in text.lines() {
        let at = names.iter().find_map(|name| {
            line.find(&format!("\"{name}\": "))
                .map(|at| at + name.len() + 4)
        });
        match at {
            Some(cut) => {
                out.push_str(&line[..cut]);
                out.push_str("<hidden>");
                if line.ends_with(',') {
                    out.push(',');
                }
            }
            None => out.push_str(line),
        }
        out.push('\n');
    }
    out
}

/// The files the start itself writes, as compared: the run pages and the
/// day log and plan (size and content digest), the web token and
/// `day/web.json` with the token and the pid hidden, and `day/watch.json`'s
/// state and pid (the watcher loop adds its own fields at its own pace).
fn start_files(h: &Home) -> Vec<String> {
    let data = &h.data;
    let mut files = Vec::new();
    walk_with(data, data, &mut files, &h.aliases);
    files.sort();
    let mut out: Vec<String> = files
        .into_iter()
        .filter(|line| {
            line.starts_with("out/reports/")
                || line.starts_with("day/log-")
                || line.starts_with("day/plan-")
        })
        .collect();
    for rel in ["day/web-token.json", "day/web.json"] {
        let text = std::fs::read_to_string(data.join(rel)).unwrap_or_default();
        if text.starts_with("gAAAAA") || text.starts_with("CBV1\n") {
            out.push(format!("{rel}: sealed"));
        } else {
            // The recorded Python side predates the saved server kind (#1499),
            // and the build is this program's own (#2011).
            let text = text
                .split_inclusive('\n')
                .filter(|line| !line.trim_start().starts_with("\"build\":"))
                .collect::<String>()
                .replace("\"kind\": \"python\",\n  ", "")
                .replace("\"kind\": \"native\",\n  ", "");
            out.push(format!("{rel}: {}", hide(&text, &["pid", "token"])));
        }
    }
    let watch = std::fs::read_to_string(data.join("day/watch.json")).unwrap_or_default();
    out.push(format!(
        "day/watch.json: state on {}, pid {}",
        watch.contains("\"state\": \"on\""),
        !watcher_pid(data).is_empty()
    ));
    out
}

/// Exit code, stdout, run summary, event rows and files of one start.
type StartRun = (Option<i32>, String, String, Vec<String>, Vec<String>);

/// One full `start --no-refresh` in a new home: stdout, exit code, the run
/// summary, the event rows only the start writes (the watcher and server
/// children write theirs at their own pace) and the files it writes.
fn first_start(h: &Home, side: &Side) -> StartRun {
    restore(h);
    let args = ["start", "--no-refresh"];
    let out = match side {
        Side::Native => {
            let mut cmd = Command::new(BIN);
            cmd.args(args);
            base(&mut cmd, h);
            cmd.env("CAREERBREW_NATIVE_PYTHON", children_only(h))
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
        start_files(h),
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
/// (Python children by design), and print and record the same run. The
/// native side's Python runs only those two children (`children_only`),
/// so a hand-over of the start itself would fail here.
#[test]
fn start_starts_the_watcher_and_the_web_app_like_python() {
    strict(NOW);
    let port = free_port();
    let mut h = home("rust28j-first", port, vec![PLAIN]);
    server::named_front_here(&mut h);
    let saved = oracle::answer("first-start", oracle::start(&h, &["start"]), || {
        let _stop = Stop(&h, port);
        let text = serde_json::to_string(&first_start(&h, &Side::Python)).unwrap();
        serde_json::json!(portable(text, &h.aliases))
    });
    let want: StartRun = serde_json::from_str(
        &saved
            .as_str()
            .unwrap()
            .replace("<home>", h.home.to_str().unwrap())
            .replace("<root>", h._dir.path().to_str().unwrap())
            .replace("<port>", &port.to_string()),
    )
    .unwrap();
    assert_eq!(want.0, Some(0), "python: {}", want.1);
    let _stop = Stop(&h, port);
    let got = first_start(&h, &Side::Native);
    assert_eq!(got.0, want.0, "exit code");
    assert_eq!(got.1, want.1, "stdout");
    assert_eq!(got.2, want.2, "run summary");
    assert_eq!(got.3, want.3, "event rows");
    assert_eq!(got.4, want.4, "files the start writes");
    assert!(!watcher_pid(&h.data).is_empty(), "a recorded watcher");
    let shown = Command::new("/bin/ps")
        .args(["-o", "command=", "-p", &watcher_pid(&h.data)])
        .output()
        .unwrap();
    let shown = String::from_utf8(shown.stdout).unwrap();
    assert!(shown.contains("__day-watch"), "the native loop: {shown}");
    assert!(
        std::net::TcpStream::connect(("127.0.0.1", port)).is_ok(),
        "the started server answers"
    );
}

/// A started server that exits at once: both sides write the first token,
/// print Python's `error: the web app did not start ...` line, exit 2,
/// write one `cli.error` row and clear `day/web.json`. A `sitecustomize`
/// on `PYTHONPATH` ends only the `-m careerbrew serve` child, on both
/// sides. The native side's Python runs only the start's children.
#[test]
fn start_names_a_web_app_that_did_not_start_like_python() {
    strict(NOW);
    let port = free_port();
    let mut h = home("rust28j-dead-web", port, vec![PLAIN]);
    server::named_front_here(&mut h);
    let args = ["start", "--no-watch", "--no-refresh"];
    with_env(&mut h, "STEP_FAIL_WEB", "yes");
    let dead_inputs = oracle::start(&h, &args);
    if oracle::recording() {
        let site = h._dir.path().join("site");
        std::fs::create_dir_all(&site).unwrap();
        std::fs::write(
        site.join("sitecustomize.py"),
        "import os\nimport sys\n\nif sys.orig_argv[1:4] == [\"-m\", \"careerbrew\", \"serve\"]:\n    os._exit(3)\n",
    )
    .unwrap();
        with_env(&mut h, "PYTHONPATH", &site.display().to_string());
    }
    let run = |side: &Side| {
        restore(&h);
        let out = match side {
            Side::Native => {
                let mut cmd = Command::new(BIN);
                cmd.args(args);
                base(&mut cmd, &h);
                cmd.env("CAREERBREW_NATIVE_PYTHON", children_only(&h))
                    .output()
                    .unwrap()
            }
            _ => python(&h, &args)
                .env("CAREERBREW_NATIVE", "off")
                .output()
                .unwrap(),
        };
        let mut files = Vec::new();
        walk_with(&h.data, &h.data, &mut files, &h.aliases);
        files.sort();
        // The token is random on each run: only its name is compared.
        let files: Vec<String> = files
            .into_iter()
            .map(|line| {
                if line.starts_with("day/web-token.json ") {
                    "day/web-token.json".to_owned()
                } else {
                    line
                }
            })
            .collect();
        let events: Vec<String> = std::fs::read_to_string(h.data.join("logs/events.jsonl"))
            .unwrap_or_default()
            .lines()
            .map(normalize)
            .collect();
        (
            out.status.code(),
            String::from_utf8(out.stdout).unwrap(),
            files,
            events,
        )
    };
    let saved = oracle::answer("dead-server", dead_inputs, || {
        serde_json::json!(portable(
            serde_json::to_string(&run(&Side::Python)).unwrap(),
            &h.aliases
        ))
    });
    let want: (Option<i32>, String, Vec<String>, Vec<String>) = serde_json::from_str(
        &saved
            .as_str()
            .unwrap()
            .replace("<home>", h.home.to_str().unwrap())
            .replace("<root>", h._dir.path().to_str().unwrap())
            .replace("<port>", &port.to_string()),
    )
    .unwrap();
    assert_eq!(want.0, Some(2), "python: {}", want.1);
    assert!(
        want.1
            .starts_with("error: the web app did not start on port "),
        "python: {}",
        want.1
    );
    let got = run(&Side::Native);
    assert_eq!(got.0, want.0, "exit code");
    assert_eq!(got.1, want.1, "stdout");
    assert_eq!(got.2, want.2, "files");
    assert_eq!(got.3, want.3, "event rows");
}

/// On a terminal the native start prints the sign-in link, then the two
/// report lines. It asks the telemetry question as Python does.
#[test]
fn start_on_a_terminal_prints_the_sign_in_link() {
    strict(NOW);
    let port = fake_web();
    let mut h = home("rust28j-web", port, tracked(port));
    let args = ["start", "--no-watch", "--no-refresh"];
    let served = native_terminal(&h, &args);
    assert_eq!(served.code, Some(0), "{served:?}");
    let lines: Vec<&str> = served.stdout.lines().collect();
    assert_eq!(
        lines[0],
        "web app: http://127.0.0.1:<port>/#token=synthetic_token_0123456789abcdef"
    );
    assert!(lines[1].starts_with("page: "), "{served:?}");
    assert!(lines[2].starts_with("start: ok: "), "{served:?}");
    with_env(&mut h, "DO_NOT_TRACK", "0");
    with_env(&mut h, "CAREERBREW_POSTHOG_KEY", "phc_synthetic0000");
    // The question waits for an answer, so one is typed ahead.
    let asked = native_terminal_typed(&h, &args, "n\n");
    assert_eq!(asked.code, Some(0), "{asked:?}");
    let question = "share anonymous usage counts?";
    assert!(asked.stdout.contains(question), "{asked:?}");
    assert!(asked.stdout.contains("Telemetry is off."), "{asked:?}");
}
