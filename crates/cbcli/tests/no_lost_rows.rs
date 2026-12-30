//! A row one command saved is still there after any other command (#3061).
//! Each case starts the second writer between the read and the write of the
//! first one, or stops the first one there.

#[cfg(target_os = "linux")]
mod common;
#[cfg(target_os = "linux")]
#[path = "common/lock_probe.rs"]
mod lock_probe;
mod port_home;

use careerbrew_vault::lock::with_lock;
use port_home::Home;
use std::os::unix::fs::PermissionsExt;
use std::process::Stdio;
use std::time::{Duration, Instant};

const NOW: &str = "2026-12-01T17:00:00+00:00";
const SETTINGS: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\n");
/// Long enough for a command that takes no lock to have written.
const WAIT: Duration = Duration::from_secs(2);

#[test]
fn an_edit_keeps_what_another_command_saved_while_the_editor_was_open() {
    let home = Home::new(&[SETTINGS, ("goals.yaml", "goals: []\n")]);
    let target = home.data.join("goals.yaml");
    let editor = home.base.join("editor.sh");
    let script = format!(
        "#!/bin/sh\nprintf 'goals: [theirs]\\n' > '{}'\nprintf 'goals: [mine]\\n' > \"$1\"\n",
        target.display()
    );
    std::fs::write(&editor, script).unwrap();
    std::fs::set_permissions(&editor, std::fs::Permissions::from_mode(0o755)).unwrap();
    let envs = [("EDITOR", editor.to_str().unwrap())];
    let (code, said) = home.tty(NOW, &envs, &["data", "edit", "goals.yaml"]);
    assert_eq!(home.read("goals.yaml"), "goals: [theirs]\n", "{said}");
    assert!(said.contains("changed while the editor was open"), "{said}");
    assert_eq!(code, 1, "{said}");
}

/// #3309: a profile edit takes the lock of the other profile writers, so it
/// waits for them and then sees what they saved.
#[test]
fn a_profile_edit_waits_for_the_other_profile_writers() {
    let home = Home::new(&[SETTINGS, ("profile.yaml", "name: Alex\n")]);
    let target = home.data.join("profile.yaml");
    let closed = home.base.join("editor-closed");
    let editor = home.base.join("editor.sh");
    let script = format!(
        "#!/bin/sh\nprintf 'name: Mine\\n' > \"$1\"\n: > '{}'\n",
        closed.display()
    );
    std::fs::write(&editor, script).unwrap();
    std::fs::set_permissions(&editor, std::fs::Permissions::from_mode(0o755)).unwrap();
    let envs = [("EDITOR", editor.to_str().unwrap())];
    let lock = home.data.join(".profile-set.lock");
    let held = careerbrew_vault::lock::acquire_exact(&lock).unwrap();
    let (early, code, said) = std::thread::scope(|scope| {
        let edit = scope.spawn(|| home.tty(NOW, &envs, &["data", "edit", "profile.yaml"]));
        let deadline = Instant::now() + Duration::from_secs(30);
        while !closed.exists() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        std::thread::sleep(WAIT);
        let early = home.read("profile.yaml");
        std::fs::write(&target, "name: Theirs\n").unwrap();
        drop(held);
        let (code, said) = edit.join().unwrap();
        (early, code, said)
    });
    assert_eq!(
        early, "name: Alex\n",
        "saved while another writer held the lock"
    );
    assert_eq!(home.read("profile.yaml"), "name: Theirs\n", "{said}");
    assert!(said.contains("changed while the editor was open"), "{said}");
    assert_eq!(code, 1, "{said}");
}

