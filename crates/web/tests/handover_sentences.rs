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
        .all(|route| !matches!(route.owner, Owner::Python(_))));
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
    assert_eq!(refused["error"],"this change was not made and nothing was saved, because the app cannot apply it to these values or your saved files (fix: check the values, run `careerbrew data show <file> --keys` to find a damaged file, then try again; a checkout without Python also needs `uv sync`)");
    assert!(!root.join("goals.yaml").exists());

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
    for (_, sample) in priority_samples() {
        std::fs::write(&tasks, sample).unwrap();
        for ranked in [true, false] {
            let settings = if ranked {
                "project_priority: ['sample=PROJ-*']\n"
            } else {
                ""
            };
            std::fs::write(
                root.join("settings.yaml"),
                format!("timezone: Etc/UTC\n{settings}"),
            )
            .unwrap();
            let reply: Value =
                serde_json::from_str(&ask(&state(), "GET", "/api/priority", 200)).unwrap();
            if ranked {
                assert_eq!(reply["projects"][0]["open_tasks"], 1);
            } else {
                assert_eq!(reply, json!({"projects":[]}));
            }
        }
    }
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

    let handover = "this view needs Python, which is not installed for this checkout";
    let goal = root.join("goals.yaml");
    for company in [json!(""), json!(" "), json!(7)] {
        let upcoming =
            json!({"kind":"interview","title":"Loop","date":"2026-12-20","company":company});
        std::fs::write(&goal, json!({"upcoming":upcoming}).to_string()).unwrap();
        if company == "" {
            assert!(ask(&state(), "GET", "/api/teach", 200).contains("Lesson: arrays and hashing"));
        } else {
            assert!(ask(&state(), "GET", "/api/teach", 502).contains(handover));
        }
    }
    std::fs::write(&goal, "[").unwrap();
    assert!(ask(&state(), "GET", "/api/review", 500).contains("The review cannot be built"));
    assert!(ask(&state(), "GET", "/api/teach", 502).contains(handover));
    std::fs::remove_file(goal).unwrap();
    let target = root.join("jobs/target.yaml");
    std::fs::create_dir_all(root.join("jobs")).unwrap();
    for value in ["[", "1: true\n"] {
        std::fs::write(&target, value).unwrap();
        assert!(ask(&state(), "GET", "/api/jobs/search", 502).contains(handover));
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
    assert!(ask(&state(), "GET", "/api/jobs/search", 502).contains(handover));

    std::fs::write(root.join("work/projects.yaml"),"projects:\n  a:\n    sources:\n    - {kind: url, ref: 'https://example.com', checked_at: '2026-11-01T12:00:00'}\n").unwrap();
    assert!(ask(&state(), "GET", "/api/focus/stale", 500).contains(handover));
    std::fs::write(root.join("settings.yaml"), "[").unwrap();
    assert!(ask(&state(), "GET", "/api/setup", 200).contains("personal"));
    std::fs::write(root.join("settings.yaml"), "timezone: Etc/UTC\n").unwrap();
    std::fs::write(root.join("plugins.lock.json"), "{").unwrap();
    assert!(ask(&state(), "GET", "/api/setup", 500).contains("The setup view cannot be built"));
    valid_sample_matrix();
}

fn priority_samples() -> [(&'static str, String); 2] {
    let url = format!("https://example.com/{}/browse/PROJ-7", "a".repeat(386));
    assert_eq!(url.len(), 420);
    let task = |link: Value| {
        json!({"tasks":[{"id":"t001","title":"Synthetic task","status":"open",
        "impact":5,"urgency":5,"estimate_h":1,"links":[link]}]})
        .to_string()
    };
    [
        ("map", task(json!({"label":"Issue","url":url}))),
        ("text", task(json!("https://example.com/browse/PROJ-7"))),
    ]
}

fn valid_sample_matrix() {
    use careerbrew_web::{focus_views, http::Request, plan_views, server::Outcome};
    let mut targets = Vec::new();
    for route in ROUTES.iter().filter(|route| route.method == "GET") {
        match route.path {
            "/api/focus/" => {
                for block in plan_views::BLOCKS.into_iter().chain(focus_views::BLOCKS) {
                    targets.push(format!("/api/focus/{block}"));
                }
            }
            "/api/daylog/" => targets.push("/api/daylog/2026-12-03".into()),
            "/api/interviews/" => targets.push("/api/interviews/Synthetic".into()),
            "/api/reports/" => targets.push("/api/reports/latest".into()),
            "/api/library/" => targets.push("/api/library/sample".into()),
            path => {
                assert!(!route.prefix, "choose a GET example for {path}");
                targets.push(path.to_owned());
            }
        }
    }
    let samples: std::collections::BTreeMap<String, String> =
        serde_json::from_str(include_str!("../../cbcli/tests/broken_inputs/samples.json")).unwrap();
    let files = samples
        .into_iter()
        .map(|(file, body)| (file, "", body))
        .chain(
            priority_samples()
                .into_iter()
                .map(|(shape, body)| ("work/tasks.yaml".into(), shape, body)),
        );
    std::env::set_var("CAREERBREW_NOW", "2026-12-03T09:00");
    let mut forwarded = Vec::new();
    for (file, shape, body) in files {
        for target in &targets {
            // A read can save a plan. Give each cell its own home and server cache.
            let home = tempfile::tempdir().unwrap();
            let root = home.path().join("records");
            let path = root.join(&file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(root.join(".plaintext"), "").unwrap();
            std::fs::write(path, &body).unwrap();
            std::env::set_var("HOME", home.path());
            std::env::set_var(
                "CAREERBREW_HOME",
                careerbrew_vault::test_home::marked(&root),
            );
            std::env::set_var("CAREERBREW_KEY_FILE", home.path().join("synthetic.key"));
            let server = State::new(
                Context::from_env().unwrap(),
                4173,
                Some("synthetic".into()),
                std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/dist"),
            );
            let request = Request {
                method: "GET".into(),
                target: target.clone(),
                headers: vec![
                    ("Host".into(), "127.0.0.1:4173".into()),
                    ("X-Careerbrew-Token".into(), "synthetic".into()),
                ],
                http09: false,
            };
            if let Outcome::Forward(step) = server.handle(&request, b"") {
                forwarded.push(format!("GET {target} | {file} {shape} | {step}"));
            }
        }
    }
    assert!(forwarded.is_empty(), "{}", forwarded.join("\n"));
}
