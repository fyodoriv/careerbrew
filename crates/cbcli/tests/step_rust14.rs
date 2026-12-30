// Named exception to clippy.toml: a test checks that a written stamp is strict RFC 3339 (#2095).
#![allow(clippy::disallowed_methods)]
//! rust-14 native handlers against recorded Python answers: `work live stop`,
//! `notify list`, `notify status`, `notify act`, `work session list` and the
//! argument error of `work session end`, in synthetic homes (`common`).
mod common;
#[path = "common/oracle.rs"]
mod oracle;
#[path = "common/terminal.rs"]
mod terminal;

use common::*;
use oracle::{answer, assert_same, compare_live, control, next_case, observed, result, start};
use serde_json::json;
use terminal::{assert_same_tty, observe_tty};

/// The inbox fingerprint of Python: a digest of the file's device, inode, size,
/// times and bytes. No two runs share it, so a record holds `<fingerprint>`.
fn inbox_fingerprint(reply: &std::path::Path) -> String {
    use std::os::unix::fs::MetadataExt;
    let meta = std::fs::metadata(reply).unwrap();
    let nanos = |seconds: i64, rest: i64| seconds * 1_000_000_000 + rest;
    let stamp = format!(
        "[{}, {}, {}, {}, {}]",
        meta.dev(),
        meta.ino(),
        meta.size(),
        nanos(meta.mtime(), meta.mtime_nsec()),
        nanos(meta.ctime(), meta.ctime_nsec()),
    );
    careerbrew_day::sha256_hex(&(stamp + &std::fs::read_to_string(reply).unwrap()))
}

/// The live state and cycle that a run saved, with the fingerprint checked and
/// masked.
fn saved_live(home: &Home, reply: &std::path::Path) -> serde_json::Value {
    let fingerprint = inbox_fingerprint(reply);
    let read = |name: &str| std::fs::read_to_string(home.data.join(name)).unwrap();
    let state = read("work/live/state.json");
    check_fingerprints(&state, &fingerprint);
    let parsed = |text: String| -> serde_json::Value {
        serde_json::from_str(&text.replace(&fingerprint, "<fingerprint>")).unwrap()
    };
    let mut state = parsed(state);
    // Intentional difference (#3242): the native state also records the history
    // files it last read. The history tests below check that record.
    state.as_object_mut().unwrap().remove("history");
    json!({"state": state, "cycle": parsed(read("work/live/cycles.jsonl"))})
}

fn check_fingerprints(state: &str, fingerprint: &str) {
    let state: serde_json::Value = serde_json::from_str(state).unwrap();
    for field in ["seen", "validated"] {
        assert_eq!(state[field]["chat"]["fingerprint"], fingerprint, "{field}");
    }
}

/// A run's answer without the digests of the two files that hold the fingerprint.
fn without_live_digests(mut out: Observed) -> serde_json::Value {
    for row in &mut out.files {
        if row.starts_with("work/live/state.json ") || row.starts_with("work/live/cycles.jsonl ") {
            row.truncate(row.rfind(' ').unwrap());
        }
    }
    result(&out)
}

/// The recorded setup with the `PATH` of a replay: `cat`, `dirname` and `git`.
/// No system notifier is on it, so macOS and Linux answer the same.
fn prepare_setup(setup: &Setup) -> Home {
    let mut home = oracle::prepare_setup(setup);
    let tools = home._dir.path().join("few-tools");
    std::fs::create_dir(&tools).unwrap();
    for tool in ["cat", "dirname", "git"] {
        let found = home
            .path
            .split(':')
            .map(|dir| std::path::Path::new(dir).join(tool))
            .find(|file| file.is_file())
            .unwrap();
        std::os::unix::fs::symlink(found, tools.join(tool)).unwrap();
    }
    home.path = tools.display().to_string();
    home
}

/// A source file at a fixed path: a saved source identity holds the path, so a
/// random one would not replay. Its modification time is the fetch time.
fn fixed_reply(home: &mut Home, name: &str, text: &str) -> tempfile::TempPath {
    use std::io::Write;
    // Create exclusively and remove the fixture when this test ends.
    let mut file = tempfile::Builder::new()
        .prefix(&format!("careerbrew-rust14-{name}"))
        .rand_bytes(0)
        .suffix(".json")
        .tempfile_in("/tmp")
        .unwrap();
    file.write_all(text.as_bytes()).unwrap();
    let fetched = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_795_165_140);
    file.as_file()
        .set_times(std::fs::FileTimes::new().set_modified(fetched))
        .unwrap();
    let path = file.into_temp_path();
    home.oracle_inputs.push(path.to_path_buf());
    path
}

const LIVE_STOP: &str = "work.live.stop";

/// A profile that is not a mapping: Python's `say` cannot read its terms
/// and stops, so the native handler refuses.
const ODD_PROFILE: (&str, &str) = ("profile.yaml", "- one\n- two\n");

/// Terms that match the words these commands print.
const SAY_TERMS: (&str, &str) = (
    "sensitive-terms.txt",
    "careerbrew\nnotifications\nsuggested\nlive feed\nsession\nunread\nsynth\ncycle\nrequired\nsnoozed\nhandoff\nstopped\n",
);
const NOTIFY_LIST: &str = "notify.list";

const RUNNING: &str = "{\"cursors\": {\"chat\": \"c-7\"}, \"cycles\": 3, \"running\": true}\n";
const STOPPED: &str = "{\"cursors\": {}, \"cycles\": 2, \"running\": false, \"stopped_at\": \"2026-11-19T17:00:00Z\"}\n";

/// Five stored notifications: an open suggestion seen twice, a snoozed one,
/// one whose suggestion was decided, a direct message (closed: no feed holds
/// its ask) and a dismissed one.
const NOTIFICATIONS: &str = r#"{"items": [
 {"id": "n-0001", "key": "suggestion:in-1", "kind": "suggestion", "sub": "goal", "source": "inbox", "headline": "a new goal is suggested", "why": "your top gap has no upcoming goal", "next": "approve it in Today", "priority": 3, "priority_why": "", "item": "in-1", "refs": ["in-1"], "count": 2, "at": "2026-11-20T08:30:00+00:00", "status": "new", "popup": null, "created_at": "2026-11-20T08:30:00+00:00", "updated_at": "2026-11-20T08:40:00+00:00", "acted_at": "", "snooze_until": "", "resolved": ""},
 {"id": "n-0002", "key": "suggestion:in-3", "kind": "suggestion", "sub": "agent-task", "source": "inbox", "headline": "an agent proposes a task", "why": "it is never planned until you accept it", "next": "accept it in Today", "priority": 3, "priority_why": "", "item": "in-3", "refs": ["in-3"], "count": 1, "at": "2026-11-20T07:00:00+00:00", "status": "snoozed", "popup": "sent", "created_at": "2026-11-20T07:00:00+00:00", "updated_at": "2026-11-20T07:10:00+00:00", "acted_at": "2026-11-20T07:10:00+00:00", "snooze_until": "2026-11-20T10:10:00+00:00", "resolved": ""},
 {"id": "n-0003", "key": "suggestion:in-2", "kind": "suggestion", "sub": "new-task", "source": "inbox", "headline": "a ticket assigned to you has no task", "why": "no plan includes work that is assigned to you", "next": "accept it in Today", "priority": 3, "priority_why": "", "item": "in-2", "refs": ["in-2"], "count": 1, "at": "2026-11-20T06:00:00+00:00", "status": "read", "popup": null, "created_at": "2026-11-20T06:00:00+00:00", "updated_at": "2026-11-20T06:00:00+00:00", "acted_at": "", "snooze_until": "", "resolved": ""},
 {"id": "n-0004", "key": "chat:dm-1", "kind": "dm", "sub": "", "source": "chat", "headline": "a direct message asks you", "why": "it was sent to you directly", "next": "reply in chat", "priority": 4, "priority_why": "", "item": "", "refs": ["f-1"], "count": 1, "at": "2026-11-20T08:00:00+00:00", "status": "new", "popup": null, "created_at": "2026-11-20T08:00:00+00:00", "updated_at": "2026-11-20T08:00:00+00:00", "acted_at": "", "snooze_until": "", "resolved": ""},
 {"id": "n-0005", "key": "chat:dm-2", "kind": "dm", "sub": "", "source": "chat", "headline": "a direct message asks you", "why": "it was sent to you directly", "next": "reply in chat", "priority": 4, "priority_why": "", "item": "", "refs": ["f-2"], "count": 1, "at": "2026-11-19T08:00:00+00:00", "status": "dismissed", "popup": null, "created_at": "2026-11-19T08:00:00+00:00", "updated_at": "2026-11-19T09:00:00+00:00", "acted_at": "2026-11-19T09:00:00+00:00", "snooze_until": "", "resolved": "dismissed"}
], "popups": [{"id": "p-1", "at": "2026-11-20T07:00:00+00:00", "launch_state": "launched"}]}
"#;

/// Only closed rows: the dismissed message.
const CLOSED_ONLY: &str = r#"{"items": [
 {"id": "n-0005", "key": "chat:dm-2", "kind": "dm", "sub": "", "source": "chat", "headline": "a direct message asks you", "why": "it was sent to you directly", "next": "reply in chat", "priority": 4, "priority_why": "", "item": "", "refs": ["f-2"], "count": 1, "at": "2026-11-19T08:00:00+00:00", "status": "dismissed", "popup": null, "created_at": "2026-11-19T08:00:00+00:00", "updated_at": "2026-11-19T09:00:00+00:00", "acted_at": "2026-11-19T09:00:00+00:00", "snooze_until": "", "resolved": "dismissed"}
], "popups": []}
"#;

/// A priority Python cannot sort: it crashes, so native must refuse.
const BAD_PRIORITY: &str = r#"{"items": [
 {"id": "n-0009", "key": "chat:dm-9", "kind": "dm", "sub": "", "source": "chat", "headline": "a direct message asks you", "why": "it was sent to you directly", "next": "reply in chat", "priority": "high", "priority_why": "", "item": "", "refs": ["f-9"], "count": 1, "at": "2026-11-20T08:00:00+00:00", "status": "new", "popup": null, "created_at": "", "updated_at": "", "acted_at": "", "snooze_until": "", "resolved": ""}
], "popups": []}
"#;

const INBOX: &str = r#"{"items": [
 {"id": "in-1", "kind": "goal", "status": "open", "text": "Synthetic goal", "data": {"title": "Synthetic goal", "date": "2026-12-01"}},
 {"id": "in-2", "kind": "new-task", "status": "accepted", "text": "Synthetic task", "data": {"title": "Synthetic task"}},
 {"id": "in-3", "kind": "agent-task", "status": "open", "text": "Synthetic agent task", "data": {"task": "t-1"}}
]}
"#;

const FEED_ROW: &str = "{\"at\": \"2026-11-20T08:00:00+00:00\", \"id\": \"f-1\", \"kind\": \"dm\", \"source\": \"chat\", \"title\": \"Synthetic ask\", \"triage\": \"act\"}\n";

const NOTIFY_ON: &[&[&str]] = &[&["config", "set", "notify_events", "true"]];

const LIST_FORMS: &[&[&str]] = &[
    &["notify", "list"],
    &["notify", "list", "--all"],
    &["notify", "list", "--show"],
    &["notify", "list", "--all", "--show"],
];

#[test]
fn work_live_stop_matches_python() {
    strict("2026-11-20T09:00:00");
    let argv = ["work", "live", "stop"];
    for (id, files) in [
        ("live-never-started", &[][..]),
        ("live-running", &[("work/live/state.json", RUNNING)][..]),
        ("live-stopped", &[("work/live/state.json", STOPPED)][..]),
    ] {
        let home = prepare_setup(&Setup {
            id,
            cli: &[],
            files,
        });
        assert_same(&home, &argv, true, &format!("{LIVE_STOP} {id}"));
    }
}

#[test]
fn work_live_stop_refuses_what_it_cannot_copy() {
    strict("2026-11-20T09:00:00");
    let argv = ["work", "live", "stop"];
    for (id, files) in [
        // Python's `say` cannot read this profile's terms.
        (
            "live-redaction",
            &[("work/live/state.json", RUNNING), ODD_PROFILE][..],
        ),
        // A state file Python cannot read: it prints its own error.
        ("live-corrupt", &[("work/live/state.json", "{\n")][..]),
    ] {
        let home = prepare_setup(&Setup {
            id,
            cli: &[],
            files,
        });
        assert!(
            !assert_same(&home, &argv, false, &format!("{LIVE_STOP} {id}")),
            "{id} must refuse"
        );
    }
}

#[test]
fn broken_redaction_inputs_refuse_before_stopping_the_feed() {
    strict("2026-11-20T09:00:00");
    for (file, bytes) in [
        ("sensitive-terms.txt", &[0xff][..]),
        ("profile.yaml", b"sensitive: ["),
    ] {
        let home = prepare_setup(&Setup {
            id: "broken-redaction",
            cli: &[],
            files: &[("work/live/state.json", RUNNING)],
        });
        std::fs::write(home._dir.path().join("snap/data").join(file), bytes).unwrap();
        assert_refused(&home, &["work", "live", "stop"], file);
        assert_eq!(
            std::fs::read_to_string(home.data.join("work/live/state.json")).unwrap(),
            RUNNING,
            "{file}"
        );
    }
}

#[test]
fn notify_list_matches_python() {
    strict("2026-11-20T09:00:00");
    let homes = [
        Setup {
            id: "notify-off-empty",
            cli: &[],
            files: &[],
        },
        Setup {
            id: "notify-on-empty",
            cli: NOTIFY_ON,
            files: &[],
        },
        Setup {
            id: "notify-on-rows",
            cli: NOTIFY_ON,
            files: &[
                ("day/notifications.json", NOTIFICATIONS),
                ("day/inbox.json", INBOX),
            ],
        },
        Setup {
            id: "notify-off-rows",
            cli: &[],
            files: &[
                ("day/notifications.json", NOTIFICATIONS),
                ("day/inbox.json", INBOX),
            ],
        },
        Setup {
            id: "notify-on-closed-only",
            cli: NOTIFY_ON,
            files: &[("day/notifications.json", CLOSED_ONLY)],
        },
        Setup {
            id: "notify-off-closed-only",
            cli: &[],
            files: &[("day/notifications.json", CLOSED_ONLY)],
        },
    ];
    for setup in &homes {
        let home = prepare_setup(setup);
        for argv in LIST_FORMS {
            assert_same(&home, argv, true, &format!("{NOTIFY_LIST} {}", setup.id));
        }
    }
}

#[test]
fn notification_and_session_visibility_match_a_plugin_grant() {
    strict("2026-11-20T09:00:00");
    let home = prepare_setup(&Setup {
        id: "notify-sessions-business",
        cli: &[
            &["config", "set", "notify_events", "true"],
            &["plugin", "add", "tests/fixtures/plugin-1249-business"],
        ],
        files: &[
            ("day/notifications.json", NOTIFICATIONS),
            ("day/inbox.json", INBOX),
            ("work/sessions.json", SESSIONS),
        ],
    });
    for args in LIST_FORMS.iter().chain(LIST_SESSION_FORMS.iter()) {
        assert!(assert_same(&home, args, true, "business reading grant"));
        assert_same_tty(&home, args, "business reading grant in terminal");
    }
    let notify = observe(&home, &["notify", "list", "--show"], &Side::Native);
    assert!(notify.stdout.contains("Synthetic goal"), "{notify:?}");
}

#[test]
fn notify_list_refuses_what_it_cannot_copy() {
    strict("2026-11-20T09:00:00");
    let homes = [
        // A work feed decides which asks are open.
        Setup {
            id: "notify-feed",
            cli: NOTIFY_ON,
            files: &[
                ("day/notifications.json", NOTIFICATIONS),
                ("day/inbox.json", INBOX),
                ("work/feed/events.jsonl", FEED_ROW),
            ],
        },
        Setup {
            id: "notify-redaction",
            cli: &[],
            files: &[("day/notifications.json", NOTIFICATIONS), ODD_PROFILE],
        },
        Setup {
            id: "notify-bad-priority",
            cli: NOTIFY_ON,
            files: &[("day/notifications.json", BAD_PRIORITY)],
        },
        Setup {
            id: "notify-bad-file",
            cli: NOTIFY_ON,
            files: &[("day/notifications.json", "[1, 2]\n")],
        },
    ];
    for setup in &homes {
        let home = prepare_setup(setup);
        let serves_feed = setup.id == "notify-feed";
        let served = assert_same(
            &home,
            &["notify", "list"],
            serves_feed,
            &format!("{NOTIFY_LIST} {}", setup.id),
        );
        assert_eq!(served, serves_feed, "{}", setup.id);
    }
}

