//! Day-clock tests for late passes, the movable wrap-up and fresh
//! session handoffs. The library calls are the ones the commands make.
//! Lifecycle: `CAREERBREW_HOME` and `CAREERBREW_NOW` are process-wide, so
//! every test holds one lock while it uses them.

use careerbrew_sessions::sessions;
use careerbrew_workexec::{cron_check, end, now, watch};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;
use std::sync::mpsc::channel;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

const DAY: &str = "day/work-2026-11-02.json";

struct Home {
    dir: tempfile::TempDir,
    _one: MutexGuard<'static, ()>,
}

impl Home {
    fn new() -> Home {
        static ONE: Mutex<()> = Mutex::new(());
        let one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(".plaintext"), "").unwrap();
        std::fs::write(
            dir.path().join("settings.yaml"),
            "timezone: Etc/UTC\nrun_pages: false\nwork_end: '17:30'\nwork_wrap_minutes: 30\n",
        )
        .unwrap();
        std::env::set_var(
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(dir.path()),
        );
        clock("09:00:00");
        Home { dir, _one: one }
    }

    fn root(&self) -> &Path {
        self.dir.path()
    }

    fn save(&self, file: &str, value: Value) {
        let path = self.root().join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, value.to_string()).unwrap();
    }

    fn day(&self) -> Value {
        std::fs::read_to_string(self.root().join(DAY))
            .map_or_else(|_| json!({}), |text| serde_json::from_str(&text).unwrap())
    }

    /// The native binary at the pinned time: its exit code and output.
    fn run(&self, args: &[&str]) -> (Option<i32>, String) {
        let ran = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
            .args(args)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", self.root())
            .env(
                "CAREERBREW_HOME",
                careerbrew_vault::test_home::marked(self.root()),
            )
            .env("CAREERBREW_NOW", std::env::var("CAREERBREW_NOW").unwrap())
            .output()
            .unwrap();
        let text = [ran.stdout, ran.stderr].concat();
        (ran.status.code(), String::from_utf8(text).unwrap())
    }

    fn late(&self, due: &str) {
        self.save("day/loops.json", json!({ "next_at": due }));
    }
}

fn clock(time: &str) {
    std::env::set_var("CAREERBREW_NOW", format!("2026-11-02T{time}+00:00"));
}

fn status(result: careerbrew_workexec::Result<Value>) -> String {
    result.unwrap()["status"].as_str().unwrap().to_owned()
}

fn ran(root: &Path, outcome: &str) -> String {
    status(watch::catch_up_with(root, || {
        Ok(json!({ "status": outcome }))
    }))
}

fn not_due(root: &Path) -> String {
    status(watch::catch_up_with(root, || panic!("job not late")))
}

#[test]
fn a_held_wrap_never_ends_by_clock_and_the_owner_still_ends_the_day() {
    let home = Home::new();
    let root = home.root();
    clock("17:00:00");
    let start = end::times(root, now()).unwrap().0;
    assert!(end::save_wrap(root, now(), start, None).unwrap());
    let wrap = home.day()["wrapup"].clone();
    end::control(root, "", true).unwrap();
    // A saved wrap must not let the clock claim an end despite the hold.
    let mut held = home.day();
    held["wrapup"] = wrap;
    home.save(DAY, held);
    clock("18:00:00");
    assert!(!end::claim_clock_end(root, now()).unwrap());
    let tick = end::tick(root, now(), true).unwrap();
    assert_eq!(
        (&tick["phase"], &tick["ended"]),
        (&json!("held"), &json!(false))
    );
    assert!(home.day().get("end").is_none());
    let (code, said) = home.run(&["day", "end", "--json"]);
    assert_eq!(code, Some(0), "{said}");
    assert_eq!(end::phase(root, now()).unwrap(), "ended");
}

