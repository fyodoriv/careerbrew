//! Mail paging, ask marks and feed rules, memory paths and plugin policy
//! through the native program (#2088). Synthetic names, local servers only,
//! no Python.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Arc, Mutex};

use careerbrew_vault::canon::Canon;
use careerbrew_vault::json_yaml::json_line;
use serde_json::{json, Value};

const NOW: &str = "2026-10-21T16:00:00";

struct Home {
    dir: tempfile::TempDir,
}

impl Home {
    fn new(files: &[(&str, &str)]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let home = Self { dir };
        home.put(".plaintext", "");
        home.put("settings.yaml", "timezone: Etc/UTC\n");
        for (name, text) in files {
            home.put(name, text);
        }
        home
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join("data").join(name)
    }

    fn put(&self, name: &str, text: &str) {
        let path = self.path(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.path(name)).unwrap_or_default()
    }

    fn rows(&self, name: &str) -> Vec<Value> {
        self.read(name)
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"));
        command
            .args(args)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", self.dir.path())
            .env(
                "CAREERBREW_HOME",
                careerbrew_vault::test_home::marked(self.dir.path().join("data")),
            )
            .env(
                "CAREERBREW_NATIVE_REPO",
                Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."),
            )
            .env("CAREERBREW_NATIVE_PYTHON", "/nonexistent")
            .env("CAREERBREW_NOW", NOW)
            .env("CAREERBREW_EVENTS", "on")
            .env("TZ", "UTC")
            .env("SYNTHETIC_TOKEN", "test-token-not-real");
        command
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }

    fn ok(&self, args: &[&str]) -> String {
        let out = self.run(args);
        assert_eq!(out.status.code(), Some(0), "{args:?}: {out:?}");
        text(&out)
    }
}

fn text(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr)
}

// ---------- mail scan ----------

/// Each request a server saw: its target and its body.
type Seen = Arc<Mutex<Vec<(String, String)>>>;

/// A JSON server: `answer` gets the request target and body. The list keeps
/// each target, so a test can say what was asked and in which order.
fn serve(answer: impl Fn(&str, &str, u16) -> Value + Send + 'static) -> (u16, Seen) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&seen);
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let (target, body) = request(&stream);
            log.lock().unwrap().push((target.clone(), body.clone()));
            let reply = answer(&target, &body, port).to_string();
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                reply.len()
            );
            let _ = (&stream).write_all((head + &reply).as_bytes());
        }
    });
    (port, seen)
}

fn request(stream: &TcpStream) -> (String, String) {
    let mut reader = BufReader::new(stream);
    let mut first = String::new();
    reader.read_line(&mut first).unwrap();
    let target = first.split_whitespace().nth(1).unwrap_or("").to_owned();
    let mut length = 0;
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        if line.trim().is_empty() {
            break;
        }
        let line = line.to_ascii_lowercase();
        if let Some(value) = line.strip_prefix("content-length:") {
            length = value.trim().parse().unwrap();
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();
    (target, String::from_utf8_lossy(&body).into_owned())
}

fn scan(account: &str) -> String {
    let mail = format!("accounts:\n- {account}\n");
    Home::new(&[("mail.yaml", &mail)]).ok(&["mail", "scan", "--days", "7"])
}

fn graph_account(port: u16) -> String {
    format!("{{kind: graph, name: test inbox, token: 'env:SYNTHETIC_TOKEN', api: 'http://127.0.0.1:{port}/v1.0'}}")
}

#[test]
fn graph_follows_each_full_link_up_to_five_pages() {
    for (pages, count, cut) in [(2, 200, false), (5, 500, false), (6, 500, true)] {
        let (port, seen) = serve(move |target, _, port| {
            let page: usize = target
                .split_once("page%2B")
                .map_or(0, |(_, n)| n.parse().unwrap());
            let rows: Vec<Value> = (0..100)
                .map(|i| {
                    let subject = if page == 1 && i == 0 {
                        "Interview invite"
                    } else {
                        ""
                    };
                    json!({"id": format!("graph-{page}-{i}"), "subject": subject})
                })
                .collect();
            let mut reply = json!({"value": rows});
            if page + 1 < pages {
                reply["@odata.nextLink"] = json!(format!(
                    "http://127.0.0.1:{port}/v1.0/next?$skiptoken=page%2B{}",
                    page + 1
                ));
            }
            reply
        });
        let out = scan(&graph_account(port));
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), pages.min(5), "{out}");
        let inbox = "/v1.0/me/mailFolders/inbox/messages?";
        assert!(seen[0].0.starts_with(inbox), "{}", seen[0].0);
        for (page, (target, _)) in seen.iter().enumerate().skip(1) {
            assert_eq!(target, &format!("/v1.0/next?$skiptoken=page%2B{page}"));
        }
        assert!(out.contains(&format!("{count} message(s)")), "{out}");
        assert!(out.contains("interview=1"), "{out}");
        assert_eq!(out.contains("test inbox (cut at 500)"), cut, "{out}");
    }
}

#[test]
fn graph_reports_an_account_error_for_a_next_link_to_another_origin() {
    let (port, seen) = serve(
        |_, _, _| json!({"value": [], "@odata.nextLink": "https://another.example.com/messages"}),
    );
    let out = scan(&graph_account(port));
    assert_eq!(seen.lock().unwrap().len(), 1, "{out}");
    assert!(out.contains("account error test inbox"), "{out}");
}

#[test]
fn jmap_advances_by_ids_when_the_server_pages_are_smaller() {
    for (total, count, cut) in [(120, 120, false), (300, 300, false), (301, 300, true)] {
        let (port, seen) = serve(move |target, body, port| {
            if target.ends_with("/session") {
                return json!({
                    "primaryAccounts": {"urn:ietf:params:jmap:mail": "account"},
                    "apiUrl": format!("http://127.0.0.1:{port}/api"),
                });
            }
            let body: Value = serde_json::from_str(body).unwrap();
            let call = &body["methodCalls"][0];
            if call[0] == "Mailbox/query" {
                return json!({"methodResponses": [["Mailbox/query", {"ids": ["inbox"]}, "0"]]});
            }
            assert_eq!(call[1]["filter"]["inMailbox"], "inbox");
            let position = call[1]["position"].as_u64().unwrap();
            let ids: Vec<String> = (position..(position + 60).min(total))
                .map(|i| format!("jmap-{i}"))
                .collect();
            let rows: Vec<Value> = ids
                .iter()
                .map(|id| {
                    let subject = if id == "jmap-60" {
                        "Interview invite"
                    } else {
                        ""
                    };
                    json!({"id": id, "subject": subject})
                })
                .collect();
            json!({"methodResponses": [
                ["Email/query", {"position": position, "ids": ids, "limit": 60, "total": total}, "0"],
                ["Email/get", {"list": rows}, "1"],
            ]})
        });
        let out = scan(&format!(
            "{{kind: jmap, name: test inbox, token: 'env:SYNTHETIC_TOKEN', session_url: 'http://127.0.0.1:{port}/session'}}"
        ));
        let positions: Vec<u64> = seen
            .lock()
            .unwrap()
            .iter()
            .filter_map(|(_, body)| serde_json::from_str::<Value>(body).ok())
            .filter_map(|body| body["methodCalls"][0][1]["position"].as_u64())
            .collect();
        assert_eq!(
            positions,
            (0..count).step_by(60).collect::<Vec<u64>>(),
            "{out}"
        );
        assert!(out.contains(&format!("{count} message(s)")), "{out}");
        assert!(out.contains("interview=1"), "{out}");
        assert_eq!(out.contains("test inbox (cut at 300)"), cut, "{out}");
    }
}

