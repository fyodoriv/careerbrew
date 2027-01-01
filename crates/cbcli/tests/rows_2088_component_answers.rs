//! Rows of `test_rust25_component.py` (#2088) that compare with Python: the
//! teach view bytes, each finished and refused teach step, the routes the
//! front forwarded and a team home. The Python answers are recorded; a replay
//! runs no Python, except the grader of an exercise a person solves.
//! Synthetic data only.
mod common;
#[path = "common/interview_text.rs"]
mod interview_text;
#[path = "common/oracle.rs"]
#[allow(dead_code)]
mod oracle;

use common::{repo, BIN};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

const NOW: &str = "2026-11-20T10:00:00+00:00";
const TOKEN: &str = "synthetic-component-token";
const CASES: &str = include_str!("../../../tests/fixtures/web/rust25-cases.json");

fn cases() -> Value {
    serde_json::from_str(CASES).unwrap()
}

struct Home {
    _dir: tempfile::TempDir,
    base: PathBuf,
    data: PathBuf,
}

fn put(root: &Path, name: &str, text: &str) {
    let path = root.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn empty_home() -> Home {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let data = base.join("data");
    for name in ["data", "home", "tmp", "keys", "dist"] {
        std::fs::create_dir_all(base.join(name)).unwrap();
    }
    put(&base, "dist/index.html", "<!doctype html>");
    put(&data, ".plaintext", "");
    Home {
        _dir: dir,
        base,
        data,
    }
}

/// The home the parity harness seeds, then the setup of `case`.
fn seeded(case: &str) -> Home {
    let home = empty_home();
    let fixture = cases();
    let seed = &fixture["seed"];
    put(&home.data, "day/web-token.json", &seed["token"].to_string());
    for file in seed["files"].as_array().unwrap() {
        let path = file["path"].as_str().unwrap();
        put(&home.data, path, file["text"].as_str().unwrap());
    }
    for file in seed["dist"].as_array().unwrap() {
        let path = file["path"].as_str().unwrap();
        put(
            &home.base.join("dist"),
            path,
            file["text"].as_str().unwrap(),
        );
    }
    let setup = fixture["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == case)
        .unwrap_or_else(|| panic!("no case {case}"))["setup"]
        .clone();
    // JSON is YAML, so the values keep their types.
    if let Some(settings) = setup.get("settings") {
        put(&home.data, "settings.yaml", &settings.to_string());
    }
    if let Some(role) = setup.get("role") {
        put(
            &home.data,
            "machine.yaml",
            &json!({"role": role}).to_string(),
        );
    }
    for file in setup["files"].as_array().into_iter().flatten() {
        let path = file["path"].as_str().unwrap();
        put(&home.data, path, file["text"].as_str().unwrap());
    }
    // A draft save races the cache warmer, which saves the shown draft too.
    // The save has no cache header, so its recorded answer is the same.
    let drafts = fixture["cases"]
        .as_array()
        .unwrap()
        .iter()
        .any(|row| row["id"] == case && row["path"] == "/api/pm/draft");
    if drafts {
        let mut settings = setup.get("settings").cloned().unwrap_or_else(|| json!({}));
        settings["web_cache_seconds"] = json!(0);
        put(&home.data, "settings.yaml", &settings.to_string());
    }
    home
}

fn environment(cmd: &mut Command, home: &Home, events: &str) {
    cmd.env_clear()
        .current_dir(repo())
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", home.base.join("home"))
        .env(
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(&home.data),
        )
        .env("TMPDIR", home.base.join("tmp"))
        .env("CAREERBREW_KEY_FILE", home.base.join("keys/backup.key"))
        .env("CAREERBREW_EVENTS", events)
        .env("CAREERBREW_LLM", "off")
        .env("CAREERBREW_NOTIFY", "off")
        .env("CAREERBREW_POSTHOG_KEY", "")
        .env("CAREERBREW_MODEL_SERVERS", "")
        .env("CAREERBREW_NOW", NOW)
        .env("CAREERBREW_SERVE_TOKEN", TOKEN)
        .env("DO_NOT_TRACK", "1")
        .env("PYTHONHASHSEED", "0")
        .env("TZ", "UTC")
        .env("LC_ALL", "C");
}

/// The stdout of `code` in the recorded Python tree.
fn python(home: &Home, events: &str, code: &str, args: &[&str]) -> String {
    let mut cmd = Command::new(repo().join(".venv/bin/python"));
    cmd.args(["-P", "-s", "-B", "-c", code]).args(args);
    environment(&mut cmd, home, events);
    cmd.env("CAREERBREW_NATIVE", "off")
        .env("PYTHONPATH", common::model_guard());
    let out = cmd.output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

struct Server(Child, u16);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The checkout this test was built from. A recording run points `repo()` at
/// the old Python tree, and the native program must not read that one.
fn built() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

/// The native server, with no Python to forward to.
fn native(home: &Home, events: &str) -> Server {
    native_with(home, events, |_| {})
}

fn native_with(home: &Home, events: &str, extra: impl FnOnce(&mut Command)) -> Server {
    let mut cmd = Command::new(BIN);
    cmd.args(["serve", "--port", "0"]);
    environment(&mut cmd, home, events);
    cmd.env("CAREERBREW_NATIVE_PYTHON", "/nonexistent/python")
        .env("CAREERBREW_NATIVE_REPO", built())
        .env("CAREERBREW_WEB_DIST", home.base.join("dist"))
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    extra(&mut cmd);
    let mut child = cmd.spawn().unwrap();
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let port = line
        .split_once("http://127.0.0.1:")
        .and_then(|(_, rest)| rest.split('/').next()?.parse().ok())
        .unwrap_or_else(|| panic!("no port in {line:?}"));
    Server(child, port)
}

/// The recorded Python server, without its cache warmer.
fn python_server(home: &Home) -> Server {
    python_server_at(home, NOW)
}

fn python_server_at(home: &Home, now: &str) -> Server {
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    // `--serve-python` serves the built pages from inside the data root.
    let pages = home.data.join(".rust25-dist");
    common::copy_tree(&home.base.join("dist"), &pages);
    let mut cmd = Command::new(repo().join(".venv/bin/python"));
    cmd.args(["-P", "-s", "-B"])
        .arg(repo().join("tests/oracles/rust25.py"))
        .args(["--serve-python", &port.to_string()]);
    environment(&mut cmd, home, "off");
    cmd.env("CAREERBREW_NATIVE", "off")
        .env("PYTHONPATH", common::model_guard())
        .env("CAREERBREW_NOW", now)
        .env("CAREERBREW_NATIVE_BIN", BIN)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let server = Server(cmd.spawn().unwrap(), port);
    for _ in 0..600 {
        if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
            return server;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    panic!("the Python server did not start");
}

/// One request as `rust25.py` builds it: the status and the body.
fn ask(port: u16, case: &Value) -> (u16, String) {
    let answer = exchange(port, case);
    if !answer.starts_with("HTTP/") {
        // HTTP/0.9: all of it is the body.
        return (0, answer);
    }
    let status = answer.split(' ').nth(1).unwrap().parse().unwrap();
    let body = answer.split_once("\r\n\r\n").map_or("", |(_, body)| body);
    (status, body.to_owned())
}

/// The whole answer to one case.
fn exchange(port: u16, case: &Value) -> String {
    let filled = |text: &str| {
        text.replace("{port}", &port.to_string())
            .replace("{token}", TOKEN)
    };
    let text = |key: &str| case[key].as_str();
    let body = match text("body_hex") {
        Some(hex) => (0..hex.len())
            .step_by(2)
            .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap())
            .collect(),
        None => text("body").unwrap_or_default().as_bytes().to_vec(),
    };
    let mut head = match text("request_line") {
        Some(line) => format!("{line}\r\n"),
        None => format!(
            "{} {} HTTP/1.0\r\n",
            text("method").unwrap(),
            text("path").unwrap()
        ),
    };
    head += &filled(text("raw_headers").unwrap_or_default());
    let mut has_length = false;
    for pair in case["headers"].as_array().into_iter().flatten() {
        let name = pair[0].as_str().unwrap();
        has_length |= name.eq_ignore_ascii_case("content-length");
        head += &format!("{name}: {}\r\n", filled(pair[1].as_str().unwrap()));
    }
    if !body.is_empty() && !has_length {
        head += &format!("Content-Length: {}\r\n", body.len());
    }
    head += "\r\n";
    // The head is Latin-1, as in the harness.
    let mut raw: Vec<u8> = head.chars().map(|c| c as u8).collect();
    raw.extend(body);
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .set_read_timeout(Some(std::time::Duration::from_secs(30)))
        .unwrap();
    stream.write_all(&raw).unwrap();
    if case["eof"].as_bool() == Some(true) {
        stream.shutdown(std::net::Shutdown::Write).unwrap();
    }
    let mut answer = Vec::new();
    let _ = stream.read_to_end(&mut answer);
    String::from_utf8_lossy(&answer).into_owned()
}

/// The reason and headers of one answer, with Python's `normalize` exceptions:
/// no `Server` or `Date`, and no port in the cookie name. A length stays as sent.
fn head(home: &Home, port: u16, answer: &str) -> (String, Vec<(String, String)>) {
    let Some((head, _)) = answer
        .starts_with("HTTP/")
        .then(|| answer.split_once("\r\n\r\n"))
        .flatten()
    else {
        return (String::new(), Vec::new());
    };
    let mut lines = head.split("\r\n");
    let reason = lines.next().unwrap().splitn(3, ' ').nth(2).unwrap_or("");
    let headers = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.trim().to_lowercase(), value.trim()))
        .filter(|(name, _)| name != "server" && name != "date")
        .map(|(name, value)| {
            let cookie = format!("careerbrew-{port}=");
            let value = portable(home, &value.replace(&cookie, "careerbrew-<port>="));
            (name, value)
        })
        .collect();
    (reason.to_owned(), headers)
}

fn signed(method: &str, path: &str, body: &str) -> Value {
    json!({"method": method, "path": path, "body": body, "headers": [["Host", "127.0.0.1:{port}"], ["X-Careerbrew-Token", "{token}"]]})
}

fn portable(home: &Home, text: &str) -> String {
    text.replace(home.base.to_str().unwrap(), "<root>")
        .replace(repo().to_str().unwrap(), "<repo>")
        .replace(built().to_str().unwrap(), "<repo>")
}

/// Paths of this home, and the clock fields a test run takes on its own.
fn mask(home: &Home, text: &str) -> String {
    let text = portable(home, text);
    let started = regex::Regex::new(r#""started": ?"[^"]*""#).unwrap();
    let timed = regex::Regex::new(r#""(ms|slope)": ?-?[0-9][0-9.e+-]*"#).unwrap();
    let text = started.replace_all(&text, r#""started": "<started>""#);
    timed.replace_all(&text, r#""$1": 0"#).into_owned()
}

/// `pm.updated_at` is when this side saved the PM update, so two sides differ
/// across a minute (#2508).
fn mask_minute(answer: &mut Value) {
    if let Some(at) = answer.get_mut("pm").and_then(|pm| pm.get_mut("updated_at")) {
        if at.as_str().is_some_and(|at| !at.is_empty()) {
            *at = json!("<saved>");
        }
    }
    match answer {
        Value::Object(map) => map.values_mut().for_each(mask_minute),
        Value::Array(rows) => rows.iter_mut().for_each(mask_minute),
        _ => {}
    }
}

#[test]
fn the_saved_minute_is_masked_and_a_missing_one_still_differs() {
    let view = |updated_at: &str| json!({"log": {"pm": {"updated_at": updated_at}}});
    let masked = |updated_at: &str| {
        let mut answer = view(updated_at);
        mask_minute(&mut answer);
        answer
    };
    assert_ne!(view("10:59"), view("11:00"));
    assert_eq!(masked("10:59"), masked("11:00"));
    assert_ne!(masked(""), masked("11:00"));
}

const GOAL: &str = "queue:\n- id: loop\n  kind: interview\n  title: Practice the loop\n  date: '2026-11-30'\n  company: null\n  topics: []\n  minutes_per_day: 30\n";
const APPROVALS: &str = r#"[{"id": "ap1", "title": "Send the draft", "detail": "", "by": "agent", "at": "2026-11-20T08:00:00+00:00", "status": "pending", "note": ""}]"#;
const DECIDED: &str = r#"[{"id": "ap1", "title": "Send the draft", "detail": "", "by": "agent", "at": "2026-11-20T08:00:00+00:00", "status": "approved", "note": "", "decided_at": "2026-11-20T09:00:00+00:00"}]"#;
const DECK: &str = "cards:\n- id: c1\n  question: Why add jitter?\n  answer: Spread out.\n  topic: systems\n  weight: 1.0e-05\n  scale: 1.0e+16\n  source: {title: Notes, at: today}\n";
const CARD_STATE: &str = r#"{"c1": {"card_id": 1, "state": 2, "step": null, "stability": 12.0, "difficulty": 5.0, "due": "2026-11-20T09:00:00+00:00", "last_review": "2026-11-08T09:00:00+00:00"}}"#;
const STRATEGY: &str = r#"{"tiers": {"practice": [{"posting_id": "100", "company": "Example Widgets", "role": "Engineer", "url": "https://jobs.example.com/100", "fit": 1e-05}]}}"#;

fn record_files(kind: &str) -> Vec<(&'static str, String)> {
    match kind {
        "approve" => vec![("approvals.json", APPROVALS.into())],
        "card" => vec![
            ("tutor/decks/mine.yaml", DECK.into()),
            ("tutor/card-state.json", CARD_STATE.into()),
        ],
        "resume" => vec![("jobs/strategy.json", STRATEGY.into())],
        "failed-twice" => {
            let row = |hour: u8| {
                format!("{{\"exercise\": \"contains-duplicate\", \"at\": \"2026-11-19T0{hour}:00:00+00:00\", \"correct\": false, \"score\": 0.0, \"seconds\": 60}}\n")
            };
            vec![("tutor/exercise-attempts.jsonl", row(7) + &row(8))]
        }
        _ => Vec::new(),
    }
}

fn teach_home(files: &[(&str, String)]) -> Home {
    let home = seeded("teach-no-goal");
    put(&home.data, "goals.yaml", GOAL);
    // No cache warmer: its own events would mix into the step's events.
    put(
        &home.data,
        "settings.yaml",
        "timezone: UTC\nweb_cache_seconds: 0\n",
    );
    for (name, text) in files {
        put(&home.data, name, text);
    }
    let _ = std::fs::remove_file(home.data.join("logs/events.jsonl"));
    home
}

const TEACH_VIEW: &str = "import sys; from careerbrew import server; sys.stdout.write(server._encode(server.teach_view()).decode())";

/// A stored record keeps its key order, and a float keeps Python's text.
#[test]
fn the_teach_view_sends_the_recorded_python_bytes() {
    for kind in ["approve", "card", "resume"] {
        let home = teach_home(&record_files(kind));
        // Nothing to study, so the next step of "resume" is the chosen job.
        let none = home.base.join("none");
        std::fs::create_dir_all(&none).unwrap();
        let without = |cmd: &mut Command| {
            if kind == "resume" {
                cmd.env("CAREERBREW_EXERCISES", &none)
                    .env("CAREERBREW_PUBLIC_CARDS", &none);
            }
        };
        let want = oracle::answer(&format!("teach-bytes/{kind}"), json!([kind]), || {
            let mut cmd = Command::new(repo().join(".venv/bin/python"));
            cmd.args(["-B", "-c", TEACH_VIEW]);
            environment(&mut cmd, &home, "off");
            cmd.env("CAREERBREW_NATIVE", "off");
            without(&mut cmd);
            let out = cmd.output().unwrap();
            assert!(out.status.success(), "{kind}");
            json!(mask(&home, &String::from_utf8(out.stdout).unwrap()))
        });
        let server = native_with(&home, "off", without);
        let (status, body) = ask(server.1, &signed("GET", "/api/teach", ""));
        assert_eq!(status, 200, "{kind}: {body}");
        let body = mask(&home, &body);
        assert!(body.contains(&format!("\"kind\": \"{kind}\"")), "{body}");
        assert_eq!(json!(body), want, "{kind}");
    }
}

const DONE_FILES: &[&str] = &[
    "approvals.json",
    "teach/steps.jsonl",
    "teach/state.json",
    "teach/explanations.jsonl",
    "tutor/decks/mine.yaml",
    "tutor/decks/mistakes.yaml",
    "tutor/mistakes.jsonl",
    "tutor/exercise-attempts.jsonl",
    "jobs/applications.jsonl",
];

fn done_files(home: &Home) -> Value {
    let found: BTreeMap<&str, String> = DONE_FILES
        .iter()
        .filter_map(|name| {
            let text = std::fs::read_to_string(home.data.join(name)).ok()?;
            Some((*name, mask(home, &text)))
        })
        .collect();
    json!(found)
}

/// The event rows without their clock fields: the `web.*` rows, or the others.
fn events(home: &Home, web: bool) -> Vec<Value> {
    let text = std::fs::read_to_string(home.data.join("logs/events.jsonl")).unwrap_or_default();
    text.lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter(|row| row["event"].as_str().unwrap().starts_with("web.") == web)
        .map(|mut row| {
            let map = row.as_object_mut().unwrap();
            map.remove("ts");
            map.remove("ms");
            row
        })
        .collect()
}

/// A process under `strace`: the replay that proves no Python starts.
fn traced() -> bool {
    std::fs::read_to_string("/proc/self/status").is_ok_and(|status| {
        status
            .lines()
            .any(|line| line.starts_with("TracerPid:") && !line.ends_with("\t0"))
    })
}

const COMPLETE: &str = "import json, sys; from careerbrew import server; sys.stdout.write(server._encode(server.post('/api/teach/complete', json.loads(sys.argv[1]))).decode())";

/// One step finished in two equal homes, one by Python and one by Rust.
#[test]
fn each_finished_teach_step_answers_and_writes_as_python() {
    let duplicate = |answer: &str| json!({"code": format!("def contains_duplicate(nums):\n    return {answer}\n")});
    let exercise =
        json!({"kind": "exercise", "exercise": {"id": "contains-duplicate", "hints": []}});
    let card = |kind: &str| json!({"kind": kind, "card": {"id": "c1"}});
    let resume = json!({"kind": "resume", "tier": "practice", "job": {"company": "Example Widgets", "posting_id": "100"}});
    let lesson = json!({"kind": "lesson", "pattern": "hashing"});
    let done: Vec<(&str, Value, Value, &str)> = vec![
        ("card", card("card"), json!({"rating": "good"}), "card"),
        (
            "validate-drop",
            card("validate"),
            json!({"decision": "drop"}),
            "card",
        ),
        (
            "validate-fix",
            card("validate"),
            json!({"decision": "fix", "answer": "Spread the load."}),
            "card",
        ),
        (
            "resume-skip",
            resume.clone(),
            json!({"sent": false}),
            "resume",
        ),
        ("goal", json!({"kind": "goal"}), json!({}), ""),
        ("done", json!({"kind": "done"}), json!({}), ""),
        (
            "lesson-separators",
            lesson.clone(),
            json!({"confirmed": true, "explanation": "one\u{1c}two\u{1f} three"}),
            "",
        ),
        (
            "exercise-raises",
            exercise.clone(),
            json!({"code": "def contains_duplicate(nums):\n    raise RuntimeError('no')\n"}),
            "",
        ),
        (
            "exercise-third-fail",
            exercise.clone(),
            duplicate("False"),
            "failed-twice",
        ),
        (
            "mistake",
            json!({"kind": "mistake", "mistake": {"at": "2026-11-19T08:00:00+00:00", "tip": "Check the empty list."}}),
            json!({}),
            "",
        ),
        (
            "lesson",
            lesson.clone(),
            json!({"confirmed": true, "explanation": "  A set   answers membership fast.  "}),
            "",
        ),
        ("lesson-not-yet", lesson, json!({"confirmed": false}), ""),
        (
            "approve",
            json!({"kind": "approve", "approval": {"id": "ap1"}}),
            json!({"decision": "approved", "note": " Go. "}),
            "approve",
        ),
        (
            "validate",
            json!({"kind": "validate", "card": {"id": "c1", "mode": "new"}}),
            json!({"decision": "keep"}),
            "card",
        ),
        ("resume", resume, json!({"sent": true}), "resume"),
        ("exercise-fail", exercise.clone(), duplicate("False"), ""),
        (
            "exercise-pass",
            exercise,
            duplicate("len(set(nums)) != len(nums)"),
            "",
        ),
    ];
    for (name, step, result, files) in done {
        let body = json!({"step": step, "result": result}).to_string();
        let want = oracle::answer(&format!("teach-done/{name}"), json!([name, body]), || {
            let home = teach_home(&record_files(files));
            let answer = python(&home, "on", COMPLETE, &[&body]);
            json!({"answer": mask(&home, &answer), "files": done_files(&home), "events": events(&home, false)})
        });
        // The grader of a solution is Python: the traced replay forbids it, and only
        // a share has it, so this question also keeps the suite in the shares.
        if name.starts_with("exercise") && (traced() || !repo().join(".venv/bin/python").is_file())
        {
            continue;
        }
        let home = teach_home(&record_files(files));
        let before = done_files(&home);
        let server = native(&home, "on");
        let (status, answer) = ask(server.1, &signed("POST", "/api/teach/complete", &body));
        drop(server);
        // Intentional difference (#1454). Only the due card and pending
        // approval are current. The other recordings submit a different
        // item or jump ahead of the "arrays and hashing" lesson.
        if !matches!(name, "card" | "approve") {
            assert_eq!(status, 400, "{name}: {answer}");
            assert!(answer.contains("current step"), "{name}: {answer}");
            assert_eq!(done_files(&home), before, "{name}");
            continue;
        }
        assert_eq!(status, 200, "{name}: {answer}");
        assert_eq!(json!(mask(&home, &answer)), want["answer"], "{name}");
        assert_eq!(done_files(&home), want["files"], "{name}");
        // `server.post` is below the handler that writes the `web.*` rows; the
        // server's warmer adds its own.
        let others: Vec<Value> = events(&home, false);
        assert_eq!(json!(others), want["events"], "{name}");
        let posted: Vec<Value> = events(&home, true)
            .into_iter()
            .filter(|row| row["event"] != "web.warm")
            .collect();
        assert_eq!(posted.len(), 1, "{name}: {posted:?}");
        assert_eq!(posted[0]["status"], "ok", "{name}");
    }
}

/// Keep the old oracle inputs. Submit the actual offered step to Rust
/// so each refusal reaches the drill or approval check.
#[test]
fn a_refused_teach_step_says_what_python_says_and_writes_nothing() {
    let refused = [
        (
            "drill-blank",
            json!({"kind": "drill", "drill": {"id": "any", "criteria": []}}),
            json!({"answer": "   ", "met": []}),
            Vec::new(),
        ),
        (
            "approve-decided",
            json!({"kind": "approve", "approval": {"id": "ap1"}}),
            json!({"decision": "approved"}),
            vec![("approvals.json", DECIDED.to_owned())],
        ),
    ];
    let code = "import json, sys; from careerbrew import server\ntry:\n    server.post('/api/teach/complete', json.loads(sys.argv[1]))\nexcept ValueError as error:\n    print(error)";
    for (name, step, result, files) in refused {
        let body = json!({"step": step, "result": result}).to_string();
        let want = oracle::answer(
            &format!("teach-refused/{name}"),
            json!([name, body]),
            || {
                let home = seeded("teach-no-goal");
                for (file, text) in &files {
                    put(&home.data, file, text);
                }
                json!(python(&home, "off", code, &[&body]).trim_end())
            },
        );
        let home = teach_home(&[]);
        if name == "drill-blank" {
            put(
                &home.data,
                "goals.yaml",
                &GOAL.replace("minutes_per_day: 30", "minutes_per_day: 60"),
            );
            put(
                &home.data,
                "out/reports/job-switch-2026-11-16.json",
                r#"{"version":1,"weeks":[{"date":"2026-11-16","main":"drill ai-sd-evals-1"}]}"#,
            );
            put(&home.data, "teach/steps.jsonl",
                "{\"kind\":\"exercise\",\"outcome\":\"pass\",\"ref\":\"x\",\"at\":\"2026-11-20T09:00:00Z\",\"seconds\":60}\n");
        } else {
            put(&home.data, "approvals.json", APPROVALS);
        }
        let server = native(&home, "off");
        let (status, view) = ask(server.1, &signed("GET", "/api/teach", ""));
        assert_eq!(status, 200, "{view}");
        let mut offered = serde_json::from_str::<Value>(&view).unwrap()["step"].clone();
        assert_eq!(offered["kind"], step["kind"], "{view}");
        if name == "approve-decided" {
            // Opened at 08:30, decided in another tab at 09:00, submitted at 10:00.
            offered["started"] = json!((chrono::Utc::now() - chrono::Duration::minutes(90))
                .to_rfc3339_opts(chrono::SecondsFormat::Secs, false));
            put(&home.data, "approvals.json", DECIDED);
        }
        let before = done_files(&home);
        let body = json!({"step":offered, "result":result}).to_string();
        let (status, answer) = ask(server.1, &signed("POST", "/api/teach/complete", &body));
        assert_eq!(status, 400, "{name}: {answer}");
        let answer: Value = serde_json::from_str(&answer).unwrap();
        let said = answer["error"].as_str().unwrap();
        let want = want.as_str().unwrap();
        assert!(!want.is_empty() && said.ends_with(want), "{said} / {want}");
        assert_eq!(done_files(&home), before, "{name}");
    }
}

/// Intentional difference (#784): 2 of 5 sourced companies use team matching,
/// so it left the typical order and the default loop. A list holds step ids or
/// step objects.
fn without_team_match(steps: &mut Value) {
    let steps = steps.as_array_mut().expect("a list of steps");
    let before = steps.len();
    steps.retain(|step| step != "team-match" && step["id"] != "team-match");
    assert_eq!(
        steps.len() + 1,
        before,
        "the recorded list held team matching"
    );
}

/// The routes the front once forwarded: each answers as the Python handler.
#[test]
fn the_once_forwarded_routes_answer_as_the_python_handler() {
    let fixture = cases();
    let mut wrong = Vec::new();
    for case in fixture["cases"].as_array().unwrap() {
        // The pinned replay holds the recorded `native` cases. The `python`
        // and `native-live` cases are only here.
        if case["owner"] == "native" {
            continue;
        }
        let id = case["id"].as_str().unwrap();
        // Left out on purpose: a file damaged by hand, which Python answers
        // with a 500 and the native server names and refuses.
        if id == "standup-damaged" {
            continue;
        }
        let answered = |home: &Home, port: u16| {
            let answer = exchange(port, case);
            let (reason, mut headers) = head(home, port, &answer);
            // Python's two header exceptions: the warmer of the two servers
            // runs on its own.
            if id == "live-ping" {
                headers.retain(|(name, _)| name != "content-length");
            }
            if id == "feed-asks-empty" || id == "feed-asks-limit" {
                let cache = headers
                    .iter()
                    .find(|(name, _)| name == "x-careerbrew-cache");
                let cache = cache.map(|(_, value)| value.as_str());
                assert!(matches!(cache, Some("hit" | "miss")), "{id}: {headers:?}");
                headers.retain(|(name, _)| name != "x-careerbrew-cache");
            }
            let (status, body) = match answer.split_once("\r\n\r\n") {
                Some((first, body)) if answer.starts_with("HTTP/") => {
                    let status = first.split(' ').nth(1).unwrap();
                    (status.parse().unwrap(), body)
                }
                _ => (0_u16, answer.as_str()),
            };
            let body = mask(home, body);
            let mut body: Value = serde_json::from_str(&body).unwrap_or(Value::String(body));
            mask_minute(&mut body);
            // The warmer's progress is a race between two servers.
            if id == "live-ping" {
                if let Some(body) = body.as_object_mut() {
                    body.remove("warm");
                }
            }
            let after: BTreeMap<&str, Option<String>> = case["after"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|name| {
                    let name = name.as_str().unwrap();
                    let text = std::fs::read_to_string(home.data.join(name)).ok();
                    (name, text.map(|text| mask(home, &text)))
                })
                .collect();
            json!({"status": status, "reason": reason, "headers": headers, "body": body, "after": after})
        };
        let want = oracle::answer(&format!("forwarded/{id}"), case.clone(), || {
            let home = seeded(id);
            let server = python_server(&home);
            answered(&home, server.1)
        });
        let home = seeded(id);
        let server = native(&home, "off");
        let got = answered(&home, server.1);
        let mut want = want;
        if id == "goals-interview-unknown-company" {
            without_team_match(&mut want["body"]["focus"]["loop"]);
            // The median cap also removes the take-home (13 more bytes).
            let steps = want["body"]["focus"]["loop"].as_array_mut().unwrap();
            assert_eq!(steps.remove(3), "take-home");
            assert_eq!(want["headers"][1][1], "1224", "{id}");
            want["headers"][1][1] = "1197".into();
        }
        if case["method"] == "GET" && case["path"] == "/api/goals" {
            // Intentional difference #3203: one extra field and its wire length.
            want["body"]["today"] = json!("2026-11-20");
            let length: usize = want["headers"][1][1].as_str().unwrap().parse().unwrap();
            want["headers"][1][1] = (length + r#", "today": "2026-11-20""#.len())
                .to_string()
                .into();
        }
        if got != want {
            wrong.push(format!("{id}: native {got} python {want}"));
        }
    }
    // The other methods Python has no handler for.
    for method in ["DELETE", "OPTIONS", "HEAD"] {
        let case = signed(method, "/api/checks", "");
        let answered = |home: &Home, port: u16| {
            let answer = exchange(port, &case);
            let (reason, headers) = head(home, port, &answer);
            let status = answer.split(' ').nth(1);
            let body = answer.split_once("\r\n\r\n").map(|(_, body)| body);
            json!({"status": status, "reason": reason, "headers": headers, "body": body})
        };
        let want = oracle::answer(&format!("method/{method}"), case.clone(), || {
            let home = seeded("forward-put");
            let server = python_server(&home);
            answered(&home, server.1)
        });
        let home = seeded("forward-put");
        let server = native(&home, "off");
        let got = answered(&home, server.1);
        if got != want {
            wrong.push(format!("{method}: native {got} python {want}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The status and the exact body text of each request, with the paths of this
/// home replaced.
fn wires(home: &Home, port: u16, asked: &[Asked]) -> Vec<Value> {
    asked
        .iter()
        .map(|(method, path, body)| {
            let (status, text) = ask(port, &signed(method, path, body));
            json!({"status": status, "body": portable(home, &text)})
        })
        .collect()
}

/// Every file under `work/`, the nested ones too.
fn work_tree(home: &Home) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut folders = vec![home.data.join("work")];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).into_iter().flatten() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else {
                let bytes = std::fs::read(&path).unwrap();
                found.insert(path, bytes);
            }
        }
    }
    found
}

/// Method, path and body.
type Asked<'a> = (&'a str, &'a str, &'a str);

/// One home and what is asked of it.
struct Wire<'a> {
    name: &'a str,
    case: &'a str,
    now: &'a str,
    files: Vec<(&'a str, String)>,
    asked: &'a [Asked<'a>],
}

const PLUGIN: &str = "name: demo-co\nversion: 1.0.0\nprovides: {}\nsensitive_terms: terms.txt\n";

fn wire_home(row: &Wire, native_side: bool) -> Home {
    let home = seeded(row.case);
    for (file, text) in &row.files {
        put(&home.data, file, text);
    }
    // No cache warmer: it writes in work/ and day/ on its own.
    let path = home.data.join("settings.yaml");
    let saved = std::fs::read_to_string(&path).unwrap_or_default();
    let off = match serde_json::from_str::<Value>(&saved) {
        Ok(mut settings) => {
            settings["web_cache_seconds"] = json!(0);
            settings.to_string()
        }
        Err(_) => format!("{saved}web_cache_seconds: 0\n"),
    };
    put(&home.data, "settings.yaml", &off);
    // These clocks are before the saved update of the case, so it moves back.
    if matches!(
        row.name,
        "standup-fraction" | "standup-whole" | "standup-local-date"
    ) {
        let saved = home.data.join("work/standup.json");
        let text = std::fs::read_to_string(&saved).unwrap();
        let early = text.replace("2026-11-20T09:30:00+00:00", "2026-11-20T02:00:00+00:00");
        std::fs::write(saved, early).unwrap();
    }
    if row.name == "standup-plugin" {
        let plugin = home.base.join("demo-plugin");
        put(&plugin, "careerbrew-plugin.yaml", PLUGIN);
        put(&plugin, "terms.txt", "billing\n");
        let path = plugin.to_str().unwrap();
        if native_side {
            let mut cmd = Command::new(BIN);
            cmd.args(["plugin", "add", path]);
            environment(&mut cmd, &home, "off");
            cmd.env("CAREERBREW_NATIVE_PYTHON", "/nonexistent/python")
                .env("CAREERBREW_NATIVE_REPO", built());
            let out = cmd.output().unwrap();
            let said = String::from_utf8_lossy(&out.stderr);
            assert!(out.status.success(), "{said}");
        } else {
            let code = "import sys; from careerbrew import plugins; plugins.add(sys.argv[1])";
            python(&home, "off", code, &[path]);
        }
    }
    home
}

/// Python compares the standup and drill answers byte for byte or key by key.
/// Equal bytes hold both.
#[test]
fn the_standup_and_drill_bytes_are_the_python_bytes() {
    let standup: &[Asked] = &[("GET", "/api/standup", "")];
    let typed = r#"{"item": "arrays-two-pointers-1", "text": "I assume the array is sorted. Two pointers beat brute force."}"#;
    let drill: &[Asked] = &[
        ("GET", "/api/drill", ""),
        ("POST", "/api/drill/voice", typed),
    ];
    let row = |name, case, now, files, asked| Wire {
        name,
        case,
        now,
        files,
        asked,
    };
    let terms = |text: &str| vec![("sensitive-terms.txt", text.to_owned())];
    let new_york = "timezone: America/New_York\nstandup_days: [6]\n";
    let mut rows = vec![
        row(
            "drill-planted",
            "drill-new",
            NOW,
            terms("sorted\npointers\n"),
            drill,
        ),
        row(
            "standup-notes",
            "standup-notes",
            NOW,
            terms("search\n"),
            standup,
        ),
        row(
            "standup-proofs",
            "standup-proofs",
            NOW,
            terms("search\n"),
            standup,
        ),
        row("standup-plugin", "standup-rows", NOW, Vec::new(), standup),
        row(
            "standup-clock-change",
            "standup-rows",
            "2026-11-02T18:00:00+00:00",
            vec![("settings.yaml", new_york.to_owned())],
            standup,
        ),
    ];
    for (name, now, zone) in [
        (
            "standup-fraction",
            "2026-11-20T10:00:00.123456+00:00",
            "UTC",
        ),
        ("standup-whole", "2026-11-20T10:00:00.000000+00:00", "UTC"),
        (
            "standup-local-date",
            "2026-11-20T02:30:00+00:00",
            "America/New_York",
        ),
    ] {
        let action = json!({"id": "at-the-end", "kind": "commit", "title": "SRCH-12 rank results", "at": now, "url": "", "repo": "acme/search"});
        let files = vec![
            ("settings.yaml", format!("timezone: {zone}\n")),
            ("work/evidence.jsonl", format!("{action}\n")),
        ];
        rows.push(row(name, "standup-rows", now, files, standup));
    }
    let mut wrong = Vec::new();
    for row in rows {
        let name = row.name;
        let inputs = json!([name, row.case, row.now, row.files, row.asked]);
        let want = oracle::answer(&format!("wire/{name}"), inputs, || {
            let home = wire_home(&row, false);
            let server = python_server_at(&home, row.now);
            json!(wires(&home, server.1, row.asked))
        });
        let home = wire_home(&row, true);
        let server = native_with(&home, "off", |cmd| {
            cmd.env("CAREERBREW_NOW", row.now);
        });
        let before = work_tree(&home);
        let got = wires(&home, server.1, row.asked);
        if name == "standup-clock-change" {
            assert_eq!(work_tree(&home), before, "{name}");
        }
        assert!(
            got.iter().all(|answer| answer["status"] == 200),
            "{name}: {got:?}"
        );
        let got = json!(got);
        if got != want {
            wrong.push(format!("{name}: native {got} python {want}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

const TEAM_GETS: &[&str] = &[
    "/api/checks",
    "/api/overview",
    "/api/today",
    "/api/week",
    "/api/daylog",
    "/api/daylog/2026-11-20",
    "/api/inbox",
    "/api/jobs",
    "/api/jobs/search",
    "/api/jobs/profession",
    "/api/interviews",
    "/api/interviews/example",
    "/api/work",
    "/api/work/projects",
    "/api/standup",
    "/api/priority",
    "/api/focus",
    "/api/focus/now",
    "/api/focus/today",
    "/api/focus/week",
    "/api/focus/month",
    "/api/focus/quarter",
    "/api/focus/year",
    "/api/focus/company",
    "/api/focus/tomorrow",
    "/api/focus/stale",
    "/api/promises",
    "/api/agents",
    "/api/feed/asks",
    "/api/feed/health",
    "/api/notifications",
    "/api/checklist",
    "/api/review",
    "/api/reports",
    "/api/reports/no-such-report",
    "/api/time-saved",
    "/api/config",
    "/api/actions",
    "/api/setup",
    "/api/cards",
    "/api/library",
    "/api/library/no-such-page",
    "/api/teach",
    "/api/teach/improvements",
    "/api/drill",
    "/api/goals",
    "/api/growth",
    "/api/mistakes",
    "/api/exercises",
    "/api/indie",
];

const TEAM_WRITES: &[&str] = &[
    "tutor/readiness.jsonl",
    "goals.yaml",
    "day/plan-2026-11-20.json",
];

fn team_home() -> Home {
    let home = empty_home();
    let defaults = json!({
        "work_start": "08:00", "work_end": "11:30", "work_wrap_minutes": 45,
        "feed_ask_overdue_hours": 2, "target_level": "staff", "ladder": "demo-eng",
        "pm_report_title": "Team update", "notify_min_priority": 2,
        "standup_time": "08:30", "standup_days": [0, 2, 4], "standup_minutes": 20,
        "standup_proof_minutes": 5, "standup_window": "since-last",
        "standup_me": ["sam"], "standup_tz": "Europe/Paris",
    });
    let asks: String = [(1, "alpha task question"), (2, "beta question")]
        .iter()
        .map(|(n, title)| {
            json!({"id": format!("slack:{n}"), "source": "slack", "kind": "dm", "at": "2026-11-19T09:00:00+00:00", "title": title, "actor": "sam", "to_me": true, "triage": "act", "personal": false}).to_string() + "\n"
        })
        .collect();
    // The built-in ladder with one competency renamed, so a view that skips the
    // team `ladder` differs.
    let ladder = include_str!("../../../knowledge/ladders/generic-swe.yaml")
        .replace("id: generic-swe", "id: demo-eng")
        .replace("- id: delivery", "- id: shipping");
    for (name, text) in [
        // No cache warmer: it can write the day plan after the accept.
        (
            "settings.yaml",
            "selected_team: team-a\nweb_cache_seconds: 0\n".to_owned(),
        ),
        (
            "plugins.lock.json",
            r#"{"plugins": {"demo": {"name": "demo", "version": "1", "origin": "plugin:demo", "exec_allowed": false}}}"#.to_owned(),
        ),
        (
            "plugins/demo/careerbrew-plugin.yaml",
            format!("name: demo\nversion: '1'\nteam_settings: teams.yaml\nsettings_defaults: {defaults}\n"),
        ),
        (
            "plugins/demo/teams.yaml",
            "team-a: {project_priority: ['beta', 'alpha'], work_days: [0, 1, 2, 3, 4, 5]}\n".to_owned(),
        ),
        ("ladders/demo-eng.yaml", ladder),
        (
            "work/tasks.yaml",
            "tasks:\n- id: t001\n  status: open\n  title: alpha task\n- id: t002\n  status: open\n  title: beta fix\n".to_owned(),
        ),
        ("work/feed/events.jsonl", asks),
    ] {
        put(&home.data, name, &text);
    }
    home
}

fn answered(home: &Home, port: u16, request: &Value) -> Value {
    let (status, body) = ask(port, request);
    let body = portable(home, &body);
    let mut body: Value = serde_json::from_str(&body).unwrap_or(Value::String(body));
    // The wall clock of the request.
    if request["path"] == "/api/teach" {
        if let Some(step) = body["step"].as_object_mut() {
            step.remove("started");
        }
    }
    mask_minute(&mut body);
    json!({"status": status, "body": body})
}

/// Options that only the native program has, by command: an intentional
/// difference of the named issue.
const NEW_OPTIONS: &[(&str, &[&str])] = &[
    ("sync.export", &["scores"]), // #3170
    ("sync.import", &["scores"]),
    ("day.accept-all", &["review"]), // #3202
    ("day.dismiss-all", &["review"]),
    ("day.handoff", &["skill"]), // #1205
    ("day.send", &["sources"]),  // #103
    ("day.loop", &["archived"]), // #145
    (
        "day.start",
        &["loaded_stamp", "go_on", "go_back", "take_next_version"],
    ), // #3166
    ("day.update", &["skip", "goal", "goal_line"]), // #1, #2
    (
        "work.project.set",
        &["focus", "window_before", "window_days", "goal"],
    ), // #20, #2
    ("work.project.source", &["crucial", "changed_at"]), // #33
    ("work.promise.add", &["ask"]), // #119
    ("day.question.add", &["urgent"]), // #3160
    ("work.session.open", &["always_on"]), // #144
];

/// Commands that only the native program has.
const NEW_COMMANDS: &[&str] = &[
    "study.next",
    "study.answer",
    "study.stats",
    "day.budget",
    "day.question.due",
    "jobs.levels-sign-in",
    "work.measure",
    // Intentional difference #3160: omit the native-only brief and start rows from replay.
    "work.brief",
    "work.start",
    "work.chat",
    "board.add",
    "board.next",
    "work.rank",
    "work.label",
    "work.teacher",
];

/// The rows without the new commands, the new options and the judge help of
/// issue #223.
fn without_the_new_options(answer: &mut Value) {
    let rows = answer["body"]["actions"].as_array_mut().unwrap();
    rows.retain(|row| !NEW_COMMANDS.iter().any(|new| row["name"] == *new));
    for row in rows {
        let name = row["name"].clone();
        for (_, new) in NEW_OPTIONS.iter().filter(|(own, _)| name == *own) {
            let args = row["args"].as_array_mut().unwrap();
            args.retain(|arg| !new.iter().any(|option| arg["name"] == *option));
        }
        if !row["name"].as_str().unwrap().starts_with("draft.") {
            continue;
        }
        if row["name"] == "draft.judge" {
            let row = row.as_object_mut().unwrap();
            row.remove("help");
            row.remove("agent_note");
        }
        row["args"].as_array_mut().unwrap().retain(|arg| {
            !["scores", "rewrite", "yes"]
                .iter()
                .any(|new| arg["name"] == *new)
        });
    }
}

#[test]
fn a_team_home_view_answers_as_python() {
    let want = oracle::answer("team/views", json!(TEAM_GETS), || {
        let home = team_home();
        let server = python_server(&home);
        let rows: BTreeMap<&str, Value> = TEAM_GETS
            .iter()
            .map(|path| (*path, answered(&home, server.1, &signed("GET", path, ""))))
            .collect();
        json!(rows)
    });
    let home = team_home();
    let server = native(&home, "off");
    let mut wrong = Vec::new();
    for path in TEAM_GETS {
        let mut got = answered(&home, server.1, &signed("GET", path, ""));
        if *path == "/api/config" {
            got = serde_json::from_str(&common::before_work_parts(&got.to_string())).unwrap();
        }
        if *path == "/api/actions" {
            // Intentional difference #27. The current confirmation covers stale headers.
            // #1 intentional difference: the note names `day update --skip`.
            // Intentional difference #3166: the native day.start consent note and options.
            let text = common::before_loaded_stamp(&common::recorded_repair_help(&got.to_string()))
                .replace(
                    "; a step left out on purpose takes --skip with the reason",
                    "",
                );
            got = serde_json::from_str(&text).unwrap();
        }
        // Intentional difference #1562. The untagged task matches quality.
        let mut expected = want[*path].clone();
        if *path == "/api/jobs/search" {
            // Intentional difference #3343: no stage has a sample in this home.
            let pipeline = &mut expected["body"]["pipeline"];
            assert_eq!(pipeline["funnel"]["applied"], 0);
            for key in ["applied-to-screen", "screen-to-onsite", "onsite-to-offer"] {
                assert_eq!(pipeline["rates"][key], 0.0);
                pipeline["rates"][key] = Value::Null;
            }
        }
        if *path == "/api/goals" {
            // Intentional difference #3203: the date picker uses the server day.
            expected["body"]["today"] = json!("2026-11-20");
        }
        if path.starts_with("/api/focus") {
            expected = serde_json::from_str(&expected.to_string().replace(
                "promotion bonus 2 for ) / sqrt(1h)",
                "promotion bonus 2 for quality) / sqrt(1h)",
            ))
            .unwrap();
        }
        if *path == "/api/interviews" {
            without_team_match(&mut expected["body"]["patterns"]["typical_order"]);
        }
        if *path == "/api/interviews/example" {
            without_team_match(&mut expected["body"]["loop"]);
            let assignment = expected["body"]["loop"].as_array_mut().unwrap().remove(3);
            assert_eq!(assignment["id"], "take-home");
            got = serde_json::from_str(&interview_text::recorded(&got.to_string())).unwrap();
            // Only these two rounds cited the removed sources.
            let sources = expected["body"]["source_list"].as_object_mut().unwrap();
            for id in assignment["sources"].as_array().unwrap() {
                assert!(sources.remove(id.as_str().unwrap()).is_some());
            }
            let dropped = sources.remove("techinterviewhandbook-tech-interview-han-2");
            assert!(dropped.is_some(), "the recorded list held the source");
        }
        // Intentional differences: the draft judge (#223) and new options.
        if *path == "/api/actions" {
            without_the_new_options(&mut got);
            without_the_new_options(&mut expected);
        }
        if got != expected {
            wrong.push(format!("{path}: native {got} python {}", want[*path]));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn a_team_home_action_answers_and_saves_as_python() {
    let drill = json!({"item": "arrays-two-pointers-1", "confirm": true, "met": ["clarify", "approach", "correct", "complexity"], "source": "typed", "seconds": 90});
    let posts = [
        signed("POST", "/api/drill/voice", &drill.to_string()),
        signed("POST", "/api/notifications/n1/accept", "{}"),
    ];
    let home_with_proposals = || {
        let home = team_home();
        let inbox = json!({"items": [{"id": "goal-1", "type": "proposal", "kind": "goal", "status": "open", "text": "synthetic goal", "why": "synthetic why", "created_at": "2026-11-19T09:00:00+00:00", "data": {"kind": "promotion", "title": "Close the synthetic gap", "date": "2027-02-01", "minutes_per_day": 30}}]});
        let notice = json!({"popups": [], "items": [{"id": "n1", "kind": "suggestion", "sub": "goal", "item": "goal-1", "key": "inbox:goal-1", "status": "new", "priority": 3, "priority_why": "synthetic", "why": "synthetic why", "headline": "synthetic goal", "next": "synthetic next", "source": "inbox", "at": "2026-11-19T09:00:00+00:00", "count": 1, "refs": [], "popup": "sent", "popup_id": "p1", "resolved": null, "snooze_until": null}]});
        put(&home.data, "day/inbox.json", &inbox.to_string());
        put(&home.data, "day/notifications.json", &notice.to_string());
        home
    };
    let saved = |home: &Home| {
        let rows: BTreeMap<&str, String> = TEAM_WRITES
            .iter()
            .map(|name| {
                let text = std::fs::read_to_string(home.data.join(name)).unwrap_or_default();
                (*name, mask(home, &text))
            })
            .collect();
        json!(rows)
    };
    let run = |home: &Home, port: u16| -> Value {
        let answers: Vec<Value> = posts
            .iter()
            .map(|post| answered(home, port, post))
            .collect();
        json!({"answers": answers, "saved": saved(home)})
    };
    let want = oracle::answer("team/actions", json!(posts), || {
        let home = home_with_proposals();
        let server = python_server(&home);
        run(&home, server.1)
    });
    let home = home_with_proposals();
    let server = native(&home, "off");
    let got = run(&home, server.1);
    drop(server);
    assert_eq!(got["answers"], want["answers"]);
    let parsed = |name: &str, side: &Value| -> Value {
        let text = side["saved"][name].as_str().unwrap().to_owned();
        assert!(!text.is_empty(), "{name}");
        if name.ends_with(".jsonl") {
            text.lines()
                .map(|line| serde_json::from_str::<Value>(line).unwrap())
                .collect()
        } else if name.ends_with(".json") {
            serde_json::from_str(&text).unwrap()
        } else {
            json!(text)
        }
    };
    for name in TEAM_WRITES {
        assert_eq!(parsed(name, &got), parsed(name, &want), "{name}");
    }
    // The team work hours decide the replanned day.
    let plan = parsed("day/plan-2026-11-20.json", &got);
    let schedule = plan["schedule"].as_array().unwrap();
    assert!(!schedule.is_empty(), "{plan}");
    for entry in schedule {
        assert!(
            &entry["end"].as_str().unwrap()[11..16] <= "11:30",
            "{entry}"
        );
    }
}

/// Hand-written values the card and drill views once forwarded (#2905).
#[test]
fn card_and_drill_views_read_hand_written_values_as_python() {
    const DECK: &str = "cards:\n- {id: d-1, question: q1, answer: a, topic: heaps}\n- {id: d-2, question: q2, answer: a, topic: heaps}\n";
    const NUMBERED: &str = "cards:\n- {id: 1, question: q1, answer: a, topic: heaps}\n";
    const MAPPED: &str = "items:\n- id: arrays-two-pointers-1\n  topic: data structures\n  round: coding\n  rubric: coding\n  prompt: A synthetic prompt\n  notes: {zeta: 1, alpha: [b, {d: 2, c: 3}]}\n  last: yes\n";
    let rows: [(&str, &str, &str, &str, &str); 4] = [
        (
            "limit-as-text",
            "/api/cards",
            "tutor/decks/mine.yaml",
            DECK,
            "cards_new_per_day: \"1\"\n",
        ),
        (
            "number-card-id",
            "/api/cards",
            "tutor/decks/mine.yaml",
            NUMBERED,
            "",
        ),
        (
            "item-with-a-map",
            "/api/drill",
            "tutor/gap-items.yaml",
            MAPPED,
            "",
        ),
        (
            "editor-lock-link",
            "/api/cards",
            "tutor/decks/mine.yaml",
            DECK,
            "",
        ),
    ];
    let mut wrong = Vec::new();
    for (name, path, file, text, setting) in rows {
        let home = || {
            let home = empty_home();
            // No cache warmer: it runs on its own in each server.
            let settings = format!("timezone: UTC\nweb_cache_seconds: 0\n{setting}");
            put(&home.data, "settings.yaml", &settings);
            put(&home.data, file, text);
            if name == "editor-lock-link" {
                let lock = home.data.join("tutor/decks/.#mine.yaml");
                std::os::unix::fs::symlink("writer@host.123:1700000000", lock).unwrap();
            }
            home
        };
        let case = signed("GET", path, "");
        let answered = |home: &Home, port: u16| {
            let (status, body) = ask(port, &case);
            json!({"status": status, "body": mask(home, &body)})
        };
        let inputs = json!([name, path, file, text, setting]);
        let want = oracle::answer(&format!("views/{name}"), inputs, || {
            let home = home();
            let server = python_server(&home);
            answered(&home, server.1)
        });
        let home = home();
        let server = native(&home, "off");
        let got = answered(&home, server.1);
        assert_eq!(want["status"], 200, "{name}: {want}");
        if got != want {
            wrong.push(format!("{name}: native {got} python {want}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