#[test]
fn the_wrap_moves_later_clears_the_hold_and_refuses_bad_times() {
    let home = Home::new();
    let root = home.root();
    let before = end::view(root, now()).unwrap();
    for value in ["25:00", "9:00", "17:60", "noon"] {
        let refused = end::control(root, value, false).unwrap_err();
        assert!(refused.message.contains("HH:MM"), "{value}: {refused:?}");
    }
    let refused = end::control(root, "23:30", false).unwrap_err();
    assert!(
        refused.message.contains("same-day wrap time or hold"),
        "{refused:?}"
    );
    assert_eq!(end::view(root, now()).unwrap(), before);
    end::control(root, "", true).unwrap();
    end::control(root, "18:15", false).unwrap();
    let view = end::view(root, now()).unwrap();
    assert_eq!(view["hold"], false);
    assert_eq!(view["at"], "2026-11-02T18:15+00:00");
    assert_eq!(view["end_at"], "2026-11-02T18:45+00:00");
    let late = end::control(root, "23:29", false).unwrap();
    assert_eq!(late["end_at"], "2026-11-02T23:59+00:00");
}

#[test]
fn a_moved_wrap_does_not_run_at_the_old_time() {
    let home = Home::new();
    let root = home.root();
    end::control(root, "18:15", false).unwrap();
    clock("17:30:00");
    assert_eq!(end::tick(root, now(), true).unwrap()["phase"], "work");
    assert!(home.day().get("wrapup").is_none());
    clock("18:15:00");
    // The pass exits 1 here: this made home has no work feed to read.
    let (_, said) = home.run(&["day", "loop", "pass", "--json"]);
    let pass: Value = serde_json::Deserializer::from_str(&said)
        .into_iter()
        .next()
        .unwrap()
        .unwrap();
    assert_eq!(pass["wrap_up"]["started"], true, "{said}");
    assert!(home.day().get("wrapup").is_some());
}

#[test]
fn a_saved_wrap_ends_by_clock_only_at_the_work_end() {
    let home = Home::new();
    let root = home.root();
    clock("17:00:00");
    let start = end::times(root, now()).unwrap().0;
    assert!(end::save_wrap(root, now(), start, None).unwrap());
    clock("17:15:00");
    assert!(!end::claim_clock_end(root, now()).unwrap());
    assert!(home.day().get("end").is_none());
    clock("17:30:00");
    assert!(end::claim_clock_end(root, now()).unwrap());
    assert_eq!(home.day()["end"]["by"], "clock");
    assert_eq!(home.day()["end"]["pid"], std::process::id());
}

#[test]
fn a_move_made_before_a_clock_claim_wins() {
    let home = Home::new();
    let root = home.root();
    clock("17:00:00");
    let read_before_the_move = end::times(root, now()).unwrap().0;
    assert_eq!(end::tick(root, now(), true).unwrap_err().class, "NotPorted");
    end::control(root, "18:15", false).unwrap();
    assert!(!end::save_wrap(root, now(), read_before_the_move, None).unwrap());
    let phase = end::tick(root, now(), true).unwrap();
    assert_eq!(
        (&phase["phase"], &phase["started"]),
        (&json!("work"), &json!(false))
    );
    assert!(home.day().get("wrapup").is_none());
    // A wrap already saved: the move drops it, so the clock does not end.
    end::control(root, "17:00", false).unwrap();
    let start = end::times(root, now()).unwrap().0;
    assert!(end::save_wrap(root, now(), start, None).unwrap());
    clock("17:30:00");
    assert_eq!(end::tick(root, now(), true).unwrap_err().class, "NotPorted");
    end::control(root, "18:15", false).unwrap();
    assert!(home.day().get("wrapup").is_none());
    assert!(!end::claim_clock_end(root, now()).unwrap());
    let phase = end::tick(root, now(), true).unwrap();
    assert_eq!(
        (&phase["phase"], &phase["ended"]),
        (&json!("work"), &json!(false))
    );
    assert!(home.day().get("end").is_none());
    // Moved back and saved again, the same claim ends the day.
    end::control(root, "17:00", false).unwrap();
    let start = end::times(root, now()).unwrap().0;
    assert!(end::save_wrap(root, now(), start, None).unwrap());
    assert!(end::claim_clock_end(root, now()).unwrap());
}

#[test]
fn a_late_pass_runs_once_for_one_recorded_due_time() {
    let home = Home::new();
    home.late("2026-11-02T08:50:00+00:00");
    assert_eq!(ran(home.root(), "ok"), "ran");
    assert_eq!(not_due(home.root()), "current");
}

#[test]
fn a_pass_on_time_or_from_yesterday_is_not_caught_up() {
    let home = Home::new();
    for due in ["2026-11-02T08:55:00+00:00", "2026-11-01T08:50:00+00:00"] {
        home.late(due);
        assert_eq!(not_due(home.root()), "current", "{due}");
    }
}

