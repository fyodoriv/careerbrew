//! Review status as reactions on the ask message (#37), with a fake chat
//! client. All data is synthetic.

use careerbrew_live::{reactions, review};
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::fs;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// The data root is process environment, so one test runs at a time.
static ENV: Mutex<()> = Mutex::new(());

const PR: &str = "https://github.com/o/r/pull/7";
const FIRST: &str = "1700000000.000100";
const SECOND: &str = "1700000500.000200";

struct Home {
    _dir: tempfile::TempDir,
    _lock: MutexGuard<'static, ()>,
    root: PathBuf,
    base: PathBuf,
}

fn home(setting: Option<&str>) -> Home {
    let lock = ENV.lock().unwrap_or_else(PoisonError::into_inner);
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let root = base.join("data");
    fs::create_dir_all(root.join("work")).unwrap();
    fs::create_dir_all(base.join("home")).unwrap();
    fs::write(root.join(".plaintext"), "").unwrap();
    if let Some(value) = setting {
        fs::write(
            root.join("settings.yaml"),
            format!("review_status_reactions: '{value}'\n"),
        )
        .unwrap();
    }
    std::env::set_var("HOME", base.join("home"));
    std::env::set_var(
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(&root),
    );
    std::env::set_var("CAREERBREW_KEY_FILE", base.join("backup.key"));
    std::env::set_var("CAREERBREW_EVENTS", "off");
    std::env::remove_var("CAREERBREW_HTTP_FIXTURES");
    Home {
        _dir: dir,
        _lock: lock,
        root,
        base,
    }
}

#[derive(Default)]
struct Chat {
    calls: RefCell<Vec<String>>,
    /// Reactions the owner put there before careerbrew.
    owners: Vec<&'static str>,
    fail_x_removal: Cell<bool>,
    down: Cell<bool>,
}

impl Chat {
    fn take(&self) -> Vec<String> {
        self.calls.take()
    }

    fn call(
        &self,
        verb: &str,
        channel: &str,
        ts: &str,
        name: &str,
    ) -> std::result::Result<(), String> {
        if self.down.get() {
            return Err("unreachable".into());
        }
        self.calls
            .borrow_mut()
            .push(format!("{verb} {channel} {ts} {name}"));
        Ok(())
    }
}

impl reactions::ChatClient for Chat {
    fn add(&self, channel: &str, ts: &str, name: &str) -> std::result::Result<bool, String> {
        self.call("add", channel, ts, name)?;
        Ok(!self.owners.contains(&name))
    }

    fn remove(&self, channel: &str, ts: &str, name: &str) -> std::result::Result<(), String> {
        if name == "x" && self.fail_x_removal.get() {
            return Err("unreachable".into());
        }
        self.call("remove", channel, ts, name)
    }
}

fn ask(ts: &str, who: &str) -> Value {
    let digits = ts.replace('.', "");
    json!({
        "id": format!("slack:C1:{ts}"), "actor_id": who, "at": "2023-11-14T22:13:20+00:00",
        "url": format!("https://chat.example.com/archives/C1/p{digits}?thread_ts={FIRST}&cid=C1"),
    })
}

fn sync(h: &Home, chat: &Chat, result: Option<&str>) {
    reactions::sync(&h.root, chat, &|url, _| {
        assert_eq!(url, PR);
        result.map(str::to_owned)
    })
    .unwrap();
}

#[test]
fn without_the_setting_nothing_is_kept_or_done() {
    let h = home(None);
    let chat = Chat::default();
    reactions::record_ask(&h.root, &ask(FIRST, "U2"), PR).unwrap();
    sync(&h, &chat, Some("approved"));
    reactions::cycle(&h.root).unwrap();
    assert!(chat.take().is_empty());
    assert!(!h.root.join("work/live/reactions.json").exists());
}

#[test]
fn a_recorded_ask_gets_seen_once() {
    let h = home(Some("on"));
    let chat = Chat::default();
    reactions::record_ask(&h.root, &ask(FIRST, "U2"), PR).unwrap();
    sync(&h, &chat, None);
    assert_eq!(chat.take(), [format!("add C1 {FIRST} eyes")]);
    reactions::record_ask(&h.root, &ask(FIRST, "U2"), PR).unwrap();
    sync(&h, &chat, None);
    assert!(chat.take().is_empty());
}

#[test]
fn a_posted_review_replaces_seen_and_a_new_ask_starts_again() {
    let h = home(Some("on"));
    let chat = Chat::default();
    reactions::record_ask(&h.root, &ask(FIRST, "U2"), PR).unwrap();
    sync(&h, &chat, None);
    chat.take();
    sync(&h, &chat, Some("approved"));
    assert_eq!(
        chat.take(),
        [
            format!("remove C1 {FIRST} eyes"),
            format!("add C1 {FIRST} white_check_mark"),
        ]
    );
    sync(&h, &chat, Some("approved"));
    assert!(chat.take().is_empty());
    reactions::record_ask(&h.root, &ask(SECOND, "U2"), PR).unwrap();
    sync(&h, &chat, None);
    assert_eq!(
        chat.take(),
        [
            format!("remove C1 {FIRST} white_check_mark"),
            format!("add C1 {SECOND} eyes"),
        ]
    );
}

