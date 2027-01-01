//! Rows of `tests/unit/test_server.py`, proven on a running native server
//! with no Python (#2088). Synthetic data only.

mod common;

#[path = "common/web.rs"]
mod web;

use common::Home;
use serde_json::{json, Value};
use web::{ask, home, serve, serve_with, token, Reply, Server, TOKEN};

/// A local time with no offset, as the Python tests pin it.
const AT: &str = "2026-10-19T09:00";

fn started(extra: &str) -> (Home, Server) {
    let home = home(extra);
    let server = serve(&home, AT);
    (home, server)
}

fn get(server: &Server, path: &str) -> Reply {
    ask(server, "GET", path, &[token(TOKEN)], "")
}

fn post(server: &Server, path: &str, body: &Value) -> Reply {
    ask(server, "POST", path, &[token(TOKEN)], &body.to_string())
}

fn put(home: &Home, name: &str, text: &str) {
    let path = home.data.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

#[test]
fn a_view_needs_the_token_and_this_machines_host() {
    let (_home, server) = started("");
    assert_eq!(get(&server, "/api/overview").status, 200);
    let wrong = ask(&server, "GET", "/api/overview", &[token("wrong")], "");
    assert_eq!(wrong.status, 401, "{}", wrong.body);
    let rebound = [token(TOKEN), "Host: evil.example.com".to_owned()];
    let reply = ask(&server, "GET", "/api/overview", &rebound, "");
    assert_eq!(reply.status, 403, "{}", reply.body);
}

#[test]
fn the_week_view_plans_ahead_without_writing_a_plan() {
    // The warmer of a server builds today's plan by itself, so it is off here.
    let (home, server) = started("web_cache_seconds: 0\n");
    let reply = get(&server, "/api/week?days=5");
    assert_eq!(reply.status, 200, "{}", reply.body);
    assert_eq!(reply.json()["days"].as_array().unwrap().len(), 5);
    let plans = std::fs::read_dir(home.data.join("day"))
        .unwrap()
        .filter(|entry| {
            let name = entry.as_ref().unwrap().file_name();
            name.to_string_lossy().starts_with("plan-")
        })
        .count();
    assert_eq!(plans, 0);
}

#[test]
fn a_task_is_added_and_finished_and_bad_requests_say_so() {
    let (_home, server) = started("");
    let added = post(
        &server,
        "/api/tasks",
        &json!({"title": "plan the migration", "hours": 2, "competencies": ["design"]}),
    );
    assert_eq!(added.status, 200, "{}", added.body);
    assert_eq!(added.json()["task"]["id"], "t001");
    let done = post(&server, "/api/tasks/t001/done", &json!({"hours": 3}));
    assert_eq!(done.json()["task"]["status"], "done", "{}", done.body);
    assert_eq!(post(&server, "/api/watch/nope", &json!({})).status, 404);
    let untitled = post(&server, "/api/tasks", &json!({"hours": 1}));
    assert_eq!(untitled.status, 400, "{}", untitled.body);
}

/// Python reads the version with `int()`, and no control reads the saved pid.
#[test]
fn a_watch_control_takes_an_odd_version_and_pid() {
    let (home, server) = started("");
    for state in [
        r#"{"state":"on","version":"2","pid":"x"}"#,
        r#"{"state":"on","version":2.0,"pid":-1}"#,
        r#"{"state":"on","version":true,"pid":99999999999}"#,
    ] {
        put(&home, "day/watch.json", state);
        let reply = post(&server, "/api/watch/pause", &json!({}));
        assert_eq!(reply.status, 200, "{state}: {}", reply.body);
        assert_eq!(reply.json()["watcher"]["state"], "paused", "{state}");
    }
}

/// A server whose watcher launcher names the built checkout: the test home's
/// own checkout holds only a web page, and the launcher refuses it.
fn launching() -> (Home, Server) {
    use std::os::unix::fs::PermissionsExt;
    let home = home("");
    let script = home.home.join("native.sh");
    let text = format!(
        "#!/bin/sh\nCAREERBREW_NATIVE_REPO='{}' exec '{}' \"$@\"\n",
        common::repo().display(),
        common::BIN
    );
    std::fs::write(&script, text).unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700)).unwrap();
    let server = serve_with(
        &home,
        AT,
        &[
            ("CAREERBREW_NATIVE_BIN", script.to_str().unwrap()),
            ("CAREERBREW_ROUTE_CONFIG_SHOW", "python"),
            ("CAREERBREW_ROUTE_DAY_WATCH", "python"),
        ],
    );
    (home, server)
}

