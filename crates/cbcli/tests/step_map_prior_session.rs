//! Unit test map (#2088). The handoff a reopened session
//! gets, quiet periods, project identity and damaged session records.
//! Synthetic homes only.
mod port_home;

use careerbrew_sessions::sessions;
use careerbrew_workexec::watch;
use port_home::Home;
use serde_json::{json, Value};
use std::path::Path;
use std::sync::{Mutex, MutexGuard};

const DAY: &str = "2026-10-27T09:00:00+00:00";
const NEXT: &str = "2026-10-28T09:00:00+00:00";
const CANARY: &str = "SYNTHETIC-PRIOR-HANDOFF";

fn home() -> Home {
    let h = Home::new(&[]);
    h.ok(DAY, &["work", "project", "add", "billing"]);
    h
}

fn open(h: &Home, now: &str, project: &str, id: &str) -> Value {
    h.json(
        now,
        &["work", "session", "open", project, "--id", id, "--json"],
    )
}

fn finish(h: &Home, now: &str, id: &str, text: &str) {
    h.ok(now, &["work", "session", "handoff", id, text]);
    h.ok(now, &["work", "session", "end", id]);
}

/// A session of an earlier day that left `CANARY` as its handoff.
fn prior(h: &Home, now: &str) {
    open(h, now, "billing", "old-session");
    finish(h, now, "old-session", CANARY);
}

fn quiet(h: &Home, now: &str, until: &str) {
    h.ok(
        now,
        &["work", "project", "set", "billing", "--quiet-until", until],
    );
}

fn state(h: &Home) -> Value {
    serde_json::from_str(&h.read("work/sessions.json")).unwrap()
}

fn save(h: &Home, state: &Value) {
    h.write("work/sessions.json", &state.to_string());
}

/// The brief saved for the newest session with this id.
fn brief(h: &Home, id: &str) -> String {
    let state = state(h);
    let rows = state["sessions"].as_array().unwrap();
    let row = rows.iter().rev().find(|row| row["id"] == id).unwrap();
    row["opening_brief"].as_str().unwrap().to_owned()
}

fn loops(h: &Home) -> Value {
    serde_json::from_str(&h.read("day/loops.json")).unwrap()
}

/// The ids of the loops that nothing stopped.
fn running(h: &Home) -> Vec<String> {
    let loops = loops(h);
    let rows = loops["loops"].as_array().unwrap().iter();
    rows.filter(|row| row["stopped"] == "")
        .map(|row| row["id"].as_str().unwrap().to_owned())
        .collect()
}

/// The values of one key of `work/projects.yaml`, in file order.
fn saved(h: &Home, key: &str) -> Vec<String> {
    let text = h.read("work/projects.yaml");
    let prefix = format!("{key}: ");
    let lines = text.lines().filter_map(|l| l.trim().strip_prefix(&prefix));
    lines.map(|v| v.trim_matches('\'').to_owned()).collect()
}

/// Drops the lines of `work/projects.yaml` that hold this key.
fn forget(h: &Home, key: &str) {
    let text = h.read("work/projects.yaml");
    let kept: Vec<&str> = text
        .lines()
        .filter(|line| !line.trim().starts_with(key))
        .collect();
    h.write("work/projects.yaml", &(kept.join("\n") + "\n"));
}

/// Makes the newest session a record from before the two identities.
fn make_legacy(h: &Home) {
    let mut state = state(h);
    let row = state["sessions"]
        .as_array_mut()
        .unwrap()
        .last_mut()
        .unwrap();
    let row = row.as_object_mut().unwrap();
    row.remove("record_id");
    row.remove("project_incarnation");
    save(h, &state);
}

/// The library reads its data folder from this process. One lock keeps the
/// tests that call it apart.
fn in_process(h: &Home) -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    let guard = LOCK.lock().unwrap_or_else(|held| held.into_inner());
    std::env::set_var(
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(&h.data),
    );
    std::env::set_var("CAREERBREW_KEY_FILE", h.base.join("backup.key"));
    guard
}

