//! Dashboard requests with saved synthetic work and an installed plugin.

use careerbrew_vault::transfer::Context;
use careerbrew_web::http::Request;
use careerbrew_web::server::{Outcome, State};
use serde_json::{json, Value};
use std::path::PathBuf;

fn get(state: &State, target: &str) -> (u16, Value) {
    let request = Request {
        method: "GET".into(),
        target: target.into(),
        headers: vec![
            ("Host".into(), "127.0.0.1:4173".into()),
            ("X-Careerbrew-Token".into(), "synthetic".into()),
        ],
        http09: false,
    };
    let Outcome::Answer(answer) = state.handle(&request, b"") else {
        panic!("{target} handed over");
    };
    (answer.status, serde_json::from_slice(&answer.body).unwrap())
}

#[test]
fn saved_day_links_and_plugin_dashboard_stay_native() {
    let home = tempfile::tempdir().unwrap();
    let root = home.path().join("data");
    let write = |name: &str, text: &str| {
        let path = root.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write(".plaintext", "");
    write("day/log-2026-11-20.md", "Saved synthetic day\n");
    write("day/log-2026-11-16.md", "Saved synthetic Monday\n");
    write(
        "plugins.lock.json",
        r#"{"plugins":{"sample":{"name":"sample","version":"1.0.0"}}}"#,
    );
    write(
        "plugins/sample/careerbrew-plugin.yaml",
        "name: sample\nversion: 1.0.0\n",
    );
    write(
        "day/inbox.json",
        r#"{"items":[{"id":"synthetic-question","status":"open","type":"question","kind":"impact","text":"What changed?","data":{"title":"Synthetic work"}}]}"#,
    );
    std::env::set_var("HOME", home.path());
    std::env::set_var("CAREERBREW_HOME", &root);
    std::env::set_var("CAREERBREW_KEY_FILE", home.path().join("key"));
    std::env::set_var("CAREERBREW_EVENTS", "off");
    std::env::set_var("CAREERBREW_NOW", "2026-11-20T10:00:00+00:00");
    std::env::set_var("DO_NOT_TRACK", "1");
    let state = State::new(
        Context::from_env().unwrap(),
        4173,
        Some("synthetic".into()),
        PathBuf::new(),
    );

    for (link, day) in [
        ("20261120", "20261120"),
        ("2026-W47-5", "2026-W47-5"),
        ("2026W475", "2026W475"),
        ("2026%2D11%2D20", "2026-11-20"),
    ] {
        assert_eq!(
            get(&state, &format!("/api/daylog/{link}")),
            (
                200,
                json!({"day": day, "markdown": "Saved synthetic day\n"})
            )
        );
    }
    for day in ["2026-W47", "2026W47"] {
        assert_eq!(
            get(&state, &format!("/api/daylog/{day}")),
            (
                200,
                json!({"day": day, "markdown": "Saved synthetic Monday\n"})
            )
        );
    }
    for link in [
        "2026-W475",
        "20261131",
        "9999-W52-7",
        "%FF",
        "..%2Fsettings",
    ] {
        assert_eq!(
            get(&state, &format!("/api/daylog/{link}")),
            (400, json!({"error": "use a date like 2026-10-20"}))
        );
    }
    assert_eq!(
        get(&state, "/api/daylog/2026W476"),
        (404, json!({"error": "no log kept for 2026W476"}))
    );
    let (status, overview) = get(&state, "/api/overview");
    assert_eq!(status, 200);
    assert_eq!(
        overview["plugins"],
        json!([{"name":"sample","version":"1.0.0","extends":null}])
    );
    assert!(root.join("day/watch.lock").is_file());
    let (status, inbox) = get(&state, "/api/inbox");
    assert_eq!(status, 200);
    assert_eq!(inbox["inbox"][0]["text"], "What changed?");
    assert_eq!(inbox["groups"], json!([]));
    assert_eq!(inbox["expired"], json!([]));
}
