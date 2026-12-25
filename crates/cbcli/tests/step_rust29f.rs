//! rust-29f native start with the refresh (`careerbrew start`, which runs
//! `watch.run_cycle`): parity with the Python CLI in synthetic homes.
//!
//! The masked comparison is in common/refresh.rs.
mod common;
// Refresh supplies its own comparison for clock and usage fields.
#[allow(dead_code)]
#[path = "common/oracle.rs"]
mod oracle;
#[allow(dead_code)]
#[path = "common/refresh.rs"]
mod refresh;

use common::*;
use refresh::*;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::time::Duration;

const NOW: &str = "2026-11-30T09:00:00";
const PLAIN: (&str, &str) = (".plaintext", "");
const ARGS: &[&str] = &["start", "--no-watch", "--no-web"];
const TOKEN: &str =
    "{\n  \"created\": \"2026-11-29T07:00:00+00:00\",\n  \"token\": \"synthetic_token_0123456789abcdef\"\n}";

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
    // The rebuild drops a stored open question that is no longer a
    // candidate, as `inbox._merge` does, so that start is served.
    same(&question, ARGS, false, "stale open question");
}

const USED_TASKS: (&str, &str) = (
    "work/tasks.yaml",
    "tasks:\n- id: t1\n  title: Ship the parser cleanup\n  status: open\n  due: '2026-11-27'\n  estimate_h: 2\n  source: user\n- id: t2\n  title: Synthetic follow-up\n  status: open\n  source: user\n",
);
const USED_QUESTION: (&str, &str) = (
    "day/inbox.json",
    "{\"items\": [{\"id\": \"q1\", \"type\": \"question\", \"kind\": \"competency\", \"text\": \"Synthetic?\", \"status\": \"open\"}]}",
);
const USED_GOALS: (&str, &str) = (
    "goals.yaml",
    "goals:\n- id: g1\n  title: Synthetic goal\n  status: active\n",
);

/// A home in daily use: the refresh is the watcher's work turn and the page
/// lists the overdue task and the open inbox items.
#[test]
fn a_start_in_a_used_home_is_like_python() {
    strict(NOW);
    for (id, files) in [
        ("rust29f-used-tasks", &[PLAIN, USED_TASKS][..]),
        (
            "rust29f-used-question",
            &[PLAIN, USED_TASKS, USED_QUESTION][..],
        ),
        ("rust29f-used-goals", &[PLAIN, USED_GOALS][..]),
    ] {
        let h = home(
            Setup {
                id,
                cli: &[&["init"]],
                files,
            },
            false,
        );
        same(&h, ARGS, false, id);
    }
    // The second start of the day: the log and the cursors are there.
    let again = home(
        Setup {
            id: "rust29f-used-again",
            cli: &[&["init"], ARGS],
            files: &[PLAIN, USED_TASKS],
        },
        false,
    );
    same(&again, ARGS, false, "used again");
}

/// Without the refresh the page lists the same items, with no Python.
#[test]
fn a_start_in_a_used_home_with_no_refresh_is_like_python() {
    strict(NOW);
    let h = home(
        Setup {
            id: "rust29f-used-no-refresh",
            cli: &[&["init"]],
            files: &[PLAIN, USED_TASKS, USED_QUESTION],
        },
        false,
    );
    let args = &["start", "--no-watch", "--no-web", "--no-refresh"];
    oracle::assert_same(&h, args, true, "used no refresh");
}

