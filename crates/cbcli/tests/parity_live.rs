//! Cases that no recording can hold, checked on the native binary (#2247):
//! two writers at once, and a day log behind a link whose key is missing.
mod common;
#[path = "common/linked_day.rs"]
mod linked_day;

use common::*;

#[test]
fn concurrent_first_grades_keep_both_cards_and_rows() {
    use serde_json::Value;
    use std::fs;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    let mut home = prepare_setup(&Setup {
        id: "grade-pair",
        cli: &[],
        files: &[(".plaintext", ""), ("settings.yaml", "timezone: Etc/UTC\n")],
    });
    home.env
        .push(("CAREERBREW_NOW".into(), "2026-11-20T09:00:00+00:00".into()));
    let dir = home.data.join("tutor");
    let items = ["arrays-two-pointers-1", "hashmap-counting-1"];
    let spawn = |item: &str| {
        let mut cmd = Command::new(BIN);
        base(&mut cmd, &home);
        cmd.args(["drill", "answer", item, "--met", "clarify"]);
        cmd.stdout(Stdio::null()).spawn().unwrap()
    };
    let read = |name| fs::read_to_string(dir.join(name)).unwrap();
    let rows = |name| {
        read(name)
            .lines()
            .map(|row| serde_json::from_str::<Value>(row).unwrap())
            .collect::<Vec<_>>()
    };
    // On hosted Linux, wait for the kernel to report that a writer has
    // reached the lock. No assumption about process startup speed.
    #[cfg(target_os = "linux")]
    let waiting = |pid: u32| {
        fs::read_to_string("/proc/locks")
            .unwrap()
            .lines()
            .any(|line| {
                let mut fields = line.split_whitespace().skip(1);
                fields.next() == Some("->")
                    && fields.next() == Some("FLOCK")
                    && fields.nth(2).and_then(|value| value.parse::<u32>().ok()) == Some(pid)
            })
    };
    for same_card in [false, true] {
        for trial in 0..if same_card { 1 } else { 10 } {
            restore(&home);
            let deadline = Instant::now() + Duration::from_secs(30);
            // Queue two first grades against the same empty schedule. For
            // different cards, stop the first writer at the final append.
            let pause = (trial == 0).then(|| {
                if same_card {
                    careerbrew_vault::lock::acquire_parent(&dir.join("cards.json")).unwrap()
                } else {
                    careerbrew_vault::lock::acquire_exact(&careerbrew_vault::lock::lock_path(
                        &dir.join("readiness.jsonl"),
                    ))
                    .unwrap()
                }
            });
            let mut first = spawn(items[0]);
            let mut second = same_card.then(|| spawn(items[0]));
            let mut held = true;
            if let Some(pause) = pause {
                loop {
                    #[cfg(target_os = "linux")]
                    let ready = waiting(first.id())
                        && second.as_ref().is_none_or(|child| waiting(child.id()));
                    #[cfg(not(target_os = "linux"))]
                    let ready = same_card
                        || dir
                            .join("attempts.jsonl")
                            .metadata()
                            .is_ok_and(|m| m.len() > 0);
                    if ready {
                        break;
                    }
                    if Instant::now() >= deadline || first.try_wait().unwrap().is_some() {
                        for child in std::iter::once(&mut first).chain(second.iter_mut()) {
                            let _ = child.kill();
                            let _ = child.wait();
                        }
                        panic!("grade did not reach the expected lock");
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
                if !same_card {
                    held = rows("attempts.jsonl").len() == 1
                        && !dir.join("readiness.jsonl").exists()
                        && matches!(
                            fs::File::open(&dir).unwrap().try_lock(),
                            Err(fs::TryLockError::WouldBlock)
                        );
                }
                drop(pause);
            }
            let mut children = [first, second.unwrap_or_else(|| spawn(items[1]))];
            while children
                .iter_mut()
                .any(|child| child.try_wait().unwrap().is_none())
            {
                if Instant::now() >= deadline {
                    for child in &mut children {
                        let _ = child.kill();
                        let _ = child.wait();
                    }
                    panic!("grade writers stalled, same card {same_card} trial {trial}");
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            let mut codes = children.map(|mut child| child.wait().unwrap().code().unwrap());
            codes.sort();
            if same_card {
                // The second writer grades the card the first one saved.
                assert_eq!(codes, [0, 0], "trial {trial}");
                let cards: Value = serde_json::from_str(&read("cards.json")).unwrap();
                assert_eq!(cards.as_object().unwrap().len(), 1);
                assert!(cards[items[0]].is_object());
                assert_eq!(rows("attempts.jsonl").len(), 2);
                assert_eq!(rows("readiness.jsonl").len(), 2);
                continue;
            }
            assert_eq!(codes, [0, 0], "trial {trial}");
            assert!(held, "grade released the schedule early");
            let cards: Value = serde_json::from_str(&read("cards.json")).unwrap();
            assert_eq!(cards.as_object().unwrap().len(), 2);
            let attempts = rows("attempts.jsonl");
            assert_eq!(attempts.len(), 2);
            for item in items {
                assert!(cards[item].is_object());
                assert!(attempts.iter().any(|row| row["item"] == item));
            }
            let readiness = rows("readiness.jsonl");
            assert_eq!(readiness.len(), 2);
            assert!(readiness.iter().all(|row| row["readiness"].is_number()));
        }
    }
}

#[test]
fn day_readers_never_create_a_key_for_a_linked_log() {
    use std::{fs, path::Path};
    for (link_log, args) in [
        (
            false,
            &["day", "results", "--date", "2026-11-20", "--show"][..],
        ),
        (
            true,
            &["day", "results", "--date", "2026-11-20", "--show"][..],
        ),
        (false, &["day", "watch", "status"][..]),
    ] {
        let disk = tempfile::tempdir().unwrap();
        let mut home = linked_day::linked_home(disk.path(), false, link_log);
        with_env(&mut home, "CAREERBREW_NATIVE_PYTHON", "/nonexistent/python");
        let log = disk.path().join("results/2026-11-20.jsonl");
        let before = fs::read(&log).unwrap();
        let seen = common::native_terminal(&home, args);
        assert!(!Path::new(&home.key).exists(), "{args:?} created a key");
        assert_eq!(seen.code, Some(2), "{args:?}: {seen:?}");
        assert!(seen.stdout.contains("restore"), "{args:?}: {seen:?}");
        assert!(!seen.stdout.contains("Synthetic"));
        assert!(fs::read(&log).unwrap() == before);

        // The original key reads the same log, and no home key appears.
        let original = disk.path().join("original.key");
        with_env(&mut home, "CAREERBREW_KEY_FILE", original.to_str().unwrap());
        let seen = common::native_terminal(&home, args);
        assert_eq!(seen.code, Some(0), "{args:?}: {seen:?}");
        let expected = if args[1] == "watch" {
            "today: pr=2"
        } else {
            "Synthetic one"
        };
        assert!(seen.stdout.contains(expected), "{args:?}: {seen:?}");
        assert!(!Path::new(&home.key).exists(), "{args:?} created a key");
        assert!(fs::read(&log).unwrap() == before);
    }
}

/// A console hand-over must apply the same ticket policy as a native search.
#[test]
fn inbox_handover_skips_denied_jira_before_the_token() {
    use std::fs;
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let connector = format!(
        "connectors:\n- {{kind: jira, base_url: 'http://{}', token: 'op://synthetic/item/field'}}\n",
        listener.local_addr().unwrap()
    );
    let mut h = prepare_setup(&Setup {
        id: "inbox-denied-handover",
        cli: &[],
        files: Box::leak(Box::new([
            (".plaintext", ""),
            (
                "work/connectors.yaml",
                Box::leak(connector.into_boxed_str()),
            ),
            (
                "plugins.lock.json",
                r#"{"plugins":{"demo":{"name":"demo","version":"1","origin":"plugin:demo"}}}"#,
            ),
            (
                "plugins/demo/careerbrew-plugin.yaml",
                "name: demo\nversion: '1'\npolicy:\n  allowed_connectors: [github]\n",
            ),
        ])),
    });
    fake_tools(&mut h, &[
        ("op", "touch \"$HOME/token-read\"; echo synthetic"),
        ("handover", "CAREERBREW_NATIVE_REPO=\"$HOME\" \"$STEP_BIN\" \"$@\"; code=$?; echo \"$code\" > \"$HOME/native-exit\"; exit \"$code\""),
    ]);
    with_env(&mut h, "STEP_BIN", BIN);
    h.console_bin = h._dir.path().join("fake-bin/handover");
    let got = observe(&h, &["day", "inbox"], &Side::Console);
    assert_eq!(
        fs::read_to_string(h.home.join("native-exit"))
            .unwrap()
            .trim(),
        "64"
    );
    assert_eq!(got.code, Some(0), "{got:?}");
    assert!(!h.home.join("token-read").exists());
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    assert!(!fs::read_to_string(h.data.join("day/inbox.json"))
        .unwrap()
        .contains("new-task"));
}