#[test]
fn a_skipped_catch_up_can_run_again_and_a_new_due_time_runs() {
    let home = Home::new();
    home.late("2026-11-02T08:50:00+00:00");
    assert_eq!(ran(home.root(), "skipped"), "skipped");
    assert_eq!(ran(home.root(), "ok"), "ran");
    let before = watch::load(home.root()).unwrap()["catchup"].clone();
    assert_eq!(before["status"], "done");
    watch::changing(home.root(), |state| {
        state["next_at"] = json!("2026-11-02T08:51:00+00:00");
        Ok(())
    })
    .unwrap();
    assert_eq!(watch::load(home.root()).unwrap()["catchup"], before);
    let mut runs = 0;
    let claim = watch::catch_up_with(home.root(), || {
        runs += 1;
        Ok(json!({"status":"ok"}))
    })
    .unwrap();
    assert_eq!(claim["status"], "ran");
    assert_eq!(claim["due"], "loop:2026-11-02T08:51:00+00:00");
    assert_eq!(runs, 1);
    assert_eq!(not_due(home.root()), "current");
}

#[test]
fn yesterdays_ending_does_not_block_and_an_ending_during_the_claim_is_named() {
    let home = Home::new();
    home.save(
        "day/loops.json",
        json!({"ended": "2026-11-01T17:30+00:00", "next_at": "2026-11-02T08:50:00+00:00"}),
    );
    let mut calls = 0;
    let result = watch::catch_up_with(home.root(), || {
        calls += 1;
        Ok(json!({"status":"ok"}))
    });
    assert_eq!(status(result), "ran");
    assert_eq!(calls, 1);
    home.late("2026-11-02T08:51:00+00:00");
    assert_eq!(ran(home.root(), "ended"), "ended");
}

/// Holds the first late pass open, moves the clock to `later`, and returns
/// what a second turn says, then the first pass's result.
fn overlapping(root: &Path, later: &str) -> (String, Value) {
    let (entered, started) = channel();
    let (release, held) = channel::<()>();
    std::thread::scope(|threads| {
        let first = threads.spawn(move || {
            watch::catch_up_with(root, || {
                entered.send(()).unwrap();
                held.recv_timeout(Duration::from_secs(20)).unwrap();
                Ok(json!({"status": "ok"}))
            })
        });
        started.recv_timeout(Duration::from_secs(20)).unwrap();
        clock(later);
        let second = not_due(root);
        release.send(()).unwrap();
        let result = first.join().unwrap().unwrap();
        assert!(started.try_recv().is_err(), "only one dispatch");
        (second, result)
    })
}

#[test]
fn two_turns_claim_only_one_late_pass() {
    let home = Home::new();
    home.late("2026-11-02T08:50:00+00:00");
    let (second, first) = overlapping(home.root(), "09:00:00");
    assert_eq!(second, "current");
    assert_eq!(first["status"], "ran");
}

#[test]
fn a_new_wrap_due_does_not_steal_a_running_claim() {
    let home = Home::new();
    home.late("2026-11-02T08:50:00+00:00");
    // Claimed shortly before the wrap time, so the claim is still fresh.
    clock("16:50:00");
    let (second, first) = overlapping(home.root(), "17:06:00");
    assert_eq!(second, "current");
    let claim: Value =
        serde_json::from_str(&std::fs::read_to_string(home.root().join("day/loops.json")).unwrap())
            .unwrap();
    assert_eq!(claim["catchup"]["due"], first["due"]);
    assert_eq!(ran(home.root(), "ok"), "ran");
}

/// A killed catch-up leaves its claim `running`, and another program can get
/// its process id. This test's own id stands for that program (#3058).
#[test]
fn a_claim_of_a_killed_catch_up_does_not_block_later_ones() {
    let home = Home::new();
    for at in ["2026-11-01T08:59:00+00:00", "2026-11-02T07:30:00+00:00"] {
        home.save(
            "day/loops.json",
            json!({"next_at": "2026-11-02T08:50:00+00:00", "catchup": {
                "status": "running", "pid": std::process::id(), "at": at,
                "due": "loop:2026-11-02T08:50:00+00:00"}}),
        );
        assert_eq!(ran(home.root(), "ok"), "ran", "{at}");
    }
}

