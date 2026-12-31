//! Native HTTP proofs for the unassigned unit test rows of #2088.

use careerbrew_vault::transfer::Context;
use careerbrew_web::http::{Request, Response};
use careerbrew_web::server::{Outcome, State};
use serde_json::Value;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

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
    std::env::set_var("CAREERBREW_HOME", careerbrew_vault::test_home::marked(data));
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
    let Outcome::Answer(answer) = dispatch(state, method, target, body, token) else {
        panic!("{method} {target} was handed over");
    };
    answer
}

fn dispatch(state: &State, method: &str, target: &str, body: &[u8], token: bool) -> Outcome {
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
    state.handle(&req, body)
}

fn json(response: &Response) -> Value {
    serde_json::from_slice(&response.body).unwrap()
}

// The Day Log route launches the native CLI beside the web executable.
fn ran_beside_native_cli(case: &str) -> bool {
    const CHILD: &str = "CAREERBREW_TEST_WEB_2088_CHILD";
    if std::env::var_os(CHILD).is_some() {
        return false;
    }
    let bin = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let front = bin.path().join("front");
    std::fs::hard_link(std::env::current_exe().unwrap(), &front).unwrap();
    std::fs::hard_link(
        env!("CARGO_BIN_EXE_careerbrew-native"),
        bin.path().join("careerbrew-native"),
    )
    .unwrap();
    let out = std::process::Command::new(front)
        .args(["--exact", case, "--nocapture"])
        .env(CHILD, "1")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stdout);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success() && said.contains("1 passed"),
        "{said}{err}"
    );
    true
}

#[test]
fn the_tab_key_belongs_to_one_authenticated_server_and_can_be_disabled() {
    let (_env, _home, ctx) = home();
    let state = server(&ctx);
    let get = |state: &State| request(state, "GET", "/api/tab-key", b"", true);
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
    assert_eq!(
        json(&reply)["error"],
        "no such Dashboard block (one of now, today, week, month, quarter, year, company, tomorrow, stale)"
    );
}

#[test]
fn unknown_tasks_and_nonfinite_metrics_have_valid_web_answers() {
    let (_env, _home, ctx) = home();
    let state = server(&ctx);
    let response = request(
        &state,
        "POST",
        "/api/tasks/t999/done",
        br#"{"hours":1}"#,
        true,
    );
    assert_eq!(response.status, 404);
    let body = json(&response);
    let error = body["error"].as_str().unwrap();
    assert!(
        error.contains("work plan") && !error.contains("work tasks"),
        "{error}"
    );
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

#[test]
fn pm_rule_candidates_stay_in_the_encrypted_history() {
    let (_env, _home, ctx) = home();
    std::fs::remove_file(ctx.root.join(".plaintext")).unwrap();
    let key = careerbrew_vault::synthetic::key_for_data(&ctx.root, &ctx.key_file, true).unwrap();
    let day = "2026-10-30";
    let draft = "synthetic-history-canary: Build dashboard";
    careerbrew_day::pm_learn::remember(&ctx.root, day, draft, draft).unwrap();
    careerbrew_day::pm_learn::record(&ctx.root, day, &format!("{draft}. In draft"), "web").unwrap();
    let relative = "day/pm-edits.jsonl";
    let bytes = std::fs::read(ctx.root.join(relative)).unwrap();
    assert!(bytes.starts_with(careerbrew_vault::MAGIC));
    assert!(!String::from_utf8_lossy(&bytes).contains("synthetic-history-canary"));
    let decrypted = careerbrew_vault::open(Some(key.trim()), &bytes).unwrap();
    let record: Value = serde_json::from_slice(&decrypted).unwrap();
    assert!(record["edit_rules"][0]["rule"]
        .as_str()
        .is_some_and(|rule| !rule.is_empty()));
    let now = "2026-10-30T12:00:00";
    let binary = env!("CARGO_BIN_EXE_careerbrew-native");
    for (args, want) in [
        (&["data", "show", relative][..], 3),
        (&["data", "show", relative, "--keys"], 0),
    ] {
        let out = std::process::Command::new(binary)
            .args(args)
            .env_clear()
            .env("HOME", &ctx.home)
            .env(
                "CAREERBREW_HOME",
                careerbrew_vault::test_home::marked(&ctx.root),
            )
            .env("CAREERBREW_KEY_FILE", &ctx.key_file)
            .env("CAREERBREW_NOW", now)
            .env("CAREERBREW_EVENTS", "off")
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(want), "{out:?}");
        let said = [out.stdout, out.stderr].concat();
        assert!(!String::from_utf8_lossy(&said).contains("synthetic-history-canary"));
    }
}

