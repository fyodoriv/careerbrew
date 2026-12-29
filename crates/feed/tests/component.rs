//! Native rust-13 normalization and identity controls; open asks (#228,
//! #374) and calendar replies (#316).

use careerbrew_feed::{feed, sources, transcript, ComponentProvider, Declaration, Result};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// Issue #1281: with no recorded fixtures, a pull reads its source over real
/// HTTP (a loopback server here) and stores the events.
#[test]
fn a_pull_without_fixtures_reads_the_source_over_http() {
    let workspace = workspace();
    let root = &workspace.root;
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let api = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let server = std::thread::spawn(move || {
        [
            json!({"user": {"id": "PME"}}),
            json!({"incidents": [{"id": "PINC", "title": "Synthetic page",
                "created_at": "2026-10-21T12:00:00Z", "status": "triggered"}]}),
            json!({"log_entries": [], "more": false}),
        ]
        .into_iter()
        .map(|body| {
            let (mut stream, _) = listener.accept().unwrap();
            let mut head = Vec::new();
            let mut byte = [0u8; 1];
            while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap() == 1 {
                head.push(byte[0]);
            }
            let body = body.to_string();
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
            String::from_utf8(head).unwrap().to_ascii_lowercase()
        })
        .collect::<Vec<_>>()
    });
    std::env::remove_var("CAREERBREW_HTTP_FIXTURES");
    std::env::set_var("CB_PULL_TOKEN", "synthetic");
    std::fs::create_dir_all(root.join("work")).unwrap();
    std::fs::write(
        root.join("work/connectors.yaml"),
        format!("connectors:\n  - {{kind: pagerduty, token: 'env:CB_PULL_TOKEN', api: '{api}'}}\n"),
    )
    .unwrap();

    let stats = sources::pull(root, &NoTools).unwrap();

    assert_eq!(stats["errors"], 0, "{stats}");
    assert_eq!(stats["new"], 1);
    let rows = feed::load(root).unwrap();
    assert_eq!(rows[0]["id"], "pagerduty:PINC");
    let requests = server.join().unwrap();
    assert!(requests[0].starts_with("get /users/me "));
    assert!(requests
        .iter()
        .all(|head| head.contains("authorization: token token=synthetic")));
}

#[test]
fn a_feed_pull_keeps_pagerduty_actions_before_a_failed_page() {
    // Intentional difference from Python (#3137): the first page survives a 503.
    let workspace = workspace();
    let root = &workspace.root;
    let fixtures = root.join("http");
    let api = fixtures.join("api.pagerduty.com");
    std::fs::create_dir_all(&api).unwrap();
    std::env::set_var("CAREERBREW_HTTP_FIXTURES", &fixtures);
    std::env::set_var("CB_PULL_TOKEN", "synthetic");
    let write = |file: &str, value: Value| {
        std::fs::write(api.join(file), value.to_string()).unwrap();
    };
    write("users_me.json", json!({"user":{"id":"U1"}}));
    write("incidents.json", json!({"incidents":[]}));
    let entries: Vec<_> = (0..100)
        .map(|id| {
            json!({
                "id":format!("ack-{id}"), "type":"acknowledge_log_entry",
                "agent":{"id":"U1"}, "created_at":"2026-10-21T12:00:00Z",
                "incident":{"id":format!("P{id}"),"summary":format!("Synthetic incident {id}")}
            })
        })
        .collect();
    write(
        "users_U1_log_entries@offset=0.json",
        json!({"log_entries":entries,"more":true}),
    );
    write(
        "users_U1_log_entries@offset=100.json",
        json!({"__status":503}),
    );
    let cfg = [json!({"kind":"pagerduty","token":"env:CB_PULL_TOKEN"})];
    let stats = sources::pull_configured(root, &cfg, &NoTools).unwrap();
    assert_eq!(stats["new"], 100, "{stats}");
    assert_eq!(feed::load(root).unwrap().len(), 100);
    assert_eq!(stats["errors"], 0);
    assert_eq!(stats["reasons"], json!([]), "a cut list is no failure");
    let note = stats["notes"][0].as_str().unwrap_or_default();
    let cut = "pagerduty: the list of incident actions is not complete: ";
    assert!(note.starts_with(cut), "{stats}");
    write(
        "users_U1_log_entries@offset=0.json",
        json!({"__status":503}),
    );
    let failed = sources::pull_configured(root, &cfg, &NoTools).unwrap();
    assert_eq!(failed["errors"], 1, "{failed}");
}

