//! The review, report, time, setup and checklist views answer as Python from
//! populated synthetic records (#1838).

mod common;
#[path = "common/oracle.rs"]
mod oracle;

use careerbrew_vault::transfer::Context;
use careerbrew_web::server::{serve_one, State};
use common::{base, repo, with_env, Home, Setup};
use oracle::prepare_setup;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};

const NOW: &str = "2026-11-20T09:00:00+00:00";

const PYTHON: &str = "import json, sys
from urllib.parse import urlsplit
from careerbrew import server
try:
    out = [200, json.loads(server._encode(server.view(urlsplit(sys.argv[1]))))]
except server.ApiError as exc:
    out = [exc.status, {'error': str(exc)}]
print(json.dumps(out))";

const FILES: &[(&str, &str)] = &[
    (".plaintext", ""),
    (
        "settings.yaml",
        "timezone: Etc/UTC\ntarget_level: staff\nwork_steps:\n- {name: notes, run: 'true'}\n",
    ),
    (
        "goals.yaml",
        "queue:\n- {title: Senior, date: '2027-03-01'}\n",
    ),
    (
        "tutor/gap-items.yaml",
        "items:\n- {id: gap-go-1, topic: staff behavioral, rubric: behavioral, title: Go, prompt: Tell it, origin: generated}\n",
    ),
    (
        "tutor/attempts.jsonl",
        "{\"item\": \"gap-go-1\", \"score\": 0.8, \"rating\": \"good\", \"missed\": [], \"at\": \"2026-11-18T10:00:00+00:00\"}\n",
    ),
    (
        "tutor/card-reviews.jsonl",
        "{\"card\": \"c1\", \"rating\": \"again\", \"at\": \"2026-11-19T10:00:00+00:00\"}\n",
    ),
    (
        "out/reports/day-sessions-20261119-090000.json",
        "{\"id\": \"day-sessions-20261119-090000\", \"run\": \"day-sessions\", \"seq\": 1, \"at\": \"2026-11-19T09:00:00+00:00\", \"headline\": \"h\"}\n",
    ),
    (
        "out/reports/day-sessions-20261119-090000.html",
        "<p>one</p>\n",
    ),
    (
        "logs/events.jsonl",
        "{\"event\": \"cli.run\", \"status\": \"ok\", \"saves\": \"pm_update\", \"ms\": 90000, \"ts\": \"2026-11-17T10:00:00Z\"}\n",
    ),
];

fn home(id: &'static str) -> Home {
    let mut home = prepare_setup(&Setup {
        id,
        cli: &[],
        files: FILES,
    });
    with_env(&mut home, "CAREERBREW_NOW", NOW);
    with_env(&mut home, "CAREERBREW_EVENTS", "off");
    home
}

fn python(home: &Home, path: &str) -> Value {
    let mut cmd = std::process::Command::new(repo().join(".venv/bin/python"));
    base(&mut cmd, home);
    let out = cmd.args(["-c", PYTHON, path]).output().unwrap();
    assert!(out.status.success(), "{path}: {out:?}");
    serde_json::from_slice(&out.stdout).unwrap()
}

fn recorded_view(home: &Home, path: &str) -> Value {
    // The half-written report is planted after setup.
    common::keep(home);
    let key = format!("get/{}", oracle::next_case());
    oracle::answer(&key, json!([oracle::start(home, &[]), path]), || {
        python(home, path)
    })
}

/// One GET through the real server, as `[status, body]`.
fn native(home: &Home, path: &str) -> Value {
    std::env::set_var("HOME", &home.home);
    std::env::set_var(
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(&home.data),
    );
    std::env::set_var("CAREERBREW_KEY_FILE", &home.key);
    std::env::set_var("CAREERBREW_NOW", NOW);
    std::env::set_var("CAREERBREW_EVENTS", "off");
    let built = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    std::env::set_var("CAREERBREW_NATIVE_REPO", built);
    let front = State::new(
        Context::from_env().unwrap(),
        8765,
        Some("synthetic".into()),
        home.home.join("dist"),
    );
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    write!(
        client,
        "GET {path} HTTP/1.0\r\nHost: 127.0.0.1:8765\r\nX-Careerbrew-Token: synthetic\r\n\r\n"
    )
    .unwrap();
    serve_one(&front, listener.accept().unwrap().0);
    let mut answer = String::new();
    client.read_to_string(&mut answer).unwrap();
    let (head, body) = answer.split_once("\r\n\r\n").unwrap();
    let status: u64 = head.split(' ').nth(1).unwrap().parse().unwrap();
    json!([status, serde_json::from_str::<Value>(body).unwrap()])
}

/// Intentional difference (#3188): the fixture asks no question a second
/// time, so retention has no value and no action.
fn no_repeated_question(view: &mut Value) {
    let rows = view[1]["metrics"].as_array_mut().unwrap();
    let row = rows.iter_mut().find(|row| row["metric"] == "retention");
    let row = row.unwrap();
    row["value"] = Value::Null;
    row["status"] = json!("no-data");
    row["action"] = json!("");
}

