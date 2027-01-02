//! Dashboard requests with saved synthetic work and an installed plugin.

use careerbrew_vault::transfer::Context;
use careerbrew_web::http::Request;
use careerbrew_web::server::{Outcome, State};
use serde_json::{json, Value};
use std::path::PathBuf;

fn get(state: &State, target: &str) -> (u16, Value) {
    request(state, "GET", target)
}

fn request(state: &State, method: &str, target: &str) -> (u16, Value) {
    request_with_body(state, method, target, b"")
}

fn request_with_body(state: &State, method: &str, target: &str, body: &[u8]) -> (u16, Value) {
    let request = Request {
        method: method.into(),
        target: target.into(),
        headers: vec![
            ("Host".into(), "127.0.0.1:4173".into()),
            ("X-Careerbrew-Token".into(), "synthetic".into()),
            ("Content-Length".into(), body.len().to_string()),
        ],
        http09: false,
    };
    let Outcome::Answer(answer) = state.handle(&request, body) else {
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
    write(
        "work/feed/events.jsonl",
        concat!(
            r#"{"id":"open","source":"synthetic","kind":"review","at":"2026-11-20T09:00:00+00:00","title":"Synthetic ask","triage":"act","url":"javascript:example"}"#,
            "\n",
            r#"{"id":"closed","source":"synthetic","kind":"review","at":"2026-11-20T08:00:00+00:00","title":"Resolved ask","triage":"act","ask_mark":"done","ask_marked_at":"2026-11-20T09:30:00+00:00"}"#,
            "\n",
            r#"{"id":"review-ask","source":"synthetic","kind":"review","at":"2026-11-20T08:30:00+00:00","title":"Review requested","triage":"act","url":"https://example.com/synthetic/repo/pull/7"}"#,
            "\n",
            r#"{"id":"review-reply","source":"synthetic","kind":"review","at":"2026-11-20T09:00:00+00:00","actor":"me","title":"Review sent","url":"https://example.com/synthetic/repo/pull/7 "}"#,
            "\n",
            r#"{"id":"personal","source":"synthetic","kind":"review","at":"2026-11-20T09:30:00+00:00","title":"Personal synthetic ask","triage":"act","personal":true}"#,
            "\n"
        ),
    );
    write("settings.yaml", "timezone: Etc/UTC\n");
    write(
        "work/live-sources.yaml",
        "sources:\n- name: synthetic\n  kind: chat\n  adapter: file\n  inbox: /nonexistent/synthetic-inbox.json\n",
    );
    write(
        "work/agents/events.jsonl",
        "{\"agent\":\"synthetic\",\"run\":\"work\",\"status\":\"running\",\"at\":\"2026-11-20T09:59:00+00:00\",\"title\":\"Synthetic run\",\"metadata\":{\"request_count\":1}}\n",
    );
    write(
        "day/notifications.json",
        r#"{"items":[{"id":"synthetic","source":"synthetic","kind":"feed","key":"synthetic","headline":"Synthetic update","why":"Review requested","next":"Review","priority":2,"priority_why":"Synthetic","count":1,"at":"2026-11-20T09:45:00+00:00","status":"new","snooze_until":"","resolved":"","refs":["open"]}],"popups":[]}"#,
    );
    std::env::set_var("HOME", home.path());
    std::env::set_var(
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(&root),
    );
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

    let goal = "monthly: 240\nby: '2027-01-31'\n";
    let income = concat!(
        "{\"month\":\"2026-09\",\"amount\":30}\n",
        "{\"month\":\"2026-10\",\"amount\":60}\n",
        "{\"month\":\"2026-10\",\"amount\":60}\n",
        "{\"month\":\"2026-11\",\"amount\":240}\n",
    );
    write("indie/goal.yaml", goal);
    write("indie/income.jsonl", income);
    let (status, indie) = get(&state, "/api/indie");
    assert_eq!(status, 200);
    assert_eq!(
        indie["goal"],
        json!({"set":true, "by":"2027-01-31", "month":"2026-10",
               "percent":50.0, "previous_percent":12.5, "months_recorded":3})
    );
    assert_eq!(
        std::fs::read_to_string(root.join("indie/goal.yaml")).unwrap(),
        goal
    );
    assert_eq!(
        std::fs::read_to_string(root.join("indie/income.jsonl")).unwrap(),
        income
    );
    write(
        "indie/income.jsonl",
        "{\"month\":\"2026-10\",\"amount\":60}\n",
    );
    let (status, indie) = get(&state, "/api/indie");
    assert_eq!(status, 200);
    assert_eq!(indie["goal"]["percent"], json!(25.0));
    assert_eq!(indie["goal"]["previous_percent"], Value::Null);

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
    let (status, asks) = get(&state, "/api/feed/asks?limit=1");
    assert_eq!(status, 200);
    assert_eq!(
        asks,
        json!({
            "asks": [{
                "id":"open","source":"synthetic","kind":"review","at":"2026-11-20T09:00:00+00:00",
                "title":"Synthetic ask","url":"","waiting_minutes":60,"work_minutes":60,"overdue":false
            }],
            "total":1,"limit":1000,"events":5,"overdue_hours":8,"closed_today":2
        })
    );
    let (status, health) = get(&state, "/api/feed/health");
    assert_eq!(status, 200);
    assert_eq!(health["mode"], "adapter");
    assert_eq!(health["sources"][0]["name"], "synthetic");
    assert!(health["sources"][0].get("inbox").is_none());

    let (status, agents) = get(&state, "/api/agents");
    assert_eq!(status, 200);
    assert_eq!(agents["groups"][0]["runs"][0]["title"], "Synthetic run");
    assert!(agents["groups"][0]["runs"][0].get("metadata").is_none());

    let (status, notices) = get(&state, "/api/notifications");
    assert_eq!(status, 200);
    assert_eq!(notices["items"][0]["title"], "Synthetic ask");
    assert_eq!(notices["items"][0]["id"], "synthetic");
    let (status, _) = request(&state, "POST", "/api/notifications/%73ynthetic/read");
    assert_eq!(status, 200);
    let held: Value =
        serde_json::from_slice(&std::fs::read(root.join("day/notifications.json")).unwrap())
            .unwrap();
    assert_eq!(held["items"][0]["status"], "read");

    write(
        "work/projects.yaml",
        "projects:\n  synthetic: {kind: project, title: Synthetic title}\n",
    );
    write(
        "plugins/sample/careerbrew-plugin.yaml",
        "name: sample\nversion: 1.0.0\nteam_settings: teams.yaml\n",
    );
    write(
        "plugins/sample/teams.yaml",
        "sample-team: {target_level: staff, project_priority: [synthetic]}\n",
    );
    write(
        "settings.yaml",
        "timezone: Etc/UTC\nselected_team: sample-team\n",
    );
    write(
        "work/projects.yaml",
        concat!(
            "projects:\n",
            "  other: {kind: project, title: Other, sources: []}\n",
            "  synthetic: {kind: project, title: Synthetic title, sources: []}\n",
        ),
    );
    let (status, forecast) = get(&state, "/api/focus/year");
    assert_eq!(status, 200);
    assert_eq!(forecast["ladder"], "generic-swe");
    let (status, work) = get(&state, "/api/work");
    assert_eq!(status, 200);
    assert_eq!(work["promo"]["level"], "staff");
    assert_eq!(work["projects"][0]["name"], "synthetic");
    let settings = "timezone: Etc/UTC\nselected_team: sample-team\ntarget_level: mid\n";
    write("settings.yaml", settings);
    let fresh = State::new(
        Context::from_env().unwrap(),
        4173,
        Some("synthetic".into()),
        PathBuf::new(),
    );
    let (status, work) = get(&fresh, "/api/work");
    assert_eq!(status, 200);
    assert_eq!(work["promo"]["level"], "mid");
    assert_eq!(
        std::fs::read_to_string(root.join("settings.yaml")).unwrap(),
        settings
    );
    // Restore the original plugin and settings before the write fixtures.
    write(
        "plugins/sample/careerbrew-plugin.yaml",
        "name: sample\nversion: 1.0.0\n",
    );
    write("settings.yaml", "timezone: Etc/UTC\n");
    write(
        "plugins.lock.json",
        r#"{"plugins":{"sample":{"name":"sample","version":"1.0.0","origin":"plugin:sample"}}}"#,
    );
    write(
        "plugins/sample/careerbrew-plugin.yaml",
        "name: sample\nversion: 1.0.0\nprovides: {knowledge: [company-synthetic.yaml]}\n",
    );
    write(
        "plugins/sample/company-synthetic.yaml",
        "id: synthetic\nname: Synthetic Company\ncomplete: true\nloop: [{step: recruiter-screen}]\n",
    );
    let history = r#"{"runs":[{"score":73}]}"#;
    write("prep/synthetic-company.json", history);
    write(
        "prep/stale.json",
        r#"{"synthetic company":{"at":"2026-11-19","reason":"Synthetic source changed"}}"#,
    );
    let (status, interviews) = get(&state, "/api/interviews");
    assert_eq!(status, 200);
    let row = interviews["companies"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == "synthetic")
        .unwrap();
    assert_eq!(row["prep_score"], 73);
    let (status, detail) = get(&state, "/api/interviews/synthetic");
    assert_eq!(status, 200);
    assert_eq!(detail["company"], "Synthetic Company");
    assert_eq!(detail["loop"][0]["id"], "recruiter-screen");
    assert_eq!(detail["stale"]["reason"], "Synthetic source changed");
    assert_eq!(
        std::fs::read_to_string(root.join("prep/synthetic-company.json")).unwrap(),
        history
    );

    // The other company's ID takes precedence over an exact display name
    // in the detail view. A legacy mark still belongs to its named company.
    write(
        "plugins/sample/careerbrew-plugin.yaml",
        "name: sample\nversion: 1.0.0\nprovides: {knowledge: [company-synthetic.yaml, company-other.yaml]}\n",
    );
    write(
        "plugins/sample/company-other.yaml",
        "id: other\nname: Synthetic\ncomplete: true\nloop: [{step: recruiter-screen}]\n",
    );
    write(
        "prep/stale.json",
        r#"{"synthetic":{"at":"2026-11-19","reason":"New round"}}"#,
    );
    let (status, notice) = get(&state, "/api/interviews?changed=1");
    assert_eq!(status, 200);
    let link = &notice["changed"][0];
    assert_eq!(link["target"], "other");
    assert_eq!(link["name"], "Synthetic");
    let (status, detail) = get(
        &state,
        &format!("/api/interviews/{}", link["target"].as_str().unwrap()),
    );
    assert_eq!(status, 200);
    assert_eq!(detail["company"], "Synthetic");
    assert_eq!(detail["stale"]["reason"], "New round");
    assert_eq!(detail["stale"]["at"], "2026-11-19");

    // Two other IDs share a display name. They must not take the working link with them.
    write(
        "plugins/sample/careerbrew-plugin.yaml",
        "name: sample\nversion: 1.0.0\nprovides: {knowledge: [company-synthetic.yaml, company-other.yaml, company-a.yaml, company-b.yaml]}\n",
    );
    for id in ["a", "b"] {
        write(
            &format!("plugins/sample/company-{id}.yaml"),
            &format!(
                "id: {id}\nname: Same Name\ncomplete: true\nloop: [{{step: recruiter-screen}}]\n"
            ),
        );
    }
    write(
        "prep/stale.json",
        r#"{"synthetic":{"reason":"New round"},"same name":{"company":"Same Name"}}"#,
    );
    let (status, partial) = get(&state, "/api/interviews?changed=1");
    assert_eq!(status, 200);
    assert_eq!(partial, json!({"changed":[link], "incomplete":true}));

    let (status, _) = request(&state, "POST", "/api/promises/%73ynthetic/done");
    assert_eq!(status, 400);
    write(
        "work/tasks.yaml",
        "tasks: [{id: t001, title: Synthetic existing, link: ' https://example.com/item '}]\n",
    );
    let (status, _) = request_with_body(
        &state,
        "POST",
        "/api/tasks",
        br#"{"title":"Synthetic new"}"#,
    );
    assert_eq!(status, 200);
    let tasks = std::fs::read_to_string(root.join("work/tasks.yaml")).unwrap();
    assert!(tasks.contains("id: t002"), "{tasks}");
    assert!(tasks.contains("links:"), "{tasks}");
    assert!(tasks.contains("url: https://example.com/item"), "{tasks}");
    assert!(!tasks.contains("link:"), "{tasks}");

    write(
        "day/inbox.json",
        r#"{"items":[{"id":"new-synthetic-task","type":"proposal","kind":"new-task",
             "status":"open","text":"Add synthetic task","why":"Synthetic ticket",
             "data":{"title":"Read the synthetic ticket"}}]}"#,
    );
    let notice = r#"{"items":[{"id":"notice-synthetic","kind":"suggestion","source":"inbox",
        "item":"new-synthetic-task","headline":"Synthetic suggestion","why":"Synthetic reason",
        "next":"Decide","priority":2,"priority_why":"Synthetic","count":1,
        "at":"2026-11-20T09:45:00+00:00","status":"new","snooze_until":"","resolved":""}],"popups":[]}"#;
    write("day/notifications.json", notice);
    let (status, body) = request(&state, "POST", "/api/notifications/notice-synthetic/accept");
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["items"][0]["status"], "done");
    assert_eq!(body["items"][0]["resolved"], "accepted");
    let inbox_path = root.join("day/inbox.json");
    let task_path = root.join("work/tasks.yaml");
    let inbox = std::fs::read(&inbox_path).unwrap();
    let tasks = std::fs::read(&task_path).unwrap();
    let stored: Value = serde_json::from_slice(&inbox).unwrap();
    assert_eq!(stored["items"][0]["status"], "accepted");
    assert!(std::str::from_utf8(&tasks)
        .unwrap()
        .contains("Read the synthetic ticket"));

    write("day/notifications.json", notice);
    let (status, body) = request(
        &state,
        "POST",
        "/api/notifications/notice-synthetic/dismiss",
    );
    assert_eq!(status, 400);
    assert!(body["error"].as_str().unwrap().contains("already decided"));
    let (status, body) = get(&state, "/api/notifications");
    assert_eq!(status, 200);
    assert_eq!(body["items"][0]["resolved"], "decided");
    assert_eq!(std::fs::read(inbox_path).unwrap(), inbox);
    assert_eq!(std::fs::read(task_path).unwrap(), tasks);

    write("work/tasks.yaml", "tasks: [\n");
    let (status, _) = request_with_body(
        &state,
        "POST",
        "/api/tasks",
        br#"{"title":"Synthetic refusal"}"#,
    );
    assert_eq!(status, 409);
    assert_eq!(
        std::fs::read_to_string(root.join("work/tasks.yaml")).unwrap(),
        "tasks: [\n"
    );

    write("jobs/chosen.json", "[1]\n");
    let (status, _) = request_with_body(
        &state,
        "POST",
        "/api/jobs/unchoose",
        br#"{"posting_id":"1"}"#,
    );
    assert_eq!(status, 409);
    assert_eq!(
        std::fs::read_to_string(root.join("jobs/chosen.json")).unwrap(),
        "[1]\n"
    );
    let chosen = r#"{"1":"target"}"#;
    write("jobs/chosen.json", chosen);
    let strategy = root.join("jobs/strategy.json");
    std::fs::create_dir(&strategy).unwrap();
    let (status, body) = request_with_body(
        &state,
        "POST",
        "/api/jobs/unchoose",
        br#"{"posting_id":"1"}"#,
    );
    assert_eq!(status, 409);
    assert!(body["error"]
        .as_str()
        .unwrap()
        .contains("strategy is unavailable"));
    assert_eq!(
        std::fs::read_to_string(root.join("jobs/chosen.json")).unwrap(),
        chosen
    );
    assert!(strategy.is_dir());

    write(
        "settings.yaml",
        "timezone: Etc/UTC\nproject_priority: ['Synthetic=PLAN-*']\n",
    );
    let (status, draft) = request_with_body(
        &state,
        "POST",
        "/api/pm/draft",
        br#"{"day":"2026-11-20","text":"Shipped [PLAN-3](https://example.com/browse/PLAN-3) after NOTE-9 review"}"#,
    );
    assert_eq!(status, 200);
    assert_eq!(draft, json!({"saved":true,"edited":true}));
    let content = std::fs::read_to_string(root.join("day/pm-2026-11-20.md")).unwrap();
    assert_eq!(
        content,
        "Shipped [PLAN-3](https://example.com/browse/PLAN-3) after NOTE-9 review"
    );
    malformed_key_keeps_draft_untouched(home.path());
}