/// A mailbox with `count` messages. Returns the port and the ids fetched.
type Log<T> = Arc<Mutex<Vec<T>>>;

fn imap(count: usize) -> (u16, Log<usize>, Log<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let fetched = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&fetched);
    let opened = Arc::new(Mutex::new(Vec::new()));
    let actions = Arc::clone(&opened);
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        stream.write_all(b"* OK synthetic IMAP ready\r\n").unwrap();
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap_or(0) == 0 {
                return;
            }
            let (tag, command) = line.trim_end().split_once(' ').unwrap();
            let mut words = command.split_whitespace();
            let action = words.next().unwrap().to_ascii_uppercase();
            actions.lock().unwrap().push(action.clone());
            let reply = match action.as_str() {
                "CAPABILITY" => "* CAPABILITY IMAP4rev1\r\n".to_owned(),
                "SEARCH" => {
                    let ids: Vec<String> = (1..=count).map(|i| i.to_string()).collect();
                    format!("* SEARCH {}\r\n", ids.join(" "))
                }
                "FETCH" => {
                    assert!(command.contains("BODY.PEEK[HEADER.FIELDS"), "{command}");
                    let id: usize = words.next().unwrap().parse().unwrap();
                    log.lock().unwrap().push(id);
                    let head = "Subject: Other\r\n\r\n";
                    format!("* {id} FETCH (BODY[HEADER.FIELDS (MESSAGE-ID FROM SUBJECT DATE)] {{{}}}\r\n{head})\r\n", head.len())
                }
                _ => String::new(),
            };
            let _ = stream.write_all(format!("{reply}{tag} OK done\r\n").as_bytes());
            if action == "LOGOUT" {
                return;
            }
        }
    });
    (port, fetched, opened)
}

#[test]
fn imap_reads_the_newest_two_hundred_and_says_when_it_cut() {
    for count in [200, 201] {
        let (port, fetched, actions) = imap(count);
        let out = scan(&format!(
            "{{kind: imap, name: test inbox, host: 127.0.0.1, port: {port}, starttls: false, user: 'env:SYNTHETIC_TOKEN', password: 'env:SYNTHETIC_TOKEN'}}"
        ));
        let want: Vec<usize> = (count - 199..=count).collect();
        assert_eq!(*fetched.lock().unwrap(), want, "{out}");
        // EXAMINE opens a mailbox read-only; SELECT does not.
        let actions = actions.lock().unwrap();
        assert!(actions.iter().any(|a| a == "EXAMINE"), "{actions:?}");
        assert!(!actions.iter().any(|a| a == "SELECT"), "{actions:?}");
        assert_eq!(
            out.contains("test inbox (cut at 200)"),
            count > 200,
            "{out}"
        );
    }
}

// ---------- ask marks and feed rules ----------

fn mention(n: usize) -> Value {
    json!({"id": format!("slack:C1:{n}"), "source": "slack", "kind": "mention",
        "at": format!("2026-10-21T1{n}:00:00Z"), "title": format!("mention {n}"), "actor": "other",
        "to_me": true, "channel": "release-bot", "thread": format!("slack:C1:{n}")})
}

fn dm(n: usize) -> Value {
    json!({"id": format!("slack:D9:{n}"), "source": "slack", "kind": "dm",
        "at": format!("2026-10-21T1{n}:30:00Z"), "title": "DM from pat", "actor": "other",
        "to_me": true, "from": "pat", "thread": format!("slack:D9:{n}")})
}

const EVENTS: &str = "work/feed/events.jsonl";

fn add(home: &Home, rows: &[Value]) {
    let lines: String = rows.iter().map(|row| format!("{row}\n")).collect();
    let file = home.dir.path().join("add.jsonl");
    std::fs::write(&file, lines).unwrap();
    home.ok(&["work", "feed", "add", file.to_str().unwrap()]);
}

fn asks_home() -> Home {
    let home = Home::new(&[]);
    let mut rows: Vec<Value> = (0..4).map(mention).collect();
    rows.push(dm(1));
    add(&home, &rows);
    home
}

/// Runs a library call against `home`. The vault reads the home from the
/// process environment, so one call runs at a time.
fn inside<T>(home: &Home, call: impl FnOnce(&Path) -> T) -> T {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    std::env::set_var(
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(home.path("")),
    );
    call(&home.path(""))
}

fn mark(home: &Home, id: &str, value: &str) -> String {
    home.ok(&["work", "feed", "mark", id, value])
}

fn open_asks(home: &Home) -> Vec<String> {
    let rows = home.rows(EVENTS);
    inside(home, |root| {
        careerbrew_feed::feed::open_asks_in(root, &rows, false)
    })
    .unwrap()
    .iter()
    .map(|row| row["id"].as_str().unwrap().to_owned())
    .collect()
}

fn is_open(home: &Home, id: &str) -> bool {
    open_asks(home).iter().any(|open| open == id)
}

fn row(home: &Home, id: &str) -> Value {
    home.rows(EVENTS)
        .into_iter()
        .find(|row| row["id"] == id)
        .unwrap()
}

#[test]
fn not_an_ask_and_done_close_an_ask_and_ask_opens_it_again() {
    let home = asks_home();
    assert!(is_open(&home, "slack:C1:0") && is_open(&home, "slack:C1:1"));
    let out = mark(&home, "slack:C1:0", "not-ask");
    assert!(
        out.contains(
            "not an ask: it leaves your open asks (undo: careerbrew work feed mark slack:C1:0 ask)"
        ),
        "{out}"
    );
    mark(&home, "slack:C1:1", "done");
    assert!(!is_open(&home, "slack:C1:0") && !is_open(&home, "slack:C1:1"));
    assert!(is_open(&home, "slack:C1:2"));
    mark(&home, "slack:C1:0", "ask");
    assert!(is_open(&home, "slack:C1:0"));
    let bad = home.run(&["work", "feed", "mark", "slack:C1:0", "maybe"]);
    assert_eq!(bad.status.code(), Some(2), "{bad:?}");
    let refused = inside(&home, |root| {
        careerbrew_feed::feed::mark_ask(root, "slack:C1:0", "maybe")
    });
    let why = refused.unwrap_err().message;
    assert!(
        why.contains("an ask is marked not-ask, done, or ask"),
        "{why}"
    );
    assert!(is_open(&home, "slack:C1:0"));
}

#[test]
fn reopening_an_ask_drops_the_mark_and_its_time() {
    let home = asks_home();
    mark(&home, "slack:C1:0", "not-ask");
    assert_eq!(row(&home, "slack:C1:0")["ask_mark"], "not-ask");
    mark(&home, "slack:C1:0", "ask");
    let reopened = row(&home, "slack:C1:0");
    assert!(reopened.get("ask_mark").is_none(), "{reopened}");
    assert!(reopened.get("ask_marked_at").is_none(), "{reopened}");
}

