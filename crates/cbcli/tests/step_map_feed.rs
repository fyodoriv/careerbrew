//! `work feed add`, `cycle` and `transcript` (test_issue_254.py): raw tool
//! replies, what a cycle counts as stored, and the health version.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
#[allow(dead_code)]
#[path = "common/seed.rs"]
mod seed;
use common::*;
use oracle::{assert_same, prepare_setup};
use serde_json::{json, Value};

const NOW: &str = "2026-10-21T16:00:00";
const PLAIN: (&str, &str) = (".plaintext", "");
const TICKETS: &str = r#"{"total":3,"tickets":[{"key":"PROJ-7","summary":"Fix the login bug","description":"Steps CANARYTICKET","status":"In Progress","updated":"2026-10-21T12:00:00Z","url":"https://tickets.example.com/browse/PROJ-7"},{"key":"PROJ-8","fields":{"summary":"Write the API docs","status":{"name":"To Do"},"updated":"2026-10-21T12:30:00Z","project":{"name":"Docs"}}},{"key":"PROJ-9","summary":"no time on this one"}]}"#;
const MOVED: &str = r#"{"tickets":[{"key":"PROJ-7","summary":"Fix the login bug","status":"Done","updated":"2026-10-21T15:00:00Z"}]}"#;
const MAIL: &str = r#"{"messages":[{"id":"AAMk-1","subject":"Quarterly plan","receivedDateTime":"2026-10-21T11:00:00Z","from":{"emailAddress":{"name":"Sam Lee","address":"sam@example.com"}},"importance":"high","bodyPreview":"CANARYMAIL body"},{"id":"AAMk-2","subject":"","receivedDateTime":"2026-10-21T11:30:00Z","flag":{"flagStatus":"flagged"}}]}"#;
const ALIASES: &str = r#"{"messages":[{"id":"m0","createdAt":"2026-10-21T10:00:00Z","title":"hi"},{"id":"m1","created":"2026-10-21T10:00:00Z","title":"hi"},{"id":"m2","time":"2026-10-21T10:00:00Z","title":"hi"},{"id":"m3","timestamp":"2026-10-21T10:00:00Z","title":"hi"},{"id":"m4","created_at":"2026-10-21T10:00:00Z","title":"hi"}]}"#;
const CHAT: &str = r#"{"id":"chat:C0","source":"chat","at":"2026-10-21T13:00:00Z","title":"hello 0","kind":"message"}"#;
const REQUIRED: &[&str] = &["work", "feed", "cycle", "--require", "chat,jira,mail"];
const CYCLE: &[&str] = &["work", "feed", "cycle"];

fn home(id: &'static str, cli: &'static [&'static [&'static str]]) -> Home {
    let mut h = prepare_setup(&Setup {
        id,
        cli,
        files: &[PLAIN],
    });
    with_env(&mut h, "CAREERBREW_NOTIFY", "off");
    h
}

