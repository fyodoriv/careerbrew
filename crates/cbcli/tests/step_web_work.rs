//! `GET /api/work` answers byte for byte as the pinned Python view on an
//! empty, an `init`, a filled and a sealed home, and is cached as Python
//! caches it (#1280). Synthetic data only.

mod common;
#[allow(dead_code)]
#[path = "common/oracle.rs"]
mod oracle;

use careerbrew_vault::transfer::Context;
use careerbrew_web::http::Request;
use careerbrew_web::server::{Outcome, State};
use common::{base, repo, Home, Setup};
use serde_json::{json, Value};

/// A made-up private term planted in the filled homes. Python does not redact
/// this view, so both answers hold it.
const TERM: &str = "zebrafinch";

const PORT: u16 = 8765;
const TOKEN: &str = "synthetic-token-synthetic-token";

const PINNED: &str = "2026-11-20T09:00:00+00:00";

const PROJECTS: &str = r##"projects:
  zed-api:
    created_at: '2026-10-01T10:00:00+00:00'
    title: zebrafinch gateway café
    group: q4
    sources:
    - {kind: tracker, ref: 'https://jira.example.com/browse/PROJ-7', checked_at: '2026-11-19T10:00:00+00:00', status: zebrafinch is late}
    - {kind: chat, ref: C123, checked_at: null, status: ''}
    - {kind: url, ref: 'https://docs.google.com/d/zebrafinch', checked_at: null}
    - {kind: repo, ref: acme/zed-api, checked_at: '2026-11-01T10:00:00+00:00', reference: false}
    tasks: [t001, t002]
    updates:
    - {at: '2026-11-18T10:00:00+00:00', kind: team, text: told zebrafinch}
    quiet_until: '2026-12-01'
  alpha:
    created_at: '2026-09-01T10:00:00+00:00'
    group: q4
    parent: zed-api
    links: [zed-api]
    stale_after_days: 3
    sources:
    - {kind: doc, ref: work/notes.md, checked_at: null}
    - {kind: url, ref: 'http://wiki.example.org:8080/page?x=1', checked_at: '2026-11-19T09:00:00+00:00', reference: null}
    - {kind: memory, ref: '~/notes.md', checked_at: null, reference: true}
    tasks: [t002, t003]
  beta:
    created_at: '2026-09-02T10:00:00+00:00'
    sources: []
    tasks: []
    status: inactive
    status_reason: waiting on zebrafinch
    status_since: 2026-10-02
    updates: []
  gone:
    created_at: '2026-08-01T10:00:00+00:00'
    archived_at: '2026-10-05T10:00:00+00:00'
    parent: beta
    sources:
    - {kind: chat, ref: C9, checked_at: null}
    tasks: []
  pitch:
    created_at: '2026-11-02T10:00:00+00:00'
    title: Loop prep
    kind: prep
    event_on: '2026-11-25T09:00'
    sources:
    - {kind: memory, ref: notes.md, checked_at: null}
    - {kind: url, ref: 'https://example.com/a', checked_at: null}
    - {kind: url, ref: 'https://example.com/b', checked_at: null}
    tasks: []
    gates:
      tool: '2026-11-10T10:00:00+00:00'
      links: {'https://example.com/a': '2026-11-11T10:00:00+00:00'}
    quizzes:
    - {at: '2026-11-12T10:00:00+00:00', asked: 7, missed: 2}
  pledge:
    created_at: '2026-11-03T10:00:00+00:00'
    kind: promise
    title: send zebrafinch the plan
    sources: []
    tasks: [t003]
    promise: {due: '2026-11-22'}
"##;

const TASKS: &str = r#"tasks:
- {id: t001, title: 'ship: zebrafinch launch', impact: 4, urgency: 2, estimate_h: 2, competencies: [], due: '2026-11-21', why: zebrafinch asked, links: ['PR=https://github.com/acme/zed-api/pull/4'], zz: 1, aa: 2}
- {id: t002, title: 'fix: flaky test', estimate_h: 0.1, competencies: [design, delivery], due: 2026-12-30}
- {id: t003, title: mentor a new hire, impact: 5, urgency: 5, estimate_h: 8, links: [{url: 'https://jira.example.com/browse/PROJ-9', label: ''}], status: open, score: 99}
- {id: t004, title: old, status: done}
- {id: t005, title: a proposal, status: proposed}
- {id: t006, title: 'PROJ-12 design review', due: '2026-02-30', estimate_h: null, impact: null}
"#;