#[test]
fn a_mark_survives_the_next_pull_and_a_retriage() {
    let home = asks_home();
    mark(&home, "slack:C1:2", "not-ask");
    let mut edited = mention(2);
    edited["title"] = json!("mention 2, edited");
    add(&home, &[edited]);
    home.ok(&["work", "feed", "retriage"]);
    assert_eq!(row(&home, "slack:C1:2")["title"], "mention 2, edited");
    assert!(!is_open(&home, "slack:C1:2"));
}

fn proposals(home: &Home, notices: &[Value]) -> Vec<careerbrew_feed::feed::RuleProposal> {
    let mut rules = inside(home, careerbrew_feed::feed::rules).unwrap();
    rules.retain(|rule| rule["builtin"] == false);
    careerbrew_feed::feed::rule_proposals(&home.rows(EVENTS), notices, &rules)
}

fn three_marks() -> Home {
    let home = asks_home();
    for n in 0..3 {
        mark(&home, &format!("slack:C1:{n}"), "not-ask");
    }
    home
}

/// The feed rules `day inbox` proposes.
fn inbox_rules(home: &Home) -> Vec<Value> {
    home.ok(&["day", "inbox"]);
    let inbox: Value = serde_json::from_str(&home.read("day/inbox.json")).unwrap();
    let items = inbox["items"].as_array().unwrap().iter();
    items
        .filter(|item| item["kind"] == "feed-rule")
        .cloned()
        .collect()
}

/// Accepts the one feed rule `day inbox` proposes; returns the item.
fn accept_from_inbox(home: &Home) -> Value {
    let found = inbox_rules(home);
    assert_eq!(found.len(), 1, "{found:?}");
    home.ok(&["day", "accept", found[0]["id"].as_str().unwrap()]);
    found[0].clone()
}

/// Saves the one proposal as an open inbox item and accepts it with the
/// program; returns the item.
fn accept(home: &Home) -> Value {
    let found = proposals(home, &[]);
    assert_eq!(found.len(), 1);
    let (id, mut pairs) = careerbrew_day::inbox::feed_rule_item(&found[0]).unwrap();
    for (key, value) in [
        ("status", "open"),
        ("created_at", "2026-10-21T16:00:00+00:00"),
    ] {
        pairs.push((Canon::Str(key.into()), Canon::Str(value.into())));
    }
    let item = json_line(&Canon::Map(pairs)).unwrap();
    home.put("day/inbox.json", &format!("{{\"items\": [{item}]}}"));
    home.ok(&["day", "accept", &id]);
    serde_json::from_str(&item).unwrap()
}

fn rule_names(text: &str) -> Vec<String> {
    let saved: Value = careerbrew_setup::value::yaml_read(text).unwrap();
    saved["rules"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|rule| rule["name"].as_str().map(str::to_owned))
        .collect()
}

#[test]
fn three_marks_in_one_channel_propose_an_fyi_rule_and_two_do_not() {
    let home = asks_home();
    mark(&home, "slack:C1:0", "not-ask");
    mark(&home, "slack:C1:1", "not-ask");
    assert_eq!(inbox_rules(&home), [] as [Value; 0]);
    mark(&home, "slack:C1:2", "not-ask");
    let found = proposals(&home, &[]);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].count, 3);
    let item = accept_from_inbox(&home);
    assert_eq!(
        item["text"],
        "Treat slack messages from #release-bot as fyi, not asks"
    );
    assert_eq!(item["why"], "you marked 3 of them not an ask");
    assert_eq!(
        item["data"]["rule"],
        json!({"name": "not-ask-channel-release-bot", "when": {"source": "slack", "channel": "release-bot"}, "triage": "fyi"})
    );
    let rules = home.read("work/feed-rules.yaml");
    assert_eq!(
        rule_names(&rules),
        ["not-ask-channel-release-bot"],
        "{rules}"
    );
    assert_eq!(row(&home, "slack:C1:3")["triage"], "fyi");
    assert!(!is_open(&home, "slack:C1:3"));
    assert!(
        proposals(&home, &[]).is_empty(),
        "a saved rule is not proposed again"
    );
}

#[test]
fn an_accepted_rule_goes_first_and_keeps_the_owners_rules_and_comments() {
    let home = three_marks();
    home.put(
        "work/feed-rules.yaml",
        "# my rules: keep this note\nrules:\n  # pages are noise\n  - name: wide\n    when: {source: slack}\n    triage: noise\n",
    );
    accept(&home);
    assert_eq!(row(&home, "slack:C1:3")["triage"], "fyi");
    let rules = home.read("work/feed-rules.yaml");
    assert!(
        rules.contains("# my rules: keep this note") && rules.contains("# pages are noise"),
        "{rules}"
    );
    assert_eq!(
        rule_names(&rules),
        ["not-ask-channel-release-bot", "wide"],
        "{rules}"
    );

    let home = three_marks();
    home.put(
        "work/feed-rules.yaml",
        "# my rules: keep this note\nrules:\n  # pages are noise\n  - when: {source: pagerduty}\n    triage: noise\n",
    );
    accept(&home);
    let rules = home.read("work/feed-rules.yaml");
    assert!(
        rules.starts_with("# my rules: keep this note\n")
            && rules.contains("# pages are noise")
            && !rules.contains("rule-"),
        "{rules}"
    );
    assert_eq!(
        rule_names(&rules),
        ["not-ask-channel-release-bot"],
        "{rules}"
    );
}

#[test]
fn three_personal_marks_from_one_sender_propose_a_personal_rule() {
    let home = asks_home();
    add(&home, &[dm(2), dm(3)]);
    for n in 1..4 {
        mark(&home, &format!("slack:D9:{n}"), "personal");
    }
    let found = proposals(&home, &[]);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].kind, "personal");
    let item = accept_from_inbox(&home);
    assert_eq!(item["data"]["rule"]["name"], "personal-from-pat");
    assert_eq!(
        item["data"]["rule"]["when"],
        json!({"source": "slack", "from": "pat"})
    );
    assert_eq!(item["data"]["rule"]["personal"], true);
}

#[test]
fn dismissed_ask_notices_count_as_not_an_ask() {
    for (dismissed, proposed) in [(2, 0), (3, 1)] {
        let home = asks_home();
        let notices: Vec<Value> = (0..dismissed)
            .map(|n| {
                json!({"id": format!("n-{n}"), "key": format!("feed:slack:C1:{n}"),
                    "refs": [format!("slack:C1:{n}")], "kind": "mention", "sub": "mention",
                    "status": "dismissed"})
            })
            .collect();
        let found = proposals(&home, &notices);
        assert_eq!(found.len(), proposed);
        if proposed == 1 {
            assert_eq!(found[0].value, "release-bot");
            assert_eq!(found[0].count, 3);
        }
        let saved = json!({"items": notices, "popups": []}).to_string();
        home.put("day/notifications.json", &saved);
        let out = home.ok(&["day", "inbox"]);
        let inbox: Value = serde_json::from_str(&home.read("day/inbox.json")).unwrap();
        let items = inbox["items"].as_array().unwrap();
        let rules: Vec<&Value> = items
            .iter()
            .filter(|item| item["kind"] == "feed-rule")
            .collect();
        assert_eq!(rules.len(), proposed, "{out}{inbox}");
        for item in rules {
            assert_eq!(
                item["text"],
                "Treat slack messages from #release-bot as fyi, not asks"
            );
        }
    }
}

