//! Recorded comparisons for changes to the populated PM grade and send paths.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
use oracle::{assert_same, prepare_setup};
#[path = "common/rust29g_home.rs"]
mod fixture;

use common::*;
use std::fs;

const NOW: &str = "2026-12-02T10:00:00";

#[test]
fn the_saved_evidence_stays_available_after_recording_a_grade() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "rust29g-recorded",
        cli: &[&["day", "pm-grade", "--record"]],
        files: fixture::HOME,
    });
    for args in [
        &["work", "focus"][..],
        &["day", "pm-grade"],
        &["day", "pm-grade", "--json"],
        &["day", "pm-grade", "--record"],
        &["day", "pm-grade", "--json", "--record"],
    ] {
        assert_same(&home, args, true, "rust29g-recorded");
    }
    for args in [
        &["day", "send"][..],
        &["day", "send", "--via", "slack"],
        &["day", "send", "--via", "email"],
    ] {
        assert_same(&home, args, true, "rust29g-recorded");
    }
}

#[test]
fn an_error_after_the_plan_write_stays_native() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "rust29g-pm-write-failure",
        cli: &[],
        files: fixture::HOME,
    });
    for side in [Side::Native, Side::Console]
        .into_iter()
        .take(if oracle::recording() { 2 } else { 1 })
    {
        restore(&home);
        fs::create_dir_all(home.data.join("day/.pm-sent-2026-12-01.lock")).unwrap();
        let seen = observe_current(&home, &["day", "pm-grade"], &side);
        assert_eq!(seen.code, Some(2), "{seen:?}");
        assert!(
            seen.stdout
                .contains("could not save the day log and PM draft"),
            "{seen:?}"
        );
        assert!(home.data.join("day/plan-2026-12-02.json").is_file());
        assert!(home.data.join("day/log-2026-12-02.md").is_file());
        assert!(!home.data.join("day/pm-shown-2026-12-02.json").exists());
        assert!(!seen
            .events
            .iter()
            .any(|row| row.contains("cli.native_unsupported")));
    }
}

#[test]
fn send_with_a_blocked_history_lock_keeps_the_day_untouched() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "rust29g-send-blocked",
        cli: &[],
        files: fixture::HOME,
    });
    for side in [Side::Native, Side::Console]
        .into_iter()
        .take(if oracle::recording() { 2 } else { 1 })
    {
        restore(&home);
        fs::create_dir_all(home.data.join("day/.pm-sent-2026-12-01.lock")).unwrap();
        let seen = observe_current(&home, &["day", "send", "--via", "email"], &side);
        assert_eq!(seen.code, Some(2), "{seen:?}");
        assert!(
            seen.stdout.contains("the PM send lock is blocked"),
            "{seen:?}"
        );
        assert!(!home.data.join("day/plan-2026-12-02.json").exists());
        assert!(!home.data.join("day/log-2026-12-02.md").exists());
        assert!(!home.data.join("day/pm-shown-2026-12-02.json").exists());
        assert!(!seen
            .events
            .iter()
            .any(|row| row.contains("cli.native_unsupported")));
    }
}

#[test]
fn sends_accept_pasted_text_and_report_an_absent_connector() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "rust29g-send-text",
        cli: &[],
        files: fixture::HOME,
    });
    for args in [
        &["day", "send", "--text", "Shipped the synthetic café menu."][..],
        &["day", "send", "--text", "Synthetic\u{b}line"],
        &["day", "send", "--yes"],
    ] {
        assert_same(&home, args, true, "rust29g text and connector");
    }
}