/// A catch-up started by hand has no watcher limit. Its old claim holds while
/// a pass holds the pass lock (#3058).
#[test]
fn an_old_claim_holds_while_its_pass_still_runs() {
    let home = Home::new();
    home.save(
        "day/loops.json",
        json!({"next_at": "2026-11-02T08:50:00+00:00", "catchup": {
            "status": "running", "pid": std::process::id(),
            "at": "2026-11-02T07:30:00+00:00",
            "due": "loop:2026-11-02T08:50:00+00:00"}}),
    );
    let pass = watch::try_pass_lock(home.root()).unwrap().unwrap();
    assert_eq!(ran(home.root(), "ok"), "current");
    drop(pass);
    assert_eq!(ran(home.root(), "ok"), "ran");
}

#[test]
fn the_goal_hook_check_tells_unknown_from_inactive() {
    let home = Home::new();
    watch::add(home.root(), "cron", "synthetic-clock", "", "").unwrap();
    let check = |active: Option<&str>| {
        let env = active.map_or_else(BTreeMap::new, |value| {
            BTreeMap::from([("CAREERBREW_GOAL_ACTIVE".to_owned(), value.to_owned())])
        });
        cron_check::check(home.root(), &env).unwrap().remove(0)
    };
    let unknown = check(None);
    assert_eq!(unknown["ok"], false);
    assert!(unknown["value"].as_str().unwrap().contains("unknown"));
    assert_eq!(check(Some("1"))["ok"], false);
    assert_eq!(check(Some("0"))["ok"], true);
}

#[test]
fn a_wrap_is_requested_once_and_the_handoff_must_be_newer() {
    let home = Home::new();
    let root = home.root();
    let (code, said) = home.run(&["work", "project", "add", "wrap-demo"]);
    assert_eq!(code, Some(0), "{said}");
    sessions::open_session(root, "wrap-demo", "wrap-agent").unwrap();
    assert_eq!(
        sessions::request_wrap(root, "first-wrap").unwrap(),
        ["wrap-agent"]
    );
    assert!(sessions::request_wrap(root, "first-wrap")
        .unwrap()
        .is_empty());
    let row = sessions::write_handoff(root, "wrap-agent", "Saved current work", "").unwrap();
    let at = |key: &str| careerbrew_vault::clock::aware_at(row[key].as_str().unwrap()).unwrap();
    assert!(at("handoff_at") > at("wrap_requested_at"), "{row}");
    assert!(sessions::fresh_handoff(&row));
    assert_eq!(
        sessions::request_wrap(root, "moved-wrap").unwrap(),
        ["wrap-agent"]
    );
    let state = sessions::load(root).unwrap();
    let saved = sessions::find(&state, "wrap-agent", true).unwrap();
    assert!(!sessions::fresh_handoff(saved));
}

#[test]
fn handoff_times_compare_across_offsets() {
    let row = |written: &str| json!({"handoff": "Saved", "wrap_requested_at": "2026-11-02T17:00:00+00:00", "handoff_at": written});
    assert!(sessions::fresh_handoff(&row("2026-11-02T13:00:01-04:00")));
    assert!(!sessions::fresh_handoff(&row("2026-11-02T13:00:00-04:00")));
}

#[test]
fn a_repeated_end_keeps_a_project_pending_until_its_fresh_report() {
    let home = Home::new();
    let root = home.root();
    let (code, said) = home.run(&["work", "project", "add", "wrap-demo"]);
    assert_eq!(code, Some(0), "{said}");
    sessions::open_session(root, "wrap-demo", "wrap-agent").unwrap();
    sessions::write_handoff(root, "wrap-agent", "Earlier checkpoint", "").unwrap();
    clock("18:00:00");
    for turn in ["first", "second"] {
        let (code, said) = home.run(&["day", "end", "--json"]);
        assert_eq!(code, Some(1), "{turn}: {said}");
    }
    let (code, said) = home.run(&["work", "session", "end", "wrap-agent"]);
    assert_eq!(code, Some(1), "{said}");
    sessions::write_handoff(root, "wrap-agent", "Current step complete and saved", "").unwrap();
    let (code, said) = home.run(&["work", "session", "end", "wrap-agent"]);
    assert_eq!(code, Some(0), "{said}");
    let (code, said) = home.run(&["day", "end", "--json"]);
    assert_eq!(code, Some(0), "{said}");
}
