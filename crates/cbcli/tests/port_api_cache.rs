//! Response cache checks that need the native sibling
//! behind the web front (#2088): the day log and the views that plan from now.
//! One test: the front reads process variables. Synthetic data only.
mod port_home;
use careerbrew_web::http::Request;
use careerbrew_web::server::{Outcome, State};
use port_home::{column, Home, BIN};
use serde_json::{json, Value};

const NINE: &str = "2026-10-19T09:00:00";

/// The status, the cache header and the body of one request.
fn ask(state: &State, method: &str, path: &str, sent: &Value) -> (u16, Option<String>, Value) {
    let text = sent.to_string();
    let request = Request {
        method: method.into(),
        target: path.into(),
        headers: vec![
            ("Host".into(), "127.0.0.1:4173".into()),
            ("X-Careerbrew-Token".into(), "synthetic-token".into()),
            ("Content-Type".into(), "application/json".into()),
            ("Content-Length".into(), text.len().to_string()),
        ],
        http09: false,
    };
    let Outcome::Answer(answer) = state.handle(&request, text.as_bytes()) else {
        panic!("{method} {path} was forwarded");
    };
    let cache = answer.header("X-Careerbrew-Cache").map(str::to_owned);
    let body = serde_json::from_slice(&answer.body).unwrap_or_default();
    (answer.status, cache, body)
}

const CASE: &str = "the_day_log_and_the_views_that_plan_from_now_answer_from_memory";

/// The front rebuilds the day log with the `careerbrew-native` beside its own
/// program, so the case runs again from a folder that holds both. True when
/// that second run did the work.
fn ran_beside_the_binary() -> bool {
    if std::env::var_os("CAREERBREW_TEST_BESIDE").is_some() {
        return false;
    }
    let dir = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let front = dir.path().join("front");
    std::fs::hard_link(std::env::current_exe().unwrap(), &front).unwrap();
    std::fs::hard_link(BIN, dir.path().join("careerbrew-native")).unwrap();
    let out = std::process::Command::new(front)
        .args(["--exact", CASE, "--nocapture"])
        .env("CAREERBREW_TEST_BESIDE", "1")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stdout);
    let err = String::from_utf8_lossy(&out.stderr);
    // A name that matches no test would pass with nothing run.
    assert!(
        out.status.success() && said.contains("1 passed"),
        "{said}{err}"
    );
    true
}

