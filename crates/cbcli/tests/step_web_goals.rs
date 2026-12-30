//! `POST /api/goals` on the native web front: the answer bytes, the written
//! files and the event rows equal the recorded answers of the Python handler.
//! A request the front forwards writes nothing.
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

/// A Friday inside the work hours. No offset: the zone of the case reads it.
const NOW: &str = "2026-11-20T09:15:00";
const TOKEN: &str = "synthetic-token";
const PORT: u16 = 4173;
const SERVE: &str = "import sys\nfrom careerbrew import server\ns = server.make_server(0, sys.argv[1])\nprint(s.server_address[1], flush=True)\ns.serve_forever()\n";
const GOALS: &str = "/api/goals";

const PLAIN: (&str, &str) = (".plaintext", "");
const PERSONAL: (&str, &str) = ("machine.yaml", "role: personal\n");
const SETTINGS: (&str, &str) = (
    "settings.yaml",
    "work_start: '08:30'\nwork_end: '18:00'\nwork_days: [0, 1, 2, 3, 4]\n",
);
const SAVED: (&str, &str) = (
    "goals.yaml",
    "long_term:\n- {id: lead, text: Lead PROJECTZEBRA, by: null}\nqueue:\n- {id: old-exam, kind: custom, title: AcmeSecretCustomer exam, date: '2026-12-01', company: null, topics: [], minutes_per_day: 60, set_at: '2026-11-01T10:00:00+00:00'}\n- {id: someday, kind: learn, title: Zorblatt notes, date: null, company: null, topics: [evals], minutes_per_day: 30, set_at: '2026-11-02T10:00:00+00:00', note: kept}\nhistory:\n- {id: gone, kind: custom, title: Gone, replaced_at: '2026-10-01T00:00:00+00:00'}\n",
);
const TASKS: (&str, &str) = (
    "work/tasks.yaml",
    "tasks:\n- {id: t1, title: Ship the Quibblefrost design, impact: 5, urgency: 4, estimate_h: 1.5, status: open}\n- {id: t2, title: Review PROJECTZEBRA, impact: 3, urgency: 2, estimate_h: 0.5, status: open, due: '2026-11-20'}\n- {id: t3, title: Too big, impact: 1, urgency: 1, estimate_h: 40, status: open}\n",
);
const METRICS: (&str, &str) = (
    "metrics.jsonl",
    "{\"metric\": \"estimate_ratio\", \"value\": 1.25, \"task\": \"x\", \"source\": \"user\"}\n",
);
const YESTERDAY: (&str, &str) = (
    "day/plan-2026-11-19.json",
    "{\"day\": \"2026-11-19\", \"schedule\": [{\"task\": \"t3\"}, {\"task\": \"t1\"}]}",
);
const TERMS: (&str, &str) = ("sensitive-terms.txt", "Zorblatt\nQuibblefrost\n");

const FILLED: &[(&str, &str)] = &[
    PLAIN, PERSONAL, SETTINGS, SAVED, TASKS, METRICS, YESTERDAY, TERMS,
];

const UNKNOWN_COMPANY: &str =
    r#"{"upcoming": {"kind": "interview", "title": "x", "company": "Zorblatt"}}"#;
const UP_LEARN: &str = r#"{"upcoming": {"kind": "learn", "title": "  Quibblefrost   evals ", "date": "2026-12-04", "topics": ["AI Engineering", " ", "Zorblatt"], "minutes_per_day": 120}}"#;
/// The minutes as text: Python reads them with `int()`.
const UP_TEXT_MINUTES: &str = r#"{"upcoming": {"title": "x", "minutes_per_day": "90"}}"#;
const UP_PROMOTION: &str =
    r#"{"upcoming": {"kind": "promotion", "title": "Promotion case", "topics": []}}"#;
const UP_COMPANY: &str = r#"{"upcoming": {"kind": "interview", "title": "Loop", "date": "2026-12-20", "company": "Zorblatt"}}"#;
const UP_KNOWN_COMPANY: &str = r#"{"upcoming": {"kind": "interview", "title": "Loop", "date": "2026-12-20", "company": "gitlab"}}"#;
const UP_SEARCH: &str = r#"{"upcoming": {"kind": "job-search", "title": "Zörblatt — new job", "date": "", "company": " ", "extra": 1}}"#;
const UP_INTERVIEW: &str =
    r#"{"upcoming": {"kind": "interview", "title": "Onsite PROJECTZEBRA", "date": "2026-11-20"}}"#;
