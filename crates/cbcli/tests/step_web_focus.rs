//! `GET /api/focus/quarter`, `year`, `company` and `stale` answer with the
//! pinned Python view's bytes (#1256). Synthetic data only.

mod common;
#[allow(dead_code)]
#[path = "common/oracle.rs"]
mod oracle;

use careerbrew_vault::transfer::Context;
use careerbrew_web::focus_views::{block, BLOCKS};
use careerbrew_web::http::Request;
use careerbrew_web::server::{Outcome, State};
use common::{base, repo, Home, Setup};

const PLUGIN: &[&str] = &["plugin", "add", "tests/fixtures/plugin-acme"];

const PROJECTS: &str = "projects:
  zeta:
    tasks: [t001]
    sources:
    - {kind: tracker, ref: ZETA-1}
    - {kind: chat, ref: 'https://chat.example.com/c/1', checked_at: '2026-11-01T09:00:00+00:00'}
    - {kind: url, ref: 'https://other.example.org/page', checked_at: '2026-10-01T09:00:00+00:00'}
    - {kind: doc, ref: 'https://docs.google.com/document/d/synthetic'}
    - {kind: repo, ref: synthetic/repo, reference: true}
    - {kind: repo, ref: synthetic/fresh, checked_at: '2026-11-19T21:00:00+00:00'}
  alpha:
    stale_after_days: 2
    sources:
    - {kind: doc, ref: notes/synthetic.md}
    - {kind: memory, ref: synthetic-memory, checked_at: '2026-11-10T08:30:00-05:00'}
    - {kind: url, ref: 'https://docs.google.com/x', reference: false}
    - {kind: other, ref: synthetic-other}
  gone:
    archived_at: '2026-10-01T00:00:00+00:00'
    sources:
    - {kind: tracker, ref: OLD-1}
";

const FILES: &[(&str, &str)] = &[
    (".plaintext", ""),
    (
        "settings.yaml",
        "run_pages: false\ntimezone: America/Toronto\n",
    ),
    ("work/projects.yaml", PROJECTS),
    (
        "work/tasks.yaml",
        "tasks:\n- {id: t001, title: Ship the synthetic export, link: 'https://jira.example.com/t/1'}\n",
    ),
    (
        "work/evidence.jsonl",
        "{\"title\": \"feat: synthetic export\", \"tags\": [\"delivery\"], \"at\": \"2026-11-02T10:00:00+00:00\"}\n\
         {\"title\": \"Mentor a synthetic teammate\", \"tags\": [\"leadership\"], \"at\": \"2025-01-02T10:00:00Z\"}\n\
         {\"title\": \"rfc: synthetic cache\", \"tags\": [\"dim:design\"]}\n",
    ),
    (
        "goals.yaml",
        "long_term:\n- {text: Lead synthetic mentoring}\nqueue:\n- {id: g, kind: learning, title: Synthetic, date: '2026-12-30'}\n",
    ),
    ("notes/synthetic.md", "synthetic\n"),
];

/// The plugin's manifest with a host limit and agent reads, and its ladder.
const MANIFEST: (&str, &str) = (
    "plugins/acme/careerbrew-plugin.yaml",
    "name: acme\nversion: 1.0.0\nrequires: '>=0.1.0'\ndescription: Synthetic.\nprovides:\n  ladders: ladders/*.yaml\nagent_reads: [slack, gdocs]\npolicy:\n  allowed_hosts: [example.com]\n",
);

fn homes() -> Vec<Setup> {
    let plugin_files: &'static [(&str, &str)] = Box::leak(
        FILES
            .iter()
            .copied()
            .filter(|(name, _)| *name != "settings.yaml")
            .chain([(
                "settings.yaml",
                "run_pages: false\ntimezone: America/Toronto\nladder: acme-eng\ntarget_level: e5\n",
            )])
            .collect::<Vec<_>>()
            .into_boxed_slice(),
    );
    vec![
        Setup {
            id: "focus-empty",
            cli: &[],
            files: &[],
        },
        Setup {
            id: "focus-init",
            cli: &[&["init"]],
            files: &[],
        },
        Setup {
            id: "focus-filled",
            cli: &[&["init"]],
            files: FILES,
        },
        Setup {
            id: "focus-plugin",
            cli: &[&["init"], PLUGIN],
            files: plugin_files,
        },
    ]
}

/// An offset pin, a local pin, a day off, and both clock-change days.
const PINS: &[(&str, &str)] = &[
    ("offset", "2026-11-20T09:00:00+00:00"),
    ("local", "2026-11-20T09:00"),
    ("day-off", "2026-11-21T12:00"),
    ("spring", "2027-03-14T12:00"),
    ("fall-twice", "2026-11-01T01:30"),
];