#[test]
fn a_sender_with_glob_characters_becomes_an_exact_rule() {
    let found = careerbrew_feed::feed::RuleProposal {
        kind: "not-ask",
        source: "slack".into(),
        field: "from",
        value: "ops [bot]*".into(),
        count: 3,
    };
    let (_, pairs) = careerbrew_day::inbox::feed_rule_item(&found).unwrap();
    let item: Value = serde_json::from_str(&json_line(&Canon::Map(pairs)).unwrap()).unwrap();
    assert_eq!(item["data"]["rule"]["when"]["from"], "ops [[]bot[]][*]");
}

#[test]
fn a_channel_list_rule_covers_the_proposal_and_a_contrary_rule_does_not() {
    let home = three_marks();
    home.put(
        "work/feed-rules.yaml",
        "rules:\n  - {when: {source: slack, channel: [alerts, release-bot]}, triage: fyi}\n",
    );
    assert!(proposals(&home, &[]).is_empty());
    home.put(
        "work/feed-rules.yaml",
        "rules:\n  - {when: {source: slack, channel: release-bot}, triage: act}\n",
    );
    assert_eq!(proposals(&home, &[]).len(), 1);
}

// ---------- memory paths and plugin policy ----------

#[test]
fn a_memory_index_is_refused_with_the_fix() {
    let home = Home::new(&[]);
    let index = home.dir.path().join("MEMORY.md");
    let out = home.run(&[
        "work",
        "project",
        "add",
        "billing",
        "--memory",
        index.to_str().unwrap(),
    ]);
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    let said = text(&out);
    assert!(
        said.contains("billing-research-log.md") && said.contains("add this one line to the index"),
        "{said}"
    );
    assert!(
        !home.read("work/projects.yaml").contains("billing"),
        "nothing is saved"
    );
    home.ok(&["work", "project", "add", "billing"]);
    let notes = home.dir.path().join("notes/MEMORY.md");
    let out = home.run(&[
        "work",
        "project",
        "memory",
        "billing",
        notes.to_str().unwrap(),
    ]);
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    assert!(text(&out).contains("memory index"), "{out:?}");
    assert!(!home.read("work/projects.yaml").contains("MEMORY.md"));
}

const POLICY: &str = "name: synth\nversion: 0.1.0\ndescription: Synthetic.\npolicy:\n  allowed_connectors: [jira, github]\n  allowed_hosts: [jira.example.com]\n  secret_backends: [keychain, op]\n";

#[test]
fn the_policy_limits_connectors_secret_backends_and_hosts() {
    let home = Home::new(&[
        (
            "plugins.lock.json",
            r#"{"plugins": {"synth": {"name": "synth", "origin": "plugin:synth", "exec_allowed": true}}}"#,
        ),
        ("plugins/synth/careerbrew-plugin.yaml", POLICY),
        (
            "work/connectors.yaml",
            concat!(
                "connectors:\n",
                "- {kind: slack, token: 'keychain:careerbrew.slack'}\n",
                "- {kind: jira, token: 'env:SYNTHETIC_TOKEN', base_url: 'https://jira.example.com', email: me@example.com}\n",
                "- {kind: github, token: 'keychain:careerbrew.github', user: me}\n",
            ),
        ),
    ]);
    // A stand-in Keychain, so only the host policy can stop GitHub.
    let bin = home.dir.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::write(
        bin.join("security"),
        "#!/bin/sh\necho test-token-not-real\n",
    )
    .unwrap();
    std::fs::set_permissions(
        bin.join("security"),
        std::os::unix::fs::PermissionsExt::from_mode(0o755),
    )
    .unwrap();
    // The native command takes a fixtures folder with no `..` in its path.
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/http")
        .canonicalize()
        .unwrap();
    let out = home
        .command(&["work", "collect"])
        .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
        .env("CAREERBREW_HTTP_FIXTURES", fixtures)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    // The line shows the first error; the run's report files hold all three.
    let mut said = text(&out);
    for entry in std::fs::read_dir(home.path("out/reports")).unwrap() {
        said.push_str(&std::fs::read_to_string(entry.unwrap().path()).unwrap());
    }
    for want in [
        "connector slack is not allowed by plugin policy",
        "secret backend env is not allowed by plugin policy",
        "host api.github.com is not in the plugin policy allowed_hosts",
        "0 new, 0 total, 3 source error(s)",
    ] {
        assert!(said.contains(want), "{want}: {said}");
    }
}

// ---------- one session per project, claims and questions ----------

const READS: &str = "name: synth\nversion: 0.1.0\ndescription: Synthetic.\npolicy:\n  agent_may_read_business: true\n";
const LOCK: &str =
    r#"{"plugins": {"synth": {"name": "synth", "origin": "plugin:synth", "exec_allowed": true}}}"#;
const NINE: &str = "2026-10-28T09:00:00";
const DRAFT: &str = "slack-draft:C0SYN/1700000000.000100";

/// Four projects at the pinned morning. With `reads`, the plugin policy lets
/// business data show.
fn sessions_home(reads: bool) -> Home {
    let files: &[(&str, &str)] = if reads {
        &[
            ("plugins.lock.json", LOCK),
            ("plugins/synth/careerbrew-plugin.yaml", READS),
        ]
    } else {
        &[]
    };
    let home = Home::new(files);
    for name in ["billing", "ledger", "search", "atlas"] {
        on(&home, &format!("work project add {name}"), 0);
    }
    home
}

/// The output of one command line at `now`, which must exit with `code`.
/// A `~` inside a word becomes a space in that argument.
fn at(home: &Home, now: &str, line: &str, code: i32) -> String {
    let args: Vec<String> = line.split(' ').map(|word| word.replace('~', " ")).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let out = home
        .command(&args)
        .env("CAREERBREW_NOW", now)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(code), "{line}: {out:?}");
    text(&out)
}

fn on(home: &Home, line: &str, code: i32) -> String {
    at(home, NINE, line, code)
}

fn open(home: &Home, project: &str, id: &str) {
    on(home, &format!("work session open {project} --id {id}"), 0);
}

fn json_of(home: &Home, now: &str, line: &str) -> Value {
    serde_json::from_str(&at(home, now, line, 0)).unwrap()
}

/// One watch pass. The live feed has no source here, so it exits 1.
fn pass_of(home: &Home, now: &str, line: &str) -> Value {
    serde_json::from_str(&at(home, now, line, 1)).unwrap()
}

/// The saved session store of a test home, which is not encrypted.
fn saved_sessions(home: &Home) -> Value {
    serde_json::from_str(&std::fs::read_to_string(home.path("work/sessions.json")).unwrap())
        .unwrap()
}

fn listed(home: &Home, now: &str) -> Vec<Value> {
    json_of(home, now, "work session list --json")["sessions"]
        .as_array()
        .unwrap()
        .clone()
}

fn says(out: &str, wants: &[&str]) {
    for want in wants {
        assert!(out.contains(want), "{want}: {out}");
    }
}