#[test]
fn the_day_log_and_the_views_that_plan_from_now_answer_from_memory() {
    if ran_beside_the_binary() {
        return;
    }
    let ask_line = json!({"id": "acme:1", "source": "acme", "kind": "dm",
        "at": "2026-10-19T08:30:00+00:00", "title": "Ask", "to_me": true, "triage": "act"});
    let home = Home::new(&[
        ("settings.yaml", "timezone: Etc/UTC\n"),
        ("work/feed/events.jsonl", &format!("{ask_line}\n")),
    ]);
    let state = home.front(NINE);
    std::env::set_var("CAREERBREW_EVENTS", "on");
    let at = |now: &str| std::env::set_var("CAREERBREW_NOW", now);
    let get = |path: &str| {
        let (status, cache, body) = ask(&state, "GET", path, &Value::Null);
        assert_eq!(status, 200, "{path}: {body}");
        (
            cache.unwrap_or_else(|| panic!("{path} has no cache header")),
            body,
        )
    };

    // A POST clears the cache: the new task is on today's plan at once.
    get("/api/today");
    let task = json!({"title": "write design doc", "hours": 1});
    let (status, _, added) = ask(&state, "POST", "/api/tasks", &task);
    assert_eq!(status, 200, "{added}");
    let (cache, today) = get("/api/today");
    assert_eq!(cache, "miss");
    assert_eq!(
        column(&today["plan"]["schedule"], "task"),
        [added["task"]["id"].as_str().unwrap()]
    );

    // Each query is its own entry, with its own answer.
    for (path, days) in [("/api/week?days=3", 3), ("/api/week?days=5", 5)] {
        assert_eq!(
            get(path).1["days"].as_array().unwrap().len(),
            days,
            "{path}"
        );
    }
    assert_eq!(get("/api/week?days=3").0, "hit");

    // A view that counts minutes shows the new minute.
    assert_eq!(get("/api/feed/asks").1["asks"][0]["waiting_minutes"], 30);
    at("2026-10-19T09:01:00");
    let (cache, asks) = get("/api/feed/asks");
    assert_eq!(
        (cache.as_str(), &asks["asks"][0]["waiting_minutes"]),
        ("miss", &json!(31))
    );
    // One that needs only the date keys on the day.
    get("/api/work");
    at("2026-10-19T09:02:00");
    assert_eq!(get("/api/work").0, "hit");
    at("2026-10-20T09:02:00");
    assert_eq!(get("/api/work").0, "miss");

    // A repeat of the day log answers from memory. Its first builds write
    // files, a new data version, so settle before the check.
    at(NINE);
    let views = ["/api/focus/tomorrow", "/api/week?days=3", "/api/daylog"];
    assert_eq!(
        get(views[0]).1["tomorrow"]["items"],
        json!([]),
        "today holds the task"
    );
    for _ in 0..3 {
        views.iter().for_each(|view| drop(get(view)));
    }
    let first = get("/api/daylog");
    assert_eq!(first.0, "hit");
    let start = std::time::Instant::now();
    assert_eq!(get("/api/daylog"), first);
    let took = start.elapsed();
    assert!(
        took < std::time::Duration::from_secs(1),
        "a cached repeat of /api/daylog took {took:?}"
    );
    for view in views {
        assert_eq!(get(view).0, "hit", "{view}");
    }

    // New data shows within one poll.
    let version = || ask(&state, "GET", "/api/changes", &Value::Null).2["version"].clone();
    let before = version();
    let commit = json!({"id": "git:abc123", "at": "2026-10-19T08:30:00+00:00",
        "kind": "commit", "title": "feat: shipped order export", "source": "git"});
    home.write("day/2026-10-19.jsonl", &format!("{commit}\n"));
    assert_ne!(version(), before);
    let (cache, log) = get("/api/daylog");
    assert_eq!(cache, "miss");
    assert!(log["markdown"]
        .as_str()
        .unwrap()
        .contains("feat: shipped order export"));
    get("/api/daylog"); // the rebuild kept the new log, itself a write
    assert_eq!(get("/api/daylog").0, "hit");

    // A new minute moves a task that no longer fits today to tomorrow.
    at("2026-10-19T17:15:00");
    let answers = views.map(get);
    for (view, answer) in views.iter().zip(&answers) {
        assert_eq!(answer.0, "miss", "{view}: a new minute");
    }
    assert_eq!(
        column(&answers[0].1["tomorrow"]["items"], "title"),
        ["write design doc"]
    );

    for _ in 0..2 {
        let (status, cache, _) = ask(&state, "GET", "/api/daylog/not-a-date", &Value::Null);
        assert_eq!((status, cache), (400, None));
    }

    // An event names the route, never a path parameter, with the time taken.
    let (status, ..) = ask(&state, "GET", "/api/interviews/Stripe", &Value::Null);
    assert_eq!(status, 200);
    let rows: Vec<Value> = home
        .read("logs/events.jsonl")
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .filter(|row: &Value| row["event"] == "web.api")
        .collect();
    for cached in [false, true] {
        assert!(rows
            .iter()
            .any(|row| row["route"] == "daylog" && row["cached"] == cached));
    }
    assert!(rows.iter().all(|row| row["ms"].is_u64()), "{rows:?}");
    assert!(rows
        .iter()
        .any(|row| row["route"] == "interviews.company" && row["cached"] == false));
    assert!(!format!("{rows:?}").contains("Stripe"));
}
