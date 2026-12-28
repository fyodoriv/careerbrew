//! The job-hunt guard of the native web front reads `machine.yaml` as the
//! Python handler does: the same role for merge keys, anchors and explicit
//! tags, and no answer for a file Python fails on (#2331).
mod common;
#[allow(dead_code)]
#[path = "common/oracle.rs"]
mod oracle;

use careerbrew_vault::transfer::Context;
use careerbrew_web::http::Request;
use careerbrew_web::server::{Outcome, State};
use common::*;
use oracle::prepare_setup;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Command, Stdio};

const NOW: &str = "2026-11-20T09:15:00";
const TOKEN: &str = "synthetic-token";
const PORT: u16 = 4173;
const SERVE: &str = "import sys\nfrom careerbrew import server\ns = server.make_server(0, sys.argv[1])\nprint(s.server_address[1], flush=True)\ns.serve_forever()\n";

const CORPORATE: &[&str] = &[
    "role: corporate\n",
    "base: &base {role: corporate}\n<<: *base\n",
    "a: &role corporate\nrole: *role\n",
    "role: !!str corporate\n",
    "role: personal\nrole: corporate\n",
    "note: |\n  x\ty\nrole: corporate\n",
];
const OTHER: &[&str] = &[
    "role: personal\n",
    "<<: {role: corporate}\nrole: personal\n",
    "role: !!str personal\n",
    "role: [corporate]\n",
    "other: 1\n",
    "",
    "[]\n",
    "false\n",
];
/// The reader leaves these to PyYAML, also a broken text inside brackets.
const LEFT: &[&str] = &["role: [\n", "role:\tcorporate\n"];
/// Python fails on these after it reads them: the front answers every request,
/// a POST with 400 for some.
const BROKEN: &[&[u8]] = &[
    b"- corporate\n",
    b"yes\n",
    b"role: corporate\n\xff\n",
    b"CBV1\nnot-a-sealed-record",
];
/// PyYAML rejects these: the front answers a GET and hands a POST over, as
/// Python's status depends on the error type.
const REJECTED: &[&[u8]] = &[
    b"role: a: b\n",
    b"role: corporate # \x01\n",
    b"role: !!python/name:os.system corporate\n",
    b"<<: corporate\n",
    b"role: corporate\nd: 2026-13-01\n",
    b"role: corporate\nd: !!int five\n",
    b"role: corporate\nd: 0b_\n",
    b"role: corporate\nd: !!bool maybe\n",
    b"role: corporate\nd: !!timestamp soon\n",
];

/// The event rows without the clock and version fields.
fn events(home: &Home) -> Vec<String> {
    std::fs::read_to_string(home.data.join("logs/events.jsonl"))
        .unwrap_or_default()
        .lines()
        .map(|row| {
            normalize(row)
                .split_inclusive(';')
                .filter(|part| !part.starts_with("v\""))
                .collect()
        })
        .collect()
}

/// The native front on this home. The variables are process-wide, so one
/// test runs every case.
fn front(home: &Home) -> State {
    for (name, value) in [
        ("HOME", home.home.as_os_str()),
        (
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(home.data.as_os_str()),
        ),
        ("CAREERBREW_KEY_FILE", home.key.as_ref()),
        ("CAREERBREW_EVENTS", "on".as_ref()),
        ("CAREERBREW_NOW", NOW.as_ref()),
        ("DO_NOT_TRACK", "1".as_ref()),
        ("TZ", "UTC".as_ref()),
    ] {
        std::env::set_var(name, value);
    }
    std::env::remove_var("CAREERBREW_NATIVE_REPO");
    State::new(
        Context::from_env().unwrap(),
        PORT,
        Some(TOKEN.into()),
        // The knowledge files of this checkout, not of the recording tree.
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/dist"),
    )
}

/// The front's status and body; None when it forwards the request.
fn native(state: &State, method: &str, path: &str) -> Option<(u16, String)> {
    let request = Request {
        method: method.into(),
        target: path.into(),
        headers: vec![
            ("Host".into(), format!("127.0.0.1:{PORT}")),
            ("X-Careerbrew-Token".into(), TOKEN.into()),
            ("Content-Length".into(), "2".into()),
        ],
        http09: false,
    };
    match state.handle(&request, b"{}") {
        Outcome::Answer(response) => {
            Some((response.status, String::from_utf8(response.body).unwrap()))
        }
        Outcome::Forward(_) => None,
    }
}

/// The status and body the Python handler answers.
fn python(home: &Home, method: &str, path: &str) -> (u16, String) {
    let mut cmd = Command::new(repo().join(".venv/bin/python"));
    cmd.args(["-c", SERVE, TOKEN]);
    base(&mut cmd, home);
    let mut child = cmd
        .env("TZ", "UTC")
        .env("CAREERBREW_NATIVE", "off")
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let port: u16 = line.trim().parse().expect("the handler's port");
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    write!(
        stream,
        "{method} {path} HTTP/1.0\r\nHost: 127.0.0.1:{port}\r\nX-Careerbrew-Token: {TOKEN}\r\nContent-Length: 2\r\n\r\n{{}}"
    )
    .unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    child.kill().unwrap();
    child.wait().unwrap();
    let status = answer.split(' ').nth(1).unwrap().parse().unwrap();
    let body = answer.split_once("\r\n\r\n").unwrap().1.to_owned();
    (status, body)
}