/// An installed made-up plugin lets an agent read business text.
fn let_business(h: &Home) {
    let at = "2026-10-01T09:00:00+00:00";
    let tree = "11ac8f1c619944e0103f18ddf3b0dbd4aa7050f4505205f77cc2d1ccd64de659";
    let lock = json!({"plugins": {"acme": {"commands": [], "exec_allowed": false, "extends": null,
        "first_installed_at": at, "installed_at": at, "local_path": "/synthetic/p", "name": "acme",
        "origin": "plugin:acme", "source": "local-folder", "tree_sha256": tree, "version": "0.1.0"}}});
    let manifest = "name: acme\nversion: 0.1.0\npolicy:\n  agent_may_read_business: true\n";
    h.write("plugins/acme/careerbrew-plugin.yaml", manifest);
    h.write("plugins.lock.json", &lock.to_string());
}

/// Every saved file that names this event.
fn events(dir: &Path, name: &str) -> Vec<String> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        if entry.path().is_dir() {
            found.extend(events(&entry.path(), name));
        } else if let Ok(text) = std::fs::read_to_string(entry.path()) {
            let lines = text.lines().filter(|line| line.contains(name));
            found.extend(lines.map(str::to_owned));
        }
    }
    found
}

#[test]
fn the_prior_days_handoff_is_the_next_days_brief() {
    for (before, after) in [
        (DAY, NEXT),
        ("2026-12-31T09:00:00+00:00", "2027-01-01T09:00:00+00:00"),
    ] {
        let h = home();
        prior(&h, before);
        let_business(&h);
        assert_eq!(open(&h, after, "billing", "new-session")["brief"], CANARY);
    }
    let h = home();
    prior(&h, DAY);
    open(&h, NEXT, "billing", "old-session");
    assert_eq!(brief(&h, "old-session"), CANARY, "a reused ended id");
}

#[test]
fn a_restricted_open_prints_no_handoff() {
    let h = home();
    let on = [("CAREERBREW_EVENTS", "on")];
    prior(&h, DAY);
    let args = [
        "work",
        "session",
        "open",
        "billing",
        "--id",
        "new-session",
        "--json",
    ];
    let (code, out, err) = h.run_with(NEXT, &on, &args);
    assert_eq!(code, 0, "{out}{err}");
    let shown: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(shown["id"], "new-session");
    assert!(
        shown.get("brief").is_none() && !out.contains(CANARY),
        "{out}"
    );
    let lines = events(&h.data.join("logs"), "");
    assert!(lines.iter().any(|l| l.contains("work.session")));
    assert!(lines.iter().all(|l| !l.contains(CANARY)), "{lines:?}");
}

#[test]
fn a_session_adds_one_loop_event_without_its_names() {
    let h = home();
    let on = [("CAREERBREW_EVENTS", "on")];
    for _ in 0..2 {
        let args = [
            "work",
            "session",
            "open",
            "billing",
            "--id",
            "synthetic-session",
        ];
        assert_eq!(h.run_with(DAY, &on, &args).0, 0);
    }
    let added = events(&h.data.join("logs"), "workday.loop");
    assert_eq!(added.len(), 1, "{added:?}");
    let event: Value = serde_json::from_str(&added[0]).unwrap();
    assert_eq!(event["status"], "added");
    assert!(!added[0].contains("synthetic-session") && !added[0].contains("billing"));
    assert_eq!(running(&h), ["synthetic-session"]);
}

#[test]
fn only_the_newest_session_of_yesterday_gives_a_brief() {
    let h = home();
    prior(&h, DAY);
    open(&h, "2026-10-29T09:00:00+00:00", "billing", "new-session");
    assert_eq!(brief(&h, "new-session"), "", "two days later");

    let h = home();
    prior(&h, DAY);
    open(&h, DAY, "billing", "newer-session");
    open(&h, NEXT, "billing", "new-session");
    assert_eq!(brief(&h, "new-session"), "", "no older handoff returns");
}