/// One test: the handlers read the data folder from the process environment.
#[test]
fn populated_views_answer_as_python() {
    common::strict(NOW);
    // Intentional difference (#3274): only a missing record means no rows.
    // A loop in the parent makes even the metadata lookup fail for root.
    for (parent, path, label) in [
        ("work/agents", "/api/agents", "agent activity"),
        ("day", "/api/notifications", "notifications"),
    ] {
        let damaged = home("web-views");
        let dir = damaged.data.join(parent);
        std::fs::create_dir_all(dir.parent().unwrap()).unwrap();
        if dir.exists() {
            std::fs::rename(&dir, damaged.data.join("original")).unwrap();
        }
        std::os::unix::fs::symlink(&dir, &dir).unwrap();
        let got = native(&damaged, path);
        assert_eq!(
            got,
            json!([500, {"error": format!("Cannot read {label}. Check file access and retry.")}])
        );
    }
    // Unsupported content still takes the original invalid-fields route.
    for (file, path, contents) in [
        ("work/agents/events.jsonl", "/api/agents", "[]"),
        (
            "day/notifications.json",
            "/api/notifications",
            r#"{"items":42}"#,
        ),
        ("day/notifications.json", "/api/notifications", "["),
    ] {
        let damaged = home("web-views");
        let record = damaged.data.join(file);
        std::fs::create_dir_all(record.parent().unwrap()).unwrap();
        std::fs::write(record, contents).unwrap();
        let got = native(&damaged, path);
        assert_eq!(got[0], 502, "{got}");
        assert!(
            got[1]["error"].as_str().unwrap().contains("invalid fields"),
            "{got}"
        );
    }
    // A loop above the connector files must not become an empty Setup.
    let damaged = home("web-views");
    let work = damaged.data.join("work");
    if work.exists() {
        std::fs::rename(&work, damaged.data.join("original")).unwrap();
    }
    std::os::unix::fs::symlink(&work, &work).unwrap();
    assert_eq!(
        native(&damaged, "/api/setup"),
        json!([500, {"error": "The setup view cannot be built. Inspect work/sources.yaml, work/connectors.yaml, settings.yaml and the installed plugins with careerbrew data show. Check access or repair the file, then retry."}])
    );

    for path in [
        "/api/reports",
        "/api/reports/latest",
        "/api/reports/day-sessions",
        "/api/reports/day-sessions-20261119-090000",
        "/api/reports/no%20such",
        "/api/reports/caf%C3%A9",
        "/api/reports/100%",
        "/api/time-saved",
        "/api/review",
        "/api/config",
        "/api/setup",
        "/api/checklist",
    ] {
        let (old, new) = (home("web-views"), home("web-views"));
        let mut expected = recorded_view(&old, path);
        if path == "/api/review" {
            no_repeated_question(&mut expected);
        }
        let mut got = native(&new, path);
        if path == "/api/config" {
            got = serde_json::from_str(&common::recorded_config_help(&got.to_string())).unwrap();
        }
        assert_eq!(got, expected, "{path}");
    }

    // A half-written or damaged run page is left out, as Python leaves it.
    let (old, new) = (home("web-views"), home("web-views"));
    for home in [&old, &new] {
        std::fs::write(
            home.data
                .join("out/reports/day-sessions-20261118-090000.json"),
            "{\"run\": \"day-se",
        )
        .unwrap();
    }
    // Intentional difference (#3274): retain Python's list but count skipped summaries.
    let mut expected = recorded_view(&old, "/api/reports");
    assert_eq!(expected[0], 200, "{expected}");
    expected[1]["unread"] = json!(1);
    assert_eq!(native(&new, "/api/reports"), expected);
    std::fs::create_dir(
        new.data
            .join("out/reports/day-sessions-20261117-090000.json"),
    )
    .unwrap();
    expected[1]["unread"] = json!(2);
    assert_eq!(native(&new, "/api/reports"), expected);

    for (file, text, path, message) in [
        (
            "out/reports/day-sessions-20261119-090000.json",
            "[]",
            "/api/reports",
            "The run page cannot be built. Check access to out/reports or repair the damaged record, then retry.",
        ),
        (
            "goals.yaml",
            "metrics: 1\n",
            "/api/review",
            "The review cannot be built",
        ),
        (
            "logs/events.jsonl",
            "{\"event\": \"cli.run\", \"ts\": 1}\n",
            "/api/time-saved",
            "Time saved cannot be counted",
        ),
        (
            "settings.yaml",
            "- 1\n",
            "/api/config",
            "The settings file contains invalid values",
        ),
        (
            "work/sources.yaml",
            "sources: 1\n",
            "/api/setup",
            "The setup view cannot be built. Inspect work/sources.yaml, work/connectors.yaml, settings.yaml and the installed plugins with careerbrew data show. Check access or repair the file, then retry.",
        ),
        (
            "day/inbox.json",
            "{\"items\": 1}\n",
            "/api/checklist",
            "The checklist cannot be built",
        ),
    ] {
        let damaged = home("web-views");
        let target = damaged.data.join(file);
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::fs::write(target, text).unwrap();
        let got = native(&damaged, path);
        assert_eq!(got[0], 500, "{path}: {got}");
        assert!(got.to_string().contains(message), "{path}: {got}");
        assert!(!damaged.data.join("review.jsonl").exists(), "{path}");
    }
}
