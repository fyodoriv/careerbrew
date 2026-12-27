//! Telemetry event fields of a command and of the
//! web app. Every home is made here and nothing leaves this machine.
mod port_home;
#[path = "common/telemetry_wire.rs"]
mod telemetry_wire;
use telemetry_wire::properties;

use careerbrew_reports::{allowlists, telemetry};
use careerbrew_web::http::Request;
use careerbrew_web::server::{act_route, route_name, Outcome, State, ROUTES};
use port_home::Home;
use serde_json::{json, Value};
use std::fs;

const NOW: &str = "2026-11-20T09:00:00+00:00";
const SINCE: &str = "2000-01-01T00:00:00Z";
const INSTALL: &str = "0123456789abcdef0123456789abcdef";
const CANARY: &str = "CANARY-EMPLOYER-3X";
const EVENTS_ON: (&str, &str) = ("CAREERBREW_EVENTS", "on");
const TOKEN: &str = "synthetic-token";

fn home(settings: &str) -> Home {
    Home::new(&[
        ("machine.yaml", "role: personal\n"),
        ("settings.yaml", settings),
    ])
}

/// The local event log rows of one event, oldest first.
fn rows(home: &Home, event: &str) -> Vec<Value> {
    let text = fs::read_to_string(home.data.join("logs/events.jsonl")).unwrap_or_default();
    text.lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter(|row| row["event"] == event)
        .collect()
}

/// What telemetry would send for a local row.
fn sent(row: &Value) -> Value {
    telemetry::to_event(row, INSTALL, SINCE)["properties"].clone()
}

/// The web app of this home, with its events on.
fn front(home: &Home) -> State {
    std::env::set_var("CAREERBREW_EVENTS", "on");
    home.front(NOW)
}

fn ask(front: &State, method: &str, target: &str, token: &str) -> Option<u16> {
    let request = Request {
        method: method.into(),
        target: target.into(),
        headers: vec![
            ("Host".into(), "127.0.0.1:4173".into()),
            ("X-Careerbrew-Token".into(), token.into()),
            ("Content-Type".into(), "application/json".into()),
            ("Content-Length".into(), "2".into()),
        ],
        http09: false,
    };
    let body: &[u8] = if method == "POST" { b"{}" } else { b"" };
    match front.handle(&request, body) {
        Outcome::Answer(response) => Some(response.status),
        Outcome::Forward(_) => None,
    }
}

#[test]
fn a_bare_run_counts_as_the_start_command() {
    // The example settings, which a native start needs, with nothing to launch.
    let home = home("ladder: generic-swe\ntarget_level: senior\nbackup_targets: [~/Backups/careerbrew]\nstart_web: false\nstart_watch: false\n");
    let (code, out, err) = home.run_with(NOW, &[EVENTS_ON], &[]);
    assert_eq!(code, 0, "{out}{err}");
    let runs = rows(&home, "cli.run");
    assert!(runs.iter().any(|row| row["command"] == "start"), "{runs:?}");
}

#[test]
fn a_failed_command_leaves_its_command_and_error_class_and_no_text() {
    let home = home("timezone: Etc/UTC\n");
    let args = ["config", "set", CANARY, "1"];
    let (code, out, err) = home.run_with(NOW, &[EVENTS_ON], &args);
    assert_eq!(code, 2, "{out}{err}");
    let errors = rows(&home, "cli.error");
    let last = errors.last().expect("a cli.error row");
    let got = sent(last);
    assert_eq!(got["command"], "config", "{last}");
    assert!(got["error"].is_string(), "{last}");
    assert!(!got.to_string().contains(CANARY), "{got}");
    assert!(!last.to_string().contains(CANARY), "{last}");
}

#[test]
fn the_sign_in_result_reaches_the_local_log_as_an_id() {
    let fields = json!({"signin": "no-probe", "source": "row", "recheck": "none"});
    let clean =
        careerbrew_vault::events::clean(&careerbrew_setup::value::to_canon(&fields)).unwrap();
    assert_eq!(careerbrew_setup::value::from_canon(&clean), fields);
    let h = home("");
    careerbrew_vault::events::emit(
        &h.data,
        Some("on"),
        "workday.start",
        &clean,
        &careerbrew_vault::synthetic::FixedEventClock,
    )
    .unwrap();
    let saved = rows(&h, "workday.start");
    assert_eq!(saved.len(), 1);
    for key in ["signin", "source", "recheck"] {
        assert_eq!(saved[0][key], fields[key]);
    }
}

