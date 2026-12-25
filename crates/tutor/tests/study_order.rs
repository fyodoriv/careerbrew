//! Which drill comes after a review. One test owns this process's environment
//! and synthetic home (#2047).

use careerbrew_tutor::engine;
use chrono::DateTime;
use serde_json::Value;
use std::path::Path;

#[test]
fn a_due_review_comes_first_then_the_worked_example_of_the_weakest_topic() {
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
