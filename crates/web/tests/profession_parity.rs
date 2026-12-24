//! Replay synthetic HTTP responses recorded by tests/oracles/record_profession.py.

use base64::Engine;
use careerbrew_vault::transfer::Context;
use careerbrew_web::http::Request;
use careerbrew_web::server::{self, Outcome, Owner, State};
use serde_json::{json, Value};
use std::fs;
#[cfg(target_os = "linux")]
use std::io::{BufRead, BufReader};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
#[cfg(target_os = "linux")]
use std::process::{Command, Stdio};
use std::sync::Mutex;

const ROUTE: &str = "/api/jobs/profession";
const PORT: u16 = 4173;
const TOKEN: &str = "synthetic-token";

static ENV: Mutex<()> = Mutex::new(());

fn send(front: &State, method: &str, body: Option<&Value>) -> Outcome {
    let body = body.map(Value::to_string).unwrap_or_default();
    let request = Request {
        method: method.into(),
        target: ROUTE.into(),
        headers: vec![
            ("Host".into(), format!("localhost:{PORT}")),
            ("X-Careerbrew-Token".into(), TOKEN.into()),
            ("Content-Length".into(), body.len().to_string()),
        ],
        http09: false,
    };
    front.handle(&request, body.as_bytes())
}

fn ask(front: &State, method: &str, body: Option<&Value>) -> (u16, String) {
    match send(front, method, body) {
        Outcome::Answer(reply) => (reply.status, String::from_utf8(reply.body).unwrap()),
        Outcome::Forward(step) => panic!("{method} forwarded to {step}"),
    }
}

fn write(root: &Path, name: &str, text: &str) {
    let path = root.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn python() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.venv/bin/python")
}

fn fixture() -> (tempfile::TempDir, PathBuf, Context, State, Value) {
    let packet: Value =
        serde_json::from_str(include_str!("fixtures/profession-check.json")).unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    let home = tmp.path().join("home");
    fs::create_dir_all(&home).unwrap();
    std::env::set_var("HOME", &home);
    std::env::set_var("CAREERBREW_HOME", &data);
    std::env::set_var("CAREERBREW_KEY_FILE", tmp.path().join("key"));
    std::env::set_var("CAREERBREW_NOW", "2026-12-21T10:00");
    std::env::set_var("TZ", "America/Toronto");
    std::env::set_var("DO_NOT_TRACK", "1");
    for (name, value) in packet["files"].as_object().unwrap() {
        write(&data, name, value.as_str().unwrap());
    }
    let reader = tmp.path().join("reader");
    write(
        tmp.path(),
        "reader",
        r#"#!/bin/sh
set -eu
here=$(dirname "$0")
test ! -e "$here/request"
cat > "$here/request"
cat "$here/source"
"#,
    );
    write(
        tmp.path(),
        "source",
        &json!({"report": packet["public"]}).to_string(),
    );
    fs::set_permissions(&reader, fs::Permissions::from_mode(0o700)).unwrap();

    let ctx = Context::from_env().unwrap();
    let front = || State::new(ctx.clone(), PORT, Some(TOKEN.into()), "web/dist".into());
    let front = front();
    front.handler_on_demand(reader);
    (tmp, data, ctx, front, packet)
}