const EVIDENCE: &str = concat!(
    r#"{"at": "2026-11-01T10:00:00+00:00", "id": "note:1", "kind": "note", "origin": "user", "tags": ["design"], "title": "rfc for zebrafinch"}"#,
    "\n",
    r#"{"at": "2026-11-19T10:00:00Z", "id": "git:zed-api:abc123abc123", "kind": "commit", "title": "feat: add the launch path", "tags": ["delivery"]}"#,
    "\n",
    r#"{"at": "2025-01-01T10:00:00+02:00", "id": "note:2", "kind": "note", "origin": "user", "tags": ["leadership"], "title": "mentor session"}"#,
    "\n",
    r#"{"at": "2026-11-01T10:00:00+00:00", "id": "note:3", "kind": "note", "origin": "user", "tags": [], "title": "fix the café"}"#,
    "\n",
);

const GOALS: &str = "long_term:\n- {text: get better at mentoring people}\nqueue:\n- {id: loop, title: Loop, date: '2026-12-01'}\n";

const SETTINGS: &str = "project_priority:\n- zed=zed-*|PROJ-*\n- beta\n- alpha\n";

const FILES: &[(&str, &str)] = &[
    // The recorded plugin lock must be readable JSON; the sealed home seals
    // it afterwards.
    (".plaintext", ""),
    ("settings.yaml", SETTINGS),
    ("work/projects.yaml", PROJECTS),
    ("work/tasks.yaml", TASKS),
    ("work/evidence.jsonl", EVIDENCE),
    ("work/notes.md", "notes\n"),
    ("goals.yaml", GOALS),
    ("sensitive-terms.txt", "zebrafinch\n"),
];

const PLUGIN: &[&str] = &["plugin", "add", "tests/fixtures/plugin-acme"];

fn homes() -> [Setup; 4] {
    [
        Setup {
            id: "work-empty",
            cli: &[],
            files: &[],
        },
        Setup {
            id: "work-init",
            cli: &[&["init"]],
            files: &[],
        },
        Setup {
            id: "work-filled",
            cli: &[&["init"], PLUGIN],
            files: FILES,
        },
        Setup {
            id: "work-sealed",
            cli: &[&["init"], PLUGIN],
            files: FILES,
        },
    ]
}

/// Seals a prepared home. Sealing after the setup keeps the recorded plugin
/// lock readable, when recording and when replaying.
fn seal(home: &Home) {
    std::fs::remove_file(home.data.join(".plaintext")).unwrap();
    let keys = |create| {
        careerbrew_vault::synthetic::key_for_data(
            &home.data,
            std::path::Path::new(&home.key),
            create,
        )
    };
    let store = careerbrew_vault::store::Store::new(&home.data, true, &keys);
    careerbrew_vault::bulk::encrypt_all(&store).unwrap();
    let tasks = std::fs::read(home.data.join("work/tasks.yaml")).unwrap();
    assert!(tasks.starts_with(b"CBV1"), "the sealed home is not sealed");
}

/// The pinned clock and zone, for both sides.
fn clock(now: &str, zone: &str) {
    std::env::set_var("CAREERBREW_TEST_NOW", now);
    std::env::set_var("CAREERBREW_NOW", now);
    std::env::set_var("CAREERBREW_TEST_ZONE", zone);
    std::env::set_var("TZ", zone);
}

/// The pinned Python view's response body, recorded.
fn python_view(home: &Home, key: &str) -> String {
    let start = oracle::start(home, &["GET", "/api/work"]);
    let body = oracle::answer(&format!("{key}/work"), start, || {
        let code = "from careerbrew import server; print(server._encode(server.work()).decode())";
        let mut cmd = std::process::Command::new(repo().join(".venv/bin/python"));
        base(&mut cmd, home);
        let out = cmd.args(["-c", code]).output().unwrap();
        assert!(out.status.success(), "{key}: {out:?}");
        json!(String::from_utf8(out.stdout).unwrap().trim_end())
    });
    body.as_str().unwrap().to_owned()
}