#[test]
fn a_personal_mark_keeps_the_evidence_that_arrives_meanwhile() {
    const EVENT: &str = "{\"id\": \"e1\", \"source\": \"github\", \"at\": \"2026-12-01T09:00:00+00:00\", \"title\": \"CANARY one\"}\n";
    const OLD: &str = "{\"id\": \"e1\", \"title\": \"CANARY one\"}\n";
    const NEW: &str = "{\"id\": \"e2\", \"title\": \"CANARY two\"}\n";
    let home = Home::new(&[
        SETTINGS,
        ("work/feed/events.jsonl", EVENT),
        ("work/evidence.jsonl", OLD),
    ]);
    let log = home.data.join("work/evidence.jsonl");
    let mut child = with_lock(&log, || {
        let mut command = home.command(NOW, &[], &["work", "feed", "mark", "e1", "personal"]);
        let child = command.stdout(Stdio::null()).spawn().unwrap();
        std::thread::sleep(WAIT);
        assert_eq!(home.read("work/evidence.jsonl"), OLD, "no rewrite yet");
        home.write("work/evidence.jsonl", &format!("{OLD}{NEW}"));
        child
    })
    .unwrap();
    assert!(child.wait().unwrap().success());
    let kept = home.read("work/evidence.jsonl");
    assert!(kept.contains("CANARY two"), "{kept}");
    assert!(!kept.contains("CANARY one"), "{kept}");
}

#[test]
fn the_next_run_finishes_a_day_end_that_stopped_half_way() {
    let work = "day/work-2026-12-01.json";
    let home = Home::new(&[SETTINGS, (work, "{\"day\": \"2026-12-01\"}")]);
    let end = |home: &Home| {
        let day: serde_json::Value = serde_json::from_str(&home.read(work)).unwrap();
        day["end"].clone()
    };
    let lock = |day: &str| home.data.join(format!("day/handoff-2026-12-{day}.json"));
    // The first run claims the end, then waits for the handoff and is killed.
    with_lock(&lock("01"), || {
        with_lock(&lock("02"), || {
            let mut command = home.command(NOW, &[], &["day", "end"]);
            command.stdout(Stdio::null()).stderr(Stdio::null());
            let mut child = command.spawn().unwrap();
            let started = Instant::now();
            while end(&home).is_null() {
                assert!(started.elapsed() < Duration::from_secs(60), "no claim");
                std::thread::sleep(Duration::from_millis(50));
            }
            std::thread::sleep(WAIT);
            child.kill().unwrap();
            child.wait().unwrap();
        })
        .unwrap();
    })
    .unwrap();
    assert!(end(&home)["handoff"].is_null(), "{}", end(&home));
    let said = home.ok(NOW, &["day", "end"]);
    assert!(!said.contains("already ended"), "{said}");
    let done = end(&home);
    assert!(done["handoff"].is_object(), "{done}");
    assert!(done["pid"].is_null(), "{done}");
    assert!(home.ok(NOW, &["day", "end"]).contains("already ended"));
}

#[test]
fn a_day_end_that_cannot_start_leaves_the_stopped_claim_as_it_is() {
    let work = "day/work-2026-12-01.json";
    // No process has this id, and a file stands where the pages go.
    let claim = "{\"day\": \"2026-12-01\", \"end\": {\"at\": \"2026-12-01T16:00:00+00:00\", \"by\": \"owner\", \"pid\": 2000000000}}";
    let home = Home::new(&[SETTINGS, (work, claim), ("out/reports", "")]);
    let (code, out, err) = home.run(NOW, &["day", "end"]);
    assert_ne!(code, 0, "{out}{err}");
    assert_eq!(home.read(work), claim);
    std::fs::remove_file(home.data.join("out/reports")).unwrap();
    home.ok(NOW, &["day", "end"]);
    let day: serde_json::Value = serde_json::from_str(&home.read(work)).unwrap();
    assert!(day["end"]["handoff"].is_object(), "{day}");
    assert!(day["end"]["pid"].is_null(), "{day}");
}