/// Negative controls: the comparison sees a real difference between two
/// argv forms and between two homes.
#[test]
fn the_comparison_detects_a_planted_difference() {
    strict("2026-11-20T09:00:00");
    let rows = prepare_setup(&Setup {
        id: "control-rows",
        cli: NOTIFY_ON,
        files: &[
            ("day/notifications.json", NOTIFICATIONS),
            ("day/inbox.json", INBOX),
        ],
    });
    let open = observe(&rows, &["notify", "list"], &Side::Native);
    let every = control(&rows, &["notify", "list", "--all"]);
    assert_ne!(open, every);
    assert!(open.stdout.contains("n-0001 [new] p3"), "{}", open.stdout);
    assert!(!open.stdout.contains("n-0005"), "{}", open.stdout);
    assert!(
        every.stdout.contains("n-0005 [dismissed]"),
        "{}",
        every.stdout
    );
    let running = prepare_setup(&Setup {
        id: "control-running",
        cli: &[],
        files: &[("work/live/state.json", RUNNING)],
    });
    let never = prepare_setup(&Setup {
        id: "control-never",
        cli: &[],
        files: &[],
    });
    let stopped = observe(&running, &["work", "live", "stop"], &Side::Native);
    let idle = control(&never, &["work", "live", "stop"]);
    assert_ne!(stopped, idle);
    assert!(stopped
        .stdout
        .starts_with("live feed stopped after 3 cycle(s)"));
    assert_eq!(idle.stdout, "the live feed was not running\n");
}

// ---------- notify status ----------

const NOTIFY_STATUS: &str = "notify.status";

/// A pop-up stamped without an offset: Python reads it in the local zone,
/// the crate cannot, so native must refuse.
const NAIVE_POPUP: &str = r#"{"items": [], "popups": [{"id": "p-1", "at": "2026-11-20T07:00:00", "launch_state": "launched"}]}
"#;

#[test]
fn notify_status_matches_python() {
    strict("2026-11-20T09:00:00");
    let homes = [
        Setup {
            id: "status-off",
            cli: &[],
            files: &[],
        },
        Setup {
            id: "status-on",
            cli: NOTIFY_ON,
            files: &[],
        },
        Setup {
            id: "status-quiet-now",
            cli: &[
                &["config", "set", "notify_events", "true"],
                &["config", "set", "notify_quiet_hours", "08:00-10:00"],
            ],
            files: &[],
        },
        Setup {
            id: "status-quiet-none",
            cli: &[
                &["config", "set", "notify_quiet_hours", "none"],
                &["config", "set", "notify_daily_cap", "2"],
            ],
            files: &[],
        },
        Setup {
            id: "status-alerter",
            cli: &[&["config", "set", "notify_backend", "alerter"]],
            files: &[],
        },
        Setup {
            id: "status-terminal-notifier",
            cli: &[&["config", "set", "notify_backend", "terminal-notifier"]],
            files: &[],
        },
        Setup {
            id: "status-osascript",
            cli: &[&["config", "set", "notify_backend", "osascript"]],
            files: &[],
        },
        Setup {
            id: "status-rows",
            cli: NOTIFY_ON,
            files: &[
                ("day/notifications.json", NOTIFICATIONS),
                ("day/inbox.json", INBOX),
            ],
        },
    ];
    for setup in &homes {
        let home = prepare_setup(setup);
        assert_same(
            &home,
            &["notify", "status"],
            true,
            &format!("{NOTIFY_STATUS} {}", setup.id),
        );
    }
}

#[test]
fn notify_status_refuses_what_it_cannot_copy() {
    strict("2026-11-20T09:00:00");
    let homes = [
        Setup {
            id: "status-redaction",
            cli: &[],
            files: &[ODD_PROFILE],
        },
        Setup {
            id: "status-naive-popup",
            cli: NOTIFY_ON,
            files: &[("day/notifications.json", NAIVE_POPUP)],
        },
        // Python's `int("lots")` raises: it prints its own error.
        Setup {
            id: "status-bad-cap",
            cli: &[],
            files: &[("settings.yaml", "notify_daily_cap: lots\n")],
        },
        Setup {
            id: "status-bad-file",
            cli: &[],
            files: &[("day/notifications.json", "[1, 2]\n")],
        },
    ];
    for setup in &homes {
        let home = prepare_setup(setup);
        if setup.id == "status-bad-cap" {
            let args = ["notify", "status"];
            let label = format!("{NOTIFY_STATUS} {}", setup.id);
            // Preserve the recorded refusal and its event, but never echo the saved literal.
            let got = oracle::native_stop(&home, &args, &label);
            assert_eq!(got.code, Some(2));
            assert_eq!(got.stdout,"error: notify_daily_cap in settings.yaml must be a whole number (fix: careerbrew config set notify_daily_cap 6)\n");
            assert_eq!(got.events.len(), 1);
            assert!(got.events[0].contains("cli.error") && got.events[0].contains("valueerror"));
            assert_eq!(got.files.len(), 1);
            continue;
        }
        assert!(
            !assert_same(
                &home,
                &["notify", "status"],
                false,
                &format!("{NOTIFY_STATUS} {}", setup.id)
            ),
            "{} must refuse",
            setup.id
        );
    }
}

// ---------- notify act ----------

const NOTIFY_ACT: &str = "notify.act";

const SHORT_SNOOZE: &[&[&str]] = &[
    &["config", "set", "notify_events", "true"],
    &["config", "set", "notify_snooze_minutes", "15"],
];

#[test]
fn notify_act_matches_python() {
    strict("2026-11-20T09:00:00");
    for (id, cli) in [("act-on", NOTIFY_ON), ("act-short-snooze", SHORT_SNOOZE)] {
        let home = prepare_setup(&Setup {
            id,
            cli,
            files: &[
                ("day/notifications.json", NOTIFICATIONS),
                ("day/inbox.json", INBOX),
            ],
        });
        for argv in [
            &["notify", "act", "n-0004", "read"][..],
            &["notify", "act", "n-0004", "snooze"][..],
            &["notify", "act", "n-0004", "dismiss"][..],
            &["notify", "act", "n-0001", "read"][..],
            &["notify", "act", "n-0001", "snooze"][..],
            &["notify", "act", "n-0002", "read"][..],
            &["notify", "act", "n-0002", "snooze"][..],
            &["notify", "act", "n-0005", "read"][..],
        ] {
            assert_same(&home, argv, true, &format!("{NOTIFY_ACT} {id}"));
        }
    }
}

#[test]
fn dismissing_a_goal_notification_matches_python() {
    strict("2026-11-20T09:00:00+00:00");
    let home = prepare_setup(&Setup {
        id: "goal-notification-dismissal",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("day/notifications.json", NOTIFICATIONS),
            (
                "day/inbox.json",
                r#"{"items":[{"id":"in-1","type":"proposal","kind":"goal","status":"open","data":{"title":"Synthetic goal"}}]}"#,
            ),
        ],
    });
    let args = ["notify", "act", "n-0001", "dismiss"];
    let (want, _) = compare_live(&home, &args, true, "dismiss goal notification");
    assert_eq!(want.code, Some(0));
    assert_eq!(
        want.stdout,
        "n-0001: dismissed (the suggestion is decided in the inbox too)\n"
    );
}

#[test]
fn notification_task_actions_change_the_same_records_as_python() {
    strict("2026-11-20T09:00:00+00:00");
    let home = prepare_setup(&Setup {
        id: "notify-task-actions",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("day/notifications.json", NOTIFICATIONS),
            (
                "day/inbox.json",
                r#"{"items":[{"id":"in-2","type":"proposal","kind":"new-task","status":"open","data":{"title":"Synthetic assigned ticket"}},{"id":"in-3","type":"proposal","kind":"agent-task","status":"open","data":{"task":"t1"}}]}"#,
            ),
            (
                "work/tasks.yaml",
                "tasks: [{id: t1, title: Synthetic proposal, status: proposed, source: agent}]\n",
            ),
        ],
    });
    for (id, action, word) in [
        ("n-0002", "accept", "done"),
        ("n-0002", "dismiss", "dismissed"),
        ("n-0003", "accept", "done"),
    ] {
        let args = ["notify", "act", id, action];
        let (want, _) = compare_live(&home, &args, true, "notification task decision");
        assert_eq!(want.code, Some(0), "{want:?}");
        assert_eq!(
            want.stdout,
            format!("{id}: {word} (the suggestion is decided in the inbox too)\n")
        );
    }
}

#[test]
fn accepting_an_already_done_task_notification_matches_python() {
    strict("2026-11-20T09:00:00+00:00");
    let home = prepare_setup(&Setup {
        id: "notify-task-already-done",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("day/notifications.json", NOTIFICATIONS),
            (
                "day/inbox.json",
                r#"{"items":[{"id":"in-2","type":"proposal","kind":"task-done","status":"open","data":{"task":"t1"}}]}"#,
            ),
            (
                "work/tasks.yaml",
                "tasks: [{id: t1, title: Synthetic completed task, status: done}]\n",
            ),
        ],
    });
    let (want, _) = compare_live(
        &home,
        &["notify", "act", "n-0003", "accept"],
        true,
        "accept a suggestion to finish an already done task",
    );
    assert_eq!(want.code, Some(2), "{want:?}");
    assert_eq!(want.stdout, "error: task t1 is already done\n");
}

#[test]
fn accepting_a_project_source_notification_matches_python() {
    strict("2026-11-20T09:00:00+00:00");
    let home = prepare_setup(&Setup {
        id: "notify-project-source",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("day/notifications.json", NOTIFICATIONS),
            (
                "day/inbox.json",
                r#"{"items":[{"id":"in-2","type":"proposal","kind":"source","status":"open","data":{"project":"demo","kind":"url","ref":"https://example.invalid/notes"}}]}"#,
            ),
            (
                "work/projects.yaml",
                "projects:\n  demo:\n    sources: []\n    proposed:\n    - kind: url\n      ref: https://example.invalid/notes\n",
            ),
        ],
    });
    let (want, _) = compare_live(
        &home,
        &["notify", "act", "n-0003", "accept"],
        true,
        "accept a project source from a notification",
    );
    assert_eq!(want.code, Some(0), "{want:?}");
    let project = std::fs::read_to_string(home.data.join("work/projects.yaml")).unwrap();
    assert!(project.contains("checked_at: null"));
    assert!(project.contains("proposed: []"));
}

#[test]
fn accepting_a_feed_rule_notification_preserves_the_owner_rules_like_python() {
    strict("2026-11-20T09:00:00+00:00");
    let home = prepare_setup(&Setup {
        id: "notify-feed-rule",
        cli: &[&["work", "feed", "add", "~/../data/rule-event.jsonl", "--source", "chat"]],
        files: &[
            (".plaintext", ""),
            ("day/notifications.json", NOTIFICATIONS),
            (
                "day/inbox.json",
                r#"{"items":[{"id":"in-2","type":"proposal","kind":"feed-rule","status":"open","data":{"rule":{"name":"read-later","when":{"source":"chat","channel":"synthetic"},"triage":"fyi"}}}]}"#,
            ),
            (
                "rule-event.jsonl",
                concat!(
                    r#"{"id":"ev-1","at":"2026-11-20T08:00:00Z","source":"chat","kind":"dm","channel":"synthetic","title":"Synthetic question","to_me":true}"#,
                    "\n",
                ),
            ),
            (
                "work/feed-rules.yaml",
                "rules:\n  # Keep this existing rule.\n  - name: somewhere-else\n    when:\n      channel: other\n    triage: noise\n",
            ),
        ],
    });
    let check = || {
        let (want, _) = compare_live(
            &home,
            &["notify", "act", "n-0003", "accept"],
            true,
            "accept a feed rule from a notification",
        );
        assert_eq!(want.code, Some(0), "{want:?}");
        let feed = std::fs::read_to_string(home.data.join("work/feed/events.jsonl")).unwrap();
        assert!(feed.contains(r#""triage": "fyi""#), "{feed}");
        std::fs::read_to_string(home.data.join("work/feed-rules.yaml")).unwrap()
    };
    let rules = check();
    assert!(rules.contains("# Keep this existing rule."));
    assert!(rules.find("read-later").unwrap() < rules.find("somewhere-else").unwrap());

    let snap_rule_file = home._dir.path().join("snap/data/work/feed-rules.yaml");
    std::fs::write(&snap_rule_file, "rules: []\n").unwrap();
    let rules = check();
    assert!(!rules.contains("somewhere-else"));

    std::fs::write(
        snap_rule_file,
        "rules: [{triage: noise, name: somewhere-else, when: {channel: other}}]\n",
    )
    .unwrap();
    let rules = check();
    assert!(rules.find("read-later").unwrap() < rules.find("somewhere-else").unwrap());
}

#[test]
fn plugin_task_notification_accepts_a_task_like_python() {
    strict("2026-11-20T09:00:00+00:00");
    let home = prepare_setup(&Setup {
        id: "notify-plugin-task",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("day/notifications.json", NOTIFICATIONS),
            (
                "day/inbox.json",
                r#"{"items":[{"id":"in-2","type":"proposal","kind":"plugin","status":"open","why":"Synthetic reason","data":{"plugin":"demo","task":"Synthetic plugin task","link":"https://example.invalid/task"}}]}"#,
            ),
        ],
    });
    let (want, _) = compare_live(
        &home,
        &["notify", "act", "n-0003", "accept"],
        true,
        "accept an installed plugin task",
    );
    assert_eq!(want.code, Some(0), "{want:?}");
    let tasks = std::fs::read_to_string(home.data.join("work/tasks.yaml")).unwrap();
    assert!(tasks.contains("Synthetic plugin task"));
    assert!(tasks.contains("https://example.invalid/task"));
}

#[test]
fn stale_feed_task_notification_leaves_the_suggestion_open_like_python() {
    strict("2026-11-20T09:00:00+00:00");
    let home = prepare_setup(&Setup {
        id: "notify-stale-feed-task",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("day/notifications.json", NOTIFICATIONS),
            (
                "day/inbox.json",
                r#"{"items":[{"id":"in-2","type":"proposal","kind":"feed-task","status":"open","why":"Synthetic reason","data":{"event":"gone","title":"Synthetic feed task","project":"demo"}}]}"#,
            ),
        ],
    });
    let (want, _) = compare_live(
        &home,
        &["notify", "act", "n-0003", "accept"],
        true,
        "accept a stale feed task",
    );
    assert_eq!(want.code, Some(2), "{want:?}");
    assert!(want
        .stdout
        .contains("feed analysis changed; refresh suggestions before accepting"));
    assert!(!home.data.join("work/tasks.yaml").exists());
}