#[test]
fn only_the_reactions_careerbrew_added_are_removed() {
    let h = home(Some("on"));
    let chat = Chat {
        owners: vec!["eyes"],
        ..Chat::default()
    };
    reactions::record_ask(&h.root, &ask(FIRST, "U2"), PR).unwrap();
    sync(&h, &chat, None);
    sync(&h, &chat, Some("changes"));
    assert_eq!(
        chat.take(),
        [format!("add C1 {FIRST} eyes"), format!("add C1 {FIRST} x")]
    );
}

#[test]
fn another_person_in_the_thread_keeps_their_status() {
    let h = home(Some("seen=wave, commented=:memo:"));
    let chat = Chat::default();
    reactions::record_ask(&h.root, &ask(FIRST, "U2"), PR).unwrap();
    sync(&h, &chat, Some("commented"));
    assert_eq!(chat.take(), [format!("add C1 {FIRST} memo")]);
    reactions::record_ask(&h.root, &ask(SECOND, "U3"), PR).unwrap();
    sync(&h, &chat, Some("commented"));
    assert_eq!(chat.take(), [format!("add C1 {SECOND} memo")]);
}

#[test]
fn a_call_that_fails_is_tried_again() {
    let h = home(Some("on"));
    let chat = Chat::default();
    reactions::record_ask(&h.root, &ask(FIRST, "U2"), PR).unwrap();
    chat.down.set(true);
    sync(&h, &chat, None);
    assert!(chat.take().is_empty());
    chat.down.set(false);
    sync(&h, &chat, None);
    assert_eq!(chat.take(), [format!("add C1 {FIRST} eyes")]);
}

