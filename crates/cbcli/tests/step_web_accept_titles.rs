//! `POST /api/inbox/<id>/accept` and the group accept serve a task whose title
//! holds a digit, a ticket id, a link or an emoji, or that has saved links,
//! as `server.post` does (#2088). The native app handed all of them to Python.
//! Replay uses recorded answers from synthetic data.

mod common;
#[path = "common/oracle.rs"]
mod oracle;

use common::{base, repo, restore, Home, Setup, BIN};
use oracle::prepare_setup;
use serde_json::{json, Value};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

const NOW: &str = "2026-11-20T10:00";

const PYTHON: &str = "import json, sys
from careerbrew import server
try:
    body = server._encode(server.post(sys.argv[1], json.loads(sys.argv[2]))).decode()
    print(200)
except server.ApiError as exc:
    print(int(exc.status))
    body = str(exc)
sys.stdout.write(body)
";

/// The case, the title of the proposed task and its saved links, both in the
/// YAML form that the app writes.
const CASES: &[(&str, &str, &str)] = &[
    ("digit", "cut the build time by 3 steps", " []"),
    ("ticket", "fix PROJ-123 login timeout", " []"),
    (
        "link",
        "read https://example.com/notes/42 for the cache",
        " []",
    ),
    ("emoji", "ship the new page \u{1f680}", " []"),
    (
        "saved-links",
        "move the billing job",
        "\n  - https://jira.example.com/browse/PROJ-9",
    ),
];

/// Each row is the title of one proposed task and its saved links. The tasks are
/// `t002` and up, and all come from one agent for one reason, so three form a group.
fn home(case: &str, rows: &[(&str, &str)]) -> Home {
    let mut tasks = "tasks:
- id: t001
  title: write the synthetic doc
  impact: 3
  urgency: 3
  estimate_h: 1.0
  competencies: []
  due: null
  status: open
  source: user
  added_at: '2026-11-20T10:00:00+00:00'
  why: ''
  links: []
"
    .to_owned();
    let mut proposals = Vec::new();
    for (at, (title, links)) in rows.iter().enumerate() {
        let task = format!("t{:03}", at + 2);
        let id = match at {
            0 => "agent-task-synthetic".to_owned(),
            _ => format!("agent-task-synthetic-{at}"),
        };
        tasks.push_str(&format!(
            "- id: {task}
  title: {title}
  impact: 4
  urgency: 4
  estimate_h: 1.0
  competencies: []
  due: null
  status: proposed
  source: agent
  added_at: '2026-11-20T10:00:00+00:00'
  why: synthetic follow up
  links:{links}
"
        ));
        proposals.push(json!({
            "id": id, "type": "proposal", "kind": "agent-task", "status": "open",
            "created_at": "2026-11-20T10:00:00+00:00",
            "text": format!("Plan {task}: {title} (added by agent: synthetic follow up)"),
            "why": "an agent added it: synthetic follow up",
            "data": {"source": "agent", "task": task, "title": title, "why": "synthetic follow up"},
        }));
    }
    let inbox = json!({ "items": proposals }).to_string();
    let id = format!("web-accept-{case}");
    let mut home = prepare_setup(&Setup {
        id: Box::leak(id.into_boxed_str()),
        cli: &[],
        files: Box::leak(Box::new([
            (".plaintext", ""),
            ("work/tasks.yaml", &*Box::leak(tasks.into_boxed_str())),
            ("day/inbox.json", &*Box::leak(inbox.into_boxed_str())),
        ])),
    });
    for (key, value) in [
        ("CAREERBREW_NOW", NOW),
        ("CAREERBREW_LLM", "off"),
        ("CAREERBREW_NOTIFY", "off"),
    ] {
        home.env.push((key.to_owned(), value.to_owned()));
    }
    home
}

/// Every data file but the event log and the lock files.
fn files(root: &Path, folder: &Path, found: &mut serde_json::Map<String, Value>) {
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        let name = path
            .strip_prefix(root)
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned();
        if path.is_dir() {
            if name != "logs" {
                files(root, &path, found);
            }
        } else if !name.ends_with(".lock") {
            let text = String::from_utf8_lossy(&std::fs::read(&path).unwrap()).into_owned();
            found.insert(name, json!(text));
        }
    }
}