#[test]
fn notification_for_a_removed_inbox_item_resolves_like_python() {
    strict("2026-11-20T09:00:00+00:00");
    let home = prepare_setup(&Setup {
        id: "notify-removed-inbox-item",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("day/notifications.json", NOTIFICATIONS),
            ("day/inbox.json", r#"{"items":[]}"#),
        ],
    });
    let (want, _) = compare_live(
        &home,
        &["notify", "act", "n-0003", "accept"],
        true,
        "notification whose suggestion is gone",
    );
    assert_eq!(want.code, Some(2), "{want:?}");
    assert!(want
        .stdout
        .contains("the suggestion is already decided in the inbox"));
    let queue: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(home.data.join("day/notifications.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(queue["items"][2]["resolved"], "decided");
}

#[test]
fn invalid_notification_queue_explains_recovery_before_writing() {
    strict("2026-11-20T09:00:00+00:00");
    const QUEUE: &str = r#"{"items":[{"id":"synthetic"}]}"#;
    let home = prepare_setup(&Setup {
        id: "notify-queue-recovery",
        cli: &[],
        files: &[(".plaintext", ""), ("day/notifications.json", QUEUE)],
    });
    restore(&home);
    let mut cmd = std::process::Command::new(BIN);
    cmd.args(["notify", "act", "synthetic", "read"]);
    base(&mut cmd, &home);
    let out = cmd.output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    let error = String::from_utf8(out.stderr).unwrap();
    assert!(error.contains("Restore a readable copy of day/notifications.json from your backup"));
    assert!(!home.data.join("logs/events.jsonl").exists());
    assert!(!home.data.join("day/notifications.lock").exists());
    assert_eq!(
        std::fs::read_to_string(home.data.join("day/notifications.json")).unwrap(),
        QUEUE
    );
}

#[test]
fn accepting_sources_python_rewrites_matches_python() {
    strict("2026-11-20T09:00:00+00:00");
    const DOC: &str = "    - kind: doc\n      ref: https://docs.example.invalid/d/synthetic-plan\n";
    let cases = [
        // Added by hand after the proposal appeared, beside a doc link.
        ("demo", "url", "https://example.invalid/notes", 0),
        // Saved in another form: a channel id, a ticket link, a GitHub link.
        ("demo", "chat", "#C0SYNTH1", 0),
        (
            "demo",
            "tracker",
            "https://tracker.example.invalid/browse/SYN-7",
            0,
        ),
        (
            "demo",
            "repo",
            "https://github.com/synth-owner/synth-repo/tree/main",
            0,
        ),
        (
            "demo",
            "repo",
            "https://github.com/pages/synth/site/index.html",
            0,
        ),
        // The same source in another spelling, a link of another kind, a
        // project that is gone.
        (
            "demo",
            "tracker",
            "https://tracker.example.invalid/browse/SYN-1",
            2,
        ),
        (
            "demo",
            "repo",
            "https://tracker.example.invalid/browse/SYN-9",
            2,
        ),
        ("gone", "url", "https://example.invalid/other", 2),
    ];
    for (project, kind, reference, code) in cases {
        let mut home = prepare_setup(&Setup {
            id: "notify-source-forms",
            cli: &[],
            files: &[
                (".plaintext", ""),
                ("day/notifications.json", NOTIFICATIONS),
            ],
        });
        let data = home._dir.path().join("snap/data");
        std::fs::create_dir_all(data.join("work")).unwrap();
        std::fs::write(
            data.join("day/inbox.json"),
            format!(
                r#"{{"items":[{{"id":"in-2","type":"proposal","kind":"source","status":"open","data":{{"project":"{project}","kind":"{kind}","ref":"{reference}"}}}}]}}"#
            ),
        )
        .unwrap();
        std::fs::write(
            data.join("work/projects.yaml"),
            format!(
                "projects:\n  demo:\n    sources:\n{DOC}    - kind: tracker\n      ref: SYN-1\n    - kind: url\n      ref: https://example.invalid/notes\n    proposed: []\n"
            ),
        )
        .unwrap();
        with_env(&mut home, "CAREERBREW_NOW", "2026-11-20T09:00:00+00:00");
        let (want, _) = compare_live(
            &home,
            &["notify", "act", "n-0003", "accept"],
            true,
            &format!("accept {kind} {reference} for {project}"),
        );
        assert_eq!(want.code, Some(code), "{kind} {reference}: {want:?}");
    }
}

#[test]
fn snoozing_across_a_clock_change_matches_python() {
    strict("2026-11-20T09:00:00+00:00");
    for now in ["2026-11-01T01:30:00", "2027-03-14T01:30:00"] {
        let mut home = prepare_setup(&Setup {
            id: "notify-snooze-clock-change",
            cli: &[],
            files: &[
                (".plaintext", ""),
                ("settings.yaml", "timezone: America/Toronto\n"),
                ("day/notifications.json", NOTIFICATIONS),
                ("day/inbox.json", INBOX),
            ],
        });
        with_env(&mut home, "CAREERBREW_NOW", now);
        let (want, _) = compare_live(
            &home,
            &["notify", "act", "n-0004", "snooze"],
            true,
            &format!("snooze at {now}"),
        );
        assert_eq!(want.code, Some(0), "{want:?}");
    }
}

#[test]
fn notify_act_stops_on_records_no_command_writes() {
    strict("2026-11-20T09:00:00+00:00");
    let home = prepare_setup(&Setup {
        id: "notify-damaged",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("day/notifications.json", NOTIFICATIONS),
            ("day/inbox.json", INBOX),
        ],
    });
    // The fixture's inbox items have no `type`.
    for action in ["accept", "dismiss"] {
        assert_stopped_unwritten(&home, &["notify", "act", "n-0001", action], action);
    }
    assert_stopped_unwritten(&home, &["notify", "act", "n-\u{e9}", "read"], "odd id");
    let settings = prepare_setup(&Setup {
        id: "notify-damaged-settings",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "notify_snooze_minutes: soon\n"),
            ("day/notifications.json", NOTIFICATIONS),
        ],
    });
    assert_stopped_unwritten(
        &settings,
        &["notify", "act", "n-0004", "read"],
        "unreadable notification setting",
    );
}

/// Only a variable that names another version stops an action: the installed
/// version, set by a parent step, is served.
#[test]
fn notify_act_refuses_only_another_event_version() {
    strict("2026-11-20T09:00:00");
    let setup = Setup {
        id: "act-version",
        cli: NOTIFY_ON,
        files: &[
            ("day/notifications.json", NOTIFICATIONS),
            ("day/inbox.json", INBOX),
        ],
    };
    let args = &["notify", "act", "n-9999", "read"];
    let mut same = prepare_setup(&setup);
    with_env(
        &mut same,
        "CAREERBREW_VERSION",
        careerbrew_cli::events::version(),
    );
    assert_same(&same, args, true, "the installed version");
    let mut other = prepare_setup(&setup);
    with_env(&mut other, "CAREERBREW_VERSION", "9.9.9");
    assert_stopped_unwritten(&other, args, "another version");
}

#[test]
fn notify_act_refuses_what_it_cannot_copy() {
    strict("2026-11-20T09:00:00");
    let home = prepare_setup(&Setup {
        id: "act-refuse",
        cli: NOTIFY_ON,
        files: &[
            ("day/notifications.json", NOTIFICATIONS),
            ("day/inbox.json", INBOX),
        ],
    });
    assert_same(
        &home,
        &["notify", "act", "n-9999", "read"],
        true,
        &format!("{NOTIFY_ACT} unknown id"),
    );
    for argv in [
        // Closed rows and ordinary accept errors use the native queue lock;
        // `open` is not a listed action.
        &["notify", "act", "n-0005", "dismiss"][..],
        &["notify", "act", "n-0004", "accept"][..],
        &["notify", "act", "n-0004", "open"][..],
    ] {
        assert_same(&home, argv, true, &format!("{NOTIFY_ACT} refuse"));
    }
    let redaction = prepare_setup(&Setup {
        id: "act-redaction",
        cli: &[],
        files: &[("day/notifications.json", NOTIFICATIONS), ODD_PROFILE],
    });
    assert!(!assert_same(
        &redaction,
        &["notify", "act", "n-0004", "read"],
        false,
        &format!("{NOTIFY_ACT} redaction")
    ));
}

// ---------- work session list and end ----------

const SESSION_LIST: &str = "work.session.list";
const SESSION_END: &str = "work.session.end";

/// One open session as fixed facts: a session that setup opens holds its
/// write time, so no recording of it can be replayed.
const OPEN_SESSION: &str = r#"{"sessions": [
 {"id": "sess-1", "project": "synth-proj", "day": "2026-11-20", "started": "2026-11-20T08:00:00+00:00", "ended": "", "handoff": "", "handoff_link": "", "handoff_id": ""}
]}
"#;

/// Sessions of every state: one ended past `agent_keep_days`, one ended
/// within it, one from yesterday with a stale handoff, two live ones (one
/// with a fresh handoff), and claims that hold, expired, or belong to an
/// ended session.
const SESSIONS: &str = r#"{"sessions": [
 {"id": "sess-old", "project": "synth-a", "day": "2026-11-01", "started": "2026-11-01T09:00:00+00:00", "ended": "2026-11-01T17:00:00+00:00", "handoff": "old status", "handoff_link": "", "handoff_id": ""},
 {"id": "sess-review", "project": "synth-review", "day": "2026-11-20", "started": "2026-11-20T09:00:00+00:00", "ended": "", "handoff": "ready for review", "pr_state": "ready"},
 {"pr_state": "merged", "id": "sess-done", "project": "synth-b", "day": "2026-11-18", "started": "2026-11-18T09:00:00+00:00", "ended": "2026-11-18T17:00:00+00:00", "handoff": "done status", "handoff_link": "", "handoff_id": ""},
 {"id": "sess-stale", "project": "synth-c", "day": "2026-11-19", "started": "2026-11-19T09:00:00+00:00", "ended": "", "handoff": "yesterday status", "handoff_link": "", "handoff_id": "", "wrap_requested_at": "2026-11-19T17:00:00+00:00", "handoff_at": "2026-11-19T16:00:00+00:00"},
 {"id": "sess-live", "project": "synth-d", "day": "2026-11-20", "started": "2026-11-20T08:00:00+00:00", "ended": "", "handoff": "", "handoff_link": "", "handoff_id": ""},
 {"id": "sess-fresh", "project": "synth-e", "day": "2026-11-20", "started": "2026-11-20T08:30:00+00:00", "ended": "", "handoff": "fresh status", "handoff_link": "", "handoff_id": "", "wrap_requested_at": "2026-11-20T08:40:00+00:00", "handoff_at": "2026-11-20T08:50:00+00:00"}
], "claims": [
 {"resource": "thread:t-1", "session": "sess-live", "at": "2026-11-20T08:00:00+00:00", "until": "2026-11-21T23:00:00+00:00"},
 {"resource": "thread:t-2", "session": "sess-live", "at": "2026-11-18T07:00:00+00:00", "until": "2026-11-18T07:30:00+00:00"},
 {"resource": "draft:d-1", "session": "sess-done", "at": "2026-11-18T08:00:00+00:00", "until": "2026-11-21T23:00:00+00:00"}
]}
"#;

const NAIVE_STARTED: &str = r#"{"sessions": [
 {"id": "sess-x", "project": "synth-x", "day": "2026-11-20", "started": "2026-11-20T08:00:00", "ended": ""}
], "claims": []}
"#;

const AGENT_ROW: &str = "{\"agent\": \"synth-agent\", \"at\": \"2026-11-20T08:00:00+00:00\", \"run\": \"sess-live\", \"status\": \"running\", \"title\": \"Synthetic run\"}\n";

const LIST_SESSION_FORMS: &[&[&str]] = &[
    &["work", "session", "list"],
    &["work", "session", "list", "--all"],
    &["work", "session", "list", "--json"],
    &["work", "session", "list", "--all", "--json"],
];

#[test]
fn work_session_list_matches_python() {
    strict("2026-11-20T09:00:00");
    let homes = [
        Setup {
            id: "sessions-none",
            cli: &[],
            files: &[],
        },
        Setup {
            id: "sessions-opened",
            cli: &[],
            files: &[("work/sessions.json", OPEN_SESSION)],
        },
        Setup {
            id: "sessions-every-state",
            cli: &[],
            files: &[("work/sessions.json", SESSIONS)],
        },
        Setup {
            id: "sessions-cap-and-keep",
            cli: &[
                &["config", "set", "work_session_cap", "5"],
                &["config", "set", "agent_keep_days", "30"],
            ],
            files: &[("work/sessions.json", SESSIONS)],
        },
        Setup {
            id: "sessions-naive-started",
            cli: &[],
            files: &[("work/sessions.json", NAIVE_STARTED)],
        },
    ];
    for setup in &homes {
        let home = prepare_setup(setup);
        for argv in LIST_SESSION_FORMS {
            assert_same(&home, argv, true, &format!("{SESSION_LIST} {}", setup.id));
        }
    }
}

/// #2767: a handoff with a line break inside a private term. The terms are
/// hidden in the complete row, so neither half is shown.
#[test]
fn a_private_term_split_over_handoff_lines_is_hidden() {
    strict("2026-11-20T09:00:00");
    let home = prepare_setup(&Setup {
        id: "sessions-split-term",
        cli: &[
            &["plugin", "add", "tests/fixtures/plugin-1249-business"],
        ],
        files: &[
            ("sensitive-terms.txt", "zorblatt\n"),
            (
                "work/sessions.json",
                "{\"sessions\": [{\"id\": \"sess-split\", \"project\": \"synth-proj\", \"day\": \"2026-11-20\", \"started\": \"2026-11-20T08:00:00+00:00\", \"ended\": \"\", \"handoff\": \"met Zorb\\nlatt today\", \"handoff_link\": \"\", \"handoff_id\": \"\"}], \"claims\": []}\n",
            ),
        ],
    });
    assert_same(&home, &["work", "session", "list"], true, "split term");
    let seen = observe(&home, &["work", "session", "list"], &Side::Native);
    assert!(seen.stdout.contains("met "), "{seen:?}");
    assert!(
        !seen.stdout.contains("Zorb") && !seen.stdout.contains("latt"),
        "{seen:?}"
    );
}

#[test]
fn work_session_list_refuses_what_it_cannot_copy() {
    strict("2026-11-20T09:00:00");
    let homes = [
        Setup {
            id: "sessions-redaction",
            cli: &[],
            files: &[("work/sessions.json", SESSIONS), ODD_PROFILE],
        },
        // A store Python refuses with its own error.
        Setup {
            id: "sessions-corrupt",
            cli: &[],
            files: &[("work/sessions.json", "{\"sessions\": [{}]}\n")],
        },
    ];
    for setup in &homes {
        let home = prepare_setup(setup);
        assert!(
            !assert_same(
                &home,
                &["work", "session", "list"],
                false,
                &format!("{SESSION_LIST} {}", setup.id)
            ),
            "{} must refuse",
            setup.id
        );
    }
}

#[test]
fn work_session_end_argument_error_matches_python() {
    strict("2026-11-20T09:00:00");
    let opened = Setup {
        id: "end-opened",
        cli: &[],
        files: &[("work/sessions.json", OPEN_SESSION)],
    };
    let none = Setup {
        id: "end-none",
        cli: &[],
        files: &[],
    };
    for setup in [none, opened] {
        let id = setup.id;
        let home = prepare_setup(&setup);
        for argv in [
            &["work", "session", "end"][..],
            &["work", "session", "end", "--json"][..],
            &["work", "session", "end", "sess-1", "--all"][..],
            &["work", "session", "end", "sess-1", "--all", "--json"][..],
        ] {
            assert_same(&home, argv, true, &format!("{SESSION_END} {id}"));
        }
    }
}

#[test]
fn work_session_list_includes_saved_activity_and_questions() {
    strict("2026-11-20T09:00:00");
    let home = prepare_setup(&Setup {
        id: "sessions-used",
        cli: &[],
        files: &[
            ("work/sessions.json", SESSIONS),
            ("work/agents/events.jsonl", AGENT_ROW),
            (
                "day/work-2026-11-20.json",
                r#"{"questions":[{"id":"q-synthetic","step":"session:sess-live"}]}"#,
            ),
        ],
    });
    for argv in LIST_SESSION_FORMS {
        assert_same(&home, argv, true, SESSION_LIST);
    }
}

#[test]
fn work_session_end_stops_its_owned_loop_to_the_minute() {
    strict("2026-11-20T09:00:00");
    let mut home = prepare_setup(&Setup {
        id: "session-end-owned-loop",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "work/sessions.json",
                r#"{"sessions":[{"id":"sess-1","record_id":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","project":"current","project_incarnation":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","day":"2026-11-20","started":"2026-11-20T08:00:00+00:00","ended":"","handoff":"Current pass"}],"claims":[]}"#,
            ),
            (
                "day/loops.json",
                r#"{"passes":[],"inputs":{},"loops":[{"kind":"session","id":"sess-1","step":"","day":"2026-11-20","started":"2026-11-20T08:00+00:00","stopped":"","session_record":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}]}"#,
            ),
        ],
    });
    with_env(&mut home, "CAREERBREW_NOW", "2026-11-20T09:04:59");
    assert_same(
        &home,
        &["work", "session", "end", "sess-1", "--json"],
        true,
        SESSION_END,
    );
    let loops: serde_json::Value =
        serde_json::from_slice(&std::fs::read(home.data.join("day/loops.json")).unwrap()).unwrap();
    assert_eq!(loops["loops"][0]["stopped"], "2026-11-20T09:04+00:00");
}

#[test]
fn legacy_session_and_claim_timestamps_match_python() {
    strict("2026-11-20T09:00:00");
    let home = prepare_setup(&Setup {
        id: "legacy-session-clock",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            (
                "work/sessions.json",
                r#"{"sessions":[{"id":"sess-1","project":"sample","day":"2026-11-20","started":"2026-11-20 08:00+00:00","ended":"","handoff":"Synthetic pass","handoff_at":"2026-11-20 08:47+00:00","wrap_requested_at":"2026-11-20T08:40+00:00"}],"claims":[{"resource":"pr:example/repo#2","session":"sess-1","until":"2026-11-20 16:00"}]}"#,
            ),
        ],
    });
    for args in [
        &["work", "session", "list"][..],
        &["work", "session", "list", "--json"][..],
        &["work", "session", "end", "sess-1", "--json"][..],
    ] {
        assert_same(&home, args, true, "legacy session and claim timestamps");
    }
}

#[test]
fn work_session_end_keeps_archive_and_unverified_loops() {
    strict("2026-11-20T09:00:00");
    const REUSED: &str = r#"{"sessions":[
        {"id":"sess-1","project":"previous","day":"2026-11-19","started":"2026-11-19T08:00:00+00:00","ended":"2026-11-19T17:00:00+00:00","handoff":"Earlier pass"},
        {"id":"sess-1","project":"current","day":"2026-11-20","started":"2026-11-20T08:00:00+00:00","ended":"","handoff":"Current pass"},
        {"id":"sess-2","project":"other","day":"2026-11-20","started":"2026-11-20T08:00:00+00:00","ended":""}
    ],"claims":[{"resource":"thread:test","session":"sess-1","until":"2026-11-20T16:00:00+00:00"}]}"#;
    let home = prepare_setup(&Setup {
        id: "session-end-reused",
        cli: &[],
        files: &[("work/sessions.json", REUSED)],
    });
    for argv in [
        &["work", "session", "end", "sess-1"][..],
        &["work", "session", "end", "current", "--json"][..],
        &["work", "session", "end", "--all", "--json"][..],
    ] {
        assert_same(&home, argv, true, SESSION_END);
    }
}

