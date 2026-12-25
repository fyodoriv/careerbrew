//! Which drill a new learner gets first, and after a review. One test owns
//! this process's environment and synthetic homes (#2047).

// Named exception to clippy.toml: a test builds a fixed time from a literal (#2095).
#![allow(clippy::disallowed_methods)]

use careerbrew_tutor::engine;
use chrono::DateTime;
use serde_json::Value;
use std::path::Path;

#[test]
fn a_new_learner_and_a_review_each_lead_to_the_worked_example() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    std::fs::write(root.join(".plaintext"), "").unwrap();
    std::env::set_var("CAREERBREW_HOME", root);
    std::env::set_var("CAREERBREW_KEY_FILE", root.join("synthetic.key"));
    std::env::set_var("CAREERBREW_EVENTS", "off");
    let rubrics = engine::resources(root, &repo, "rubrics").unwrap();
    let at = DateTime::parse_from_rfc3339("2026-01-01T00:00:00+00:00").unwrap();
    let attempt = |at| engine::Attempt {
        seconds: None,
        at,
        graded_by: "self",
    };

    // A new learner of one topic: each served drill is recorded as failed.
    let focus = ["staff system design".to_owned()];
    let mut stages = Vec::new();
    for _ in 0..3 {
        let item = engine::next_item(root, &repo, &[], &focus, at)
            .unwrap()
            .unwrap();
        stages.push(item["stage"].as_str().unwrap_or_default().to_owned());
        let id = item["id"].as_str().unwrap();
        engine::record(root, &repo, &[], &rubrics, id, &[], attempt(at)).unwrap();
    }
    assert_eq!(stages, ["worked", "faded", "faded"]);

    // A fresh home for the unfiltered picker.
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    std::fs::write(root.join(".plaintext"), "").unwrap();
    std::env::set_var("CAREERBREW_HOME", root);
    std::env::set_var("CAREERBREW_KEY_FILE", root.join("synthetic.key"));

    // A behavioral drill sorts before the staff IDs, and behavioral has mastery.
    let mut bank = engine::items(root, &repo, &[]).unwrap();
    bank.retain(|_, item| item["topic"] == "behavioral" || item["topic"] == "staff system design");
    let review_id = "beh-conflict-1";
    let all_rubrics = engine::rubrics(root, &repo, &rubrics).unwrap();
    let met: Vec<String> = all_rubrics["behavioral"]["criteria"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].as_str().unwrap().to_owned())
        .collect();
    engine::record(root, &repo, &[], &rubrics, review_id, &met, attempt(at)).unwrap();
    let due = engine::cards(root).unwrap()[review_id].due;
    let next = || -> Value {
        engine::select_next(
            &bank,
            &[],
            &engine::cards(root).unwrap(),
            &[],
            due,
            || Ok(false),
            || engine::attempts(root),
        )
        .unwrap()
        .unwrap()
    };
    let review = next();
    assert_eq!(review["mode"], "review");
    assert_eq!(review["id"], review_id);
    engine::record(root, &repo, &[], &rubrics, review_id, &met, attempt(due)).unwrap();
    let new = next();
    assert_eq!(new["mode"], "learn");
    assert_eq!(new["topic"], "staff system design");
    assert_eq!(new["stage"], "worked");
}
