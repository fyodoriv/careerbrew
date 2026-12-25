//! rust-29f native start with the refresh (`careerbrew start`, which runs
//! `watch.run_cycle`): parity with the Python CLI in synthetic homes.
//!
//! The refresh stamps its cursors and stats with the wall clock and the
//! process's CPU time, so those values are masked on both sides: each `at`, `last_good`,
//! `cpu_ms`, `rss_mb` and `cpu_history` in `day/watch.json` and
//! `day/cursors.json` (a sealed copy is compared by name only), and
//! `cpu_ms` and `rss_mb` in the `day.cycle` row. A masked number keeps its
//! form (an integer stays `0`, a float becomes `0.0`), so the serialized
//! type is still compared. Everything else must match byte for byte. The native side has no Python (`CAREERBREW_NATIVE_PYTHON`
//! names a missing file).
mod common;
// Refresh supplies its own comparison for clock and usage fields.
#[allow(dead_code)]
#[path = "common/oracle.rs"]
mod oracle;
use oracle::prepare_setup;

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
    if notify {
        // Select the same notification backend on Linux and macOS.
        // The inbox pop-up invokes osascript separately on macOS.
        fake_tools(&mut h, &[("terminal-notifier", "exit 1")]);
    } else {
        with_env(&mut h, "CAREERBREW_NOTIFY", "off");
    }
    h
}

/// A number masked to zero in its own form: `0` for an integer, `0.0` for
/// a float; anything else is kept.
fn mask_number(item: &mut serde_json::Value) {
    if item.is_f64() {
        *item = serde_json::Value::from(0.0);
    } else if item.is_i64() || item.is_u64() {
        *item = serde_json::Value::from(0);
    }
}