/// Negative controls for the wave 2 handlers: the comparison sees a real
/// difference between two homes and between two argv forms.
#[test]
fn the_comparison_detects_planted_differences_in_wave_two() {
    strict("2026-11-20T09:00:00");
    let off = prepare_setup(&Setup {
        id: "control-status-off",
        cli: &[],
        files: &[],
    });
    let on = prepare_setup(&Setup {
        id: "control-status-on",
        cli: NOTIFY_ON,
        files: &[],
    });
    let native = observe(&off, &["notify", "status"], &Side::Native);
    let python = control(&on, &["notify", "status"]);
    assert_ne!(native, python);
    assert!(native.stdout.starts_with("notifications: off"));
    let rows = prepare_setup(&Setup {
        id: "control-act",
        cli: NOTIFY_ON,
        files: &[("day/notifications.json", NOTIFICATIONS)],
    });
    let read = observe(&rows, &["notify", "act", "n-0004", "read"], &Side::Native);
    let dismiss = control(&rows, &["notify", "act", "n-0004", "dismiss"]);
    assert_ne!(read, dismiss);
    assert_eq!(read.stdout, "n-0004: read\n");
    let every = prepare_setup(&Setup {
        id: "control-sessions",
        cli: &[],
        files: &[("work/sessions.json", SESSIONS)],
    });
    let open = observe(&every, &["work", "session", "list"], &Side::Native);
    let all = control(&every, &["work", "session", "list", "--all"]);
    assert_ne!(open, all);
    assert!(all.stdout.contains("ended  sess-done"), "{}", all.stdout);
    assert!(!open.stdout.contains("sess-done"), "{}", open.stdout);
    assert!(!all.stdout.contains("sess-old"), "{}", all.stdout);
}

// ---------- wave 4: work live start, cycle, status; notify check ----------

const LIVE_START: &str = "work.live.start";
const LIVE_CYCLE: &str = "work.live.cycle";
const LIVE_STATUS: &str = "work.live.status";
const NOTIFY_CHECK: &str = "notify.check";

const STARTED_NO_SOURCES: &str = "{\"cursors\": {}, \"cycles\": 4, \"running\": true, \"started_at\": \"2026-11-20T08:00:00Z\"}\n";

/// One file source with no fresh intake.
const NULL_BINDING: &str = "76f04eb07597ef9700e472bd714133110f6ec7c580b1710c74e9a3c6cea29732";
const NULL_INBOX: &str =
    "sources:\n- name: chat\n  kind: chat\n  required: true\n  adapter: file\n  inbox: /dev/null\n";
const SOURCES_YAML: &str = "sources:\n- name: chat\n  kind: chat\n  adapter: file\n  inbox: /nonexistent/synthetic-inbox.json\n";

#[test]
fn live_start_accepts_a_home_relative_source_file() {
    strict("2026-11-20T09:00:00+00:00");
    let home = prepare_setup(&Setup {
        id: "home-relative-live-sources",
        cli: &[],
        files: &[(".plaintext", ""), ("settings.yaml", "timezone: Etc/UTC\n")],
    });
    std::fs::write(
        home._dir.path().join("snap/home").join("sources.yaml"),
        SOURCES_YAML,
    )
    .unwrap();
    assert_same(
        &home,
        &["work", "live", "start", "--sources", "~/sources.yaml"],
        true,
        "home-relative live sources",
    );
}

#[test]
fn false_and_zero_adapters_save_file_sources() {
    strict("2026-11-20T09:00:00+00:00");
    let home=prepare_setup(&Setup{
        id:"empty-live-adapters", cli:&[],
        files:&[(".plaintext",""),("settings.yaml","timezone: Etc/UTC\n"),("sources.yaml","sources:\n- {name: chat, kind: chat, adapter: false, inbox: /nonexistent/chat.json}\n- {name: tickets, kind: tickets, adapter: 0, inbox: /nonexistent/tickets.json}\n")],
    });
    let config = home.data.join("sources.yaml");
    let (got, _) = compare_live(
        &home,
        &[
            "work",
            "live",
            "start",
            "--sources",
            config.to_str().unwrap(),
        ],
        true,
        "empty adapters default to file",
    );
    assert_eq!(got.code, Some(0), "{got:?}");
    let saved = std::fs::read_to_string(home.data.join("work/live-sources.yaml")).unwrap();
    let data = careerbrew_setup::value::yaml_read(&saved).unwrap();
    let sources = data["sources"].as_array().unwrap();
    assert_eq!(sources.len(), 2);
    for source in sources {
        assert_eq!(source["adapter"], "file");
    }
}

#[test]
fn live_start_shows_pull_hints_on_an_owner_terminal() {
    strict("2026-11-20T09:00:00+00:00");
    let home = prepare_setup(&Setup {
        id: "live-start-terminal-pull",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "work/live-sources.yaml",
                "sources:\n- name: chat\n  kind: chat\n  adapter: file\n  required: true\n  inbox: /nonexistent/synthetic-inbox.json\n  pull: {hosts: [example.com], channels: [demo]}\n",
            ),
        ],
    });
    let args = ["work", "live", "start"];
    assert_same_tty(&home, &args, "owner terminal pull targets");
    let terminal = observe_tty(&home, &args, &Side::Native);
    assert_eq!(terminal.code, Some(0));
    assert!(terminal
        .stdout
        .contains(r#"pull {"channels": ["demo"], "hosts": ["example.com"]}"#));
}

#[test]
fn work_live_start_without_sources_matches_python() {
    strict("2026-11-20T09:00:00");
    for (id, files) in [
        ("start-empty", &[][..]),
        ("start-stopped", &[("work/live/state.json", STOPPED)][..]),
    ] {
        let home = prepare_setup(&Setup {
            id,
            cli: &[],
            files,
        });
        assert_same(
            &home,
            &["work", "live", "start"],
            true,
            &format!("{LIVE_START} {id}"),
        );
    }
}

#[test]
fn configured_start_and_status_match_python() {
    strict("2026-11-20T09:00:00");
    let config = prepare_setup(&Setup {
        id: "start-config",
        cli: &[],
        files: &[("work/live-sources.yaml", SOURCES_YAML)],
    });
    assert!(assert_same(
        &config,
        &["work", "live", "start"],
        true,
        &format!("{LIVE_START} config")
    ));
    assert_same(&config, &["work", "live", "status"], true, LIVE_STATUS);
    let status = observe(
        &config,
        &["work", "live", "status", "--json"],
        &Side::Native,
    );
    assert_eq!(status.code, Some(0));
    let state: serde_json::Value = serde_json::from_str(&status.stdout).unwrap();
    assert_eq!(state["health"]["status"], "stopped");
    assert_refused(
        &config,
        &["work", "live", "start", "--sources", "-"],
        "empty stdin uses the saved source config through Python",
    );
    for (id, files) in [
        (
            "start-given",
            &[("synthetic-sources.yaml", SOURCES_YAML)][..],
        ),
        (
            "start-plain",
            &[
                (".plaintext", ""),
                (
                    "synthetic-sources.yaml",
                    include_str!("../../../tests/fixtures/live/sources.yaml"),
                ),
            ][..],
        ),
    ] {
        let given = prepare_setup(&Setup {
            id,
            cli: &[],
            files,
        });
        let file = given.data.join("synthetic-sources.yaml");
        let args = ["work", "live", "start", "--sources", file.to_str().unwrap()];
        assert_same(&given, &args, true, id);
        let receipt = observe(&given, &args, &Side::Native);
        assert_eq!(receipt.code, Some(0));
        assert!(!receipt.stdout.contains("team-alpha"));
    }
}

#[test]
fn work_live_cycle_while_stopped_matches_python() {
    strict("2026-11-20T09:00:00");
    for (id, files) in [
        ("cycle-never-started", &[][..]),
        ("cycle-stopped", &[("work/live/state.json", STOPPED)][..]),
        (
            "cycle-stopped-sources",
            &[
                ("work/live/state.json", STOPPED),
                ("work/live-sources.yaml", SOURCES_YAML),
            ][..],
        ),
    ] {
        let home = prepare_setup(&Setup {
            id,
            cli: &[],
            files,
        });
        assert_same(
            &home,
            &["work", "live", "cycle"],
            true,
            &format!("{LIVE_CYCLE} {id}"),
        );
    }
}

#[test]
fn work_live_cycle_refuses_a_running_feed() {
    strict("2026-11-20T09:00:00");
    for (id, files) in [
        ("cycle-running", &[("work/live/state.json", RUNNING)][..]),
        ("cycle-corrupt", &[("work/live/state.json", "[1, 2]\n")][..]),
    ] {
        let home = prepare_setup(&Setup {
            id,
            cli: &[],
            files,
        });
        assert!(
            !assert_same(
                &home,
                &["work", "live", "cycle"],
                false,
                &format!("{LIVE_CYCLE} {id}")
            ),
            "{id} must refuse"
        );
    }
}

#[test]
fn configured_live_cycle_reports_missing_acquisition() {
    strict("2026-11-20T09:00:00+00:00");
    let home = prepare_setup(&Setup {
        id: "cycle-active-source",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "work/live-sources.yaml",
                "sources:\n- name: chat\n  kind: chat\n  adapter: file\n  required: true\n  inbox: /nonexistent/synthetic-inbox.json\n",
            ),
            ("work/live/state.json", STARTED_NO_SOURCES),
        ],
    });
    let args = ["work", "live", "cycle"];
    let actual = observe(&home, &args, &Side::Native);
    assert_eq!(actual.code, Some(1), "{actual:?}");
    assert!(actual
        .stdout
        .contains("not_stored  chat: a required source is not healthy"));
    assert!(actual
        .files
        .iter()
        .any(|file| file.starts_with("work/live/cycles.jsonl ")));
}

#[test]
fn configured_live_cycle_saves_python_fractional_timestamps() {
    strict("2026-11-20T09:00:00+00:00");
    let mut home = prepare_setup(&Setup {
        id: "cycle-fractional-clock",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("work/live/state.json", STARTED_NO_SOURCES),
        ],
    });
    let reply = fixed_reply(&mut home, "fraction", r#"{"messages":[]}"#);
    std::fs::write(
        home._dir.path().join("snap/data/work/live-sources.yaml"),
        format!(
            "sources:\n- name: chat\n  kind: chat\n  adapter: file\n  required: true\n  inbox: {}\n",
            reply.display(),
        ),
    )
    .unwrap();
    let clock = "2026-11-20T09:00:00.125000+00:00";
    with_env(&mut home, "CAREERBREW_NOW", clock);
    let args = ["work", "live", "cycle"];
    let key = next_case();
    let saved = answer(&key, start(&home, &args), || {
        let python = observe(&home, &args, &Side::Python);
        json!({"result": without_live_digests(python), "live": saved_live(&home, &reply)})
    });
    let native = observe(&home, &args, &Side::Native);
    assert_eq!(native.code, Some(0), "{native:?}");
    assert_eq!(without_live_digests(native), saved["result"]);
    let live = saved_live(&home, &reply);
    assert_eq!(live, saved["live"]);
    assert_eq!(live["cycle"]["sources"]["chat"]["health"], "healthy");
    assert_eq!(live["cycle"]["at"], clock);
    assert_eq!(live["state"]["last"]["at"], clock);
}

#[test]
fn live_cycle_reuses_the_python_inbox_fingerprint() {
    strict("2026-11-20T09:00:00+00:00");
    let mut home = prepare_setup(&Setup {
        id: "live-cycle-python-fingerprint",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("work/live/state.json", STARTED_NO_SOURCES),
        ],
    });
    let inbox = fixed_reply(&mut home, "fingerprint", r#"{"messages":[]}"#);
    std::fs::write(
        home._dir.path().join("snap/data/work/live-sources.yaml"),
        format!(
            "sources:\n- name: chat\n  kind: chat\n  adapter: file\n  inbox: {}\n",
            inbox.display()
        ),
    )
    .unwrap();
    let args = ["work", "live", "cycle"];
    let key = next_case();
    let saved = answer(&key, start(&home, &args), || {
        let first = observe(&home, &args, &Side::Python);
        let state = std::fs::read_to_string(home.data.join("work/live/state.json")).unwrap();
        let fingerprint = inbox_fingerprint(&inbox);
        check_fingerprints(&state, &fingerprint);
        let state = state.replace(&fingerprint, "<fingerprint>");
        json!({"result": without_live_digests(first), "state": state})
    });
    let first = observed(saved["result"].clone());
    assert_eq!(first.code, Some(0), "{first:?}");
    assert!(first.stdout.contains("0 item(s), 0 new"));
    restore(&home);
    let state = saved["state"].as_str().unwrap();
    let state = state.replace("<fingerprint>", &inbox_fingerprint(&inbox));
    std::fs::write(home.data.join("work/live/state.json"), state).unwrap();
    let second = observe_current(&home, &args, &Side::Native);
    assert_eq!(second.code, Some(0), "{second:?}");
    assert!(second.stdout.contains("no new intake"), "{second:?}");
    assert!(second.stdout.contains("unchanged"), "{second:?}");
}

#[test]
fn live_cycle_republishes_saved_standup_rows_like_python() {
    strict("2026-11-20T09:00:00+00:00");
    let home = prepare_setup(&Setup {
        id: "live-saved-standup-publish",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            ("work/live/state.json", STARTED_NO_SOURCES),
            ("work/live-sources.yaml", SOURCES_YAML),
            (
                "work/standup.json",
                r#"{"rows":[{"title":"Synthetic standup row","status":"In progress"}],"groups":[]}"#,
            ),
            (
                "work/standup-notes.json",
                r#"{"window":"2026-11-17T10:00:00+00:00","talk":{"old":"Synthetic old notes"}}"#,
            ),
        ],
    });
    let args = ["work", "live", "cycle"];
    assert_same_tty(&home, &args, "owner terminal republishes a stale standup");
    let got = observe_tty(&home, &args, &Side::Native);
    assert!(
        got.stdout.contains("standup: 0 rows published (stale)"),
        "{got:?}"
    );
    assert!(home.data.join("out/standup.html").exists());
    assert!(!home.data.join("work/standup-notes.json").exists());
    let state = std::fs::read_to_string(home.data.join("work/live/state.json")).unwrap();
    assert!(
        state.contains("standup_at"),
        "a publish records its time: {state}"
    );
}

#[test]
fn live_cycle_uses_standup_zone_when_a_standup_is_near() {
    strict("2026-11-20T09:00:00+00:00");
    let mut home = prepare_setup(&Setup {
        id: "live-standup-time-zone",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "settings.yaml",
                "timezone: Etc/UTC\nstandup_tz: America/Toronto\nstandup_time: '10:00'\n",
            ),
            (
                "work/live/state.json",
                r#"{"running":true,"cycles":4,"started_at":"2026-11-20T08:00:00Z","standup_at":"2026-11-20T14:40:00+00:00"}"#,
            ),
            ("work/live-sources.yaml", SOURCES_YAML),
            (
                "work/standup.json",
                r#"{"rows":[{"title":"Synthetic standup row","status":"In progress"}],"groups":[]}"#,
            ),
        ],
    });
    with_env(&mut home, "CAREERBREW_NOW", "2026-11-20T14:50:00+00:00");
    let args = ["work", "live", "cycle"];
    assert_same_tty(&home, &args, "standup in ten minutes in the standup zone");
    let got = observe_tty(&home, &args, &Side::Native);
    assert!(
        got.stdout
            .contains("standup: 0 rows published (standup next)"),
        "{got:?}"
    );
}

#[test]
fn live_cycle_that_opens_links_through_a_proxy_hands_over_before_writing() {
    strict("2026-11-20T09:00:00+00:00");
    let mut home = prepare_setup(&Setup {
        id: "live-open-links-handover",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "settings.yaml",
                "timezone: Etc/UTC\nlive_open_links: true\n",
            ),
            ("work/live/state.json", STARTED_NO_SOURCES),
            ("work/live-sources.yaml", SOURCES_YAML),
        ],
    });
    with_env(&mut home, "CAREERBREW_NATIVE_STDOUT_TTY", "1");
    with_env(&mut home, "https_proxy", "http://127.0.0.1:9");
    assert_refused_unwritten(
        &home,
        &["work", "live", "cycle"],
        "live link opening through a proxy",
    );
}

#[test]
fn direct_feed_cycle_republishes_a_saved_standup() {
    strict("2026-11-20T09:00:00+00:00");
    let home = prepare_setup(&Setup {
        id: "direct-cycle-saved-standup",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "settings.yaml",
                "timezone: Etc/UTC\nfeed_tool_sources: [mcp_demo=chat]\n",
            ),
            ("work/live/state.json", STARTED_NO_SOURCES),
            ("work/live-sources.yaml", SOURCES_YAML),
            (
                "work/standup.json",
                r#"{"rows":[{"title":"Synthetic standup row","status":"In progress"}],"groups":[]}"#,
            ),
        ],
    });
    let args = ["work", "feed", "cycle"];
    let (want, _) = compare_live(&home, &args, true, "direct feed cycle with a saved standup");
    assert_eq!(want.code, Some(1), "{want:?}");
    assert!(home.data.join("out/standup.html").exists());
}