/// `GET /api/agents` with both agent settings written as quoted numbers.
fn quoted_agent_settings(home: &Home) {
    let settings = "agent_quiet_minutes: '30'\nagent_keep_days: ' 3 '\n";
    let log = [("2026-11-20T08:00", "a"), ("2026-11-18T10:00", "b"), ("2026-11-10T10:00", "c")]
        .map(|(at, agent)| {
            format!(r#"{{"agent": "{agent}", "at": "{at}:00+00:00", "project": "", "run": "{agent}", "status": "running", "title": "t", "url": ""}}"#)
        })
        .join("\n");
    with_file(home, ".plaintext", "", || {
        with_file(home, "settings.yaml", settings, || {
            with_file(home, "work/agents/events.jsonl", &log, || {
                let start = oracle::start(home, &["GET", "/api/agents"]);
                let python = oracle::answer("agents-quoted/agents", start, || {
                    let code = "from careerbrew import server; print(server._encode(server.agents_view()).decode())";
                    let mut cmd = std::process::Command::new(repo().join(".venv/bin/python"));
                    base(&mut cmd, home);
                    let out = cmd.args(["-c", code]).output().unwrap();
                    assert!(out.status.success(), "{out:?}");
                    json!(String::from_utf8(out.stdout).unwrap().trim_end())
                });
                let native = get_at(&server(home), "/api/agents").expect("forwarded");
                assert_eq!(native.0, python.as_str().unwrap());
            });
        });
    });
}

fn server(home: &Home) -> State {
    let ctx = Context::from_env().unwrap();
    State::new(ctx, PORT, Some(TOKEN.to_owned()), home.home.join("dist"))
}

/// One request: the body and the cache header, or None when forwarded.
fn get(state: &State) -> Option<(String, String)> {
    get_at(state, "/api/work")
}

fn get_at(state: &State, path: &str) -> Option<(String, String)> {
    let request = Request {
        method: "GET".to_owned(),
        target: path.to_owned(),
        headers: vec![
            ("Host".to_owned(), format!("127.0.0.1:{PORT}")),
            ("X-Careerbrew-Token".to_owned(), TOKEN.to_owned()),
        ],
        http09: false,
    };
    match state.handle(&request, b"") {
        Outcome::Forward(_) => None,
        Outcome::Answer(response) => {
            assert_eq!(response.status, 200);
            let cache = response
                .header("X-Careerbrew-Cache")
                .unwrap_or_default()
                .to_owned();
            Some((String::from_utf8(response.body).unwrap(), cache))
        }
    }
}

/// The body a server with an empty cache answers; None when forwarded.
fn served(home: &Home) -> Option<String> {
    get(&server(home)).map(|(body, _)| body)
}

/// The native answer is Python's, byte for byte.
fn same(home: &Home, key: &str) -> Value {
    let python = python_view(home, key);
    let native = served(home).unwrap_or_else(|| panic!("{key}: /api/work was forwarded"));
    assert_eq!(native, python, "{key}");
    serde_json::from_str(&python).unwrap()
}

/// A second request is a hit; a changed file is a miss with the new answer.
fn cached(home: &Home) {
    let state = server(home);
    let first = python_view(home, "cache-first");
    assert_eq!(get(&state), Some((first.clone(), "miss".to_owned())));
    assert_eq!(get(&state), Some((first.clone(), "hit".to_owned())));
    let tasks = format!("{TASKS}- {{id: t007, title: added later}}\n");
    with_file(home, "work/tasks.yaml", &tasks, || {
        let changed = python_view(home, "cache-changed");
        assert_ne!(changed, first);
        assert_eq!(get(&state), Some((changed.clone(), "miss".to_owned())));
        assert_eq!(get(&state), Some((changed, "hit".to_owned())));
    });
}

/// A stored file in a shape the view leaves to Python.
fn forwards(home: &Home, file: &str, text: &str) {
    let path = home.data.join(file);
    let before = std::fs::read(&path).ok();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, text).unwrap();
    assert!(served(home).is_none(), "{file}: served {text:?}");
    match before {
        Some(bytes) => std::fs::write(&path, bytes).unwrap(),
        None => std::fs::remove_file(&path).unwrap(),
    }
}