/// Sets every clock and usage value in a JSON tree to a fixed one.
fn mask_json(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::Object(map) => {
            for (name, item) in map.iter_mut() {
                match name.as_str() {
                    "at" => *item = serde_json::Value::String("<at>".into()),
                    "last_good" => {
                        chrono::NaiveDateTime::parse_from_str(
                            item.as_str().unwrap(),
                            "%Y-%m-%dT%H:%M:%S",
                        )
                        .unwrap();
                        *item = serde_json::Value::String("<last_good>".into());
                    }
                    "cpu_ms" | "rss_mb" => mask_number(item),
                    "cpu_history" => {
                        if let serde_json::Value::Array(list) = item {
                            list.iter_mut().for_each(mask_number);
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
    walk_with(&h.data, &h.data, &mut files, &h.aliases);
    let receipt = "osascript-argv.txt";
    let path = h.home.join(receipt);
    if path.exists() {
        files.push(file_line(receipt, &std::fs::read(path).unwrap()));
    }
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

/// An event row with the cycle's usage values masked: `*` for an integer,
/// `*.*` for a float, so the serialized form is still compared.
fn mask_event(row: &str) -> String {
    if !row.contains("day.cycle") {
        return row.to_owned();
    }
    row.split(';')
        .map(|part| {
            if part.starts_with("cpu_ms\"") || part.starts_with("rss_mb\"") {
                let (name, value) = part.split_once(':').unwrap();
                let form = if value.contains(['.', 'e', 'E']) {
                    "*.*"
                } else {
                    "*"
                };
                format!("{name}: {form}")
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
        stdout: portable(String::from_utf8(output.stdout).unwrap(), &h.aliases),
        files: masked_files(h),
        events,
    }
}

/// Python, native and the console script give the same masked result, and
/// the native binary serves the run itself.
fn same(h: &Home, args: &[&str], locked: bool, label: &str) {
    let start = oracle::start_with(h, args, |name, text| {
        if !matches!(name, "day/watch.json" | "day/cursors.json") {
            return text;
        }
        let mut value = serde_json::from_str(&text).unwrap();
        mask_json(&mut value);
        value.to_string()
    });
    let mut want = oracle::answer(
        &format!("refresh/{label}"),
        serde_json::json!([start, locked]),
        || {
            let expected = run(h, args, &Side::Python, locked);
            let console = run(h, args, &Side::Console, locked);
            assert_eq!(
                console, expected,
                "{label}: {args:?} via the console script"
            );
            serde_json::json!({"args":args,"locked":locked,"python":oracle::result(&expected)})
        },
    );
    assert_eq!(want["args"], serde_json::json!(args));
    assert_eq!(want["locked"], locked);
    let direct = run(h, args, &Side::Native, locked);
    assert_eq!(direct.code, Some(0), "{label}: {}", direct.stdout);
    assert!(
        direct.events.iter().any(|e| e.contains("day.cycle")),
        "{label}: no cycle"
    );
    if label == "notice" {
        let files = want["python"]["files"].as_array_mut().unwrap();
        let receipt =
            |v: &serde_json::Value| v.as_str().unwrap().starts_with("osascript-argv.txt ");
        assert!(
            files.iter().any(receipt),
            "record the notification on macOS"
        );
        if !cfg!(target_os = "macos") {
            files.retain(|line| !receipt(line));
        }
    }
    assert_eq!(
        oracle::result(&direct),
        want["python"],
        "{label}: {args:?} natively"
    );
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
    same(&h, &ARGS[1..], false, "root refresh only");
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

/// Move all six cursors past their refresh interval without changing
/// whether the synthetic home is sealed.
fn age_cursors(h: &Home) {
    use careerbrew_vault::canon::{insert, Canon};
    let keys = |create| {
        careerbrew_vault::synthetic::key_for_data(&h.data, std::path::Path::new(&h.key), create)
    };
    let store =
        careerbrew_vault::store::Store::new(&h.data, !h.data.join(".plaintext").exists(), &keys);
    let path = h.data.join("day/cursors.json");
    let mut value = store.read_json(&path, Canon::Null, false).unwrap();
    let Canon::Map(cursors) = &mut value else {
        panic!("missing cursors")
    };
    assert_eq!(cursors.len(), 6);
    // Cursors have no offset. Age them in the same zone as the child
    // processes so a host east of UTC cannot put them in the future.
    let old = (chrono::Utc::now() - chrono::Duration::hours(2))
        .format("%Y-%m-%dT%H:%M:%S")
        .to_string();
    for (_, cursor) in cursors {
        let Canon::Map(fields) = cursor else {
            panic!("invalid cursor")
        };
        insert(fields, Canon::Str("at".into()), Canon::Str(old.clone()));
    }
    store.write_json(&path, &value).unwrap();
    let _ = std::fs::remove_file(h.data.join("logs/events.jsonl"));
    let live = h.home.parent().unwrap();
    let snap = live.with_file_name("snap");
    std::fs::remove_dir_all(&snap).unwrap();
    copy_tree(live, &snap);
}

/// A second start the same day after the gap: every stored cursor is
/// parsed and old enough, so every throttled source runs again, and the
/// change snapshot is found unchanged (not written).
#[test]
fn a_start_after_the_gap_runs_every_source_like_python() {
    strict(NOW);
    for (id, files) in [
        ("rust29f-aged-plain", &[PLAIN][..]),
        ("rust29f-aged-sealed", &[][..]),
    ] {
        let h = home(
            Setup {
                id,
                cli: &[ARGS],
                files,
            },
            false,
        );
        age_cursors(&h);
        let want = run(&h, ARGS, &Side::Native, false);
        for source in ["work.feed.pull", "work.collect"] {
            assert!(
                want.events.iter().any(|e| e.contains(source)),
                "{id}: {source} did not run again: {:?}",
                want.events
            );
        }
        same(&h, ARGS, false, id);
    }
}

/// Keep the receipt in the restored test home. A new file in the data
/// folder would make the post-refresh scan reject the fixture.
const FAKE_OSASCRIPT: &str = "printf '%s\\n' \"$@\" >> \"$HOME/osascript-argv.txt\"";

/// A first start with notifications on: the inbox notice writes
/// `last_inbox` and (on macOS) runs `osascript` once with the same argv.
#[test]
fn a_first_start_pops_up_the_inbox_notice_like_python() {
    strict(NOW);
    let mut h = home(
        Setup {
            id: "rust29f-notice",
            cli: &[],
            files: &[PLAIN],
        },
        true,
    );
    fake_tools(&mut h, &[("osascript", FAKE_OSASCRIPT)]);
    let want = run(&h, ARGS, &Side::Native, false);
    let popped = want
        .files
        .iter()
        .any(|line| line.starts_with("osascript-argv.txt "));
    assert_eq!(popped, cfg!(target_os = "macos"), "{:?}", want.files);
    same(&h, ARGS, false, "notice");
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
    let mut h = home(
        Setup {
            id: "rust29f-usual",
            cli,
            files,
        },
        false,
    );
    h.aliases.push((port.to_string(), "<port>"));
    same(&h, &["start"], true, "usual");
    same(&h, &["start", "--no-web"], true, "usual no web");
    same(&h, &["--no-web"], true, "root no web");
    same(&h, &["--no-watch"], true, "root no watch");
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

/// A broken or old state file stops the start with its fix, before any
/// write, with no Python in the home.
#[test]
fn a_start_over_a_broken_state_file_says_the_fix() {
    strict(NOW);
    const PATHS: [(&str, &str, &str); 2] = [
        ("rust29f-state-loop", "day/watch.loop.lock", "is a folder"),
        ("rust29f-state-log", "logs/watcher.log", "is a folder"),
    ];
    let files = |rel: &'static str, text: &'static str| -> &'static [(&str, &str)] {
        Box::leak(vec![PLAIN, (rel, text)].into_boxed_slice())
    };
    let stopped = |h: &Home, args: &[&str], want: &str| {
        assert_stopped_unwritten(h, args, want);
        let got = observe(h, args, &Side::Native);
        assert!(got.stdout.contains(want), "{}", got.stdout);
    };
    for (id, rel, text, args, want) in [
        (
            "rust29f-state-adopt",
            "day/web.json",
            r#"{"token":"synthetic-old-token-0123456789"}"#,
            &["start", "--no-watch"][..],
            "delete day/web.json",
        ),
        (
            "rust29f-state-tracked",
            "day/web.json",
            r#"{"pid":999999,"port":1}"#,
            &["start", "--no-watch"][..],
            "delete day/web.json",
        ),
        (
            "rust29f-state-watch",
            "day/watch.json",
            "[1]",
            &["start", "--no-web"][..],
            "delete day/watch.json",
        ),
    ] {
        let mut h = prepare_setup(&Setup {
            id,
            cli: &[&["init"]],
            files: files(rel, text),
        });
        with_env(&mut h, "CAREERBREW_NATIVE_PYTHON", "/nonexistent/python");
        // A named server: an unbuilt web app would skip the web step.
        with_env(&mut h, "CAREERBREW_WEB_BIN", "/nonexistent/web-component");
        stopped(&h, args, want);
    }
    for (id, rel, want) in PATHS {
        let mut h = prepare_setup(&Setup {
            id,
            cli: &[&["init"]],
            files: &[PLAIN],
        });
        with_env(&mut h, "CAREERBREW_NATIVE_PYTHON", "/nonexistent/python");
        let snap = h.home.parent().unwrap().with_file_name("snap");
        for root in [h.data.clone(), snap.join("data")] {
            std::fs::create_dir_all(root.join(rel)).unwrap();
        }
        stopped(&h, &["start", "--no-web"], want);
    }
}

/// Node.js is optional. With no built web app the start says so and does the
/// rest, and a token file it cannot read still stops it with the file's name.
#[test]
fn a_start_with_no_built_web_app_does_the_rest() {
    strict(NOW);
    if repo().join("web/dist/index.html").is_file() {
        return;
    }
    let h = prepare_setup(&Setup {
        id: "rust29f-state-unbuilt",
        cli: &[&["init"]],
        files: &[PLAIN],
    });
    let got = observe(&h, &["start", "--no-watch"], &Side::Native);
    assert_eq!(got.code, Some(0), "{got:?}");
    assert!(got.stdout.contains("it is not built"), "{}", got.stdout);
    assert!(got.stdout.contains("start: ok"), "{}", got.stdout);
    assert!(!h.data.join("day/web.json").exists());
    let mut broken = prepare_setup(&Setup {
        id: "rust29f-state-token",
        cli: &[&["init"]],
        files: &[PLAIN, ("day/web-token.json", "{")],
    });
    with_env(
        &mut broken,
        "CAREERBREW_WEB_BIN",
        "/nonexistent/web-component",
    );
    let args = &["start", "--no-watch"];
    assert_stopped_unwritten(&broken, args, "cut token");
    let got = observe(&broken, args, &Side::Native);
    assert!(
        got.stdout.contains("day/web-token.json cannot be read"),
        "{}",
        got.stdout
    );
}
