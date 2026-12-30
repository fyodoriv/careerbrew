//! A day command that hands over, or stops, on a damaged saved file does it
//! before its first write (#2262).
mod common;
#[path = "python_need/home.rs"]
mod home;
#[path = "common/oracle.rs"]
mod oracle;
#[path = "python_need/used.rs"]
mod used;

use common::*;

const NOW: &str = "2026-12-03T10:00:00";

/// The used home of the damaged-file suite with one file replaced.
fn damaged(rel: &str, text: &str) -> Home {
    let h = home::snapshot(false);
    used::fill(&h);
    restore(&h);
    // Keep only events from the command the case exercises.
    std::fs::remove_file(h.data.join("logs/events.jsonl")).unwrap();
    let keys = |create| careerbrew_vault::synthetic::key_for_data(&h.data, h.key.as_ref(), create);
    careerbrew_vault::store::Store::new(&h.data, true, &keys)
        .write_text(&h.data.join(rel), text)
        .unwrap();
    keep(&h);
    h
}

/// Takes the home's snapshot again: each run starts from it.
fn keep(h: &Home) {
    let live = h.home.parent().unwrap();
    let snap = live.with_file_name("snap");
    std::fs::remove_dir_all(&snap).unwrap();
    copy_tree(live, &snap);
}

#[test]
fn day_start_and_run_hand_over_projects_of_another_shape_with_no_write() {
    strict(NOW);
    let h = damaged("work/projects.yaml", "projects: text\n");
    for args in [&["day", "start"][..], &["day", "run"]] {
        assert_refused_unwritten(&h, args, "projects");
    }
}

#[test]
fn day_run_hands_over_a_repeated_machine_key_with_no_write() {
    strict(NOW);
    // The last value of a key wins, so the role is empty.
    let text = "role: personal\nlabel: personal\nrole: null\n";
    let h = damaged("machine.yaml", text);
    assert_refused_unwritten(&h, &["day", "run"], "machine");
}

#[test]
fn day_log_and_end_stop_on_a_numeric_calendar_owner() {
    strict(NOW);
    let text = "calendars:\n- {kind: ics, path: ~/sample.ics, me: 99999999999999999999}\n";
    let h = damaged("day/calendars.yaml", text);
    // `day log` exits 1 there, as Python does.
    let rel = "day/calendars.yaml";
    let args = &["day", "log"];
    let reference = oracle::reference_current(&h, args, serde_json::json!(oracle::start(&h, args)));
    assert_stopped_like(&h, args, 1, rel, "calendar owner", reference);
    // Python's `day end` saves the sessions before it fails; native writes no
    // data file. Its refusal logs its own event.
    restore(&h);
    stops_unwritten(&h, &["day", "end"], 2, rel);
}

#[test]
fn damaged_history_is_not_a_new_check() {
    strict(NOW);
    let h = damaged(
        "work/checks.yaml",
        "checks:\n- {name: sample, every: 1w, runs: [{at: 0}]}\n",
    );
    assert_damage(&h, &["day", "plan"], "error: work/checks.yaml, item 1, key runs: invalid runs (fix: restore it from a backup). Nothing was changed.");
    let valid = damaged(
        "work/checks.yaml",
        "checks:\n- {name: sample, every: 1w, runs: []}\n",
    );
    let got = observe(&valid, &["day", "plan"], &Side::Native);
    assert_eq!(got.code, Some(0));
    assert!(got.stdout.contains("check never: sample (never run)"));
}

#[test]
fn start_refuses_damaged_links_before_saving_the_log() {
    strict(NOW);
    let h = damaged(
        "work/tasks.yaml",
        "tasks:\n- {id: t001, title: sample, links: [[]]}\n",
    );
    assert_damage(&h, &["start", "--no-refresh", "--no-web", "--no-watch"], "error: work/tasks.yaml, item 1, key links: invalid links (fix: restore it from a backup). Nothing was changed.");
}

