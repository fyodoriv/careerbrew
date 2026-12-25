// Named exception to clippy.toml: a test checks that a written stamp is strict RFC 3339 (#2095).
#![allow(clippy::disallowed_methods)]
//! Ratings, schedule order, mastery and refusals through the tutor engine.
//! One test owns this process's environment and synthetic home.

use careerbrew_tutor::{engine, fsrs};
use chrono::{DateTime, Duration};
use std::path::Path;

#[test]
fn drill_answers_rate_schedule_and_explain_themselves() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    std::fs::write(root.join(".plaintext"), "").unwrap();
    std::env::set_var("CAREERBREW_HOME", root);
    std::env::set_var("CAREERBREW_KEY_FILE", root.join("synthetic.key"));
    std::env::set_var("CAREERBREW_EVENTS", "off");
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let rubrics = engine::resources(root, &repo, "rubrics").unwrap();
    let t0 = DateTime::parse_from_rfc3339("2026-01-01T00:00:00+00:00").unwrap();
    let record = |item: &str, met: &[&str], at| {
        let met = met.iter().map(|id| (*id).to_owned()).collect::<Vec<_>>();
        let attempt = engine::Attempt {
            seconds: None,
            at,
            graded_by: "self",
        };
        engine::record(root, &repo, &[], &rubrics, item, &met, attempt)
    };
    for (score, rating) in [(0.4, 1), (0.6, 2), (0.8, 3), (1.0, 4)] {
        assert_eq!(fsrs::score_to_rating(score), rating, "{score}");
    }

    // A new item is taught first and comes back as a review when due.
    let focus = ["system design".to_owned()];
    let next = |at| {
        engine::next_item(root, &repo, &[], &focus, at)
            .unwrap()
            .unwrap()
    };
    let first = next(t0);
    assert_eq!(first["mode"], "learn");
    assert_eq!(first["topic"], "system design");
    assert!(!first["teach"].as_str().unwrap().is_empty());
    let id = first["id"].as_str().unwrap();
    let row = record(id, &["requirements"], t0).unwrap();
    assert_eq!(row["rating"], "again");
    assert!(row["missed"].to_string().contains("\"estimates\""), "{row}");
    let again = next(t0 + Duration::days(2));
    assert_eq!(again["id"], first["id"]);
    assert_eq!(again["mode"], "review");

    let topics = ["behavioral".to_owned()];
    let ready = || engine::readiness(root, &repo, &[], &rubrics, &topics, t0).unwrap();
    assert_eq!(ready(), 0.0);
    let full = ["star", "ownership", "result", "tradeoff", "learning"];
    record("beh-conflict-1", &full, t0).unwrap();
    record("beh-impact-1", &full, t0).unwrap();
    assert!(ready() > 0.9, "{}", ready());

    let err = record("beh-conflict-1", &["vibes"], t0).unwrap_err();
    assert!(
        err.message.contains("unknown criteria ['vibes']"),
        "{err:?}"
    );

    // The missed criteria are named, and the review day is the saved zone's.
    std::fs::write(
        root.join("settings.yaml"),
        "timezone: America/Los_Angeles\n",
    )
    .unwrap();
    let at = DateTime::parse_from_rfc3339("2026-12-15T01:30:00+00:00").unwrap();
    let row = record("arrays-two-pointers-1", &[], at).unwrap();
    assert!(
        row["due"].as_str().unwrap().starts_with("2026-12-16"),
        "{row}"
    );
    let lines = engine::feedback(root, &repo, &[], &rubrics, &row).unwrap();
    assert!(
        lines[0].contains("again; next review 2026-12-15"),
        "{lines:?}"
    );

    // Feedback after a partly met rubric names a missed criterion.
    let row = record("arrays-two-pointers-1", &["correct"], at).unwrap();
    let text = engine::feedback(root, &repo, &[], &rubrics, &row)
        .unwrap()
        .join(" ");
    assert!(text.to_lowercase().contains("complexity"), "{text}");
    assert!(text.contains("again"), "{text}");
}