fn events(home: &Home) -> Vec<Value> {
    let text = std::fs::read_to_string(home.data.join("logs/events.jsonl")).unwrap_or_default();
    text.lines()
        .map(|line| {
            let mut row: Value = serde_json::from_str(line).unwrap();
            for key in ["ts", "ms", "v"] {
                row.as_object_mut().unwrap().remove(key);
            }
            row
        })
        .collect()
}

/// The draft's save time comes from the file clock, so no record holds it.
fn still(body: &str) -> String {
    const KEY: &str = "\"updated_at\": \"";
    let mut parts = body.split(KEY);
    let mut out = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let rest = part.find('"').map_or("", |at| &part[at..]);
        out = format!("{out}{KEY}<saved>{rest}");
    }
    out
}

/// What a finished run answered, saved and logged.
fn seen(home: &Home, output: &std::process::Output) -> Value {
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let mut saved = serde_json::Map::new();
    files(&home.data, &home.data, &mut saved);
    json!({
        "answer": still(String::from_utf8_lossy(&output.stdout).trim_end_matches('\n')),
        "files": saved,
        "events": events(home),
    })
}

fn native(home: &Home, path: &str, body: &str) -> Value {
    restore(home);
    let mut cmd = Command::new(BIN);
    cmd.args(["__web-inbox", path]);
    base(&mut cmd, home);
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(body.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    seen(home, &output)
}

fn python(home: &Home, path: &str, body: &str) -> Value {
    restore(home);
    let mut cmd = Command::new(repo().join(".venv/bin/python"));
    cmd.args(["-c", PYTHON, path, body]);
    base(&mut cmd, home);
    cmd.env("CAREERBREW_NATIVE", "off");
    let output = cmd.output().unwrap();
    seen(home, &output)
}

#[test]
fn an_accept_serves_the_titles_that_python_serves() {
    let path = "/api/inbox/agent-task-synthetic/accept";
    for (case, title, links) in CASES {
        let home = home(case, &[(title, links)]);
        let want = oracle::answer(
            &format!("web-accept/{case}"),
            json!([NOW, title, links]),
            || python(&home, path, "{}"),
        );
        let got = native(&home, path, "{}");
        assert!(
            got["answer"].as_str().unwrap().starts_with("200\n"),
            "{case}: {got}"
        );
        assert_eq!(got, want, "{case}");
    }
}

/// The id that Python gives the group of the open suggestions.
fn group_id(home: &Home) -> Value {
    restore(home);
    let mut cmd = Command::new(repo().join(".venv/bin/python"));
    cmd.args([
        "-c",
        "from careerbrew.day import inbox; print(inbox.groups(inbox.open_items())[0]['id'])",
    ]);
    base(&mut cmd, home);
    cmd.env("CAREERBREW_NATIVE", "off");
    let output = cmd.output().unwrap();
    assert!(output.status.success(), "{output:?}");
    json!(String::from_utf8_lossy(&output.stdout).trim())
}

#[test]
fn a_confirmed_group_accept_serves_mixed_titles() {
    let rows = [CASES[0], CASES[1], CASES[3], CASES[4]].map(|(_, title, links)| (title, links));
    let home = home("group", &rows);
    let id = oracle::answer("web-accept/group-id", json!([NOW, rows]), || {
        group_id(&home)
    });
    let path = format!("/api/inbox-group/{}/accept", id.as_str().unwrap());
    let body = json!({"yes": true, "ids": [
        "agent-task-synthetic",
        "agent-task-synthetic-1",
        "agent-task-synthetic-2",
        "agent-task-synthetic-3",
    ]})
    .to_string();
    let want = oracle::answer("web-accept/group", json!([NOW, rows, body]), || {
        python(&home, &path, &body)
    });
    let got = native(&home, &path, &body);
    assert!(
        got["answer"].as_str().unwrap().starts_with("200\n"),
        "{got}"
    );
    assert_eq!(got, want);
}
