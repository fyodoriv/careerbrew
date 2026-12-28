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

/// The settings with `published` recorded for `page-1`.
fn settings(published: &str) -> String {
    let published = match published {
        "" => String::new(),
        at => format!("{at} page-1"),
    };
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
    changed_at(h, name, OLD_SECONDS);
}

/// Sets the modification time of a file or a folder.
fn changed_at(h: &Home, name: &str, seconds: u64) {
    std::fs::File::open(h.data.join(name))
        .unwrap()
        .set_modified(UNIX_EPOCH + Duration::from_secs(seconds))
        .unwrap();
}

/// Opens a second session, of a project the check does not guard.
fn other(h: &Home, id: &str) {
    h.ok(NOW, &["work", "project", "add", "alpha"]);
    h.ok(NOW, &["work", "session", "open", "alpha", "--id", id]);
    h.ok(NOW, &["work", "session", "handoff", id, "next: more"]);
}

/// The saved `ended` time of a session; empty while it is open.
fn ended(h: &Home, id: &str) -> String {
    let text = std::fs::read_to_string(h.data.join("work/sessions.json")).unwrap();
    let state: serde_json::Value = serde_json::from_str(&text).unwrap();
    state["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == id)
        .unwrap()["ended"]
        .as_str()
        .unwrap()
        .to_owned()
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
    // The text is kept, but that handoff never counts as done: after the
    // republish the session needs a new one.
    h.write("settings.yaml", &settings("2099-01-01T00:00:00Z"));
    let (code, out, err) = h.run(NOW, &END);
    assert_eq!(code, 1, "{out}{err}");
    assert!(out.contains("write a fresh handoff"), "{out}");
    h.ok(NOW, &HANDOFF);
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
fn end_all_ends_every_other_session_and_names_the_one_that_stays() {
    let h = coach(&settings(PUBLISHED));
    other(&h, "a1");
    let (code, out, err) = h.run(NOW, &["work", "session", "end", "--all"]);
    assert_eq!(code, 1, "{out}{err}");
    assert!(err.contains("c1 stays open"), "{err}");
    assert!(!ended(&h, "a1").is_empty(), "{out}{err}");
    assert!(ended(&h, "c1").is_empty(), "{out}{err}");
}

#[test]
fn an_old_saved_empty_id_does_not_hold_end_all() {
    let h = coach(&settings(PUBLISHED));
    other(&h, "a1");
    let text = std::fs::read_to_string(h.data.join("work/sessions.json")).unwrap();
    h.write("work/sessions.json", &text.replace("\"c1\"", "\"local_\""));
    let (code, out, err) = h.run(NOW, &["work", "session", "end", "--all"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(!ended(&h, "a1").is_empty(), "{out}{err}");
    assert!(ended(&h, "local_").is_empty(), "{out}{err}");
}

#[test]
fn an_exact_session_id_wins_over_the_project_name() {
    let h = coach(&settings(PUBLISHED));
    other(&h, "career-coach");
    h.ok(NOW, &["work", "session", "end", "career-coach"]);
    assert!(!ended(&h, "career-coach").is_empty());
    assert!(ended(&h, "c1").is_empty());
}

#[test]
fn the_next_day_does_not_archive_a_handoff_with_a_stale_page() {
    let h = coach(&settings(PUBLISHED));
    other(&h, "a1");
    assert_eq!(h.run(NOW, &HANDOFF).0, 1);
    // `day start` runs the sweep.
    let (_, out, err) = h.run("2026-09-15T09:00:00Z", &["day", "start", "--json"]);
    // The other session shows that the sweep ran.
    assert!(!ended(&h, "a1").is_empty(), "{out}{err}");
    assert!(ended(&h, "c1").is_empty());
}

#[test]
fn a_record_that_cannot_be_read_is_named() {
    let future = settings("2099-01-01T00:00:00Z");
    let h = coach(&future);
    h.write("work/evidence.jsonl/x", "");
    let (code, _, err) = h.run(NOW, &HANDOFF);
    assert_eq!(code, 1, "{err}");
    assert!(err.contains("evidence log cannot be read"), "{err}");

    let h = coach(&future.replace("coach.md", "notes"));
    h.write("notes/x", "");
    let (code, _, err) = h.run(NOW, &HANDOFF);
    assert_eq!(code, 1, "{err}");
    assert!(err.contains("coach_source_file cannot be read"), "{err}");
}

#[test]
fn another_page_id_voids_the_publish_time() {
    let h = coach(&settings("2099-01-01T00:00:00Z").replace("id: page-1", "id: page-2"));
    let (code, _, err) = h.run(NOW, &HANDOFF);
    assert_eq!(code, 1, "{err}");
    assert!(err.contains("not for this page"), "{err}");
}

#[test]
fn a_change_in_the_publish_second_is_a_change() {
    let h = coach(&settings(PUBLISHED));
    // 2010-01-01T00:00:00Z, the publish time.
    changed_at(&h, "coach.md", 1_262_304_000);
    let (code, _, err) = h.run(NOW, &HANDOFF);
    assert_eq!(code, 1, "{err}");
    assert!(err.contains("top action changed"), "{err}");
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
