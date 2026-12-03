//! rust-29f native start with the refresh (`careerbrew start`, which runs
//! `watch.run_cycle`): parity with the Python CLI in synthetic homes.
//!
//! The refresh stamps its cursors and stats with the wall clock and the
//! process's CPU time, so those values are masked on both sides: each `at`,
//! `cpu_ms`, `rss_mb` and `cpu_history` in `day/watch.json` and
//! `day/cursors.json` (a sealed copy is compared by name only), and
//! `cpu_ms` and `rss_mb` in the `day.cycle` row. Everything else must match
//! byte for byte. The native side has no Python (`CAREERBREW_NATIVE_PYTHON`
//! names a missing file).
mod common;

use common::*;
use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::process::Command;
use std::time::Duration;

const NOW: &str = "2026-11-30T09:00:00";
const PLAIN: (&str, &str) = (".plaintext", "");
const ARGS: &[&str] = &["start", "--no-watch", "--no-web"];
const TOKEN: &str =
    "{\n  \"created\": \"2026-11-29T07:00:00+00:00\",\n  \"token\": \"synthetic_token_0123456789abcdef\"\n}";

fn leak(text: String) -> &'static str {
    Box::leak(text.into_boxed_str())
}

/// A home for `setup`, with no Python on the native side and, unless
/// `notify` is set, `CAREERBREW_NOTIFY=off` (no pop-up on any side).
fn home(setup: Setup, notify: bool) -> Home {
    let mut h = prepare_setup(&setup);
    with_env(&mut h, "CAREERBREW_NATIVE_PYTHON", "/nonexistent/python");
    if !notify {
        with_env(&mut h, "CAREERBREW_NOTIFY", "off");
    }
    h
}

/// Sets every clock and usage value in a JSON tree to a fixed one.
fn mask_json(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::Object(map) => {
            for (name, item) in map.iter_mut() {
                match name.as_str() {
                    "at" => *item = serde_json::Value::String("<at>".into()),
                    "cpu_ms" | "rss_mb" => *item = serde_json::Value::from(0),
                    "cpu_history" => {
                        if let serde_json::Value::Array(list) = item {
                            for n in list.iter_mut() {
                                *n = serde_json::Value::from(0);
                            }
                        }
                    }
                    _ => mask_json(item),
                }
            }
        }
        serde_json::Value::Array(list) => list.iter_mut().for_each(mask_json),
        _ => {}
    }
}

/// The data-root files with the refresh's clock files masked.
fn masked_files(h: &Home) -> Vec<String> {
    let mut files = Vec::new();
    walk(&h.data, &h.data, &mut files);
    for line in files.iter_mut() {
        for rel in ["day/watch.json", "day/cursors.json"] {
            if !line.starts_with(&format!("{rel} ")) {
                continue;
            }
            let bytes = std::fs::read(h.data.join(rel)).unwrap();
            *line = if bytes.starts_with(b"gAAAAA") || bytes.starts_with(b"CBV1\n") {
                format!("{rel} sealed")
            } else {
                let mut value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
                mask_json(&mut value);
                format!("{rel} {value}")
            };
        }
    }
    files.sort();
    files
}