const UP_NONE: &str = r#"{"upcoming": null}"#;
const QUEUE: &str = r#"{"queue": [{"id": "someday", "title": "Same Slug!", "minutes_per_day": 10}, {"title": "same slug", "kind": "promotion", "date": "2027-01-04"}, {"id": "someday", "title": "Third", "set_at": "2026-01-01T00:00:00+00:00"}]}"#;
const QUEUE_EMPTY: &str = r#"{"queue": []}"#;
const LONG: &str = r#"{"long_term": [{"text": "  Staff   engineer at Zorblatt  "}, {"text": ""}, {"id": "keep", "text": "Ünïcode Quibblefrost", "by": "2027-06-01"}, {}]}"#;
const LONG_EMPTY: &str = r#"{"long_term": []}"#;

/// A file from before the queue: one `upcoming` goal.
const LEGACY: (&str, &str) = (
    "goals.yaml",
    "upcoming: {id: old-exam, kind: custom, title: Zorblatt exam, date: '2026-12-01', company: null, topics: [], minutes_per_day: 60, set_at: '2026-11-01T10:00:00+00:00'}\n",
);
/// 22 history rows: a save keeps the last 20.
const LONG_HISTORY: (&str, &str) = (
    "goals.yaml",
    concat!(
    "queue:\n- {id: now, kind: custom, title: Quibblefrost, date: '2026-12-01', company: null, topics: [], minutes_per_day: 60, set_at: '2026-11-01T10:00:00+00:00'}\nhistory:\n",
    "- {id: h01, kind: custom, title: Old 1, replaced_at: '2026-10-01T00:00:00+00:00'}\n",
    "- {id: h02, kind: custom, title: Old 2, replaced_at: '2026-10-01T00:00:00+00:00'}\n",
    "- {id: h03, kind: custom, title: Old 3, replaced_at: '2026-10-01T00:00:00+00:00'}\n",
    "- {id: h04, kind: custom, title: Old 4, replaced_at: '2026-10-01T00:00:00+00:00'}\n",
    "- {id: h05, kind: custom, title: Old 5, replaced_at: '2026-10-01T00:00:00+00:00'}\n",
    "- {id: h06, kind: custom, title: Old 6, replaced_at: '2026-10-01T00:00:00+00:00'}\n",
    "- {id: h07, kind: custom, title: Old 7, replaced_at: '2026-10-01T00:00:00+00:00'}\n",
    "- {id: h08, kind: custom, title: Old 8, replaced_at: '2026-10-01T00:00:00+00:00'}\n",
    "- {id: h09, kind: custom, title: Old 9, replaced_at: '2026-10-01T00:00:00+00:00'}\n",
    "- {id: h10, kind: custom, title: Old 10, replaced_at: '2026-10-01T00:00:00+00:00'}\n",
    "- {id: h11, kind: custom, title: Old 11, replaced_at: '2026-10-01T00:00:00+00:00'}\n",
    "- {id: h12, kind: custom, title: Old 12, replaced_at: '2026-10-01T00:00:00+00:00'}\n",
    "- {id: h13, kind: custom, title: Old 13, replaced_at: '2026-10-01T00:00:00+00:00'}\n",
    "- {id: h14, kind: custom, title: Old 14, replaced_at: '2026-10-01T00:00:00+00:00'}\n",
    "- {id: h15, kind: custom, title: Old 15, replaced_at: '2026-10-01T00:00:00+00:00'}\n",
    "- {id: h16, kind: custom, title: Old 16, replaced_at: '2026-10-01T00:00:00+00:00'}\n",
    "- {id: h17, kind: custom, title: Old 17, replaced_at: '2026-10-01T00:00:00+00:00'}\n",
    "- {id: h18, kind: custom, title: Old 18, replaced_at: '2026-10-01T00:00:00+00:00'}\n",
    "- {id: h19, kind: custom, title: Old 19, replaced_at: '2026-10-01T00:00:00+00:00'}\n",
    "- {id: h20, kind: custom, title: Old 20, replaced_at: '2026-10-01T00:00:00+00:00'}\n",
    "- {id: h21, kind: custom, title: Old 21, replaced_at: '2026-10-01T00:00:00+00:00'}\n",
    "- {id: h22, kind: custom, title: Old 22, replaced_at: '2026-10-01T00:00:00+00:00'}\n",
    ),
);
/// Two goals on one date: the first in the queue is current.
const SAME_DATE: &str = r#"{"queue": [{"title": "Zorblatt second", "date": "2026-12-04"}, {"title": "Quibblefrost first", "date": "2026-12-04", "kind": "learn"}]}"#;