/// Runs `check` with one file replaced.
fn with_file(home: &Home, file: &str, text: &str, check: impl FnOnce()) {
    let path = home.data.join(file);
    let before = std::fs::read(&path).ok();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, text).unwrap();
    check();
    match before {
        Some(bytes) => std::fs::write(&path, bytes).unwrap(),
        None => std::fs::remove_file(&path).unwrap(),
    }
}

/// One test: the view reads the data folder from the process environment.
#[test]
fn work_answers_as_python_on_every_home() {
    let path = std::env::var("PATH").unwrap();
    for setup in homes() {
        let id = setup.id;
        std::env::set_var("PATH", &path);
        std::env::set_var("CAREERBREW_TEST_NOW", PINNED);
        let home = oracle::prepare_setup(&setup);
        clock(PINNED, "UTC");
        if id == "work-sealed" {
            seal(&home);
        }
        std::env::set_var("HOME", &home.home);
        std::env::set_var("CAREERBREW_HOME", &home.data);
        std::env::set_var("CAREERBREW_KEY_FILE", &home.key);
        std::env::set_var("CAREERBREW_EVENTS", "off");

        let body = same(&home, id);
        let filled = !setup.files.is_empty();
        for key in ["watched", "tasks"] {
            let rows = body[key].as_array().unwrap().len();
            assert_eq!(rows, if filled { 4 } else { 0 }, "{id}: {key}");
        }
        // The private term is in a title, a task and an evidence row.
        for key in ["projects", "tasks", "evidence"] {
            let text = body[key].to_string();
            assert_eq!(text.contains(TERM), filled, "{id}: {key}");
        }

        if id == "work-empty" {
            let settings = "timezone: Etc/UTC\nproject_priority: ['sync=sync**']\n";
            let tasks = concat!(
                "tasks:\n",
                "- {id: t001, title: Ordinary follow-up, impact: 3, urgency: 3, estimate_h: 1}\n",
                "- {id: t002, title: Sync queue follow-up, impact: 3, urgency: 3, estimate_h: 1}\n",
            );
            with_file(&home, ".plaintext", "", || {
                with_file(&home, "settings.yaml", settings, || {
                    with_file(&home, "work/tasks.yaml", tasks, || {
                        let expected = include_str!("fixtures/web_work_wildcard.json").trim_end();
                        assert_eq!(served(&home).as_deref(), Some(expected));
                        assert_eq!(
                            std::fs::read_to_string(home.data.join("work/tasks.yaml")).unwrap(),
                            tasks,
                        );
                    });
                    stored_inputs(&home);
                    populated_views(&home);
                });
            });
        }

        if id == "work-filled" {
            cached(&home);
            variants(&home);
            damaged(&home);
            queued_promise_close(&home);
            quoted_agent_settings(&home);
        }
    }
    recorded_standup(include_str!("fixtures/web_team_standup.json"), PINNED);
    recorded_standup(
        include_str!("fixtures/web_standup_clock.json"),
        "2026-03-08T03:25:00-04:00",
    );
    source_health();
    locked_decision_views();
    saved_activity();
}

