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
    let live = h.home.parent().unwrap();
    let snap = live.with_file_name("snap");
    std::fs::remove_dir_all(&snap).unwrap();
    copy_tree(live, &snap);
    h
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
