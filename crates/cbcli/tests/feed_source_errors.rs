//! A connector that cannot be read is named in Today and Setup (#3332):
//! made-up Slack answers, a made-up PagerDuty on the loopback address,
//! synthetic homes, no real service.
mod port_home;
use port_home::Home;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

const NINE: &str = "2026-10-20T09:00:00";
const TEN: &str = "2026-10-20T10:00:00";
const TURN: &[&str] = &["__day-watch", "--interval=1", "--turns=1"];
const SETTINGS: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n");
const TASK: (&str, &str) = (
    "work/tasks.yaml",
    "tasks:\n- id: t1\n  title: Ship the parser cleanup\n  status: open\n  source: user\n",
);
const TOKEN: &str = "test-token-not-real";
const STATE: &str = "work/feed/source-errors.json";
/// A watcher runs a turn only when its state is on.
const WATCH: (&str, &str) = ("day/watch.json", r#"{"state":"on"}"#);

fn home(connector: &str) -> Home {
    // The web answers resolve the secret in this process.
    std::env::set_var("CB_TEST_TOKEN", TOKEN);
    let connectors = format!("connectors:\n- {connector}\n");
    Home::new(&[SETTINGS, TASK, WATCH, ("work/connectors.yaml", &connectors)])
}

fn slack_home() -> Home {
    home("{kind: slack, token: 'env:CB_TEST_TOKEN'}")
}

/// Recorded Slack answers that each case writes itself.
struct Slack(tempfile::TempDir);

impl Slack {
    fn new() -> Self {
        let slack = Self(tempfile::tempdir().unwrap());
        slack.signed_in();
        slack.put("api_search.messages", &found(&[]));
        slack.put(
            "api_conversations.replies",
            &json!({"ok": true, "messages": []}),
        );
        slack
    }
    fn put(&self, name: &str, value: &Value) {
        let folder = self.0.path().join("slack.com");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(format!("{name}.json")), value.to_string()).unwrap();
    }
    fn signed_in(&self) {
        let who = json!({"ok": true, "user_id": "U0ME", "url": "https://example.slack.com"});
        self.put("api_auth.test", &who);
    }
    fn signed_out(&self) {
        self.put(
            "api_auth.test",
            &json!({"ok": false, "error": "token_revoked"}),
        );
    }
    fn run(&self, home: &Home, now: &str, args: &[&str]) -> String {
        let envs = [
            ("CAREERBREW_HTTP_FIXTURES", self.0.path().to_str().unwrap()),
            ("CB_TEST_TOKEN", TOKEN),
            ("CAREERBREW_NOTIFY", "off"),
        ];
        let run = || {
            let (code, out, err) = home.run_with(now, &envs, args);
            assert_eq!(code, i32::from(out.contains(", 1 error(s)")), "{out}{err}");
            out
        };
        if args == TURN {
            turn_that_pulls(home, run)
        } else {
            run()
        }
    }
}

/// The feed reads that the home has logged.
fn pulls(home: &Home) -> usize {
    let log = std::fs::read_to_string(home.data.join("logs/events.jsonl")).unwrap_or_default();
    log.matches("\"work.feed.pull\"").count()
}

/// One watcher turn that reads the feed. The checkpoint goes first: it keeps
/// the real time, so the next turn of a test would skip the feed.
fn turn_that_pulls(home: &Home, run: impl FnOnce() -> String) -> String {
    let _ = std::fs::remove_file(home.data.join("day/cursors.json"));
    let before = pulls(home);
    let out = run();
    assert_eq!(pulls(home), before + 1, "the turn read no feed: {out}");
    out
}

/// One search answer with a message in each of these channels, newest first.
fn found(channels: &[&str]) -> Value {
    let matches: Vec<Value> = channels
        .iter()
        .enumerate()
        .map(|(n, channel)| {
            let ts = format!("{}.000100", 1_792_400_000 - n * 100);
            let link = format!(
                "https://example.slack.com/archives/{channel}/p{}",
                ts.replace('.', "")
            );
            json!({"ts": ts, "user": "U0SAM", "username": "sam", "text": "synthetic note",
                "permalink": link, "channel": {"id": channel, "name": "eng"}})
        })
        .collect();
    json!({"ok": true, "messages": {"matches": matches}})
}