/// #3141: the week refresh takes the lock the editor takes on each file it
/// writes, so a save of the editor stays.
#[test]
fn a_week_refresh_keeps_what_the_editor_saves_meanwhile() {
    const WEEK: &str = "work/one-to-one/week-2026-11-30.md";
    const DRAFT: &str = "day/pm-2026-12-01.md";
    const INDEX: &str = "work/one-to-one/index.md";
    const OWN: &str = "My own synthetic paragraph\n";
    let files = [
        (
            "settings.yaml",
            "timezone: Etc/UTC\none_to_one_week_page: true\n",
        ),
        (
            "work/one-to-one/directions.yaml",
            "- name: Zyqx\n  words: [search]\n",
        ),
        (
            "day/pm-sent-2026-11-30.md",
            "Today\n- search: In draft: synthetic change https://example.com/pull/2\n",
        ),
        (WEEK, "# One-to-one, week of 2026-11-30\n"),
        (
            DRAFT,
            "Today\n- search: Shipped the synthetic change https://example.com/pull/2\n",
        ),
        (INDEX, "# One-to-one weeks\n\n"),
    ];
    for (name, added) in [
        (WEEK, "pull/2"),
        (DRAFT, "worked on"),
        (INDEX, "week-2026-11-30"),
    ] {
        let home = Home::new(&files);
        let old = home.read(name);
        let mut child = with_lock(&home.data.join(name), || {
            let mut command = home.command(NOW, &[], &["work", "proofs", "list", "--week-page"]);
            let child = command.stdout(Stdio::null()).spawn().unwrap();
            std::thread::sleep(WAIT);
            assert_eq!(home.read(name), old, "{name}: no save while it is locked");
            home.write(name, &format!("{old}{OWN}"));
            child
        })
        .unwrap();
        assert!(child.wait().unwrap().success(), "{name}");
        let kept = home.read(name);
        assert!(kept.contains(OWN), "{name}: {kept}");
        assert!(kept.contains(added), "{name}: {kept}");
    }
}

const WORK: &str = "day/work-2026-12-01.json";

// Intentional differences from Python (#3138). Never drop a synced or damaged record.
#[cfg(target_os = "linux")]
#[test]
fn history_save_leaves_the_synced_day_untouched() {
    let home = Home::new(&[(
        "settings.yaml",
        "timezone: Etc/UTC\nwork_steps: [/deploy, /standup]\n",
    )]);
    let incoming = r#"{"day":"2026-12-01","rows":[{"step":"/standup","status":"done"}],"handled":{"checkout:sample":"/standup"}}"#;
    let history = home.data.join("day/work-history.json");
    std::fs::create_dir_all(history.parent().unwrap()).unwrap();
    let child = with_lock(&history, || {
        let mut cmd = home.command(NOW, &[], &["day", "update", "/deploy", "--status", "done"]);
        let child = cmd
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        assert!(common::waiting_on_lock(
            &child,
            &careerbrew_vault::lock::lock_path(&history)
        ));
        // The day is committed before the archive writer takes its lock.
        let committed: serde_json::Value = serde_json::from_str(&home.read(WORK)).unwrap();
        assert_eq!(committed["rows"][0]["step"], "/deploy");
        assert_eq!(committed["rows"][0]["status"], "done");
        home.write(WORK, incoming);
        child
    })
    .unwrap();
    let result = child.wait_with_output().unwrap();
    assert!(result.status.success(), "{result:?}");
    assert_eq!(home.read(WORK), incoming);
}

#[test]
fn close_keeps_the_question_without_an_id() {
    let day = r#"{"questions":[{"id":"q-aaaa1111","step":"/deploy","text":"Approve?"},{"step":"/review","text":"Who reviews this?"}]}"#;
    let home = Home::new(&[SETTINGS, (WORK, day)]);
    home.ok(NOW, &["day", "question", "close", "q-aaaa1111"]);
    let saved: serde_json::Value = serde_json::from_str(&home.read(WORK)).unwrap();
    assert!(saved["questions"][0]["closed"]
        .as_str()
        .is_some_and(|s| !s.is_empty()));
    assert_eq!(
        saved["questions"][1],
        serde_json::json!({"step":"/review","text":"Who reviews this?"})
    );
}

#[test]
fn wrap_hold_refuses_a_text_version_without_removing_the_wrap() {
    let day = r#"{"day":"2026-12-01","version":"2","rows":[],"wrapup":{"at":"2026-12-01T16:00:00+00:00"}}"#;
    let home = Home::new(&[SETTINGS, (WORK, day)]);
    let (code, out, err) = home.run(NOW, &["day", "wrap", "--hold"]);
    assert_eq!(home.read(WORK), day);
    assert_ne!(code, 0);
    assert!(format!("{out}{err}").contains("version"), "{out}{err}");
}