fn malformed_key_keeps_draft_untouched(home: &std::path::Path) {
    use std::fs;
    use std::os::unix::fs::{symlink, PermissionsExt};

    let root = home.join("draft-data");
    fs::create_dir_all(root.join("out")).unwrap();
    std::env::set_var(
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(&root),
    );
    std::env::remove_var("CAREERBREW_ENCRYPT");
    fs::write(home.join("key"), "invalid-key").unwrap();
    fs::write(root.join("settings.yaml"), "timezone: Etc/UTC\n").unwrap();
    let state = State::new(
        Context::from_env().unwrap(),
        4173,
        Some("synthetic".into()),
        PathBuf::new(),
    );
    let target = root.join("out/plain.md");
    let draft = root.join("day/pm-2026-11-20.md");
    fs::write(&target, "before").unwrap();
    fs::set_permissions(&root, fs::Permissions::from_mode(0o750)).unwrap();
    for linked in [false, true] {
        if linked {
            fs::create_dir(root.join("day")).unwrap();
            symlink(&target, &draft).unwrap();
        }
        let (status, body) = request_with_body(
            &state,
            "POST",
            "/api/pm/draft",
            br#"{"day":"2026-11-20","text":"Updated draft"}"#,
        );
        assert_eq!(status, 500);
        assert_eq!(
            body["error"],
            "Could not encrypt the PM draft. Check the vault key and try again."
        );
        assert!(!careerbrew_vault::write_mark::started());
        assert_eq!(
            fs::metadata(&root).unwrap().permissions().mode() & 0o777,
            0o750
        );
        if linked {
            assert_eq!(fs::read_link(&draft).unwrap(), target);
        } else {
            assert!(!root.join("day").exists());
        }
        assert_eq!(fs::read_to_string(&target).unwrap(), "before");
    }
}
