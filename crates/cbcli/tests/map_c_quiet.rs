//! A quiet project can share a thread with an unrelated ask. The fake
//! notification program records each launch without showing a real pop-up.
mod port_home;

use port_home::Home;
use serde_json::{json, Value};
use std::{fs, os::unix::fs::PermissionsExt};

const TODAY: &str = "2026-10-21T10:00:00+00:00";
const RETURN: &str = "2026-10-23T09:00:00+00:00";

#[test]
fn reopening_a_quiet_project_reuses_the_handoff_on_its_return() {
    for clear in [false, true] {
        let home = Home::new(&[("settings.yaml", "timezone: Etc/UTC\n")]);
        home.ok(TODAY, &["work", "project", "add", "billing"]);
        home.ok(
            TODAY,
            &["work", "session", "open", "billing", "--id", "old"],
        );
        let handoff = "Resume the synthetic invoice review";
        home.ok(TODAY, &["work", "session", "handoff", "old", handoff]);
        home.ok(TODAY, &["work", "session", "end", "old"]);
        let quiet = |date| {
            home.run(
                TODAY,
                &["work", "project", "set", "billing", "--quiet-until", date],
            )
        };
        assert_eq!(quiet("2026-10-23").0, 0);
        let before = home.read("work/projects.yaml");
        let (code, out, err) = quiet("2026-02-30");
        assert_eq!(code, 2, "{out}{err}");
        assert!(out.contains("quiet until must be a date"), "{out}{err}");
        assert_eq!(home.read("work/projects.yaml"), before);
        let listed = |now| home.ok(now, &["work", "project", "list"]);
        assert!(listed(TODAY).contains("quiet until 2026-10-23"));
        assert!(!listed(RETURN).contains("quiet until"));
        let open = [
            "work", "session", "open", "billing", "--id", "new", "--json",
        ];
        let locked = || home.read("work/sessions.json");
        let before = locked();
        let (code, out, err) = home.run(TODAY, &open);
        assert!(
            code != 0 && code != 64 && out.contains("quiet"),
            "{out}{err}"
        );
        assert_eq!(locked(), before);
        let now = if clear {
            assert_eq!(quiet("none").0, 0);
            TODAY
        } else {
            RETURN
        };
        let hidden = home.ok(now, &open);
        assert!(!hidden.contains(handoff), "{hidden}");
        let (code, out, err) = home.run_with(
            now,
            &[("CAREERBREW_NATIVE_STDOUT_TTY", "1")],
            &["work", "session", "open", "billing", "--json"],
        );
        assert_eq!(code, 0, "{out}{err}");
        let shown: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(shown["id"], "new");
        assert_eq!(shown["brief"], handoff);
        let saved: Value = serde_json::from_str(&locked()).unwrap();
        let reopened = saved["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == "new")
            .unwrap();
        assert_eq!(reopened["handoff"], "");
    }
}

#[test]
fn a_question_already_saved_waits_for_the_project_return_date() {
    let home = Home::new(&[("settings.yaml", "timezone: Etc/UTC\n")]);
    home.ok(TODAY, &["work", "project", "add", "billing"]);
    home.ok(
        TODAY,
        &["work", "session", "open", "billing", "--id", "running"],
    );
    home.ok(
        TODAY,
        &[
            "work",
            "session",
            "ask",
            "running",
            "Synthetic decision?",
            "--recheck",
            "https://example.com/decision",
        ],
    );
    home.ok(
        TODAY,
        &[
            "work",
            "project",
            "set",
            "billing",
            "--quiet-until",
            "2026-10-23",
        ],
    );
    let question = || home.read("day/work-2026-10-21.json");
    let stored = question();
    let which: Value = serde_json::from_str(&stored).unwrap();
    let id = &which["questions"][0]["id"];
    let args = ["day", "question", "recheck", "--json"];
    let paused = home.json(TODAY, &args);
    assert_eq!(paused["ask"], json!([]));
    assert_eq!(paused["deferred"], json!([id]));
    assert_eq!(question(), stored);
    let resumed = home.json(RETURN, &args);
    assert_eq!(resumed["ask"][0]["id"], *id);
    assert_eq!(question(), stored);
}

#[test]
fn a_held_project_ask_returns_once_without_hiding_its_shared_thread() {
    let home = Home::new(&[
        ("settings.yaml", "timezone: Etc/UTC\nnotify_events: true\nnotify_backend: alerter\nnotify_quiet_hours: ''\nnotify_batch_minutes: 0\nnotify_min_priority: 1\nproject_priority: ['billing=*invoice*']\n"),
    ]);
    let tool = home.base.join("alerter");
    fs::write(&tool, "#!/bin/sh\necho alert >> \"$HOME/alerts\"\n").unwrap();
    fs::set_permissions(&tool, fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!("{}:/usr/bin:/bin", home.base.display());
    let env = [("PATH", path.as_str()), ("CAREERBREW_NOTIFY", "on")];
    home.ok(TODAY, &["work", "project", "add", "billing"]);
    home.ok(
        TODAY,
        &[
            "work",
            "project",
            "set",
            "billing",
            "--quiet-until",
            "2026-10-23",
        ],
    );
    let events = ["invoice export", "unrelated"].iter().enumerate().map(|(i, title)| {
        json!({"id":format!("slack:C1:{}.0", i+1), "at":format!("2026-10-21T09:3{i}:00Z"),
            "title":title,"source":"slack","kind":"dm","actor":"other","to_me":true,"triage":"act","thread":"shared"}).to_string()
    }).collect::<Vec<_>>().join("\n");
    home.write("work/feed/events.jsonl", &format!("{events}\n"));
    let alert = |now| {
        let (code, out, err) = home.run_with(now, &env, &["notify", "check", "--wait"]);
        assert_eq!(code, 0, "{out}{err}");
        fs::read_to_string(home.base.join("alerts"))
            .unwrap_or_else(|error| panic!("{error}: {out}{err}"))
            .lines()
            .count()
    };
    assert_eq!(alert(TODAY), 1);
    let saved: Value = serde_json::from_str(&home.read("day/notifications.json")).unwrap();
    let popups = saved["popups"].as_array().unwrap();
    assert_eq!(popups.len(), 1);
    let refs = popups[0]["refs"]
        .as_object()
        .unwrap()
        .values()
        .flat_map(|refs| refs.as_array().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(refs, [&json!("slack:C1:2.0")]);
    assert_eq!(alert(RETURN), 2);
    assert_eq!(alert(RETURN), 2);
    let returned: Value = serde_json::from_str(&home.read("day/notifications.json")).unwrap();
    let last = returned["popups"].as_array().unwrap().last().unwrap();
    let refs = last["refs"]
        .as_object()
        .unwrap()
        .values()
        .flat_map(|refs| refs.as_array().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(refs, [&json!("slack:C1:1.0")]);
}

// The detached branch runs current_exe with "present <id>". Here that
// selects this test in the child. Exit without acknowledging the popup.
#[test]
fn present() {
    use std::io::Write;
    let Some(log) = std::env::var_os("CB_TEST_ATTEMPTS") else {
        return;
    };
    let args: Vec<_> = std::env::args().skip(1).collect();
    if let [command, id] = args.as_slice() {
        if command == "present" {
            let mut file = fs::OpenOptions::new()
                .append(true)
                .create(true)
                .open(log)
                .unwrap();
            writeln!(file, "{id}").unwrap();
            std::process::exit(23);
        }
    }
}

#[test]
fn a_popup_reservation_rechecks_the_project_at_delivery() {
    use careerbrew_live::notify;
    use std::{
        sync::mpsc,
        time::{Duration, Instant},
    };

    for mode in [
        "detached",
        "unconfirmed",
        "held",
        "mixed",
        "disabled",
        "spawn-fails",
        "two-presenters",
    ] {
        let home = Home::new(&[(
            "settings.yaml",
            "timezone: Etc/UTC\nnotify_events: true\nnotify_backend: alerter\nnotify_quiet_hours: ''\nnotify_batch_minutes: 0\nnotify_min_priority: 1\nproject_priority: ['billing=*invoice*']\n",
        )]);
        drop(home.front(TODAY));
        let tool = home.base.join("alerter");
        fs::write(
            &tool,
            "#!/bin/sh\necho alert >> \"$HOME/alerts\"\ntries=0; while [ -f \"$HOME/hold\" ] && [ \"$tries\" -lt 400 ]; do sleep 0.025; tries=$((tries+1)); done\n",
        )
        .unwrap();
        // Native hands over when only the owner may run the notifier.
        fs::set_permissions(&tool, fs::Permissions::from_mode(0o755)).unwrap();
        std::env::set_var("PATH", format!("{}:/usr/bin:/bin", home.base.display()));
        std::env::set_var("CAREERBREW_NOTIFY", "on");
        home.ok(TODAY, &["work", "project", "add", "billing"]);
        let ask = |channel: &str, title: &str| {
            json!({
                "id":format!("slack:{channel}:1.0"), "at":"2026-10-21T09:30:00Z",
                "title":title, "source":"slack","kind":"dm","actor":"other","to_me":true,"triage":"act",
                "thread":channel,
            })
        };
        let mut rows = format!("{}\n", ask("C1", "invoice export"));
        if mode == "mixed" {
            rows += &format!("{}\n", ask("C2", "unrelated ask"));
        }
        home.write("work/feed/events.jsonl", &rows);
        if mode == "unconfirmed" {
            let attempts = home.base.join("attempts");
            std::env::set_var("CB_TEST_ATTEMPTS", &attempts);
            let run = || notify::run(&home.data, false, None).unwrap();
            assert_eq!(run()["reason"], "scheduled");
            let state = notify::load(&home.data).unwrap();
            let id = state["popups"][0]["id"].as_str().unwrap();
            let deadline = Instant::now() + Duration::from_secs(10);
            while fs::read_to_string(&attempts).unwrap_or_default().is_empty() {
                assert!(Instant::now() < deadline, "{state}");
                std::thread::sleep(Duration::from_millis(20));
            }
            let view = notify::view(&home.data).unwrap();
            assert!(
                view["items"][0]["popup"]
                    .as_str()
                    .unwrap()
                    .contains("not confirmed"),
                "{view}"
            );
            assert_ne!(run()["reason"], "scheduled");
            std::env::remove_var("CB_TEST_ATTEMPTS");
            assert_eq!(fs::read_to_string(attempts).unwrap(), format!("{id}\n"));
            continue;
        }
        if mode == "detached" {
            let path = format!("{}:/usr/bin:/bin", home.base.display());
            let env = [("PATH", path.as_str()), ("CAREERBREW_NOTIFY", "on")];
            let (code, out, err) = home.run_with(TODAY, &env, &["notify", "check"]);
            assert_eq!(code, 0, "{out}{err}");
            assert!(
                out.contains("scheduled") && out.contains("not yet confirmed"),
                "{out}"
            );
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                let state = notify::load(&home.data).unwrap();
                if state["popups"][0]["launch_state"] == "launched"
                    && fs::read_to_string(home.base.join("alerts"))
                        .is_ok_and(|text| !text.is_empty())
                {
                    break;
                }
                assert!(Instant::now() < deadline, "{state}");
                std::thread::sleep(Duration::from_millis(20));
            }
            assert_eq!(
                fs::read_to_string(home.base.join("alerts")).unwrap(),
                "alert\n"
            );
            continue;
        }
        let (stats, popup) = notify::process(&home.data, None).unwrap();
        let popup = popup.unwrap_or_else(|| panic!("{mode}: {stats}"));
        if mode == "mixed" {
            let ids = popup["ids"].as_array().unwrap();
            assert_eq!(ids.len(), 2, "{popup}");
            assert_ne!(ids[0], ids[1]);
            let saved = notify::load(&home.data).unwrap();
            let reservation = &saved["popups"][0];
            assert_eq!(reservation["id"], popup["id"]);
            assert_eq!(reservation["ids"], popup["ids"]);
            let refs = reservation["refs"].as_object().unwrap();
            assert_eq!(refs.len(), 2);
            for channel in ["C1", "C2"] {
                assert!(refs
                    .values()
                    .any(|r| r == &json!([format!("slack:{channel}:1.0")])));
            }
        }
        let id = popup["id"].as_str().unwrap();
        let quiet = || {
            home.ok(
                TODAY,
                &[
                    "work",
                    "project",
                    "set",
                    "billing",
                    "--quiet-until",
                    "2026-10-23",
                ],
            )
        };
        let alerts = home.base.join("alerts");
        let called = || {
            fs::read_to_string(&alerts)
                .unwrap_or_default()
                .lines()
                .count()
        };
        if mode == "two-presenters" {
            let hold = home.base.join("hold");
            fs::write(&hold, "").unwrap();
            std::thread::scope(|scope| {
                let first = scope.spawn(|| notify::present(&home.data, id));
                let deadline = Instant::now() + Duration::from_secs(5);
                while called() == 0 && Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(10));
                }
                let (done, finished) = mpsc::channel();
                let data = &home.data;
                scope.spawn(move || {
                    let result = notify::present(data, id);
                    done.send(result).unwrap();
                });
                let second = finished.recv_timeout(Duration::from_secs(3));
                let (saved, write_finished) = mpsc::channel();
                let edit = &quiet;
                scope.spawn(move || {
                    let _ = saved.send(edit());
                });
                let edited = write_finished.recv_timeout(Duration::from_secs(3));
                let was_waiting = !first.is_finished();
                fs::remove_file(hold).unwrap();
                first.join().unwrap().unwrap();
                assert!(
                    was_waiting,
                    "the first presenter must still be waiting for a click"
                );
                second
                    .expect("second presenter must finish before click")
                    .unwrap();
                edited.expect("project change must finish before click");
            });
            assert_eq!(called(), 1);
            continue;
        }
        match mode {
            "held" | "mixed" => {
                quiet();
                notify::present(&home.data, id).unwrap();
            }
            "disabled" => {
                std::env::set_var("CAREERBREW_NOTIFY", "off");
                assert!(!notify::deliver(&home.data, &popup, true).unwrap());
            }
            "spawn-fails" => {
                fs::set_permissions(&tool, fs::Permissions::from_mode(0o600)).unwrap();
                assert!(!notify::deliver(&home.data, &popup, true).unwrap());
            }
            _ => unreachable!(),
        }
        let state = notify::load(&home.data).unwrap();
        let items = state["items"].as_array().unwrap();
        let invoice = items
            .iter()
            .find(|row| row["refs"][0] == "slack:C1:1.0")
            .unwrap();
        assert_eq!(invoice["status"], "new", "{mode}: {state}");
        let expected = if matches!(mode, "held" | "mixed") {
            json!("held:project")
        } else {
            Value::Null
        };
        assert_eq!(invoice["popup"], expected, "{mode}: {state}");
        assert_eq!(called(), usize::from(mode == "mixed"));
        if mode == "mixed" {
            let other = items
                .iter()
                .find(|row| row["refs"][0] == "slack:C2:1.0")
                .unwrap();
            assert_eq!(other["popup"], "sent", "{state}");
            let last = state["popups"].as_array().unwrap().last().unwrap();
            assert_eq!(last["ids"].as_array().unwrap().len(), 1, "{state}");
            let refs = last["refs"]
                .as_object()
                .unwrap()
                .values()
                .flat_map(|refs| refs.as_array().unwrap())
                .collect::<Vec<_>>();
            assert_eq!(refs, [&json!("slack:C2:1.0")]);
        }
        if matches!(mode, "disabled" | "spawn-fails") {
            assert_eq!(state["popups"], json!([]), "{mode}: {state}");
        }
    }
}