#[test]
fn day_plan_and_next_stop_on_a_numeric_calendar_owner() {
    strict(NOW);
    let text = "calendars:\n- {kind: ics, path: ~/sample.ics, me: 7}\n";
    let h = damaged("day/calendars.yaml", text);
    for args in [&["day", "plan"], &["day", "next"]] {
        restore(&h);
        assert_damage(&h,args,"error: day/calendars.yaml, item 1, key me: key me needs addresses (fix: write me as a list of email addresses). Nothing was changed.");
    }
}

/// Native refuses by name and writes no data file. Python may save some of the
/// day before it fails, so the files are compared with the home before the run.
fn stops_unwritten(h: &Home, args: &[&str], code: i32, rel: &str) {
    let data = || {
        let mut rows = Vec::new();
        // The refusal logs its own event under `logs/`. A lock file holds no
        // data: a read may take one before it knows the answer.
        walk(&h.data, &h.data, &mut rows);
        rows.retain(|row| !row.starts_with("logs/") && !row.contains(".lock "));
        rows.sort();
        rows
    };
    let before = data();
    let got = observe(h, args, &Side::Native);
    assert_eq!(got.code, Some(code), "{args:?}: {}", got.stdout);
    let said = format!("cannot read {rel};");
    assert!(got.stdout.contains(&said), "{args:?}: {}", got.stdout);
    assert_eq!(data(), before, "{args:?} wrote");
}

#[test]
fn pm_grade_and_send_stop_on_an_edit_history_row_that_is_no_mapping() {
    strict(NOW);
    let h = damaged("day/pm-edits.jsonl", "100000000000000000000\n");
    for args in [&["day", "pm-grade"][..], &["day", "send"]] {
        restore(&h);
        let reference =
            oracle::reference_current(&h, args, serde_json::json!(oracle::start(&h, args)));
        assert_ne!(reference.code, Some(0), "{args:?}");
        restore(&h);
        stops_unwritten(&h, args, 1, "day/pm-edits.jsonl");
    }
}

#[test]
fn day_history_stops_on_a_folder_for_the_sent_update() {
    strict(NOW);
    let h = damaged("day/pm-sent-2026-12-02.md", "Sample: a\n");
    let live = h.home.parent().unwrap();
    for root in [h.data.clone(), live.with_file_name("snap")] {
        let at = if root == h.data {
            root
        } else {
            root.join(h.data.strip_prefix(live).unwrap())
        };
        std::fs::remove_file(at.join("day/pm-sent-2026-12-02.md")).unwrap();
        std::fs::create_dir(at.join("day/pm-sent-2026-12-02.md")).unwrap();
    }
    let args = &["day", "history"];
    let reference = oracle::reference_current(&h, args, serde_json::json!(oracle::start(&h, args)));
    assert_ne!(reference.code, Some(0));
    restore(&h);
    let got = observe(&h, &["day", "history"], &Side::Native);
    assert_eq!(got.code, Some(1), "{}", got.stdout);
    assert!(got
        .stdout
        .contains("cannot read day/pm-sent-2026-12-02.md;"));
}

#[test]
fn day_start_hands_over_a_sign_in_ask_that_is_too_long_with_no_write() {
    strict(NOW);
    let settings = |name: &str| {
        let base = used::files()["settings.yaml"].replace(
            "- /sample-step",
            &format!("- step: /sample-{name}\n  uses: [browser:shared]"),
        );
        format!("{base}work_signin_probe: 'false'\n")
    };
    // The short name is served, so the hand-over below is from the ask.
    let h = damaged("settings.yaml", &settings("a"));
    let got = observe(&h, &["day", "start"], &Side::Native);
    assert_eq!(got.code, Some(0), "{}", got.stdout);
    let h = damaged("settings.yaml", &settings(&"a".repeat(80)));
    assert_refused_unwritten(&h, &["day", "start"], "long sign-in ask");
}

#[test]
fn a_calendar_that_does_not_parse_stops_no_day_command() {
    strict(NOW);
    let text = "calendars:\n- {kind: ics, path: ~/sample.ics, me: 7}\n";
    let h = damaged("day/calendars.yaml", text);
    let broken = "BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:sample\n";
    for body in ["", "<html><body>Sign in</body></html>\n", broken] {
        std::fs::write(h.home.join("sample.ics"), body).unwrap();
        keep(&h);
        for args in [&["day", "log"][..], &["day", "end"]] {
            let got = observe(&h, args, &Side::Native);
            assert!(
                !got.stdout.contains("cannot read day/calendars.yaml;"),
                "{args:?}: {body:?}: {}",
                got.stdout
            );
        }
    }
}

