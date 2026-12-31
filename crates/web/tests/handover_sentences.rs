//! #3491: run the web handover inputs without a fallback server.
use careerbrew_vault::transfer::Context;
use careerbrew_web::server::{serve_one, State};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};

// One test owns this binary's environment.
#[test]
fn planner_links_are_shortened_only_for_display() {
    let home = tempfile::tempdir().unwrap();
    let root = home.path().join("records");
    std::fs::create_dir_all(root.join("work")).unwrap();
    std::fs::write(root.join(".plaintext"), "").unwrap();
    std::env::set_var("HOME", home.path());
    std::env::set_var(
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(&root),
    );
    std::env::set_var("CAREERBREW_KEY_FILE", home.path().join("synthetic.key"));
    std::env::set_var("CAREERBREW_NOW", "2026-11-20T09:00");
    std::env::set_var("TZ", "UTC");
    std::fs::write(root.join("settings.yaml"), "timezone: Etc/UTC\n").unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let tasks = root.join("work/tasks.yaml");
    let label = "é".repeat(80);
    let url = format!("https://example.com/{}", "a".repeat(280));
    for task in [
        json!({"id":"a","title":"A","links":[{"label":"x".repeat(81),"url":"https://example.com"}]}),
        json!({"id":"t001","title":"Synthetic task","impact":5,"urgency":5,"estimate_h":1,
            "links":[{"label":format!("{label}!"),"url":format!("{url}!")}]}),
    ] {
        let original = json!({"tasks":[task]}).to_string();
        std::fs::write(&tasks, &original).unwrap();
        let state = State::new(
            Context::from_env().unwrap(),
            4173,
            Some("synthetic".into()),
            home.path().to_owned(),
        );
        for target in [
            "/api/week",
            "/api/focus/today",
            "/api/focus/week",
            "/api/focus/month",
            "/api/focus/tomorrow",
            "/api/focus/now",
            "/api/focus",
            "/api/today",
        ] {
            let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
            write!(client,"GET {target} HTTP/1.1\r\nHost: 127.0.0.1:4173\r\nX-Careerbrew-Token: synthetic\r\nConnection: close\r\n\r\n").unwrap();
            serve_one(&state, listener.accept().unwrap().0);
            let mut answer = String::new();
            client.read_to_string(&mut answer).unwrap();
            assert!(answer.starts_with("HTTP/1.0 200"), "{target}: {answer}");
            if target == "/api/week" && task["id"] == "t001" {
                let body: Value =
                    serde_json::from_str(answer.split_once("\r\n\r\n").unwrap().1).unwrap();
                let block = &body["days"][0]["schedule"][0];
                assert_eq!(block["title"], "Synthetic task");
                assert_eq!(block["links"], json!([{"label":label,"url":url}]));
            }
        }
        assert_eq!(std::fs::read_to_string(&tasks).unwrap(), original);
    }
}