/// An event row with the cycle's usage values masked.
fn mask_event(row: &str) -> String {
    if !row.contains("day.cycle") {
        return row.to_owned();
    }
    row.split(';')
        .map(|part| {
            if part.starts_with("cpu_ms\"") || part.starts_with("rss_mb\"") {
                format!("{}: *", part.split(':').next().unwrap())
            } else {
                part.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join(";")
}

/// One run, with `day/watch.lock` held by this test process when `locked`
/// (to `watch.running()` a watcher is running), then masked.
fn run(h: &Home, args: &[&str], side: &Side, locked: bool) -> Observed {
    restore(h);
    let lock = locked.then(|| {
        let day = h.data.join("day");
        std::fs::create_dir_all(&day).unwrap();
        let lock = OpenOptions::new()
            .create(true)
            .append(true)
            .open(day.join("watch.lock"))
            .unwrap();
        lock.lock().unwrap();
        lock
    });
    let output = match side {
        Side::Python => python(h, args)
            .env("CAREERBREW_NATIVE", "off")
            .output()
            .unwrap(),
        Side::Console => python(h, args)
            .env("CAREERBREW_NATIVE_BIN", BIN)
            .output()
            .unwrap(),
        Side::Native => {
            let mut cmd = Command::new(BIN);
            cmd.args(args);
            base(&mut cmd, h);
            cmd.output().unwrap()
        }
    };
    if let Some(lock) = lock {
        lock.unlock().unwrap();
    }
    let events = std::fs::read_to_string(h.data.join("logs/events.jsonl"))
        .unwrap_or_default()
        .lines()
        .map(|row| mask_event(&normalize(row)))
        .collect();
    Observed {
        code: output.status.code(),
        stdout: String::from_utf8(output.stdout).unwrap(),
        files: masked_files(h),
        events,
    }
}

/// Python, native and the console script give the same masked result, and
/// the native binary serves the run itself.
fn same(h: &Home, args: &[&str], locked: bool, label: &str) {
    let want = run(h, args, &Side::Python, locked);
    assert_eq!(want.code, Some(0), "{label}: {}", want.stdout);
    assert!(
        want.events.iter().any(|e| e.contains("day.cycle")),
        "{label}: no cycle in {:?}",
        want.events
    );
    let direct = run(h, args, &Side::Native, locked);
    assert_eq!(direct, want, "{label}: {args:?} natively");
    let console = run(h, args, &Side::Console, locked);
    assert_eq!(console, want, "{label}: {args:?} via the console script");
}

/// The first start in an empty data folder: `init`, every source, the
/// rebuild with the goal proposal for the top gap, the page that lists it.
#[test]
fn a_first_start_refreshes_like_python() {
    strict(NOW);
    let h = home(
        Setup {
            id: "rust29f-plain",
            cli: &[],
            files: &[PLAIN],
        },
        false,
    );
    same(&h, ARGS, false, "first plain");
}

/// The same first start in a sealed data folder (the default).
#[test]
fn a_first_sealed_start_refreshes_like_python() {
    strict(NOW);
    let h = home(
        Setup {
            id: "rust29f-sealed",
            cli: &[],
            files: &[],
        },
        false,
    );
    same(&h, ARGS, false, "first sealed");
}

/// A second start minutes later: the throttle skips the feed, calendar,
/// mail and changes sources, today's log is kept (no rebuild), and the
/// stored goal proposal is still on the page. Notifications stay on: the
/// backend is named in `notify.check`, and nothing pops up.
#[test]
fn a_second_start_skips_the_throttled_sources_like_python() {
    strict(NOW);
    for (id, files) in [
        ("rust29f-again-plain", &[PLAIN][..]),
        ("rust29f-again-sealed", &[][..]),
    ] {
        let h = home(
            Setup {
                id,
                cli: &[ARGS],
                files,
            },
            true,
        );
        same(&h, ARGS, false, id);
    }
}

/// A start whose log is gone rebuilds again: the stored goal proposal is
/// updated in place, and the inbox notice is not repeated.
#[test]
fn a_start_with_no_log_rebuilds_like_python() {
    strict(NOW);
    let h = home(
        Setup {
            id: "rust29f-rebuild",
            cli: &[ARGS],
            files: &[PLAIN],
        },
        false,
    );
    std::fs::remove_file(h.data.join("day/log-2026-11-30.md")).unwrap();
    let snap = h.home.parent().unwrap().with_file_name("snap");
    std::fs::remove_file(snap.join("data/day/log-2026-11-30.md")).unwrap();
    same(&h, ARGS, false, "rebuild");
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

/// The usual plain `careerbrew`: a watcher that holds its lock (it gets
/// `state: on`) and a tracked web app that answers, then the refresh.
#[test]
fn the_usual_start_wakes_the_watcher_and_refreshes_like_python() {
    strict(NOW);
    let port = fake_web();
    let set: &'static [&'static str] =
        Box::leak(vec!["config", "set", "serve_port", leak(port.to_string())].into_boxed_slice());
    let cli: &'static [&'static [&'static str]] =
        Box::leak(vec![&["init"][..], set].into_boxed_slice());
    let files: &'static [(&'static str, &'static str)] = Box::leak(
        vec![
            PLAIN,
            ("day/web-token.json", TOKEN),
            (
                "day/web.json",
                leak(format!("{{\n  \"pid\": 1,\n  \"port\": {port}\n}}")),
            ),
        ]
        .into_boxed_slice(),
    );
    let h = home(
        Setup {
            id: "rust29f-usual",
            cli,
            files,
        },
        false,
    );
    same(&h, &["start"], true, "usual");
    same(&h, &["start", "--no-web"], true, "usual no web");
}

/// Python runs the rest: a rebuild with a task list, and a stored open
/// question that no rebuild drops (`--no-refresh`).
#[test]
fn a_refresh_it_cannot_match_goes_to_python() {
    strict(NOW);
    let tasks = home(
        Setup {
            id: "rust29f-tasks",
            cli: &[&["init"]],
            files: &[
                PLAIN,
                (
                    "work/tasks.yaml",
                    "tasks:\n- id: t1\n  title: Synthetic task\n  status: open\n",
                ),
            ],
        },
        false,
    );
    assert_refused(&tasks, ARGS, "rebuild with tasks");
    let question = home(
        Setup {
            id: "rust29f-question",
            cli: &[&["init"]],
            files: &[
                PLAIN,
                (
                    "day/inbox.json",
                    "{\"items\": [{\"id\": \"q1\", \"type\": \"question\", \"kind\": \"competency\", \"text\": \"Synthetic?\", \"status\": \"open\"}]}",
                ),
            ],
        },
        false,
    );
    assert_refused(
        &question,
        &["start", "--no-watch", "--no-web", "--no-refresh"],
        "open question, no refresh",
    );
    // The rebuild drops a stored open question that is no longer a
    // candidate, as `inbox._merge` does, so that start is served.
    same(&question, ARGS, false, "stale open question");
}