#[test]
fn live_cycle_opens_public_links_and_reports_private_links_like_python() {
    strict("2026-11-20T09:00:00+00:00");
    let mut home = prepare_setup(&Setup {
        id: "live-open-links",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "settings.yaml",
                "timezone: Etc/UTC\nlive_open_links: true\n",
            ),
            ("work/live/state.json", STARTED_NO_SOURCES),
            (
                "work/feed-rules.yaml",
                "rules: [{name: synthetic, when: {source: chat}, triage: fyi}]\n",
            ),
        ],
    });
    let reply = fixed_reply(
        &mut home,
        "links",
        r#"[{"id":"link-demo","at":"2026-11-20T08:50:00Z","title":"Synthetic links","source":"chat","kind":"message","text":"Read https://1.1.1.1/budget and http://127.0.0.1/status"}]"#,
    );
    std::fs::write(
        home._dir.path().join("snap/data/work/live-sources.yaml"),
        format!(
            "sources: [{{name: chat, kind: chat, adapter: file, inbox: {}}}]\n",
            reply.display()
        ),
    )
    .unwrap();
    let fixtures = home._dir.path().join("http-fixtures");
    std::fs::create_dir_all(fixtures.join("1.1.1.1")).unwrap();
    std::fs::write(
        fixtures.join("1.1.1.1/budget.html"),
        "<html><head><title>Synthetic budget</title></head><body><p>Launch is due next month.</p></body></html>",
    )
    .unwrap();
    with_env(
        &mut home,
        "CAREERBREW_HTTP_FIXTURES",
        fixtures.to_str().unwrap(),
    );
    let args = ["work", "live", "cycle"];
    let key = next_case();
    let saved = answer(&key, start(&home, &args), || {
        let python = common::observe_tty(&home, &args, &Side::Python);
        let live = saved_live(&home, &reply);
        let console = common::observe_tty(&home, &args, &Side::Console);
        let python = without_live_digests(python);
        assert_eq!(without_live_digests(console), python);
        json!({"result": python, "live": live})
    });
    let mut native = observe_tty(&home, &args, &Side::Native);
    // Intentional difference (#55): the listen event also counts manual asks.
    // Both counts are zero here; any other value stays in the comparison.
    for row in &mut native.events {
        if row.contains("event\": \"work.live.listen\";") {
            let asks = ["already_tracked_asks\": 0;", "operator_pointed_asks\": 0;"];
            assert!(asks.iter().all(|ask| row.contains(ask)), "{row}");
            *row = row.replace(asks[0], "").replace(asks[1], "");
        }
    }
    assert_eq!(without_live_digests(native), saved["result"]);
    assert_eq!(saved_live(&home, &reply), saved["live"]);
    let saved = std::fs::read_to_string(home.data.join("work/feed/events.jsonl")).unwrap();
    assert!(saved.contains("Synthetic budget"));
    assert!(saved.contains("private or local address"));
}

#[test]
fn live_cycle_with_saved_standup_defers_before_writes() {
    strict("2026-11-20T09:00:00+00:00");
    let home = prepare_setup(&Setup {
        id: "live-cycle-saved-standup",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("work/live/state.json", STARTED_NO_SOURCES),
            ("work/live-sources.yaml", SOURCES_YAML),
            (
                "work/standup.json",
                r#"{"rows":[{"text":"Synthetic standup"}]}"#,
            ),
        ],
    });
    assert_refused_unwritten(&home, &["work", "live", "cycle"], "saved standup");
}

#[test]
fn work_live_status_without_sources_matches_python() {
    strict("2026-11-20T09:00:00");
    for (id, files) in [
        ("status-empty", &[][..]),
        (
            "status-started",
            &[("work/live/state.json", STARTED_NO_SOURCES)][..],
        ),
        ("status-stopped", &[("work/live/state.json", STOPPED)][..]),
    ] {
        let home = prepare_setup(&Setup {
            id,
            cli: &[],
            files,
        });
        for argv in [
            &["work", "live", "status"][..],
            &["work", "live", "status", "--json"][..],
        ] {
            assert_same(&home, argv, true, &format!("{LIVE_STATUS} {id}"));
        }
    }
}

/// A mapped feed tool is a required source that no cycle has read (#1995).
#[test]
fn work_live_status_with_a_feed_tool_matches_python() {
    strict("2026-11-20T09:00:00");
    const TOOLS: (&str, &str) = ("settings.yaml", "feed_tool_sources:\n- mcp__chat__*=chat\n");
    for (id, files) in [
        ("status-tool", &[TOOLS][..]),
        (
            "status-tool-started",
            &[TOOLS, ("work/live/state.json", STARTED_NO_SOURCES)][..],
        ),
    ] {
        let home = prepare_setup(&Setup {
            id,
            cli: &[],
            files,
        });
        assert_same(
            &home,
            &["work", "live", "status"],
            true,
            &format!("{LIVE_STATUS} {id}"),
        );
    }
}

#[test]
fn work_live_status_refuses_what_it_cannot_copy() {
    strict("2026-11-20T09:00:00");
    for (id, files) in [
        (
            "status-cycles",
            &[("work/live/cycles.jsonl", "{\"n\": 1}\n")][..],
        ),
        (
            "status-last",
            &[(
                "work/live/state.json",
                "{\"cycles\": 1, \"last\": {\"n\": 1}, \"running\": false}\n",
            )][..],
        ),
    ] {
        let home = prepare_setup(&Setup {
            id,
            cli: &[],
            files,
        });
        assert!(
            !assert_same(
                &home,
                &["work", "live", "status"],
                false,
                &format!("{LIVE_STATUS} {id}")
            ),
            "{id} must refuse"
        );
    }
}

const NOTIFY_OFF: &[&[&str]] = &[&["config", "set", "notify_events", "false"]];

#[test]
fn notify_check_while_off_matches_python() {
    strict("2026-11-20T09:00:00");
    for (id, cli) in [("check-default", &[][..]), ("check-off", NOTIFY_OFF)] {
        let home = prepare_setup(&Setup {
            id,
            cli,
            files: &[],
        });
        for argv in [&["notify", "check"][..], &["notify", "check", "--wait"][..]] {
            assert_same(&home, argv, true, &format!("{NOTIFY_CHECK} {id}"));
        }
    }
}

#[test]
fn enabled_idle_check_never_launches_the_notifier() {
    strict("2026-11-20T09:00:00");
    let mut home = prepare_setup(&Setup {
        id: "check-on",
        cli: NOTIFY_ON,
        files: &[],
    });
    fake_tools(
        &mut home,
        &[("alerter", ": > \"$CAREERBREW_HOME/unsolicited\"")],
    );
    for args in [&["notify", "check"][..], &["notify", "check", "--wait"][..]] {
        assert_same(&home, args, true, NOTIFY_CHECK);
        assert!(!home.data.join("unsolicited").exists());
    }
    let busy = prepare_setup(&Setup {
        id: "check-pending",
        cli: NOTIFY_ON,
        files: &[
            (".plaintext", ""),
            ("day/notifications.json", NOTIFICATIONS),
            ("day/inbox.json", INBOX),
        ],
    });
    assert_same(&busy, &["notify", "check"], true, "check a populated queue");
}

#[test]
fn scheduled_notification_reaches_alerter_from_the_installed_binary() {
    strict("2026-11-20T09:00:00+00:00");
    let mut home = prepare_setup(&Setup {
        id: "notify-detached-binary",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "settings.yaml",
                "timezone: Etc/UTC\nnotify_events: true\nnotify_backend: alerter\nnotify_quiet_hours: ''\nnotify_min_priority: 1\n",
            ),
            (
                "day/inbox.json",
                r#"{"items":[{"id":"in-demo","type":"proposal","kind":"goal","status":"open","data":{"title":"Synthetic goal"}}]}"#,
            ),
        ],
    });
    fake_tools(
        &mut home,
        &[("alerter", ": > \"$CAREERBREW_HOME/notification-shown\"")],
    );
    let out = observe(&home, &["notify", "check"], &Side::Native);
    assert_eq!(out.code, Some(0), "{out:?}");
    assert!(out.stdout.contains("scheduled"), "{out:?}");
    let shown = home.data.join("notification-shown");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !shown.exists() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(
        shown.exists(),
        "detached notification did not reach alerter"
    );
}

fn observe_piped(home: &Home, args: &[&str], body: &str, side: &Side) -> Observed {
    let path = home._dir.path().join("piped-input");
    std::fs::write(&path, body).unwrap();
    restore(home);
    observe_configured(home, args, side, |cmd| {
        cmd.stdin(std::fs::File::open(&path).unwrap());
    })
}

fn assert_piped_parity(home: &Home, args: &[&str], body: &str) {
    let key = next_case();
    let saved = answer(&key, json!([start(home, args), body]), || {
        let want = observe_piped(home, args, body, &Side::Python);
        let console = observe_piped(home, args, body, &Side::Console);
        assert_eq!(console, want, "{args:?}");
        result(&want)
    });
    assert_eq!(saved["code"], 0, "{args:?}: {saved}");
    let native = observe_piped(home, args, body, &Side::Native);
    assert_eq!(result(&native), saved, "{args:?}");
}

#[test]
fn work_commands_consume_stdin_like_python() {
    strict("2026-11-20T09:00:00+00:00");
    let mut home = prepare_setup(&Setup {
        id: "work-piped-input",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            (
                "work/connectors.yaml",
                "connectors: [{kind: github, token: 'env:CB_T', user: me}]\n",
            ),
            (
                "work/feed/events.jsonl",
                concat!(
                    r#"{"id":"ev-1","at":"2026-11-20T08:00:00Z","source":"chat","kind":"dm","title":"Synthetic ask","triage":"act","links":["https://example.invalid/item"]}"#,
                    "\n",
                ),
            ),
        ],
    });
    with_env(
        &mut home,
        "CAREERBREW_HTTP_FIXTURES",
        repo().join("tests/fixtures/http").to_str().unwrap(),
    );
    with_env(&mut home, "CB_T", "synthetic-token");
    for (args, body) in [
        (
            &["work", "feed", "add", "-", "--source", "chat"][..],
            concat!(
                r#"{"id":"ev-2","at":"2026-11-20T08:30:00Z","title":"Synthetic event","source":"chat","kind":"dm"}"#,
                "\r\n",
            ),
        ),
        (
            &["work", "feed", "analyze", "ev-1", "--json=-"][..],
            r#"{"summary":"Synthetic summary","project":"","needs_user":true}"#,
        ),
        (
            &["work", "feed", "research", "ev-1", "-"][..],
            r#"[{"url":"https://example.invalid/item","summary":"Synthetic notes"}]"#,
        ),
        (
            &["work", "live", "start", "--sources", "-"][..],
            SOURCES_YAML,
        ),
        (
            &[
                "work",
                "review-ask",
                "https://github.com/example/shop/pull/7",
                "--check",
                "-",
            ][..],
            "@ana-dev @ben-dev\n",
        ),
    ] {
        assert_piped_parity(&home, args, body);
    }
}

#[test]
fn multiline_ticket_with_nan_is_a_document_before_it_is_json_lines() {
    strict("2026-11-20T09:00:00+00:00");
    let home = prepare_setup(&Setup {
        id: "ticket-with-nan",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            (
                "reply.json",
                r#"{
  "tickets": [{"key":"TASK-7","updated":"2026-11-20T08:30:00Z","summary":"Draft"}],
  "score": NaN
}"#,
            ),
        ],
    });
    let file = home.data.join("reply.json");
    let args = ["work", "feed", "add", file.to_str().unwrap()];
    let want = control(&home, &args);
    assert_eq!(want.code, Some(0), "{want:?}");
    assert!(want.stdout.starts_with("added 1 event(s)"), "{want:?}");
    let native = observe(&home, &args, &Side::Native);
    if native.code == Some(64) {
        assert_refused_unwritten(&home, &args, "ticket with NaN");
    } else {
        assert_eq!(native, want);
    }
}

#[test]
fn stdin_feed_normalizes_decimal_ids_like_python() {
    strict("2026-11-20T09:00:00+00:00");
    let home = prepare_setup(&Setup {
        id: "work-piped-handover",
        cli: &[],
        files: &[(".plaintext", ""), ("settings.yaml", "timezone: Etc/UTC\n")],
    });
    let args = ["work", "feed", "add", "-"];
    let body = concat!(
        r#"{"id":1.50,"at":"2026-11-20T08:30:00Z","title":"Synthetic event","source":"chat","kind":"dm"}"#,
        "\n",
    );
    assert_piped_parity(&home, &args, body);
}

#[test]
fn recorded_review_counts_people_and_never_prints_the_draft() {
    strict("2026-11-20T09:00:00");
    let mut home = prepare_setup(&Setup {
        id: "review-recorded",
        cli: &[],
        files: &[
            (
                "work/connectors.yaml",
                "connectors: [{kind: github, token: 'env:CB_T', user: me}]\n",
            ),
            ("profile.yaml", "sensitive: [hidden]\n"),
            ("short.txt", "@ana-dev @example/backend"),
            ("ready.txt", "@ana-dev @ben-dev"),
        ],
    });
    with_env(
        &mut home,
        "CAREERBREW_HTTP_FIXTURES",
        repo().join("tests/fixtures/http").to_str().unwrap(),
    );
    with_env(&mut home, "CB_T", "synthetic-not-a-token");
    let url = "https://github.com/example/shop/pull/7";
    let args = ["work", "review-ask", url];
    let (review, _) = compare_live(&home, &args, true, "recorded review");
    assert_eq!(review.code, Some(0));
    assert!(review.stdout.contains("draft [REDACTED]"));
    assert!(!review.stdout.contains("ana-dev"));
    assert_same_tty(&home, &args, "review draft on an owner terminal");
    let terminal = observe_tty(&home, &args, &Side::Native);
    assert!(terminal.stdout.contains("@ana-dev"), "{terminal:?}");
    for (name, code) in [("short.txt", 1), ("ready.txt", 0)] {
        let file = home.data.join(name);
        let args = ["work", "review-ask", url, "--check", file.to_str().unwrap()];
        assert_same(&home, &args, true, "recorded draft check");
        assert_eq!(observe(&home, &args, &Side::Native).code, Some(code));
    }
}

#[test]
fn review_uses_root_codeowners_when_the_first_file_is_empty() {
    strict("2026-11-20T09:00:00");
    let mut home = prepare_setup(&Setup {
        id: "review-empty-codeowners",
        cli: &[],
        files: &[(
            "work/connectors.yaml",
            "connectors: [{kind: github, token: 'env:CB_T', user: me}]\n",
        )],
    });
    let fixtures = home._dir.path().join("http-fixtures");
    copy_tree(&repo().join("tests/fixtures/http"), &fixtures);
    let github = fixtures.join("api.github.com");
    std::fs::rename(
        github.join("repos_example_shop_contents_.github_CODEOWNERS.json"),
        github.join("repos_example_shop_contents_CODEOWNERS.json"),
    )
    .unwrap();
    std::fs::write(
        github.join("repos_example_shop_contents_.github_CODEOWNERS.json"),
        r#"{"content":""}"#,
    )
    .unwrap();
    with_env(
        &mut home,
        "CAREERBREW_HTTP_FIXTURES",
        fixtures.to_str().unwrap(),
    );
    with_env(&mut home, "CB_T", "synthetic-not-a-token");
    let args = [
        "work",
        "review-ask",
        "https://github.com/example/shop/pull/7",
    ];
    let (want, _) = compare_live(&home, &args, true, "empty first CODEOWNERS");
    assert_eq!(want.code, Some(0), "{want:?}");
}

#[test]
fn the_comparison_detects_planted_differences_in_wave_four() {
    strict("2026-11-20T09:00:00");
    let empty = prepare_setup(&Setup {
        id: "control-w4-empty",
        cli: &[],
        files: &[],
    });
    let started = prepare_setup(&Setup {
        id: "control-w4-started",
        cli: &[],
        files: &[("work/live/state.json", STARTED_NO_SOURCES)],
    });
    let native = observe(&empty, &["work", "live", "status"], &Side::Native);
    let python = control(&started, &["work", "live", "status"]);
    assert_ne!(native, python);
    assert!(native.stdout.starts_with("live feed: stopped; 0 cycle(s)"));
    let start = observe(&empty, &["work", "live", "start"], &Side::Native);
    let cycle = observe(&empty, &["work", "live", "cycle"], &Side::Native);
    assert_ne!(start, cycle);
    assert_eq!(start.code, Some(2));
}

/// #697: `notify list --show` on a terminal shows titles even when the
/// console script captures native stdout.
#[test]
fn notify_list_show_on_a_terminal_through_the_console_script() {
    strict("2026-11-20T09:00:00");
    let h = prepare_setup(&Setup {
        id: "notify-show-tty",
        cli: NOTIFY_ON,
        files: &[
            ("day/notifications.json", NOTIFICATIONS),
            ("day/inbox.json", INBOX),
        ],
    });
    for args in [
        &["notify", "list", "--show"][..],
        &["notify", "list", "--all", "--show"],
    ] {
        assert_same_tty(&h, args, "notify list --show on a terminal");
        let want = observe_tty(&h, args, &Side::Python);
        assert!(!want.stdout.contains("titles hidden"), "{}", want.stdout);
    }
}