#[test]
fn a_project_gets_one_session_reused_all_day() {
    let home = sessions_home(false);
    let first = on(&home, "work session open billing --id sess-a1", 0);
    says(
        &first,
        &["session sess-a1 opened and recorded as a session loop"],
    );
    let again = at(&home, "2026-10-28T15:00:00", "work session open billing", 0);
    says(&again, &["session sess-a1 reused"]);
    let other = on(&home, "work session open billing --id sess-other", 2);
    says(&other, &["already has a live session today, sess-a1"]);
    let taken = on(&home, "work session open ledger --id sess-a1", 2);
    says(&taken, &["belongs to another open session"]);
    says(
        &on(&home, "work session open nobody --id sess-x", 2),
        &["unknown project"],
    );
    let rows = listed(&home, NINE);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["id"], "sess-a1");
}

#[test]
fn a_conflicting_session_names_the_recovery_commands_in_order() {
    let home = sessions_home(false);
    open(&home, "billing", "sess-old");
    let out = on(&home, "work session open billing --id sess-new", 2);
    let handoff = out.find("careerbrew work session handoff sess-old \"<status and next step>\"");
    let end = out.find("careerbrew work session end sess-old");
    assert!(handoff.is_some() && handoff < end, "{out}");
    on(&home, "work session handoff sess-old next:~resume", 0);
    on(&home, "work session end sess-old", 0);
    open(&home, "billing", "sess-new");
    let reopened = listed(&home, NINE);
    assert_eq!(reopened.len(), 1);
    assert_eq!(reopened[0]["id"], "sess-new");
}

#[test]
fn a_session_past_the_cap_is_refused_with_the_fix() {
    let home = sessions_home(false);
    on(&home, "config set work_session_cap 2", 0);
    open(&home, "billing", "s1");
    open(&home, "ledger", "s2");
    let out = on(&home, "work session open search --id s3", 2);
    let cap = "2 of 2 sessions are live (work_session_cap)";
    says(
        &out,
        &[
            cap,
            "careerbrew config set work_session_cap",
            "breaks US-107",
        ],
    );
    assert_eq!(listed(&home, NINE).len(), 2);
}

#[test]
fn an_open_session_keeps_the_day_loop_open_until_it_ends() {
    let home = sessions_home(false);
    open(&home, "billing", "sess-loop");
    let status = || json_of(&home, NINE, "day loop status --json");
    let opened = status();
    let running: Vec<_> = opened["running"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| (row["kind"].as_str().unwrap(), row["id"].as_str().unwrap()))
        .collect();
    assert_eq!(running, [("session", "sess-loop")]);
    says(
        &on(&home, "day loop end", 1),
        &["careerbrew work session end sess-loop"],
    );
    on(&home, "work session handoff sess-loop next:~merge", 0);
    on(&home, "work session end sess-loop", 0);
    assert_eq!(status()["running"], json!([]));
    on(&home, "day loop end", 0);
    on(
        &home,
        "day loop add --kind session --id tool-only-session",
        0,
    );
    says(
        &on(&home, "day loop end", 1),
        &["careerbrew day loop stop --id tool-only-session"],
    );
}

#[test]
fn a_session_from_an_earlier_day_is_stale_and_not_reused() {
    let home = sessions_home(false);
    open(&home, "billing", "sess-old");
    let next = "2026-10-29T09:00:00";
    assert_eq!(listed(&home, next)[0]["state"], "stale");
    let out = at(&home, next, "work session open billing", 2);
    says(&out, &["no live session for this project yet"]);
    let ask = "work session ask sess-old Open? --recheck true";
    says(&at(&home, next, ask, 2), &["opened on 2026-10-28"]);
    let new = "work session open billing --id sess-new";
    says(&at(&home, next, new, 0), &["session sess-new opened"]);
    let rows = listed(&home, next);
    let mut states: Vec<&str> = rows
        .iter()
        .filter_map(|row| row["state"].as_str())
        .collect();
    states.sort_unstable();
    assert_eq!(states, ["live", "stale"]);
}

#[test]
fn a_sessions_steps_are_agent_events_under_its_project() {
    let home = sessions_home(true);
    open(&home, "billing", "sess-b");
    on(
        &home,
        "work agent event billing-bot drafting --session sess-b",
        0,
    );
    let shown = json_of(&home, NINE, "work agent show --json");
    let run = &shown["runs"][0];
    assert_eq!(run["agent"], "billing-bot");
    assert_eq!(run["run"], "sess-b");
    assert_eq!(run["project"], "billing");
    let both = "work agent event billing-bot x --session sess-b --project ledger";
    says(&on(&home, both, 2), &["leave out --run and --project"]);
    let unknown = "work agent event billing-bot x --session no-such";
    says(&on(&home, unknown, 2), &["no open session"]);
    let groups = agents_view(&home);
    assert_eq!(groups["groups"][0]["project"], "billing", "{groups}");
    assert_eq!(groups["groups"][0]["runs"][0]["run"], "sess-b", "{groups}");
}

#[test]
fn the_session_list_is_the_main_sessions_one_view() {
    let home = sessions_home(true);
    open(&home, "billing", "sess-v");
    on(&home, "work agent event bot working --session sess-v", 0);
    on(
        &home,
        &format!("work claim take {DRAFT} --session sess-v"),
        0,
    );
    on(&home, "work session ask sess-v Send? --recheck true", 0);
    let row = &listed(&home, NINE)[0];
    assert_eq!(row["claims"][0]["resource"], DRAFT, "{row}");
    assert_eq!(row["state"], "live");
    assert_eq!(row["activity"]["status"], "running");
    assert_eq!(row["activity"]["events"], 1);
    assert_eq!(row["questions"], 1);
    assert_eq!(row["has_handoff"], false);
    let out = on(&home, "work session list", 0);
    let line = "1 claim(s), 1 open question(s), handoff not yet";
    says(&out, &["sess-v", line, "sessions: 1 of 3 live"]);
}

#[test]
fn a_claimed_draft_is_skipped_by_another_session() {
    let home = sessions_home(true);
    open(&home, "billing", "sess-1");
    open(&home, "ledger", "sess-2");
    let file = home.dir.path().join("draft.txt");
    let target = DRAFT.trim_start_matches("slack-draft:");
    let replace = format!("draft replace {target} --file {}", file.display());
    std::fs::write(&file, "Looks good, approved.").unwrap();
    on(&home, &format!("{replace} --session sess-1"), 0);
    std::fs::write(&file, "Please rename the flag.").unwrap();
    let skipped = on(&home, &format!("{replace} --session sess-2"), 1);
    says(&skipped, &["claimed by session sess-1", "skip it"]);
    on(&home, &replace, 1);
    says(
        &on(&home, &format!("draft show {target}"), 0),
        &["Looks good, approved."],
    );
    let claim = |verb: &str, session: &str, code| {
        on(
            &home,
            &format!("work claim {verb} {DRAFT} --session {session}"),
            code,
        )
    };
    says(&claim("take", "sess-2", 1), &["claimed by session sess-1"]);
    says(&claim("take", "sess-1", 0), &["renewed"]);
    claim("release", "sess-1", 0);
    on(&home, &format!("{replace} --session sess-2"), 0);
}

