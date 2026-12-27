//! One promise that cannot be saved never drops the others (#2261).
//! One test in its own binary, because it sets the process environment.
use careerbrew_projects::{projects, promises, ProjectError};
use careerbrew_vault::canon::Canon;
use serde_json::{json, Value};

#[test]
fn one_failed_promise_save_keeps_the_others() {
    let base = std::env::temp_dir().join(format!("cb-promise-failures-{}", std::process::id()));
    let root = base.join("data");
    std::fs::create_dir_all(&root).unwrap();
    for (name, value) in [
        ("HOME", base.join("home")),
        ("CAREERBREW_HOME", root.clone()),
        ("CAREERBREW_KEY_FILE", base.join("keys/backup.key")),
    ] {
        std::env::set_var(name, value);
    }
    std::env::set_var("CAREERBREW_EVENTS", "off");
    std::env::set_var("CAREERBREW_ENCRYPT", "off");
    std::env::set_var("CAREERBREW_TEST_OWNER", "1");

    let row = |i: u8| {
        json!({"id": format!("slack:D1:{i}"), "source": "slack", "kind": "dm",
            "at": format!("2026-11-02T08:0{i}:00Z"), "title": "You wrote in a DM", "actor": "me",
            "url": format!("https://slack.example.com/archives/D1/p{i}")})
    };
    let rows = vec![row(1), row(2)];
    let pairs: Vec<(Value, String)> = rows
        .iter()
        .enumerate()
        .map(|(i, row)| (row.clone(), format!("I'll send note {i} today")))
        .collect();
    let mut calls = 0;
    let tracked = promises::track_with(
        &root,
        &rows,
        &pairs,
        None::<&chrono::Utc>,
        &[],
        |name, title, parent, link, kind, promise| {
            calls += 1;
            if calls == 1 {
                return Err(ProjectError::project("broken"));
            }
            projects::add_promise(&root, name, title, parent, link, kind, promise)
        },
    )
    .unwrap();
    assert_eq!((calls, tracked.made.len(), tracked.failed), (2, 1, 1));
    // The event rows: `ok` for the saved one, then `error` for the failed one.
    let text = |value: &str| Canon::Str(value.into());
    let track = |status: &str| {
        vec![
            ("action", text("track")),
            ("status", text(status)),
            ("count", Canon::Int(1.into())),
        ]
    };
    let mut failed = track("error");
    failed.extend([("error", text("ProjectError")), ("story", text("us-99"))]);
    assert_eq!(promises::log_rows(Ok(&tracked)), [track("ok"), failed]);
    let saved = projects::load(&root).unwrap();
    assert_eq!(saved.as_object().unwrap().len(), 1, "{saved}");
    let kept = &saved[promises::name_for("slack:D1:2")];
    assert_eq!(kept["sources"][0]["reference"], true, "{kept}");
    // The link is a pointer: never stale, never read.
    assert!(projects::stale_sources(&root).unwrap().is_empty());
    std::fs::remove_dir_all(base).unwrap();
}