#[test]
fn profession_replies_match_python_and_only_new_searches_spawn_a_reader() {
    for method in ["GET", "POST"] {
        assert_eq!(server::owner(method, ROUTE), Some(Owner::Ported("rust-19")));
    }
    let _env = ENV.lock().unwrap_or_else(|error| error.into_inner());
    let (tmp, data, ctx, with_reader, packet) = fixture();
    let local = State::new(ctx.clone(), PORT, Some(TOKEN.into()), "web/dist".into());
    let report_path = packet["path"].as_str().unwrap();

    for case in packet["cases"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        if name == "damaged GET" {
            ctx.store()
                .write_text(&data.join(report_path), "{")
                .unwrap();
        }
        let request = (!case["request"].is_null()).then_some(&case["request"]);
        let method = if request.is_some() { "POST" } else { "GET" };
        if name == "damaged POST" {
            assert!(matches!(
                send(&local, method, request),
                Outcome::Forward("rust-19")
            ));
            continue;
        }
        let state = if name == "new POST check" {
            &with_reader
        } else {
            &local
        };
        let (status, body) = ask(state, method, request);
        assert_eq!(
            u64::from(status),
            case["reply"]["status"].as_u64().unwrap(),
            "{name}: {body}"
        );
        assert_eq!(body, case["reply"]["body"].as_str().unwrap(), "{name}");
        if name == "new POST check" {
            let encoded = fs::read(data.join(report_path)).unwrap();
            assert!(encoded.starts_with(careerbrew_vault::MAGIC));
        }
        if name == "checked GET" {
            let path = data.join(report_path);
            let stored = ctx.store().read_text(&path, None, true).unwrap().unwrap();
            let mut older: Value = serde_json::from_str(&stored).unwrap();
            older.as_object_mut().unwrap().remove("result");
            ctx.store().write_text(&path, &older.to_string()).unwrap();
            assert_eq!(ask(&local, "GET", None), (200, body));
            let before = fs::read(&path).unwrap();
            let request = &packet["cases"][2]["request"];
            assert_eq!(ask(&with_reader, "POST", Some(request)).0, 502);
            assert_eq!(fs::read(path).unwrap(), before);
        }
    }
    let request: Value =
        serde_json::from_slice(&fs::read(tmp.path().join("request")).unwrap()).unwrap();
    assert_eq!(
        request,
        json!([
            "software developer",
            "AI engineer",
            "CA",
            "remote",
            ["AI engineer=ai engineer@15-2051.00"],
            false
        ])
    );

    let before = fs::read(data.join(report_path)).unwrap();
    assert_eq!(
        ask(
            &with_reader,
            "POST",
            Some(&json!({"action": "check", "country": "INVALID"}))
        )
        .0,
        400
    );
    assert_eq!(fs::read(data.join(report_path)).unwrap(), before);
    let logs = fs::read_to_string(data.join("logs/events.jsonl")).unwrap();
    assert!(logs.contains("\"jobs.profession\""));
    for private in ["150000", "160000", "AI engineer"] {
        assert!(!logs.contains(private));
    }

    write(&data, "machine.yaml", "role: corporate\n");
    assert_eq!(ask(&local, "GET", None).0, 403);
    assert_eq!(
        ask(&local, "POST", Some(&json!({"action": "check"}))).0,
        403
    );
}

#[test]
fn a_new_check_counts_accented_application_history_with_no_break_spaces() {
    let _env = ENV.lock().unwrap_or_else(|error| error.into_inner());
    let (_tmp, data, ctx, front, packet) = fixture();
    write(
        &data,
        "jobs/applications.jsonl",
        concat!(
            r#"{"at":"2026-12-01","company":"Société\u00a0Exemple","stage":"applied"}"#,
            "\n",
            r#"{"at":"2026-12-02","company":"SOCIÉTÉ EXEMPLE Inc.","stage":"screen"}"#,
            "\n",
        ),
    );
    let (status, body) = ask(&front, "POST", Some(&packet["cases"][2]["request"]));
    assert_eq!(status, 200, "{body}");
    let path = data.join(packet["path"].as_str().unwrap());
    let saved = ctx.store().read_text(&path, None, true).unwrap().unwrap();
    let report: Value = serde_json::from_str(&saved).unwrap();
    assert_eq!(
        report["private"]["funnel"],
        json!({"applied": 1, "screen": 1, "onsite": 0, "offer": 0})
    );
    assert_eq!(report["private"]["pay_floor"], 150_000.0);
}

#[test]
fn a_failed_check_keeps_the_existing_inputs_and_report() {
    let _env = ENV.lock().unwrap_or_else(|error| error.into_inner());
    let (_tmp, data, _ctx, front, packet) = fixture();
    let input = "jobs/profession.yaml";
    let old_report = "jobs/profession/2026-11-01-damaged.json";
    write(&data, input, "pay_floor: 100000.0\n");
    write(&data, old_report, "{");
    let before = fs::read(data.join(input)).unwrap();
    let (status, body) = ask(&front, "POST", Some(&packet["cases"][2]["request"]));
    assert_eq!(status, 400, "{body}");
    assert_eq!(fs::read(data.join(input)).unwrap(), before);
    assert_eq!(fs::read(data.join(old_report)).unwrap(), b"{");
    assert!(!data.join(packet["path"].as_str().unwrap()).exists());
}