fn answer(home: &Home, now: &str, path: &str) -> Value {
    let (status, body) = home.get(now, path).unwrap();
    assert_eq!(status, 200, "{path}: {body}");
    body
}

/// The source rows of the health list on Today.
fn today(home: &Home, now: &str) -> Value {
    answer(home, now, "/api/today")["feed_health"].clone()
}

/// The one connector row of Setup.
fn setup(home: &Home, now: &str) -> Value {
    let rows = answer(home, now, "/api/setup")["connectors"].clone();
    assert_eq!(rows.as_array().unwrap().len(), 1, "{rows}");
    rows[0].clone()
}

fn assert_named(home: &Home, now: &str, kind: &str, name: &str, class: &str) {
    let health = today(home, now);
    assert_eq!(health["status"], "error", "{health}");
    let sources = health["sources"].as_array().unwrap();
    assert_eq!(sources.len(), 1, "one source, one message: {health}");
    assert_eq!(health["reason"], "connector-gap");
    assert_eq!(
        health["commands"],
        json!([format!("careerbrew connect {kind}")])
    );
    assert_eq!(sources[0]["name"], format!("{kind} connector"));
    assert_eq!(sources[0]["health"], "error");
    assert_eq!(
        sources[0]["note"],
        format!(
            "could not be read since 2026-10-20 09:00 UTC ({class}). Run `careerbrew connect {kind}`."
        )
    );
    let row = setup(home, now);
    assert_eq!(row["ready"], false, "{row}");
    assert_eq!(
        row["steps"],
        json!([format!(
            "{name} could not be read since 2026-10-20 09:00 UTC ({class}). Run: careerbrew connect {kind}"
        )])
    );
}

/// No token, no address and no text of a message is kept.
fn assert_holds_no_secret(home: &Home) {
    let kept = home.read(STATE);
    for part in [
        TOKEN,
        "slack.com",
        "127.0.0.1",
        "token_revoked",
        "synthetic note",
    ] {
        assert!(!kept.contains(part), "{part}: {kept}");
    }
}

#[test]
fn an_ended_slack_sign_in_is_named_once_and_goes_after_a_good_turn() {
    let (home, slack) = (slack_home(), Slack::new());
    slack.signed_out();
    slack.run(&home, NINE, TURN);
    assert_named(&home, NINE, "slack", "Slack", "ConnectorError");
    // The next turn finds the same fault: one message, with the first time.
    slack.run(&home, TEN, TURN);
    assert_named(&home, TEN, "slack", "Slack", "ConnectorError");
    assert_holds_no_secret(&home);

    slack.signed_in();
    slack.run(&home, "2026-10-20T11:00:00", TURN);
    let health = today(&home, "2026-10-20T11:00:00");
    assert_eq!(health["sources"], json!([]), "{health}");
    assert_eq!(health["reason"], "no-sources");
    let row = setup(&home, "2026-10-20T11:00:00");
    assert_eq!((&row["ready"], &row["steps"]), (&json!(true), &json!([])));
}