#[test]
fn a_quiet_return_does_not_reach_past_the_current_choice() {
    // The reused id is the one that left the handoff.
    let h = home();
    prior(&h, DAY);
    quiet(&h, DAY, "2026-11-01");
    quiet(&h, DAY, "none");
    open(&h, NEXT, "billing", "old-session");
    assert_eq!(brief(&h, "old-session"), "");

    // A newer session without a handoff stands between.
    let h = home();
    prior(&h, DAY);
    quiet(&h, DAY, "2026-11-01");
    quiet(&h, DAY, "none");
    open(&h, DAY, "billing", "newer-session");
    open(&h, NEXT, "billing", "new-session");
    assert_eq!(brief(&h, "new-session"), "");

    // The reused id is still live and holds its brief.
    let h = home();
    prior(&h, DAY);
    let later = "2026-10-29T09:00:00+00:00";
    open(&h, later, "billing", "old-session");
    quiet(&h, later, "2026-11-01");
    quiet(&h, later, "none");
    assert!(open(&h, later, "billing", "old-session")["reused"] == true);
    assert_eq!(brief(&h, "old-session"), "");
}

#[test]
fn one_quiet_period_keeps_one_identity() {
    let h = home();
    quiet(&h, DAY, "2026-11-01");
    let first = saved(&h, "quiet_generation");
    assert_eq!(first.len(), 1);
    for until in ["2026-11-01", "2026-11-03", "none", "none"] {
        quiet(&h, DAY, until);
    }
    assert_eq!(saved(&h, "quiet_generation"), first);
    quiet(&h, DAY, "2026-11-04");
    assert_ne!(saved(&h, "quiet_generation"), first);
}

#[test]
fn a_quiet_return_is_used_once_and_its_receipt_stays() {
    let h = home();
    h.ok(DAY, &["config", "set", "agent_keep_days", "1"]);
    prior(&h, DAY);
    quiet(&h, DAY, "2026-10-29");
    let generation = saved(&h, "quiet_generation").remove(0);
    let back = "2026-10-29T09:00:00+00:00";
    open(&h, back, "billing", "resumed");
    assert_eq!(brief(&h, "resumed"), CANARY);
    assert!(open(&h, back, "billing", "resumed")["reused"] == true);
    assert_eq!(brief(&h, "resumed"), CANARY);
    finish(&h, back, "resumed", "SYNTHETIC-LATEST");
    open(&h, "2026-10-30T09:00:00+00:00", "billing", "resumed");
    assert_eq!(brief(&h, "resumed"), "SYNTHETIC-LATEST");
    finish(&h, "2026-10-30T09:00:00+00:00", "resumed", "SYNTHETIC-DONE");
    open(&h, "2026-11-04T09:00:00+00:00", "billing", "later");
    let held = state(&h);
    let ids: Vec<&Value> = held["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| &r["id"])
        .collect();
    assert_eq!(ids, [&json!("later")], "the old records are pruned");
    assert!(held["quiet_receipts"].get(&generation).is_some(), "{held}");
}

#[test]
fn a_live_session_receives_the_quiet_return() {
    // The quiet period starts and ends while the session is live.
    let h = home();
    open(&h, DAY, "billing", "live-session");
    quiet(&h, DAY, "2026-11-01");
    let generation = saved(&h, "quiet_generation").remove(0);
    quiet(&h, DAY, "none");
    assert!(open(&h, DAY, "billing", "live-session")["reused"] == true);
    assert!(state(&h)["quiet_receipts"].get(&generation).is_some());
    finish(&h, DAY, "live-session", "SYNTHETIC-LIVE");
    open(&h, NEXT, "billing", "live-session");
    assert_eq!(brief(&h, "live-session"), "SYNTHETIC-LIVE");

    // A live session that had no brief gets the old handoff after quiet.
    let h = home();
    prior(&h, DAY);
    let later = "2026-10-30T09:00:00+00:00";
    open(&h, later, "billing", "live-session");
    assert_eq!(brief(&h, "live-session"), "");
    quiet(&h, later, "2026-11-01");
    quiet(&h, later, "none");
    for _ in 0..2 {
        open(&h, later, "billing", "live-session");
        assert_eq!(brief(&h, "live-session"), CANARY);
    }
}

#[test]
fn history_without_identities_is_reported_unverified() {
    for legacy_quiet in [true, false] {
        let h = home();
        prior(&h, DAY);
        let mut now = NEXT;
        if legacy_quiet {
            quiet(&h, DAY, "2026-10-29");
            forget(&h, "quiet_generation");
            now = "2026-10-29T09:00:00+00:00";
        } else {
            make_legacy(&h);
        }
        let args = [
            "work", "session", "open", "billing", "--id", "new", "--json",
        ];
        let out = h.ok(now, &args);
        let shown: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(shown["brief_status"], "legacy-unverified", "{legacy_quiet}");
        assert!(shown.get("brief").is_none() && !out.contains(CANARY));
        assert_eq!(brief(&h, "new"), "");
    }
}

#[test]
fn two_opens_at_once_make_one_session() {
    let race = |h: &Home, now: &str| {
        std::thread::scope(|scope| {
            let each = ["one", "two"].map(|id| {
                let args = ["work", "session", "open", "billing", "--id", id];
                scope.spawn(move || h.run(now, &args).0)
            });
            let mut codes = each.map(|run| run.join().unwrap());
            codes.sort_unstable();
            assert_eq!(codes[0], 0, "{codes:?}");
            assert_eq!(codes[1], 2, "{codes:?}");
        })
    };
    // One quiet return.
    let h = home();
    prior(&h, DAY);
    quiet(&h, DAY, "2026-10-28");
    let generation = saved(&h, "quiet_generation").remove(0);
    race(&h, NEXT);
    assert!(state(&h)["quiet_receipts"].get(&generation).is_some());

    // One identity for a project from before identities.
    let h = home();
    forget(&h, "incarnation_id");
    race(&h, DAY);
    let held = state(&h);
    let rows = held["sessions"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0]["project_incarnation"],
        saved(&h, "incarnation_id")[0]
    );
}

