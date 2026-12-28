//! #199: a career-coach session is not done while its page is older than the
//! last evidence or top-action change. Synthetic records only.
mod port_home;

use port_home::Home;
use std::time::{Duration, UNIX_EPOCH};

const NOW: &str = "2026-09-14T09:00:00Z";
/// 2001-09-09, older than every publish time below.
const OLD_SECONDS: u64 = 1_000_000_000;
const PUBLISHED: &str = "2010-01-01T00:00:00Z";
const BASE: &str = "work_checkouts: []\nwork_session_cap: 9\n";

fn settings(published: &str) -> String {
    format!(
        "{BASE}coach_page_id: page-1\ncoach_source_file: coach.md\ncoach_published_at: \"{published}\"\n"
    )
}

/// A home with one open `career-coach` session and a source file.
fn coach(settings: &str) -> Home {
    let h = Home::new(&[("settings.yaml", settings), ("coach.md", "top action\n")]);
    h.ok(NOW, &["work", "project", "add", "career-coach"]);
    h.ok(
        NOW,
        &["work", "session", "open", "career-coach", "--id", "c1"],
    );
    h
}

fn age(h: &Home, name: &str) {
    std::fs::File::options()
        .write(true)
        .open(h.data.join(name))
        .unwrap()
        .set_modified(UNIX_EPOCH + Duration::from_secs(OLD_SECONDS))
        .unwrap();
}

const HANDOFF: [&str; 5] = ["work", "session", "handoff", "c1", "next: publish"];
const END: [&str; 4] = ["work", "session", "end", "c1"];

#[test]
fn a_changed_top_action_fails_the_handoff_and_the_end() {
    let h = coach(&settings(PUBLISHED));
    let (code, out, err) = h.run(NOW, &HANDOFF);
    assert_eq!(code, 1, "{out}{err}");
    assert!(out.contains("handoff written for session c1"), "{out}");
    assert!(err.contains("top action changed"), "{err}");

    let (code, out, err) = h.run(NOW, &END);
    assert_eq!(code, 1, "{out}{err}");
    assert!(err.contains("top action changed"), "{err}");
    // The session stays open, so a republish then a second `end` works.
    h.write("settings.yaml", &settings("2099-01-01T00:00:00Z"));
    h.ok(NOW, &END);
}

#[test]
fn new_evidence_after_the_publish_is_named() {
    let h = coach(&settings(PUBLISHED));
    age(&h, "coach.md");
    h.ok(NOW, &HANDOFF);
    h.ok(NOW, &["work", "note", "Synthetic canary thanks"]);
    let (code, out, err) = h.run(NOW, &HANDOFF);
    assert_eq!(code, 1, "{out}{err}");
    assert!(err.contains("evidence changed"), "{err}");
}

#[test]
fn a_page_published_after_the_last_change_passes() {
    let h = coach(&settings("2099-01-01T00:00:00Z"));
    h.ok(NOW, &HANDOFF);
    h.ok(NOW, &END);
}

#[test]
fn no_recorded_publish_and_half_a_setup_both_fail() {
    for (settings, reason) in [
        (settings(""), "no publish time"),
        (
            format!("{BASE}coach_page_id: page-1\n"),
            "coach_source_file",
        ),
    ] {
        let h = coach(&settings);
        let (code, _, err) = h.run(NOW, &HANDOFF);
        assert_eq!(code, 1, "{err}");
        assert!(err.contains(reason), "{err}");
    }
}

#[test]
fn the_check_is_off_by_default_and_for_other_projects() {
    let h = coach(BASE);
    h.ok(NOW, &HANDOFF);
    h.ok(NOW, &END);

    let h = coach(&settings(PUBLISHED));
    h.ok(NOW, &["work", "project", "add", "alpha"]);
    h.ok(NOW, &["work", "session", "open", "alpha", "--id", "a1"]);
    h.ok(NOW, &["work", "session", "handoff", "a1", "next: more"]);
    h.ok(NOW, &["work", "session", "end", "a1"]);
}

#[test]
fn the_three_settings_stay_out_of_the_list_until_set() {
    let h = Home::new(&[("settings.yaml", BASE)]);
    let listed = h.ok(NOW, &["config", "show"]);
    assert!(!listed.contains("coach_"), "{listed}");
    h.ok(NOW, &["config", "set", "coach_published_at", PUBLISHED]);
    let listed = h.ok(NOW, &["config", "show"]);
    assert!(listed.contains("coach_published_at"), "{listed}");
}