#[test]
fn promotion_freshness_and_mistake_stamps_use_the_pinned_clock() {
    let (_env, _home, ctx) = home();
    std::env::set_var("CAREERBREW_NOW", "2026-01-05T09:00:00-04:00");
    std::fs::create_dir(ctx.root.join("work")).unwrap();
    std::fs::write(
        ctx.root.join("work/evidence.jsonl"),
        concat!(
            r#"{"id":"note:sample","kind":"note","title":"Mentored a synthetic learner","tags":["leadership"],"at":"2025-02-01T09:00:00-04:00","origin":"user"}"#,
            "\n"
        ),
    )
    .unwrap();
    let at = careerbrew_feed::now();
    let result = careerbrew_career::promo::assess("generic-swe", "senior", &at).unwrap();
    let lead = result
        .rows
        .iter()
        .find(|row| row.id == "leadership")
        .unwrap();
    assert_eq!(lead.credit, 1.0);
    assert!(result.at.starts_with("2026-01-05T09:00"), "{}", result.at);
    let cards = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../knowledge/cards");
    let mistake = careerbrew_tutor::mistakes::record(
        &ctx.root,
        &cards,
        "contains-duplicate",
        "arrays and hashing",
        "edge-case",
        "empty input",
        None,
    )
    .unwrap();
    assert!(mistake["at"]
        .as_str()
        .unwrap()
        .starts_with("2026-01-05T13:00"));
}

#[test]
fn teaching_saves_pinned_stamps_but_counts_wall_seconds() {
    use careerbrew_teacher::{seams, teacher, Ctx};
    use serde_json::json;

    let (_env, _home, vault) = home();
    std::env::set_var("TZ", "Pacific/Kiritimati");
    let stamp = "2026-10-19T09:00:00+00:00";
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let ctx = Ctx::from_env(&repo, seams::Seams::synthetic(&repo).unwrap()).unwrap();
    careerbrew_tutor::write_jsonl(
        &vault.root,
        "teach/steps.jsonl",
        &[json!({
            "kind": "card", "at": stamp, "outcome": "good", "seconds": 120, "ref": "c1", "rules": ""
        })],
    )
    .unwrap();
    let started = (chrono::Utc::now() - chrono::TimeDelta::seconds(90)).to_rfc3339();
    let step = json!({"kind": "mistake", "mistake": {"at": stamp, "tip": "Trace the smallest input."}, "started": started});
    teacher::complete(&ctx, &step, &json!({})).unwrap();
    let row = teacher::log(&ctx).unwrap().pop().unwrap();
    assert_eq!(row["at"], stamp);
    assert!((85..120).contains(&row["seconds"].as_i64().unwrap()));
    let summary = teacher::summary(&ctx).unwrap();
    assert_eq!(summary["steps"], 2);
    assert_eq!(summary["minutes"], 3);
    assert_eq!(
        teacher::feedback(&ctx, "The hint came too late.", "", None).unwrap()["at"],
        stamp
    );
}