#[test]
fn the_posted_result_is_the_owners_latest_review_after_the_ask() {
    let h = home(None);
    fs::write(
        h.root.join("work/connectors.yaml"),
        "connectors:\n- {kind: github, token: 'env:CB_SYNTH_GH'}\n",
    )
    .unwrap();
    let replies = h.base.join("http/api.github.com");
    fs::create_dir_all(&replies).unwrap();
    fs::write(replies.join("user.json"), r#"{"login": "me"}"#).unwrap();
    fs::write(replies.join("repos_o_r_pulls_7.json"), r#"{"number": 7}"#).unwrap();
    let row = |who: &str, state: &str, at: &str| json!({"user": {"login": who}, "state": state, "submitted_at": at});
    fs::write(
        replies.join("repos_o_r_pulls_7_reviews.json"),
        json!([
            row("me", "APPROVED", "2026-11-01T10:00:00Z"),
            row("me", "CHANGES_REQUESTED", "2026-11-03T10:00:00Z"),
            row("other", "APPROVED", "2026-11-04T10:00:00Z"),
            row("me", "DISMISSED", "2026-11-05T10:00:00Z"),
        ])
        .to_string(),
    )
    .unwrap();
    std::env::set_var("CB_SYNTH_GH", "synthetic");
    std::env::set_var("CAREERBREW_HTTP_FIXTURES", h.base.join("http"));
    let since = |at: &str| careerbrew_vault::clock::aware_at(at).unwrap();
    let after = review::my_review(&h.root, PR, since("2026-11-02T00:00:00+00:00"));
    let none = review::my_review(&h.root, PR, since("2026-11-04T00:00:00+00:00"));
    std::env::remove_var("CAREERBREW_HTTP_FIXTURES");
    std::env::remove_var("CB_SYNTH_GH");
    assert_eq!(after.unwrap().as_deref(), Some("changes"));
    assert_eq!(none.unwrap(), None);
}

#[test]
fn a_returning_change_request_keeps_its_pending_x() {
    // Intentional difference from Python (#3137): retain ownership on reversal.
    let h = home(Some("on"));
    let mut chat = Chat::default();
    std::env::set_var("CAREERBREW_NOW", "2023-11-16T00:00:00+00:00");
    reactions::record_ask(&h.root, &ask(FIRST, "U2"), PR).unwrap();
    sync(&h, &chat, Some("changes"));
    chat.fail_x_removal.set(true);
    sync(&h, &chat, Some("approved"));
    chat.owners.push("x"); // Slack would answer already_reacted.
    sync(&h, &chat, Some("changes"));
    chat.take();
    chat.fail_x_removal.set(false);
    sync(&h, &chat, Some("changes"));
    let recovered = chat.take();
    sync(&h, &chat, Some("approved"));
    std::env::remove_var("CAREERBREW_NOW");
    assert!(recovered.is_empty(), "{recovered:?}");
    assert!(chat.take().contains(&format!("remove C1 {FIRST} x")));
}

#[test]
fn a_later_review_replaces_the_first_while_the_ask_is_recent() {
    let h = home(Some("on"));
    let chat = Chat::default();
    std::env::set_var("CAREERBREW_NOW", "2023-11-16T00:00:00+00:00");
    reactions::record_ask(&h.root, &ask(FIRST, "U2"), PR).unwrap();
    sync(&h, &chat, Some("changes"));
    assert_eq!(chat.take(), [format!("add C1 {FIRST} x")]);
    sync(&h, &chat, Some("approved"));
    assert_eq!(
        chat.take(),
        [
            format!("remove C1 {FIRST} x"),
            format!("add C1 {FIRST} white_check_mark"),
        ]
    );
    // An old ask with a result is not looked up again.
    std::env::set_var("CAREERBREW_NOW", "2023-12-01T00:00:00+00:00");
    let asked = Cell::new(0);
    reactions::sync(&h.root, &chat, &|_, _| {
        asked.set(asked.get() + 1);
        Some("changes".to_owned())
    })
    .unwrap();
    std::env::remove_var("CAREERBREW_NOW");
    assert_eq!(asked.get(), 0);
    assert!(chat.take().is_empty());
}

#[test]
fn a_connector_the_policy_leaves_out_is_not_opened() {
    let h = home(Some("on"));
    fs::write(
        h.root.join("work/connectors.yaml"),
        "connectors:\n- {kind: slack, token: 'env:CB_SYNTH_SLACK'}\n",
    )
    .unwrap();
    std::env::set_var("CB_SYNTH_SLACK", "synthetic");
    let before = reactions::slack(&h.root).is_some();
    fs::write(
        h.root.join("plugins.lock.json"),
        r#"{"plugins": {"synth": {"name": "synth", "origin": "plugin:synth", "exec_allowed": true, "tree_sha256": "0"}}}"#,
    )
    .unwrap();
    fs::create_dir_all(h.root.join("plugins/synth")).unwrap();
    fs::write(
        h.root.join("plugins/synth/careerbrew-plugin.yaml"),
        "name: synth\nversion: 0.1.0\ndescription: Synthetic.\npolicy:\n  allowed_connectors: [github]\n",
    )
    .unwrap();
    let denied = reactions::slack(&h.root).is_none();
    std::env::remove_var("CB_SYNTH_SLACK");
    assert!(before);
    assert!(denied);
}

#[test]
fn a_review_on_the_second_page_counts_and_a_comment_keeps_an_approval() {
    let h = home(None);
    fs::write(
        h.root.join("work/connectors.yaml"),
        "connectors:\n- {kind: github, token: 'env:CB_SYNTH_GH'}\n",
    )
    .unwrap();
    let replies = h.base.join("http/api.github.com");
    fs::create_dir_all(&replies).unwrap();
    fs::write(replies.join("user.json"), r#"{"login": "me"}"#).unwrap();
    fs::write(replies.join("repos_o_r_pulls_7.json"), r#"{"number": 7}"#).unwrap();
    let row = |state: &str, at: &str| json!({"user": {"login": "me"}, "state": state, "submitted_at": at});
    let first: Vec<Value> = (0..100)
        .map(|_| row("CHANGES_REQUESTED", "2026-11-01T10:00:00Z"))
        .collect();
    fs::write(
        replies.join("repos_o_r_pulls_7_reviews.json"),
        json!(first).to_string(),
    )
    .unwrap();
    fs::write(
        replies.join("repos_o_r_pulls_7_reviews@&page=2.json"),
        json!([
            row("APPROVED", "2026-11-02T10:00:00Z"),
            row("COMMENTED", "2026-11-03T10:00:00Z"),
        ])
        .to_string(),
    )
    .unwrap();
    std::env::set_var("CB_SYNTH_GH", "synthetic");
    std::env::set_var("CAREERBREW_HTTP_FIXTURES", h.base.join("http"));
    let since = careerbrew_vault::clock::aware_at("2026-10-01T00:00:00+00:00").unwrap();
    let found = review::my_review(&h.root, PR, since);
    // Intentional difference from Python (#3137): the first 1,000
    // reviews are by others. The owner's approval is on page eleven.
    let others = serde_json::to_string(&vec![json!({"user":{"login":"other"}}); 100]).unwrap();
    for page in 1..=10 {
        let suffix = if page == 1 {
            String::new()
        } else {
            format!("@&page={page}")
        };
        fs::write(
            replies.join(format!("repos_o_r_pulls_7_reviews{suffix}.json")),
            &others,
        )
        .unwrap();
    }
    fs::write(
        replies.join("repos_o_r_pulls_7_reviews@&page=11.json"),
        json!([row("APPROVED", "2026-11-02T10:00:00Z")]).to_string(),
    )
    .unwrap();
    let late = review::my_review(&h.root, PR, since);
    std::env::remove_var("CAREERBREW_HTTP_FIXTURES");
    std::env::remove_var("CB_SYNTH_GH");
    assert_eq!(found.unwrap().as_deref(), Some("approved"));
    assert_eq!(late.unwrap().as_deref(), Some("approved"));
}