fn saved_activity() {
    let case: Value =
        serde_json::from_str(include_str!("fixtures/web_saved_activity.json")).unwrap();
    let home = tempfile::tempdir().unwrap();
    let root = home.path().join("data");
    for (name, content) in case["before"].as_object().unwrap() {
        let path = root.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content.as_str().unwrap()).unwrap();
    }
    clock(case["now"].as_str().unwrap(), "America/Toronto");
    std::env::set_var("HOME", home.path());
    std::env::set_var("CAREERBREW_HOME", &root);
    std::env::set_var("CAREERBREW_KEY_FILE", home.path().join("key"));
    std::env::set_var("CAREERBREW_NOTIFY", "off");
    std::env::set_var("CAREERBREW_EVENTS", "off");
    let state = State::new(
        Context::from_env().unwrap(),
        PORT,
        Some(TOKEN.to_owned()),
        home.path().join("dist"),
    );
    for key in ["agents", "notifications"] {
        let (status, view) = promise_request(&state, "GET", &format!("/api/{key}"));
        assert_eq!(status, 200, "{key}");
        assert_eq!(view, case[key], "{key}");
    }
    let (status, view) = promise_request(&state, "POST", case["route"].as_str().unwrap());
    assert_eq!(status, 200);
    assert_eq!(view, case["answer"]);
    assert_eq!(
        std::fs::read_to_string(root.join("day/notifications.json")).unwrap(),
        case["saved"].as_str().unwrap()
    );
}

fn locked_decision_views() {
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("fixtures/web_locked_decision_views.json")).unwrap();
    assert_eq!(cases.len(), 15);
    for case in cases {
        let home = tempfile::tempdir().unwrap();
        let root = home.path().join("data");
        for (name, content) in case["before"].as_object().unwrap() {
            let path = root.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, content.as_str().unwrap()).unwrap();
        }
        for (name, text) in case["home_files"].as_object().into_iter().flatten() {
            let path = home.path().join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text.as_str().unwrap()).unwrap();
        }
        let http = home.path().join("http");
        if http.is_dir() {
            std::env::set_var("CAREERBREW_HTTP_FIXTURES", http);
            std::env::set_var("SYNTHETIC_OUTLOOK", "synthetic-calendar");
        }
        clock("2026-11-20T10:00", "UTC");
        std::env::set_var("HOME", home.path());
        std::env::set_var("CAREERBREW_HOME", &root);
        std::env::set_var("CAREERBREW_KEY_FILE", home.path().join("key"));
        std::env::set_var("CAREERBREW_EVENTS", "on");
        std::env::set_var("CAREERBREW_NOTIFY", "off");
        let state = State::new(
            Context::from_env().unwrap(),
            PORT,
            Some(TOKEN.to_owned()),
            home.path().join("dist"),
        );
        let route = case["route"].as_str().unwrap();
        let body = case["body"].as_str().unwrap_or_default();
        let method = case["method"].as_str().unwrap_or("POST");
        let (status, answer) = decision_request(&state, method, route, body.as_bytes());
        std::env::remove_var("CAREERBREW_HTTP_FIXTURES");
        std::env::remove_var("SYNTHETIC_OUTLOOK");
        assert_eq!(serde_json::json!(status), case["status"], "{route}");
        // Some cases keep the Python body as its JSON text.
        let expected = case["answer"].as_str().map_or_else(
            || case["answer"].clone(),
            |body| serde_json::from_str(body).unwrap(),
        );
        assert_eq!(answer, expected, "{route}");
        for (name, content) in case["files"].as_object().unwrap() {
            assert_eq!(
                std::fs::read_to_string(root.join(name)).unwrap(),
                content.as_str().unwrap(),
                "{route} {name}"
            );
        }
        let log = std::fs::read_to_string(root.join("logs/events.jsonl")).unwrap_or_default();
        let events: Vec<Value> = log
            .lines()
            .filter_map(|line| {
                let mut event: Value = serde_json::from_str(line).unwrap();
                let event_map = event.as_object_mut().unwrap();
                if event_map.get("event").and_then(Value::as_str) == Some("web.api") {
                    return None;
                }
                for field in ["ts", "ms", "v"] {
                    event_map.remove(field);
                }
                Some(event)
            })
            .collect();
        assert_eq!(&events, case["events"].as_array().unwrap(), "{route}");
    }
}

