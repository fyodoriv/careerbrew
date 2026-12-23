//! HTTP responses recorded from Python's daylog route on a synthetic home.
use careerbrew_vault::transfer::Context;
use careerbrew_web::http::Request;
use careerbrew_web::server::{Outcome, State};
use serde_json::Value;

#[test]
fn alternate_and_escaped_day_links_match_python() {
    let home = tempfile::tempdir().unwrap();
    let root = home.path().join("data");
    std::fs::create_dir_all(root.join("day")).unwrap();
    let logs = [
        ("2026-11-16", "Saved synthetic Monday\n"),
        ("2026-11-20", "Saved synthetic Friday\n"),
        ("2026-11-21", "Saved synthetic Saturday\n"),
    ];
    std::fs::write(root.join(".plaintext"), "").unwrap();
    for (day, text) in logs {
        std::fs::write(root.join(format!("day/log-{day}.md")), text).unwrap();
    }
    std::env::set_var("HOME", home.path());
    std::env::set_var("CAREERBREW_HOME", &root);
    std::env::set_var("CAREERBREW_KEY_FILE", home.path().join("key"));
    std::env::set_var("CAREERBREW_EVENTS", "off");
    std::env::set_var("DO_NOT_TRACK", "1");
    let state = State::new(
        Context::from_env().unwrap(),
        4173,
        Some("synthetic".into()),
        home.path().join("dist"),
    );
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("fixtures/web_daylog_links.json")).unwrap();
    for case in cases {
        let path = case["path"].as_str().unwrap();
        let status = case["status"].as_u64().unwrap();
        let body = case["answer"].as_str().unwrap();
        let request = Request {
            method: "GET".into(),
            target: path.into(),
            headers: vec![
                ("Host".into(), "127.0.0.1:4173".into()),
                ("X-Careerbrew-Token".into(), "synthetic".into()),
            ],
            http09: false,
        };
        let Outcome::Answer(answer) = state.handle(&request, b"") else {
            panic!("{path} handed over");
        };
        assert_eq!(u64::from(answer.status), status, "{path}");
        assert_eq!(answer.body, body.as_bytes(), "{path}");
    }
    for (day, text) in logs {
        assert_eq!(
            std::fs::read_to_string(root.join(format!("day/log-{day}.md"))).unwrap(),
            text
        );
    }
}