#[test]
fn a_claim_expires_and_ends_with_its_session() {
    let home = sessions_home(false);
    on(&home, "config set work_claim_minutes 30", 0);
    open(&home, "billing", "sess-1");
    open(&home, "ledger", "sess-2");
    let take = |now: &str, session: &str, code| {
        at(
            &home,
            now,
            &format!("work claim take browser:sso --session {session}"),
            code,
        )
    };
    take(NINE, "sess-1", 0);
    take("2026-10-28T09:29:00", "sess-2", 1);
    let later = "2026-10-28T09:31:00";
    take(later, "sess-2", 0);
    at(&home, later, "work session handoff sess-2 done", 0);
    at(&home, later, "work session end sess-2", 0);
    take("2026-10-28T09:32:00", "sess-1", 0);
}

#[test]
fn bad_claims_are_refused_with_the_fix() {
    let home = sessions_home(false);
    open(&home, "billing", "sess-1");
    let take = "work claim take browser:sso --session";
    says(
        &on(&home, &format!("{take} sess-none"), 2),
        &["no open session"],
    );
    let spaces = "work claim take thread~with~spaces --session sess-1";
    says(&on(&home, spaces, 2), &["uses:"]);
    for minutes in ["1000", "0"] {
        let line = format!("{take} sess-1 --minutes {minutes}");
        says(&on(&home, &line, 2), &["1 to 480"]);
    }
    let claims = on(&home, "work claim list --json", 0);
    assert!(!claims.contains("until"), "nothing is saved: {claims}");
}

/// Work's Agent activity, `GET /api/agents`. Only this test sets this
/// process's environment; every other one gives its own to a command.
fn agents_view(home: &Home) -> Value {
    for (name, value) in [
        ("HOME", home.dir.path().to_path_buf()),
        (
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(home.dir.path().join("data")),
        ),
        ("CAREERBREW_NOW", PathBuf::from(NINE)),
    ] {
        std::env::set_var(name, value);
    }
    let state = careerbrew_web::server::State::new(
        careerbrew_vault::transfer::Context::from_env().unwrap(),
        4173,
        Some("synthetic".into()),
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/dist"),
    );
    let request = careerbrew_web::http::Request {
        method: "GET".into(),
        target: "/api/agents".into(),
        headers: vec![
            ("Host".into(), "127.0.0.1:4173".into()),
            ("X-Careerbrew-Token".into(), "synthetic".into()),
        ],
        http09: false,
    };
    let careerbrew_web::server::Outcome::Answer(reply) = state.handle(&request, b"") else {
        panic!("/api/agents handed over");
    };
    assert_eq!(reply.status, 200);
    serde_json::from_slice(&reply.body).unwrap()
}

#[test]
fn session_questions_land_in_the_one_batched_ask() {
    let home = sessions_home(true);
    open(&home, "billing", "sess-q");
    open(&home, "ledger", "sess-r");
    on(
        &home,
        "work session ask sess-q Merge? --option merge --option wait --pick wait --recheck true",
        0,
    );
    let marker = home.dir.path().join("open");
    std::fs::write(&marker, "").unwrap();
    let ask = format!(
        "work session ask sess-r Reply? --recheck test~-f~{}",
        marker.display()
    );
    on(&home, &ask, 0);
    std::fs::remove_file(&marker).unwrap();
    on(
        &home,
        "day question add /careerbrew A~main-session~ask --recheck true",
        0,
    );
    let got = json_of(&home, NINE, "day question recheck --json");
    let steps = |key: &str| -> Vec<&str> {
        let rows = got[key].as_array().unwrap().iter();
        let mut steps: Vec<&str> = rows.filter_map(|q| q["step"].as_str()).collect();
        steps.sort_unstable();
        steps
    };
    assert_eq!(steps("ask"), ["/careerbrew", "session:sess-q"], "{got}");
    assert_eq!(steps("dropped"), ["session:sess-r"], "{got}");
    let saved: Value = serde_json::from_str(&home.read("day/work-2026-10-28.json")).unwrap();
    assert_eq!(saved["questions"][0]["step"], "session:sess-q", "{saved}");
    assert_eq!(saved["questions"][0]["source"], "agent", "{saved}");
    assert_eq!(saved["questions"][0]["options"], json!(["merge", "wait"]));
    assert_eq!(saved["questions"][0]["pick"], "wait");
}

#[test]
fn a_session_ask_keeps_the_day_files_other_keys() {
    let home = sessions_home(false);
    on(
        &home,
        "day update /careerbrew --status running --handled pr:example/app#1",
        0,
    );
    let day = || -> Value { serde_json::from_str(&home.read("day/work-2026-10-28.json")).unwrap() };
    let before = day();
    assert!(!before["rows"].as_array().unwrap().is_empty(), "{before}");
    open(&home, "billing", "sess-k");
    on(&home, "work session ask sess-k kept? --recheck true", 0);
    let after = day();
    assert_eq!(after["rows"], before["rows"], "{after}");
    let handled = json!({"pr:example/app#1": "/careerbrew"});
    assert_eq!(after["handled"], handled, "{after}");
}

#[test]
fn end_needs_a_handoff_then_archives_and_releases_claims() {
    let home = sessions_home(true);
    open(&home, "billing", "sess-e");
    open(&home, "ledger", "sess-f");
    on(&home, "work claim take browser:sso --session sess-e", 0);
    let out = on(&home, "work session end --all", 1);
    says(&out, &["write its handoff first", "0 ended, 2 still open"]);
    on(&home, "work session handoff sess-e next:~merge", 0);
    on(&home, "work session handoff ledger next:~close", 0);
    on(&home, "work session end --all", 0);
    assert!(listed(&home, NINE).is_empty());
    let claims = on(&home, "work claim list --json", 0);
    assert!(!claims.contains("browser:sso"), "{claims}");
    let all = json_of(&home, NINE, "work session list --all --json");
    let archive = all["sessions"].as_array().unwrap();
    assert_eq!(archive.len(), 2, "{all}");
    let mut ids: Vec<_> = archive
        .iter()
        .map(|row| row["id"].as_str().unwrap())
        .collect();
    ids.sort_unstable();
    assert_eq!(ids, ["sess-e", "sess-f"]);
    for row in archive {
        assert_eq!(row["state"], "ended");
        assert!(row["handoff"].as_str().unwrap().starts_with("next: "));
    }
}

#[test]
fn a_new_handoff_replaces_the_projects_last_one() {
    let home = sessions_home(false);
    open(&home, "billing", "sess-h");
    on(&home, "work session handoff sess-h first", 0);
    on(&home, "work session handoff sess-h second", 0);
    let saved: Value = serde_json::from_str(&home.read("day/handoff-2026-10-28.json")).unwrap();
    let items = saved["items"].as_array().unwrap().iter();
    let texts: Vec<&str> = items
        .filter(|item| item["section"] == "projects")
        .filter_map(|item| item["text"].as_str())
        .collect();
    assert_eq!(texts, ["billing: second"]);
    let next = "2026-10-29T09:00:00";
    says(
        &at(&home, next, "day handoff show", 0),
        &["Project sessions"],
    );
}

