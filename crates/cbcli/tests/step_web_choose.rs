//! `POST /api/jobs/choose` and `/api/jobs/unchoose` on the native web front:
//! the answer bytes, the written files and the event rows equal the recorded
//! answers of the Python handler. A request the front forwards writes nothing.
#[path = "common/before_3344.rs"]
mod before_3344;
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

/// No offset: `generated_at` depends on the zone of the case.
const NOW: &str = "2026-11-20T23:30:00";
const TOKEN: &str = "synthetic-token";
const PORT: u16 = 4173;
const SERVE: &str = "import sys\nfrom careerbrew import server\ns = server.make_server(0, sys.argv[1])\nprint(s.server_address[1], flush=True)\ns.serve_forever()\n";

const CHOOSE: &str = "/api/jobs/choose";
const UNCHOOSE: &str = "/api/jobs/unchoose";

const PLAIN: (&str, &str) = (".plaintext", "");
const PERSONAL: (&str, &str) = ("machine.yaml", "role: personal\n");
const FIRST: (&str, &str) = (
    "career-ops/reports/001-zorblatt.md",
    "# Evaluation: Zorblatt Labs Inc. — Quibblefrost Engineer\n\n**Score:** 4.6/5\n**URL:** https://example.com/jobs/1\n",
);
const SECOND: (&str, &str) = (
    "career-ops/reports/002-example.md",
    "# Evaluation: Example Org — PROJECTZEBRA Lead\n\n**Score:** 3.9/5\n**URL:** https://example.com/jobs/2\n",
);
const THIRD: (&str, &str) = (
    "career-ops/reports/003-acme.md",
    "# Evaluation: AcmeSecretCustomer — Staff \"Quote\" Engineer\n\n**Score:** 3.1/5\n",
);
const UNSCORED: (&str, &str) = (
    "career-ops/reports/004-later.md",
    "# Evaluation: Later Co — Engineer\n",
);
const TWIN_A: (&str, &str) = (
    "career-ops/reports/005-twin-a.md",
    "# Evaluation: Twin Co — Engineer\n\n**Score:** 2.0/5\n",
);
const TWIN_B: (&str, &str) = (
    "career-ops/reports/005-twin-b.md",
    "# Evaluation: Other Twin — Engineer\n\n**Score:** 2.5/5\n",
);
const SPENT: (&str, &str) = (
    "career-ops/reports/006-spent.md",
    "# Evaluation: Spent Co — Engineer\n\n**Score:** 5/5\n",
);
/// The interview that spends this company's loop for the season.
const APPLICATIONS: (&str, &str) = (
    "jobs/applications.jsonl",
    "{\"company\": \"Spent Co\", \"tier\": \"target\", \"stage\": \"onsite\", \"at\": \"2026-10-01T12:00:00+00:00\"}\n",
);
/// A tracker row without a date still joins the pass rates.
const TRACKER: (&str, &str) = (
    "career-ops/data/applications.md",
    "| # | Date | Company | Role | Score | Status | Report | Notes |\n|---|---|---|---|---|---|---|---|\n| 1 | | Zorblatt Labs | Engineer | 4.6/5 | Applied | [1](reports/001-zorblatt.md) | |\n",
);
const LIVENESS: (&str, &str) = (
    "career-ops/data/liveness-checks.tsv",
    "url\tchecked_at\tresult\nhttps://example.com/jobs/2\t2026-11-19\texpired\n",
);
const PICKS: (&str, &str) = (
    "jobs/chosen.json",
    "{\"99\": \"dream\", \"2\": \"practice\"}",
);
const TERMS: (&str, &str) = ("sensitive-terms.txt", "Zorblatt\nQuibblefrost\n");

const FILLED: &[(&str, &str)] = &[
    PLAIN,
    PERSONAL,
    FIRST,
    SECOND,
    THIRD,
    UNSCORED,
    TWIN_A,
    TWIN_B,
    SPENT,
    APPLICATIONS,
    TRACKER,
    LIVENESS,
    PICKS,
    TERMS,
];

fn files(home: &Home) -> Vec<String> {
    let mut out = Vec::new();
    walk(&home.data, &home.data, &mut out);
    before_3344::files(home, &mut out, "web");
    out.sort();
    out
}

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