/// Compact and week dates, in each body that holds a date.
const COMPACT_LONG: &str = r#"{"long_term": [{"text": "Staff engineer", "by": "20270601"}, {"text": "Lead", "by": "2027-W22-3"}, {"text": "Mentor", "by": 20270601}, {"text": "Coach", "by": "20261204é"}]}"#;
const COMPACT_QUEUE: &str = r#"{"queue": [{"title": "First", "date": "20261204"}, {"title": "Second", "date": "2026-W50-1"}]}"#;
const COMPACT_UP: &str = r#"{"upcoming": {"kind": "learn", "title": "Evals", "date": "2026W501"}}"#;

const ALL: &[&str] = &[
    LONG,
    UP_LEARN,
    UP_LEARN,
    UP_SEARCH,
    UP_INTERVIEW,
    UP_NONE,
    QUEUE,
    LONG_EMPTY,
    QUEUE_EMPTY,
];

fn files(home: &Home) -> Vec<String> {
    let mut out = observed_files(home);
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

/// Requests in turn on one copy of the home, each compared with Python.
fn same(home: &Home, zone: &str, sealed: bool, requests: &[&str]) {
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
            .map(|body| {
                let (status, answer) = python_post(home, zone, GOALS, body);
                json!({"body": body, "status": status, "answer": answer,
                    "files": files(home), "events": events(home)})
            })
            .collect();
        json!(steps)
    });
    prepare();
    assert_eq!(saved.as_array().unwrap().len(), requests.len(), "{key}");
    for (step, body) in saved.as_array().unwrap().iter().zip(requests) {
        let label = format!("{key}: {body}");
        assert_eq!(step["body"], *body, "{label}: stale record");
        assert_eq!(step["status"], 200, "{label}: Python's status");
        let (got, answer) =
            native_post(home, zone, GOALS, body).unwrap_or_else(|| panic!("{label}: forwarded"));
        assert_eq!(got, 200, "{label}: {answer}");
        // #816: delivery earns a larger bonus than design for the shipment.
        let mut expected = step["answer"]
            .as_str()
            .unwrap()
            .replace(
                "closes promotion gap ; impact 5",
                "closes promotion gap delivery; impact 5",
            )
            .replace(
                "closes promotion gap ; impact 3",
                "closes promotion gap collaboration; impact 3",
            );
        let mut written = files(home);
        let mut logged = events(home);
        if key == "goal_saves_match_the_python_handler#14" && *body == UP_NONE {
            // Intentional difference #3337: on Nov 20 the ten-minute
            // custom goal keeps the lesson. Two tasks start 30 min earlier.
            let old: Value = serde_json::from_str(&expected).unwrap();
            let start = expected.find(r#"{"task": "goal:exercise""#).unwrap();
            let lesson = expected.find(r#"{"task": "goal:lesson""#).unwrap();
            expected.replace_range(start..lesson, "");
            for (was, now) in [
                ("09:45", "09:15"),
                ("09:55", "09:25"),
                ("10:00", "09:30"),
                ("11:52", "11:22"),
                ("11:57", "11:27"),
                ("12:34", "12:04"),
            ] {
                expected = expected.replace(&format!("T{was}+"), &format!("T{now}+"));
            }
            let path = "day/plan-2026-11-20.json";
            let mut stored: Value =
                serde_json::from_slice(&std::fs::read(home.data.join(path)).unwrap()).unwrap();
            let page: Value = serde_json::from_str(&expected).unwrap();
            assert_eq!(stored["schedule"], page["plan"]["schedule"]);
            stored["schedule"] = old["plan"]["schedule"].clone();
            let original = careerbrew_vault::json_yaml::json_write(
                &careerbrew_setup::value::to_canon(&stored),
            )
            .unwrap();
            *written
                .iter_mut()
                .find(|line| line.starts_with(path))
                .unwrap() = file_line(path, original.as_bytes());
            let event = logged
                .iter_mut()
                .rev()
                .find(|row| row.contains("day.plan"))
                .unwrap();
            assert!(event.contains(r#"tasks": 3;"#));
            *event = event.replace(r#"tasks": 3;"#, r#"tasks": 5;"#);
        }
        if key == "goal_saves_match_the_python_handler#18" {
            // #2831 replaces only this subscription error with a repair.
            const OLD: &str = r#""ics: SecretError""#;
            const NEW: &str = r#""item 1 could not be read (SecretError). Subscribe again or remove item 1 from day/calendars.yaml.""#;
            expected = expected.replacen(OLD, NEW, 1);

            // Intentional difference #3364. Both requests here place only
            // study blocks. Check the qualifier in the reply and saved file.
            const NOTE: &str = " (study time not confirmed)";
            for reason in [
                "your learning topics",
                "so mistakes do not repeat",
                "your promotion case",
            ] {
                expected = expected.replace(
                    &format!(r#""reason": "{reason}""#),
                    &format!(r#""reason": "{reason}{NOTE}""#),
                );
            }
            let path = "day/plan-2026-11-20.json";
            let plan = std::fs::read_to_string(home.data.join(path)).unwrap();
            let page: Value = serde_json::from_str(&expected).unwrap();
            let stored: Value = serde_json::from_str(&plan).unwrap();
            assert_eq!(stored["schedule"], page["plan"]["schedule"]);
            assert!(plan.contains(NEW), "{label}: missing saved repair");
            let original = plan.replacen(NEW, OLD, 1).replace(NOTE, "");
            let row = written
                .iter_mut()
                .find(|line| line.starts_with("day/plan-2026-11-20.json "))
                .unwrap();
            *row = file_line(path, original.as_bytes());
        }
        assert_eq!(expected, answer, "{label}");
        assert_eq!(step["files"], json!(written), "{label}: files");
        assert_eq!(step["events"], json!(logged), "{label}: events");
    }
}

/// The front forwards these, and leaves every file and the event log alone.
fn forwards(home: &Home, requests: &[&str]) {
    restore(home);
    let before = files(home);
    for body in requests {
        assert_eq!(
            native_post(home, "UTC", GOALS, body),
            None,
            "{body}: served"
        );
        assert_eq!(files(home), before, "{body}: wrote");
        assert!(events(home).is_empty(), "{body}: logged");
    }
}

fn home(
    id: &'static str,
    cli: &'static [&'static [&'static str]],
    files: &'static [(&'static str, &'static str)],
) -> Home {
    prepare_setup(&Setup { id, cli, files })
}

/// The plan file cannot be written after `goals.yaml` is saved: the front
/// answers 500 and does not forward, so the change never runs twice.
fn plan_write_fails(home: &Home) {
    restore(home);
    std::fs::create_dir_all(home.data.join("day/plan-2026-11-20.json")).unwrap();
    let before = std::fs::read(home.data.join("goals.yaml")).unwrap();
    let (status, answer) = native_post(home, "UTC", GOALS, UP_LEARN).expect("forwarded");
    assert_eq!(status, 500, "{answer}");
    assert_ne!(std::fs::read(home.data.join("goals.yaml")).unwrap(), before);
    let rows = events(home);
    let count = |name: &str| rows.iter().filter(|row| row.contains(name)).count();
    assert_eq!(count("goals.update"), 1, "{rows:?}");
    assert_eq!(count("day.plan"), 0, "{rows:?}");
}

/// Long-term goals and a job-hunt queue in one request on a work machine:
/// Python saves the goals, then refuses the queue.
fn a_refused_queue_keeps_the_sent_long_term_goals(home: &Home) {
    const BOTH: &str = r#"{"long_term": [{"text": "Staff engineer"}], "queue": [{"kind": "interview", "title": "Loop", "date": "20261220"}]}"#;
    restore(home);
    let key = oracle::next_case();
    let saved = oracle::answer(&key, json!(BOTH), || {
        restore(home);
        let (status, answer) = python_post(home, "UTC", GOALS, BOTH);
        json!({"status": status, "answer": answer, "files": files(home), "events": events(home)})
    });
    restore(home);
    let (status, answer) = native_post(home, "UTC", GOALS, BOTH).expect("forwarded");
    assert_eq!(saved["status"], status, "{answer}");
    assert_eq!(saved["answer"], answer);
    assert_eq!(saved["files"], json!(files(home)));
    assert_eq!(saved["events"], json!(events(home)));
    let text = std::fs::read_to_string(home.data.join("goals.yaml")).unwrap();
    assert!(text.contains("Staff engineer"), "{text}");
}

/// A save that fails after its write began answers 500 and is never handed to
/// Python, which would write it again.
fn a_write_that_fails_after_it_began_does_not_forward(home: &Home) {
    // The open fails after the append is marked as started.
    restore(home);
    std::fs::create_dir_all(home.data.join("teach")).unwrap();
    std::os::unix::fs::symlink("no-folder/rows", home.data.join("teach/feedback.jsonl")).unwrap();
    let (status, answer) = native_post(home, "UTC", "/api/teach/feedback", r#"{"text": "x"}"#)
        .expect("forwarded after a write");
    assert_eq!(status, 500, "{answer}");

    // Every write lands, then reports an error.
    restore(home);
    std::env::set_var("CAREERBREW_RUST13_WRITE_TRACE", &home.data);
    for body in [
        r#"{"key": "serve_port", "value": "9100"}"#,
        r#"{"key": "telemetry_consent", "value": "no"}"#,
    ] {
        let got = native_post(home, "UTC", "/api/config", body);
        std::env::remove_var("CAREERBREW_RUST13_WRITE_TRACE");
        let (status, answer) = got.expect("forwarded after a write");
        assert_eq!(status, 500, "{body}: {answer}");
        std::env::set_var("CAREERBREW_RUST13_WRITE_TRACE", &home.data);
    }
    std::env::remove_var("CAREERBREW_RUST13_WRITE_TRACE");
}

/// A queue saved without `set_at` under a stored title keeps that day, so an
/// edit never restarts a `grow` ramp.
fn a_queue_save_keeps_the_day_a_goal_was_set() {
    const GROW: &[(&str, &str)] = &[
        PLAIN,
        PERSONAL,
        (
            "goals.yaml",
            "queue:\n- {id: g, kind: grow, title: Grow, set_at: '2026-01-05T09:00:00+00:00'}\n",
        ),
    ];
    let home = home("web-goals-grow", &[], GROW);
    restore(&home);
    let body = json!({"queue": [{"kind": "grow", "title": "Grow", "minutes_per_day": 60}]});
    let (status, answer) =
        native_post(&home, "UTC", GOALS, &body.to_string()).expect("served natively");
    assert_eq!(status, 200, "{answer}");
    let saved = std::fs::read_to_string(home.data.join("goals.yaml")).unwrap();
    assert!(saved.contains("2026-01-05T09:00:00+00:00"), "{saved}");
}

// Intentional Python difference (#1928). Even a direct POST must preserve the current goal.
fn past_goal_dates_leave_the_queue_alone() {
    const SAVED: &str = "queue:\n- {id: old, title: Old, kind: learn, date: '2026-11-01', minutes_per_day: 30}\n- {id: soon, title: Soon, kind: learn, date: '2026-12-01', minutes_per_day: 30}\n";
    let h = home(
        "past-web-goals",
        &[],
        &[PLAIN, PERSONAL, ("goals.yaml", SAVED)],
    );
    restore(&h);
    let expired = json!({"title":"Wrong year", "kind":"learn", "date":"20251120"});
    for body in [
        json!({"upcoming":expired}),
        json!({"queue":[expired]}),
        json!({"queue":[expired], "long_term":[{"text":"Later"}]}),
    ] {
        let (code, answer) = native_post(&h, "UTC", GOALS, &body.to_string()).unwrap();
        assert_eq!(code, 400, "{answer}");
        assert!(
            answer.contains("2025-11-20") && answer.contains("today"),
            "{answer}"
        );
        assert_eq!(
            std::fs::read_to_string(h.data.join("goals.yaml")).unwrap(),
            SAVED
        );
    }
    // A saved goal that expired must not block adding today's goal.
    let body = json!({"queue":[
        {"id":"old","title":"Old","kind":"learn","date":"2026-11-01","minutes_per_day":30},
        {"title":"Today","kind":"learn","date":"2026-11-20"}
    ]});
    let (code, answer) = native_post(&h, "UTC", GOALS, &body.to_string()).unwrap();
    assert_eq!(code, 200, "{answer}");
    let saved = || std::fs::read_to_string(h.data.join("goals.yaml")).unwrap();
    // An expired goal may get a new name.
    let body = json!({"queue":[
        {"id":"old","title":"New name","kind":"learn","date":"2026-11-01","minutes_per_day":30}
    ]});
    let (code, answer) = native_post(&h, "UTC", GOALS, &body.to_string()).unwrap();
    assert_eq!(code, 200, "{answer}");
    let goals = saved();
    for kept in ["id: old", "title: New name", "2026-11-01"] {
        assert!(goals.contains(kept), "{kept}: {goals}");
    }
}

fn short_interview_fits_the_saved_day() {
    // Intentional difference from Python (#3337): four ten-minute blocks
    // cannot fit in half an hour. The page and the saved day must agree.
    let short = home("web-short-interview", &[], &[PLAIN, PERSONAL]);
    let view = front(&short, "UTC");
    std::env::set_var("CAREERBREW_NOW", "2026-11-20T08:00:00");
    let body = json!({"queue":[{"kind":"interview","title":"Interview","minutes_per_day":30}]});
    let (status, reply) = ask(&view, GOALS, &body.to_string()).unwrap();
    assert_eq!(status, 200, "{reply}");
    let page: Value = serde_json::from_str(&reply).unwrap();
    let saved: Value = serde_json::from_slice(
        &std::fs::read(short.data.join("day/plan-2026-11-20.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(page["plan"]["schedule"], saved["schedule"]);
    let blocks: Vec<_> = saved["schedule"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|b| b["goal"] == true)
        .collect();
    assert_eq!(blocks.len(), 3);
    for block in blocks {
        let time = |key: &str| {
            chrono::NaiveTime::parse_from_str(&block[key].as_str().unwrap()[11..16], "%H:%M")
                .unwrap()
        };
        assert_eq!((time("end") - time("start")).num_minutes(), 10);
    }
}

fn plan_keeps_the_offset_from_before_the_clock_change() {
    const FALL_BACK: &[(&str, &str)] = &[
        PLAIN,
        PERSONAL,
        (
            "settings.yaml",
            "work_start: '01:00'\nwork_end: '08:00'\nwork_days: [6]\n",
        ),
    ];
    const SPRING_FORWARD: &[(&str, &str)] = &[
        PLAIN,
        PERSONAL,
        (
            "settings.yaml",
            "work_start: '01:45'\nwork_end: '08:00'\nwork_days: [6]\n",
        ),
    ];
    for (day, start, end, settings) in [
        ("2026-11-01", "01:00-04:00", "01:30-04:00", FALL_BACK),
        ("2027-03-14", "01:45-05:00", "02:15-05:00", SPRING_FORWARD),
    ] {
        let home = home("web-goals-clock-change", &[], settings);
        let state = front(&home, "America/New_York");
        std::env::set_var("CAREERBREW_NOW", format!("{day}T00:30:00"));
        let body = json!({"queue": [{"title": "Review graphs", "kind": "learn", "date": day, "minutes_per_day": 30}]});
        let (status, answer) = ask(&state, GOALS, &body.to_string()).expect("goal save forwarded");
        assert_eq!(status, 200, "{day}: {answer}");
        let answer: Value = serde_json::from_str(&answer).unwrap();
        let stored =
            std::fs::read_to_string(home.data.join(format!("day/plan-{day}.json"))).unwrap();
        let stored: Value = serde_json::from_str(&stored).unwrap();
        assert_eq!(answer["plan"]["schedule"], stored["schedule"]);
        let study = &stored["schedule"][0];
        assert_eq!(study["goal"], true);
        assert_eq!(study["start"], format!("{day}T{start}"));
        assert_eq!(study["end"], format!("{day}T{end}"));
    }
}

#[test]
fn goal_saves_match_the_python_handler() {
    strict(NOW);
    let empty = home("web-goals-empty", &[], &[]);
    same(&empty, "UTC", false, ALL);
    let init = home("web-goals-init", &[&["init"]], &[]);
    same(&init, "UTC", false, ALL);
    let filled = home("web-goals-filled", &[], FILLED);
    same(&filled, "UTC", false, ALL);
    same(&filled, "America/New_York", false, &[UP_LEARN, LONG, QUEUE]);
    let sealed = home("web-goals-sealed", &[], FILLED);
    same(&sealed, "UTC", true, ALL);
    plan_write_fails(&filled);
    short_interview_fits_the_saved_day();
    plan_keeps_the_offset_from_before_the_clock_change();
    a_queue_save_keeps_the_day_a_goal_was_set();
    past_goal_dates_leave_the_queue_alone();
    let legacy = home("web-goals-legacy", &[], &[PLAIN, PERSONAL, LEGACY]);
    same(&legacy, "UTC", false, &[LONG, UP_LEARN]);
    same(&legacy, "UTC", false, &[UP_NONE]);
    let history = home("web-goals-history", &[], &[PLAIN, PERSONAL, LONG_HISTORY]);
    same(&history, "UTC", false, &[LONG, UP_LEARN]);
    same(&history, "UTC", false, &[UP_LEARN, UP_NONE]);
    same(
        &empty,
        "UTC",
        false,
        &[SAME_DATE, UP_LEARN, SAME_DATE, UP_NONE],
    );
    // A company interview goal reads that company's loop for its study blocks.
    same(&filled, "UTC", false, &[UP_COMPANY, UP_KNOWN_COMPANY]);
    // A changed goal replans at once and keeps the old one in history.
    same(&empty, "UTC", false, &[UP_LEARN, UP_PROMOTION]);
    same(
        &filled,
        "UTC",
        false,
        &[COMPACT_LONG, COMPACT_QUEUE, COMPACT_UP],
    );
    // A plugin's sources are inputs of the day plan.
    let plugin = home(
        "web-goals-plugin",
        &[&["plugin", "add", "tests/fixtures/plugin-acme"]],
        FILLED,
    );
    same(&plugin, "UTC", false, &[LONG, LONG_EMPTY]);
    same(&plugin, "UTC", false, &[UP_LEARN, QUEUE, UP_NONE]);
    let corporate = home(
        "web-goals-corporate",
        &[],
        &[PLAIN, ("machine.yaml", "role: corporate\n")],
    );
    same(&corporate, "UTC", false, &[UP_LEARN, LONG]);
    a_refused_queue_keeps_the_sent_long_term_goals(&corporate);
    a_write_that_fails_after_it_began_does_not_forward(&filled);

    // `0` turns the extra knowledge files off, and the front still plans.
    // Any other value goes to Python.
    restore(&filled);
    std::env::set_var("CAREERBREW_EXTRA_KNOWLEDGE", "0");
    let served = native_post(&filled, "UTC", GOALS, UP_KNOWN_COMPANY);
    assert_eq!(served.expect("forwarded").0, 200);
    std::env::set_var("CAREERBREW_EXTRA_KNOWLEDGE", "1");
    forwards(&filled, &[UP_KNOWN_COMPANY]);
    std::env::remove_var("CAREERBREW_EXTRA_KNOWLEDGE");

    // A job-hunt goal on a work machine gets Python's refusal, and no write.
    for request in [UP_SEARCH, UP_INTERVIEW] {
        restore(&corporate);
        let goals = std::fs::read(corporate.data.join("goals.yaml")).ok();
        let (status, answer) =
            native_post(&corporate, "UTC", GOALS, request).expect("refusal handed over");
        assert_eq!(status, 400, "{answer}");
        assert!(
            answer.contains("Set them on your personal machine"),
            "{answer}"
        );
        assert_eq!(std::fs::read(corporate.data.join("goals.yaml")).ok(), goals);
    }
    restore(&filled);
    let before = files(&filled);
    assert_eq!(
        native_post(&filled, "UTC", GOALS, "[]"),
        Some((
            400,
            r#"{"error": "the request body must be a JSON object"}"#.into()
        ))
    );
    assert_eq!(files(&filled), before);
    assert_eq!(
        events(&filled),
        [r#"event": "web.act";route": "goals";status": "refused";"#]
    );

    forwards(
        &filled,
        &[
            "{}",
            r#"{"upcoming": null, "long_term": []}"#,
            r#"{"upcoming": {"title": ""}}"#,
            r#"{"upcoming": {"title": "x", "kind": "bad"}}"#,
            r#"{"upcoming": {"title": "x", "date": "soon"}}"#,
            r#"{"upcoming": {"title": "x", "minutes_per_day": 9}}"#,
            r#"{"queue": [{"title": "x"}, {"title": "X"}]}"#,
            r#"{"queue": null}"#,
            r#"{"long_term": [{"text": "x", "by": "soon"}]}"#,
            // chrono reads these; Python refuses them.
            r#"{"long_term": [{"text": "x", "by": " 2026-1-05"}]}"#,
            r#"{"long_term": [{"text": "x", "by": "+2026-1-05"}]}"#,
            r#"{"long_term": [{"text": "x", "by": "2026- 1-05"}]}"#,
            r#"{"long_term": [{"text": "x", "by": "0000-01-05"}]}"#,
            r#"{"upcoming": {"title": "x", "date": "+2026-1-05"}}"#,
            r#"{"long_term": ["x"]}"#,
        ],
    );
    // A company with no saved interview rounds is planned natively too.
    same(&filled, "UTC", false, &[UNKNOWN_COMPANY]);
    let calendar = home(
        "web-goals-calendar",
        &[],
        &[
            PLAIN,
            PERSONAL,
            (
                "day/calendars.yaml",
                "calendars:\n- {kind: ics, url: x.ics}\n",
            ),
        ],
    );
    let projects = home(
        "web-goals-projects",
        &[],
        &[PLAIN, PERSONAL, ("work/projects.yaml", "projects: {}\n")],
    );
    let ladder = home(
        "web-goals-ladder",
        &[],
        &[PLAIN, PERSONAL, ("settings.yaml", "target_level: staff\n")],
    );
    for home in [&calendar, &projects, &ladder] {
        same(home, "UTC", false, &[UP_LEARN, QUEUE]);
    }
    // A subscribed calendar: its link is a secret reference, here a variable.
    let mut linked = home(
        "web-goals-linked-calendar",
        &[],
        &[
            PLAIN,
            PERSONAL,
            (
                "day/calendars.yaml",
                "calendars:\n- {kind: ics, url: 'env:SYNTH_ICS_LINK'}\n",
            ),
            (
                "linked.ics",
                "BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:a\nDTSTART:20261120T100000Z\nDTEND:20261120T110000Z\nSUMMARY:Synthetic review\nEND:VEVENT\nEND:VCALENDAR\n",
            ),
        ],
    );
    let link = format!("file://{}", linked.data.join("linked.ics").display());
    with_env(&mut linked, "SYNTH_ICS_LINK", &link);
    std::env::set_var("SYNTH_ICS_LINK", &link);
    same(&linked, "UTC", false, &[UP_LEARN]);
    std::env::remove_var("SYNTH_ICS_LINK");
    // A goal save replans with an older task whose due date is no date.
    let old_due = home(
        "web-goals-old-due",
        &[],
        &[
            PLAIN,
            PERSONAL,
            SETTINGS,
            (
                "work/tasks.yaml",
                "tasks:\n- {id: t1, title: Legacy words, impact: 5, urgency: 4, estimate_h: 1, status: open, due: notadate}\n",
            ),
        ],
    );
    same(&old_due, "UTC", false, &[UP_LEARN]);
    same(&filled, "UTC", false, &[UP_TEXT_MINUTES]);
}