// ---------- redaction: the lines Python prints through `say` ----------

/// A source text with a line break: one `say` text then spans two lines.
const BROKEN_SOURCE: &str = "sources:\n- name: chat\n  kind: chat\n  adapter: file\n  inbox: \"/nonexistent/first\\nsecond.json\"\n";

fn native(home: &Home, args: &[&str]) -> String {
    observe(home, args, &Side::Native).stdout
}

/// Every text line prints through `say`: with terms to redact, the native
/// lines are Python's lines. The `--json` texts are plain `print` calls and
/// stay as they are.
#[test]
fn lines_are_redacted_as_say_does() {
    strict("2026-11-20T09:00:00");
    let notify = prepare_setup(&Setup {
        id: "say-notify",
        cli: NOTIFY_ON,
        files: &[("day/notifications.json", NOTIFICATIONS), SAY_TERMS],
    });
    let cases: [(&[&str], &str); 7] = [
        // A listing: served only when the result cannot depend on how
        // Python groups its lines.
        (
            &["notify", "list", "--all"],
            concat!(
                "[REDACTED]: 4 open (2 [REDACTED]), on\n",
                "- n-0004 [done] p4 a direct message asks you\n",
                "    why: it was sent to you directly. next: reply in chat. act: [REDACTED] notify act n-0004 read\n",
                "- n-0005 [dismissed] p4 a direct message asks you\n",
                "    why: it was sent to you directly. next: reply in chat. act: [REDACTED] notify act n-0005 read\n",
                "- n-0001 [done] p3 a new goal is [REDACTED] (2x)\n",
                "    why: your top gap has no upcoming goal. next: approve it in Today. act: [REDACTED] notify act n-0001 read\n",
                "- n-0002 [done] p3 an agent proposes a task\n",
                "    why: it is never planned until you accept it. next: accept it in Today. act: [REDACTED] notify act n-0002 read\n",
                "- n-0003 [done] p3 a ticket assigned to you has no task\n",
                "    why: no plan includes work that is assigned to you. next: accept it in Today. act: [REDACTED] notify act n-0003 read\n",
            ),
        ),
        // A note after a write is one `say` text.
        (
            &["notify", "act", "n-0004", "snooze"],
            "n-0004: [REDACTED] until 10:00\n",
        ),
        // An `error:` line is one `say` text too.
        (
            &["work", "session", "end"],
            "error: end needs a [REDACTED] id (or its project) or --all (breaks US-107)\n",
        ),
        (
            &["work", "live", "stop"],
            "the [REDACTED] was not running\n",
        ),
        (
            &["work", "live", "start"],
            "error: no live sources (fix: [REDACTED] work live start --sources <file.yaml>, or install a plugin with live sources)\n",
        ),
        (
            &["work", "live", "cycle"],
            "error: the [REDACTED] is [REDACTED] (fix: [REDACTED] work live start)\n",
        ),
        (
            &["work", "live", "status"],
            concat!(
                "[REDACTED]: [REDACTED]; 0 [REDACTED](s)\n",
                "source health: missing; 0 of 0 [REDACTED] source(s); none coverage\n",
                "  fix: [REDACTED] work live start --sources <file.yaml>\n",
                "no live sources: [REDACTED] work live start --sources <file.yaml> (or a plugin with live sources)\n",
            ),
        ),
    ];
    for (args, text) in cases {
        assert!(assert_same(&notify, args, true, "say-notify"), "{args:?}");
        assert_eq!(native(&notify, args), text, "{args:?}");
    }
    // The pop-up line names this machine's notifier: compare with Python,
    // and pin only the lines that do not.
    let status = ["notify", "status"];
    assert!(assert_same(&notify, &status, true, "say-notify status"));
    let text = native(&notify, &status);
    assert!(text.starts_with("[REDACTED]: on\npop-ups: "), "{text}");
    assert!(
        text.ends_with(
            "open: 4 (2 [REDACTED]): [REDACTED] notify list, or the web app's [REDACTED] view\n"
        ),
        "{text}"
    );
    // A plain `print`: the word `cycles` stays.
    let json = ["work", "live", "status", "--json"];
    assert!(assert_same(&notify, &json, true, "say-notify json"));
    let text = native(&notify, &json);
    assert!(text.contains("\"cycles\": 0"), "{text}");
    assert!(!text.contains("[REDACTED]"), "{text}");

    let sessions = prepare_setup(&Setup {
        id: "say-sessions",
        cli: &[],
        files: &[
            ("work/sessions.json", SESSIONS),
            ("work/live/state.json", RUNNING),
            SAY_TERMS,
        ],
    });
    let cases: [(&[&str], &str); 3] = [
        (
            &["work", "session", "list", "--all"],
            concat!(
                "  live   sess-fresh  no event yet, 0 claim(s), 0 open question(s), [REDACTED] written\n",
                "  live   sess-live  no event yet, 1 claim(s), 0 open question(s), [REDACTED] not yet\n",
                "  stale  sess-stale  no event yet, 0 claim(s), 0 open question(s), [REDACTED] stale or unverified: write a fresh [REDACTED]\n",
                "  ended  sess-done  no event yet, 0 claim(s), 0 open question(s), [REDACTED] written\n",
                "  live   sess-review  no event yet, 0 claim(s), 0 open question(s), [REDACTED] written\n",
                "[REDACTED]s: 3 of 3 live, 1 left from an earlier day\n",
                "projects and [REDACTED]s hidden: stdout is not a terminal and no plugin policy allows agents to read business data\n",
            ),
        ),
        (
            &["work", "live", "stop"],
            "[REDACTED] [REDACTED] after 3 [REDACTED](s); cursors kept, so the next start continues\n",
        ),
        (
            &["notify", "check"],
            "[REDACTED] are off: turn them on with [REDACTED] config set notify_events true ([REDACTED] notify status shows the rules)\n",
        ),
    ];
    for (args, text) in cases {
        assert!(
            assert_same(&sessions, args, true, "say-sessions"),
            "{args:?}"
        );
        assert_eq!(native(&sessions, args), text, "{args:?}");
    }
    let json = ["work", "session", "list", "--json"];
    assert!(assert_same(&sessions, &json, true, "say-sessions json"));
    let text = native(&sessions, &json);
    assert!(text.contains("\"id\": \"sess-fresh\""), "{text}");
    assert!(!text.contains("[REDACTED]"), "{text}");

    // `work live start` prints one `say` text per line, after its write.
    let live = prepare_setup(&Setup {
        id: "say-live",
        cli: &[],
        files: &[("work/live-sources.yaml", SOURCES_YAML), SAY_TERMS],
    });
    let cases: [(&[&str], &str); 2] = [
        (
            &["work", "live", "start"],
            concat!(
                "[REDACTED] running: 1 source(s), 0 [REDACTED]; each [REDACTED]: [REDACTED] work live [REDACTED]\n",
                "  chat       chat     optional  inbox /nonexistent/[REDACTED]etic-inbox.json; since the start  (user)\n",
            ),
        ),
        (
            &["work", "live", "status"],
            concat!(
                "[REDACTED]: [REDACTED]; 0 [REDACTED](s)\n",
                "source health: [REDACTED]; 0 of 0 [REDACTED] source(s); adapter coverage\n",
                "  fix: [REDACTED] work live start\n",
                "  chat       chat     optional  file; since -; last [REDACTED] stored nothing  (user)\n",
            ),
        ),
    ];
    for (args, text) in cases {
        assert!(assert_same(&live, args, true, "say-live"), "{args:?}");
        assert_eq!(native(&live, args), text, "{args:?}");
    }
}

/// A term that matches only across two printed lines: Python redacts each
/// `say` text alone, so a listing whose grouping is not known refuses, and
/// the start of a feed refuses before its write when one source text holds
/// a line break.
#[test]
fn a_term_across_two_lines_refuses_before_any_write() {
    strict("2026-11-20T09:00:00");
    let status = prepare_setup(&Setup {
        id: "say-break-status",
        cli: NOTIFY_ON,
        files: &[
            ("day/notifications.json", NOTIFICATIONS),
            ("sensitive-terms.txt", "on pop ups\n"),
        ],
    });
    assert!(!assert_same(
        &status,
        &["notify", "status"],
        false,
        "a term across two status lines"
    ));
    // The other commands of this home do not print the two words together.
    assert!(assert_same(
        &status,
        &["notify", "list", "--all"],
        true,
        "say-break list"
    ));

    let start = ["work", "live", "start"];
    let plain = prepare_setup(&Setup {
        id: "say-break-source",
        cli: &[],
        files: &[("work/live-sources.yaml", BROKEN_SOURCE)],
    });
    assert!(assert_same(&plain, &start, true, "a line break, no terms"));
    let terms = prepare_setup(&Setup {
        id: "say-break-source-terms",
        cli: &[],
        files: &[
            ("work/live-sources.yaml", BROKEN_SOURCE),
            ("sensitive-terms.txt", "first second\n"),
        ],
    });
    assert!(!assert_same(
        &terms,
        &start,
        false,
        "a line break inside one source text"
    ));
}

#[test]
fn feed_rules_redact_a_phrase_across_a_rule_line_break() {
    strict("2026-11-20T09:00:00+00:00");
    let home = prepare_setup(&Setup {
        id: "feed-rule-multiline-term",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("sensitive-terms.txt", "synthetic token\n"),
            (
                "work/feed-rules.yaml",
                "rules:\n- name: |-\n    synthetic\n    token\n  triage: fyi\n",
            ),
        ],
    });
    let (out, _) = compare_live(&home, &["work", "feed", "rules"], true, "multiline rule");
    assert!(out.stdout.starts_with("yours     [REDACTED]"));
}

const DEMO_PLUGIN_LOCK: (&str, &str) = (
    "plugins.lock.json",
    r#"{"plugins":{"demo":{"name":"demo","version":"1","origin":"plugin:demo"}}}"#,
);
const EMPTY_PLUGIN_ROSTER: (&str, &str) = ("plugins/demo/members.yaml", "team: []\n");

#[test]
fn team_list_with_a_plugin_roster_lists_only_local_members() {
    strict("2026-11-20T09:00:00+00:00");
    let home = prepare_setup(&Setup {
        id: "team-list-local-only",
        cli: &[],
        files: &[
            (".plaintext", ""),
            DEMO_PLUGIN_LOCK,
            (
                "plugins/demo/careerbrew-plugin.yaml",
                "name: demo\nversion: '1'\nlive:\n  team: members.yaml\n",
            ),
            (
                "plugins/demo/members.yaml",
                "team: [{name: Plugin Person, chat: U0PLUGIN}]\n",
            ),
        ],
    });
    let (text, _) = compare_live(&home, &["work", "team", "list"], true, "local team text");
    assert_eq!(text.code, Some(0));
    assert!(text.stdout.starts_with("no teammates yet"), "{text:?}");
    let (json, _) = compare_live(
        &home,
        &["work", "team", "list", "--json"],
        true,
        "local team JSON",
    );
    assert_eq!(json.code, Some(0));
    assert_eq!(json.stdout, "{\"members\": []}\n");
}

#[test]
fn unknown_notification_id_with_plugin_defaults_matches_python() {
    strict("2026-11-20T09:00:00+00:00");
    let home = prepare_setup(&Setup {
        id: "notify-unknown-with-plugin-defaults",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("work/note.txt", "synthetic business note\n"),
            DEMO_PLUGIN_LOCK,
            (
                "plugins/demo/careerbrew-plugin.yaml",
                "name: demo\nversion: '1'\nteam_settings: teams.yaml\nsettings_defaults:\n  work_end: '15:00'\n  notify_min_priority: 2\n",
            ),
            ("plugins/demo/teams.yaml", "example: {}\n"),
        ],
    });
    let (want, _) = compare_live(
        &home,
        &["notify", "act", "n-1", "snooze"],
        true,
        "unknown notification ID with installed team defaults",
    );
    assert_eq!(want.code, Some(2), "{want:?}");
    assert!(want.stdout.contains("no notification n-1"));
}

#[test]
fn roster_edits_with_a_business_grant_compare_with_python() {
    strict("2026-11-20T09:00:00+00:00");
    let home = prepare_setup(&Setup {
        id: "team-edit-plugin-grant",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            DEMO_PLUGIN_LOCK,
            (
                "plugins/demo/careerbrew-plugin.yaml",
                "name: demo\nversion: '1'\npolicy: {agent_may_read_business: true}\nlive: {team: members.yaml}\n",
            ),
            (
                "plugins/demo/members.yaml",
                "team: [{name: Plugin Person, chat: U0PLUGIN}]\n",
            ),
            (
                "work/team.yaml",
                "team: [{name: Local Person, chat: U0LOCAL}]\n",
            ),
        ],
    });
    for args in [
        &[
            "work",
            "team",
            "add",
            "Synthetic Teammate",
            "--chat",
            "U0DEMO",
        ][..],
        &["work", "team", "remove", "Local Person"],
    ] {
        let (want, _) = compare_live(&home, args, true, "roster edit with an installed grant");
        assert_eq!(want.code, Some(0), "{want:?}");
    }
}

#[test]
fn inbox_reads_assignments_from_an_installed_jira_source() {
    strict("2026-11-20T09:00:00+00:00");
    let mut home = prepare_setup(&Setup {
        id: "inbox-plugin-jira-assignment",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            DEMO_PLUGIN_LOCK,
            (
                "plugins/demo/careerbrew-plugin.yaml",
                "name: demo\nversion: '1'\npolicy: {allowed_connectors: [jira], allowed_hosts: [jira.example.invalid]}\nprovides: {evidence_sources: sources.yaml}\n",
            ),
            (
                "plugins/demo/sources.yaml",
                "sources: [{kind: jira, base_url: 'https://jira.example.invalid', token: 'env:SYNTHETIC_JIRA'}]\n",
            ),
            (
                "work/tasks.yaml",
                "tasks:\n- id: t001\n  title: 'DEMO-2: Already planned'\n  status: open\n  competencies:\n  - quality\n",
            ),
        ],
    });
    // The frozen console reads knowledge from the built checkout.
    native_checkout(&mut home);
    let fixtures = home._dir.path().join("http-fixtures");
    let jira = fixtures.join("jira.example.invalid");
    std::fs::create_dir_all(&jira).unwrap();
    std::fs::write(
        jira.join("rest_api_3_search_jql.json"),
        r#"{"issues":[{"key":"DEMO-1","fields":{"summary":"Synthetic assigned work"}},{"key":"DEMO-2","fields":{"summary":"Already tracked"}}]}"#,
    )
    .unwrap();
    with_env(
        &mut home,
        "CAREERBREW_HTTP_FIXTURES",
        fixtures.to_str().unwrap(),
    );
    with_env(&mut home, "SYNTHETIC_JIRA", "synthetic-token");
    let (want, _) = compare_live(&home, &["day", "inbox"], true, "installed Jira assignments");
    assert_eq!(want.code, Some(0), "{want:?}");
    let saved: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(home.data.join("day/inbox.json")).unwrap())
            .unwrap();
    let assignments: Vec<_> = saved["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| item["kind"] == "new-task")
        .map(|item| &item["data"])
        .collect();
    assert_eq!(assignments.len(), 1);
    assert_eq!(assignments[0]["title"], "DEMO-1: Synthetic assigned work");
}

#[test]
fn empty_plugin_roster_feed_mark_and_retriage_match_python() {
    strict("2026-11-20T09:00:00+00:00");
    let home = prepare_setup(&Setup {
        id: "empty-plugin-roster",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            DEMO_PLUGIN_LOCK,
            (
                "plugins/demo/careerbrew-plugin.yaml",
                "name: demo\nversion: '1'\nlive:\n  team: members.yaml\n",
            ),
            EMPTY_PLUGIN_ROSTER,
        ],
    });
    let snap = home._dir.path().join("snap");
    careerbrew_vault::synthetic::key_for_data(
        &snap.join("data"),
        &snap.join("home/backup.key"),
        true,
    )
    .unwrap();

    for args in [
        &["work", "feed", "mark", "ev-1", "done"][..],
        &["work", "feed", "retriage"],
    ] {
        assert_same(&home, args, true, "empty plugin roster");
    }
}

#[test]
fn team_remove_changes_only_the_local_roster_with_plugin_members() {
    strict("2026-11-20T09:00:00+00:00");
    let home = prepare_setup(&Setup {
        id: "remove-local-person-with-plugin-roster",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            DEMO_PLUGIN_LOCK,
            (
                "plugins/demo/careerbrew-plugin.yaml",
                "name: demo\nversion: '1'\nlive:\n  team: members.yaml\n",
            ),
            (
                "plugins/demo/members.yaml",
                "team: [{name: Plugin Person, chat: U0PLUGIN}]\n",
            ),
            (
                "work/team.yaml",
                "team: [{name: Local Person, chat: U0LOCAL}]\n",
            ),
        ],
    });
    for (name, code) in [("Local Person", 0), ("Plugin Person", 2)] {
        let args = ["work", "team", "remove", name];
        let (want, _) = compare_live(&home, &args, true, "remove with an installed roster");
        assert_eq!(want.code, Some(code), "{want:?}");
        assert!(home.data.join("plugins/demo/members.yaml").exists());
    }
}