fn source_health() {
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("fixtures/web_source_health.json")).unwrap();
    assert_eq!(cases.len(), 2);
    for case in cases {
        let home = tempfile::tempdir().unwrap();
        let root = home.path().join("data");
        for (name, content) in case["files"].as_object().unwrap() {
            let path = root.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, content.as_str().unwrap()).unwrap();
        }
        clock("2026-11-20T10:00:00.123456+00:00", "UTC");
        std::env::set_var("HOME", home.path());
        std::env::set_var("CAREERBREW_HOME", &root);
        std::env::set_var("CAREERBREW_KEY_FILE", home.path().join("key"));
        let state = State::new(
            Context::from_env().unwrap(),
            PORT,
            Some(TOKEN.to_owned()),
            home.path().join("dist"),
        );
        let (answer, _) = get_at(&state, "/api/feed/health").expect("native source health");
        assert_eq!(answer, case["answer"].as_str().unwrap(), "{}", case["mode"]);
    }
}

fn recorded_standup(fixture: &str, now: &str) {
    let fixture: Value = serde_json::from_str(fixture).unwrap();
    let home = tempfile::tempdir().unwrap();
    let root = home.path().join("data");
    for (name, text) in fixture["files"].as_object().unwrap() {
        let path = root.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text.as_str().unwrap()).unwrap();
    }
    std::env::set_var("HOME", home.path());
    std::env::set_var("CAREERBREW_HOME", &root);
    std::env::set_var("CAREERBREW_KEY_FILE", home.path().join("key"));
    clock(now, "UTC");
    let state = State::new(
        Context::from_env().unwrap(),
        PORT,
        Some(TOKEN.to_owned()),
        "web/dist".into(),
    );
    let (body, _) = get_at(&state, "/api/standup").unwrap();
    let expected = fixture["answer"]
        .as_str()
        .unwrap()
        .replace("<data-root>", root.to_str().unwrap());
    assert_eq!(
        serde_json::from_str::<Value>(&body).unwrap(),
        serde_json::from_str::<Value>(&expected).unwrap()
    );
    for (name, text) in fixture["files"].as_object().unwrap() {
        assert_eq!(
            std::fs::read_to_string(root.join(name)).unwrap(),
            text.as_str().unwrap()
        );
    }
}

fn stored_inputs(home: &Home) {
    let tasks = concat!(
        "tasks:\n",
        "- {id: t001, title: Ordinary follow-up, impact: 3, urgency: 3, estimate_h: 1}\n",
        "- {id: t002, title: Sync queue follow-up, impact: 3, urgency: 3, estimate_h: 1, link: '  https://example.com/brief  '}\n",
        "- {id: t003, title: Design review, link: 'https://example.com/design', links: [{url: 'https://example.com/design', label: Design}]}\n",
        "- {id: t004, title: Review changes, link: 'https://github.com/example/relay/pull/1'}\n",
    );
    with_file(
        home,
        "settings.yaml",
        "timezone: Etc/UTC\nproject_priority: ['sync=sync**', 'relay=relay']\n",
        || {
            with_file(home, "work/tasks.yaml", tasks, || {
                let expected = include_str!("fixtures/web_work_legacy.json").trim_end();
                assert_eq!(served(home).as_deref(), Some(expected));
                assert_eq!(
                    std::fs::read_to_string(home.data.join("work/tasks.yaml")).unwrap(),
                    tasks
                );
            });
        },
    );
    let rows = "{\"rows\":[{\"title\":\"Synthetic update\"}],\"saved_at\":\"2026-11-20T08:57:12.123456Z\"}\n";
    with_file(home, "settings.yaml", "timezone: Etc/UTC\n", || {
        with_file(home, "work/standup.json", rows, || {
            let (body, _) = get_at(&server(home), "/api/standup").unwrap();
            let expected = include_str!("fixtures/web_standup_saved.json")
                .replace("<data-root>", home.data.to_str().unwrap());
            assert_eq!(
                serde_json::from_str::<Value>(&body).unwrap(),
                serde_json::from_str::<Value>(&expected).unwrap()
            );
        });
    });
}