/// The pinned Python view's body.
fn python(home: &Home, key: &str, id: &str) -> String {
    let start = oracle::start(home, &["GET", id]);
    let body = oracle::answer(key, start, || {
        let code = "import sys; from careerbrew import server; print(server._encode(server.focus_block(sys.argv[1])).decode())";
        let mut cmd = std::process::Command::new(repo().join(".venv/bin/python"));
        base(&mut cmd, home);
        let out = cmd.args(["-c", code, id]).output().unwrap();
        assert!(out.status.success(), "{key}: {out:?}");
        serde_json::json!(String::from_utf8(out.stdout).unwrap().trim_end())
    });
    body.as_str().unwrap().to_owned()
}

fn native(id: &str) -> Option<String> {
    let ctx = Context::from_env().unwrap();
    block(&ctx, id).map(|body| careerbrew_web::json::dumps(&body))
}

/// The view forwards while `file` holds `text`.
fn forwards(home: &Home, id: &str, file: &str, text: &str) {
    let path = home.data.join(file);
    let before = std::fs::read(&path).ok();
    std::fs::write(&path, text).unwrap();
    assert_eq!(native(id), None, "{id} with {file}: {text}");
    match before {
        Some(bytes) => std::fs::write(&path, bytes).unwrap(),
        None => std::fs::remove_file(&path).unwrap(),
    }
}

/// One GET through the front, as the browser sends it.
fn get(state: &State, target: &str) -> Outcome {
    let request = Request {
        method: "GET".into(),
        target: target.into(),
        headers: vec![
            ("Host".into(), "127.0.0.1:8765".into()),
            ("X-Careerbrew-Token".into(), "synthetic".into()),
        ],
        http09: false,
    };
    state.handle(&request, b"")
}

/// The cache mark and the body of a native answer.
fn cached(state: &State, target: &str) -> (String, String) {
    let Outcome::Answer(answer) = get(state, target) else {
        panic!("{target} was forwarded");
    };
    assert_eq!(answer.status, 200, "{target}");
    let mark = answer.header("X-Careerbrew-Cache").unwrap().to_owned();
    (mark, String::from_utf8(answer.body).unwrap())
}

/// The response cache keeps blocks and queries apart and sees a changed file.
fn check_front(home: &Home) {
    let ctx = Context::from_env().unwrap();
    let state = State::new(ctx, 8765, Some("synthetic".into()), "web/dist".into());
    let stale = native("stale").unwrap();
    let quarter = native("quarter").unwrap();
    assert_ne!(stale, quarter);
    let miss = |body: &str| ("miss".to_owned(), body.to_owned());
    let hit = |body: &str| ("hit".to_owned(), body.to_owned());
    assert_eq!(cached(&state, "/api/focus/stale"), miss(&stale));
    assert_eq!(cached(&state, "/api/focus/stale"), hit(&stale));
    assert_eq!(cached(&state, "/api/focus/quarter"), miss(&quarter));
    assert_eq!(cached(&state, "/api/focus/stale?x=1"), miss(&stale));
    assert_eq!(cached(&state, "/api/focus/stale?x=1"), hit(&stale));

    let path = home.data.join("work/projects.yaml");
    let before = std::fs::read(&path).unwrap();
    std::fs::write(
        &path,
        "projects:\n  only:\n    sources:\n    - {kind: tracker, ref: NEW-1}\n",
    )
    .unwrap();
    let (mark, body) = cached(&state, "/api/focus/stale");
    assert_eq!(mark, "miss");
    assert!(body.contains("NEW-1") && body != stale, "{body}");
    std::fs::write(&path, before).unwrap();

    assert!(matches!(
        get(&state, "/api/focus/today"),
        Outcome::Forward("rust-09")
    ));
    for target in ["/api/focus/no-such-block", "/api/focus/stale/x"] {
        let Outcome::Answer(reply) = get(&state, target) else {
            panic!("{target} was forwarded");
        };
        assert_eq!(reply.status, 404, "{target}");
    }
}