#[test]
fn a_failed_session_or_loop_save_keeps_the_quiet_brief_for_immediate_retry() {
    use std::os::unix::fs::PermissionsExt;
    for folder in ["work", "day"] {
        let h = home();
        prior(&h, DAY);
        quiet(&h, DAY, "2026-10-28");
        let before = state(&h);
        let dir = h.data.join(folder);
        let original = dir.metadata().unwrap().permissions();
        let guard = in_process(&h);
        std::env::set_var("CAREERBREW_NOW", NEXT);
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o500)).unwrap();
        let result = sessions::open_session_with_loop(&h.data, "billing", "retry");
        std::fs::set_permissions(&dir, original).unwrap();
        std::env::remove_var("CAREERBREW_NOW");
        drop(guard);
        assert!(result.is_err(), "{folder}: {result:?}");
        assert!(running(&h).is_empty());
        if folder == "work" {
            assert_eq!(state(&h), before);
        } else {
            assert_eq!(brief(&h, "retry"), CANARY);
        }
        for _ in 0..2 {
            open(&h, NEXT, "billing", "retry");
            assert_eq!(brief(&h, "retry"), CANARY);
            assert_eq!(running(&h), ["retry"]);
        }
    }
}

/// A process that dies between the session write and the loop write leaves
/// this: the session is saved and no loop holds it.
#[test]
fn a_session_saved_without_its_loop_is_not_lost() {
    for args in [
        &["day", "loop", "end"][..],
        &["day", "loop", "end", "--json"],
    ] {
        let h = home();
        prior(&h, DAY);
        quiet(&h, DAY, "2026-10-29");
        let back = "2026-10-29T09:00:00+00:00";
        open(&h, back, "billing", "interrupted");
        let mut held = loops(&h);
        held["loops"]
            .as_array_mut()
            .unwrap()
            .retain(|row| row["id"] != "interrupted");
        h.write("day/loops.json", &held.to_string());

        let (code, out, err) = h.run(back, args);
        assert_eq!(code, 1, "{out}{err}");
        assert!(out.contains("interrupted"), "{out}");
        open(&h, back, "billing", "interrupted");
        assert_eq!(brief(&h, "interrupted"), CANARY);
        assert_eq!(running(&h), ["interrupted"]);
    }
}

/// The loop is stopped on disk and the session is not yet ended.
#[test]
fn a_stopped_loop_does_not_hide_its_open_session() {
    let h = home();
    open(&h, DAY, "billing", "exited");
    h.ok(DAY, &["work", "session", "handoff", "exited", CANARY]);
    let mut held = loops(&h);
    held["loops"][0]["stopped"] = json!(DAY);
    h.write("day/loops.json", &held.to_string());
    let (code, out, err) = h.run(DAY, &["day", "loop", "end", "--json"]);
    assert_eq!(code, 1, "{out}{err}");
    let shown: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(shown["running"][0]["id"], "exited", "{out}");
}