#[test]
fn the_listener_serves_a_burst_larger_than_the_old_backlog() {
    let (_env, _home, ctx) = home();
    let listener = careerbrew_web::server::bind(0).unwrap();
    let address = listener.local_addr().unwrap();
    assert_eq!(address.ip(), std::net::Ipv4Addr::LOCALHOST);
    assert_ne!(address.port(), 0);
    let state = State::new(ctx, address.port(), Some(TOKEN.into()), PathBuf::new());
    let timeout = Duration::from_secs(5);
    for _ in 0..5 {
        // Queue the whole burst before the server starts accepting requests.
        let mut clients: Vec<_> = (0..40)
            .map(|_| {
                let mut client = TcpStream::connect_timeout(&address, timeout).unwrap();
                client.set_read_timeout(Some(timeout)).unwrap();
                write!(
                    client,
                    "GET /api/ping HTTP/1.1\r\nHost: {address}\r\nX-Careerbrew-Token: {TOKEN}\r\nConnection: close\r\n\r\n"
                )
                .unwrap();
                client
            })
            .collect();
        for _ in &clients {
            let (stream, _) = listener.accept().unwrap();
            careerbrew_web::server::serve_one(&state, stream);
        }
        for client in &mut clients {
            let mut reply = String::new();
            client.read_to_string(&mut reply).unwrap();
            assert!(reply.starts_with("HTTP/1.0 200 "), "{reply}");
        }
    }
}

fn socket_request(
    state: &State,
    listener: &TcpListener,
    method: &str,
    path: &str,
    length: &str,
    body: &str,
) -> String {
    let address = listener.local_addr().unwrap();
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let (stream, _) = listener.accept().unwrap();
            careerbrew_web::server::serve_one(state, stream);
        });
        let timeout = Duration::from_secs(5);
        let mut client = TcpStream::connect_timeout(&address, timeout).unwrap();
        client.set_read_timeout(Some(timeout)).unwrap();
        write!(client, "{method} {path} HTTP/1.0\r\nHost: {address}\r\nX-Careerbrew-Token: {TOKEN}\r\nContent-Type: application/json\r\nContent-Length: {length}\r\n\r\n{body}").unwrap();
        client.shutdown(std::net::Shutdown::Write).unwrap();
        let mut reply = String::new();
        client.read_to_string(&mut reply).unwrap();
        reply
    })
}