/// Writes an input file in the home and in the copy every run restores.
fn input(h: &Home, rel: &str, text: &str) -> String {
    let live = h.home.join(rel);
    let snap = h.home.parent().unwrap().with_file_name("snap");
    for path in [&live, &snap.join("home").join(rel)] {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    live.to_str().unwrap().to_owned()
}

/// Runs one command and keeps its result as the state later runs restore.
fn then(h: &Home, args: &[&str]) {
    restore(h);
    seed::seed(h, json!(oracle::portable_args(h, args)), || {
        let out = seed::fixture_command(h, args, 0).output().unwrap();
        assert!(
            matches!(out.status.code(), Some(0 | 1)),
            "{args:?}: {out:?}"
        );
    });
    seed::snapshot(h);
}

#[test]
fn a_cycle_counts_only_what_it_stored_since_the_last_one() {
    strict(NOW);
    let h = home("map-feed-cycle", &[]);
    let chat = input(&h, "in/chat.jsonl", CHAT);
    let add = ["work", "feed", "add", chat.as_str()];
    assert_same(&h, &add, true, "add a JSON line");
    then(&h, &add);
    assert_same(&h, REQUIRED, true, "chat only");
    then(&h, REQUIRED);
    assert_same(&h, REQUIRED, true, "the record was cleared");
    then(&h, &add);
    assert_same(&h, REQUIRED, true, "a quiet rerun is stored");
    let one = ["work", "feed", "cycle", "--require", "chat", "--json"];
    assert_same(&h, &one, true, "all stored");
}

#[test]
fn a_cycle_takes_its_sources_from_the_tool_map() {
    strict(NOW);
    let none = home("map-feed-none", &[]);
    assert_same(&none, CYCLE, true, "nothing required");
    let h = home(
        "map-feed-tools",
        &[&[
            "config",
            "set",
            "feed_tool_sources",
            "mcp__chat__*=chat, mcp__tickets__*=jira",
        ]],
    );
    let chat = input(&h, "in/chat.jsonl", CHAT);
    then(&h, &["work", "feed", "add", &chat]);
    assert_same(&h, CYCLE, true, "tool map sources");
}

#[test]
fn raw_replies_store_one_event_per_item() {
    strict(NOW);
    let h = home("map-feed-raw", &[]);
    for (name, text, source) in [("mail", MAIL, ""), ("aliases", ALIASES, "chat")] {
        let file = input(&h, &format!("in/{name}.json"), text);
        let mut args = vec!["work", "feed", "add", file.as_str()];
        if !source.is_empty() {
            args.extend(["--source", source]);
        }
        assert_same(&h, &args, true, name);
    }
    let tickets = input(&h, "in/jira.json", TICKETS);
    let moved = input(&h, "in/moved.json", MOVED);
    let add = ["work", "feed", "add", tickets.as_str(), "--source", "jira"];
    assert_same(&h, &add, true, "a ticket search");
    then(&h, &add);
    let again = ["work", "feed", "add", moved.as_str(), "--source", "jira"];
    assert_same(&h, &again, true, "a status change");
    assert_same(&h, REQUIRED, true, "after tickets");
}

#[test]
fn an_empty_reply_is_a_stored_source() {
    strict(NOW);
    let h = home("map-feed-empty", &[]);
    let empty = input(&h, "in/empty.json", r#"{"tickets": []}"#);
    then(&h, &["work", "feed", "add", &empty, "--source", "jira"]);
    assert_same(&h, REQUIRED, true, "quiet source");
}

#[test]
fn a_transcript_stores_raw_replies_and_keeps_fixture_ids() {
    strict(NOW);
    let raw = home(
        "map-feed-transcript",
        &[&[
            "config",
            "set",
            "feed_tool_sources",
            "mcp__chat__*=chat, mcp__tickets__*=jira, mcp__mail__*=mail",
        ]],
    );
    let call = |id: &str, name: &str| -> Value {
        json!({"type":"assistant","timestamp":"2026-10-21T13:10:00Z","message":{"content":[{"type":"tool_use","id":id,"name":name}]}})
    };
    let reply = |id: &str, content: Value| -> Value {
        json!({"type":"user","timestamp":"2026-10-21T13:10:02Z","message":{"content":[{"type":"tool_result","tool_use_id":id,"content":content}]}})
    };
    let rows = [
        call("t1", "mcp__tickets__search"),
        reply("t1", json!([{"type":"text","text":TICKETS}])),
        call("t2", "mcp__mail__search"),
        reply("t2", json!(r#"{"messages": []}"#)),
    ];
    let lines: Vec<String> = rows.iter().map(Value::to_string).collect();
    let session = input(&raw, "raw.jsonl", &lines.join("\n"));

    let fixture = home(
        "map-feed-fixture",
        &[&[
            "config",
            "set",
            "feed_tool_sources",
            "mcp__chat__*=chat, mcp__tickets__*=tickets, mcp__mail__*=mail",
        ]],
    );
    let from = repo().join("tests/fixtures/transcripts");
    let read = |rel: &str| std::fs::read_to_string(from.join(rel)).unwrap();
    let big = "feed-cycle/tool-results/big.txt";
    input(&fixture, &format!("projects/p/{big}"), &read(big));
    let dir = fixture.home.join("projects/p");
    let text = read("feed-cycle.jsonl").replace("@DIR@", dir.to_str().unwrap());
    let kept = input(&fixture, "projects/p/feed-cycle.jsonl", &text);

    for (h, path) in [(&raw, &session), (&fixture, &kept)] {
        let args = ["work", "feed", "transcript", path.as_str()];
        assert_same(h, &args, true, "transcript");
        then(h, &args);
        assert_same(h, CYCLE, true, "after the transcript");
    }
}

/// A stored event that comes again changes no view input; the completed
/// cycle does. File times decide this, so no recorded answer can show it.
#[test]
fn only_completion_moves_the_health_version() {
    use careerbrew_web::version::{files_version, CHANGE_DIRS};
    strict(NOW);
    let h = home("map-feed-version", &[]);
    let chat = input(&h, "in/chat.jsonl", CHAT);
    let run = |args: &[&str]| {
        observe_current(&h, args, &Side::Native);
        files_version(&h.data, CHANGE_DIRS)
    };
    let add = ["work", "feed", "add", chat.as_str()];
    let before = run(&add);
    assert_eq!(run(&add), before);
    assert_ne!(run(REQUIRED), before);
}

#[test]
fn a_source_name_that_is_not_short_and_lowercase_writes_nothing() {
    strict(NOW);
    let h = home("map-feed-bad-source", &[]);
    let tickets = input(&h, "in/jira.json", TICKETS);
    restore(&h);
    let cycle = ["work", "feed", "cycle", "--require", "Not A Source"];
    let add = [
        "work",
        "feed",
        "add",
        tickets.as_str(),
        "--source",
        "Bad Source",
    ];
    for (args, source) in [(&cycle[..], "not a source"), (&add[..], "bad source")] {
        let (got, served) = oracle::compare_live(&h, args, true, source);
        assert!(served);
        assert_eq!(got.code, Some(2), "{args:?}");
        assert_eq!(
            got.stdout,
            format!(
                "error: source '{source}' must be a short lowercase name such as slack or jira\n"
            )
        );
        assert!(!h.data.join("work/feed/feed-cycle.json").exists());
        assert!(!h.data.join("work/feed/events.jsonl").exists());
    }
}