#[test]
fn end_recovers_a_synced_claim_even_when_its_pid_is_in_use_here() {
    let claim = serde_json::json!({"day":"2026-12-01","end":{"by":"owner","at":"2026-12-01T16:00:00+00:00","pid":std::process::id()}});
    let home = Home::new(&[SETTINGS, (WORK, &claim.to_string())]);
    let said = home.ok(NOW, &["day", "end"]);
    let saved: serde_json::Value = serde_json::from_str(&home.read(WORK)).unwrap();
    assert!(saved["end"]["handoff"].is_object(), "{said}");
    assert!(saved["end"]["pid"].is_null());
}

// Intentional difference from Python (#3138). Sync can add a damaged
// question after stamp has checked the day and before it takes the lock.
#[cfg(target_os = "linux")]
#[test]
fn stamp_keeps_a_question_synced_after_validation() {
    let mut day = serde_json::json!({"questions":[{"id":"q-aaaa1111","step":"/deploy","text":"Approve?","recheck":"https://example.com/check"}]});
    let home = Home::new(&[SETTINGS, (WORK, &day.to_string())]);
    let path = home.data.join(WORK);
    let evidence = "https://example.com/proof";
    let child = with_lock(&path, || {
        let child = home
            .command(
                NOW,
                &[],
                &[
                    "day",
                    "question",
                    "stamp",
                    "q-aaaa1111",
                    "--evidence",
                    evidence,
                ],
            )
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        assert!(common::waiting_on_lock(
            &child,
            &careerbrew_vault::lock::lock_path(&path)
        ));
        day["questions"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({"step":"/review","text":"Who reviews this?"}));
        home.write(WORK, &day.to_string());
        child
    })
    .unwrap();
    let result = child.wait_with_output().unwrap();
    assert!(result.status.success(), "{result:?}");
    let saved: serde_json::Value = serde_json::from_str(&home.read(WORK)).unwrap();
    assert_eq!(saved["questions"][0]["evidence"], evidence);
    assert_eq!(saved["questions"][1], day["questions"][1]);
}

#[cfg(target_os = "linux")]
#[test]
fn owner_waits_for_clock_handoff_without_locking_the_home() {
    for _ in 0..50 {
        owner_waits_for_clock_handoff_without_locking_the_home_once();
    }
}

#[cfg(target_os = "linux")]
fn owner_waits_for_clock_handoff_without_locking_the_home_once() {
    let home = Home::new(&[
        ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n"),
        (
            WORK,
            r#"{"wrap_control":{"at":"16:25"},"wrapup":{"at":"2026-12-01T16:25+00:00","reminded":"off"},"rows":[],"handled":{}}"#,
        ),
    ]);
    let start = |args: &[&str]| {
        home.command(NOW, &[], args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    };
    let handoff = home.data.join("day/handoff-2026-12-01.json");
    let (clock, owner) = with_lock(&handoff, || {
        let clock = start(&["day", "loop", "pass", "--json"]);
        assert!(common::waiting_on_lock(
            &clock,
            &careerbrew_vault::lock::lock_path(&handoff)
        ));
        let claim: serde_json::Value = serde_json::from_str(&home.read(WORK)).unwrap();
        assert_eq!(claim["end"]["by"], "clock");
        let owner = start(&["day", "end"]);
        let lock = home.data.join("logs/.day-end.lock");
        assert!(common::waiting_on_lock(&owner, &lock));
        assert!(matches!(
            std::fs::File::open(lock).unwrap().try_lock(),
            Err(std::fs::TryLockError::WouldBlock)
        ));
        lock_probe::acquire(&std::fs::File::open(&home.data).unwrap()).unwrap();
        (clock, owner)
    })
    .unwrap();
    let pass = clock.wait_with_output().unwrap();
    let owner = owner.wait_with_output().unwrap();
    assert!(
        owner.status.success() && String::from_utf8_lossy(&owner.stdout).contains("already ended"),
        "{owner:?} {pass:?}"
    );
    let saved: serde_json::Value = serde_json::from_str(&home.read(WORK)).unwrap();
    assert_eq!(saved["end"]["by"], "clock");
    assert!(saved["end"]["handoff"].is_object());
    assert_eq!(
        home.read("logs/events.jsonl")
            .lines()
            .filter(|line| line.contains("workday.end"))
            .count(),
        1
    );
}
