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
    assert_eq!(sources[0]["name"], kind);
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
    // A part that is missing is no sign-in fault.
    assert_eq!(setup(&home, NINE)["ready"], true);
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
    assert_eq!(today(&home, NINE)["sources"][0]["name"], "slack");
    home.write("work/connectors.yaml", "connectors: []\n");
    slack.run(&home, TEN, &["work", "feed", "pull"]);
    assert_eq!(today(&home, TEN)["sources"], json!([]));
}