fn check_installed_plugin_dashboard(home: &Home) {
    let files = [
        (
            "settings.yaml",
            "timezone: Etc/UTC\nselected_team: sample\n",
        ),
        (
            "plugins.lock.json",
            r#"{"plugins":{"sample":{"name":"sample","version":"1.0.0"}}}"#,
        ),
        (
            "plugins/sample/careerbrew-plugin.yaml",
            "name: sample\nversion: 1.0.0\nteam_settings: teams.yaml\n",
        ),
        (
            "plugins/sample/teams.yaml",
            "sample: {project_priority: ['sync=sync**']}\n",
        ),
        (
            "day/inbox.json",
            r#"{"items":[{"id":"synthetic-proposal","status":"open","type":"proposal","kind":"new-task","text":"Review the sample","why":"Synthetic assignment","data":{"title":"Sync plan"}}]}"#,
        ),
    ];
    for (name, text) in files {
        let path = home.data.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let state = State::new(
        Context::from_env().unwrap(),
        8765,
        Some("synthetic".into()),
        "web/dist".into(),
    );
    let expected: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/web_plugin_dashboard.json")).unwrap();
    for endpoint in ["/api/overview", "/api/inbox"] {
        let Outcome::Answer(answer) = get(&state, endpoint) else {
            panic!("{endpoint} handed over");
        };
        assert_eq!(answer.status, 200, "{endpoint}");
        assert_eq!(answer.body, expected[endpoint].as_str().unwrap().as_bytes());
    }
    for (name, text) in files {
        assert_eq!(std::fs::read_to_string(home.data.join(name)).unwrap(), text);
    }
}

fn check_focus_projects() {
    let case: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/web_focus_projects.json")).unwrap();
    let home = tempfile::tempdir().unwrap();
    let root = home.path().join("data");
    for (name, text) in case["files"].as_object().unwrap() {
        let path = root.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text.as_str().unwrap()).unwrap();
    }
    std::env::set_var("HOME", home.path());
    std::env::set_var(
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(&root),
    );
    std::env::set_var("CAREERBREW_KEY_FILE", home.path().join("key"));
    std::env::set_var("CAREERBREW_NOW", case["now"].as_str().unwrap());
    let state = State::new(
        Context::from_env().unwrap(),
        8765,
        Some("synthetic".into()),
        "web/dist".into(),
    );
    let answers = case["answer"].as_object().unwrap();
    assert_eq!(answers.len(), 5);
    for (route, answer) in answers {
        let Outcome::Answer(served) = get(&state, route) else {
            panic!("{route} forwarded");
        };
        assert_eq!(served.status, 200, "{route}");
        assert_eq!(served.body, answer.as_str().unwrap().as_bytes(), "{route}");
    }
}

fn check_plugin_ticket_links() {
    let cases: Vec<serde_json::Value> =
        serde_json::from_str(include_str!("fixtures/web_plugin_inbox_links.json")).unwrap();
    assert_eq!(cases.len(), 2);
    for case in cases {
        let home = tempfile::tempdir().unwrap();
        let root = home.path().join("data");
        for (name, text) in case["files"].as_object().unwrap() {
            let path = root.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text.as_str().unwrap()).unwrap();
        }
        std::env::set_var("HOME", home.path());
        std::env::set_var(
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(&root),
        );
        std::env::set_var("CAREERBREW_KEY_FILE", home.path().join("key"));
        std::env::set_var("CAREERBREW_NOW", "2026-11-20T10:00");
        let state = State::new(
            Context::from_env().unwrap(),
            8765,
            Some("synthetic".into()),
            "web/dist".into(),
        );
        for (route, key) in [("/api/overview", "overview"), ("/api/inbox", "inbox")] {
            let Outcome::Answer(answer) = get(&state, route) else {
                panic!("{route} forwarded");
            };
            assert_eq!(answer.status, 200, "{route}");
            assert_eq!(
                answer.body,
                case["answer"][key].as_str().unwrap().as_bytes(),
                "{route} {}",
                case["name"]
            );
        }
    }
}

fn check_team_schedule() {
    let home = tempfile::tempdir().unwrap();
    let root = home.path().join("data");
    std::fs::create_dir_all(root.join("plugins/sample")).unwrap();
    let files = [
        (".plaintext", ""),
        (
            "settings.yaml",
            "timezone: Etc/UTC\nselected_team: sample\nwork_start: '09:00'\n",
        ),
        (
            "plugins.lock.json",
            r#"{"plugins":{"sample":{"name":"sample","version":"1.0.0"}}}"#,
        ),
        (
            "plugins/sample/careerbrew-plugin.yaml",
            "name: sample\nversion: 1.0.0\nteam_settings: teams.yaml\n",
        ),
        (
            "plugins/sample/teams.yaml",
            "sample: {work_start: '10:00', work_end: '16:00', work_days: [0, 1, 2, 3, 4, 5], target_level: staff, project_priority: ['sync=sync**']}\n",
        ),
        (
            "work/tasks.yaml",
            "tasks:\n- {id: t001, title: 'Design an API', estimate_h: 1}\n- {id: t002, title: 'Sync queue follow-up', estimate_h: 1}\n",
        ),
    ];
    std::fs::create_dir_all(root.join("work")).unwrap();
    for (name, value) in files {
        std::fs::write(root.join(name), value).unwrap();
    }
    std::env::set_var("HOME", home.path());
    std::env::set_var(
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(&root),
    );
    std::env::set_var("CAREERBREW_KEY_FILE", home.path().join("key"));
    std::env::set_var("CAREERBREW_NOW", PINS[0].1);
    let state = State::new(
        Context::from_env().unwrap(),
        8765,
        Some("synthetic".into()),
        "web/dist".into(),
    );
    let (_, answer) = cached(&state, "/api/week?days=2");
    assert_eq!(
        answer,
        // #816: both ladders infer design from the title.
        include_str!("fixtures/web_team_week.json")
            .trim_end()
            .replace("closes promotion gap ;", "closes promotion gap design;")
    );
    for (name, value) in files {
        assert_eq!(std::fs::read_to_string(root.join(name)).unwrap(), value);
    }
}