#[test]
fn malformed_task_requests_reply_400_without_writing() {
    let (_env, _home, ctx) = home();
    let listener = careerbrew_web::server::bind(0).unwrap();
    let state = State::new(
        ctx.clone(),
        listener.local_addr().unwrap().port(),
        Some(TOKEN.into()),
        PathBuf::new(),
    );
    let post = |path: &str, length: &str, body: &str| {
        socket_request(&state, &listener, "POST", path, length, body)
    };
    let title = concat!("\u{feff}", r#"{"title":"Synthetic task","hours":1}"#);
    let add = "/api/tasks";
    let response = post(add, &title.len().to_string(), title);
    assert!(
        response.starts_with("HTTP/1.0 200 "),
        "UTF-8 BOM: {response}"
    );
    let tasks = ctx.root.join("work/tasks.yaml");
    let saved = std::fs::read(&tasks).unwrap();
    let nested = "[".repeat(30_000) + &"]".repeat(30_000);
    let check = |path, length: &str, body: &str, case| {
        let reply = post(path, length, body);
        assert!(
            reply.starts_with("HTTP/1.0 400 "),
            "{path} ({case}): {reply}"
        );
    };
    check(add, &nested.len().to_string(), &nested, "nested array");
    check(add, "-1", "", "negative length");
    let strict_body_error = |path, body: &str| {
        let reply = post(path, &body.len().to_string(), body);
        assert!(reply.starts_with("HTTP/1.0 400 "), "{path}: {reply}");
        let (_, data) = reply.split_once("\r\n\r\n").unwrap();
        let data: Value = serde_json::from_str(data).unwrap();
        assert_eq!(
            data["error"],
            "The request body must contain valid JSON within the nesting limit."
        );
    };
    for path in [add, "/api/tasks/t001/done"] {
        for constant in ["NaN", "Infinity", "-Infinity"] {
            let body = format!(r#"{{"title":"Synthetic task","hours":1,"unused":{constant}}}"#);
            strict_body_error(path, &body);
        }
        let deep = "[".repeat(200) + &"]".repeat(200);
        strict_body_error(path, &format!(r#"{{"hours":1,"unused":{deep}}}"#));
    }
    for invalid in [
        "1e999",
        "NaN",
        "Infinity",
        "-Infinity",
        r#""nan""#,
        r#""inf""#,
        r#""-inf""#,
        "1e-9",
        "1e6",
    ] {
        for path in [add, "/api/tasks/t001/done"] {
            let body = format!(r#"{{"title":"Synthetic task","hours":{invalid}}}"#);
            check(path, &body.len().to_string(), &body, invalid);
        }
    }
    assert_eq!(std::fs::read(tasks).unwrap(), saved);
    assert!(!ctx.root.join("metrics.jsonl").exists());
}

#[test]
fn bad_task_dates_and_week_counts_answer_natively() {
    let (_env, _home, ctx) = home();
    let listener = careerbrew_web::server::bind(0).unwrap();
    let state = State::new(
        ctx.clone(),
        listener.local_addr().unwrap().port(),
        Some(TOKEN.into()),
        PathBuf::new(),
    );
    let ask = |method: &str, path: &str, body: &str, status: &str| {
        let reply = socket_request(
            &state,
            &listener,
            method,
            path,
            &body.len().to_string(),
            body,
        );
        assert!(reply.starts_with(status), "{path}: {reply}");
        let (_, body) = reply.split_once("\r\n\r\n").unwrap();
        serde_json::from_str::<Value>(body).unwrap()
    };
    ask("POST", "/api/tasks", "[]", "HTTP/1.0 400 ");
    ask(
        "POST",
        "/api/tasks/t001/done",
        r#"{"hours":-3}"#,
        "HTTP/1.0 400 ",
    );
    ask("GET", "/api/today", "", "HTTP/1.0 200 ");
    let long_path = format!("/api/week?days={}", "z".repeat(220));
    let long_error = format!(
        "bad request: invalid literal for int() with base 10: '{}",
        "z".repeat(199)
    );
    for (method, path, body, want) in [
        (
            "POST",
            "/api/tasks",
            r#"{"title":"Synthetic","due":"notadate"}"#,
            "bad request: due must be a date like 2026-10-21, not 'notadate'",
        ),
        (
            "GET",
            "/api/week?days=abc",
            "",
            "bad request: invalid literal for int() with base 10: 'abc'",
        ),
        ("GET", long_path.as_str(), "", long_error.as_str()),
    ] {
        let reply = ask(method, path, body, "HTTP/1.0 400 ");
        assert_eq!(reply["error"], want, "{path}");
        assert!(!ctx.root.join("work/tasks.yaml").exists(), "{path}");
    }
    let reply = ask(
        "POST",
        "/api/tasks",
        r#"{"title":"Synthetic","due":"20261021  "}"#,
        "HTTP/1.0 200 ",
    );
    assert_eq!(reply["task"]["due"], "20261021  ");
    let saved = std::fs::read_to_string(ctx.root.join("work/tasks.yaml")).unwrap();
    let tasks = careerbrew_setup::value::yaml_read(&saved).unwrap();
    assert_eq!(tasks["tasks"][0]["due"], "20261021  ");
}

#[test]
fn concurrent_ladder_blocks_use_the_same_assessment() {
    let (_env, _home, ctx) = home();
    let evidence = ctx.root.join("work/evidence.jsonl");
    std::fs::create_dir_all(evidence.parent().unwrap()).unwrap();
    let tags = [
        "delivery",
        "quality",
        "impact",
        "design",
        "ownership",
        "leadership",
        "collaboration",
    ];
    let row = |tags| {
        serde_json::json!({
            "title": "Synthetic",
            "tags": tags,
            "at": "2026-10-18T10:00:00+00:00"
        })
        .to_string()
    };
    let before = row(tags.map(|tag| "z".repeat(tag.len())));
    let after = row(tags.map(str::to_owned));
    assert_eq!(before.len(), after.len());
    std::fs::write(&evidence, before).unwrap();
    let get = |state: &State, block| request(state, "GET", block, b"", true);
    let paths = [
        "/api/focus/quarter",
        "/api/focus/year",
        "/api/focus/company",
    ];
    let first = server(&ctx);
    let expected = paths.map(|path| json(&get(&first, path)));
    let shared = server(&ctx);
    // Prime only the shared assessment. The ordinary route keys are still cold.
    assert_eq!(get(&shared, "/api/focus/quarter?seed=1").status, 200);
    let modified = std::fs::metadata(&evidence).unwrap().modified().unwrap();
    std::fs::write(&evidence, after).unwrap();
    std::fs::File::options()
        .write(true)
        .open(&evidence)
        .unwrap()
        .set_modified(modified)
        .unwrap();
    let fresh = server(&ctx);
    let mut changed = 0;
    for (i, path) in paths.iter().enumerate() {
        changed += usize::from(json(&get(&fresh, path)) != expected[i]);
    }
    assert!(
        changed >= 2,
        "the rewritten evidence must change the fresh blocks"
    );
    let start = std::sync::Barrier::new(paths.len());
    std::thread::scope(|scope| {
        for (path, expected) in paths.into_iter().zip(expected) {
            let (start, shared, get) = (&start, &shared, &get);
            scope.spawn(move || {
                start.wait();
                let reply = get(shared, path);
                assert_eq!(reply.status, 200);
                assert_eq!(reply.header("X-Careerbrew-Cache"), Some("miss"));
                assert_eq!(json(&reply), expected, "{path}");
            });
        }
    });
}

#[test]
fn an_unmodelled_pay_condition_is_detected_even_when_place_is_modelled() {
    use careerbrew_career::profession_rules::unmodelled;

    let said = "a remote job that pays above the floor";
    assert!(!unmodelled("a remote job", |key| key == "place"));
    assert!(unmodelled(said, |key| key == "place"));
    assert!(!unmodelled(said, |key| matches!(
        key,
        "place" | "pay_floor"
    )));
    assert!(unmodelled(said, |key| key == "pay_floor"));
}

#[test]
fn dashboard_blocks_match_the_whole_dashboard_and_keep_their_own_cache_entry() {
    let (_env, _home, ctx) = home();
    let calendar =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/calendar/work.ics");
    std::fs::create_dir(ctx.root.join("day")).unwrap();
    std::fs::write(
        ctx.root.join("day/calendars.yaml"),
        format!(
            "calendars:\n- {{kind: ics, path: '{}'}}\n",
            calendar.display()
        ),
    )
    .unwrap();
    std::fs::create_dir(ctx.root.join("work")).unwrap();
    std::fs::write(ctx.root.join("work/tasks.yaml"), concat!(
        "tasks:\n",
        "- {id: t001, title: Write design document, impact: 3, urgency: 3, estimate_h: 1, competencies: [design], status: open}\n",
        "- {id: t002, title: Migrate billing, impact: 5, urgency: 2, estimate_h: 16, competencies: [impact], status: open, due: '2026-10-30'}\n",
    )).unwrap();
    std::fs::write(ctx.root.join("work/evidence.jsonl"), concat!(
        r#"{"id":"note:fixture","kind":"note","title":"Shipped search","tags":["delivery"],"at":"2026-10-19T08:30:00+00:00","origin":"user"}"#,
        "\n",
    )).unwrap();
    let state = server(&ctx);
    let get = |path: &str| request(&state, "GET", path, b"", true);
    let whole = json(&get("/api/focus"));
    for title in ["Write design document", "Migrate billing"] {
        assert!(whole.to_string().contains(title), "{title}: {whole}");
    }
    assert!(json(&get("/api/today"))
        .to_string()
        .contains("Team standup"));
    assert!(json(&get("/api/work"))
        .to_string()
        .contains("Shipped search"));
    let horizons = whole["horizons"].as_array().unwrap();
    assert_eq!(
        horizons
            .iter()
            .map(|h| h["id"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["now", "today", "week", "month", "quarter", "year", "company"]
    );
    for id in careerbrew_web::plan_views::BLOCKS
        .into_iter()
        .chain(careerbrew_web::focus_views::BLOCKS)
    {
        let path = format!("/api/focus/{id}");
        let response = get(path.as_str());
        assert_eq!(response.status, 200, "{id}");
        assert_eq!(response.header("X-Careerbrew-Cache"), Some("miss"), "{id}");
        let block = json(&response);
        assert_eq!(block["id"], id);
        assert_eq!(block["at"], whole["at"]);
        if let Some(expected) = horizons.iter().find(|h| h["id"] == id) {
            assert_eq!(&block["horizon"], expected, "{id}");
        } else {
            assert_eq!(block[id], whole[id], "{id}");
        }
        assert_eq!(get(path.as_str()).header("X-Careerbrew-Cache"), Some("hit"));
        if id == "company" {
            assert_eq!(block["ladder"], whole["ladder"]);
        }
        if id == "now" {
            assert!(block.get("ladder").is_none());
        }
    }
}

#[test]
fn a_standalone_inbox_agrees_with_the_day_log() {
    if ran_beside_native_cli("a_standalone_inbox_agrees_with_the_day_log") {
        return;
    }
    let (_env, _home, ctx) = home();
    std::fs::create_dir(ctx.root.join("work")).unwrap();
    std::fs::write(
        ctx.root.join("work/tasks.yaml"),
        concat!(
            "tasks:\n",
            "- {id: t001, title: Review rollout, impact: 3, urgency: 3, estimate_h: 1, ",
            "competencies: [], status: proposed, source: agent, why: The release is Thursday}\n",
        ),
    )
    .unwrap();
    std::fs::create_dir(ctx.root.join("day")).unwrap();
    std::fs::write(
        ctx.root.join("day/inbox.json"),
        concat!(
            r#"{"items":[{"id":"agent-task-synthetic","kind":"agent-task","type":"proposal","#,
            r#""status":"open","text":"Plan t001: Review rollout","origin":"agent","#,
            r#""created_at":"2026-10-19T08:00:00+00:00","#,
            r#""data":{"task":"t001","title":"Review rollout","source":"agent"}}]}"#,
        ),
    )
    .unwrap();
    let state = server(&ctx);
    let response = request(&state, "GET", "/api/inbox", b"", true);
    assert_eq!(response.status, 200);
    assert_eq!(response.header("X-Careerbrew-Cache"), None);
    let inbox = json(&response);
    let items = inbox["inbox"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["kind"], "agent-task");
    let daylog = request(&state, "GET", "/api/daylog", b"", true);
    assert_eq!(daylog.status, 200);
    assert_eq!(json(&daylog)["inbox"], inbox["inbox"]);
}

fn wait_warm(state: &State) {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let ping = request(state, "GET", "/api/ping", b"", true);
        if json(&ping)["warm"] == "done" {
            break;
        }
        assert!(Instant::now() < deadline, "the warmer did not finish");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn the_warmer_skips_builds_when_the_cache_is_off() {
    let (_env, _home, ctx) = home();
    std::env::set_var("CAREERBREW_EVENTS", "on");
    std::fs::write(
        ctx.root.join("settings.yaml"),
        "timezone: Etc/UTC\nweb_cache_seconds: 0\n",
    )
    .unwrap();
    let state = Arc::new(server(&ctx));
    state.start_views_warmer();
    wait_warm(&state);
    for _ in 0..2 {
        let response = request(&state, "GET", "/api/work", b"", true);
        assert_eq!(response.status, 200);
        assert_eq!(response.header("X-Careerbrew-Cache"), Some("miss"));
    }
    let log = std::fs::read_to_string(ctx.root.join("logs/events.jsonl")).unwrap_or_default();
    assert!(!log.contains("\"web.warm\""), "{log}");
}

#[test]
fn the_warmer_builds_the_initial_views_and_refreshes_after_a_new_result() {
    if ran_beside_native_cli("the_warmer_builds_the_initial_views_and_refreshes_after_a_new_result")
    {
        return;
    }
    let (_env, _home, ctx) = home();
    std::env::set_var("CAREERBREW_EVENTS", "on");
    let state = Arc::new(server(&ctx));
    let get = |path: &str| request(&state, "GET", path, b"", true);
    assert_eq!(json(&get("/api/ping"))["warm"], "off");
    state.start_views_warmer();
    let mut paths = vec![
        "/api/daylog".to_owned(),
        "/api/today".to_owned(),
        "/api/work".to_owned(),
        "/api/feed/asks".to_owned(),
        "/api/week?days=7".to_owned(),
    ];
    paths.extend(
        careerbrew_web::plan_views::BLOCKS
            .into_iter()
            .chain(careerbrew_web::focus_views::BLOCKS)
            .map(|id| format!("/api/focus/{id}")),
    );
    let check = || {
        wait_warm(&state);
        for path in &paths {
            let response = get(path);
            assert_eq!(response.status, 200, "{path}");
            assert_eq!(response.header("X-Careerbrew-Cache"), Some("hit"), "{path}");
        }
    };
    check();
    std::fs::create_dir_all(ctx.root.join("work")).unwrap();
    std::fs::write(
        ctx.root.join("work/evidence.jsonl"),
        concat!(
            r#"{"id":"note:sample","kind":"note","title":"Shipped the synthetic order export","tags":["delivery"],"at":"2026-10-19T08:30:00+00:00","origin":"user"}"#,
            "\n"
        ),
    )
    .unwrap();
    check();
    assert!(json(&get("/api/work"))
        .to_string()
        .contains("Shipped the synthetic order export"));
    let log = std::fs::read_to_string(ctx.root.join("logs/events.jsonl")).unwrap();
    let warm: Vec<_> = log
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter(|row| row["event"] == "web.warm")
        .collect();
    assert!(!warm.is_empty());
    for row in warm {
        assert!(
            row.as_object().unwrap().keys().all(|key| matches!(
                key.as_str(),
                "ts" | "v" | "event" | "status" | "views" | "rebuilt" | "failed" | "ms"
            )),
            "{row}"
        );
    }
}

fn priority_samples() -> [(&'static str, String); 2] {
    use serde_json::json;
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

#[test]
fn saved_links_rank_tasks_by_the_whole_address() {
    let (_env, _home, ctx) = home();
    let root = &ctx.root;
    std::fs::create_dir_all(root.join("work")).unwrap();
    let tasks = root.join("work/tasks.yaml");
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
            let reply: Value = json(&request(&server(&ctx), "GET", "/api/priority", b"", true));
            if ranked {
                assert_eq!(reply["projects"][0]["open_tasks"], 1);
            } else {
                assert_eq!(reply, serde_json::json!({"projects":[]}));
            }
        }
    }
}

#[test]
fn valid_sample_matrix() {
    use careerbrew_web::{focus_views, plan_views, server::ROUTES};
    if ran_beside_native_cli("valid_sample_matrix") {
        return;
    }
    std::env::set_var("CAREERBREW_EXTRA_KNOWLEDGE", "0");
    let mut targets = vec!["/api/session".to_owned()];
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
        serde_json::from_str(include_str!("broken_inputs/samples.json")).unwrap();
    let files = samples
        .into_iter()
        .map(|(file, body)| (file, "", body))
        .chain(
            priority_samples()
                .into_iter()
                .map(|(shape, body)| ("work/tasks.yaml".into(), shape, body)),
        );
    let mut forwarded = Vec::new();
    for (file, shape, body) in files {
        for target in &targets {
            // A read can save a plan. Give each cell its own home and server cache.
            let (_env, _home, ctx) = home();
            std::env::set_var("CAREERBREW_NOW", "2026-12-03T09:00");
            let path = ctx.root.join(&file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, &body).unwrap();
            let server = State::new(
                ctx,
                PORT,
                Some(TOKEN.into()),
                std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/dist"),
            );
            match dispatch(&server, "GET", target, b"", true) {
                // #3494 owns the day command's input list. Keep exercising this cell.
                Outcome::Forward("rust-17")
                    if target == "/api/daylog" && file == "work/live-sources.yaml" => {}
                Outcome::Forward(step) => {
                    forwarded.push(format!("GET {target} | {file} {shape} | {step}"));
                }
                Outcome::Answer(reply)
                    if file == "tutor/private-explanations.yaml"
                        && matches!(target.as_str(), "/api/library" | "/api/library/sample") =>
                {
                    assert_eq!(reply.status, 500, "{target}");
                    assert_eq!(
                        json(&reply)["error"],
                        "server error: 'explanation'",
                        "{target}"
                    );
                }
                Outcome::Answer(_) => {}
            }
        }
    }
    assert!(forwarded.is_empty(), "{}", forwarded.join("\n"));
}
