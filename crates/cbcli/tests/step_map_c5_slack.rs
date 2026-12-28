//! Slack thread events through the native `work feed pull` (#2088 Part C).
//! Recorded Slack replies, synthetic names, no network and no Python.

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

mod port_home;

const PARENT: &str = "slack:C0ENG:1792591200.000100";
const REPLY: &str = "slack:C0ENG:1792591260.000300";
const MINE: &str = "slack:C0ENG:1792591320.000400";
const DM: &str = "slack:D0SAM:1792591500.000200";

struct Home {
    dir: tempfile::TempDir,
}

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

impl Home {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        std::fs::create_dir_all(data.join("work")).unwrap();
        std::fs::write(data.join(".plaintext"), "").unwrap();
        std::fs::write(
            data.join("work/connectors.yaml"),
            r#"{"connectors":[{"kind":"slack","token":"env:CB_TEST_TOKEN"}]}"#,
        )
        .unwrap();
        let home = Self { dir };
        let added = home.run(
            "team-feed",
            "",
            &["work", "team", "add", "Sam Lee", "--chat", "U0SAM"],
        );
        assert!(added.status.success(), "{added:?}");
        home
    }

    fn run(&self, fixtures: &str, broken: &str, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
            .args(args)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", self.dir.path())
            .env(
                "CAREERBREW_HOME",
                careerbrew_vault::test_home::marked(self.dir.path().join("data")),
            )
            .env("CAREERBREW_NATIVE_REPO", repo())
            .env("CAREERBREW_NATIVE_PYTHON", "/nonexistent")
            .env("CAREERBREW_NOW", "2026-10-21T16:00")
            .env("CAREERBREW_EVENTS", "on")
            .env("TZ", "UTC")
            .env("CB_TEST_TOKEN", "test-token-not-real")
            .env("CAREERBREW_RUST13_TRANSPORT_ERROR", broken)
            .env(
                "CAREERBREW_HTTP_FIXTURES",
                repo().join("tests/fixtures/http").join(fixtures),
            )
            .output()
            .unwrap()
    }

    fn pull(&self, fixtures: &str, broken: &str) -> Vec<Value> {
        let out = self.run(fixtures, broken, &["work", "feed", "pull"]);
        assert!(out.status.success(), "{out:?}");
        self.rows("work/feed/events.jsonl")
    }

    fn rows(&self, path: &str) -> Vec<Value> {
        std::fs::read_to_string(self.dir.path().join("data").join(path))
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }
}

fn ids(rows: &[Value]) -> Vec<&str> {
    let mut ids: Vec<&str> = rows.iter().map(|row| row["id"].as_str().unwrap()).collect();
    ids.sort_unstable();
    ids
}

fn row<'a>(rows: &'a [Value], id: &str) -> &'a Value {
    rows.iter().find(|row| row["id"] == id).unwrap()
}

#[test]
fn waiting_draft_matches_slack_links_to_the_pulled_thread() {
    let rows = Home::new().pull("team-feed", "");
    let mine = row(&rows, MINE);
    let feed = "work/feed/events.jsonl";
    let saved = "2026-10-21T14:01:30+00:00";
    let now = "2026-10-21T14:03:00+00:00";
    for (id, name) in [(PARENT, "sam"), (REPLY, "ana")] {
        let home = port_home::Home::new(&[("reply.txt", "Unpublished opening line")]);
        let source = row(&rows, id);
        let link = source["url"].as_str().unwrap();
        let file = home.data.join("reply.txt");
        home.ok(
            saved,
            &["draft", "replace", link, "--file", file.to_str().unwrap()],
        );
        home.write(
            feed,
            &[
                row(&rows, PARENT).to_string(),
                row(&rows, REPLY).to_string(),
            ]
            .join("\n"),
        );
        let list = || {
            let (code, out) = home.tty(now, &[], &["work", "session", "list", "--json"]);
            assert_eq!(code, 0, "{out}");
            serde_json::from_str::<Value>(&out).unwrap()
        };
        let item = &list()["waiting_drafts"][0];
        assert_eq!(item["recipient"], name);
        assert_eq!(item["topic"], source["title"]);
        assert_eq!(item["url"], link);
        home.ok(now, &["day", "render"]);
        let html = home.read("out/reports/latest.html");
        assert!(!html.contains("Unpublished"));
        assert!(html.contains(name));
        // The parent has aged out. Only a later message in this same thread counts.
        let mut elsewhere = mine.clone();
        elsewhere["thread"] = serde_json::json!("slack:C0ENG:1792591200.000101");
        home.write(feed, &elsewhere.to_string());
        assert_eq!(list()["waiting_drafts"][0]["url"], link);
        home.write(feed, &mine.to_string());
        assert!(list().get("waiting_drafts").is_none());
    }
}

#[test]
fn a_thread_reply_is_its_own_event_under_the_parent() {
    let rows = Home::new().pull("team-feed", "");
    assert_eq!(ids(&rows), [PARENT, REPLY, MINE, DM]);
    assert_eq!(row(&rows, REPLY)["thread"], PARENT);
    assert_eq!(row(&rows, MINE)["thread"], PARENT);
    assert_eq!(row(&rows, MINE)["actor"], "me");
    assert_eq!(row(&rows, REPLY)["actor_id"], "U0ANA");
}

#[test]
fn a_reply_naming_a_teammate_keeps_its_links_and_search_link() {
    let rows = Home::new().pull("team-feed", "");
    let reply = row(&rows, REPLY);
    assert_eq!(reply["triage"], "fyi");
    assert_eq!(reply["team"], serde_json::json!(["Sam Lee"]));
    assert_eq!(
        reply["links"],
        serde_json::json!(["https://tickets.example.com/PROJ-7"])
    );
    assert_eq!(
        reply["url"],
        "https://example.slack.com/archives/C0ENG/p1792591260000300?thread_ts=1792591200.000100&cid=C0ENG"
    );
}

#[test]
fn a_missing_history_scope_skips_replies_and_keeps_the_pull() {
    let home = Home::new();
    let rows = home.pull("team-feed-noscope", "");
    assert_eq!(ids(&rows), [PARENT, DM]);
    let events = home.rows("logs/events.jsonl");
    let last = events
        .iter()
        .rev()
        .find(|event| event["event"] == "work.feed.replies")
        .unwrap();
    assert_eq!(last["status"], "error");
    assert_eq!(last["error"], "missing_scope");
}

#[test]
fn a_failed_replies_read_never_loses_the_pull() {
    let rows = Home::new().pull("team-feed", "replies");
    assert_eq!(ids(&rows), [PARENT, DM]);
}

#[test]
fn a_failed_team_search_keeps_your_own_asks() {
    let home = Home::new();
    let rows = home.pull("team-feed", "team-search");
    assert!(ids(&rows).contains(&DM));
    assert!(ids(&rows).contains(&REPLY));
    // The team search did run and fail.
    assert!(home
        .rows("logs/events.jsonl")
        .iter()
        .any(|event| event["event"] == "work.feed.team_search" && event["status"] == "error"));
}

#[test]
fn a_chat_id_that_is_not_a_slack_id_is_refused() {
    let home = Home::new();
    let out = home.run(
        "team-feed",
        "",
        &["work", "team", "add", "Ana", "--chat", "U0ANA in:#secret"],
    );
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stdout).contains("Slack user id"));
    let list = home.run("team-feed", "", &["work", "team", "list"]);
    assert!(String::from_utf8_lossy(&list.stdout).starts_with("1 teammate(s)"));
}