#[test]
fn a_loop_of_another_kind_keeps_its_id() {
    let h = home();
    prior(&h, DAY);
    quiet(&h, DAY, "2026-10-28");
    h.ok(
        NEXT,
        &["day", "loop", "add", "--kind", "cron", "--id", "shared-id"],
    );
    let before = (h.read("day/loops.json"), h.read("work/sessions.json"));
    let args = ["work", "session", "open", "billing", "--id", "shared-id"];
    let (code, out, err) = h.run(NEXT, &args);
    assert_eq!(code, 2, "{out}{err}");
    assert_eq!(
        (h.read("day/loops.json"), h.read("work/sessions.json")),
        before
    );
    // The refusal used nothing: the next id still gets the brief.
    open(&h, NEXT, "billing", "resumed");
    assert_eq!(brief(&h, "resumed"), CANARY);
}

#[test]
fn end_and_reopen_with_the_same_id_leave_one_live_session_and_loop() {
    use careerbrew_vault::lock::{acquire_exact, lock_path, try_with_exact_lock};
    let h = home();
    open(&h, DAY, "billing", "same-id");
    h.ok(DAY, &["work", "session", "handoff", "same-id", CANARY]);
    let sessions = lock_path(&h.data.join("work/sessions.json"));
    let held = acquire_exact(&lock_path(&h.data.join("day/loops.json"))).unwrap();
    std::thread::scope(|scope| {
        let ending = scope.spawn(|| h.ok(DAY, &["work", "session", "end", "same-id"]));
        let start = std::time::Instant::now();
        while try_with_exact_lock(&sessions, || ()).unwrap().is_some() {
            assert!(start.elapsed().as_secs() < 10, "end did not lock sessions");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let opening = scope.spawn(|| open(&h, DAY, "billing", "same-id"));
        drop(held);
        ending.join().unwrap();
        assert_eq!(opening.join().unwrap()["reused"], false);
    });
    assert_eq!(running(&h), ["same-id"]);
    let saved = state(&h);
    let live: Vec<_> = saved["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["ended"] == "")
        .collect();
    assert_eq!(live.len(), 1);
    assert_eq!(live[0]["id"], "same-id");
    let loops = loops(&h);
    let active = loops["loops"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["stopped"] == "")
        .unwrap();
    assert_eq!(active["kind"], "session");
    assert_eq!(active["session_record"], live[0]["record_id"]);
}

#[test]
fn a_late_stop_leaves_the_new_session_that_reuses_the_id() {
    let h = home();
    open(&h, DAY, "billing", "same-id");
    // An end stops the loop of its own record.
    finish(&h, DAY, "same-id", "SYNTHETIC-HANDOFF");
    assert!(running(&h).is_empty());
    open(&h, DAY, "billing", "same-id");
    // The running loop now belongs to a newer record of this id.
    let mut held = loops(&h);
    let rows = held["loops"].as_array_mut().unwrap();
    let row = rows.iter_mut().find(|row| row["stopped"] == "").unwrap();
    row["session_record"] = json!("a".repeat(32));
    h.write("day/loops.json", &held.to_string());
    finish(&h, DAY, "same-id", "SYNTHETIC-LATE");
    let held = state(&h);
    let last = held["sessions"].as_array().unwrap().last().unwrap();
    assert_ne!(last["ended"], "", "{held}");
    assert_eq!(running(&h), ["same-id"]);
}

#[test]
fn a_recreated_project_starts_with_nothing() {
    for quieted in [false, true] {
        let h = home();
        prior(&h, DAY);
        let mut back = NEXT;
        if quieted {
            quiet(&h, DAY, "2026-10-28");
            open(&h, NEXT, "billing", "resumed");
            finish(&h, NEXT, "resumed", "SYNTHETIC-OLD-PROJECT");
            back = "2026-10-29T09:00:00+00:00";
        }
        // The project commands take no pinned day past 28.
        let old = saved(&h, "quiet_generation");
        let identity = saved(&h, "incarnation_id");
        h.ok(NEXT, &["work", "project", "remove", "billing", "--yes"]);
        h.ok(NEXT, &["work", "project", "add", "billing"]);
        assert_ne!(saved(&h, "incarnation_id"), identity);
        if quieted {
            quiet(&h, NEXT, "2026-10-29");
            assert_ne!(saved(&h, "quiet_generation"), old);
        }
        open(&h, back, "billing", "new-project-session");
        assert_eq!(brief(&h, "new-project-session"), "", "{quieted}");
    }
}

#[test]
fn an_archive_keeps_the_project_identity() {
    let h = home();
    let identity = saved(&h, "incarnation_id");
    h.ok(DAY, &["work", "project", "archive", "billing"]);
    h.ok(DAY, &["work", "project", "unarchive", "billing"]);
    assert_eq!(saved(&h, "incarnation_id"), identity);
}

#[test]
fn an_older_live_session_is_neither_reused_nor_released() {
    for recreated in [true, false] {
        let h = home();
        h.ok(DAY, &["config", "set", "work_session_cap", "1"]);
        open(&h, DAY, "billing", "old-live");
        h.ok(
            DAY,
            &[
                "work",
                "claim",
                "take",
                "browser:sso",
                "--session",
                "old-live",
            ],
        );
        if recreated {
            h.ok(DAY, &["work", "project", "remove", "billing", "--yes"]);
            h.ok(DAY, &["work", "project", "add", "billing"]);
        } else {
            forget(&h, "incarnation_id");
            make_legacy(&h);
        }
        for id in ["old-live", "new-id"] {
            let args = ["work", "session", "open", "billing", "--id", id];
            let (code, out, err) = h.run(DAY, &args);
            let said = format!("{out}{err}");
            assert_eq!(code, 2, "{said}");
            assert!(said.contains("older or unverified"), "{said}");
            for private in ["billing", "browser:sso", CANARY] {
                assert!(!said.contains(private), "{said}");
            }
        }
        let claim = &state(&h)["claims"][0];
        assert_eq!(claim["resource"], "browser:sso");
        assert_eq!(claim["session"], "old-live");
        h.ok(DAY, &["work", "project", "add", "ledger"]);
        let args = ["work", "session", "open", "ledger", "--id", "other"];
        let (code, out, err) = h.run(DAY, &args);
        assert_eq!(code, 2, "{out}{err}");
        assert!(format!("{out}{err}").contains("sessions are live"));
    }
}

#[test]
fn an_end_without_a_loop_identity_says_how_to_stop_the_loop() {
    let h = home();
    open(&h, DAY, "billing", "legacy");
    h.ok(DAY, &["work", "session", "handoff", "legacy", CANARY]);
    make_legacy(&h);
    let mut held = loops(&h);
    held["loops"][0]
        .as_object_mut()
        .unwrap()
        .remove("session_record");
    h.write("day/loops.json", &held.to_string());
    let out = h.ok(DAY, &["work", "session", "end", "legacy"]);
    assert!(
        out.contains("careerbrew day loop stop --id legacy"),
        "{out}"
    );
    assert!(!out.contains(CANARY), "{out}");
    assert_eq!(running(&h), ["legacy"]);
}

#[test]
fn a_refused_open_saves_no_project_identity() {
    for loop_store in [false, true] {
        let h = home();
        forget(&h, "incarnation_id");
        if loop_store {
            h.write("day/loops.json", "[\"synthetic\"]");
        } else {
            let text = h.read("work/projects.yaml");
            let bad = text.replace(
                "  billing:\n",
                "  billing:\n    quiet_generation: invalid\n",
            );
            assert_ne!(bad, text);
            h.write("work/projects.yaml", &bad);
        }
        let before = h.read("work/projects.yaml");
        let args = ["work", "session", "open", "billing", "--id", "first"];
        let (code, out, err) = h.run(DAY, &args);
        assert_eq!(code, 2, "{loop_store}: {out}{err}");
        assert_eq!(h.read("work/projects.yaml"), before, "{loop_store}");
    }
}

/// The library the command calls refuses the store and writes nothing.
fn refuses_open(h: &Home, project: &str, id: &str) {
    let _library = in_process(h);
    let before = h.read("work/sessions.json");
    let error = sessions::open_session_with_loop(&h.data, project, id).unwrap_err();
    assert!(error.message.starts_with("saved "), "{}", error.message);
    assert_eq!(h.read("work/sessions.json"), before);
}

#[test]
fn a_damaged_session_record_stops_the_open() {
    let damage: [fn(&mut Value); 9] = [
        |s| {
            let mut row = s["sessions"][0].clone();
            row["id"] = json!("other");
            s["sessions"].as_array_mut().unwrap().push(row);
        },
        |s| s["sessions"][0]["record_id"] = json!("invalid"),
        |s| s["claims"] = json!([{"unexpected": "synthetic"}]),
        |s| s["claims"] = json!([{"resource": "browser:sso"}]),
        |s| {
            s["sessions"][0]
                .as_object_mut()
                .unwrap()
                .remove("record_id");
        },
        |s| s["sessions"][0]["day"] = json!("2026-10-27T09:00:00"),
        |s| s["sessions"][0]["day"] = json!("20261027"),
        |s| s["sessions"][0]["day"] = json!("2026-10-7"),
        |s| s["sessions"][0]["day"] = json!("0000-10-07"),
    ];
    for change in damage {
        let h = home();
        h.ok(DAY, &["config", "set", "work_session_cap", "1"]);
        open(&h, DAY, "billing", "first");
        h.ok(DAY, &["work", "project", "add", "ledger"]);
        let mut held = state(&h);
        change(&mut held);
        save(&h, &held);
        refuses_open(&h, "billing", "first");
        refuses_open(&h, "ledger", "other");
    }
}

#[test]
fn a_damaged_store_stops_the_day_end() {
    let complete = json!({"id": "bad", "project": "billing", "day": "2026-10-27",
        "started": "2026-10-27T09:00+00:00", "ended": "garbage"});
    let partial = json!({"id": "x", "kind": "session", "step": "",
        "started": "2026-10-27T09:00+00:00", "day": "2026-10-27", "stopped": {"bad": true}});
    let none = json!({"sessions": [], "claims": []}).to_string();
    let empty = json!({"loops": []}).to_string();
    let rows = |row: Value| json!({"sessions": [row], "claims": []}).to_string();
    // The same call ends a healthy store.
    let h = home();
    h.write("work/sessions.json", &none);
    h.write("day/loops.json", &empty);
    let library = in_process(&h);
    watch::end_loops(&h.data).unwrap();
    drop(library);
    for (sessions, loops) in [
        (
            rows(json!({"id": "bad", "ended": "garbage"})),
            empty.clone(),
        ),
        (rows(complete), empty.clone()),
        ("{".to_owned(), empty.clone()),
        (none.clone(), "[\"synthetic\"]".to_owned()),
        (
            none.clone(),
            json!({"loops": [{"id": "x", "kind": "session"}]}).to_string(),
        ),
        (none, json!({"loops": [partial]}).to_string()),
    ] {
        let h = home();
        h.write("work/sessions.json", &sessions);
        h.write("day/loops.json", &loops);
        let _library = in_process(&h);
        assert!(watch::end_loops(&h.data).is_err(), "{sessions} {loops}");
        assert_eq!(h.read("work/sessions.json"), sessions);
        assert_eq!(h.read("day/loops.json"), loops);
    }
}

#[test]
fn a_damaged_loop_store_keeps_the_session_and_its_claim() {
    // The wall clock, so that the library sees a handoff of today.
    let h = home();
    open(&h, "", "billing", "first");
    h.ok(
        "",
        &["work", "claim", "take", "browser:sso", "--session", "first"],
    );
    h.ok("", &["work", "session", "handoff", "first", CANARY]);
    h.write("day/loops.json", "[\"synthetic\"]");
    let before = h.read("work/sessions.json");
    let _library = in_process(&h);
    let error = sessions::end(&h.data, "first", false).unwrap_err();
    assert!(error.message.contains("loop records"), "{}", error.message);
    assert_eq!(h.read("work/sessions.json"), before);
    assert_eq!(h.read("day/loops.json"), "[\"synthetic\"]");
}