#[test]
fn raw_reply_identities_and_skips_match_the_contract() {
    let _env = ENV.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let tickets = json!({"tickets": [
        {"key": "PROJ-7", "summary": "Fix", "status": "Open", "updated": "2026-10-21T12:00:00Z"},
        {"key": "PROJ-8", "summary": "No time"},
    ]});
    let (rows, skipped, source) = feed::raw_events(&tickets, "jira").unwrap().unwrap();
    assert_eq!(source, "jira");
    assert_eq!(skipped, 1);
    assert_eq!(rows[0]["id"], "jira:PROJ-7:2026-10-21T12:00:00Z:Open");
    assert_eq!(rows[0]["thread"], "jira:PROJ-7");

    let calendar = json!({"events": [
        {"id": "ok", "start": {"dateTime": "2026-10-29T15:00:00Z"}, "summary": "Review"},
        {"id": "bad", "summary": "No start"},
    ]});
    let (rows, skipped, _) = feed::raw_events(&calendar, "calendar").unwrap().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(skipped, 1);
    assert_eq!(rows[0]["id"], "calendar:ok:2026-10-29T15:00:00Z");
}

#[test]
fn codex_rows_normalize_calls_results_quiet_and_errors() {
    let _env = ENV.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let call = transcript::normalized(&json!({
        "type": "response_item",
        "payload": {"type": "function_call", "namespace": "mcp__mail__", "name": "search", "call_id": "q"},
    }));
    assert_eq!(call["message"]["content"][0]["name"], "mcp__mail__search");
    let end = transcript::normalized(&json!({
        "type": "event_msg",
        "timestamp": "2026-10-21T15:59:00Z",
        "payload": {
            "type": "mcp_tool_call_end",
            "call_id": "q",
            "invocation": {"server": "mail", "tool": "search"},
            "result": {"Ok": {"content": [{"type": "text", "text": "{\"messages\": []}"}]}}
        }
    }));
    assert_eq!(end["message"]["content"][1]["is_error"], false);
    let error = transcript::normalized(&json!({
        "type": "event_msg", "payload": {"type": "mcp_tool_call_end", "call_id": "e", "invocation": {"server": "mail", "tool": "search"}, "result": {"Err": "not reported"}},
    }));
    assert_eq!(error["message"]["content"][1]["is_error"], true);
}

#[test]
fn nonfinite_timestamps_never_become_unix_epoch() {
    let _env = ENV.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    for stamp in ["NaN", "inf"] {
        let (rows, skipped, _) = feed::raw_events(
            &json!({"messages": [{"id": stamp, "title": "bad", "ts": stamp}]}),
            "chat",
        )
        .unwrap()
        .unwrap();
        assert!(rows.is_empty());
        assert_eq!(skipped, 1);
    }
    assert!(transcript::event(
        &json!({"id": "nan", "at": "NaN", "title": "bad"}),
        "chat",
        &[]
    )
    .unwrap()
    .is_none());
    assert_eq!(
        transcript::event(
            &json!({"id": "inf", "at": "inf", "title": "bad"}),
            "chat",
            &[]
        )
        .unwrap_err()
        .class,
        "OverflowError",
    );
}

#[test]
fn malformed_times_and_link_boundaries_fail_closed() {
    let _env = ENV.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    assert!(feed::utc(&json!("not-a-time")).is_err());
    assert_eq!(
        feed::links("see <https://example.com/a|doc> and https://example.com/b."),
        ["https://example.com/a", "https://example.com/b"],
    );
}

