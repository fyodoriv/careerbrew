//! Native live-feed source adapters and cycle behavior (#267, #2088 Part A).
//! These tests use synthetic fixtures.

use careerbrew_feed::feed;
use careerbrew_live::{cli, live};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::SystemTime;

const NOW: &str = "2026-10-25T16:00:00+00:00";
/// The clock and the data root are process environment, so one test runs at a
/// time.
static ENV: Mutex<()> = Mutex::new(());

struct Home {
    _dir: tempfile::TempDir,
    _lock: MutexGuard<'static, ()>,
    base: PathBuf,
    root: PathBuf,
    inbox: PathBuf,
}

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn at(time: &str) {
    std::env::set_var("CAREERBREW_NOW", time);
}

fn home() -> Home {
    let lock = ENV.lock().unwrap_or_else(PoisonError::into_inner);
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let root = base.join("data");
    let inbox = base.join("inbox");
    for path in [&root, &inbox, &base.join("home")] {
        fs::create_dir_all(path).unwrap();
    }
    fs::write(root.join(".plaintext"), "").unwrap();
    std::env::set_var("HOME", base.join("home"));
    std::env::set_var(
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(&root),
    );
    std::env::set_var("CAREERBREW_KEY_FILE", base.join("backup.key"));
    std::env::set_var("CAREERBREW_EVENTS", "off");
    std::env::set_var("CAREERBREW_NOTIFY", "off");
    at(NOW);
    Home {
        _dir: dir,
        _lock: lock,
        base,
        root,
        inbox,
    }
}

fn fixture(name: &str) -> String {
    fs::read_to_string(repo().join("tests/fixtures/live").join(name)).unwrap()
}

/// A home with the fixture's file sources started.
fn started() -> Home {
    let h = home();
    let sources = fixture("sources.yaml").replace("@DIR@", h.inbox.to_str().unwrap());
    live::start(&h.root, &sources).unwrap();
    h
}

/// One inbox file, dated at the test's clock.
fn put(h: &Home, name: &str, text: Option<&str>) {
    let path = h.inbox.join(format!("{name}.json"));
    let body = text.map_or_else(|| fixture(&format!("{name}.json")), str::to_owned);
    fs::write(&path, body).unwrap();
    let now = std::env::var("CAREERBREW_NOW").unwrap();
    let stamp = careerbrew_live::parse_time(&now).unwrap().timestamp();
    let file = fs::OpenOptions::new().write(true).open(&path).unwrap();
    file.set_modified(SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(stamp as u64))
        .unwrap();
}

fn cycle(h: &Home) -> Value {
    live::cycle(&h.root, true).unwrap()
}

fn row<'a>(rec: &'a Value, source: &str) -> &'a Value {
    &rec["sources"][source]
}

fn rules(h: &Home, text: &str) {
    fs::create_dir_all(h.root.join("work")).unwrap();
    fs::write(h.root.join("work/feed-rules.yaml"), text).unwrap();
}

fn events(h: &Home) -> Vec<Value> {
    feed::load(&h.root).unwrap()
}

#[test]
fn a_cycle_names_each_required_source_it_did_not_store() {
    let h = started();
    put(&h, "chat", None);
    let rec = cycle(&h);
    assert_eq!(rec["status"], "failed", "{rec}");
    assert_eq!(rec["not_stored"], json!(["tickets"]), "mail is optional");
    assert_eq!(row(&rec, "chat")["new"], 3);
    assert_eq!(row(&rec, "chat")["skipped"], 1);
    assert_eq!(
        rec["actions"][0],
        "pull tickets again, then run: careerbrew work live cycle"
    );
}