#[test]
fn a_posting_deduplicates_when_anywhere_in_differs_only_in_case() {
    let _env = ENV.lock().unwrap_or_else(|error| error.into_inner());
    let (tmp, data, ctx, front, packet) = fixture();
    let mut public = packet["public"].clone();
    let mut first = public["rows"][0].clone();
    let mut second = first.clone();
    first["title"] = json!("AI Engineer — Anywhere in Canada");
    second["title"] = json!("AI Engineer — Anywhere In Canada");
    second["id"] = json!("duplicate-posting");
    public["rows"] = json!([first, second]);
    for rows in public["samples"].as_object_mut().unwrap().values_mut() {
        *rows = json!([]);
    }
    write(tmp.path(), "source", &json!({"report": public}).to_string());
    let (status, body) = ask(&front, "POST", Some(&packet["cases"][2]["request"]));
    assert_eq!(status, 200, "{body}");
    let path = data.join(packet["path"].as_str().unwrap());
    let saved = ctx.store().read_text(&path, None, true).unwrap().unwrap();
    let report: Value = serde_json::from_str(&saved).unwrap();
    assert_eq!(report["result"]["checks"]["education"]["found"], 1);
}

#[test]
fn a_new_check_counts_a_tracker_and_ledger_with_unicode_spaces() {
    let _env = ENV.lock().unwrap_or_else(|error| error.into_inner());
    let (_tmp, data, ctx, front, packet) = fixture();
    write(
        &data,
        "career-ops/data/applications.md",
        "\u{3000}| # | Date |\u{a0}Company\u{2009}| Status | Notes |\n\
         |---|---|---|---|---|\n\
         |\u{a0}1\u{202f}| 2026-12-01 | Société\u{a0}Exemple | Applied | Envoyé |\n",
    );
    write(
        &data,
        "career-ops/data/status-log.tsv",
        "\u{a0}1\t2026-12-02\u{a0}\tApplied\tOnline\u{a0}Assessment\tmanual\tRéponse\u{a0}reçue\n",
    );
    let (status, body) = ask(&front, "POST", Some(&packet["cases"][2]["request"]));
    assert_eq!(status, 200, "{body}");
    assert_eq!(ask(&front, "GET", None), (200, body));
    let path = data.join(packet["path"].as_str().unwrap());
    let saved = ctx.store().read_text(&path, None, true).unwrap().unwrap();
    let report: Value = serde_json::from_str(&saved).unwrap();
    assert_eq!(
        report["private"]["funnel"],
        json!({"applied": 1, "screen": 1, "onsite": 0, "offer": 0})
    );
}

fn event(root: &Path, name: &str, status: &str) -> Value {
    fs::read_to_string(root.join("logs/events.jsonl"))
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .find(|row| {
            row["event"] == name && row["status"] == status && row["route"] == "jobs.profession"
        })
        .expect("profession event")
}

#[test]
fn a_non_object_post_emits_a_refusal() {
    let _env = ENV.lock().unwrap_or_else(|error| error.into_inner());
    let (_tmp, data, _ctx, front, _packet) = fixture();
    let (status, body) = ask(&front, "POST", Some(&json!([])));
    assert_eq!(status, 400);
    assert_eq!(
        serde_json::from_str::<Value>(&body).unwrap()["error"],
        "the request body must be a JSON object"
    );
    event(&data, "web.act", "refused");
}

#[test]
fn a_truncated_report_emits_a_read_error() {
    let _env = ENV.lock().unwrap_or_else(|error| error.into_inner());
    let (_tmp, data, ctx, front, packet) = fixture();
    ctx.store()
        .write_text(&data.join(packet["path"].as_str().unwrap()), "{")
        .unwrap();
    assert_eq!(ask(&front, "GET", None).0, 500);
    assert_eq!(event(&data, "web.api", "error")["error"], "jsondecodeerror");
}

#[test]
fn a_get_uses_the_python_server_header_without_starting_a_child() {
    let _env = ENV.lock().unwrap_or_else(|error| error.into_inner());
    let (tmp, _data, ctx, _front, _packet) = fixture();
    write(
        tmp.path(),
        "venv/pyvenv.cfg",
        "version_info = 3.12.16.final.0\n",
    );
    let front = State::new(ctx, PORT, Some(TOKEN.into()), "web/dist".into());
    front.handler_on_demand(tmp.path().join("venv/bin/python"));
    let Outcome::Answer(reply) = send(&front, "GET", None) else {
        panic!("GET forwarded");
    };
    assert_eq!(reply.status, 200);
    assert_eq!(reply.header("Server"), Some("BaseHTTP/0.6 Python/3.12.16"));
    assert!(!tmp.path().join("request").exists());
}