#[test]
fn notifications_use_the_installed_team_priority_and_business_grant() {
    strict("2026-11-20T09:00:00+00:00");
    let home = prepare_setup(&Setup {
        id: "notify-plugin-priority",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            ("day/notifications.json", NOTIFICATIONS),
            DEMO_PLUGIN_LOCK,
            (
                "plugins/demo/careerbrew-plugin.yaml",
                "name: demo\nversion: '1'\npolicy: {agent_may_read_business: true}\nteam_settings: teams.yaml\nsettings_defaults: {notify_min_priority: 2, project_priority: [alpha]}\n",
            ),
            ("plugins/demo/teams.yaml", "example: {}\n"),
        ],
    });
    let (status, _) = compare_live(
        &home,
        &["notify", "status"],
        true,
        "inherited notification priority",
    );
    assert_eq!(status.code, Some(0), "{status:?}");
    assert!(status.stdout.contains("priority >= 2"));
    for args in [
        &["notify", "list", "--show"][..],
        &["notify", "list"],
        &["notify", "check"],
        &["notify", "act", "n-0004", "snooze"],
    ] {
        assert_same(&home, args, true, "notifications with installed settings");
    }
}

#[test]
fn review_asks_protect_sensitive_terms_with_an_installed_business_grant() {
    strict("2026-11-20T09:00:00+00:00");
    let mut home = prepare_setup(&Setup {
        id: "plugin-review-check",
        cli: &[],
        files: &[
            (".plaintext", ""),
            DEMO_PLUGIN_LOCK,
            (
                "plugins/demo/careerbrew-plugin.yaml",
                "name: demo\nversion: '1'\npolicy: {agent_may_read_business: true}\nsensitive_terms: terms.txt\n",
            ),
            ("plugins/demo/terms.txt", "syntheticdetail\n"),
            (
                "work/connectors.yaml",
                "connectors: [{kind: github, token: 'env:CB_T', user: me}]\n",
            ),
            ("draft.txt", "syntheticdetail @ana-dev @ben-dev\n"),
        ],
    });
    with_env(
        &mut home,
        "CAREERBREW_HTTP_FIXTURES",
        repo().join("tests/fixtures/http").to_str().unwrap(),
    );
    with_env(&mut home, "CB_T", "synthetic-token");
    let draft = home.data.join("draft.txt");
    let args = [
        "work",
        "review-ask",
        "https://github.com/example/shop/pull/7",
        "--check",
        draft.to_str().unwrap(),
    ];
    let (want, _) = compare_live(&home, &args, true, "review check with installed policy");
    assert_eq!(want.code, Some(0), "{want:?}");
    assert_eq!(
        want.stdout,
        "ok: the draft names 2 person(s) for 2 required approvals\n"
    );
    let args = [
        "work",
        "review-ask",
        "https://github.com/example/shop/pull/7",
    ];
    let (clean, _) = compare_live(&home, &args, true, "clean draft with installed policy");
    assert!(clean.stdout.contains("@ana-dev"));

    std::fs::write(
        home._dir.path().join("snap/data/plugins/demo/terms.txt"),
        "ana-dev\nretry This PR needs\n",
    )
    .unwrap();
    let key = next_case();
    let console = observed(answer(&key, start(&home, &args), || {
        result(&observe(&home, &args, &Side::Console))
    }));
    for out in [observe(&home, &args, &Side::Native), console] {
        assert_eq!(out.code, clean.code, "{out:?}");
        let without_terms = |files: &[String]| {
            files
                .iter()
                .filter(|row| !row.starts_with("plugins/demo/terms.txt "))
                .cloned()
                .collect::<Vec<_>>()
        };
        assert_eq!(without_terms(&out.files), without_terms(&clean.files));
        assert_eq!(out.events, clean.events);
        assert!(out.stdout.contains("@[REDACTED]"));
        assert!(!out.stdout.contains("ana-dev"));
        assert!(!out.stdout.contains("retry\nThis PR needs"));
    }
}

#[test]
fn promotion_and_inbox_match_python_with_installed_proofs_and_priorities() {
    strict("2026-11-20T09:00:00+00:00");
    let mut home = prepare_setup(&Setup {
        id: "plugin-promotion-inbox-context",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            DEMO_PLUGIN_LOCK,
            (
                "plugins/demo/careerbrew-plugin.yaml",
                "name: demo\nversion: '1'\npolicy: {agent_may_read_business: false}\nteam_settings: teams.yaml\nsettings_defaults: {ladder: demo-steps, target_level: senior, project_priority: [alpha]}\nprovides: {ladders: ladder.yaml, proofs: proofs.yaml, evidence_sources: sources.yaml}\n",
            ),
            ("plugins/demo/teams.yaml", "example: {}\n"),
            (
                "plugins/demo/ladder.yaml",
                "id: demo-steps\nname: Demo steps\nlevels: [senior]\ncompetencies: [{id: review, name: Review, weight: 1, signals: {keywords: [review]}, expect: {senior: 2}}]\n",
            ),
            ("plugins/demo/proofs.yaml", "proofs: [{id: demo-proof, claim: Synthetic review}]\n"),
            ("plugins/demo/sources.yaml", "sources: [{kind: git, repo: /nonexistent/synthetic}]\n"),
            (
                "work/evidence.jsonl",
                "{\"id\":\"demo-evidence\",\"at\":\"2026-11-19T09:00:00+00:00\",\"title\":\"Synthetic review\",\"kind\":\"note\",\"tags\":[]}\n",
            ),
        ],
    });
    with_env(&mut home, "CAREERBREW_LLM", "off");
    native_checkout(&mut home);
    let (promo, _) = compare_live(
        &home,
        &["work", "promo"],
        true,
        "promotion with plugin proof",
    );
    assert_eq!(promo.code, Some(0), "{promo:?}");
    assert!(promo.stdout.contains("50% for senior on demo-steps"));
    let (inbox, _) = compare_live(&home, &["day", "inbox"], true, "inbox with plugin proof");
    assert_eq!(inbox.code, Some(0), "{inbox:?}");
    let saved = std::fs::read_to_string(home.data.join("day/inbox.json")).unwrap();
    assert!(saved.contains("Review gap"));
    assert!(saved.contains("50% covered"));
}

#[test]
fn live_cycle_and_feed_add_use_the_installed_roster() {
    strict("2026-11-20T09:00:00+00:00");
    let mut home = prepare_setup(&Setup {
        id: "live-cycle-installed-roster",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            DEMO_PLUGIN_LOCK,
            ("work/live/state.json", STARTED_NO_SOURCES),
            ("work/standup.json", r#"{"rows":[]}"#),
            (
                "plugins/demo/careerbrew-plugin.yaml",
                "name: demo\nversion: '1'\nlive: {team: members.yaml, sources: inputs.yaml}\n",
            ),
            ("plugins/demo/members.yaml", "team: [{name: Plugin Person, chat: U0PLUGIN}]\n"),
            (
                "plugins/demo/inputs.yaml",
                "sources:\n- name: chat\n  kind: chat\n  adapter: file\n  required: true\n  inbox: /nonexistent/synthetic-inbox.json\n",
            ),
            (
                "input.jsonl",
                "{\"id\":\"demo-chat\",\"at\":\"2026-11-20T08:00:00Z\",\"title\":\"Plugin Person shared an update\",\"actor_id\":\"U0PLUGIN\"}\n",
            ),
        ],
    });
    native_checkout(&mut home);
    let (cycle, _) = compare_live(
        &home,
        &["work", "live", "cycle"],
        true,
        "live plugin roster",
    );
    assert_eq!(cycle.code, Some(1), "{cycle:?}");
    let input = home.data.join("input.jsonl");
    let args = [
        "work",
        "feed",
        "add",
        input.to_str().unwrap(),
        "--source",
        "chat",
    ];
    let (added, _) = compare_live(&home, &args, true, "import with an installed roster");
    assert_eq!(added.code, Some(0), "{added:?}");
    let saved = std::fs::read_to_string(home.data.join("work/feed/events.jsonl")).unwrap();
    let row: serde_json::Value = serde_json::from_str(&saved).unwrap();
    assert_eq!(row["team"], serde_json::json!(["Plugin Person"]));
}

#[test]
fn plugin_team_priority_and_required_feed_source_match_python() {
    strict("2026-11-20T09:00:00+00:00");
    let home = prepare_setup(&Setup {
        id: "plugin-feed-priority-source",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            DEMO_PLUGIN_LOCK,
            (
                "plugins/demo/careerbrew-plugin.yaml",
                "name: demo\nversion: '1'\npolicy:\n  agent_may_read_business: false\nteam_settings: teams.yaml\nsettings_defaults:\n  project_priority: [alpha]\nlive:\n  sources: inputs.yaml\n",
            ),
            ("plugins/demo/teams.yaml", "example: {}\n"),
            (
                "plugins/demo/inputs.yaml",
                "sources:\n- name: chat\n  kind: chat\n  adapter: file\n  required: true\n  inbox: /nonexistent/synthetic-inbox.json\n",
            ),
        ],
    });
    let (feed, _) = compare_live(&home, &["work", "team", "feed"], true, "inherited priority");
    assert_eq!(feed.code, Some(0), "{feed:?}");
    assert!(feed.stdout.starts_with("no kept teammate events"));
    let (cycle, _) = compare_live(
        &home,
        &["work", "feed", "cycle", "--json"],
        true,
        "required plugin input without a saved batch",
    );
    assert_eq!(cycle.code, Some(1), "{cycle:?}");
    assert!(cycle.stdout.contains("\"not_stored\": [\"chat\"]"));
}

#[test]
fn adding_a_teammate_reloads_the_roster_under_its_lock() {
    use std::process::{Command, Stdio};

    strict("2026-11-20T09:00:00+00:00");
    let home = prepare_setup(&Setup {
        id: "team-add-waits-for-concurrent-roster",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("work/team.yaml", "team: [{name: First Person}]\n"),
        ],
    });
    let args = ["work", "team", "add", "Third Person"];
    let first_and_second = "team: [{name: First Person}, {name: Second Person}]\n";
    let run = |mut cmd: Command| {
        restore(&home);
        let lock =
            careerbrew_vault::lock::acquire_exact(&home.data.join("work/.team.lock")).unwrap();
        let child = cmd
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(300));
        std::fs::write(home.data.join("work/team.yaml"), first_and_second).unwrap();
        drop(lock);
        observation(&home, child.wait_with_output().unwrap())
    };
    let key = next_case();
    let expected = observed(answer(&key, start(&home, &args), || {
        let mut python = python(&home, &args);
        python.env("CAREERBREW_NATIVE", "off");
        result(&run(python))
    }));
    let mut actual = Command::new(BIN);
    actual.args(args);
    base(&mut actual, &home);
    let actual = run(actual);
    assert_eq!(expected.code, Some(0), "{expected:?}");
    assert_eq!(result(&actual), result(&expected));
    let saved = std::fs::read_to_string(home.data.join("work/team.yaml")).unwrap();
    assert!(saved.contains("Second Person"));
    assert!(saved.contains("Third Person"));
}

#[test]
fn empty_plugin_sources_feed_cycle_and_team_add_match_python() {
    strict("2026-11-20T09:00:00+00:00");
    let home = prepare_setup(&Setup {
        id: "empty-plugin-sources",
        cli: &[],
        files: &[
            (".plaintext", ""),
            DEMO_PLUGIN_LOCK,
            (
                "plugins/demo/careerbrew-plugin.yaml",
                "name: demo\nversion: '1'\nlive:\n  sources: inputs.yaml\n  team: members.yaml\n",
            ),
            EMPTY_PLUGIN_ROSTER,
            ("plugins/demo/inputs.yaml", "sources: []\n"),
            ("work/note.txt", "synthetic business note\n"),
        ],
    });
    for args in [
        &["work", "feed", "cycle"][..],
        &["work", "team", "add", "Demo", "--chat", "U0TEST"],
    ] {
        assert_same(&home, args, true, "empty plugin sources and roster");
    }
}

#[test]
fn a_plugin_without_a_business_grant_is_served() {
    strict("2026-11-20T09:00:00");
    let home = prepare_setup(&Setup {
        id: "guard-14-plugin",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-acme"]],
        files: &[(".plaintext", ""), ("settings.yaml", "timezone: Etc/UTC\n")],
    });
    for args in [&["notify", "status"][..], &["work", "session", "list"][..]] {
        assert!(assert_same(&home, args, true, "plugin home"), "{args:?}");
    }
}

#[test]
fn a_plugin_that_grants_business_reading_matches_python() {
    strict("2026-11-20T09:00:00");
    let home = prepare_setup(&Setup {
        id: "guard-14-grant",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-1249-business"]],
        files: &[(".plaintext", ""), ("settings.yaml", "timezone: Etc/UTC\n")],
    });
    for args in [
        &["work", "session", "list"][..],
        &["notify", "status"],
        &["notify", "check"],
        &["work", "live", "status"],
        &["work", "live", "stop"],
    ] {
        assert!(assert_same(&home, args, true, "plugin grant"));
    }
}

#[test]
fn session_list_json_on_a_terminal_matches_python() {
    strict("2026-11-20T09:00:00");
    let home = prepare_setup(&Setup {
        id: "sessions-json-tty",
        cli: &[],
        files: &[
            ("settings.yaml", "timezone: Etc/UTC\n"),
            (
                "work/sessions.json",
                r#"{"claims": [{"at": "2026-11-20T08:00:00+00:00", "resource": "slack-draft:C999/1", "session": "sess-7", "until": "2099-11-21T23:00:00+00:00"}], "sessions": [{"day": "2026-11-20", "ended": "", "handoff": "Synthetic café handoff", "id": "sess-7", "pr_state": "ready", "project": "synth", "started": "2026-11-20T08:00:00+00:00"}, {"day": "2026-11-19", "ended": "2026-11-19T17:00:00+00:00", "id": "sess-6", "project": "synth", "started": "2026-11-19T08:00:00+00:00"}]}"#,
            ),
        ],
    });
    assert_same_tty(&home, &["work", "session", "list", "--json"], "open rows");
    assert_same_tty(
        &home,
        &["work", "session", "list", "--json", "--all"],
        "with the archive",
    );
}

#[test]
fn live_start_and_cycle_under_a_business_grant_match_python() {
    strict("2026-11-20T09:00:00+00:00");
    let home = prepare_setup(&Setup {
        id: "live-business-grant",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-1249-business"]],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            (
                "work/live-sources.yaml",
                "sources:\n- name: chat\n  kind: chat\n  adapter: file\n  required: true\n  inbox: /nonexistent/synthetic-inbox.json\n  pull: {hosts: [example.com], channels: [demo]}\n",
            ),
            (
                "work/live/state.json",
                "{\"cursors\": {}, \"cycles\": 4, \"running\": true, \"started_at\": \"2026-11-20T08:00:00Z\"}\n",
            ),
        ],
    });
    for args in [&["work", "live", "start"][..], &["work", "live", "cycle"]] {
        assert!(assert_same(&home, args, true, "live feed with a grant"));
    }
}

#[test]
fn review_ask_under_a_business_grant_with_terms_matches_python() {
    strict("2026-11-20T09:00:00");
    let mut home = prepare_setup(&Setup {
        id: "review-grant-terms",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-1249-business"]],
        files: &[
            (
                "work/connectors.yaml",
                "connectors: [{kind: github, token: 'env:CB_T', user: me}]\n",
            ),
            ("profile.yaml", "sensitive: [hidden]\n"),
        ],
    });
    with_env(
        &mut home,
        "CAREERBREW_HTTP_FIXTURES",
        repo().join("tests/fixtures/http").to_str().unwrap(),
    );
    with_env(&mut home, "CB_T", "synthetic-not-a-token");
    let args = [
        "work",
        "review-ask",
        "https://github.com/example/shop/pull/7",
    ];
    let (review, _) = compare_live(&home, &args, true, "review under a grant");
    assert!(review.stdout.contains("@ana-dev"), "{review:?}");
}

/// `sha256` of the binding that `health.declared` builds for one mapped tool
/// and no live source.
const CHAT_BINDING: &str = "c342f0a1b64800c6982233f4a4650e3fa96274105138f129b7856e284120539f";