#[test]
fn a_quiet_reply_counts_as_stored_and_a_raw_ticket_reply_is_read() {
    let h = started();
    put(&h, "chat", None);
    put(&h, "tickets", Some(r#"{"tickets": []}"#));
    let rec = cycle(&h);
    assert_eq!(rec["status"], "ok", "{rec}");
    assert_eq!(rec["not_stored"], json!([]));
    let tickets = row(&rec, "tickets");
    assert_eq!(tickets["pulled"], true);
    assert_eq!(tickets["stored"], true);
    assert_eq!(tickets["items"], 0);

    put(
        &h,
        "tickets",
        Some(
            r#"{"tickets":[{"key":"PROJ-9","fields":{"summary":"Fix the login","updated":"2026-10-25T15:00:00Z","status":{"name":"In Progress"}}}]}"#,
        ),
    );
    let rec = cycle(&h);
    assert_eq!(rec["status"], "ok", "{rec}");
    assert_eq!(row(&rec, "tickets")["new"], 1);
    assert_eq!(row(&rec, "tickets")["skipped"], 0);
    assert!(events(&h)
        .iter()
        .any(|e| e["id"] == "tickets:PROJ-9:2026-10-25T15:00:00Z:In Progress"));
}

#[test]
fn polling_an_unchanged_reply_never_renews_it() {
    let h = started();
    put(&h, "chat", None);
    put(&h, "tickets", None);
    assert_eq!(cycle(&h)["status"], "ok");
    let rec = cycle(&h);
    assert_eq!(rec["not_stored"], json!([]), "still within the limit");
    for name in ["chat", "tickets"] {
        assert_eq!(row(&rec, name)["pulled"], false, "{rec}");
        assert_eq!(row(&rec, name)["stored"], false, "{rec}");
    }
    at("2026-10-25T16:16:00+00:00");
    assert_eq!(cycle(&h)["not_stored"], json!(["chat", "tickets"]));
    put(&h, "tickets", None);
    assert_eq!(cycle(&h)["not_stored"], json!(["chat"]));
}

#[test]
fn a_broken_inbox_fails_only_its_source_and_names_the_fix() {
    let h = started();
    put(&h, "chat", Some("not json at all"));
    put(&h, "tickets", None);
    let rec = cycle(&h);
    assert_eq!(rec["not_stored"], json!(["chat"]), "{rec}");
    let why = row(&rec, "chat")["error"].as_str().unwrap();
    assert!(why.contains("not JSON"), "{why}");
    assert_eq!(row(&rec, "tickets")["new"], 1);
}

#[test]
fn each_stored_event_gets_one_verdict_and_only_your_evidence_reaches_the_update() {
    let h = started();
    rules(
        &h,
        "rules:\n- {name: shipped, when: {source: tickets, actor: me}, evidence: true}\n- {name: all, when: {source: chat}, evidence: true}\n",
    );
    put(&h, "chat", None);
    put(&h, "tickets", None);
    let rec = cycle(&h);
    let verdicts = rec["verdicts"].as_object().unwrap();
    let evidence: Vec<&String> = verdicts
        .iter()
        .filter(|(_, v)| *v == "evidence")
        .map(|(id, _)| id)
        .collect();
    assert_eq!(evidence, ["tickets:PROJ-7"], "{rec}");
    for e in events(&h) {
        let marked = e["evidence"] == true && e["personal"] != true;
        assert_eq!(marked, e["id"] == "tickets:PROJ-7", "{e}");
    }

    let h = {
        drop(h);
        started()
    };
    rules(
        &h,
        "rules:\n- {name: shipped, when: {source: tickets, actor: me}, evidence: true}\n",
    );
    put(&h, "chat", None);
    put(&h, "tickets", None);
    let rec = cycle(&h);
    assert_eq!(
        rec["verdicts"],
        json!({
            "chat:1792929600.000100": "answer",
            "chat:1792929660.000200": "skip",
            "chat:1792929720.000300": "read",
            "tickets:PROJ-7": "evidence",
        })
    );
    let actions = rec["actions"].to_string();
    assert!(
        actions.contains("1 item(s) reach the PM draft"),
        "{actions}"
    );
    assert!(actions.contains("answer 1 open ask(s)"), "{actions}");
}

#[test]
fn the_pm_rule_needs_your_own_evidence_that_is_not_personal() {
    let row = json!({"id": "x", "triage": "mine", "evidence": true, "personal": false});
    let with = |key: &str, value: Value| {
        let mut row = row.clone();
        row[key] = value;
        row
    };
    assert!(live::reaches_pm(&row));
    assert!(!live::reaches_pm(&with("personal", json!(true))));
    assert!(!live::reaches_pm(&with("evidence", json!(false))));
    let none = std::collections::BTreeSet::new();
    assert_eq!(
        live::verdict(&with("personal", json!(true)), &none),
        "personal"
    );
    assert_eq!(live::verdict(&with("triage", json!("act")), &none), "done");
}

#[test]
fn cursors_move_only_for_sources_that_stored_and_a_stop_keeps_them() {
    let h = started();
    put(&h, "tickets", None);
    cycle(&h);
    let status = live::status(&h.root).unwrap();
    let since: Vec<(&str, &str)> = status["sources"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| (s["name"].as_str().unwrap(), s["since"].as_str().unwrap()))
        .collect();
    assert_eq!(
        since,
        [
            ("chat", ""),
            ("tickets", "2026-10-21T14:20:00Z"),
            ("mail", "")
        ]
    );
    assert_eq!(status["last"]["not_stored"], json!(["chat"]));
    assert_eq!(
        live::stop(&h.root).unwrap(),
        json!({"was_running": true, "cycles": 1})
    );
    let why = live::cycle(&h.root, true).unwrap_err().message;
    assert!(why.contains("stopped"), "{why}");
    let again = live::start(&h.root, "").unwrap();
    assert_eq!(again["sources"][1]["since"], "2026-10-21T14:20:00Z");
}

#[test]
fn a_stop_during_a_cycle_is_kept_and_one_cycle_runs_at_a_time() {
    let h = started();
    put(&h, "tickets", None);
    let root = h.root.clone();
    live::cycle_with_publish(&h.root, true, &live::Provider, |_, _| {
        live::stop(&root).unwrap();
        json!({})
    })
    .unwrap();
    let status = live::status(&h.root).unwrap();
    assert_eq!(status["running"], false);
    assert_eq!(status["cycles"], 1);

    live::start(&h.root, "").unwrap();
    let _held = feed::CycleLock::new(&h.root).unwrap();
    let why = live::cycle(&h.root, true).unwrap_err().message;
    assert!(why.contains("another live cycle is running"), "{why}");
}

#[test]
fn a_bad_source_names_the_fix_and_saves_nothing() {
    let h = home();
    for (source, error) in [
        (
            json!({"name": "Chat Room", "kind": "chat", "inbox": "x"}),
            "short lowercase name",
        ),
        (
            json!({"name": "chat", "kind": "pager", "inbox": "x"}),
            "kind must be one of",
        ),
        (json!({"name": "chat", "kind": "chat"}), "needs inbox"),
        (
            json!({"name": "chat", "kind": "chat", "adapter": "connector"}),
            "needs connector",
        ),
        (
            json!({"name": "chat", "kind": "chat", "inbox": "x", "host": "y"}),
            "unknown key host",
        ),
    ] {
        let text = json!({"sources": [source]}).to_string();
        let why = live::save_sources(&h.root, &text).unwrap_err().message;
        assert!(why.contains(error), "{error}: {why}");
        assert!(live::sources(&h.root).unwrap().is_empty());
    }
}

#[test]
fn a_connector_that_is_not_connected_fails_its_source_and_other_errors_stay_hidden() {
    let h = home();
    live::start(
        &h.root,
        "sources: [{name: chat, kind: chat, required: true, adapter: connector, connector: slack}]",
    )
    .unwrap();
    let mut rec = cycle(&h);
    assert_eq!(rec["not_stored"], json!(["chat"]));
    let why = row(&rec, "chat")["error"].as_str().unwrap().to_owned();
    assert!(why.contains("careerbrew connect slack"), "{why}");

    rec["sources"]["chat"]["error_kind"] = json!("RuntimeError");
    rec["sources"]["chat"]["error"] = json!("host chat.example.com refused");
    let (code, out) = cli::cycle_output(&rec, &live::sources(&h.root).unwrap());
    assert_eq!(code, 1, "{out}");
    assert!(!out.contains("chat.example.com"), "{out}");
    assert!(out.contains("RuntimeError (details hidden"), "{out}");
}

/// The cycle itself records the error of a failed connector read, and a
/// piped stdout hides its text.
#[test]
fn a_cycle_records_a_failed_connector_read_and_a_pipe_hides_its_text() {
    let h = home();
    fs::create_dir_all(h.root.join("work")).unwrap();
    fs::write(
        h.root.join("work/connectors.yaml"),
        "connectors:\n- {kind: slack, token: 'env:CB_SYNTH_SLACK'}\n",
    )
    .unwrap();
    let replies = h.base.join("http/slack.com");
    fs::create_dir_all(&replies).unwrap();
    fs::write(replies.join("api_auth.test.json"), r#"{"__status": 503}"#).unwrap();
    live::start(
        &h.root,
        "sources: [{name: chat, kind: chat, required: true, adapter: connector, connector: slack}]",
    )
    .unwrap();
    std::env::set_var("CB_SYNTH_SLACK", "synthetic");
    std::env::set_var("CAREERBREW_HTTP_FIXTURES", h.base.join("http"));
    let rec = cycle(&h);
    std::env::remove_var("CAREERBREW_HTTP_FIXTURES");
    std::env::remove_var("CB_SYNTH_SLACK");
    let source = row(&rec, "chat");
    let why = source["error"].as_str().unwrap();
    let class = source["error_kind"].as_str().unwrap();
    assert!(why.contains("503"), "{rec}");
    assert_eq!(class, "HTTPError", "{rec}");
    assert_eq!(rec["not_stored"], json!(["chat"]));
    let (code, out) = cli::cycle_output(&rec, &live::sources(&h.root).unwrap());
    assert_eq!(code, 1, "{out}");
    assert!(!out.contains(why), "{out}");
    assert!(out.contains(&format!("{class} (details hidden")), "{out}");
}

#[test]
fn the_cycle_record_holds_no_message_text() {
    let h = started();
    put(&h, "chat", None);
    cycle(&h);
    for file in ["work/live/cycles.jsonl", "work/live/state.json"] {
        let text = fs::read_to_string(h.root.join(file)).unwrap();
        assert!(!text.contains("LIVEZEBRA"), "{file}");
    }
}

#[test]
fn the_fixture_runs_without_a_plugin() {
    let h = started();
    assert!(careerbrew_setup::plugins::installed().unwrap().is_empty());
    for name in ["chat", "tickets", "mail"] {
        put(&h, name, None);
    }
    let rec = cycle(&h);
    assert_eq!(rec["status"], "ok", "{rec}");
    let new: i64 = rec["sources"]
        .as_object()
        .unwrap()
        .values()
        .map(|r| r["new"].as_i64().unwrap())
        .sum();
    assert_eq!(new, 4);
}

/// A plugin folder with only live sources and a roster.
fn plugin(h: &Home) -> PathBuf {
    let dir = h.base.join("plug");
    fs::create_dir_all(dir.join("live")).unwrap();
    fs::write(
        dir.join("careerbrew-plugin.yaml"),
        "name: acme-live\nversion: 0.1.0\nlive: {sources: live/sources.yaml, team: live/team.yaml}\n",
    )
    .unwrap();
    fs::write(
        dir.join("live/sources.yaml"),
        format!(
            "sources:\n- {{name: paging, kind: paging, required: true, adapter: file, inbox: {}/paging.json}}\n- {{name: chat, kind: chat, adapter: file, inbox: /nowhere.json}}\n",
            h.inbox.display()
        ),
    )
    .unwrap();
    fs::write(
        dir.join("live/team.yaml"),
        "team:\n- {name: Sam Lee, chat: U0SAM}\n",
    )
    .unwrap();
    dir
}

fn installed_file(name: &str) -> PathBuf {
    careerbrew_setup::plugins::installed().unwrap()[0]
        .root
        .join("live")
        .join(name)
}

#[test]
fn a_plugin_supplies_only_its_sources_and_roster() {
    let h = started();
    careerbrew_setup::plugins::add(&plugin(&h), false).unwrap();
    let sources = live::sources(&h.root).unwrap();
    let origin = |name: &str| {
        sources
            .iter()
            .find(|s| s["name"] == name)
            .unwrap_or_else(|| panic!("no source {name}"))["origin"]
            .clone()
    };
    assert_eq!(origin("paging"), "plugin:acme-live");
    assert_eq!(origin("chat"), "user", "the owner's source wins");
    let roster = live::roster(&h.root).unwrap();
    assert_eq!(roster.len(), 1);
    assert_eq!(roster[0]["name"], "Sam Lee");
    assert!(careerbrew_projects::team::load(&h.root).unwrap().is_empty());
    put(
        &h,
        "paging",
        Some(
            r#"[{"id":"P1","at":"2026-10-25T15:58:00Z","title":"disk full on db-1","actor":"bot","actor_id":"U0SAM"}]"#,
        ),
    );
    put(&h, "chat", None);
    put(&h, "tickets", None);
    assert_eq!(cycle(&h)["status"], "ok");
    let event = events(&h)
        .into_iter()
        .find(|e| e["id"] == "paging:P1")
        .unwrap();
    assert_eq!(event["team"], json!(["Sam Lee"]));
    assert_eq!(event["origin"], "plugin:acme-live");
}

#[test]
fn a_broken_plugin_roster_is_skipped_and_a_broken_source_file_names_the_fix() {
    let h = started();
    careerbrew_setup::plugins::add(&plugin(&h), false).unwrap();
    fs::write(installed_file("team.yaml"), "team: [unclosed\n").unwrap();
    assert!(live::roster(&h.root).unwrap().is_empty());
    put(&h, "chat", None);
    put(&h, "tickets", None);
    put(&h, "paging", Some("[]"));
    let rec = cycle(&h);
    assert_eq!(rec["status"], "ok", "{rec}");
    fs::write(installed_file("sources.yaml"), "sources: [unclosed\n").unwrap();
    let why = live::cycle(&h.root, true).unwrap_err().message;
    assert!(why.contains("not YAML"), "{why}");
}

#[test]
fn the_manifest_checks_each_live_file() {
    let h = home();
    let dir = h.base.join("p");
    fs::create_dir_all(&dir).unwrap();
    fs::write(h.base.join("out.yaml"), "sources: []\n").unwrap();
    for (live_key, error) in [
        (json!({"bogus": "x"}), "live maps sources and team"),
        (
            json!({"sources": "../out.yaml"}),
            "inside the plugin folder",
        ),
        (json!({"team": "missing.yaml"}), "inside the plugin folder"),
    ] {
        let data = json!({"name": "acme-live", "version": "1", "live": live_key});
        let why = careerbrew_setup::plugins::validate_manifest(&data, &dir)
            .unwrap_err()
            .message;
        assert!(why.contains(error), "{live_key}: {why}");
    }
}

/// A home whose history is saved, after one idle cycle.
fn idle() -> Home {
    let h = started();
    put(&h, "chat", None);
    put(&h, "tickets", None);
    cycle(&h);
    let rec = cycle(&h);
    assert!(rec.get("health").is_none(), "{rec}");
    h
}

fn modified(path: &Path) -> SystemTime {
    fs::metadata(path).unwrap().modified().unwrap()
}

fn write_at(path: &Path, bytes: &[u8], changed: SystemTime) {
    fs::write(path, bytes).unwrap();
    let file = fs::OpenOptions::new().write(true).open(path).unwrap();
    file.set_modified(changed).unwrap();
}

/// #3242: damage is named in the first idle cycle after it, until the repair.
#[test]
fn an_idle_cycle_names_a_damaged_history_file() {
    let h = idle();
    for name in ["events.jsonl", "originals.jsonl"] {
        let file = format!("work/feed/{name}");
        let path = h.root.join(&file);
        let good = fs::read(&path).unwrap();
        let bad = [good.as_slice(), b"{broken\n"].concat();
        fs::write(&path, bad).unwrap();
        for _ in 0..2 {
            let rec = cycle(&h);
            assert_eq!(rec["health"]["damaged"], json!([file]), "{rec}");
            assert!(rec["actions"].to_string().contains(&file), "{rec}");
        }
        fs::write(&path, &good).unwrap();
        let rec = cycle(&h);
        assert!(rec.get("health").is_none(), "{rec}");
    }
}

/// #3242: a file with the size and change time of the last good read is not
/// opened, so an idle cycle reads no history rows.
#[test]
fn an_idle_cycle_reads_no_unchanged_history() {
    let h = idle();
    let path = h.root.join("work/feed/events.jsonl");
    let changed = modified(&path);
    let size = fs::metadata(&path).unwrap().len() as usize;
    write_at(&path, "x".repeat(size).as_bytes(), changed);
    let rec = cycle(&h);
    assert!(rec.get("health").is_none(), "the file was read: {rec}");
    write_at(
        &path,
        "x".repeat(size).as_bytes(),
        changed + std::time::Duration::from_secs(1),
    );
    let rec = cycle(&h);
    assert_eq!(
        rec["health"]["damaged"],
        json!(["work/feed/events.jsonl"]),
        "{rec}"
    );
}
