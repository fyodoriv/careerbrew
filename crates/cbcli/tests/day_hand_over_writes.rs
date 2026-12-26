//! A day command that hands over, or stops, on a damaged saved file does it
//! before its first write (#2262).
mod common;
#[path = "python_need/home.rs"]
mod home;
#[path = "python_need/used.rs"]
mod used;

use common::*;

const NOW: &str = "2026-12-03T10:00:00";

/// The used home of the damaged-file suite with one file replaced.
fn damaged(rel: &str, text: &str) -> Home {
    let h = home::snapshot(false);
    used::fill(&h);
    restore(&h);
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
    assert_stopped_on_a_file(&h, &["day", "log"], 1, rel, "calendar owner");
    // Python's `day end` saves the sessions before it fails; native writes no
    // data file. Its refusal logs its own event.
    restore(&h);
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
    let got = observe(&h, &["day", "end"], &Side::Native);
    assert_eq!(got.code, Some(2), "{}", got.stdout);
    assert!(got.stdout.contains("cannot read day/calendars.yaml;"));
    assert_eq!(data(), before, "day end wrote");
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