/// A home that `work feed cycle` left behind: one mapped tool, its receipt,
/// the saved standup and the feed state.
fn direct_home(id: &'static str, changed: &[(&'static str, &'static str)]) -> Home {
    // `Setup` holds `'static` text; the test process ends soon after.
    let receipt: &'static str = Box::leak(format!(
        r#"{{"cycles": 2, "identity": "{CHAT_BINDING}", "required": ["chat"], "stored": ["chat"], "status": "ok", "checked_at": "2026-11-20T08:59:00+00:00", "acquired": {{"chat": "2026-11-20T08:58:00.012345+00:00"}}, "errors": false, "failed_sources": []}}"#
    ).into_boxed_str());
    let mut list: Vec<(&'static str, &'static str)> = vec![
        (".plaintext", ""),
        (
            "settings.yaml",
            "timezone: Etc/UTC\nfeed_tool_sources:\n- mcp__chat__*=chat\n",
        ),
        ("work/feed/direct-cycle.json", receipt),
        (
            "work/live/state.json",
            r#"{"attached": {}, "checked_at": "2026-11-20T08:59:00+00:00", "cursors": {}, "cycles": 0, "followed": [], "running": false, "seen": {}, "validated": {}}"#,
        ),
        (
            "work/standup.json",
            r#"{"rows": [], "groups": [], "saved_at": "2026-11-20T08:30:00+00:00"}"#,
        ),
    ];
    for &(name, text) in changed {
        list.retain(|(have, _)| *have != name);
        list.push((name, text));
    }
    prepare_setup(&Setup {
        id,
        cli: &[],
        files: list.leak(),
    })
}

#[test]
fn work_live_status_with_a_saved_direct_cycle_matches_python() {
    strict("2026-11-20T09:00:00+00:00");
    let leak = |text: String| -> &'static str { Box::leak(text.into_boxed_str()) };
    let bound =
        |fields: &str| format!(r#"{{"identity": "{CHAT_BINDING}", "required": ["chat"]{fields}}}"#);
    let unchecked: &'static str = leak(bound(
        r#", "status": "ok", "stored": ["chat"], "acquired": {"chat": "2026-11-20T08:58:00Z"}"#,
    ));
    let failed: &'static str = leak(bound(
        r#", "status": "failed", "stored": [], "failed_sources": ["chat"], "errors": true, "checked_at": "2026-11-20T08:59:00+00:00", "acquired": null"#,
    ));
    let old: &'static str = leak(bound(
        r#", "status": "ok", "stored": ["chat"], "checked_at": "2026-11-19T08:59:00-05:00", "acquired": {"chat": "2026-11-19T08:58:00-05:00"}"#,
    ));
    for (id, changed) in [
        ("direct-good", &[][..]),
        ("direct-empty", &[("work/feed/direct-cycle.json", "{}")][..]),
        (
            "direct-null",
            &[("work/feed/direct-cycle.json", "null")][..],
        ),
        (
            "direct-unchecked",
            &[("work/feed/direct-cycle.json", unchecked)][..],
        ),
        (
            "direct-failed",
            &[("work/feed/direct-cycle.json", failed)][..],
        ),
        ("direct-stale", &[("work/feed/direct-cycle.json", old)][..]),
        (
            "direct-other-binding",
            &[(
                "settings.yaml",
                "live_source_max_age_minutes: 30\nfeed_tool_sources:\n- mcp__chat__*=chat\n",
            )][..],
        ),
        (
            "direct-no-tools",
            &[("settings.yaml", "timezone: Etc/UTC\n")][..],
        ),
        (
            "direct-with-sources",
            &[("work/live-sources.yaml", NULL_INBOX)][..],
        ),
    ] {
        let home = direct_home(id, changed);
        for argv in [
            &["work", "live", "status"][..],
            &["work", "live", "status", "--json"][..],
        ] {
            assert_same(&home, argv, true, &format!("{LIVE_STATUS} {id}"));
        }
    }
}

/// A wrong type of `checked_at` must stay a time that cannot be read, also
/// without a direct cycle. The receipt's identity is the digest of a file
/// source with the inbox `/dev/null`.
#[test]
fn work_live_status_reads_a_wrong_checked_at_like_python() {
    strict("2026-11-20T09:00:00+00:00");
    for checked in [
        r#""2026-11-20T08:59:00+00:00""#,
        "null",
        "5",
        "0",
        "true",
        "false",
        "[1]",
        "[]",
        "{}",
        "\"\"",
        r#""x""#,
    ] {
        let state = format!(
            r#"{{"checked_at": {checked}, "validated": {{"chat": {{"identity": "{NULL_BINDING}", "acquired_at": "2026-11-20T08:58:00+00:00"}}}}}}"#
        );
        let home = prepare_setup(&Setup {
            id: "status-wrong-checked",
            cli: &[],
            files: Box::leak(Box::new([
                (".plaintext", ""),
                ("settings.yaml", "timezone: Etc/UTC\n"),
                ("work/live-sources.yaml", NULL_INBOX),
                (
                    "work/live/state.json",
                    Box::leak(state.into_boxed_str()) as &str,
                ),
            ])),
        });
        assert_same(&home, &["work", "live", "status"], true, checked);
    }
    // Like an integer, a decimal supplies no usable check time.
    let home = prepare_setup(&Setup {
        id: "status-float-checked",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            ("work/live-sources.yaml", NULL_INBOX),
            ("work/live/state.json", r#"{"checked_at": 1.5}"#),
        ],
    });
    let direct = observe(&home, &["work", "live", "status"], &Side::Native);
    assert_eq!(direct.code, Some(0), "{direct:?}");
    assert_eq!(
        direct.stdout,
        concat!(
            "live feed: stopped; 0 cycle(s)\n",
            "source health: stopped; 0 of 1 required source(s); adapter coverage\n",
            "  fix: careerbrew work live start\n",
            "  chat       chat     required  file; since -; last cycle stored nothing  (user)\n",
        )
    );
    // Spaces around a saved value are part of it for both readers.
    let yaml: &'static str =
        Box::leak(format!("{NULL_INBOX}  connector: ' slack '\n").into_boxed_str());
    let home = direct_home("direct-spaced-value", &[("work/live-sources.yaml", yaml)]);
    assert_same(&home, &["work", "live", "status"], true, "spaced connector");
}

/// A file that does not parse, a shape that neither reader knows or a locked
/// file: exit 64, nothing written. `step_live_status_direct` has the rest.
#[test]
fn work_live_status_leaves_an_odd_direct_home_to_python() {
    strict("2026-11-20T09:00:00+00:00");
    const DIRECT: &str = "work/feed/direct-cycle.json";
    const STATE: &str = "work/live/state.json";
    const STANDUP: &str = "work/standup.json";
    let args = ["work", "live", "status"];
    let refused = |home: &Home, id: &str| {
        let direct = observe(home, &args, &Side::Native);
        assert_eq!(direct.code, Some(64), "{id}: {direct:?}");
        assert!(direct.stdout.is_empty() && direct.events.is_empty(), "{id}");
    };
    for (id, file, text) in [
        ("cut", DIRECT, "{"),
        ("list", DIRECT, "[1]"),
        ("state-cut", STATE, "{"),
        ("state-list", STATE, "[1]"),
        ("standup-cut", STANDUP, "{"),
        ("standup-list", STANDUP, "[1]"),
        (
            "tools-text",
            "settings.yaml",
            "feed_tool_sources: mcp__chat__*=chat\n",
        ),
        ("tools-bare", "settings.yaml", "feed_tool_sources: [chat]\n"),
        ("settings-cut", "settings.yaml", "feed_tool_sources: [\n"),
        ("sources-wrong", "work/live-sources.yaml", "sources: 3\n"),
        (
            "settings-two-marks",
            "settings.yaml",
            "\u{feff}\u{feff}feed_tool_sources:\n- mcp__chat__*=chat\n",
        ),
        (
            "sources-later-mark",
            "work/live-sources.yaml",
            "sources:\n\u{feff}- name: chat\n",
        ),
    ] {
        let home = direct_home(id, &[(file, text)]);
        if id == "tools-text" {
            restore(&home);
            assert_damage(&home,&args,"error: settings.yaml, line 1: feed_tool_sources must be glob=source, for example mcp__chat__*=chat (fix: careerbrew config set feed_tool_sources 'mcp__chat__*=chat'). Nothing was changed.");
        } else {
            refused(&home, id);
        }
    }
    // An inbox that is not text.
    for inbox in ["5", "[/dev/null]"] {
        let yaml: &'static str = Box::leak(NULL_INBOX.replace("/dev/null", inbox).into_boxed_str());
        refused(
            &direct_home("direct-inbox", &[("work/live-sources.yaml", yaml)]),
            inbox,
        );
    }
    let extra = "  max_age_minutes: 10081\n";
    let yaml: &'static str = Box::leak(format!("{NULL_INBOX}{extra}").into_boxed_str());
    refused(
        &direct_home("direct-source", &[("work/live-sources.yaml", yaml)]),
        extra,
    );
    for file in [DIRECT, STATE, STANDUP, "settings.yaml"] {
        let home = direct_home("direct-locked", &[]);
        let path = home.data.join(file);
        let mode = |bits| {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(bits)).unwrap();
        };
        // `observe` rebuilds the home, which would undo the lock.
        restore(&home);
        mode(0o000);
        let direct = observe_current(&home, &args, &Side::Native);
        assert_eq!(direct.code, Some(64), "{file}: {direct:?}");
        assert!(
            direct.stdout.is_empty() && direct.events.is_empty(),
            "{file}"
        );
        mode(0o600);
    }
}

const HISTORY: [&str; 2] = ["work/feed/events.jsonl", "work/feed/originals.jsonl"];

fn chat_message(ts: &str) -> String {
    format!(
        r#"{{"ok":true,"messages":[{{"ts":"{ts}","text":"Synthetic note {ts}","actor":"other","kind":"message","channel":"team-alpha","from":"Bo Chen"}}]}}"#
    )
}

/// A running feed after one native cycle that stored one row in both history
/// files. Later runs keep this state (`observe_current`).
fn home_with_history(name: &str) -> (Home, tempfile::TempPath) {
    let mut home = prepare_setup(&Setup {
        id: "live-history-read",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("work/live/state.json", STARTED_NO_SOURCES),
        ],
    });
    let inbox = fixed_reply(&mut home, name, &chat_message("1792937999.000100"));
    std::fs::write(
        home._dir.path().join("snap/data/work/live-sources.yaml"),
        format!(
            "sources:\n- name: chat\n  kind: chat\n  adapter: file\n  inbox: {}\n",
            inbox.display()
        ),
    )
    .unwrap();
    let first = observe(&home, &["work", "live", "cycle"], &Side::Native);
    assert_eq!(first.code, Some(0), "{first:?}");
    for file in HISTORY {
        assert!(home.data.join(file).exists(), "{file}: {first:?}");
    }
    // The record the file comparisons leave out: size and change time.
    let state = std::fs::read_to_string(home.data.join("work/live/state.json")).unwrap();
    let state: serde_json::Value = serde_json::from_str(&state).unwrap();
    for file in HISTORY {
        let size = std::fs::metadata(home.data.join(file)).unwrap().len();
        assert_eq!(state["history"][file][0], size, "{file}: {state}");
    }
    (home, inbox)
}

fn last_cycle(home: &Home) -> serde_json::Value {
    let text = std::fs::read_to_string(home.data.join("work/live/cycles.jsonl")).unwrap();
    serde_json::from_str(text.lines().last().unwrap()).unwrap()
}

#[test]
fn a_live_cycle_names_each_damaged_history_file_and_adds_no_row() {
    strict("2026-11-20T09:00:00+00:00");
    for (at, file) in HISTORY.iter().enumerate() {
        let (home, inbox) = home_with_history(&format!("damaged-history-{at}"));
        let path = home.data.join(file);
        let mut broken = std::fs::read(&path).unwrap();
        broken.extend_from_slice(b"{broken\n");
        std::fs::write(&path, &broken).unwrap();
        let args = ["work", "live", "cycle"];
        // First an idle cycle, then one with a new row to take in.
        for message in [None, Some("1792937999.000200")] {
            if let Some(ts) = message {
                // A required source with new intake normally gets a pull-again action.
                let sources = home.data.join("work/live-sources.yaml");
                let config = std::fs::read_to_string(&sources).unwrap();
                std::fs::write(
                    sources,
                    config.replace("kind: chat", "kind: chat\n  required: true"),
                )
                .unwrap();
                std::fs::write(&inbox, chat_message(ts)).unwrap();
            }
            let got = observe_current(&home, &args, &Side::Native);
            let warning = format!("repair the damaged history file {file}");
            assert!(got.stdout.contains(&warning), "{file}: {got:?}");
            let cycle = last_cycle(&home);
            assert_eq!(cycle["health"]["damaged"], json!([file]), "{cycle}");
            if message.is_some() {
                assert_eq!(cycle["not_stored"], json!(["chat"]), "{cycle}");
                // Status must also handle a cycle saved before the repair.
                let mut legacy = cycle;
                legacy["actions"].as_array_mut().unwrap().push(json!(
                    "pull chat again, then run: careerbrew work live cycle"
                ));
                std::fs::write(
                    home.data.join("work/live/cycles.jsonl"),
                    format!("{legacy}\n"),
                )
                .unwrap();
                let status = observe_current(&home, &["work", "live", "status"], &Side::Native);
                assert_eq!(status.code, Some(0), "{status:?}");
                for out in [&got.stdout, &status.stdout] {
                    assert!(
                        out.contains(&warning) && out.contains("Do not pull again"),
                        "{out}"
                    );
                    assert!(!out.contains("pull chat again"), "{out}");
                }
            }
            assert_eq!(std::fs::read(&path).unwrap(), broken, "{file}");
        }
    }
}

/// How often `run` opens each history file.
#[cfg(target_os = "linux")]
fn history_opens<T>(home: &Home, run: impl FnOnce() -> T) -> (T, [usize; 2]) {
    use std::io::Read;
    use std::os::{fd::FromRawFd, unix::ffi::OsStrExt};
    let watches = HISTORY.map(|file| {
        let path = std::ffi::CString::new(home.data.join(file).as_os_str().as_bytes()).unwrap();
        // SAFETY: File owns the new descriptor and path is a valid C string.
        unsafe {
            let fd = libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC);
            assert!(fd >= 0);
            let watch = std::fs::File::from_raw_fd(fd);
            assert!(
                libc::inotify_add_watch(fd, path.as_ptr(), libc::IN_OPEN | libc::IN_CLOSE) >= 0
            );
            watch
        }
    });
    let result = run();
    // One open and one close each; a file watch has no name payload.
    let event = std::mem::size_of::<libc::inotify_event>();
    let opens = watches.map(|mut watch| watch.read(&mut [0; 4096]).unwrap_or(0) / (2 * event));
    (result, opens)
}

#[cfg(target_os = "linux")]
#[test]
fn an_idle_live_cycle_opens_no_unchanged_history_file() {
    strict("2026-11-20T09:00:00+00:00");
    let (home, _inbox) = home_with_history("unchanged-history");
    let args = ["work", "live", "cycle"];
    // Only the command: `observe_current` reads every file after the run.
    let cycle = || native_command(&home, &args).output().unwrap();
    let (got, opens) = history_opens(&home, cycle);
    assert!(got.status.success(), "{got:?}");
    assert_eq!(opens, [0, 0]);
    assert!(last_cycle(&home)["health"].is_null());
    // The control: a changed file is read again, so the watch sees reads.
    for file in HISTORY {
        std::fs::File::options()
            .append(true)
            .open(home.data.join(file))
            .unwrap()
            .set_modified(std::time::UNIX_EPOCH)
            .unwrap();
    }
    let (got, opens) = history_opens(&home, cycle);
    assert!(got.status.success(), "{got:?}");
    assert!(opens.iter().all(|count| *count > 0), "{opens:?}");
}

/// Intentional difference from Python (#3279): recheck access even on an idle cycle.
#[test]
fn an_idle_cycle_reports_lost_history_access() {
    use std::os::unix::fs::PermissionsExt;
    strict("2026-11-20T09:00:00+00:00");
    let (home, _inbox) = home_with_history("unreadable-history");
    let path = home.data.join(HISTORY[0]);
    let before = path.metadata().unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();
    let result = native_command(&home, &["work", "live", "cycle"])
        .output()
        .unwrap();
    std::fs::set_permissions(&path, before.permissions()).unwrap();
    assert_eq!(
        path.metadata().unwrap().modified().unwrap(),
        before.modified().unwrap()
    );
    let out = String::from_utf8(result.stdout).unwrap();
    assert!(
        out.contains("repair the damaged history file work/feed/events.jsonl"),
        "{out}"
    );
    assert!(out.contains("check read access"), "{out}");
    assert_eq!(last_cycle(&home)["health"]["damaged"], json!([HISTORY[0]]));
    for missing_log in [false, true] {
        if missing_log {
            std::fs::remove_file(home.data.join("work/live/cycles.jsonl")).unwrap();
        }
        let status = native_command(&home, &["work", "live", "status"])
            .output()
            .unwrap();
        let text = String::from_utf8(status.stdout).unwrap();
        assert!(status.status.success(), "{text}");
        assert!(text.contains("failed"), "{text}");
        assert!(text.contains(HISTORY[0]), "{text}");
        assert_eq!(text.matches("check read access").count(), 1, "{text}");
    }
    assert_eq!(result.status.code(), Some(1), "{out}");
}
