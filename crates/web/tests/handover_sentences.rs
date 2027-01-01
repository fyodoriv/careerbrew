//! #3491: run the web handover inputs without a fallback server.
use careerbrew_vault::transfer::Context;
use careerbrew_web::server::{serve_one, Owner, State, ROUTES};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};

// One test owns this binary's environment.
#[test]
fn web_inputs_without_a_python_handler() {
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
    std::env::set_var("CAREERBREW_EXTRA_KNOWLEDGE", "0");
    assert!(ROUTES
        .iter()
        .all(|route| matches!(route.owner, Owner::Native | Owner::Ported(_))));
    std::fs::write(root.join("settings.yaml"), "timezone: Etc/UTC\n").unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let state = || {
        State::new(
            Context::from_env().unwrap(),
            4173,
            Some("synthetic".into()),
            home.path().to_owned(),
        )
    };
    let ask = |server: &State, method: &str, target: &str, status: u16| {
        let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let body = if method == "POST" { "{}" } else { "" };
        write!(
            client,
            "{method} {target} HTTP/1.1\r\nHost: 127.0.0.1:4173\r\n\
            X-Careerbrew-Token: synthetic\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
        serve_one(server, listener.accept().unwrap().0);
        let mut answer = String::new();
        client.read_to_string(&mut answer).unwrap();
        assert!(
            answer.starts_with(&format!("HTTP/1.0 {status} ")),
            "{target}: {answer}"
        );
        answer.split_once("\r\n\r\n").unwrap().1.to_owned()
    };
    std::fs::write(home.path().join("index.html"), "Synthetic page").unwrap();
    assert_eq!(ask(&state(), "GET", "/", 200), "Synthetic page");
    for method in ["GET", "POST"] {
        assert!(ask(&state(), method, "/api/not-a-route", 404).contains("no such endpoint"));
    }
    let refused: Value = serde_json::from_str(&ask(&state(), "POST", "/api/goals", 502)).unwrap();
    let causes = careerbrew_web::refusal::sentences("POST /api/goals", "webroute");
    assert_eq!(
        refused["error"],
        format!(
            "The server could not apply this change. Check the submitted values and saved files, then retry. Nothing was changed. Possible causes: {}",
            causes.join(" ")
        )
    );
    assert!(!root.join("goals.yaml").exists());

    #[cfg(unix)]
    for (case, file, contents, mode) in [
        ("terms", "sensitive-terms.txt", "SyntheticTerm", 0),
        ("profile", "profile.yaml", "{}", 0),
        ("damaged", "profile.yaml", "sensitive: [", 0o600),
        ("long", "sensitive-terms.txt", "SyntheticTerm", 0),
    ] {
        use std::os::unix::fs::PermissionsExt;
        let records = home.path().join(case);
        std::fs::create_dir_all(records.join("work")).unwrap();
        std::env::set_var(
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(&records),
        );
        std::fs::write(records.join(".plaintext"), "").unwrap();
        std::fs::write(records.join("settings.yaml"), "timezone: Etc/UTC\n").unwrap();
        let source = records.join(file);
        std::fs::write(&source, contents).unwrap();
        std::fs::set_permissions(source, std::fs::Permissions::from_mode(mode)).unwrap();
        let mut links = json!([{"label":"Guide","url":"https://example.com/help"},
            "Notes=https://example.com/info"]);
        if case == "long" {
            links[0]["url"] = json!(format!("https://example.com/{}", "a".repeat(281)));
        }
        std::fs::write(
            records.join("work/tasks.yaml"),
            json!({"tasks":[{
                "id":"t001","title":"Synthetic task","impact":5,"urgency":5,"estimate_h":1,
                "links":links
            }]})
            .to_string(),
        )
        .unwrap();
        let server = state();
        for target in [
            "/api/today",
            "/api/focus/now",
            "/api/focus/today",
            "/api/focus/tomorrow",
            "/api/focus/week",
            "/api/focus/month",
            "/api/focus/quarter",
            "/api/focus/year",
            "/api/focus/company",
        ] {
            if case == "long" {
                let answer = ask(&server, "GET", target, 500);
                assert!(answer.contains("sensitive-terms.txt"), "{target}: {answer}");
                continue;
            }
            let answer = ask(&server, "GET", target, 200);
            if target == "/api/today" {
                let body: Value = serde_json::from_str(&answer).unwrap();
                assert_eq!(
                    body["plan"]["schedule"][0]["links"],
                    json!([
                        {"label":"Guide","url":"https://example.com/help"},
                        {"label":"Notes","url":"https://example.com/info"}
                    ]),
                    "{case}"
                );
            }
        }
    }
    std::env::set_var("CAREERBREW_HOME", &root);
    let tasks = root.join("work/tasks.yaml");
    std::fs::write(root.join("sensitive-terms.txt"), "ZorblattExample\n").unwrap();
    let label = "é".repeat(80);
    let url = format!("https://example.com/{}", "a".repeat(280));
    let prefix = "x".repeat(69);
    let path = format!("https://example.com/{}/", "b".repeat(269));
    for task in [
        json!({"id":"a","title":"A","links":[{"label":"x".repeat(81),"url":"https://example.com"}]}),
        json!({"id":"t001","title":"Synthetic task","impact":5,"urgency":5,"estimate_h":1,
            "links":[{"label":format!("{label}!"),"url":format!("{url}!")},
                {"label":format!("{prefix} ZorblattExample"),"url":format!("{path}ZorblattExample/tail")},
                format!("{prefix} ZorblattExample={path}ZorblattExample/tail"), url]}),
    ] {
        let original = json!({"tasks":[task]}).to_string();
        std::fs::write(&tasks, &original).unwrap();
        let server = state();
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
            let answer = ask(&server, "GET", target, 200);
            if target == "/api/week" && task["id"] == "t001" {
                let body: Value = serde_json::from_str(&answer).unwrap();
                let block = &body["days"][0]["schedule"][0];
                assert_eq!(block["title"], "Synthetic task");
                assert_eq!(
                    block["links"],
                    json!([{"label":label,"url":format!("{url}!")},
                    {"label":format!("{prefix} [REDACTED]"),"url":format!("{path}[REDACTED]/tail")},
                    {"label":format!("{prefix} [REDACTED]"),"url":format!("{path}[REDACTED]/tail")},
                    {"label":format!("example.com/{}", "a".repeat(68)), "url":url}])
                );
            }
        }
        assert_eq!(std::fs::read_to_string(&tasks).unwrap(), original);
    }

    std::fs::remove_file(root.join("sensitive-terms.txt")).unwrap();
    std::fs::create_dir_all(root.join("indie")).unwrap();
    std::fs::write(
        root.join("indie/bets.yaml"),
        "bets:\n  sample:\n    path: ''\n    state: proposed\n    users_command: sh -c 'touch marker && echo 9'\n    mrr_command: sh -c 'touch marker && echo 8'\n",
    )
    .unwrap();
    let server = state();
    let previous = std::env::current_dir().unwrap();
    let checkout = home.path().join("checkout");
    std::fs::create_dir(&checkout).unwrap();
    std::fs::write(checkout.join("Cargo.toml"), "").unwrap();
    std::env::set_current_dir(&checkout).unwrap();
    let board = ask(&server, "GET", "/api/indie", 200);
    std::env::set_current_dir(previous).unwrap();
    let board: Value = serde_json::from_str(&board).unwrap();
    assert_eq!(board["projects"][0]["id"], "sample");
    assert_eq!(board["projects"][0]["path_exists"], true);
    assert!(!checkout.join("marker").exists());
    let project = &board["projects"][0];
    assert_eq!(project["rust"]["value"], true);
    for metric in ["users", "mrr"] {
        assert_eq!(project[metric].get("value"), Some(&Value::Null));
    }

    let read_refusal = "The server could not read this request. Check the input and saved files, then retry. Nothing was changed.";
    let goal = root.join("goals.yaml");
    for company in [json!(""), json!(" "), json!(7)] {
        let upcoming =
            json!({"kind":"interview","title":"Loop","date":"2026-12-20","company":company});
        std::fs::write(&goal, json!({"upcoming":upcoming}).to_string()).unwrap();
        if company == "" {
            assert!(ask(&state(), "GET", "/api/teach", 200).contains("Lesson: arrays and hashing"));
        } else {
            assert!(ask(&state(), "GET", "/api/teach", 502).contains(read_refusal));
        }
    }
    std::fs::write(&goal, "[").unwrap();
    assert!(ask(&state(), "GET", "/api/review", 500).contains("The review cannot be built"));
    assert!(ask(&state(), "GET", "/api/teach", 502).contains(read_refusal));
    std::fs::remove_file(goal).unwrap();
    let target = root.join("jobs/target.yaml");
    std::fs::create_dir_all(root.join("jobs")).unwrap();
    for value in ["[", "1: true\n"] {
        std::fs::write(&target, value).unwrap();
        assert!(ask(&state(), "GET", "/api/jobs/search", 502).contains(read_refusal));
    }
    std::fs::write(&target, "a: 1\na: 2\n").unwrap();
    assert!(ask(&state(), "GET", "/api/jobs/search", 200).contains("weeks_left"));
    std::fs::remove_file(target).unwrap();
    std::fs::create_dir_all(root.join("out/reports")).unwrap();
    std::fs::write(
        root.join("out/reports/job-switch-2026-11-10.json"),
        r#"{"version":1,"weeks":[{"week":1,"date":"9999-12-02"}]}"#,
    )
    .unwrap();
    assert!(ask(&state(), "GET", "/api/jobs/search", 502).contains(read_refusal));

    std::fs::write(root.join("work/projects.yaml"),"projects:\n  a:\n    sources:\n    - {kind: url, ref: 'https://example.com', checked_at: '2026-11-01T12:00:00'}\n").unwrap();
    assert!(ask(&state(), "GET", "/api/focus/stale", 500).contains(read_refusal));
    std::fs::write(root.join("settings.yaml"), "[").unwrap();
    assert!(ask(&state(), "GET", "/api/setup", 200).contains("personal"));
    std::fs::write(root.join("settings.yaml"), "timezone: Etc/UTC\n").unwrap();
    std::fs::write(root.join("plugins.lock.json"), "{").unwrap();
    assert!(ask(&state(), "GET", "/api/setup", 500).contains("The setup view cannot be built"));
}
