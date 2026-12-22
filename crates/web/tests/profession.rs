//! `GET` and `POST /api/jobs/profession` answer as Python does: the body, the
//! status, the cache header, the saved report and the event rows (#1280).
//! Record `fixtures/profession.json` again:
//! `uv run python tests/oracles/profession_web.py`. Every home is made up.

use careerbrew_vault::transfer::Context;
use careerbrew_web::http::Request;
use careerbrew_web::server::{Outcome, State};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

const PATH: &str = "/api/jobs/profession";
const PORT: u16 = 8765;
const TOKEN: &str = "synthetic-token-synthetic-token";
const EVENTS: &[&str] = &["jobs.profession", "web.act", "web.api"];
const FIELDS: &[&str] = &[
    "event", "action", "rows", "meanings", "checked", "rules", "route", "status", "cached",
];

fn str_of(value: &Value) -> &str {
    value.as_str().unwrap()
}

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

fn digest(text: &[u8]) -> String {
    Sha256::digest(text)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// One made-up home, with the process pointed at it.
struct Home {
    _temp: tempfile::TempDir,
    data: PathBuf,
    key: PathBuf,
}

fn home(now: &str, case: &Value) -> Home {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let (data, key) = (base.join("data"), base.join("backup.key"));
    for (name, body) in case["files"].as_object().unwrap() {
        let path = data.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let body = str_of(body).replace("<repo>", repo().to_str().unwrap());
        std::fs::write(path, body).unwrap();
    }
    for (name, value) in [
        ("CAREERBREW_HOME", data.to_str().unwrap()),
        ("CAREERBREW_KEY_FILE", key.to_str().unwrap()),
        ("CAREERBREW_NOW", now),
        ("CAREERBREW_EVENTS", "on"),
        ("HOME", base.to_str().unwrap()),
        ("TZ", "UTC"),
    ] {
        std::env::set_var(name, value);
    }
    let home = Home {
        _temp: temp,
        data,
        key,
    };
    if case["sealed"] == json!(true) {
        std::fs::remove_file(home.data.join(".plaintext")).unwrap();
        careerbrew_vault::bulk::encrypt_all(&store(&home, &keys(&home))).unwrap();
    }
    home
}

fn keys(home: &Home) -> impl Fn(bool) -> Result<String, careerbrew_vault::atomic::StoreError> + '_ {
    |create| careerbrew_vault::synthetic::key_for_data(&home.data, &home.key, create)
}

fn store<'a>(
    home: &'a Home,
    keys: &'a dyn Fn(bool) -> Result<String, careerbrew_vault::atomic::StoreError>,
) -> careerbrew_vault::store::Store<'a> {
    careerbrew_vault::store::Store::new(&home.data, true, keys)
}

fn server(home: &Home) -> State {
    let ctx = Context::from_env().unwrap();
    State::new(ctx, PORT, Some(TOKEN.to_owned()), home.data.join("dist"))
}

fn send(state: &State, method: &str, body: &str) -> Outcome {
    let mut headers = vec![
        ("Host".to_owned(), format!("127.0.0.1:{PORT}")),
        ("X-Careerbrew-Token".to_owned(), TOKEN.to_owned()),
    ];
    if method == "POST" {
        headers.push(("Content-Length".to_owned(), body.len().to_string()));
    }
    let request = Request {
        method: method.to_owned(),
        target: PATH.to_owned(),
        headers,
        http09: false,
    };
    state.handle(&request, body.as_bytes())
}

fn event_lines(home: &Home) -> Vec<String> {
    std::fs::read_to_string(home.data.join("logs/events.jsonl"))
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

fn events(home: &Home, since: usize) -> Vec<Value> {
    event_lines(home)[since..]
        .iter()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter(|row| EVENTS.contains(&str_of(&row["event"])))
        .map(|row| {
            let kept = FIELDS
                .iter()
                .filter_map(|key| Some(((*key).to_owned(), row.get(*key)?.clone())))
                .collect::<Map<_, _>>();
            Value::Object(kept)
        })
        .collect()
}

/// The name and the plain text digest of every saved report.
fn reports(home: &Home) -> Value {
    let keys = keys(home);
    let store = store(home, &keys);
    let mut out = Map::new();
    for entry in std::fs::read_dir(home.data.join("jobs/profession"))
        .into_iter()
        .flatten()
    {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|e| e == "json") {
            let text = store.read_text(&path, None, false).unwrap().unwrap();
            let name = path.file_name().unwrap().to_str().unwrap().to_owned();
            out.insert(name, json!(digest(text.as_bytes())));
        }
    }
    Value::Object(out)
}

fn replay(name: &str, now: &str, case: &Value) {
    let home = home(now, case);
    let state = server(&home);
    for (i, step) in case["steps"].as_array().unwrap().iter().enumerate() {
        let at = format!("{name} step {i}: {}", step["body"]);
        let method = str_of(&step["method"]);
        let since = event_lines(&home).len();
        let outcome = send(&state, method, step["body"].as_str().unwrap_or(""));
        // A damaged report is Python's to report.
        if step["status"] == json!(500) {
            assert!(matches!(outcome, Outcome::Forward(_)), "{at}");
            continue;
        }
        let Outcome::Answer(response) = outcome else {
            panic!("{at}: forwarded");
        };
        assert_eq!(json!(response.status), step["status"], "{at}");
        match step.get("want") {
            Some(want) => assert_eq!(
                std::str::from_utf8(&response.body),
                Ok(str_of(want)),
                "{at}"
            ),
            None => assert_eq!(json!(digest(&response.body)), step["want_sha256"], "{at}"),
        }
        assert_eq!(
            json!(response.header("X-Careerbrew-Cache")),
            step["cache"],
            "{at}"
        );
        assert_eq!(json!(events(&home, since)), step["events"], "{at}");
        if let Some(want) = step.get("reports") {
            assert_eq!(&reports(&home), want, "{at}");
        }
    }
}

/// What stays in Python is forwarded before any write or event.
fn forwards(now: &str, case: &Value) {
    let home = home(now, case);
    let state = server(&home);
    let before = (reports(&home), event_lines(&home));
    for body in [
        r#"{"action": "check", "from": "analyst", "to": "AI engineer"}"#,
        r#"{"action": "label", "rule": 4, "marks": {"a": "r"}}"#,
        r#"{"action": "label", "rule": "pay", "marks": ["r"]}"#,
        r#"{"action": "label", "rule": "pay", "marks": {"a": 1}}"#,
        "[]",
        "{",
    ] {
        assert!(
            matches!(send(&state, "POST", body), Outcome::Forward(_)),
            "{body}"
        );
    }
    assert_eq!((reports(&home), event_lines(&home)), before);
}

/// One test: the process environment names the home.
#[test]
fn profession_routes_answer_as_python_does() {
    let recorded: Value = serde_json::from_str(include_str!("fixtures/profession.json")).unwrap();
    let now = str_of(&recorded["now"]);
    let homes = recorded["homes"].as_object().unwrap();
    for name in [
        "new",
        "inputs-only",
        "filled",
        "two-reports",
        "assumed",
        "sealed",
        "plugin",
        "damaged",
    ] {
        replay(name, now, &homes[name]);
    }
    forwards(now, &homes["filled"]);
}
