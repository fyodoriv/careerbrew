//! An alerter pop-up whose helper process cannot start is restored, as
//! Python's `deliver` restores it (#1835).
use std::fs;

#[test]
fn a_helper_that_cannot_start_restores_the_pop_up() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    // One test in this binary, so no other thread reads the environment.
    std::env::set_var("CAREERBREW_HOME", root);
    std::env::set_var("CAREERBREW_KEY_FILE", root.join("absent"));
    std::env::set_var("CAREERBREW_ENCRYPT", "off");
    fs::create_dir_all(root.join("day")).unwrap();
    fs::create_dir_all(root.join("work")).unwrap();
    let state = serde_json::json!({
        "items": [{"id": "n1", "status": "new", "popup": "sent", "popup_id": "p-1", "refs": ["r1"]}],
        "popups": [{"id": "p-1", "ids": ["n1"], "launch_state": "reserved", "refs": {"n1": ["r1"]}}],
    });
    fs::write(root.join("day/notifications.json"), state.to_string()).unwrap();

    let started =
        careerbrew_live::notify::start_presenter(root, "p-1", &root.join("no-helper")).unwrap();

    assert!(!started);
    let saved = careerbrew_live::notify::load(root).unwrap();
    assert_eq!(saved["popups"], serde_json::json!([]));
    assert_eq!(saved["items"][0]["popup"], serde_json::Value::Null);
    assert_eq!(saved["items"][0]["popup_id"], "");
    assert_eq!(saved["items"][0]["pending_refs"], serde_json::json!(["r1"]));
    let events = fs::read_to_string(root.join("logs/events.jsonl")).unwrap();
    assert!(events.contains("notify.error"), "{events}");
}