/// A broken or old state file stops the start with its fix, before any
/// write, with no Python in the home.
/// The `work/` folder `init` makes: a start creates it, empty, when it is
/// missing, also before it stops.
fn with_work_folder(h: &Home) {
    let snap = h.home.parent().unwrap().with_file_name("snap");
    for root in [h.data.clone(), snap.join("data")] {
        std::fs::create_dir_all(root.join("work")).unwrap();
    }
}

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
            "No web server can start here",
        ),
        (
            "rust29f-state-tracked",
            "day/web.json",
            r#"{"pid":999999,"port":1}"#,
            &["start", "--no-watch"][..],
            "No web server can start here",
        ),
        (
            "rust29f-state-watch",
            "day/watch.json",
            "[1]",
            &["start", "--no-web"][..],
            "delete day/watch.json",
        ),
    ] {
        let mut h = oracle::prepare_setup(&Setup {
            id,
            cli: &[],
            files: files(rel, text),
        });
        with_env(&mut h, "CAREERBREW_NATIVE_PYTHON", "/nonexistent/python");
        // A named server: an unbuilt web app would skip the web step.
        with_env(&mut h, "CAREERBREW_WEB_BIN", "/nonexistent/web-component");
        with_work_folder(&h);
        stopped(&h, args, want);
    }
    for (id, rel, want) in PATHS {
        let mut h = oracle::prepare_setup(&Setup {
            id,
            cli: &[],
            files: &[PLAIN],
        });
        with_env(&mut h, "CAREERBREW_NATIVE_PYTHON", "/nonexistent/python");
        let snap = h.home.parent().unwrap().with_file_name("snap");
        for root in [h.data.clone(), snap.join("data")] {
            std::fs::create_dir_all(root.join(rel)).unwrap();
        }
        with_work_folder(&h);
        stopped(&h, &["start", "--no-web"], want);
    }
}

/// Node.js is optional. With no built web app the start says so and does the
/// rest, and a token file it cannot read still stops it with the file's name.
#[test]
fn a_start_with_no_built_web_app_does_the_rest() {
    strict(NOW);
    let unbuilt = |id, files| {
        let mut h = oracle::prepare_setup(&Setup {
            id,
            cli: &[],
            files,
        });
        // An empty folder stands for a checkout with no built web app.
        let dist = h.home.join("no-web-dist");
        std::fs::create_dir_all(&dist).unwrap();
        with_env(&mut h, "CAREERBREW_WEB_DIST", dist.to_str().unwrap());
        h
    };
    let start = |h: &Home| {
        let got = observe(h, &["start", "--no-watch"], &Side::Native);
        assert_eq!(got.code, Some(0), "{got:?}");
        assert!(got.stdout.contains("it is not built"), "{}", got.stdout);
        assert!(got.stdout.contains("start: ok"), "{}", got.stdout);
        got.stdout
    };
    let h = unbuilt("rust29f-state-unbuilt", &[PLAIN]);
    let said = start(&h);
    assert!(!said.contains("cannot be read"), "{said}");
    assert!(!h.data.join("day/web.json").exists());
    // A broken web file is named, and the rest still runs.
    let said = start(&unbuilt(
        "rust29f-state-unbuilt-token",
        &[PLAIN, ("day/web-token.json", "{")],
    ));
    assert!(said.contains("day/web-token.json cannot be read"), "{said}");
    let said = start(&unbuilt(
        "rust29f-state-unbuilt-web",
        &[PLAIN, ("day/web.json", "{")],
    ));
    assert!(said.contains("delete day/web.json"), "{said}");
    // A named server cannot leave the web step out.
    let mut broken = oracle::prepare_setup(&Setup {
        id: "rust29f-state-token",
        cli: &[],
        files: &[PLAIN, ("day/web-token.json", "{")],
    });
    with_env(
        &mut broken,
        "CAREERBREW_WEB_BIN",
        "/nonexistent/web-component",
    );
    with_work_folder(&broken);
    let args = &["start", "--no-watch"];
    assert_stopped_unwritten(&broken, args, "cut token");
    let got = observe(&broken, args, &Side::Native);
    assert!(
        got.stdout.contains("day/web-token.json cannot be read"),
        "{}",
        got.stdout
    );
}

/// A watcher state lock that cannot be written is named.
#[test]
fn a_start_over_a_read_only_state_lock_names_it() {
    use std::os::unix::fs::PermissionsExt;
    strict(NOW);
    let h = oracle::prepare_setup(&Setup {
        id: "rust29f-state-readonly",
        cli: &[],
        files: &[PLAIN, ("day/watch.state.lock", "")],
    });
    let snap = h.home.parent().unwrap().with_file_name("snap");
    for root in [h.data.clone(), snap.join("data")] {
        let lock = root.join("day/watch.state.lock");
        std::fs::set_permissions(lock, std::fs::Permissions::from_mode(0o400)).unwrap();
    }
    with_work_folder(&h);
    let args = &["start", "--no-web"];
    assert_stopped_unwritten(&h, args, "read-only lock");
    let got = observe(&h, args, &Side::Native);
    assert!(
        got.stdout
            .contains("day/watch.state.lock cannot be written"),
        "{}",
        got.stdout
    );
}