/// A PagerDuty that answers 401 while `ended`, and else an empty account.
fn pagerduty(ended: Arc<AtomicBool>) -> String {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", server.local_addr().unwrap());
    std::thread::spawn(move || {
        for link in server.incoming() {
            let mut link = link.unwrap();
            let mut lines = BufReader::new(link.try_clone().unwrap()).lines();
            while !lines.next().unwrap().unwrap().is_empty() {}
            let (status, body) = if ended.load(Ordering::SeqCst) {
                ("401 Unauthorized", "{}")
            } else {
                (
                    "200 OK",
                    r#"{"user":{"id":"U1"},"incidents":[],"log_entries":[],"more":false}"#,
                )
            };
            let _ = write!(
                link,
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    address
}

#[test]
fn an_ended_pagerduty_sign_in_is_named_and_goes_after_a_good_turn() {
    let ended = Arc::new(AtomicBool::new(true));
    let api = pagerduty(Arc::clone(&ended));
    let home = home(&format!(
        "{{kind: pagerduty, api: '{api}', token: 'env:CB_TEST_TOKEN'}}"
    ));
    let envs = [("CB_TEST_TOKEN", TOKEN), ("CAREERBREW_NOTIFY", "off")];
    let turn = |now: &str| {
        turn_that_pulls(&home, || {
            let (code, out, err) = home.run_with(now, &envs, TURN);
            assert_eq!(code, 0, "{out}{err}");
            out
        });
    };
    turn(NINE);
    assert_named(&home, NINE, "pagerduty", "PagerDuty", "HTTPError");
    assert_holds_no_secret(&home);

    ended.store(false, Ordering::SeqCst);
    turn(TEN);
    let health = today(&home, TEN);
    assert_eq!(health["sources"], json!([]), "{health}");
    assert_eq!(setup(&home, TEN)["ready"], true);
}

#[test]
fn a_rate_limit_on_the_fifth_thread_is_a_note() {
    let (home, slack) = (slack_home(), Slack::new());
    slack.put(
        "api_search.messages",
        &found(&["C1", "C2", "C3", "C4", "C5", "C6"]),
    );
    slack.put(
        "api_conversations.replies@channel=C5",
        &json!({"ok": false, "error": "ratelimited"}),
    );
    let note = "slack: thread replies stopped after 4 threads (ratelimited). \
        Run `careerbrew work feed pull` again later.";
    let out = slack.run(&home, NINE, &["work", "feed", "pull"]);
    assert!(out.contains(&format!("  note: {note}\n")), "{out}");

    let health = today(&home, NINE);
    assert_eq!(health["status"], "error", "{health}");
    assert_eq!(
        health["sources"][0]["note"],
        format!("read only in part since 2026-10-20 09:00 UTC. {note}")
    );
    assert_eq!(health["commands"], json!(["careerbrew work feed pull"]));
    // A part that is missing is no sign-in fault, and Setup still shows it.
    let row = setup(&home, NINE);
    assert_eq!(row["ready"], true, "{row}");
    assert_eq!(
        row["steps"],
        json!([format!(
            "Slack was read only in part since 2026-10-20 09:00 UTC. {note}"
        )])
    );
    assert_holds_no_secret(&home);

    std::fs::remove_file(
        slack
            .0
            .path()
            .join("slack.com/api_conversations.replies@channel=C5.json"),
    )
    .unwrap();
    let out = slack.run(&home, TEN, &["work", "feed", "pull"]);
    assert!(!out.contains("note:"), "{out}");
    let health = today(&home, TEN);
    assert_eq!(health["sources"], json!([]), "{health}");
}

#[test]
fn a_turn_with_a_good_source_changes_no_answer() {
    let (home, slack) = (slack_home(), Slack::new());
    let before = (today(&home, NINE), setup(&home, NINE));
    slack.run(&home, NINE, TURN);
    assert_eq!((today(&home, NINE), setup(&home, NINE)), before);
    assert!(!home.data.join(STATE).exists());
}

#[test]
fn a_removed_source_takes_its_message_with_it() {
    let (home, slack) = (slack_home(), Slack::new());
    slack.signed_out();
    slack.run(&home, NINE, &["work", "feed", "pull"]);
    assert_eq!(today(&home, NINE)["sources"][0]["name"], "slack connector");
    home.write("work/connectors.yaml", "connectors: []\n");
    slack.run(&home, TEN, &["work", "feed", "pull"]);
    assert_eq!(today(&home, TEN)["sources"], json!([]));
}

/// What a pull prints when the list of unread sources cannot be written.
const NOT_SAVED: &str = "  note: unread sources: the list could not be saved. \
    Run `careerbrew work feed pull` again later.\n";

#[test]
fn a_damaged_list_is_one_row_and_a_pull_repairs_it() {
    let (home, slack) = (slack_home(), Slack::new());
    home.write(STATE, "{not json");
    let health = today(&home, NINE);
    assert_eq!(health["status"], "error", "{health}");
    assert_eq!(health["reason"], "connector-gap");
    assert_eq!(health["commands"], json!(["careerbrew work feed pull"]));
    assert_eq!(health["sources"].as_array().unwrap().len(), 1, "{health}");
    assert_eq!(health["sources"][0]["name"], "connector sources");
    assert_eq!(
        health["sources"][0]["note"],
        "the list of unread sources could not be read. Run `careerbrew work feed pull`."
    );
    let row = setup(&home, NINE);
    assert_eq!((&row["ready"], &row["steps"]), (&json!(true), &json!([])));

    slack.run(&home, NINE, &["work", "feed", "pull"]);
    assert_eq!(today(&home, NINE)["sources"], json!([]));
}

#[test]
fn a_list_that_cannot_be_written_stops_no_pull() {
    let (home, slack) = (slack_home(), Slack::new());
    std::fs::create_dir_all(home.data.join(STATE)).unwrap();
    let out = slack.run(&home, NINE, &["work", "feed", "pull"]);
    assert!(out.starts_with("pulled 1 source(s): "), "{out}");
    assert!(out.contains(NOT_SAVED), "{out}");
    assert_eq!(pulls(&home), 1);
    today(&home, NINE);
    setup(&home, NINE);

    home.write("work/connectors.yaml", "connectors: []\n");
    let out = slack.run(&home, TEN, &["work", "feed", "pull"]);
    assert!(out.contains(NOT_SAVED), "{out}");
    assert_eq!(pulls(&home), 2);
}

#[test]
fn a_connector_never_changes_the_row_of_a_direct_source() {
    let settings =
        "timezone: Etc/UTC\nrun_pages: false\nfeed_tool_sources:\n- mcp__chat__*=slack\n";
    // The binding `health.declared` builds for these settings.
    let receipt = r#"{"cycles": 2, "identity": "d15a82ec95d3a5f21edd8948d4a25b6237133fcacf3202503e4b540afb079403", "required": ["slack"], "stored": ["slack"], "status": "ok", "checked_at": "2026-10-20T08:59:00+00:00", "acquired": {"slack": "2026-10-20T08:58:00+00:00"}, "errors": false, "failed_sources": []}"#;
    std::env::set_var("CB_TEST_TOKEN", TOKEN);
    let home = Home::new(&[
        ("settings.yaml", settings),
        TASK,
        (
            "work/connectors.yaml",
            "connectors:\n- {kind: slack, token: 'env:CB_TEST_TOKEN'}\n",
        ),
        ("work/feed/direct-cycle.json", receipt),
    ]);
    let before = today(&home, NINE);
    assert_eq!(before["status"], "healthy", "{before}");
    let slack = Slack::new();
    slack.signed_out();
    slack.run(&home, NINE, &["work", "feed", "pull"]);

    let health = today(&home, NINE);
    let rows = health["sources"].as_array().unwrap();
    assert_eq!(rows.len(), 2, "{health}");
    assert_eq!(rows[0]["name"], "slack connector");
    assert_eq!(rows[0]["health"], "error");
    assert_eq!(rows[1], before["sources"][0]);
    assert_eq!(
        (&health["required"], &health["healthy"]),
        (&json!(1), &json!(1))
    );
    assert_eq!(health["reason"], "connector-gap");
    assert_eq!(health["commands"], json!(["careerbrew connect slack"]));
}

#[test]
fn a_second_slack_workspace_is_named_on_its_own() {
    let home = home(
        "{kind: slack, token: 'env:CB_TEST_TOKEN'}\n- {kind: slack, token: 'env:CB_SECOND_TOKEN'}",
    );
    let slack = Slack::new();
    // The second token is missing.
    slack.run(&home, NINE, &["work", "feed", "pull"]);
    let health = today(&home, NINE);
    assert_eq!(health["sources"].as_array().unwrap().len(), 1, "{health}");
    assert_eq!(health["sources"][0]["name"], "slack connector 2");
    for message in [&health, &answer(&home, NINE, "/api/feed/health")] {
        assert!(!message.to_string().contains("careerbrew connect slack"));
        let note = message["sources"][0]["note"].as_str().unwrap();
        assert!(note.contains("2026-10-20 09:00 UTC"));
        assert!(note.contains("Setup"));
    }
    let rows = answer(&home, NINE, "/api/setup")["connectors"].clone();
    assert!(!rows.to_string().contains("careerbrew connect slack"));
    assert_eq!(
        (&rows[0]["ready"], &rows[0]["steps"]),
        (&json!(true), &json!([])),
        "{rows}"
    );
    assert!(
        rows[1]["steps"]
            .to_string()
            .contains("Slack could not be read since 2026-10-20 09:00 UTC"),
        "{rows}"
    );

    let envs = [
        ("CAREERBREW_HTTP_FIXTURES", slack.0.path().to_str().unwrap()),
        ("CB_TEST_TOKEN", TOKEN),
        ("CB_SECOND_TOKEN", TOKEN),
    ];
    let (code, out, err) = home.run_with(TEN, &envs, &["work", "feed", "pull"]);
    assert_eq!(code, 0, "{out}{err}");
    assert_eq!(today(&home, TEN)["sources"], json!([]));
}

#[test]
fn an_expired_token_stops_the_thread_replies() {
    let (home, slack) = (slack_home(), Slack::new());
    slack.put(
        "api_search.messages",
        &found(&["C1", "C2", "C3", "C4", "C5", "C6"]),
    );
    slack.put(
        "api_conversations.replies@channel=C5",
        &json!({"ok": false, "error": "token_expired"}),
    );
    let out = slack.run(&home, NINE, &["work", "feed", "pull"]);
    let note = "  note: slack: thread replies stopped after 4 threads (token_expired). \
        Run `careerbrew connect slack`.\n";
    assert!(out.contains(note), "{out}");
}

#[test]
fn partial_thread_reads_keep_the_date_without_replacing_other_accounts() {
    let home = home(
        "{kind: slack, token: 'env:CB_TEST_TOKEN'}\n- {kind: slack, token: 'env:CB_TEST_TOKEN'}",
    );
    let slack = Slack::new();
    slack.put("api_search.messages", &found(&["C1"]));
    slack.put(
        "api_conversations.replies@channel=C1",
        &json!({"ok": false, "error": "token_expired"}),
    );
    slack.run(&home, NINE, &["work", "feed", "pull"]);
    for path in ["/api/today", "/api/feed/health", "/api/setup"] {
        let text = answer(&home, NINE, path).to_string();
        assert!(
            text.contains("token_expired") && text.contains("2026-10-20 09:00 UTC"),
            "{path}"
        );
        assert!(!text.contains("careerbrew connect slack"), "{path}");
        assert!(
            text.contains(if path == "/api/setup" {
                "work/connectors.yaml"
            } else {
                "Setup"
            }),
            "{path}"
        );
    }
    home.write(
        "work/connectors.yaml",
        "connectors: [{kind: slack, token: 'env:CB_TEST_TOKEN'}]\n",
    );
    for health in [today(&home, NINE), answer(&home, NINE, "/api/feed/health")] {
        let note = health["sources"][0]["note"].as_str().unwrap();
        assert!(note.contains("token_expired") && note.contains("2026-10-20 09:00 UTC"));
        assert!(note.contains("careerbrew work feed pull"));
        assert!(!note.contains("Setup") && !note.contains("careerbrew connect slack"));
    }
}

// Today can read the remaining calendar. Give it a successful answer
// so a separate token error cannot masquerade as the saved failure.
fn outlook_home(connection: &str) -> Home {
    let home = home(connection);
    let http = home.base.join("http");
    for (host, name, text) in [
        (
            "graph.microsoft.com",
            "v1.0_me_calendarView.json",
            r#"{"value":[]}"#,
        ),
        (
            "login.microsoftonline.com",
            "organizations_oauth2_v2.0_token.json",
            r#"{"access_token":"synthetic","expires_in":3600}"#,
        ),
    ] {
        let dir = http.join(host);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(name), text).unwrap();
    }
    std::env::set_var("CAREERBREW_HTTP_FIXTURES", http);
    home
}

const SURVIVOR: &str =
    "{kind: outlook, auth: device, client_id: synthetic, token: 'env:CB_TEST_TOKEN'}";

#[test]
fn a_removed_outlook_account_needs_a_pull_before_another_sign_in() {
    let home = outlook_home(SURVIVOR);
    let mut row = saved_entry("outlook");
    row["place"] = json!(2);
    row["of"] = json!(2);
    row["error"] = json!("ReconnectNeeded");
    home.write(STATE, &json!({"removed": row}).to_string());
    // Opening Today may independently refresh a device token. Check
    // the saved account before that request can create a new failure.
    assert_eq!(setup(&home, NINE)["steps"], json!([]));
    for health in [today(&home, NINE), answer(&home, NINE, "/api/feed/health")] {
        let text = health.to_string();
        assert!(text.contains("2026-10-20 09:00 UTC"));
        assert!(!text.contains("careerbrew connect outlook"));
        assert!(health["sources"][0]["note"]
            .as_str()
            .unwrap()
            .contains("careerbrew work feed pull"));
    }
}

#[test]
fn an_old_shared_flag_does_not_reconnect_the_surviving_outlook_account() {
    let home = outlook_home(SURVIVOR);
    let mut row = saved_entry("outlook");
    row["place"] = json!(2);
    row["of"] = json!(2);
    row["error"] = json!("ReconnectNeeded");
    home.write(STATE, &json!({"removed": row}).to_string());
    home.write("work/outlook-auth.json", r#"{"reconnect":true}"#);
    for path in ["/api/setup", "/api/today"] {
        let data = answer(&home, NINE, path);
        assert!(
            !data.to_string().contains("careerbrew connect outlook"),
            "{path}"
        );
        assert!(
            data.get("outlook_setup").is_none() && data.get("outlook_reconnect").is_none(),
            "{path}"
        );
        if path == "/api/setup" {
            assert_eq!(data["connectors"][0]["ready"], true);
        } else {
            assert!(data["feed_health"]
                .to_string()
                .contains("careerbrew work feed pull"));
        }
    }
    // Simulate an independent mailbox failure after the calendar refresh.
    home.write("work/outlook-auth.json", r#"{"reconnect":true}"#);
    home.write(
        "mail.yaml",
        "accounts: [{kind: graph, auth: device, token: 'env:CB_OTHER_MAIL'}]\n",
    );
    let setup = answer(&home, NINE, "/api/setup");
    assert_eq!(setup["outlook_setup"], "mail");
    assert_eq!(setup["connectors"][0]["ready"], true);
}

#[test]
fn removing_a_plugin_outlook_device_retires_its_credential_command() {
    let home = outlook_home(SURVIVOR);
    let mut row = saved_entry("outlook");
    row["origin"] = json!("plugin:sample");
    row["error"] = json!("ReconnectNeeded");
    row["fix"] = json!("careerbrew secret set sample.outlook");
    let saved = json!({"removed": row}).to_string();
    home.write(STATE, &saved);
    for reconnect in [false, true] {
        home.write(
            "work/outlook-auth.json",
            &json!({"reconnect": reconnect}).to_string(),
        );
        for path in ["/api/setup", "/api/feed/health", "/api/today"] {
            let data = answer(&home, NINE, path);
            let text = data.to_string();
            assert!(
                !text.contains("careerbrew connect outlook"),
                "{path} {reconnect}"
            );
            assert!(
                !text.contains("careerbrew secret set"),
                "{path} {reconnect}"
            );
            assert!(data.get("outlook_reconnect").is_none() && data.get("outlook_setup").is_none());
            if path == "/api/setup" {
                assert_eq!(data["connectors"][0]["ready"], true);
            } else {
                let health = data.get("feed_health").unwrap_or(&data);
                let note = health["sources"][0]["note"].as_str().unwrap();
                assert!(note.contains("2026-10-20 09:00 UTC"));
                assert_eq!(note.matches("careerbrew work feed pull").count(), 1);
            }
        }
        assert_eq!(home.read(STATE), saved);
    }
}

#[test]
fn a_manual_outlook_source_is_renewed_in_its_own_file() {
    let home = outlook_home("{kind: jira}");
    home.write(
        "work/sources.yaml",
        "sources: [{kind: outlook, token: 'env:CB_TEST_TOKEN'}]\n",
    );
    let mut row = saved_entry("outlook");
    row["error"] = json!("HTTPError");
    home.write(STATE, &json!({"manual": row}).to_string());
    for path in ["/api/setup", "/api/feed/health", "/api/today"] {
        let text = answer(&home, NINE, path).to_string();
        assert!(!text.contains("careerbrew connect outlook"), "{path}");
        assert_eq!(text.matches("work feed settings").count(), 1, "{path}");
        assert!(text.contains("2026-10-20 09:00 UTC"));
    }
    home.write(STATE, "{}");
    let recovered = answer(&home, NINE, "/api/today");
    assert_eq!(recovered["connection_setup"]["tool"], "Jira");
    assert!(!recovered.to_string().contains("work feed settings"));
}

/// A complete entry of the saved list, as a pull writes it.
fn saved_entry(kind: &str) -> Value {
    json!({"origin": "user", "kind": kind, "place": 1, "of": 1,
        "since": "2026-10-20T09:00:00+00:00", "error": "ConnectorError",
        "fix": format!("careerbrew connect {kind}")})
}

/// The row names of the health list, in order of the alphabet.
fn row_names(home: &Home) -> Vec<String> {
    let health = today(home, NINE);
    let rows = health["sources"].as_array().unwrap();
    let mut names: Vec<String> = rows
        .iter()
        .map(|row| row["name"].as_str().unwrap().to_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn a_bad_entry_is_the_unknown_row_and_a_good_one_stays() {
    let home = slack_home();
    let mut no_kind = saved_entry("outlook");
    no_kind.as_object_mut().unwrap().remove("kind");
    let mut no_fix = saved_entry("pagerduty");
    no_fix.as_object_mut().unwrap().remove("fix");
    let list = json!({"user/slack": saved_entry("slack"), "user/outlook": no_kind,
        "user/pagerduty": no_fix});
    home.write(STATE, &list.to_string());
    assert_eq!(row_names(&home), ["connector sources", "slack connector"]);
}

#[test]
fn a_since_that_is_no_time_is_not_kept() {
    let (home, slack) = (slack_home(), Slack::new());
    let mut entry = saved_entry("slack");
    entry["since"] = json!("yesterday");
    home.write(STATE, &json!({ "user/slack": entry }).to_string());
    assert_eq!(row_names(&home), ["connector sources"]);
    slack.signed_out();
    slack.run(&home, NINE, &["work", "feed", "pull"]);
    assert_named(&home, NINE, "slack", "Slack", "ConnectorError");
}

#[test]
fn a_list_of_null_is_damaged_and_a_missing_one_is_not() {
    let (home, slack) = (slack_home(), Slack::new());
    assert!(!home.data.join(STATE).exists());
    assert_eq!(row_names(&home), [""; 0]);
    home.write(STATE, "null");
    assert_eq!(row_names(&home), ["connector sources"]);
    slack.run(&home, NINE, &["work", "feed", "pull"]);
    assert_eq!(home.read(STATE).trim(), "{}");
    assert_eq!(today(&home, NINE)["sources"], json!([]));
}

#[test]
fn a_list_that_is_not_text_is_written_again() {
    let (home, slack) = (slack_home(), Slack::new());
    std::fs::create_dir_all(home.data.join(STATE).parent().unwrap()).unwrap();
    std::fs::write(home.data.join(STATE), [0xff]).unwrap();
    assert_eq!(row_names(&home), ["connector sources"]);
    let out = slack.run(&home, NINE, &["work", "feed", "pull"]);
    assert!(!out.contains("note:"), "{out}");
    assert_eq!(today(&home, NINE)["sources"], json!([]));
}

#[test]
fn a_new_workspace_does_not_inherit_a_saved_sign_in_failure() {
    let home = slack_home();
    let slack = Slack::new();
    slack.signed_out();
    slack.run(&home, NINE, &["work", "feed", "pull"]);
    let saved = home.read(STATE);
    home.write(
        "work/connectors.yaml",
        "connectors:\n- {kind: slack, token: 'env:CB_TEST_TOKEN'}\n- {kind: slack, token: 'env:CB_TEST_TOKEN'}\n",
    );
    let setup = answer(&home, NINE, "/api/setup");
    let rows = setup["connectors"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|r| r["ready"] == true));
    for health in [today(&home, NINE), answer(&home, NINE, "/api/feed/health")] {
        let note = health["sources"][0]["note"].as_str().unwrap();
        assert!(note.contains("2026-10-20 09:00 UTC"));
        assert_eq!(
            note.matches("careerbrew work feed pull").count(),
            1,
            "{note}"
        );
        assert!(!note.contains("Setup") && !note.contains("careerbrew connect slack"));
    }
    assert_eq!(home.read(STATE), saved);
}

#[test]
fn a_removed_workspace_leaves_no_fault_on_the_next_one() {
    const FIRST: &str = "- {kind: slack, token: 'env:CB_SECOND_TOKEN'}\n";
    const OTHER: &str = "- {kind: slack, token: 'env:CB_TEST_TOKEN'}\n";
    let (home, slack) = (slack_home(), Slack::new());
    home.write(
        "work/connectors.yaml",
        &format!("connectors:\n{FIRST}{OTHER}"),
    );
    // The token of the first one is missing.
    slack.run(&home, NINE, &["work", "feed", "pull"]);
    assert_eq!(row_names(&home), ["slack connector"]);

    home.write("work/connectors.yaml", &format!("connectors:\n{OTHER}"));
    let row = setup(&home, NINE);
    assert_eq!((&row["ready"], &row["steps"]), (&json!(true), &json!([])));
    for health in [today(&home, NINE), answer(&home, NINE, "/api/feed/health")] {
        let note = health["sources"][0]["note"].as_str().unwrap();
        assert!(note.contains("2026-10-20 09:00 UTC"));
        assert_eq!(note.matches("careerbrew work feed pull").count(), 1);
        assert!(!note.contains("Setup"));
        assert!(!health.to_string().contains("careerbrew connect slack"));
    }

    slack.signed_out();
    slack.run(&home, TEN, &["work", "feed", "pull"]);
    let row = setup(&home, TEN);
    assert!(
        row["steps"]
            .to_string()
            .contains("could not be read since 2026-10-20 10:00 UTC"),
        "{row}"
    );
}

/// A PagerDuty whose second page of incidents fails, with an address in the
/// reason.
fn pagerduty_cut() -> String {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", server.local_addr().unwrap());
    std::thread::spawn(move || {
        for link in server.incoming() {
            let mut link = link.unwrap();
            let mut lines = BufReader::new(link.try_clone().unwrap()).lines();
            let first = lines.next().unwrap().unwrap();
            while !lines.next().unwrap().unwrap().is_empty() {}
            let incidents = first.contains("/incidents?");
            let (status, body) = if incidents && first.contains("offset=") {
                ("503 see https://example.com/private-page", "{}".to_owned())
            } else {
                let body = json!({"user": {"id": "U1"}, "incidents": [],
                    "log_entries": [], "more": incidents});
                ("200 OK", body.to_string())
            };
            let _ = write!(
                link,
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    address
}

#[test]
fn a_private_term_never_lets_an_error_text_into_a_note() {
    let api = pagerduty_cut();
    let home = home(&format!(
        "{{kind: pagerduty, api: '{api}', token: 'env:CB_TEST_TOKEN'}}"
    ));
    home.write("sensitive-terms.txt", "complete\n");
    let envs = [("CB_TEST_TOKEN", TOKEN)];
    let (code, out, err) = home.run_with(NINE, &envs, &["work", "feed", "pull"]);
    assert_eq!(code, 0, "{out}{err}");
    // The printed line is as before: the fault did happen.
    assert!(out.contains("private-page"), "{out}");

    // The term is hidden everywhere, so no text holds it.
    assert!(!out.contains("complete"), "{out}");
    let kept = [
        home.read(STATE),
        answer(&home, NINE, "/api/today").to_string(),
        answer(&home, NINE, "/api/setup").to_string(),
    ];
    for text in kept {
        assert!(!text.contains("complete"), "{text}");
        assert!(text.contains("the list of incidents"), "{text}");
        assert!(!text.contains("private-page"), "{text}");
        assert!(!text.contains("example.com"), "{text}");
    }
}
