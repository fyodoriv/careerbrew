//! Replay synthetic HTTP responses recorded by tests/oracles/record_profession.py.

use careerbrew_vault::transfer::Context;
use careerbrew_web::http::Request;
use careerbrew_web::server::{self, Outcome, Owner, State};
use serde_json::{json, Value};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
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
        if matches!(name, "damaged GET" | "damaged POST") {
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

#[test]
fn a_check_refuses_a_job_log_control_before_saving() {
    let _env = ENV.lock().unwrap_or_else(|error| error.into_inner());
    let (_tmp, data, _ctx, front, packet) = fixture();
    write(
        &data,
        "jobs/applications.jsonl",
        r#"{"at":"2026-12-01","company":"Example\u001fCompany","stage":"applied"}"#,
    );
    let (status, body) = ask(&front, "POST", Some(&packet["cases"][2]["request"]));
    assert_eq!(status, 500, "{body}");
    assert!(!data.join("jobs/profession.yaml").exists());
    assert!(!data.join(packet["path"].as_str().unwrap()).exists());
}
