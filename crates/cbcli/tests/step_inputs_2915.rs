//! Five inputs that still reached Python (#2915): a source ref outside ASCII,
//! a long-term goal dated in YAML (`goals remove` and the Goals page), a
//! `--status` outside ASCII, and a `~name` path in `learn start`.
mod common;
#[allow(dead_code)]
#[path = "common/oracle.rs"]
mod oracle;

use careerbrew_vault::transfer::Context;
use careerbrew_web::http::Request;
use careerbrew_web::server::{Outcome, State};
use common::{
    base, keep, mark_test_owner, native_checkout, normalize, observe, repo, restore, still, strict,
    walk, with_env, Home, Setup, Side, BIN,
};
use oracle::{assert_same, prepare_setup};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Command, Stdio};

const NOW: &str = "2026-11-20T09:15:00";
const TOKEN: &str = "synthetic-token";
const PORT: u16 = 4173;
const SERVE: &str = "import sys\nfrom careerbrew import server\ns = server.make_server(0, sys.argv[1])\nprint(s.server_address[1], flush=True)\ns.serve_forever()\n";

const PLAIN: (&str, &str) = (".plaintext", "");
const PERSONAL: (&str, &str) = ("machine.yaml", "role: personal\n");
const DATED: (&str, &str) = (
    "goals.yaml",
    "long_term:\n- {id: lead, text: Lead a team, by: 2027-06-01}\n- {id: talk, text: Give a talk, by: 2027-06-01 10:30:00.5Z}\nqueue:\n- {id: g, kind: job-search, title: Grow at work, topics: []}\n- {id: p, kind: promotion, title: Promotion case, topics: []}\n",
);

#[test]
fn a_source_ref_outside_ascii_matches_python() {
    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "source-outside-ascii",
        cli: &[
            &["work", "project", "add", "demo"],
            &["work", "project", "source", "demo", "doc", "été-notes"],
        ],
        files: &[
            PLAIN,
            ("sensitive-terms.txt", "Zorblatt\n"),
            ("notes/résumé.md", "synthetic\n"),
        ],
    });
    // The temporary folder and the project's id are new in each recording.
    let root = home._dir.path().to_str().unwrap().to_owned();
    home.aliases.push((root, "<root>"));
    let ledger = home.data.join("work/projects.yaml");
    let saved = std::fs::read_to_string(&ledger).unwrap();
    let id = regex::Regex::new(r"(?m)^( +incarnation_id: ).*$").unwrap();
    let saved = id.replace(&saved, "${1}abcdefabcdefabcdefabcdefabcdefab");
    std::fs::write(&ledger, saved.as_bytes()).unwrap();
    keep(&home);
    let file = home.data.join("notes/résumé.md");
    let file = file.to_str().unwrap();
    for (kind, reference) in [
        ("doc", "notes/résumé.md"),
        ("doc", file),
        ("doc", "été-notes"),
        ("doc", "https://docs.example.com/dépôt"),
        ("doc", "Zorblatt-é"),
        ("repo", "équipe/dépôt"),
        ("repo", "https://github.com/équipe/dépôt"),
        ("repo", "https://github.com/équipe/dépôt/issues/1"),
        ("chat", "#équipe"),
        ("url", "https://example.com/é a"),
        ("tracker", "PROJ-١"),
    ] {
        let args = &["work", "project", "source", "demo", kind, reference];
        let label = if reference == file {
            "the absolute file"
        } else {
            reference
        };
        assert_same(&home, args, true, label);
    }
}

#[test]
fn goals_remove_keeps_a_yaml_date() {
    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "goals-remove-dated",
        cli: &[],
        files: &[PLAIN, DATED],
    });
    native_checkout(&mut home);
    with_env(&mut home, "CAREERBREW_TEST_OWNER", "1");
    mark_test_owner(&home._dir.path().join("snap/data"));
    for name in ["Grow at work", "Promotion case", "nothing"] {
        assert_same(&home, &["goals", "remove", name], true, name);
    }
}

fn python_status(home: &Home, args: &[&str]) -> Value {
    said(common::python(home, args).env("CAREERBREW_NATIVE", "off"))
}

