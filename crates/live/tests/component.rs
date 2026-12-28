use careerbrew_live::{listen, live, notify, review};
use careerbrew_sessions::drafts;
use serde_json::json;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[path = "../../sessions/tests/support/environment.rs"]
mod environment;

#[test]
fn verdict_preserves_personal_and_evidence_rules() {
    let personal = json!({"id": "x", "triage": "act", "personal": true});
    assert_eq!(live::verdict(&personal, &Default::default()), "personal");
    let evidence = json!({"id": "y", "triage": "mine", "evidence": true, "personal": false});
    assert!(live::reaches_pm(&evidence));
    assert!(!live::reaches_pm(
        &json!({"id": "y", "triage": "mine", "evidence": true, "personal": true})
    ));
}

#[test]
fn codeowners_last_rule_and_reviewer_mentions() {
    let rules =
        review::parse_codeowners("* @all-dev\n/src/ @src-dev @org/team owner@example.com\n");
    assert_eq!(
        review::owners_of("src/a.py", &rules),
        ["src-dev", "org/team"]
    );
    assert_eq!(review::owners_of("README.md", &rules), ["all-dev"]);
}

/// test_issue_270: a pattern matches a path as GitHub matches it, and a
/// branch that needs three approvals refuses a draft with two people.
#[test]
fn codeowners_patterns_match_like_github() {
    for (pattern, path, hit) in [
        ("*", "a/b.py", true),
        ("/src/api/", "src/api/x/y.py", true),
        ("/src/api/", "lib/src/api/x.py", false),
        ("web/", "web/a.ts", true),
        ("*.ts", "web/deep/a.ts", true),
        ("docs/*", "docs/a.md", true),
        ("docs/*", "docs/sub/a.md", false),
        ("**/logs", "a/b/logs/x", true),
        ("apps/", "apps.py", false),
    ] {
        let rules = review::parse_codeowners(&format!("{pattern} @someone"));
        assert_eq!(
            !review::owners_of(path, &rules).is_empty(),
            hit,
            "{pattern} {path}"
        );
    }
    let root = tempfile::tempdir().unwrap();
    let two = review::check(root.path(), "@ana-dev @ben-dev", 3, "").unwrap();
    assert_eq!(two["ok"], false, "{two}");
}

#[test]
fn quiet_hours_include_start_and_exclude_end() {
    let at = |time| careerbrew_live::parse_time(&format!("2026-10-21T{time}:00+00:00")).unwrap();
    assert!(notify::in_quiet(at("19:00"), "19:00-08:00"));
    assert!(notify::in_quiet(at("07:59"), "19:00-08:00"));
    assert!(!notify::in_quiet(at("08:00"), "19:00-08:00"));
    assert!(!notify::in_quiet(at("18:59"), "19:00-08:00"));
    assert!(notify::in_quiet(at("12:30"), "12:00-13:00"));
    assert!(!notify::in_quiet(at("13:00"), "12:00-13:00"));
    assert!(!notify::in_quiet(at("03:00"), ""));
    // A time without a leading zero is the same time.
    for spec in ["19:00-8:00", "19:00-08:00"] {
        assert!(notify::in_quiet(at("03:00"), spec), "{spec}");
        assert!(!notify::in_quiet(at("09:00"), spec), "{spec}");
    }
    assert!(notify::in_quiet(at("09:30"), "9:00-17:00"));
    assert_eq!(notify::quiet_at("10:00", "a-b-c"), None);
}

#[test]
fn review_sessions_use_one_digest_per_request() {
    assert_eq!(
        listen::review_key("https://github.com/example/shop/pull/7"),
        listen::review_key("https://github.com/example/shop/pull/7")
    );
    assert_ne!(
        listen::review_key("https://github.com/example/shop/pull/7"),
        listen::review_key("https://github.com/example/shop/pull/8")
    );
}

/// Run the real provider in its own process. The workload sets its own
/// synthetic data root, clock, recorded HTTP responses and notifier PATH.
fn workload(case: &str) -> serde_json::Value {
    let home = tempfile::tempdir().unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_live-component"))
        .current_dir(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", home.path())
        .env("CAREERBREW_HOME", home.path())
        .env("CAREERBREW_KEY_FILE", home.path().join("backup.key"))
        .env("CAREERBREW_EVENTS", "off")
        .args(["--case", case])
        .output()
        .unwrap();
    assert!(output.status.success(), "{case}");
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["cases"][0]["id"], case);
    let row = &report["cases"][0]["result"];
    assert!(row.get("error").is_none(), "{case}: {}", row["error"]);
    row.clone()
}

#[test]
fn owner_sources_win_and_plugin_rosters_stay_separate() {
    let roster = workload("source-roster");
    assert_eq!(roster["sources"][0]["name"], "chat");
    assert_eq!(roster["sources"][0]["origin"], "user");
    assert_eq!(roster["sources"][1]["origin"], "plugin:acme-live");
    assert_eq!(roster["team"][0]["name"], "Sam Lee");
    assert_eq!(roster["own_roster"], json!([]));
    assert_eq!(roster["bad"], json!(vec!["LiveError"; 6]));
}