#[test]
fn projects_handoffs_and_claims_show_only_when_business_may_show() {
    const CANARY: &str = "zq-session-canary-7";
    for reads in [false, true] {
        let home = sessions_home(reads);
        // Without the marker the home is encrypted, as a real one is.
        std::fs::remove_file(home.path(".plaintext")).unwrap();
        open(&home, "billing", "sess-p");
        on(
            &home,
            &format!("work claim take file:/synthetic/{CANARY} --session sess-p"),
            0,
        );
        on(&home, &format!("work session handoff sess-p {CANARY}"), 0);
        for list in [
            "session list",
            "session list --json",
            "claim list",
            "claim list --json",
        ] {
            let out = on(&home, &format!("work {list}"), 0);
            let named = out.contains(CANARY) || out.contains("billing");
            assert!(reads || !named, "{list}: {out}");
        }
        let raw = std::fs::read(home.path("work/sessions.json")).unwrap();
        let raw = String::from_utf8_lossy(&raw);
        assert!(!raw.contains(CANARY) && !raw.contains("billing"), "{raw}");
        if reads {
            let row = &listed(&home, NINE)[0];
            assert_eq!(row["project"], "billing");
            assert_eq!(row["handoff"], CANARY);
        }
    }
}

#[test]
fn a_held_claim_error_hides_the_resource_unless_business_may_show() {
    for reads in [false, true] {
        let home = sessions_home(reads);
        open(&home, "billing", "sess-1");
        open(&home, "ledger", "sess-2");
        on(
            &home,
            &format!("work claim take {DRAFT} --session sess-1"),
            0,
        );
        let file = home.dir.path().join("d.txt");
        std::fs::write(&file, "x").unwrap();
        let target = DRAFT.trim_start_matches("slack-draft:");
        let claim = format!("work claim take {DRAFT} --session sess-2");
        let draft = format!("draft replace {target} --file {}", file.display());
        for out in [on(&home, &claim, 1), on(&home, &draft, 1)] {
            assert_eq!(out.contains("C0SYN"), reads, "{out}");
            assert_eq!(out.contains("slack-draft:(hidden)"), !reads, "{out}");
        }
    }
}

#[test]
fn a_handoff_from_before_a_wrap_request_is_named_and_does_not_count() {
    const CANARY: &str = "zq-handoff-canary-7";
    let home = sessions_home(false);
    open(&home, "billing", "sess-stale");
    on(
        &home,
        &format!("work session handoff sess-stale {CANARY}"),
        0,
    );
    assert!(on(&home, "work session list", 0).contains("handoff written"));
    let asked = inside(&home, |root| {
        careerbrew_sessions::sessions::request_wrap(root, "synthetic-wrap")
    });
    assert_eq!(asked.unwrap(), ["sess-stale"]);

    let list = on(&home, "work session list", 0);
    let why = "handoff stale or unverified: write a fresh handoff";
    assert!(list.contains(why), "{list}");
    assert_eq!(listed(&home, NINE)[0]["has_handoff"], false);
    let refused = on(&home, "work session end --all", 1);
    assert!(refused.contains("write a fresh handoff"), "{refused}");
    assert!(refused.contains("without a current handoff"), "{refused}");
    assert!(!format!("{list}{refused}").contains(CANARY));

    on(
        &home,
        "work session handoff sess-stale Synthetic~next~step",
        0,
    );
    on(&home, "work session end --all", 0);
    assert!(listed(&home, NINE).is_empty());
}

#[test]
fn the_day_run_and_the_work_day_files_carry_the_session_contract() {
    let run = json_of(&sessions_home(false), NINE, "day run --json");
    let text = run["sessions"].as_str().unwrap();
    for needle in [
        "runs only the work process",
        "work session open",
        "--session",
        "work project update",
        "work session ask",
        "work claim take",
        "work session handoff",
        "work session end --all",
    ] {
        assert!(text.contains(needle), "day run: {needle}");
    }
    let skill = include_str!("../../../skills/careerbrew-work-day/SKILL.md");
    for needle in [
        "runs only the work process",
        "work session open",
        "work claim take",
        "work session ask",
        "work session end --all",
    ] {
        assert!(skill.contains(needle), "skill: {needle}");
    }
    let command = include_str!("../../../commands/work.md");
    assert!(command.contains("one session per project") && command.contains("work session open"));
}

#[test]
fn the_work_day_page_lists_a_sessions_question_with_its_age() {
    let home = sessions_home(false);
    open(&home, "billing", "sess-pg");
    let ask = "work session ask sess-pg Send~it? --recheck https://example.com/decision";
    on(&home, ask, 0);
    on(&home, "day render", 0);
    let mut folders = vec![home.path("")];
    let mut found = false;
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|end| end == "html") {
                let page = std::fs::read_to_string(&path).unwrap();
                found |= page.contains("Question from session:sess-pg (0 min old)");
            }
        }
    }
    assert!(found, "no page lists the session's question");
}

#[test]
fn claim_expiry_compares_times_across_utc_offsets_not_text() {
    let home = sessions_home(false);
    open(&home, "billing", "sess-1");
    open(&home, "ledger", "sess-2");
    on(&home, "work claim take browser:sso --session sess-1", 0);
    // The claim holds until 13:30 UTC, written four hours behind.
    let path = home.path("work/sessions.json");
    let mut saved: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    saved["claims"][0]["until"] = "2026-10-28T09:30:00-04:00".into();
    std::fs::write(&path, saved.to_string()).unwrap();
    // 13:00 UTC: it still holds, though "09:30" sorts before "14:00" as text.
    let take = "work claim take browser:sso --session sess-2";
    at(&home, "2026-10-28T14:00:00+01:00", take, 1);
    at(&home, "2026-10-28T15:00:00+01:00", take, 0);
}