/// `on` with no watcher starts the native launcher, odd version and pid too.
#[test]
fn a_cold_watch_on_takes_an_odd_version_and_pid() {
    let (home, server) = launching();
    // Both actions still run after an upgrade with old routing settings.
    let shown = post(&server, "/api/actions/config.show", &json!({}));
    assert_eq!(shown.status, 200, "{}", shown.body);
    put(
        &home,
        "day/watch.json",
        r#"{"state":"off","version":"2","pid":"x"}"#,
    );
    let reply = post(&server, "/api/watch/on", &json!({}));
    assert_eq!(reply.status, 200, "{}", reply.body);
    assert_eq!(reply.json()["watcher"]["state"], "on");
    assert_eq!(reply.json()["watcher"]["running"], true);
    let reply = post(&server, "/api/watch/off", &json!({}));
    assert_eq!(reply.json()["watcher"]["running"], false, "{}", reply.body);
}

#[test]
fn a_cold_watch_on_starts_despite_damaged_live_sources() {
    let (home, server) = launching();
    put(&home, "work/live-sources.yaml", "sources: [\n");
    let reply = post(&server, "/api/watch/on", &json!({}));
    let stop = post(&server, "/api/watch/off", &json!({}));
    assert_eq!(reply.status, 200, "{}", reply.body);
    assert_eq!(reply.json()["watcher"]["state"], "on");
    assert_eq!(reply.json()["watcher"]["running"], true);
    assert_eq!(stop.json()["watcher"]["running"], false, "{}", stop.body);
}

/// A watcher started from the web in a home with no work that keeps a feed
/// row runs its cycle natively: the server's Python is not there.
#[test]
fn a_cold_watch_on_beside_a_kept_feed_row_runs_a_cycle() {
    let (home, server) = launching();
    put(
        &home,
        "work/feed/events.jsonl",
        "{\"id\": \"e1\", \"at\": \"2026-10-19T08:00:00+00:00\", \"kind\": \"feed\", \"title\": \"Sample\"}\n",
    );
    let reply = post(&server, "/api/watch/on", &json!({}));
    assert_eq!(reply.status, 200, "{}", reply.body);
    let events = home.data.join("logs/events.jsonl");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    let cycled = || {
        std::fs::read_to_string(&events)
            .unwrap_or_default()
            .contains("\"day.cycle\"")
    };
    while !cycled() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    let ran = cycled();
    post(&server, "/api/watch/off", &json!({}));
    assert!(ran, "no native cycle");
}

#[test]
fn a_corporate_machine_blocks_the_job_cards_and_library_views() {
    let home = home("");
    put(&home, "machine.yaml", "role: corporate\n");
    let server = serve(&home, AT);
    for path in [
        "/api/jobs",
        "/api/jobs/profession",
        "/api/interviews",
        "/api/cards",
        "/api/library",
    ] {
        let reply = get(&server, path);
        assert_eq!(reply.status, 403, "{path}: {}", reply.body);
    }
    let check = json!({"action": "check", "from": "a", "to": "b"});
    let reply = post(&server, "/api/jobs/profession", &check);
    assert_eq!(reply.status, 403, "{}", reply.body);
    assert_eq!(get(&server, "/api/work").status, 200);
}

#[test]
fn an_api_answer_and_a_page_are_never_cached_or_framed() {
    let (_home, server) = started("");
    for path in ["/api/overview", "/"] {
        let reply = get(&server, path);
        assert_eq!(reply.header("Cache-Control"), Some("no-store"), "{path}");
        let policy = reply.header("Content-Security-Policy").unwrap_or_default();
        assert!(
            policy.contains("frame-ancestors 'none'"),
            "{path}: {policy}"
        );
    }
}

#[test]
fn a_company_page_lists_its_sources_by_title_in_every_server() {
    // The order of the answer's text: a parsed object may re-sort its keys.
    // The sourced loops are files of the real checkout.
    let repo = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
    let listed = || {
        let home = home("");
        let dist = home.home.join("checkout/web/dist");
        let server = serve_with(
            &home,
            AT,
            &[
                ("CAREERBREW_NATIVE_REPO", repo),
                ("CAREERBREW_WEB_DIST", dist.to_str().unwrap()),
            ],
        );
        let reply = get(&server, "/api/interviews/Datadog");
        assert_eq!(reply.status, 200, "{}", reply.body);
        let at = reply.body.find("\"source_list\"").unwrap();
        let text = reply.body[at..].to_owned();
        let sources = reply.json()["source_list"].as_object().unwrap().clone();
        let mut placed: Vec<(usize, String)> = sources
            .iter()
            .map(|(id, source)| {
                let place = text.find(&format!("\"{id}\"")).unwrap();
                (place, source["title"].as_str().unwrap().to_lowercase())
            })
            .collect();
        placed.sort();
        placed
            .into_iter()
            .map(|(_, title)| title)
            .collect::<Vec<_>>()
    };
    let titles = listed();
    assert!(titles.len() > 1, "{titles:?}");
    assert_eq!(listed(), titles);
    assert_eq!(listed(), titles);
    let mut sorted = titles.clone();
    sorted.sort();
    assert_eq!(titles, sorted);
}