fn populated_views(home: &Home) {
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/web_populated_views.json")).unwrap();
    for (name, text) in fixture["files"].as_object().unwrap() {
        let path = home.data.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text.as_str().unwrap()).unwrap();
    }
    let state = server(home);
    let notify = std::env::var_os("CAREERBREW_NOTIFY");
    std::env::set_var("CAREERBREW_NOTIFY", "off");
    for (route, expected) in fixture["answers"].as_object().unwrap() {
        let (body, _) = get_at(&state, route).unwrap_or_else(|| panic!("{route} handed over"));
        assert_eq!(
            serde_json::from_str::<Value>(&body).unwrap(),
            *expected,
            "{route}"
        );
    }
    match notify {
        Some(value) => std::env::set_var("CAREERBREW_NOTIFY", value),
        None => std::env::remove_var("CAREERBREW_NOTIFY"),
    }
}

fn variants(home: &Home) {
    // The plugin's ladder, then the two `LadderError` answers.
    for (key, ladder) in [
        ("plugin-ladder", "ladder: acme-eng\ntarget_level: e5\n"),
        ("unknown-ladder", "ladder: none-such\n"),
        ("unknown-level", "ladder: acme-eng\ntarget_level: senior\n"),
    ] {
        with_file(
            home,
            "settings.yaml",
            &format!("{SETTINGS}{ladder}"),
            || {
                let body = same(home, key);
                assert_eq!(body["promo"]["error"].is_string(), key != "plugin-ladder");
            },
        );
    }
    for (key, ranking) in [
        ("ranking-empty-list", "[]"),
        ("ranking-empty-text", "''"),
        ("ranking-null", "null"),
    ] {
        let settings = format!("project_priority: {ranking}\n");
        with_file(home, "settings.yaml", &settings, || {
            same(home, key);
        });
    }
    // A policy with allowed hosts, and sources the agent reads.
    let manifest = "plugins/acme/careerbrew-plugin.yaml";
    let text = std::fs::read_to_string(home.data.join(manifest)).unwrap();
    let text = format!("{text}  allowed_hosts: [jira.example.com]\nagent_reads: [slack, url]\n");
    with_file(home, manifest, &text, || {
        let body = same(home, "policy");
        assert!(body["watched"].to_string().contains("\"agent\""));
    });
    // A clock with no offset, late in the evening west of UTC.
    clock("2026-11-20T23:30:00", "America/New_York");
    let body = same(home, "new-york");
    assert!(body["promo"]["at"].as_str().unwrap().ends_with("-05:00"));
    clock(PINNED, "UTC");
}

fn damaged(home: &Home) {
    for file in [
        "settings.yaml",
        "goals.yaml",
        "work/projects.yaml",
        "work/tasks.yaml",
        "work/evidence.jsonl",
        "plugins.lock.json",
        "ladders/broken.yaml",
    ] {
        forwards(home, file, "{[\n");
    }
    // Shapes Python reads another way, or writes back.
    forwards(
        home,
        "work/tasks.yaml",
        "tasks:\n- {id: t001, title: a, link: 123}\n",
    );
    forwards(
        home,
        "work/evidence.jsonl",
        "{\"id\": \"n\", \"at\": \"2026-11-01T10:00:00\"}\n",
    );
    forwards(
        home,
        "work/projects.yaml",
        "projects:\n  a: {sources: [], quiet_until: soon}\n",
    );
    forwards(home, "settings.yaml", "project_priority: 'zed, alpha'\n");
    forwards(home, "settings.yaml", "selected_team: 3\n");
    assert!(served(home).is_some(), "the home was not restored");
}

fn promise_request(state: &State, method: &str, target: &str) -> (u16, Value) {
    decision_request(state, method, target, b"")
}

fn decision_request(state: &State, method: &str, target: &str, body: &[u8]) -> (u16, Value) {
    let request = Request {
        method: method.into(),
        target: target.into(),
        headers: vec![
            ("Host".into(), format!("127.0.0.1:{PORT}")),
            ("X-Careerbrew-Token".into(), TOKEN.to_owned()),
            ("Content-Length".into(), body.len().to_string()),
        ],
        http09: false,
    };
    let Outcome::Answer(answer) = state.handle(&request, body) else {
        panic!("{method} {target} handed over");
    };
    (answer.status, serde_json::from_slice(&answer.body).unwrap())
}