#[test]
fn cycle_retains_cursors_and_does_not_repeat_work() {
    let cycle = workload("live-cycle");
    let verdicts = &cycle["first"]["verdicts"];
    assert_eq!(verdicts["chat:1792929600.000100"], "answer");
    assert_eq!(verdicts["tickets:PROJ-7"], "evidence");
    assert_eq!(cycle["second"]["followups"], json!([]));
    assert_eq!(
        cycle["unchanged_state"],
        json!({"seen":true, "followed":true})
    );
    assert_eq!(cycle["stopped_error"], "LiveError");
    assert_eq!(cycle["lock_error"], "LiveError");
    assert_eq!(
        cycle["restarted"]["sources"][1]["since"],
        "2026-10-21T14:20:00Z"
    );
    assert_eq!(cycle["clean"]["any"], false);
}

#[test]
fn listening_leaves_drafts_and_one_content_free_review_session() {
    let result = workload("listen-drafts");
    assert_eq!(result["holding"], true);
    assert_eq!(
        result["review_notes"],
        json!({"link":true, "draft":true, "verdict":true})
    );
    assert_eq!(result["updates"].as_array().unwrap().len(), 1);
    assert_eq!(result["second"]["followups"], json!([]));
    assert_eq!(result["kept_text"], "my own words, written earlier");
    let sessions = result["sessions"].as_object().unwrap();
    assert_eq!(sessions.len(), 1);
    let session = &sessions[&listen::review_key("https://github.com/example-shop/api/pull/9")];
    assert_eq!(session.as_object().unwrap().len(), 4);
    assert_eq!(session["status"], "requested");
    assert_eq!(session["event"], "chat:1792936860.000200");
    assert!(session["opened"].is_string());
    assert_eq!(session["url"], "https://github.com/example-shop/api/pull/9");
    assert_eq!(result["clean"]["any"], false);
    let links = workload("link-review");
    assert_eq!(
        links["re_review"][0]["actions"]
            .as_array()
            .unwrap()
            .last()
            .unwrap(),
        "review session kept: one is already open for this request"
    );
}

#[test]
fn review_asks_require_people_and_reject_foreign_hosts() {
    let result = workload("review-selection");
    assert_eq!(result["shop"]["needed"], json!({"int":"2"}));
    assert_eq!(result["shop"]["people"][0]["login"], "ana-dev");
    assert_eq!(result["shop"]["people"][1]["login"], "ben-dev");
    assert_eq!(result["tools"]["status"], "short");
    assert_eq!(result["extra"]["status"], "ready");
    assert_eq!(result["mismatch"], "ReviewAskError");
    assert_eq!(result["patterns"], json!([true, true, false, false, true]));
    for (index, ok) in [false, false, true, false, false].into_iter().enumerate() {
        assert_eq!(result["checks"][index]["ok"], ok);
    }
}

#[test]
fn notifications_batch_once_and_respect_quiet_hours_and_caps() {
    let dedup = workload("notify-dedup");
    assert_eq!(dedup["first"]["reason"], "sent");
    assert_eq!(dedup["repeated"]["reason"], "");
    assert_eq!(dedup["repeated"]["new"], json!({"int":"0"}));
    assert_eq!(dedup["notifier_clean"], true);
    assert_eq!(dedup["sealed"], true);
    let timed = workload("notify-time");
    assert_eq!(timed["held"]["reason"], "quiet");
    assert_eq!(timed["released"]["reason"], "sent");
    assert_eq!(timed["away_calls"][0][0], "alerter");
    assert_eq!(timed["capped"]["reason"], "cap");
    assert_eq!(timed["early"]["reason"], "");
    assert_eq!(timed["due"]["reason"], "sent");
}

/// A draft store that gives the listed read-backs in turn.
struct OtherText {
    root: PathBuf,
    reads: Mutex<VecDeque<Option<&'static str>>>,
}

impl drafts::Backend for OtherText {
    fn root(&self) -> &Path {
        &self.root
    }

    fn clear(&self, _target: &str) -> careerbrew_projects::Result<()> {
        Ok(())
    }

    fn save(&self, _target: &str, _text: &str) -> careerbrew_projects::Result<()> {
        Ok(())
    }

    fn read(&self, _target: &str) -> careerbrew_projects::Result<Option<String>> {
        Ok(self
            .reads
            .lock()
            .unwrap()
            .pop_front()
            .unwrap()
            .map(str::to_owned))
    }
}