fn check_saved_plan_does_not_forward() {
    let home = tempfile::tempdir().unwrap();
    let root = home.path().join("data");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join(".plaintext"), "").unwrap();
    std::fs::write(root.join("settings.yaml"), "timezone: Etc/UTC\n").unwrap();
    std::env::set_var("HOME", home.path());
    std::env::set_var(
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(&root),
    );
    std::env::set_var("CAREERBREW_KEY_FILE", home.path().join("key"));
    std::env::set_var("CAREERBREW_NOW", PINS[0].1);
    let state = State::new(
        Context::from_env().unwrap(),
        8765,
        Some("synthetic".into()),
        "web/dist".into(),
    );
    // The store has replaced the plan when the trace fails to open a directory.
    std::env::set_var("CAREERBREW_RUST13_WRITE_TRACE", home.path());
    let answer = get(&state, "/api/today");
    std::env::remove_var("CAREERBREW_RUST13_WRITE_TRACE");
    let Outcome::Answer(answer) = answer else {
        panic!("the saved plan handed over");
    };
    assert_eq!(answer.status, 500);
    assert!(root.join("day/plan-2026-11-20.json").is_file());
}

fn check_replacement_ladders() {
    let fixtures: Vec<serde_json::Value> =
        serde_json::from_str(include_str!("fixtures/web_replacement_ladder.json")).unwrap();
    for fixture in &fixtures {
        check_replacement_ladder(fixture);
    }
}

fn check_replacement_ladder(fixture: &serde_json::Value) {
    let home = tempfile::tempdir().unwrap();
    let root = home.path().join("data");
    for (name, text) in fixture["files"].as_object().unwrap() {
        let path = root.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text.as_str().unwrap()).unwrap();
    }
    std::env::set_var("HOME", home.path());
    std::env::set_var(
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(&root),
    );
    std::env::set_var("CAREERBREW_KEY_FILE", home.path().join("key"));
    std::env::set_var("CAREERBREW_NOW", PINS[0].1);
    let state = State::new(
        Context::from_env().unwrap(),
        8765,
        Some("synthetic".into()),
        "web/dist".into(),
    );
    let (_, answer) = cached(&state, "/api/week?days=2");
    assert_eq!(
        answer,
        // #816: both ladders infer design from the title.
        fixture["answer"]
            .as_str()
            .unwrap()
            .replace("closes promotion gap ;", "closes promotion gap design;"),
        "{}",
        fixture["name"]
    );
}

fn check_local_calendar_text() {
    let fixture: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/web_local_calendar_text.json")).unwrap();
    let home = tempfile::tempdir().unwrap();
    let root = home.path().join("data");
    for (name, text) in fixture["files"].as_object().unwrap() {
        let path = root.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text.as_str().unwrap()).unwrap();
    }
    std::fs::write(
        home.path().join("synthetic.ics"),
        fixture["calendar"].as_str().unwrap(),
    )
    .unwrap();
    std::env::set_var("HOME", home.path());
    std::env::set_var(
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(&root),
    );
    std::env::set_var("CAREERBREW_KEY_FILE", home.path().join("key"));
    std::env::set_var("CAREERBREW_NOW", PINS[0].1);
    let state = State::new(
        Context::from_env().unwrap(),
        8765,
        Some("synthetic".into()),
        "web/dist".into(),
    );
    for (route, key) in [("/api/today", "today"), ("/api/week?days=2", "week")] {
        let (_, answer) = cached(&state, route);
        assert_eq!(answer, fixture[key].as_str().unwrap(), "{route}");
    }
    let plan = std::fs::read_to_string(root.join("day/plan-2026-11-20.json")).unwrap();
    let plan: serde_json::Value = serde_json::from_str(&plan).unwrap();
    assert_eq!(plan, fixture["saved"]);
}