#[test]
fn a_mark_without_a_report_creates_no_report_lock() {
    let _env = ENV.lock().unwrap_or_else(|error| error.into_inner());
    let (_tmp, data, _ctx, front, _packet) = fixture();
    let (status, body) = ask(&front, "POST", Some(&json!({"action": "label"})));
    assert_eq!(status, 400);
    assert!(body.contains("no report yet"));
    assert!(!data.join("jobs/profession/.reports.lock").exists());
}

// Linux exposes whether the native thread is actually blocked in flock.
#[cfg(target_os = "linux")]
#[test]
fn the_python_setter_shares_the_native_check_lock() {
    use std::os::unix::fs::MetadataExt;
    use std::time::{Duration, Instant};

    let _env = ENV.lock().unwrap_or_else(|error| error.into_inner());
    let (_tmp, data, ctx, front, packet) = fixture();
    let path = data.join("jobs/profession.yaml");
    let lock = careerbrew_vault::lock::lock_path(&path);
    let mut setter = Command::new(python())
        .args([
            "-u",
            "-c",
            r#"
import fcntl
import sys
from careerbrew.jobs import profession

flock = fcntl.flock
def pause_under_lock(*args):
    flock(*args)
    print("locked")
    sys.stdin.read()
fcntl.flock = pause_under_lock
profession.set_input("weeks=31")
"#,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("run the Python setter with the project venv");
    let mut line = String::new();
    BufReader::new(setter.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    assert_eq!(line.trim(), "locked");

    let metadata = fs::metadata(lock).unwrap();
    let lock_id = format!(
        "{:02x}:{:02x}:{}",
        libc::major(metadata.dev()),
        libc::minor(metadata.dev()),
        metadata.ino(),
    );
    let (waited, (status, body)) = std::thread::scope(|scope| {
        let worker = scope.spawn(|| ask(&front, "POST", Some(&packet["cases"][2]["request"])));
        let deadline = Instant::now() + Duration::from_secs(10);
        let waited = loop {
            if fs::read_to_string("/proc/locks").is_ok_and(|locks| {
                locks.lines().any(|line| {
                    let fields: Vec<_> = line.split_whitespace().collect();
                    matches!(fields.as_slice(), [_, "->", "FLOCK", _, "WRITE", _, file, ..]
                        if *file == lock_id)
                })
            }) {
                break true;
            }
            if worker.is_finished() || Instant::now() >= deadline {
                break false;
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        drop(setter.stdin.take());
        (waited, worker.join().unwrap())
    });
    assert!(setter.wait().unwrap().success());
    assert!(
        waited,
        "the native check never waited for the Python settings lock"
    );
    assert_eq!(status, 200, "{body}");
    let inputs = ctx
        .store()
        .read_yaml(&path, careerbrew_vault::canon::Canon::Null, true)
        .unwrap();
    let stored = careerbrew_vault::json_yaml::json_write(&inputs).unwrap();
    let inputs: Value = serde_json::from_str(&stored).unwrap();
    assert_eq!(inputs["weeks"], 31.0);
    assert_eq!(inputs["pay_floor"], 150_000.0);
}

#[test]
fn an_unwritable_report_keeps_the_saved_inputs() {
    let _env = ENV.lock().unwrap_or_else(|error| error.into_inner());
    let (_tmp, data, _ctx, front, packet) = fixture();
    let input = data.join("jobs/profession.yaml");
    let report = data.join(packet["path"].as_str().unwrap());
    let folder = report.parent().unwrap();
    write(&data, "jobs/profession.yaml", "pay_floor: 100000.0\n");
    write(folder, ".reports.lock", "");
    fs::set_permissions(folder, fs::Permissions::from_mode(0o500)).unwrap();
    let result = ask(&front, "POST", Some(&packet["cases"][2]["request"]));
    fs::set_permissions(folder, fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(result.0, 500, "{}", result.1);
    assert_eq!(fs::read(input).unwrap(), b"pay_floor: 100000.0\n");
    assert!(!report.exists());
}

#[test]
fn a_source_reader_error_does_not_echo_search_words() {
    let _env = ENV.lock().unwrap_or_else(|error| error.into_inner());
    let (tmp, data, _ctx, front, packet) = fixture();
    write(
        tmp.path(),
        "source",
        &json!({"error": "could not read postings for AI engineer"}).to_string(),
    );
    let (status, body) = ask(&front, "POST", Some(&packet["cases"][2]["request"]));
    assert!((400..600).contains(&status));
    assert!(!body.contains("AI engineer"), "{body}");
    assert!(!data.join("jobs/profession.yaml").exists());
}

#[test]
fn posting_reader_refusals_keep_the_python_recovery_message() {
    let _env = ENV.lock().unwrap_or_else(|error| error.into_inner());
    for message in [
        "the posting reader took more than 10 minutes; ask about fewer meanings, or try again later",
        "the posting reader stopped with exit code 1",
    ] {
        let (tmp, data, _ctx, front, packet) = fixture();
        write(tmp.path(), "source", &json!({"error": message}).to_string());
        let (status, body) = ask(&front, "POST", Some(&packet["cases"][2]["request"]));
        assert_eq!(status, 400);
        assert_eq!(serde_json::from_str::<Value>(&body).unwrap()["error"], message);
        assert!(!data.join("jobs/profession.yaml").exists());
    }
}

#[test]
fn the_python_source_reader_refuses_a_sensitive_term_without_echoing_it() {
    let _env = ENV.lock().unwrap_or_else(|error| error.into_inner());
    let (_tmp, data, ctx, _mock, packet) = fixture();
    let term = "syntheticpostingcanary";
    write(&data, "sensitive-terms.txt", term);
    let front = State::new(ctx, PORT, Some(TOKEN.into()), "web/dist".into());
    front.handler_on_demand(python());
    let mut request = packet["cases"][2]["request"].clone();
    request["to"] = json!(term);
    let (status, body) = ask(&front, "POST", Some(&request));
    assert_eq!(status, 400, "{body}");
    assert!(
        body.contains("the public job search contains a sensitive term"),
        "{body}"
    );
    assert!(!body.contains(term));
    event(&data, "web.act", "refused");
    assert!(!data.join("jobs/profession.yaml").exists());
}

#[test]
fn the_native_front_rejects_sensitive_questions_before_the_public_reader() {
    let _env = ENV.lock().unwrap_or_else(|error| error.into_inner());
    let (tmp, data, ctx, reader, packet) = fixture();
    let term = "syntheticpostingcanary";
    write(&data, "sensitive-terms.txt", term);
    let no_reader = State::new(ctx, PORT, Some(TOKEN.into()), "web/dist".into());
    let mut request = packet["cases"][2]["request"].clone();
    request["meanings"] = json!([format!("Synthetic role={term}")]);
    let expected = (
        400,
        "{\"error\": \"blocked: the public job search contains a sensitive term\"}".to_owned(),
    );
    assert_eq!(ask(&reader, "POST", Some(&request)), expected);
    assert_eq!(ask(&no_reader, "POST", Some(&request)), expected);
    assert!(!tmp.path().join("request").exists());
    assert!(!data.join("jobs/profession.yaml").exists());
    assert!(!data.join(packet["path"].as_str().unwrap()).exists());

    // Python saves the supplied preferences before checking the query.
    // Record its refusal against a separate home.
    let (_reference, reference_data, _ctx, _reader, _packet) = fixture();
    write(&reference_data, "sensitive-terms.txt", term);
    let python = std::process::Command::new(python())
        .args(["-c", "import json, sys; from careerbrew import server; \ntry: server.post(sys.argv[1], json.loads(sys.argv[2]))\nexcept server.ApiError as error: print(json.dumps([error.status, str(error)]))", ROUTE, &request.to_string()])
        .env("CAREERBREW_NATIVE", "off")
        .env("PYTHONPATH", Path::new(env!("CARGO_MANIFEST_DIR")).join("../../src"))
        .output()
        .unwrap();
    assert!(python.status.success());
    let python: Value = serde_json::from_slice(&python.stdout).unwrap();
    assert_eq!(python[0], expected.0);
    assert!(python[1].as_str().unwrap().contains("a public job search"));
    assert!(!python[1].as_str().unwrap().contains(term));
}

#[test]
fn a_wrong_key_emits_both_profession_error_events() {
    let _env = ENV.lock().unwrap_or_else(|error| error.into_inner());
    let (_tmp, data, ctx, front, packet) = fixture();
    let inputs = data.join("jobs/profession.yaml");
    ctx.store()
        .write_text(&inputs, "pay_floor: 100000.0\n")
        .unwrap();
    let before = fs::read(&inputs).unwrap();
    let other_key = base64::engine::general_purpose::URL_SAFE.encode([1; 32]);
    fs::write(&ctx.key_file, other_key).unwrap();

    let (status, body) = ask(&front, "POST", Some(&packet["cases"][2]["request"]));
    assert_eq!(status, 500, "{body}");
    assert!(body.contains("cannot decrypt a data file"), "{body}");
    assert_eq!(event(&data, "web.api", "error")["error"], "vaulterror");
    event(&data, "web.act", "error");
    assert_eq!(fs::read(inputs).unwrap(), before);
    assert!(!data.join(packet["path"].as_str().unwrap()).exists());
}

#[test]
fn the_python_source_reader_reports_a_wrong_profile_key() {
    let _env = ENV.lock().unwrap_or_else(|error| error.into_inner());
    let (_tmp, data, ctx, _mock, packet) = fixture();
    let front = State::new(ctx.clone(), PORT, Some(TOKEN.into()), "web/dist".into());
    front.handler_on_demand(python());

    let profile = data.join("profile.yaml");
    ctx.store()
        .write_text(&profile, "name: Synthetic Profile\n")
        .unwrap();
    let before = fs::read(&profile).unwrap();
    assert!(before.starts_with(careerbrew_vault::MAGIC));
    let other_key = base64::engine::general_purpose::URL_SAFE.encode([1; 32]);
    fs::write(&ctx.key_file, other_key).unwrap();

    let (status, body) = ask(&front, "POST", Some(&packet["cases"][2]["request"]));
    assert_eq!(status, 500, "{body}");
    assert!(body.contains("cannot decrypt a data file"), "{body}");
    assert_eq!(event(&data, "web.api", "error")["error"], "vaulterror");
    event(&data, "web.act", "error");
    assert_eq!(fs::read(profile).unwrap(), before);
    assert!(!data.join("jobs/profession.yaml").exists());
    assert!(!data.join(packet["path"].as_str().unwrap()).exists());
}

#[test]
fn the_history_readers_keep_python_rows_and_columns() {
    let _env = ENV.lock().unwrap_or_else(|error| error.into_inner());
    let (_tmp, data, ctx, front, packet) = fixture();
    write(
        &data,
        "jobs/applications.jsonl",
        concat!(
            r#"{"at":"2026-12-01","company":"First\u001fCompany","stage":"applied"}"#,
            "\u{85}\u{1f}\r",
            r#"{"at":"2026-12-02","company":"First Company Inc.","stage":"screen"}"#,
            "\u{2029}",
            r#"{"at":"2026-12-03","company":"Other\u0000Company","stage":"applied"}"#,
        ),
    );
    write(
        &data,
        "career-ops/reports/01-first.md",
        "Evaluation\u{2028}#\u{a0}First\u{a0}Company Inc.\u{a0}—\u{a0}Engineer\r",
    );
    write(
        &data,
        "career-ops/data/applications.md",
        "\u{1f}| # | Date | Company | Status | Report | Notes |\r\n\
         |---|---|---|---|---|---|\u{2028}\
         | 01 | 2026-12-01 | Tracked\0Company | Applied | [01](reports/01-first.md) | before\u{b}after |\r",
    );
    write(&data, "career-ops/data/status-log.tsv",
        "junk\u{1c}\u{1f}01\t2026-12-02\u{1f}\tApplied\tOnline\u{1f}Assessment\tmanual\tbefore\u{c}after\n\
         01\t2026-12-03\tAssessment\tInterview\tmanual\tnote\u{1e}");
    let (status, body) = ask(&front, "POST", Some(&packet["cases"][2]["request"]));
    assert_eq!(status, 200, "{body}");
    assert_eq!(ask(&front, "GET", None), (200, body));
    let path = data.join(packet["path"].as_str().unwrap());
    let saved = ctx.store().read_text(&path, None, true).unwrap().unwrap();
    let report: Value = serde_json::from_str(&saved).unwrap();
    assert_eq!(
        report["private"]["funnel"],
        json!({"applied": 2, "screen": 1, "onsite": 1, "offer": 0})
    );
}