/// The exit code, stdout and the last line of stderr.
fn said(cmd: &mut Command) -> Value {
    let out = cmd.output().unwrap();
    let error = String::from_utf8(out.stderr).unwrap();
    json!([
        out.status.code(),
        String::from_utf8(out.stdout).unwrap(),
        error.lines().last().unwrap_or_default(),
    ])
}

#[test]
fn a_status_outside_ascii_gets_pythons_error() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "agent-status",
        cli: &[],
        files: &[PLAIN],
    });
    for status in [
        "terminé",
        "done\u{a0}",
        "fait\u{2028}",
        "it's",
        "a\\b",
        "\u{1f600}",
    ] {
        let args = &["work", "agent", "event", "bot", "step", "--status", status];
        restore(&home);
        let want = oracle::answer(&oracle::next_case(), json!(args), || {
            python_status(&home, args)
        });
        restore(&home);
        let mut cmd = Command::new(BIN);
        cmd.args(args);
        base(&mut cmd, &home);
        assert_eq!(said(&mut cmd), want, "{status:?}");
    }
}

/// Python reads `~name` from the password database, or stops with a
/// traceback. careerbrew refuses it before it writes anything.
#[test]
fn learn_start_refuses_another_home_by_name() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "learn-home-by-name",
        cli: &[],
        files: &[PLAIN, ("notes.md", "synthetic\n")],
    });
    let notes = format!("ok:{}", home.data.join("notes.md").display());
    let folder = home.data.display().to_string();
    let cases: &[&[&str]] = &[
        &["--doc", "guide:~someone/x"],
        &["--doc", "guide:./~someone/x"],
        &["--doc", &notes, "--file", "guide:~someone"],
        &["--web", "https://example.com/a:~someone/page"],
        &["--repo", "~someone/repo"],
        &["--repo", &folder, "--context", "guide:~someone/x"],
    ];
    for sources in cases {
        let mut args = vec!["learn", "start", "alpha"];
        args.extend_from_slice(sources);
        let seen = observe(&home, &args, &Side::Native);
        assert_eq!(seen.code, Some(2), "{sources:?}: {seen:?}");
        assert_eq!(
            seen.stdout,
            "error: careerbrew does not look up a home folder by account name; give the full path, or a path that starts with ~/\n",
            "{sources:?}"
        );
        assert!(
            !seen.files.iter().any(|line| line.starts_with("learn/")),
            "{sources:?}: {:?}",
            seen.files
        );
        assert_eq!(seen.events.len(), 1, "{sources:?}: {:?}", seen.events);
    }
}