/// test_issue_269: the live save tells a draft that was not cleared from a
/// saved draft that differs. The reads are: before the save, after the
/// clear, after the save.
#[test]
fn a_draft_the_store_keeps_wrong_is_logged_by_its_cause() {
    let _environment = environment::RestoreEnv::capture(&[
        "HOME",
        "CAREERBREW_HOME",
        "CAREERBREW_KEY_FILE",
        "CAREERBREW_EVENTS",
        "CAREERBREW_ENCRYPT",
    ]);
    for (reads, status, line) in [
        (vec![None, Some("an old draft")], "not_cleared", None),
        (vec![None, None, Some("first\nother")], "mismatch", Some(2)),
    ] {
        let home = tempfile::tempdir().unwrap();
        let root = home.path().join("data");
        std::fs::create_dir_all(&root).unwrap();
        std::env::set_var("HOME", home.path());
        std::env::set_var("CAREERBREW_HOME", &root);
        std::env::set_var("CAREERBREW_KEY_FILE", home.path().join("backup.key"));
        std::env::set_var("CAREERBREW_ENCRYPT", "off");
        std::env::remove_var("CAREERBREW_EVENTS");
        let backend = OtherText {
            root: root.join("other"),
            reads: Mutex::new(reads.into()),
        };
        listen::save_draft_to(&root, "C1/kept.1", "first\nsecond", &backend).unwrap_err();
        let logged = careerbrew_live::read_jsonl(&root, "logs/events.jsonl").unwrap();
        assert_eq!(logged.len(), 1, "{logged:?}");
        assert_eq!(logged[0]["event"], "draft.replace");
        assert_eq!(logged[0]["status"], status);
        assert_eq!(logged[0].get("line").and_then(|v| v.as_u64()), line);
    }
}

fn said(call: &serde_json::Value, flag: &str) -> String {
    let args = call.as_array().unwrap();
    let at = args.iter().position(|arg| arg == flag).unwrap();
    args[at + 1].as_str().unwrap().to_owned()
}

#[test]
fn a_notification_follows_its_kind_and_its_thread() {
    let got = workload("notify-dedup");
    // The workload writes a whole number as {"int": "<digits>"}.
    let int = |n: u8| json!({"int": n.to_string()});
    // Kind sets the priority and the first project adds one. Bot and personal
    // events are not candidates.
    assert_eq!(
        got["priorities"],
        json!({"pagerduty:P1": int(5), "slack:C1:1.0": int(4), "github:pr-9": int(4),
            "slack:C3:3.0": int(4), "slack:old": int(4)})
    );
    let call = &got["first_calls"][0];
    assert!(said(call, "-subtitle").starts_with("4 new for you: 1 page"));
    assert_eq!(said(call, "-actions"), "Open,Snooze");
    assert!(!got["first_calls"].to_string().contains("billing"));
    let items = |view: &str| got[view]["items"].as_array().unwrap().clone();
    let first = items("first_view");
    // An old event is not news, so it never becomes a notification.
    assert_eq!(first.len(), 4, "{first:?}");
    assert!(!got["first_view"].to_string().contains("slack:old"));
    let dm = first.iter().find(|row| row["kind"] == "dm").unwrap();
    assert_eq!(dm["refs"], json!(["slack:C1:1.0"]));
    // A reply in the thread joins the notification, the owner's answer closes
    // it, and a new ask in the thread opens it again.
    assert_eq!(got["merged"]["new"], int(0));
    assert_eq!(got["merged"]["open"], int(4));
    assert_eq!(got["closed"]["open"], int(3));
    assert_eq!(got["reopened"]["open"], int(4));
    let last = items("reopened_view");
    let again = last.iter().find(|row| row["id"] == dm["id"]).unwrap();
    assert_eq!(again["status"], "new");
    assert_eq!(again["count"], int(3));
    assert_eq!(
        again["refs"],
        json!(["slack:C1:1.0", "slack:C1:2.0", "slack:C1:new"])
    );
}

#[test]
fn a_held_capped_or_snoozed_notification_waits_its_turn() {
    let got = workload("notify-time");
    for row in got["held_view"]["items"].as_array().unwrap() {
        assert_eq!(row["popup"], "held:quiet");
    }
    assert_eq!(
        said(&got["away_calls"][0], "-subtitle"),
        "While you were away: 1 page, 1 direct message"
    );
    // The capped one never pops later: the next day shows only its own.
    assert_eq!(got["cap_calls"].as_array().unwrap().len(), 2);
    assert_eq!(
        said(&got["cap_calls"][1], "-subtitle"),
        "Slack: a direct message asks you"
    );
    let snoozed = &got["snoozed"]["items"][0];
    assert_eq!(snoozed["status"], "snoozed");
    assert!(snoozed["snooze_until"]
        .as_str()
        .unwrap()
        .starts_with("2026-10-21T11:00"));
    assert_eq!(got["snooze_calls"].as_array().unwrap().len(), 2);
}

#[test]
fn a_late_click_on_a_dismissed_suggestion_changes_nothing() {
    let got = workload("notify-suggestions");
    let call = &got["first_calls"][0];
    assert_eq!(
        said(call, "-subtitle"),
        "careerbrew: an agent proposes a task"
    );
    assert_eq!(said(call, "-actions"), "Accept,Dismiss,Snooze");
    assert_eq!(got["late"], "");
    let item = &got["late_view"]["items"][0];
    assert_eq!(item["status"], "done");
    assert_eq!(item["resolved"], "decided");
}