fn check_plugin_calendar() {
    let home = tempfile::tempdir().unwrap();
    let root = home.path().join("data");
    let fixtures = home.path().join("http");
    let files = [
        (".plaintext", ""),
        ("settings.yaml", "timezone: Etc/UTC\n"),
        (
            "plugins.lock.json",
            r#"{"plugins":{"sample":{"name":"sample","version":"1.0.0","origin":"local"}}}"#,
        ),
        (
            "plugins/sample/careerbrew-plugin.yaml",
            "name: sample\nversion: 1.0.0\nprovides: {evidence_sources: sources.yaml}\n",
        ),
        (
            "plugins/sample/sources.yaml",
            "connectors:\n- {kind: outlook, token: 'env:SYNTHETIC_OUTLOOK'}\n",
        ),
    ];
    for (name, text) in files {
        let path = root.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    std::fs::create_dir_all(fixtures.join("graph.microsoft.com")).unwrap();
    std::fs::write(
        fixtures.join("graph.microsoft.com/v1.0_me_calendarView.json"),
        r#"{"value":[{"id":"sample","subject":"Sample planning review","start":{"dateTime":"2026-11-20T14:30:00.0000000"},"end":{"dateTime":"2026-11-20T15:00:00.0000000"},"showAs":"busy"}]}"#,
    )
    .unwrap();
    std::env::set_var("HOME", home.path());
    std::env::set_var(
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(&root),
    );
    std::env::set_var("CAREERBREW_KEY_FILE", home.path().join("key"));
    std::env::set_var("CAREERBREW_NOW", PINS[0].1);
    std::env::set_var("CAREERBREW_HTTP_FIXTURES", fixtures);
    std::env::set_var("SYNTHETIC_OUTLOOK", "synthetic");
    let state = State::new(
        Context::from_env().unwrap(),
        8765,
        Some("synthetic".into()),
        "web/dist".into(),
    );
    let (_, answer) = cached(&state, "/api/week?days=2");
    assert_eq!(
        answer,
        include_str!("fixtures/web_plugin_calendar.json").trim_end()
    );
    std::env::remove_var("CAREERBREW_HTTP_FIXTURES");
    std::env::remove_var("SYNTHETIC_OUTLOOK");
}

/// A fresh home with these files, at this clock.
fn planned_home(files: &[(&str, &str)], now: &str) -> tempfile::TempDir {
    let home = tempfile::tempdir().unwrap();
    let root = home.path().join("data");
    let base = [(".plaintext", ""), ("settings.yaml", "timezone: Etc/UTC\n")];
    for (name, text) in base.iter().chain(files) {
        let path = root.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    std::env::set_var("HOME", home.path());
    std::env::set_var(
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(&root),
    );
    std::env::set_var("CAREERBREW_KEY_FILE", home.path().join("key"));
    std::env::set_var("CAREERBREW_NOW", now);
    std::env::set_var("CAREERBREW_TEST_NOW", now);
    home
}

/// The horizon of one focus block, as the browser gets it.
fn view(id: &str) -> serde_json::Value {
    let mut body = focus_response(&format!("/api/focus/{id}"));
    let key = if id == "tomorrow" { id } else { "horizon" };
    body[key].take()
}

fn focus_response(path: &str) -> serde_json::Value {
    let ctx = Context::from_env().unwrap();
    let state = State::new(ctx, 8765, Some("synthetic".into()), repo().join("web/dist"));
    let (_, body) = cached(&state, path);
    serde_json::from_str(&body).unwrap()
}

fn refs(view: &serde_json::Value) -> Vec<&str> {
    let items = view["items"].as_array().unwrap();
    items.iter().map(|i| i["ref"].as_str().unwrap()).collect()
}

/// Tomorrow, the reasons of the planned tasks and an empty company ladder:
/// cases the recorded homes do not hold.
fn check_focus_plans() {
    // Two short tasks fit a Monday; the 6h one does not fit after them.
    let three = "tasks:
- {id: t001, title: Fix the synthetic checkout test, impact: 3, urgency: 3, estimate_h: 0.5}
- {id: t002, title: Write the synthetic queue doc, impact: 3, urgency: 3, estimate_h: 1.5}
- {id: t003, title: Migrate the synthetic billing jobs, impact: 5, urgency: 3, estimate_h: 6}
";
    let files = [
        ("work/tasks.yaml", three),
        (
            "work/projects.yaml",
            "projects:\n  billing: {tasks: [t003]}\n",
        ),
    ];
    // #817: a weekend cannot consume Friday's unfinished task.
    for now in ["2026-11-21T09:00", "2026-11-22T09:00", "2026-11-23T09:00"] {
        let _carry = planned_home(
            &[
                ("work/tasks.yaml", three),
                (
                    "day/plan-2026-11-20.json",
                    r#"{"schedule":[{"task":"t002"}]}"#,
                ),
            ],
            now,
        );
        let week = focus_response("/api/week?days=7");
        let monday = week["days"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["day"] == "2026-11-23")
            .unwrap();
        assert_eq!(monday["schedule"][0]["task"], "t002");
        assert_eq!(monday["schedule"][0]["carry_over"], true);
    }
    let home = planned_home(&files, "2026-11-23T09:00");
    let tomorrow = view("tomorrow");
    assert_eq!(tomorrow["day"], "2026-11-24", "{tomorrow}");
    assert_eq!(refs(&tomorrow), ["t003"], "{tomorrow}");
    let item = &tomorrow["items"][0];
    assert_eq!(item["title"], "Migrate the synthetic billing jobs");
    assert_eq!(item["project"], "billing");
    let start = item["start"].as_str().unwrap();
    let end = item["end"].as_str().unwrap();
    assert!(start.len() == 5 && start < end, "{item}");
    let today = view("today");
    let mut first = refs(&today);
    first.sort_unstable();
    assert_eq!(first, ["t001", "t002"], "{today}");
    let week = view("week");
    let why = week["items"][0]["why"].as_str().unwrap();
    assert!(why.starts_with("planned for Tue 2026-11-24"), "{why}");
    check_tomorrow_schedule(&tomorrow);
    view("month");
    // No view keeps a plan of another day.
    let kept: Vec<_> = std::fs::read_dir(home.path().join("data/day"))
        .map(|dir| dir.map(|e| e.unwrap().file_name()).collect())
        .unwrap_or_default();
    assert!(
        kept.iter().all(|name| name == "plan-2026-11-23.json"),
        "{kept:?}"
    );

    // Half an hour before the end of the day, both short tasks move on.
    let _late = planned_home(&files, "2026-11-23T17:00");
    let tomorrow = view("tomorrow");
    assert_eq!(refs(&tomorrow), ["t001", "t002"], "{tomorrow}");
    assert!(refs(&view("today")).is_empty());
    check_tomorrow_schedule(&tomorrow);

    let _friday = planned_home(&files, "2026-11-27T17:00");
    assert_eq!(view("tomorrow")["day"], "2026-11-30");
    let _empty = planned_home(&[], "2026-11-23T09:00");
    let tomorrow = view("tomorrow");
    assert!(refs(&tomorrow).is_empty());
    assert!(tomorrow["empty"].as_str().unwrap().contains("Add a task"));
    let today = view("today");
    assert!(refs(&today).is_empty());
    assert!(today["empty"].as_str().unwrap().contains("Add a task"));
    assert!(!refs(&view("quarter")).is_empty());
    assert!(view("now")["items"][0]["why"]
        .as_str()
        .is_some_and(|why| !why.is_empty()));

    // The reasons quote the divisor and the dates that ranking used.
    let two = "tasks:
- {id: t001, title: Tiny synthetic fix, impact: 3, urgency: 3, estimate_h: 0.1}
- {id: t002, title: Old synthetic chore, impact: high, urgency: null, estimate_h: 1, due: '2026-11-20'}
";
    let _why = planned_home(&[("work/tasks.yaml", two)], "2026-11-23T09:00");
    let today = view("today").to_string();
    for part in [
        "sqrt(0.25h)",
        "overdue by 3 days",
        "rank 1 of 2",
        "rank 2 of 2",
        "impact 3",
    ] {
        assert!(today.contains(part), "{part}: {today}");
    }
    let reasons = ["now", "today", "week", "month"]
        .map(view)
        .map(|horizon| horizon["items"].clone())
        .map(|items| items.to_string())
        .join("\n");
    for wrong in [
        "sqrt(0.1h)",
        "impact high",
        "urgency None",
        "due in -",
        "the most value per hour among",
    ] {
        assert!(!reasons.contains(wrong), "{wrong}: {reasons}");
    }
    let tomorrow = view("tomorrow");
    let empty = tomorrow["empty"].as_str().unwrap();
    assert!(empty.starts_with("Today's plan holds every"), "{empty}");
    let company = view("company").to_string();
    assert!(
        company.contains("tied with 2 others; lowest coverage first"),
        "{company}"
    );

    // A company ladder whose competencies have no weight says so.
    let ladder_home = planned_home(
        &[
            (
                "plugins.lock.json",
                r#"{"plugins":{"sample":{"name":"sample","version":"1.0.0","origin":"plugin:sample"}}}"#,
            ),
            (
                "plugins/sample/careerbrew-plugin.yaml",
                "name: sample\nversion: 1.0.0\nprovides: {ladders: [ladders]}\n",
            ),
            (
                "plugins/sample/ladders/generic-swe.yaml",
                "id: generic-swe\nname: Sample ladder\nwindow_months: 12\nlevels: [senior]\ncompetencies:\n- {id: a, name: A, weight: 0, effort: 1, signals: {}, expect: {senior: 1}}\n",
            ),
        ],
        "2026-11-23T09:00",
    );
    let company = view("company");
    assert!(company["items"].as_array().unwrap().is_empty(), "{company}");
    let company = company.to_string();
    assert!(company.contains("no weighted competencies"), "{company}");

    let ladder = ladder_home
        .path()
        .join("data/plugins/sample/ladders/generic-swe.yaml");
    let weighted = std::fs::read_to_string(&ladder)
        .unwrap()
        .replace("name: A, weight: 0", "name: Business impact, weight: 5");
    std::fs::write(ladder, weighted).unwrap();
    let company = view("company");
    let item = &company["items"][0];
    assert!(
        item["title"].as_str().unwrap().contains("Business impact"),
        "{item}"
    );
    assert!(
        item["why"].as_str().unwrap().contains("company's ladder"),
        "{item}"
    );
}

fn check_full_focus() {
    let mut tasks = String::from("tasks:\n");
    for (id, title, hours, due, impact) in [
        (
            "t001",
            "Fix synthetic checkout",
            1,
            ", due: '2026-11-24'",
            4,
        ),
        ("t002", "Write a synthetic queue design", 2, "", 3),
        (
            "t015",
            "Migrate synthetic billing",
            16,
            ", due: '2026-12-13'",
            5,
        ),
    ] {
        tasks.push_str(&format!("- {{id: {id}, title: {title}, impact: {impact}, urgency: 3, estimate_h: {hours}{due}}}\n"));
    }
    for n in 3..15 {
        tasks.push_str(&format!(
            "- {{id: t{n:03}, title: Synthetic chore {n}, impact: 2, urgency: 2, estimate_h: 3}}\n"
        ));
    }
    let evidence: String = (0..5)
        .map(|n| format!("{{\"title\":\"feat: shipped synthetic change {n}\",\"kind\":\"note\",\"tags\":[\"delivery\"],\"at\":\"2026-11-23T09:00:00+00:00\"}}\n"))
        .collect();
    let _home = planned_home(
        &[
            ("work/tasks.yaml", &tasks),
            ("work/evidence.jsonl", &evidence),
        ],
        "2026-11-23T10:00",
    );
    let full = focus_response("/api/focus");
    let horizons = full["horizons"].as_array().unwrap();
    let ids: Vec<_> = horizons.iter().map(|h| h["id"].as_str().unwrap()).collect();
    assert_eq!(
        ids,
        ["now", "today", "week", "month", "quarter", "year", "company"]
    );
    for horizon in horizons {
        let items = horizon["items"].as_array().unwrap();
        assert!(!items.is_empty(), "{horizon}");
        for item in items {
            for field in ["title", "why"] {
                assert!(
                    item[field].as_str().is_some_and(|text| !text.is_empty()),
                    "{item}"
                );
            }
        }
    }
    assert!(refs(&horizons[1]).contains(&"t001"));
    assert!(refs(&horizons[3]).contains(&"t015"));
    let quarter = refs(&horizons[4]);
    assert!(refs(&horizons[5]).iter().all(|id| !quarter.contains(id)));
    let why = horizons[4]["items"][0]["why"].as_str().unwrap();
    assert!(
        why.contains("priority") && why.contains("/ effort"),
        "{why}"
    );
    assert!(horizons[6]["items"][0]["why"]
        .as_str()
        .unwrap()
        .contains("generic ladder"));
    let planned = horizons[1..=3].iter().flat_map(refs).collect::<Vec<_>>();
    assert_eq!(
        planned.len(),
        planned
            .iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len()
    );
}

/// A pin with its own offset on a clock-change day, from before the change:
/// the working hours have the other offset, so the view is not Rust's
/// (#2190). The same wall time without an offset, and a pin with the offset of
/// the working hours, are served.
fn check_clock_change_day() {
    let files = [
        ("settings.yaml", "timezone: America/Toronto\n"),
        (
            "work/tasks.yaml",
            "tasks:\n- {id: t001, title: Synthetic, estimate_h: 1}\n",
        ),
    ];
    for (pin, served) in [
        ("2026-11-01T00:30:00-04:00", false),
        ("2026-11-01T00:30", true),
        ("2026-11-01T09:00:00-05:00", true),
        ("2027-03-14T00:30:00-05:00", false),
        ("2027-03-14T00:30", true),
        ("2027-03-14T09:00:00-04:00", true),
    ] {
        let _home = planned_home(&files, pin);
        let ctx = Context::from_env().unwrap();
        let dist = repo().join("web/dist");
        let state = State::new(ctx, 8765, Some("synthetic".into()), dist);
        match get(&state, "/api/focus/today") {
            Outcome::Answer(answer) => assert!(served && answer.status == 200, "{pin}"),
            _ => assert!(!served, "{pin} was forwarded"),
        }
    }
}

fn check_tomorrow_schedule(tomorrow: &serde_json::Value) {
    let week = focus_response("/api/week?days=7");
    let day = week["days"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["day"] == tomorrow["day"])
        .unwrap();
    let scheduled: Vec<_> = day["schedule"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["task"].as_str().unwrap())
        .filter(|id| !id.starts_with("goal:") && !id.starts_with("gate:"))
        .collect();
    assert_eq!(refs(tomorrow), scheduled, "{day}");
}

/// One test: the view reads the data folder from the process environment.
#[test]
fn the_focus_blocks_answer_as_python() {
    std::env::set_var("CAREERBREW_TEST_NOW", PINS[0].1);
    let mut bodies = String::new();
    for setup in homes() {
        let name = setup.id;
        let home = oracle::prepare_setup(&setup);
        if name == "focus-plugin" {
            // `plugin add` writes the manifest, so this edit comes after it.
            // Each run restores the home from `snap`: the file goes to both.
            for data in [home.data.clone(), home._dir.path().join("snap/data")] {
                std::fs::write(data.join(MANIFEST.0), MANIFEST.1).unwrap();
            }
        }
        std::env::set_var("HOME", &home.home);
        std::env::set_var(
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(&home.data),
        );
        std::env::set_var("CAREERBREW_KEY_FILE", &home.key);
        std::env::set_var("CAREERBREW_EVENTS", "off");
        std::env::set_var("TZ", "UTC");
        std::env::remove_var("CAREERBREW_EXTRA_KNOWLEDGE");
        for (label, pin) in PINS {
            std::env::set_var("CAREERBREW_TEST_NOW", pin);
            std::env::set_var("CAREERBREW_NOW", pin);
            for id in BLOCKS {
                let key = format!("{name}/{label}/{id}");
                let want = python(&home, &key, id);
                assert_eq!(native(id), Some(want.clone()), "{key}");
                if *label == "local" {
                    bodies.push_str(&format!("{name} {want}\n"));
                }
            }
        }
        std::env::set_var("CAREERBREW_NOW", PINS[0].1);
        match name {
            "focus-empty" => {
                // The removed plugin left a saved name and an empty lock.
                let settings = "selected_team: synthetic\n";
                std::fs::write(home.data.join("settings.yaml"), settings).unwrap();
                std::fs::write(home.data.join("plugins.lock.json"), "{\"plugins\": {}}\n").unwrap();
                let python = include_str!("fixtures/web_focus_removed_team.json").trim_end();
                assert_eq!(native("quarter").as_deref(), Some(python));
                assert_eq!(
                    std::fs::read_to_string(home.data.join("settings.yaml")).unwrap(),
                    settings
                );
                std::fs::write(home.data.join("settings.yaml"), "timezone: Etc/UTC\n").unwrap();
                std::fs::create_dir_all(home.data.join("work")).unwrap();
                let tasks = concat!(
                    "tasks:\n- {id: design, title: Synthetic, why: Review the sample, ",
                    "links: ['Spec=https://example.com/spec']}\n",
                );
                let projects = "projects:\n  sample: {tasks: [design]}\n";
                let task_path = home.data.join("work/tasks.yaml");
                let project_path = home.data.join("work/projects.yaml");
                std::fs::write(&task_path, tasks).unwrap();
                std::fs::write(&project_path, projects).unwrap();
                let expected: serde_json::Value =
                    serde_json::from_str(include_str!("fixtures/web_focus_task_context.json"))
                        .unwrap();
                for id in ["quarter", "year", "company"] {
                    assert_eq!(native(id).as_deref(), expected[id].as_str(), "{id}");
                }
                assert_eq!(std::fs::read_to_string(task_path).unwrap(), tasks);
                assert_eq!(std::fs::read_to_string(project_path).unwrap(), projects);
                check_installed_plugin_dashboard(&home);
                std::fs::write(
                    home.data.join("settings.yaml"),
                    "timezone: Etc/UTC\nladder: synthetic-missing\n",
                )
                .unwrap();
                assert_eq!(
                    native("year").as_deref(),
                    expected["missing_ladder"].as_str()
                );
                std::fs::write(
                    home.data.join("work/projects.yaml"),
                    "projects:\n  a:\n    sources:\n    - {kind: url, ref: 'HTTPS://example.com'}\n",
                )
                .unwrap();
                assert_eq!(
                    native("stale").as_deref(),
                    expected["uppercase_link"].as_str()
                );
                std::fs::write(
                    home.data.join("work/projects.yaml"),
                    concat!(
                        "projects:\n  a:\n    sources:\n",
                        "    - {kind: url, ref: 'https://example.com?view=sample#notes'}\n",
                        "    - {kind: url, ref: 'http://[2001:db8::1]:8080/page'}\n",
                        "    - {kind: url, ref: 'https://café.example.com/guide'}\n",
                    ),
                )
                .unwrap();
                assert_eq!(
                    native("stale").as_deref(),
                    expected["root_query_link"].as_str()
                );
            }
            "focus-filled" => {
                // 7 of zeta's and alpha's sources are stale tracked ones.
                let stale = native("stale").unwrap();
                assert_eq!(stale.matches("\"project\"").count(), 7, "{stale}");
                forwards(
                    &home,
                    "quarter",
                    "settings.yaml",
                    "selected_team: [synthetic]\n",
                );
                forwards(
                    &home,
                    "company",
                    "work/tasks.yaml",
                    "tasks:\n- {id: design, title: Synthetic, links: 7}\n",
                );
                forwards(
                    &home,
                    "quarter",
                    "work/evidence.jsonl",
                    "{\"title\": \"x\", \"at\": \"2026-11-02\"}\n",
                );
                forwards(
                    &home,
                    "stale",
                    "work/projects.yaml",
                    "projects:\n  a:\n    sources:\n    - {kind: url, ref: 7}\n",
                );
                check_front(&home);
                std::env::set_var("CAREERBREW_NOW", "2027-03-14T02:30");
                assert_eq!(native("stale"), None, "a skipped wall time");
            }
            "focus-plugin" => {
                let company = native("company").unwrap();
                assert!(company.contains("Your company's ladder"), "{company}");
                let stale = native("stale").unwrap();
                // The host limit makes one link a reference.
                assert_eq!(stale.matches("\"project\"").count(), 6, "{stale}");
                assert!(stale.contains("\"reader\": \"agent\""), "{stale}");
            }
            _ => {}
        }
        std::env::remove_var("CAREERBREW_NOW");
    }
    check_plugin_ticket_links();
    check_focus_projects();
    check_team_schedule();
    check_replacement_ladders();
    check_local_calendar_text();
    check_plugin_calendar();
    check_saved_plan_does_not_forward();
    check_focus_plans();
    check_full_focus();
    check_clock_change_day();
    // The planted files are read: without them these lines cannot appear.
    for seen in ["alpha", "1 of ", "tied with", "plugin", "acme-eng"] {
        assert!(bodies.contains(seen), "{seen}: {bodies}");
    }
}