fn seal(home: &Home) {
    let keys = |create| {
        careerbrew_vault::synthetic::key_for_data(
            &home.data,
            std::path::Path::new(&home.key),
            create,
        )
    };
    std::fs::remove_file(home.data.join(".plaintext")).unwrap();
    let store = careerbrew_vault::store::Store::new(&home.data, true, &keys);
    careerbrew_vault::bulk::encrypt_all(&store).unwrap();
}

/// The status and body the Python handler answers.
fn python_post(home: &Home, zone: &str, path: &str, body: &str) -> (u16, String) {
    let mut cmd = Command::new(repo().join(".venv/bin/python"));
    cmd.args(["-c", SERVE, TOKEN]);
    base(&mut cmd, home);
    let mut child = cmd
        .env("TZ", zone)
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
        "POST {path} HTTP/1.0\r\nHost: 127.0.0.1:{port}\r\nX-Careerbrew-Token: {TOKEN}\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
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

/// The native front on this home. The variables are process-wide, so one
/// test runs every case.
fn front(home: &Home, zone: &str) -> State {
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
        ("TZ", zone.as_ref()),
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

/// The front's answer; None when it forwards the request.
fn ask(state: &State, path: &str, body: &str) -> Option<(u16, String)> {
    let request = Request {
        method: "POST".into(),
        target: path.into(),
        headers: vec![
            ("Host".into(), format!("127.0.0.1:{PORT}")),
            ("X-Careerbrew-Token".into(), TOKEN.into()),
            ("Content-Length".into(), body.len().to_string()),
        ],
        http09: false,
    };
    match state.handle(&request, body.as_bytes()) {
        Outcome::Answer(response) => {
            Some((response.status, String::from_utf8(response.body).unwrap()))
        }
        Outcome::Forward(_) => None,
    }
}

fn native_post(home: &Home, zone: &str, path: &str, body: &str) -> Option<(u16, String)> {
    ask(&front(home, zone), path, body)
}

/// Two picks sent at once both stay: the server runs one thread for each
/// connection.
fn at_once(home: &Home) {
    restore(home);
    let state = front(home, "UTC");
    let chosen = home.data.join("jobs/chosen.json");
    for round in 0..10 {
        std::fs::write(&chosen, PICKS.1).unwrap();
        let start = std::sync::Barrier::new(2);
        std::thread::scope(|scope| {
            for body in [
                r#"{"posting_id": "1", "tier": "dream"}"#,
                r#"{"posting_id": "3", "tier": "target"}"#,
            ] {
                let (state, start) = (&state, &start);
                scope.spawn(move || {
                    start.wait();
                    let (status, answer) = ask(state, CHOOSE, body).expect("served");
                    assert_eq!(status, 200, "{answer}");
                });
            }
        });
        let saved: Value = serde_json::from_slice(&std::fs::read(&chosen).unwrap()).unwrap();
        assert_eq!(saved["1"], "dream", "round {round}: {saved}");
        assert_eq!(saved["3"], "target", "round {round}: {saved}");
    }
}

/// Requests in turn on one copy of the home, each compared with Python.
fn same(home: &Home, zone: &str, sealed: bool, requests: &[(&str, &str, u16)]) {
    let prepare = || {
        restore(home);
        if sealed {
            seal(home);
        }
    };
    let key = oracle::next_case();
    let saved = oracle::answer(&key, json!([zone, sealed, requests]), || {
        prepare();
        let steps: Vec<Value> = requests
            .iter()
            .map(|(path, body, _)| {
                let (status, answer) = python_post(home, zone, path, body);
                json!({"path": path, "body": body, "status": status, "answer": answer,
                    "files": files(home), "events": events(home)})
            })
            .collect();
        json!(steps)
    });
    prepare();
    assert_eq!(saved.as_array().unwrap().len(), requests.len(), "{key}");
    for (step, (path, body, status)) in saved.as_array().unwrap().iter().zip(requests) {
        let label = format!("{key}: {path} {body}");
        assert_eq!(step["path"], *path, "{label}: stale record");
        assert_eq!(step["body"], *body, "{label}: stale record");
        assert_eq!(step["status"], *status, "{label}: Python's status");
        let (got, answer) =
            native_post(home, zone, path, body).unwrap_or_else(|| panic!("{label}: forwarded"));
        assert_eq!(got, *status, "{label}: {answer}");
        assert_eq!(step["answer"], answer, "{label}");
        assert_eq!(step["files"], json!(files(home)), "{label}: files");
        assert_eq!(step["events"], json!(events(home)), "{label}: events");
    }
}

/// Intentional difference (#3274): Python reports a 500 with the local path.
/// The choice is durable, so return it with a safe warning and log the page failure.
fn page_fails(home: &Home) {
    let body = r#"{"posting_id": "1", "tier": "dream"}"#;
    // Its owner may not write it, though the file is not read-only: the front
    // cannot tell before the write.
    let prepare = || {
        use std::os::unix::fs::PermissionsExt;
        restore(home);
        let page = home.data.join("out/strategy.md");
        std::fs::create_dir_all(page.parent().unwrap()).unwrap();
        std::fs::write(&page, "old\n").unwrap();
        std::fs::set_permissions(&page, std::fs::Permissions::from_mode(0o466)).unwrap();
    };
    // The message holds the data folder of this run.
    let portable = |text: String| text.replace(home.data.to_str().unwrap(), "<data>");
    let key = oracle::next_case();
    let saved = oracle::answer(&key, json!([CHOOSE, body]), || {
        prepare();
        let (status, answer) = python_post(home, "UTC", CHOOSE, body);
        json!({"status": status, "answer": portable(answer),
            "files": files(home), "events": events(home)})
    });
    assert_eq!(saved["status"], 500);
    assert!(saved["answer"]
        .as_str()
        .unwrap()
        .contains("<data>/out/strategy.md"));
    restore(home);
    // A directory blocks the write even for root. The recording used a read-only file.
    let page = home.data.join("out/strategy.md");
    std::fs::create_dir_all(&page).unwrap();
    let (status, answer) = native_post(home, "UTC", CHOOSE, body).expect("served");
    assert_eq!(status, 200, "{answer}");
    assert_eq!(
        serde_json::from_str::<Value>(&answer).unwrap(),
        json!({
            "chosen": {"99":"dream", "2":"practice", "1":"dream"},
            "warning": "Choice saved. The strategy page could not be written. Check write access and run `careerbrew jobs strategy`."
        })
    );
    assert!(page.is_dir());
    let mut expected = saved;
    let files_before = expected["files"].as_array_mut().unwrap();
    let index = files_before
        .iter()
        .position(|row| row.as_str().unwrap().starts_with("out/strategy.md "))
        .unwrap();
    assert_eq!(
        files_before.remove(index),
        file_line("out/strategy.md", b"old\n")
    );
    assert_eq!(expected["files"], json!(files(home)), "{key}: files");
    let rows = &mut expected["events"];
    rows[1] = json!(rows[1]
        .as_str()
        .unwrap()
        .replace("permissionerror", "isadirectoryerror"));
    rows[2] = json!(rows[2].as_str().unwrap().replace("error", "ok"));
    assert_eq!(*rows, json!(events(home)), "{key}: events");
}

/// The front forwards these, and leaves every file and the event log alone.
fn forwards(home: &Home, requests: &[(&str, &str)]) {
    restore(home);
    let before = files(home);
    for (path, body) in requests {
        assert_eq!(
            native_post(home, "UTC", path, body),
            None,
            "{path} {body}: served"
        );
        assert_eq!(files(home), before, "{path} {body}: wrote");
        assert!(events(home).is_empty(), "{path} {body}: logged");
    }
}

fn home(
    id: &'static str,
    cli: &'static [&'static [&'static str]],
    files: &'static [(&'static str, &'static str)],
) -> Home {
    prepare_setup(&Setup { id, cli, files })
}

#[test]
fn choose_and_unchoose_match_the_python_handler() {
    strict(NOW);
    at_once(&home("web-choose-at-once", &[], FILLED));
    let empty = home("web-choose-empty", &[], &[]);
    same(
        &empty,
        "UTC",
        false,
        &[
            (CHOOSE, r#"{"posting_id": "7", "tier": "dream"}"#, 404),
            (CHOOSE, r#"{"posting_id": "7", "tier": "best"}"#, 400),
            (CHOOSE, r#"{"posting_id": "7", "tier": 3}"#, 400),
            (CHOOSE, r#"{"tier": "dream"}"#, 404),
            (CHOOSE, r#"{"posting_id": "7"}"#, 404),
            (CHOOSE, "", 404),
            (UNCHOOSE, "{}", 404),
            (UNCHOOSE, r##"{"posting_id": "#007"}"##, 200),
            // `json.loads` reads -0 as the integer 0.
            (CHOOSE, r#"{"posting_id": -0, "tier": "dream"}"#, 404),
            (UNCHOOSE, r#"{"posting_id": -0}"#, 200),
            // Odd ids: missing, null, a number and an empty text.
            (UNCHOOSE, r#"{"tier": "dream"}"#, 404),
            (CHOOSE, r#"{"posting_id": null, "tier": "dream"}"#, 404),
            (UNCHOOSE, r#"{"posting_id": null}"#, 200),
            (UNCHOOSE, r#"{"posting_id": 12}"#, 200),
            (CHOOSE, r#"{"posting_id": "", "tier": "dream"}"#, 404),
            (UNCHOOSE, r#"{"posting_id": ""}"#, 200),
        ],
    );

    let init = home("web-choose-init", &[&["init"]], &[]);
    same(
        &init,
        "UTC",
        false,
        &[
            (CHOOSE, r#"{"posting_id": 7, "tier": "dream"}"#, 404),
            (UNCHOOSE, r#"{"posting_id": "7"}"#, 200),
        ],
    );

    let filled = home(
        "web-choose-filled",
        &[&["plugin", "add", "tests/fixtures/plugin-acme"]],
        FILLED,
    );
    let many: &[(&str, &str, u16)] = &[
        (CHOOSE, r#"{"posting_id": "1", "tier": "dream"}"#, 200),
        (CHOOSE, r##"{"posting_id": "#003", "tier": "target"}"##, 200),
        (CHOOSE, r#"{"posting_id": 2, "tier": "target"}"#, 200),
        (CHOOSE, r#"{"posting_id": "4", "tier": "dream"}"#, 400),
        (CHOOSE, r#"{"posting_id": "5", "tier": "dream"}"#, 400),
        (CHOOSE, r#"{"posting_id": "6", "tier": "dream"}"#, 400),
        (UNCHOOSE, r#"{"posting_id": "99"}"#, 200),
        (UNCHOOSE, r#"{"posting_id": "1"}"#, 200),
    ];
    same(&filled, "UTC", false, many);
    same(&filled, "America/New_York", false, &many[..2]);

    page_fails(&home("web-choose-page", &[], FILLED));

    let sealed = home("web-choose-sealed", &[], FILLED);
    same(&sealed, "UTC", true, many);

    let corporate = home(
        "web-choose-corporate",
        &[],
        &[PLAIN, ("machine.yaml", "role: corporate\n"), FIRST],
    );
    same(
        &corporate,
        "UTC",
        false,
        &[
            (CHOOSE, r#"{"posting_id": "1", "tier": "dream"}"#, 403),
            (UNCHOOSE, r#"{"posting_id": "1"}"#, 403),
        ],
    );

    // Quotes and other scripts in a typed id get Python's answer.
    same(
        &filled,
        "UTC",
        false,
        &[
            (CHOOSE, r#"{"posting_id": "1'", "tier": "dream"}"#, 404),
            (UNCHOOSE, r#"{"posting_id": "1\""}"#, 200),
            (CHOOSE, r#"{"posting_id": "é", "tier": "dream"}"#, 404),
            (UNCHOOSE, r#"{"posting_id": "é"}"#, 200),
        ],
    );

    restore(&filled);
    let before = files(&filled);
    assert_eq!(
        native_post(&filled, "UTC", CHOOSE, "[]"),
        Some((
            400,
            r#"{"error": "the request body must be a JSON object"}"#.into()
        ))
    );
    assert_eq!(files(&filled), before);
    assert_eq!(
        events(&filled),
        [r#"event": "web.act";route": "jobs.choose";status": "refused";"#]
    );

    forwards(
        &filled,
        &[(CHOOSE, r#"{"posting_id": "1", "tier": "dream", "n": 1.5}"#)],
    );
    same_saved_inputs();
    saved_measurement_commands_match_python();
    let damaged = home(
        "web-choose-damaged",
        &[],
        &[PLAIN, PERSONAL, FIRST, ("jobs/chosen.json", "[1]")],
    );
    // The web server owns this refusal and leaves the damaged selection alone.
    restore(&damaged);
    let before = files(&damaged);
    for path in [CHOOSE, UNCHOOSE] {
        let body = r#"{"posting_id": "1", "tier": "dream"}"#;
        let (status, answer) = native_post(&damaged, "UTC", path, body).expect("native refusal");
        assert_eq!(status, 409, "{path}: {answer}");
        assert!(
            answer.contains("the saved job choices are unavailable"),
            "{answer}"
        );
        assert_eq!(files(&damaged), before, "{path}: wrote");
    }
    let rows = events(&damaged);
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert!(
        rows.iter()
            .all(|row| row.contains("web.act") && row.contains("\"refused\"")),
        "{rows:?}"
    );
}

/// Replay selections with staff settings, company aliases, or source history.
fn same_saved_inputs() {
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("fixtures/web_choose_levels.json")).unwrap();
    assert_eq!(cases.len(), 4);
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let home = home("web-choose-levels", &[], &[]);
        for (rel, text) in case["home"].as_object().unwrap() {
            let path = home.data.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text.as_str().unwrap()).unwrap();
        }
        let state = front(&home, "UTC");
        for step in case["steps"].as_array().unwrap() {
            let (status, answer) = ask(
                &state,
                step["path"].as_str().unwrap(),
                step["body"].as_str().unwrap(),
            )
            .expect("the saved job choice is native");
            assert_eq!(status, 200, "{name}: {answer}");
            assert_eq!(answer, step["answer"].as_str().unwrap(), "{name}");
            for (rel, want) in step["files"].as_object().unwrap() {
                assert_eq!(
                    before_3344::recorded(
                        &std::fs::read_to_string(home.data.join(rel)).unwrap(),
                        "web"
                    ),
                    want.as_str().unwrap(),
                    "{name}: {rel}"
                );
            }
            let rows = std::fs::read_to_string(home.data.join("logs/events.jsonl")).unwrap();
            let events: Vec<Value> = rows
                .lines()
                .map(|line| {
                    let mut event: Value = serde_json::from_str(line).unwrap();
                    let fields = event.as_object_mut().unwrap();
                    for key in ["ts", "ms", "v"] {
                        fields.remove(key);
                    }
                    event
                })
                .collect();
            assert_eq!(json!(events), step["events"], "{name}: events");
        }
    }
}

fn saved_measurement_commands_match_python() {
    let case: Value =
        serde_json::from_str(include_str!("fixtures/web_jobs_measurements.json")).unwrap();
    let home = home("web-jobs-measurements", &[], &[PLAIN]);
    for (rel, text) in case["files"].as_object().unwrap() {
        let path = home.data.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text.as_str().unwrap()).unwrap();
    }
    let state = front(&home, case["zone"].as_str().unwrap());
    std::env::set_var("CAREERBREW_NOW", case["now"].as_str().unwrap());
    std::env::set_var("CAREERBREW_EVENTS", "off");
    let original_bin = std::env::var_os("CAREERBREW_NATIVE_BIN");
    std::env::set_var("CAREERBREW_NATIVE_BIN", BIN);
    let request = Request {
        method: "GET".into(),
        target: "/api/jobs/search".into(),
        headers: vec![
            ("Host".into(), format!("127.0.0.1:{PORT}")),
            ("X-Careerbrew-Token".into(), TOKEN.into()),
        ],
        http09: false,
    };
    let before = files(&home);
    let outcome = state.handle(&request, b"");
    if let Some(original) = original_bin {
        std::env::set_var("CAREERBREW_NATIVE_BIN", original);
    } else {
        std::env::remove_var("CAREERBREW_NATIVE_BIN");
    }
    let Outcome::Answer(answer) = outcome else {
        panic!("the saved study measurements handed over");
    };
    assert_eq!(answer.status, 200);
    // Only Rust shows the date a resource was checked (#768).
    let link = r#""link": "https://example.com/book""#;
    let recorded = case["answer"].as_str().unwrap();
    assert!(recorded.contains(&format!("{link}}}")));
    let want = recorded.replace(
        &format!("{link}}}"),
        &format!(r#"{link}, "checked": null}}"#),
    );
    // Intentional difference #3343: only the empty funnel's three rates change.
    let empty =
        r#""rates": {"applied-to-screen": 0.0, "screen-to-onsite": 0.0, "onsite-to-offer": 0.0}"#;
    assert!(want.contains(empty));
    let want = want.replacen(empty, &empty.replace("0.0", "null"), 1);
    assert_eq!(std::str::from_utf8(&answer.body).unwrap(), want);
    assert_eq!(files(&home), before);
}