/// The replacement put in place while a promise decision waits stays intact.
fn queued_promise_close(home: &Home) {
    let path = home.data.join("work/projects.yaml");
    let promise = concat!(
        "projects:\n",
        "  synthetic: {kind: promise, title: Synthetic promise, sources: [], ",
        "promise: {to: Synthetic recipient, due: '2026-11-25'}}\n",
    );
    std::fs::write(&path, promise).unwrap();
    let state = server(home);
    let (status, promises) = promise_request(&state, "GET", "/api/promises");
    assert_eq!(status, 200);
    assert_eq!(promises["promises"][0]["name"], "synthetic");
    let target = "/api/promises/%73ynthetic/done";
    let lock = careerbrew_vault::lock::lock_path(&path);
    let replacements = [
        (
            "projects:\n  synthetic: {kind: project, title: Synthetic title}\n",
            400,
            "no promise synthetic",
        ),
        (
            "projects:\n  synthetic: {kind: promise, title: Replacement promise, sources: []}\n",
            409,
            "the promise changed",
        ),
    ];
    for (replacement, expected_status, message) in replacements {
        std::fs::write(&path, promise).unwrap();
        let (status, body) = queued_replacement(&state, &path, &lock, target, replacement);
        assert_eq!(status, expected_status, "{body}");
        assert!(body["error"].as_str().unwrap().contains(message));
    }

    let path = home.data.join("day/notifications.json");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(
        &path,
        r#"{"items":[{"id":"sample","status":"new"}],"popups":[]}"#,
    )
    .unwrap();
    let replacement =
        r#"{"items":[{"id":"sample","status":"new","headline":"Replacement notice"}],"popups":[]}"#;
    let (status, body) = queued_replacement(
        &state,
        &path,
        &home.data.join("day/notifications.lock"),
        "/api/notifications/sample/read",
        replacement,
    );
    assert_eq!(status, 409, "{body}");
    assert!(body["error"]
        .as_str()
        .unwrap()
        .contains("the notification changed"));
}

/// Waits until the server stands at the lock. By then it has read the old file.
/// The kernel lists a blocked `flock` on Linux; a fixed wait is too short on a
/// busy runner.
fn until_a_reader_waits(lock: &std::path::Path) {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::MetadataExt;
        let inode = format!(":{}", std::fs::metadata(lock).unwrap().ino());
        let end = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while !std::fs::read_to_string("/proc/locks")
            .unwrap()
            .lines()
            .any(|line| line.contains("-> FLOCK") && line.split(' ').any(|f| f.ends_with(&inode)))
        {
            assert!(std::time::Instant::now() < end, "nobody waits for {lock:?}");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = lock;
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
}

fn queued_replacement(
    state: &State,
    path: &std::path::Path,
    lock_path: &std::path::Path,
    target: &str,
    replacement: &str,
) -> (u16, Value) {
    let answer = std::thread::scope(|scope| {
        let lock = careerbrew_vault::lock::acquire_exact(lock_path).unwrap();
        let (started_tx, started_rx) = std::sync::mpsc::channel();
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        scope.spawn(move || {
            started_tx.send(()).unwrap();
            done_tx
                .send(promise_request(state, "POST", target))
                .unwrap();
        });
        started_rx.recv().unwrap();
        until_a_reader_waits(lock_path);
        let waiting = done_rx.try_recv();
        std::fs::write(path, replacement).unwrap();
        drop(lock);
        assert!(
            matches!(waiting, Err(std::sync::mpsc::TryRecvError::Empty)),
            "{waiting:?}"
        );
        done_rx.recv().unwrap()
    });
    assert_eq!(std::fs::read_to_string(path).unwrap(), replacement);
    answer
}

#[test]
fn review_reply_with_a_trailing_space_joins_the_same_thread() {
    let ask = json!({"url":"https://example.com/synthetic/repo/pull/7"});
    let reply = json!({"url":"https://example.com/synthetic/repo/pull/7 "});
    let thread = |row: &Value| careerbrew_feed::feed::thread_key(row, &[]);
    assert_eq!(thread(&ask), "link:example.com/synthetic/repo/pull/7");
    assert_eq!(thread(&reply), thread(&ask));
}