/// Tests in this binary share the process env. A test that sets it holds
/// this lock until it puts the env back.
static ENV: std::sync::Mutex<()> = std::sync::Mutex::new(());

const ENV_NAMES: [&str; 11] = [
    "CAREERBREW_HTTP_FIXTURES",
    "CB_PULL_TOKEN",
    "HOME",
    "CAREERBREW_HOME",
    "CAREERBREW_KEY_FILE",
    "CAREERBREW_EVENTS",
    "CAREERBREW_ENCRYPT",
    "CAREERBREW_NOW",
    "CAREERBREW_NOTIFY",
    "CAREERBREW_TEST_OWNER",
    "TZ",
];

const PR: &str = "https://github.example.com/acme/api/pull/12";
const TICKET: &str = "https://jira.example.com/browse/PROJ-7";

/// One synthetic data folder. Fields drop in order: the env comes back,
/// the folder goes, then the lock is released.
struct Workspace {
    root: PathBuf,
    _restore: RestoreEnv,
    _scratch: tempfile::TempDir,
    _lock: std::sync::MutexGuard<'static, ()>,
}

struct RestoreEnv(Vec<(&'static str, Option<std::ffi::OsString>)>);

impl Drop for RestoreEnv {
    fn drop(&mut self) {
        for (name, value) in &self.0 {
            match value {
                Some(value) => std::env::set_var(name, value),
                None => std::env::remove_var(name),
            }
        }
    }
}

fn workspace() -> Workspace {
    use std::os::unix::fs::PermissionsExt;
    let lock = ENV.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let scratch = tempfile::tempdir().unwrap();
    let base = scratch.path();
    let root = base.join("data");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::fs::create_dir_all(base.join("home")).unwrap();
    let restore = RestoreEnv(
        ENV_NAMES
            .into_iter()
            .map(|name| (name, std::env::var_os(name)))
            .collect(),
    );
    std::env::set_var("HOME", base.join("home"));
    std::env::set_var(
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(&root),
    );
    std::env::set_var("CAREERBREW_KEY_FILE", base.join("keys/backup.key"));
    std::env::set_var("CAREERBREW_EVENTS", "off");
    std::env::set_var("CAREERBREW_ENCRYPT", "on");
    std::env::set_var("CAREERBREW_NOW", "2026-10-21T16:00:00+00:00");
    std::env::set_var("CAREERBREW_NOTIFY", "off");
    std::env::set_var("CAREERBREW_TEST_OWNER", "1");
    std::env::set_var("TZ", "UTC");
    Workspace {
        root,
        _restore: restore,
        _scratch: scratch,
        _lock: lock,
    }
}

/// No feed tool is declared, so a cycle needs nothing.
struct NoTools;

impl ComponentProvider for NoTools {
    fn declaration(&self, _root: &Path) -> Result<Declaration> {
        Ok(Declaration {
            required: Vec::new(),
            identity: String::new(),
        })
    }
    fn complete(&self, _root: &Path, _required: &[String], _batch: &Value) -> Result<()> {
        Ok(())
    }
    fn required_gaps(&self, _root: &Path) -> Result<Vec<String>> {
        Ok(Vec::new())
    }
    fn track_fresh(&self, _fresh: &[(Value, String)]) -> Result<()> {
        Ok(())
    }
}

/// `_add` of test_issue_228: one JSON line per event, from GitHub unless
/// the event names another source.
fn add(root: &Path, events: &[Value]) {
    let lines = events
        .iter()
        .map(|event| {
            let mut line = json!({"source": "github", "kind": "event"});
            for (key, value) in event.as_object().unwrap() {
                line[key] = value.clone();
            }
            line.to_string()
        })
        .collect::<Vec<_>>()
        .join("\n");
    feed::add_lines(root, &lines, "", "", &NoTools).unwrap();
}

fn open(root: &Path) -> Vec<String> {
    let mut ids = feed::open_asks(root, None, false)
        .unwrap()
        .iter()
        .map(|row| row["id"].as_str().unwrap().to_owned())
        .collect::<Vec<_>>();
    ids.sort();
    ids
}

#[test]
fn your_review_on_the_pr_closes_its_review_request() {
    let w = workspace();
    add(
        &w.root,
        &[
            json!({"id": "rr-12", "kind": "review-request", "to_me": true, "at": "2026-10-21T13:00:00Z", "title": "Review requested on PR #12", "url": PR}),
        ],
    );
    assert_eq!(open(&w.root), ["rr-12"], "a review request is an open ask");
    add(
        &w.root,
        &[
            json!({"id": "rv-12", "kind": "review", "actor": "me", "at": "2026-10-21T14:00:00Z", "title": "You reviewed PR #12", "url": format!("{PR}/files#pullrequestreview-9")}),
        ],
    );
    assert!(open(&w.root).is_empty(), "your review on the PR closes it");
}

#[test]
fn your_comment_on_the_ticket_closes_its_mention() {
    let w = workspace();
    add(
        &w.root,
        &[
            json!({"id": "m-7", "source": "jira", "kind": "mention", "to_me": true, "at": "2026-10-21T13:00:00Z", "title": "You were mentioned on PROJ-7", "url": TICKET}),
        ],
    );
    add(
        &w.root,
        &[
            json!({"id": "c-7", "source": "jira", "kind": "comment", "actor": "me", "at": "2026-10-21T14:00:00Z", "title": "You commented", "url": format!("{TICKET}?focusedCommentId=3")}),
        ],
    );
    assert!(open(&w.root).is_empty());
}

#[test]
fn an_action_on_another_pr_or_before_the_ask_leaves_it_open() {
    let w = workspace();
    add(
        &w.root,
        &[
            json!({"id": "rv-old", "kind": "review", "actor": "me", "at": "2026-10-21T12:00:00Z", "title": "You reviewed PR #12", "url": PR}),
            json!({"id": "rr-12", "kind": "review-request", "to_me": true, "at": "2026-10-21T13:00:00Z", "title": "Review requested on PR #12", "url": PR}),
            json!({"id": "rv-120", "kind": "review", "actor": "me", "at": "2026-10-21T14:00:00Z", "title": "You reviewed PR #120", "url": format!("{PR}0")}),
            json!({"id": "rv-api2", "kind": "review", "actor": "me", "at": "2026-10-21T14:00:00Z", "title": "You reviewed api2 #12", "url": PR.replace("/api/", "/api2/")}),
        ],
    );
    assert_eq!(open(&w.root), ["rr-12"]);
}

#[test]
fn a_link_that_is_not_a_pr_or_ticket_is_no_thread_key() {
    let w = workspace();
    let doc = "https://docs.example.com/roadmap";
    add(
        &w.root,
        &[
            json!({"id": "d-1", "source": "docs", "kind": "mention", "to_me": true, "at": "2026-10-21T13:00:00Z", "title": "Mentioned in the roadmap", "url": doc}),
            json!({"id": "d-2", "source": "docs", "kind": "edit", "actor": "me", "at": "2026-10-21T14:00:00Z", "title": "You edited the roadmap", "url": doc}),
        ],
    );
    assert_eq!(open(&w.root), ["d-1"], "a doc edit is not an answer");
}

#[test]
fn a_chat_thread_still_wins_over_the_link() {
    let w = workspace();
    add(
        &w.root,
        &[
            json!({"id": "s-1", "source": "slack", "kind": "mention", "to_me": true, "at": "2026-10-21T13:00:00Z", "title": "Can you look at PR #12?", "url": PR, "thread": "slack:C1:1"}),
            json!({"id": "rv-12", "kind": "review", "actor": "me", "at": "2026-10-21T14:00:00Z", "title": "You reviewed PR #12", "url": PR}),
        ],
    );
    assert_eq!(
        open(&w.root),
        ["s-1"],
        "a chat ask closes by a reply in its thread"
    );
}

/// #374: a legacy ask with no time, or a null one, never hides its valid
/// sibling in the same thread.
#[test]
fn open_asks_keeps_the_valid_sibling_of_a_malformed_legacy_ask() {
    let w = workspace();
    let valid = json!({"id": "valid", "thread": "synthetic-thread", "triage": "act", "at": "2026-10-19T15:00:00-04:00"});
    for legacy_time in [json!({}), json!({"at": null})] {
        let mut legacy = valid.clone();
        legacy["id"] = json!("legacy");
        legacy.as_object_mut().unwrap().remove("at");
        for (key, value) in legacy_time.as_object().unwrap() {
            legacy[key] = value.clone();
        }
        let rows = [legacy, valid.clone()];
        let got = feed::open_asks(&w.root, Some(&rows), false).unwrap();
        assert_eq!(got, std::slice::from_ref(&valid), "{legacy_time}");
    }
}

/// #316: a calendar reply is saved as returned, with a stable id built from
/// no empty part; a record with no event id or start is skipped.
#[test]
fn a_calendar_reply_stores_events_with_a_stable_id() {
    let _w = workspace();
    let reply = json!({"events": [
        {"id": "abc", "start": {"dateTime": "2026-10-29T15:00:00Z"}, "summary": "Design review", "htmlLink": "https://cal.example.com/abc"},
        {"start": {"dateTime": "2026-10-29T16:00:00Z"}, "summary": "No id"},
        {"id": "nostart", "summary": "No start"},
        {"id": "allday", "start": {"date": "2026-10-30"}, "summary": "Offsite"},
    ]});
    let (events, skipped, source) = feed::raw_events(&reply, "calendar").unwrap().unwrap();
    assert_eq!(source, "calendar");
    assert_eq!(skipped, 2);
    let ids = events
        .iter()
        .map(|event| event["id"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(
        ids,
        [
            "calendar:abc:2026-10-29T15:00:00Z",
            "calendar:allday:2026-10-30"
        ]
    );
    assert_eq!(events[0]["kind"], "meeting");
    assert_eq!(events[0]["title"], "Design review");
    assert_eq!(events[0]["url"], "https://cal.example.com/abc");
    assert!(!ids
        .iter()
        .any(|id| id.ends_with(':') || id.contains("::") || id.contains('@')));
    // A reply with no events is a quiet source.
    let (events, skipped, source) = feed::raw_events(&json!({"events": []}), "calendar")
        .unwrap()
        .unwrap();
    assert!(events.is_empty());
    assert_eq!((skipped, source.as_str()), (0, "calendar"));
    // A paging tool's `events` hold no calendar start: the generic reader
    // keeps them.
    let pager = json!({"events": [{"id": "pg-1", "at": "2026-10-29T15:00:00Z", "title": "Disk full on db-3"}]});
    assert_eq!(feed::raw_events(&pager, "pager").unwrap(), None);
}

/// The refusal texts of a source list. The program hands these commands over,
/// so this is the only native check of the words.
#[test]
fn a_bad_or_missing_source_is_refused_with_the_fix() {
    let workspace = workspace();
    let root = &workspace.root;
    let cycle = |required: &[String]| {
        feed::mark_cycle(root, Some(required), &NoTools)
            .unwrap_err()
            .message
    };
    let none = cycle(&[]);
    assert!(none.contains("--require"), "{none}");
    let bad = cycle(&["Not A Source".to_owned()]);
    assert!(bad.contains("short lowercase name"), "{bad}");
    let reply = r#"{"tickets": [{"key": "ABC-1", "summary": "one"}]}"#;
    let add = feed::add_lines(root, reply, "", "Bad Source", &NoTools)
        .unwrap_err()
        .message;
    assert!(add.contains("short lowercase name"), "{add}");
}
