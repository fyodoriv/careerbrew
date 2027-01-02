//! The week and Today views (#2088),
//! answered by the native front. Synthetic data only.
use careerbrew_vault::transfer::Context;
use careerbrew_web::http::Request;
use careerbrew_web::server::{Outcome, State};
use serde_json::{json, Value};
use std::fs;
use std::path::Path;

/// A home with `files`, pinned at `now`; the front over it.
fn front(top: &Path, now: &str, files: &[(&str, String)]) -> State {
    for (name, text) in files {
        let path = top.join("data").join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    fs::write(top.join("data/.plaintext"), "").unwrap();
    for (key, value) in [
        ("HOME", top.join("home").display().to_string()),
        (
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(top.join("data").display().to_string()),
        ),
        (
            "CAREERBREW_KEY_FILE",
            top.join("absent").display().to_string(),
        ),
        ("CAREERBREW_NOW", now.to_owned()),
        ("CAREERBREW_EVENTS", "off".to_owned()),
        ("TZ", "UTC".to_owned()),
        ("DO_NOT_TRACK", "1".to_owned()),
    ] {
        std::env::set_var(key, value);
    }
    let dist = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/dist");
    let token = Some("synthetic".into());
    State::new(Context::from_env().unwrap(), 8765, token, dist)
}

fn get(state: &State, target: &str) -> Value {
    let request = Request {
        method: "GET".into(),
        target: target.into(),
        headers: vec![
            ("X-Careerbrew-Budget".into(), "1".into()),
            ("Host".into(), "127.0.0.1:8765".into()),
            ("X-Careerbrew-Token".into(), "synthetic".into()),
        ],
        http09: false,
    };
    match state.handle(&request, b"") {
        Outcome::Answer(answer) => {
            assert_eq!(answer.status, 200, "{target}");
            serde_json::from_slice(&answer.body).unwrap()
        }
        Outcome::Forward(step) => panic!("{target} handed over to {step}"),
    }
}

// One test: the home comes from this process's environment.
#[test]
fn the_week_keeps_no_plan_and_today_offers_the_oldest_ask() {
    let week_home = tempfile::tempdir().unwrap();
    let tasks: Vec<Value> = [
        ("plan the Q1 platform roadmap", 12.0),
        ("fix flaky test", 1.0),
    ]
    .iter()
    .enumerate()
    .map(|(i, (title, hours))| {
        json!({"id": format!("t{:03}", i + 1), "title": title, "impact": 3,
                   "urgency": 3, "estimate_h": hours, "status": "open"})
    })
    .collect();
    let state = front(
        week_home.path(),
        "2026-11-20T09:20:00-05:00",
        &[
            ("settings.yaml", "timezone: America/Toronto\n".to_owned()),
            ("work/tasks.yaml", json!({ "tasks": tasks }).to_string()),
        ],
    );
    let week = get(&state, "/api/week");
    let days = week["days"].as_array().unwrap();
    let mut placed = Vec::new();
    for day in days {
        for block in day["schedule"].as_array().unwrap() {
            assert_eq!(day["workday"], true, "{day}");
            placed.push(block["task"].clone());
        }
    }
    assert_eq!(placed, [json!("t002")], "{week}");
    // This home has no calendar, and no day says that it has no meetings.
    assert!(
        days.iter().all(|day| day["calendar_connected"] == false),
        "{week}"
    );
    assert!(days.iter().any(|day| day["workday"] == false), "{week}");
    let big = json!([{"task": "t001", "minutes": 720, "title": "plan the Q1 platform roadmap"}]);
    assert_eq!(days.last().unwrap()["too_big"], big, "{week}");
    let kept: Vec<_> = fs::read_dir(week_home.path().join("data/day"))
        .map(|rows| rows.map(|row| row.unwrap().file_name()).collect())
        .unwrap_or_default();
    assert!(
        !kept
            .iter()
            .any(|name| name.to_string_lossy().starts_with("plan-")),
        "{kept:?}"
    );

    let ask = |id: &str, kind: &str, at: &str| {
        json!({"id": id, "kind": kind, "at": at, "title": format!("Synthetic next step {id}"),
               "url": format!("https://example.com/next-step/{id}"), "triage": "act",
               "source": "github"})
    };
    let first = "2026-10-19T15:00:00-04:00";
    let rows = [
        ask("ask-a", "dm", first),
        ask("ask-b", "dm", first),
        ask("review", "review", "2026-10-19T15:01:00-04:00"),
    ];
    for reversed in [false, true] {
        let mut lines: Vec<String> = rows.iter().map(|row| format!("{row}\n")).collect();
        if reversed {
            lines.reverse();
        }
        let home = tempfile::tempdir().unwrap();
        let state = front(
            home.path(),
            "2026-10-19T17:16:00-04:00",
            &[
                ("settings.yaml", "timezone: Etc/GMT+4\n".to_owned()),
                ("work/feed/events.jsonl", lines.concat()),
            ],
        );
        let next = get(&state, "/api/today")["next"].clone();
        assert_eq!(next["kind"], "feed", "{next}");
        assert_eq!(next["text"], "Read and respond to this ask (5 min).");
        assert!(next.get("task").is_none());
        assert_eq!(
            next["links"],
            json!([{"label":"Open source","url":"https://example.com/next-step/ask-a"}])
        );
        assert_eq!(next["title"], "Synthetic next step ask-a", "{next}");
    }
    let calendar = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/calendar/work.ics")
        .canonicalize()
        .unwrap();
    for (time, kind, key, want) in [
        ("09:22", "prepare", "meeting", "Team standup"),
        ("09:35", "meeting", "until", "2026-10-19T09:45-04:00"),
    ] {
        let h = tempfile::tempdir().unwrap();
        let state = front(
            h.path(),
            &format!("2026-10-19T{time}:00-04:00"),
            &[
                ("settings.yaml", "timezone: Etc/GMT+4\n".to_owned()),
                (
                    "day/calendars.yaml",
                    format!(
                        "calendars:\n- {{kind: ics, path: '{}'}}\n",
                        calendar.display()
                    ),
                ),
                (
                    "work/feed/events.jsonl",
                    format!("{}\n", ask("priority", "dm", "2026-10-19T08:00:00-04:00")),
                ),
            ],
        );
        let page = get(&state, "/api/today");
        assert_eq!(page["next"]["kind"], kind);
        assert_eq!(page["next"][key], want);
    }

    // Use the same process as the other homes so their clock pins cannot race.
    for (amount, limit, at, expected) in [
        (89.99, 100.0, "2026-10-19", None),
        (18.09, 20.10, "2026-10-19", Some("near")),
        (18.08, 20.10, "2026-10-19", None),
        (9.27, 10.30, "2026-10-19", Some("near")),
        (9.26, 10.30, "2026-10-19", None),
        (90.0, 100.0, "2026-10-19", Some("near")),
        (100.0, 100.0, "2026-10-19", Some("reached")),
        (102.0, 100.0, "2026-10-14", None),
        (65.0, 100.0, "2026-10-19", Some("projected")),
    ] {
        let home = tempfile::tempdir().unwrap();
        let mut usage = vec![
            json!({"at":format!("{at}T13:05:00+00:00"), "spent":amount,"limit":limit,"currency":"CAD"}),
        ];
        if expected == Some("projected") {
            usage.push(
                json!({"at":"2026-10-17T13:05:00+00:00","spent":2,"limit":100,"currency":"CAD"}),
            );
        }
        let budget = json!({"usage":usage}).to_string();
        let expired = expected == Some("near");
        let auth = json!({"reconnect":expired}).to_string();
        let state = front(
            home.path(),
            "2026-10-19T17:16:00+00:00",
            &[
                ("settings.yaml", "timezone: Etc/UTC\n".to_owned()),
                ("work/ai-budget.json", budget.clone()),
                ("work/outlook-auth.json", auth.clone()),
            ],
        );
        let page = get(&state, "/api/today");
        for answer in [page, get(&state, "/api/setup")] {
            // A stale reconnect marker alone is never a connection.
            assert!(answer.get("outlook_reconnect").is_none());
            assert!(answer.get("outlook_setup").is_none());
            assert_eq!(
                answer.get("budget_warning").and_then(Value::as_str),
                expected
            );
            assert!(!answer.to_string().contains("CAD"));
        }
        for (path, want) in [("ai-budget.json", budget), ("outlook-auth.json", auth)] {
            assert_eq!(
                fs::read_to_string(home.path().join("data/work").join(path)).unwrap(),
                want
            );
        }
    }

    // The change version does not move when the reading passes 72 hours.
    let home = tempfile::tempdir().unwrap();
    let root = home.path().join("data");
    let record =
        json!({"usage":[{"at":"2026-10-16T17:16:00Z","spent":95,"limit":100,"currency":"CAD"}]})
            .to_string();
    let state = front(
        home.path(),
        "2026-10-19T17:16:00Z",
        &[
            ("settings.yaml", "timezone: Etc/UTC\n".to_owned()),
            ("work/ai-budget.json", record),
            (
                "work/outlook-auth.json",
                json!({"reconnect":true}).to_string(),
            ),
        ],
    );
    std::env::set_var("CAREERBREW_NOW", "2026-10-19T17:15:55Z");
    let before = get(&state, "/api/changes");
    std::env::set_var("CAREERBREW_NOW", "2026-10-19T17:16:00Z");
    assert_eq!(get(&state, "/api/changes"), before);
    assert_eq!(before["budget_warning"], "near");
    std::env::set_var("CAREERBREW_NOW", "2026-10-19T17:16:01Z");
    let after = get(&state, "/api/changes");
    assert_eq!(before["version"], after["version"]);
    assert_eq!(after.get("budget_warning"), Some(&Value::Null));
    assert!(!after.to_string().contains("CAD"));

    // Recovery in the same minute must clear the category on the very next poll.
    std::env::set_var("CAREERBREW_NOW", "2026-10-19T17:15:59Z");
    assert_eq!(get(&state, "/api/changes")["budget_warning"], "near");
    let file = root.join("work/ai-budget.json");
    let original = fs::read(&file).unwrap();
    fs::write(&file, r#"{"usage":[]}"#).unwrap();
    let recovered = get(&state, "/api/changes");
    assert_ne!(before["version"], recovered["version"]);
    assert_eq!(recovered.get("budget_warning"), Some(&Value::Null));
    fs::write(&file, original).unwrap();

    assert_eq!(get(&state, "/api/changes")["budget_warning"], "near");

    // A replacement folder and a linked file must not supply a reminder.
    let work = root.join("work");
    let saved = root.join("saved");
    fs::rename(&work, &saved).unwrap();
    std::os::unix::fs::symlink(&saved, &work).unwrap();
    assert!(get(&state, "/api/setup").get("budget_warning").is_none());
    assert_eq!(
        get(&state, "/api/changes").get("budget_warning"),
        Some(&Value::Null)
    );
    fs::remove_file(&work).unwrap();
    fs::rename(&saved, &work).unwrap();
    assert_eq!(get(&state, "/api/changes")["budget_warning"], "near");
    let same = root.join("preserved.json");
    fs::rename(&file, &same).unwrap();
    std::os::unix::fs::symlink(&same, &file).unwrap();
    assert!(get(&state, "/api/setup").get("budget_warning").is_none());
    assert_eq!(
        get(&state, "/api/changes").get("budget_warning"),
        Some(&Value::Null)
    );

    // A successful device sign-in does not rewrite the previous feed pull.
    // Only read Today without a configured calendar or work feed.
    let home = tempfile::tempdir().unwrap();
    let root = home.path().join("data");
    let saved = json!({"one":{"kind":"outlook","origin":"user","place":1,"of":1,
        "since":"2026-10-19T16:15:00Z","error":"ReconnectNeeded","fix":"careerbrew connect outlook"}}).to_string();
    std::env::set_var("CB_SYNTH_OUTLOOK_STATUS", "fixture");
    let state = front(home.path(),"2026-10-19T17:16:00Z",&[
        ("settings.yaml","timezone: Etc/UTC\n".to_owned()),
        ("work/outlook-auth.json",json!({"reconnect":true}).to_string()),
        ("work/connectors.yaml","connectors:\n- {kind: outlook, auth: device, token: 'env:CB_SYNTH_OUTLOOK_STATUS'}\n".into()),
        ("work/feed/source-errors.json",saved.clone()),
    ]);
    let steps = || get(&state, "/api/setup")["connectors"][0]["steps"].to_string();
    let note = || get(&state, "/api/feed/health")["sources"][0]["note"].to_string();
    assert_eq!(steps().matches("careerbrew connect outlook").count(), 1);
    assert!(steps().contains("could not be read since"));
    // Standup uses the same note without Today's separate reminder.
    assert!(note().contains("careerbrew connect outlook"));
    fs::write(
        root.join("work/outlook-auth.json"),
        r#"{"reconnect":false}"#,
    )
    .unwrap();
    for message in [steps(), note()] {
        assert!(!message.contains("careerbrew connect outlook"));
        assert!(message.contains("careerbrew work feed pull"));
    }
    assert_eq!(
        fs::read_to_string(root.join("work/feed/source-errors.json")).unwrap(),
        saved
    );

    // Calendar and mail refreshes can also clear the shared flag.
    fs::create_dir_all(root.join("day")).unwrap();
    for (file, key) in [
        ("day/calendars.yaml", "calendars"),
        ("mail.yaml", "accounts"),
    ] {
        let graph = |reference: &str| {
            fs::write(
                root.join(file),
                format!("{key}:\n- {{kind: graph, auth: device, token: 'env:{reference}'}}\n"),
            )
            .unwrap();
        };
        let prior = get(&state, "/api/changes")["version"].clone();
        graph("CB_SYNTH_SECOND_STATUS");
        let changed = get(&state, "/api/changes")["version"].clone();
        assert_ne!(prior, changed, "{file}");
        assert_eq!(get(&state, "/api/changes")["version"], changed);
        assert!(note().contains("careerbrew connect outlook"), "{file}");
        assert!(steps().contains("careerbrew connect outlook"), "{file}");
        graph("CB_SYNTH_OUTLOOK_STATUS");
        assert_ne!(get(&state, "/api/changes")["version"], changed);
        assert!(steps().contains("careerbrew work feed pull"), "{file}");
        assert!(note().contains("careerbrew work feed pull"), "{file}");
        fs::write(root.join(file), format!("{key}: []\n")).unwrap();
    }

    // A different device refreshed last. The root flag is clear, but
    // the failed first connection still needs its own concrete repair.
    fs::write(root.join("work/connectors.yaml"),
        "connectors:\n- {kind: outlook, auth: device, token: 'env:CB_SYNTH_OUTLOOK_STATUS'}\n- {kind: outlook, auth: device, token: 'env:CB_SYNTH_SECOND_STATUS'}\n").unwrap();
    std::env::set_var("CB_SYNTH_SECOND_STATUS", "fixture");
    for count in [1, 2] {
        let mut row: Value = serde_json::from_str(&saved).unwrap();
        row["one"]["of"] = json!(count);
        fs::write(root.join("work/feed/source-errors.json"), row.to_string()).unwrap();
        assert!(note().contains("work feed settings"));
        assert!(!get(&state, "/api/feed/health")
            .to_string()
            .contains("careerbrew connect outlook"));
        if count == 2 {
            assert_eq!(steps().matches("work feed settings").count(), 1);
            assert_eq!(get(&state, "/api/setup")["connectors"][1]["ready"], true);
        }
    }

    fs::write(root.join("work/outlook-auth.json"), r#"{"reconnect":true}"#).unwrap();
    for failed in [1usize, 2] {
        let mut row: Value = serde_json::from_str(&saved).unwrap();
        row["one"]["place"] = json!(failed);
        row["one"]["of"] = json!(2);
        let original = row.to_string();
        fs::write(root.join("work/feed/source-errors.json"), &original).unwrap();
        let setup = get(&state, "/api/setup");
        assert_eq!(
            setup["connectors"]
                .to_string()
                .matches("work feed settings")
                .count(),
            1
        );
        assert!(!setup.to_string().contains("careerbrew connect outlook"));
        assert_eq!(setup["connectors"][failed - 1]["ready"], false);
        assert_eq!(setup["connectors"][2 - failed]["ready"], true);
        assert_eq!(
            fs::read_to_string(root.join("work/feed/source-errors.json")).unwrap(),
            original
        );
    }
    fs::write(root.join("work/feed/source-errors.json"), "{}").unwrap();
    let setup = get(&state, "/api/setup");
    // A previously opened Setup only knows about the connector steps.
    assert!(setup.get("outlook_reconnect").is_none());
    assert!(setup["connectors"]
        .as_array()
        .unwrap()
        .iter()
        .all(|c| c["ready"] == true));
    assert_eq!(
        setup["connectors"]
            .to_string()
            .matches("work feed settings")
            .count(),
        1
    );

    let marker = root.join("work/outlook-auth.json");
    let connection = root.join("work/connectors.yaml");
    fs::write(&connection, "connectors: []\n").unwrap();
    fs::write(root.join("work/feed/source-errors.json"), &saved).unwrap();
    // The terminal writer only updates the connector file. A source in
    // the other file would keep using its original reference.
    let sources = root.join("work/sources.yaml");
    fs::write(
        &sources,
        "sources:\n- {kind: outlook, auth: device, token: 'env:CB_SYNTH_OUTLOOK_STATUS'}\n",
    )
    .unwrap();
    for path in ["/api/setup", "/api/feed/health"] {
        let answer = get(&state, path).to_string();
        assert!(answer.contains("work feed settings"), "{path}");
        assert!(!answer.contains("careerbrew connect outlook"));
    }
    // Health checks metadata only. A split pair still has two entries,
    // even if the first points at the default credential.
    fs::write(
        &sources,
        "sources:\n- {kind: outlook, auth: device, token: 'keychain:careerbrew.outlook.refresh'}\n",
    )
    .unwrap();
    fs::write(
        &connection,
        "connectors:\n- {kind: outlook, auth: device, token: 'env:CB_SYNTH_SECOND_STATUS'}\n",
    )
    .unwrap();
    let mut split: Value = serde_json::from_str(&saved).unwrap();
    split["one"]["of"] = json!(2);
    fs::write(root.join("work/feed/source-errors.json"), split.to_string()).unwrap();
    let health = get(&state, "/api/feed/health").to_string();
    assert!(health.contains("work feed settings"));
    assert!(!health.contains("careerbrew connect outlook"));
    fs::write(&connection, "connectors: []\n").unwrap();
    fs::write(sources, "sources: []\n").unwrap();
    assert!(note().contains("careerbrew work feed pull"));
    assert!(!note().contains("careerbrew connect outlook"));
    fs::write(root.join("work/feed/source-errors.json"), "{}").unwrap();
    let quiet = || {
        for path in ["/api/setup", "/api/today"] {
            let view = get(&state, path);
            assert!(view.get("outlook_reconnect").is_none(), "{path}");
            assert!(view.get("outlook_setup").is_none(), "{path}");
        }
    };
    for (file, key, target) in [
        ("day/calendars.yaml", "calendars", "calendar"),
        ("mail.yaml", "accounts", "mail"),
    ] {
        let graph = |reference: &str| {
            fs::write(
                root.join(file),
                format!("{key}:\n- {{kind: graph, auth: device, token: '{reference}'}}\n"),
            )
            .unwrap();
        };
        // Setup compares the default reference without accessing the Keychain.
        graph("keychain:careerbrew.outlook.refresh");
        assert_eq!(get(&state, "/api/setup")["outlook_reconnect"], true);
        graph("env:CB_SYNTH_SECOND_STATUS");
        let setup = get(&state, "/api/setup");
        assert_eq!(setup["connectors"], json!([]));
        assert_eq!(setup["outlook_setup"], target);
        assert!(setup.get("outlook_reconnect").is_none());
        assert!(!setup.to_string().contains("CB_SYNTH_SECOND_STATUS"));
        if target == "mail" {
            assert_eq!(get(&state, "/api/today")["outlook_setup"], target);
        }
        fs::write(
            &connection,
            "connectors:\n- {kind: outlook, auth: device, token: 'env:CB_SYNTH_OUTLOOK_STATUS'}\n",
        )
        .unwrap();
        let mixed = get(&state, "/api/setup");
        assert_eq!(mixed["outlook_setup"], "connections");
        assert!(!mixed.to_string().contains("careerbrew connect outlook"));
        assert_eq!(mixed["connectors"][0]["ready"], true);
        fs::write(root.join("work/feed/source-errors.json"), &saved).unwrap();
        let both = get(&state, "/api/setup");
        assert_eq!(both["outlook_setup"], "connections");
        assert_eq!(
            both.to_string()
                .matches("careerbrew connect outlook")
                .count(),
            1
        );
        fs::write(root.join("work/feed/source-errors.json"), "{}").unwrap();
        fs::write(&connection, "connectors: []\n").unwrap();
        fs::write(&marker, r#"{"reconnect":false}"#).unwrap();
        let renewed = get(&state, "/api/setup");
        assert!(renewed.get("outlook_reconnect").is_none());
        assert!(renewed.get("outlook_setup").is_none());
        fs::write(&marker, r#"{"reconnect":true}"#).unwrap();
        fs::write(root.join(file), format!("{key}: []\n")).unwrap();
        quiet();
    }

    // The planner can have a failed calendar and a later successful
    // refresh in the same response. Use a fixture for both token requests.
    fs::write(&marker, r#"{"reconnect":true}"#).unwrap();
    let http = home.path().join("http");
    let login = http.join("login.microsoftonline.com");
    let graph = http.join("graph.microsoft.com");
    fs::create_dir_all(&login).unwrap();
    fs::create_dir_all(&graph).unwrap();
    fs::write(
        login.join("organizations_oauth2_v2.0_token.json"),
        r#"{"error":"invalid_grant"}"#,
    )
    .unwrap();
    fs::write(
        login.join("success_oauth2_v2.0_token.json"),
        r#"{"access_token":"fixture","expires_in":3600}"#,
    )
    .unwrap();
    fs::write(graph.join("v1.0_me_calendarView.json"), r#"{"value":[]}"#).unwrap();
    std::env::set_var("CAREERBREW_HTTP_FIXTURES", &http);
    let first =
        "- {kind: graph, auth: device, client_id: example, token: 'env:CB_SYNTH_SECOND_STATUS'}\n";
    let second = "- {kind: graph, auth: device, client_id: example, tenant: success, token: 'env:CB_SYNTH_OUTLOOK_STATUS'}\n";
    let confirm = |rows: String, failed: bool| {
        fs::write(
            root.join("day/calendars.yaml"),
            format!("calendars:\n{rows}"),
        )
        .unwrap();
        let today = get(&state, "/api/today");
        let last: Value = serde_json::from_str(&fs::read_to_string(&marker).unwrap()).unwrap();
        assert_eq!(last["reconnect"], failed);
        assert_eq!(
            today["plan"]["calendar_errors"]
                .to_string()
                .contains("Reconnect Outlook"),
            failed
        );
        for answer in [today, get(&state, "/api/setup")] {
            assert_eq!(
                answer.get("outlook_setup").and_then(Value::as_str),
                failed.then_some("calendar")
            );
            assert!(answer.get("outlook_reconnect").is_none());
        }
    };
    confirm(format!("{first}{second}"), true);
    confirm(format!("{second}{first}"), true);
    fs::write(root.join("mail.yaml"), "accounts: [").unwrap();
    confirm(first.into(), true);
    fs::write(root.join("mail.yaml"), "accounts: []\n").unwrap();
    fs::write(
        login.join("organizations_oauth2_v2.0_token.json"),
        r#"{"access_token":"fixture","expires_in":3600}"#,
    )
    .unwrap();
    confirm(format!("{first}{second}"), false);
}