fn files(home: &Home) -> Vec<String> {
    let mut out = Vec::new();
    walk(&home.data, &home.data, &mut out);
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

/// The status and body the Python handler answers.
fn python_ask(home: &Home, method: &str, body: &str) -> (u16, String) {
    python_request(home, method, "/api/goals", body)
}

fn python_request(home: &Home, method: &str, target: &str, body: &str) -> (u16, String) {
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
        "{method} {target} HTTP/1.0\r\nHost: 127.0.0.1:{port}\r\nX-Careerbrew-Token: {TOKEN}\r\nContent-Length: {}\r\n\r\n{body}",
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

/// The native front's answer; None when it forwards the request. The
/// variables are process-wide, so one test uses them.
fn native_ask(home: &Home, method: &str, body: &str) -> Option<(u16, String)> {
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
    let state = State::new(
        Context::from_env().unwrap(),
        PORT,
        Some(TOKEN.into()),
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/dist"),
    );
    let request = Request {
        method: method.into(),
        target: "/api/goals".into(),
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

#[test]
fn the_goals_page_reads_and_saves_a_yaml_date() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "web-goals-dated",
        cli: &[],
        files: &[PLAIN, PERSONAL, DATED],
    });
    for (method, body) in [
        ("GET", ""),
        ("POST", r#"{"upcoming": null}"#),
        (
            "POST",
            r#"{"upcoming": {"kind": "learn", "title": "Evals", "date": "2026-12-04"}}"#,
        ),
        (
            "POST",
            r#"{"queue": [{"id": "p", "kind": "promotion", "title": "Promotion case"}]}"#,
        ),
        ("POST", r#"{"long_term": [{"text": "Mentor"}]}"#),
    ] {
        restore(&home);
        let want = oracle::answer(&oracle::next_case(), json!([method, body]), || {
            let (status, answer) = python_ask(&home, method, body);
            json!([status, answer, files(&home), events(&home)])
        });
        restore(&home);
        let (status, answer) =
            native_ask(&home, method, body).unwrap_or_else(|| panic!("{method} {body}: forwarded"));
        // Intentional difference #3203: GET includes the day used for validation.
        let answer = if method == "GET" {
            let prefix = answer.strip_suffix(r#", "today": "2026-11-20"}"#).unwrap();
            format!("{prefix}}}")
        } else {
            answer
        };
        assert_eq!(
            json!([status, answer, files(&home), events(&home)]),
            want,
            "{method} {body}"
        );
    }
}

/// A day stays a day. A saved time is refused in Python's words, unless its
/// goal has no text, which Python drops first (#2921).
#[test]
fn goals_add_long_term_reads_a_yaml_date() {
    const DAY: &str = "long_term:\n- {id: lead, text: Lead a team, by: 2027-06-01}\nqueue: []\n";
    const UNTITLED: &str = "long_term:\n- {id: a, by: 2027-06-01 10:30:00}\n- {id: b, text: '  ', by: 2027-06-01 00:00:00}\n- {id: c, text: Give a talk, by: 2027-06-02}\n";
    strict(NOW);
    const HOMES: [(&str, &[(&str, &str)]); 3] = [
        ("add-long-term-day", &[PLAIN, ("goals.yaml", DAY)]),
        ("add-long-term-time", &[PLAIN, DATED]),
        ("add-long-term-untitled", &[PLAIN, ("goals.yaml", UNTITLED)]),
    ];
    for (id, files) in HOMES {
        let mut home = prepare_setup(&Setup {
            id,
            cli: &[],
            files,
        });
        native_checkout(&mut home);
        with_env(&mut home, "CAREERBREW_TEST_OWNER", "1");
        mark_test_owner(&home._dir.path().join("snap/data"));
        for args in [
            &["goals", "add-long-term", "Mentor"][..],
            &["goals", "add-long-term", "Mentor", "--by", "2028-01-01"],
            &["goals", "add-long-term", "  "],
        ] {
            assert_same(&home, args, true, id);
        }
    }
}

/// The status, the answer, goals.yaml and the events of a native inbox accept.
fn native_accept(home: &Home, target: &str) -> Value {
    let mut cmd = Command::new(BIN);
    cmd.args(["__web-inbox", target]);
    base(&mut cmd, home);
    let mut child = cmd
        .env("TZ", "UTC")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"{}").unwrap();
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(0), "forwarded: {out:?}");
    let text = String::from_utf8(out.stdout).unwrap();
    let (status, body) = text.split_once('\n').unwrap();
    accepted(
        home,
        status.parse().unwrap(),
        body.trim_end_matches('\n').to_owned(),
    )
}

fn accepted(home: &Home, status: u16, answer: String) -> Value {
    let goals = std::fs::read_to_string(home.data.join("goals.yaml")).unwrap();
    // The web server logs `web.act`, not the inbox process the native side runs.
    let rows: Vec<String> = events(home)
        .into_iter()
        .filter(|row| !row.contains("web.act"))
        .collect();
    json!([status, still(&answer), goals, rows])
}

#[test]
fn an_inbox_goal_keeps_a_yaml_date() {
    const INBOX: &str = r#"{"items": [{"id": "goal-1", "type": "proposal", "kind": "goal", "status": "open", "text": "synthetic goal", "why": "synthetic why", "created_at": "2026-11-19T09:00:00+00:00", "data": {"kind": "learn", "title": "Evals", "date": "2026-12-04", "minutes_per_day": 30}}]}"#;
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "inbox-goal-dated",
        cli: &[],
        files: &[PLAIN, PERSONAL, DATED, ("day/inbox.json", INBOX)],
    });
    let target = "/api/inbox/goal-1/accept";
    restore(&home);
    let inputs = json!([target, PLAIN.1, PERSONAL.1, DATED.1, INBOX]);
    let want = oracle::answer(&oracle::next_case(), inputs, || {
        let (status, answer) = python_request(&home, "POST", target, "{}");
        accepted(&home, status, answer)
    });
    restore(&home);
    assert_eq!(native_accept(&home, target), want);
}
