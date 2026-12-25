// Named exception to clippy.toml: a test checks that a written stamp is strict RFC 3339 (#2095).
#![allow(clippy::disallowed_methods)]
//! This test process owns one synthetic vault.
use careerbrew_tutor::engine;
use std::fs;
use std::path::Path;

#[test]
fn the_ai_engineering_goal_serves_its_drill_topics_first() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    std::env::set_var("CAREERBREW_HOME", root);
    std::env::set_var("CAREERBREW_KEY_FILE", root.join("synthetic.key"));
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let at = chrono::DateTime::parse_from_rfc3339("2026-11-20T09:00:00+00:00").unwrap();
    for (topics, expected) in [("ai engineering", true), ("", false)] {
        fs::write(
            root.join("goals.yaml"),
            format!("queue:\n- {{id: g, kind: job-search, topics: [{topics}]}}\n"),
        )
        .unwrap();
        let focus = ["arrays and hashing".to_owned()];
        let item = engine::next_item(root, &repo, &[], &focus, at)
            .unwrap()
            .unwrap();
        let ai = ["llm system design", "ai debugging", "ai project deep-dive"]
            .contains(&item["topic"].as_str().unwrap());
        assert_eq!(ai, expected, "topics [{topics}] served {}", item["topic"]);
        if expected {
            // The worked example comes first, not the smallest id.
            let first = engine::next_item(root, &repo, &[], &[], at)
                .unwrap()
                .unwrap();
            assert_eq!(first["id"], "ai-sd-support-1-worked");
        }
    }

    // A drill done well stays out of the same session: it is due a day later.
    let item = "arrays-two-pointers-1";
    let met = ["clarify", "approach", "correct", "test"].map(str::to_owned);
    let attempt = engine::Attempt {
        seconds: None,
        at,
        graded_by: "self",
    };
    // The store writes plain files in this synthetic home.
    fs::write(root.join(".plaintext"), "").unwrap();
    let rubrics = engine::resources(root, &repo, "rubrics").unwrap();
    let row = engine::record(root, &repo, &[], &rubrics, item, &met, attempt).unwrap();
    let due = chrono::DateTime::parse_from_rfc3339(row["due"].as_str().unwrap()).unwrap();
    assert!(due >= at + chrono::Duration::days(1), "{due}");
    let later = at + chrono::Duration::minutes(30);
    let next = engine::next_item(root, &repo, &[], &[], later)
        .unwrap()
        .unwrap();
    assert_ne!(next["id"], item);
}