#[test]
fn day_end_of_an_ended_day_reads_no_calendar() {
    strict(NOW);
    let text = "calendars:\n- {kind: ics, path: ~/sample.ics, me: 7}\n";
    let record =
        "{\"end\": {\"at\": \"2026-12-03T09:00:00-05:00\", \"by\": \"owner\", \"loops\": {}, \"pm\": {}}}\n";
    let h = damaged("day/calendars.yaml", text);
    let keys = |create| careerbrew_vault::synthetic::key_for_data(&h.data, h.key.as_ref(), create);
    careerbrew_vault::store::Store::new(&h.data, true, &keys)
        .write_text(&h.data.join("day/work-2026-12-03.json"), record)
        .unwrap();
    keep(&h);
    let got = observe(&h, &["day", "end"], &Side::Native);
    assert!(
        !got.stdout.contains("cannot read day/calendars.yaml;"),
        "{}",
        got.stdout
    );
}

#[path = "common/day_checkout.rs"]
mod day_checkout;

/// Repeat the served sign-in case above on main while its upstream advances.
/// The unmarked control must turn the hosted checkout check red (#3428).
#[test]
fn a_test_start_cannot_move_the_checkout_running_it() {
    use std::path::Path;
    use std::process::Command;

    fn git(dir: &Path, args: &[&str]) -> String {
        let out = Command::new("git")
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .current_dir(dir)
            .args([
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=test@example.com",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?}: {out:?}");
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }

    strict(NOW);
    let settings = used::files()["settings.yaml"].replace(
        "- /sample-step",
        "- step: /sample-a\n  uses: [browser:shared]",
    );
    for marked in [false, true] {
        let mut h = damaged(
            "settings.yaml",
            &format!("{settings}work_signin_probe: 'false'\n"),
        );
        let base = h._dir.path();
        let origin = base.join("origin");
        let clone = base.join("day-checkout");
        git(base, &["init", "-q", "-b", "main", "origin"]);
        let commit = |text: &str| {
            std::fs::write(origin.join("revision"), text).unwrap();
            git(&origin, &["add", "revision"]);
            git(&origin, &["commit", "-qm", text]);
            git(&origin, &["rev-parse", "HEAD"])
        };
        let event = commit("event");
        git(base, &["clone", "-q", "origin", "day-checkout"]);
        let newer = commit("newer");
        day_checkout::isolate(&mut h, &repo());
        assert_eq!(git(&clone, &["rev-parse", "HEAD"]), event);
        let mut start = native_command(&h, &["day", "start"]);
        start.current_dir(&clone);
        if !marked {
            std::fs::remove_file(h.data.with_file_name(".records.careerbrew-test-owner")).unwrap();
        }
        let out = start.output().unwrap();
        assert!(out.status.success(), "{out:?}");
        let check = |clean| {
            // Replay puts Git on PATH but leaves Bash off it.
            let result = Command::new("/bin/bash")
                .arg(repo().join("scripts/check-test-checkout.sh"))
                .current_dir(&clone)
                .env("GITHUB_SHA", &event)
                .output()
                .unwrap();
            let message = String::from_utf8(result.stderr).unwrap();
            assert_eq!(result.status.success(), clean, "{message}");
            message
        };
        let message = check(marked);
        if marked {
            assert_eq!(git(&clone, &["rev-parse", "HEAD"]), event);
            assert_eq!(git(&clone, &["rev-parse", "origin/main"]), event);
            std::fs::write(clone.join("revision"), "dirty").unwrap();
            assert!(check(false).contains("revision"));
            git(&clone, &["add", "revision"]);
            assert!(check(false).contains("revision"));
        } else {
            assert_eq!(git(&clone, &["rev-parse", "HEAD"]), newer);
            assert!(
                message.contains(&newer) && message.contains(&event),
                "{message}"
            );
        }
    }
}
