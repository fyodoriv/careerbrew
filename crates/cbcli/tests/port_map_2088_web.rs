//! Native HTTP proofs for the unassigned unit test rows of #2088.

use careerbrew_vault::transfer::Context;
use careerbrew_web::http::{Request, Response};
use careerbrew_web::server::{Outcome, State};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};

static ENV: Mutex<()> = Mutex::new(());
const PORT: u16 = 8765;
const TOKEN: &str = "synthetic";

fn home() -> (MutexGuard<'static, ()>, tempfile::TempDir, Context) {
    let env = ENV.lock().unwrap_or_else(|poison| poison.into_inner());
    let home = tempfile::tempdir().unwrap();
    let data = home.path().join("data");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join(".plaintext"), "").unwrap();
    std::fs::write(data.join("settings.yaml"), "timezone: Etc/UTC\n").unwrap();
    std::env::set_var("HOME", home.path());
    std::env::set_var("CAREERBREW_HOME", data);
    std::env::set_var("CAREERBREW_KEY_FILE", home.path().join("synthetic.key"));
    std::env::set_var("CAREERBREW_NOW", "2026-10-19T09:00:00");
    std::env::set_var("CAREERBREW_EVENTS", "off");
    std::env::set_var("TZ", "UTC");
    let ctx = Context::from_env().unwrap();
    (env, home, ctx)
}

fn server(ctx: &Context) -> State {
    State::new(ctx.clone(), PORT, Some(TOKEN.into()), PathBuf::new())
}

fn request(state: &State, method: &str, target: &str, body: &[u8], token: bool) -> Response {
    let mut headers = vec![
        ("Host".into(), format!("127.0.0.1:{PORT}")),
        ("Content-Length".into(), body.len().to_string()),
    ];
    if token {
        headers.push(("X-Careerbrew-Token".into(), TOKEN.into()));
    }
    let req = Request {
        method: method.into(),
        target: target.into(),
        headers,
        http09: false,
    };
    let Outcome::Answer(answer) = state.handle(&req, body) else {
        panic!("{method} {target} was handed over");
    };
    answer
}

fn json(response: &Response) -> Value {
    serde_json::from_slice(&response.body).unwrap()
}

#[test]
fn the_tab_key_belongs_to_one_authenticated_server_and_can_be_disabled() {
    let (_env, _home, ctx) = home();
    let state = server(&ctx);
    let get = |state| request(state, "GET", "/api/tab-key", b"", true);
    let first = get(&state);
    assert_eq!(first.status, 200);
    assert_eq!(first.header("X-Careerbrew-Cache"), None);
    assert_eq!(first.header("Cache-Control"), Some("no-store"));
    let body = json(&first);
    let key = body["key"].as_str().unwrap();
    // A standard base64 string with 43 alphabet bytes and one pad holds 32 bytes.
    assert_eq!(key.len(), 44);
    assert!(key.ends_with('='));
    assert!(key[..43]
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/')));
    assert_eq!(json(&get(&state)), body);
    assert_ne!(json(&get(&server(&ctx))), body);
    let unauthenticated = request(&state, "GET", "/api/tab-key", b"", false);
    assert_eq!(unauthenticated.status, 401);
    assert!(!String::from_utf8_lossy(&unauthenticated.body).contains(key));
    std::fs::write(
        ctx.root.join("settings.yaml"),
        "timezone: Etc/UTC\nweb_tab_cache: false\n",
    )
    .unwrap();
    assert_eq!(json(&get(&state))["key"], Value::Null);
}

#[test]
fn an_unknown_focus_block_answers_with_a_dashboard_404() {
    let (_env, _home, ctx) = home();
    let reply = request(&server(&ctx), "GET", "/api/focus/forever", b"", true);
    assert_eq!(reply.status, 404);
    assert!(json(&reply)["error"]
        .as_str()
        .unwrap()
        .contains("Dashboard block"));
}

#[test]
fn unknown_tasks_and_nonfinite_metrics_have_valid_web_answers() {
    let (_env, _home, ctx) = home();
    let state = server(&ctx);
    let response = request(&state, "POST", "/api/tasks/t999/done", br#"{"hours":1}"#, true);
    assert_eq!(response.status, 404);
    let body = json(&response);
    let error = body["error"].as_str().unwrap();
    assert!(error.contains("work plan") && !error.contains("work tasks"), "{error}");
    std::fs::write(
        ctx.root.join("metrics.jsonl"),
        "{\"metric\":\"estimate_ratio\",\"value\":NaN,\"at\":\"2026-10-18T10:00:00+00:00\"}\n",
    )
    .unwrap();
    for path in ["/api/work", "/api/review", "/api/today"] {
        let response = request(&state, "GET", path, b"", true);
        assert_eq!(response.status, 200, "{path}");
        assert!(json(&response).is_object(), "{path}");
    }
}