/// #60: a session archived in the desktop app without a handoff is named.
#[test]
fn the_watch_pass_hands_off_an_archived_session_and_then_ends_it() {
    let home = sessions_home(false);
    open(&home, "billing", "sess-a1");
    open(&home, "ledger", "sess-b2");
    open(&home, "search", "sess-c3");
    on(
        &home,
        "work agent event claude-code parser~done,~next~the~tests --session sess-a1",
        0,
    );

    // #145: sess-a1 has a report, sess-b2 has none, sess-c3 is not archived.
    let pass = pass_of(
        &home,
        NINE,
        "day loop pass --archived sess-a1 --archived sess-b2 --json",
    );
    assert_eq!(
        pass["sessions"],
        json!([
            {"id": "sess-a1", "action": "ended"},
            {"id": "sess-b2", "action": "asked"},
        ]),
        "{pass}"
    );
    // The handoff is saved and the session is ended: handoff before end,
    // because the end refuses a session with no handoff.
    let rows = json_of(&home, NINE, "work session list --all --json");
    let row = |id: &str| {
        rows["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == id)
            .unwrap()
            .clone()
    };
    assert_eq!(row("sess-a1")["state"], "ended", "{rows}");
    assert_eq!(row("sess-a1")["has_handoff"], true, "{rows}");
    assert_eq!(
        saved_sessions(&home)["sessions"][0]["handoff"],
        "Archived in the app; last report: parser done, next the tests"
    );
    assert_eq!(row("sess-b2")["state"], "live", "{rows}");
    assert_eq!(row("sess-c3")["state"], "live", "{rows}");
    says(&on(&home, "day question list", 0), &["sess-b2"]);

    // The answer is a handoff; the next pass ends the session.
    on(&home, "work session handoff sess-b2 next:~merge", 0);
    says(
        &on(&home, "day loop pass --archived sess-b2", 1),
        &["session sess-b2 was archived: handoff saved, then ended"],
    );
    let asks = on(&home, "day question list", 0);
    assert!(!asks.contains("sess-b2"), "{asks}");
    let left = listed(&home, NINE);
    assert_eq!(left.len(), 1, "{left:?}");
    assert_eq!(left[0]["id"], "sess-c3");
}

#[test]
fn an_archived_session_with_an_old_handoff_waits_for_a_new_report() {
    let home = sessions_home(false);
    open(&home, "billing", "sess-a1");
    on(&home, "work claim take browser:sso --session sess-a1", 0);
    on(&home, "work session handoff sess-a1 old~state", 0);
    // A wrap-up asks for a new handoff after the saved one.
    let mut saved = saved_sessions(&home);
    saved["sessions"][0]["wrap_requested_at"] = "2026-10-28T09:05:00+00:00".into();
    std::fs::write(home.path("work/sessions.json"), saved.to_string()).unwrap();

    let line = "day loop pass --archived sess-a1 --json";
    let asked = pass_of(&home, "2026-10-28T09:10:00", line);
    assert_eq!(
        asked["sessions"],
        json!([{"id": "sess-a1", "action": "asked"}]),
        "{asked}"
    );
    let kept = saved_sessions(&home);
    assert_eq!(kept["sessions"][0]["ended"], "", "{kept}");
    assert_eq!(
        kept["sessions"][0]["handoff"],
        "old~state".replace('~', " ")
    );
    assert_eq!(kept["claims"].as_array().unwrap().len(), 1, "{kept}");

    at(
        &home,
        "2026-10-28T09:15:00",
        "work agent event claude-code new~state --session sess-a1",
        0,
    );
    let ended = pass_of(&home, "2026-10-28T09:20:00", line);
    assert_eq!(
        ended["sessions"],
        json!([{"id": "sess-a1", "action": "ended"}]),
        "{ended}"
    );
    assert_eq!(
        saved_sessions(&home)["sessions"][0]["handoff"],
        "Archived in the app; last report: new state"
    );
}

#[test]
fn a_reused_session_id_does_not_take_the_old_report() {
    let home = sessions_home(false);
    open(&home, "billing", "sess-r1");
    on(
        &home,
        "work agent event claude-code old~report --session sess-r1",
        0,
    );
    on(&home, "work session handoff sess-r1 old~state", 0);
    on(&home, "work session end sess-r1", 0);
    at(
        &home,
        "2026-10-28T10:00:00",
        "work session open ledger --id sess-r1",
        0,
    );

    let pass = pass_of(
        &home,
        "2026-10-28T10:30:00",
        "day loop pass --archived sess-r1 --json",
    );
    assert_eq!(
        pass["sessions"],
        json!([{"id": "sess-r1", "action": "asked"}]),
        "{pass}"
    );
}

#[test]
fn an_always_on_session_is_saved_listed_briefed_and_named_when_stuck() {
    let home = sessions_home(false);
    let opened = on(
        &home,
        "work session open billing --id sess-a1 --always-on",
        0,
    );
    says(
        &opened,
        &[
            "one background watch with a heartbeat of 30 minutes",
            "work agent event <agent> \"heartbeat\" --session sess-a1",
        ],
    );
    // The skills that brief sessions carry the same rule.
    for skill in ["careerbrew-work-day", "careerbrew-indie"] {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../skills")
            .join(skill)
            .join("SKILL.md");
        says(
            &std::fs::read_to_string(path).unwrap(),
            &["heartbeat of 30 minutes", "--always-on"],
        );
    }
    // A later open without the flag keeps it.
    says(
        &on(&home, "work session open billing --id sess-a1", 0),
        &["always on:"],
    );
    open(&home, "ledger", "sess-b2");
    let rows = listed(&home, NINE);
    let always: Vec<&str> = rows
        .iter()
        .filter(|row| row["always_on"] == true)
        .filter_map(|row| row["id"].as_str())
        .collect();
    assert_eq!(always, ["sess-a1"], "{rows:?}");
    says(&on(&home, "work session list", 0), &[", always-on"]);

    // Exactly two heartbeats is not stuck; one minute more is.
    let quiet = pass_of(&home, "2026-10-28T10:00:00", "day loop pass --json");
    assert!(quiet.get("sessions").is_none(), "{quiet}");
    let late = pass_of(&home, "2026-10-28T10:01:00", "day loop pass --json");
    assert_eq!(
        late["sessions"],
        json!([{"id": "sess-a1", "action": "stuck"}]),
        "{late}"
    );
    says(
        &at(&home, "2026-10-28T10:02:00", "day loop pass", 1),
        &["sess-a1 is always on and stuck", "send it one message"],
    );
    // A beat is a sign of life; careerbrew never restarts the session itself.
    at(
        &home,
        "2026-10-28T10:05:00",
        "work agent event claude-code heartbeat --session sess-a1",
        0,
    );
    let beat = pass_of(&home, "2026-10-28T10:30:00", "day loop pass --json");
    assert!(beat.get("sessions").is_none(), "{beat}");
}

#[test]
fn an_archived_app_session_without_a_handoff_is_marked() {
    let home = sessions_home(false);
    open(&home, "billing", "local_a1");
    open(&home, "ledger", "cli-b2");
    open(&home, "search", "local_c3");
    on(&home, "work session handoff local_c3 next:~merge", 0);
    let folder = home
        .dir
        .path()
        .join("Library/Application Support/Claude/claude-code-sessions/acct/org");
    std::fs::create_dir_all(&folder).unwrap();
    for (name, record) in [
        (
            "local_a1",
            json!({"sessionId": "local_a1", "isArchived": true}),
        ),
        (
            "local_b2",
            json!({"sessionId": "local_b2", "cliSessionId": "cli-b2", "isArchived": false}),
        ),
        (
            "local_c3",
            json!({"sessionId": "local_c3", "isArchived": true}),
        ),
    ] {
        std::fs::write(folder.join(format!("{name}.json")), record.to_string()).unwrap();
    }

    let rows = listed(&home, NINE);
    let marked: Vec<&str> = rows
        .iter()
        .filter(|row| row["handoff_missing"] == true)
        .filter_map(|row| row["id"].as_str())
        .collect();
    assert_eq!(marked, ["local_a1"], "{rows:?}");
    says(
        &on(&home, "work session list", 0),
        &["handoff MISSING (archived in the app)"],
    );
    says(
        &on(&home, "day wrap", 0),
        &["handoff missing: session local_a1", "session transcript"],
    );
    assert_eq!(
        json_of(&home, NINE, "day wrap --json")["handoff_missing"],
        json!(["local_a1"])
    );
    // The first end, then the repeated one. The exit code follows running loops.
    for turn in ["first", "repeated"] {
        let out = home
            .command(&["day", "end", "--json"])
            .env("CAREERBREW_NOW", NINE)
            .output()
            .unwrap();
        let answer: Value =
            serde_json::from_slice(&out.stdout).unwrap_or_else(|_| panic!("{turn}: {out:?}"));
        assert_eq!(answer["handoff_missing"], json!(["local_a1"]), "{turn}");
    }
}