/// The event rows without the error class, which names a Python type.
fn rows(home: &Home) -> Vec<String> {
    events(home)
        .into_iter()
        .map(|row| {
            row.split_inclusive(';')
                .filter(|part| !part.starts_with("error\""))
                .collect()
        })
        .collect()
}

/// One request on a home with `machine`: Python's recorded answer with the
/// native event rows, and the native answer.
fn asked(home: &Home, machine: &[u8], method: &str, path: &str) -> (Value, Option<(u16, String)>) {
    let prepare = || {
        restore(home);
        std::fs::write(home.data.join("machine.yaml"), machine).unwrap();
    };
    let key = oracle::next_case();
    let inputs = json!([String::from_utf8_lossy(machine), method, path]);
    let mut saved = oracle::answer(&key, inputs, || {
        prepare();
        let (status, body) = python(home, method, path);
        // Other bodies hold a random key or a temporary path.
        let body = (status == 403).then_some(body);
        json!({"status": status, "body": body, "events": rows(home)})
    });
    prepare();
    // A failed API request may append the content-free web.api event.
    // Include all other files and directories in the comparison.
    let broken = BROKEN.contains(&machine);
    let log = home.data.join("logs/events.jsonl");
    let saved_data = || {
        let mut tree = common::data_tree(&home.data);
        tree.retain(|(path, _)| path != &log);
        tree
    };
    if broken {
        std::fs::create_dir_all(home.data.join("logs")).unwrap();
    }
    let before = broken.then(saved_data);
    let got = native(&front(home), method, path);
    if let Some(before) = before {
        assert_eq!(saved_data(), before, "{method} {path}");
    }
    saved["native_events"] = json!(rows(home));
    (saved, got)
}

/// One test: the front reads process-wide variables.
#[test]
fn the_guard_reads_the_role_as_python_does() {
    let home = prepare_setup(&Setup {
        id: "web-guard",
        cli: &[],
        files: &[(".plaintext", "")],
    });
    for machine in CORPORATE {
        for path in ["/api/jobs/search", "/api/tab-key"] {
            let (python, got) = asked(&home, machine.as_bytes(), "GET", path);
            let (status, body) = got.unwrap_or_else(|| panic!("{machine:?} {path}: forwarded"));
            assert_eq!(python["status"], status, "{machine:?} {path}: {body}");
            if path == "/api/jobs/search" {
                assert_eq!(status, 403, "{machine:?}");
                assert_eq!(python["body"], body, "{machine:?}");
                assert_eq!(python["events"], python["native_events"], "{machine:?}");
            }
        }
    }
    for machine in OTHER {
        let (python, got) = asked(&home, machine.as_bytes(), "GET", "/api/tab-key");
        let (status, body) = got.unwrap_or_else(|| panic!("{machine:?}: forwarded"));
        assert_eq!(python["status"], status, "{machine:?}: {body}");
        assert_eq!(status, 200, "{machine:?}");
        let (python, got) = asked(&home, machine.as_bytes(), "GET", "/api/jobs/search");
        let (status, body) = got.unwrap_or_else(|| panic!("{machine:?} search: forwarded"));
        assert_eq!(python["status"], status, "{machine:?} search: {body}");
        assert_ne!(status, 403, "{machine:?}");
    }
    for machine in LEFT
        .iter()
        .map(|s| s.as_bytes())
        .chain(REJECTED.iter().copied())
    {
        for (method, path) in [
            ("GET", "/api/jobs/search"),
            ("GET", "/api/tab-key"),
            ("POST", "/api/config"),
        ] {
            restore(&home);
            let file = home.data.join("machine.yaml");
            std::fs::write(&file, machine).unwrap();
            let state = front(&home);
            let before = common::data_tree(&home.data);
            let (status, body) = native(&state, method, path).expect("native response");
            assert_eq!(status, if method == "POST" { 400 } else { 500 });
            let line = std::str::from_utf8(machine).unwrap().lines().count();
            assert_eq!(
                serde_json::from_str::<Value>(&body).unwrap(),
                json!({"error":format!("error: machine.yaml, line {line}: invalid YAML for role (fix: restore it from a backup). Nothing was changed.")})
            );
            assert_eq!(before, common::data_tree(&home.data));
            std::fs::write(file, "role: personal\n").unwrap();
            assert_eq!(native(&state, "GET", "/api/tab-key").unwrap().0, 200);
        }
    }
    for machine in BROKEN {
        let text = String::from_utf8_lossy(machine);
        for (method, path) in [
            ("GET", "/api/jobs/search"),
            ("GET", "/api/tab-key"),
            ("POST", "/api/config"),
        ] {
            let (python, got) = asked(&home, machine, method, path);
            let (status, body) = got.unwrap_or_else(|| panic!("{text:?} {path}: forwarded"));
            let failed = python["status"].as_u64().unwrap_or_default();
            assert!(
                failed == 500 || (method == "POST" && failed == 400),
                "{text:?} {path}: {failed}"
            );
            assert_eq!(u64::from(status), failed, "{text:?} {path}: {body}");
            assert!(body.contains("machine.yaml cannot be read"), "{body}");
            assert_eq!(python["events"], python["native_events"], "{text:?} {path}");
        }
    }
}