#[test]
fn linkedin_verdicts_keep_only_known_tool_names() {
    let h = home("");
    let tools = h.ok(NOW, &["linkedin-mcp", "tools"]);
    for prefix in ["allowed: ", "blocked: "] {
        let names = tools
            .lines()
            .find_map(|line| line.strip_prefix(prefix))
            .unwrap();
        assert!(!names.is_empty());
        for tool in names.split_whitespace() {
            assert_eq!(telemetry::string_ok("tool", tool).as_deref(), Some(tool));
        }
    }
    for (tool, status) in [
        ("search_jobs", "allowed"),
        ("send_message", "refused"),
        ("brand_new_tool", "refused"),
    ] {
        let got = sent(&json!({"ts":SINCE,"event":"linkedin.tool","tool":tool,"status":status}));
        assert_eq!(got["status"], status);
        if tool == "brand_new_tool" {
            assert!(got.get("tool").is_none());
        } else {
            assert_eq!(got["tool"], tool);
        }
    }
    for status in ["ok", "refused", "failed", "login", "status"] {
        let got = sent(&json!({"ts":SINCE,"event":"linkedin.start","status":status}));
        assert_eq!(got["status"], status);
        assert!(got.get("tool").is_none());
    }
}

#[test]
fn a_web_view_leaves_only_its_fixed_name_once_a_day() {
    let home = home("timezone: Etc/UTC\n");
    let front = front(&home);
    let company = format!("/api/interviews/{CANARY}");
    for target in ["/api/overview", "/api/overview", &company, "/api/changes"] {
        ask(&front, "GET", target, TOKEN);
    }
    let views = rows(&home, "web.view");
    let mut routes: Vec<String> = views
        .iter()
        .map(|row| sent(row)["route"].to_string())
        .collect();
    routes.sort();
    assert_eq!(
        routes,
        ["\"interviews.company\"", "\"overview\""],
        "{views:?}"
    );
    assert!(!json!(views).to_string().contains(CANARY));
    let sent = properties(&home.data, "web.view", CANARY);
    let mut routes = port_home::column(&sent.into(), "route")
        .into_iter()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    routes.sort();
    assert_eq!(routes, ["interviews.company", "overview"]);
}

#[test]
fn every_view_name_is_a_real_route_of_the_web_app() {
    let mut known: Vec<String> = ROUTES
        .iter()
        .filter(|route| route.method == "GET")
        .map(|route| route_name(route.path))
        .collect();
    let pages = [
        "library.page",
        "daylog.day",
        "interviews.company",
        "reports.page",
    ];
    known.extend(pages.map(str::to_owned));
    for view in allowlists::VIEW_ROUTES {
        assert!(known.iter().any(|name| name == view), "{view}");
    }
}

#[test]
fn every_data_changing_web_route_is_on_the_act_list() {
    for route in ROUTES {
        // A timing is the page's own beacon, not a click.
        if route.method != "POST" || route.prefix || route.path == "/api/timing" {
            continue;
        }
        let name = act_route(route.path);
        assert!(
            allowlists::WEB_ACTS.contains(&name.as_str()),
            "{}",
            route.path
        );
    }
}

#[test]
fn a_web_click_leaves_one_act_with_its_route_and_status_never_its_id() {
    let home = home("timezone: Etc/UTC\n");
    let front = front(&home);
    ask(
        &front,
        "POST",
        &format!("/api/promises/{CANARY}/done"),
        TOKEN,
    );
    ask(&front, "POST", "/api/watch/nope", TOKEN);
    let acts = rows(&home, "web.act");
    let got: Vec<_> = acts
        .iter()
        .map(|row| (sent(row)["route"].clone(), sent(row)["status"].clone()))
        .collect();
    assert_eq!(
        got,
        [(json!("promises.done"), json!("refused"))],
        "{acts:?}"
    );
    assert!(acts[0]["ms"].is_u64(), "{acts:?}");
    assert!(!json!(acts).to_string().contains(CANARY));
    let sent = properties(&home.data, "web.act", CANARY);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["route"], "promises.done");
    assert_eq!(sent[0]["status"], "refused");
    assert!(sent[0]["duration_ms"].is_u64());
}

#[test]
fn a_request_the_guard_refuses_is_not_a_click() {
    let home = home("timezone: Etc/UTC\n");
    let front = front(&home);
    for token in ["", "wrong"] {
        let status = ask(&front, "POST", "/api/promises/x/done", token);
        assert!(status.is_some_and(|status| status >= 400), "{status:?}");
    }
    assert!(rows(&home, "web.act").is_empty());
}

#[test]
fn an_action_run_from_the_web_app_says_ui() {
    let home = home("timezone: Etc/UTC\n");
    let front = front(&home);
    let status = ask(&front, "POST", "/api/actions/telemetry.status", TOKEN);
    assert_eq!(status, Some(200));
    let runs = rows(&home, "cli.run");
    let run = runs
        .iter()
        .rfind(|row| row["command"] == "telemetry.status")
        .expect("a cli.run row");
    assert_eq!(sent(run)["via"], "ui", "{run}");
    let sent = properties(&home.data, "cli.run", TOKEN);
    let run = sent
        .iter()
        .rfind(|row| row["command"] == "telemetry.status")
        .unwrap();
    assert_eq!(run["via"], "ui");
}
