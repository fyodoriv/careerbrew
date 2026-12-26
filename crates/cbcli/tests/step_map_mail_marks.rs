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
            .env("CAREERBREW_HOME", self.dir.path().join("data"))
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
        for (page, (target, _)) in seen.iter().enumerate().skip(1) {
            assert_eq!(target, &format!("/v1.0/next?$skiptoken=page%2B{page}"));
        }
        assert!(out.contains(&format!("{count} message(s)")), "{out}");
        assert!(out.contains("interview=1"), "{out}");
        assert_eq!(out.contains("test inbox (cut at 500)"), cut, "{out}");
    }
}

#[test]
fn graph_never_sends_its_token_to_another_origin() {
    let (other, elsewhere) = serve(|_, _, _| json!({"value": []}));
    let (port, seen) = serve(
        move |_, _, _| json!({"value": [], "@odata.nextLink": format!("http://127.0.0.1:{other}/messages")}),
    );
    let out = scan(&graph_account(port));
    assert_eq!(seen.lock().unwrap().len(), 1, "{out}");
    assert!(elsewhere.lock().unwrap().is_empty(), "{out}");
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
fn imap(count: usize) -> (u16, Arc<Mutex<Vec<usize>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let fetched = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&fetched);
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
    (port, fetched)
}

#[test]
fn imap_reads_the_newest_two_hundred_and_says_when_it_cut() {
    for count in [200, 201] {
        let (port, fetched) = imap(count);
        let out = scan(&format!(
            "{{kind: imap, name: test inbox, host: 127.0.0.1, port: {port}, starttls: false, user: 'env:SYNTHETIC_TOKEN', password: 'env:SYNTHETIC_TOKEN'}}"
        ));
        let want: Vec<usize> = (count - 199..=count).collect();
        assert_eq!(*fetched.lock().unwrap(), want, "{out}");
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

fn mark(home: &Home, id: &str, value: &str) -> String {
    home.ok(&["work", "feed", "mark", id, value])
}

fn open_asks(home: &Home) -> Vec<String> {
    let rows = home.rows(EVENTS);
    careerbrew_feed::feed::open_asks_in(&home.path(""), &rows, false)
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
    assert!(is_open(&home, "slack:C1:0"));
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

#[test]
fn reopening_an_ask_drops_its_mark_time() {
    let home = asks_home();
    mark(&home, "slack:C1:0", "not-ask");
    assert!(row(&home, "slack:C1:0")["ask_marked_at"].is_string());
    mark(&home, "slack:C1:0", "ask");
    let row = row(&home, "slack:C1:0");
    assert!(row.get("ask_mark").is_none() && row.get("ask_marked_at").is_none());
}

fn proposals(home: &Home, notices: &[Value]) -> Vec<careerbrew_feed::feed::RuleProposal> {
    let mut rules = careerbrew_feed::feed::rules(&home.path("")).unwrap();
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

fn rule_names(text: &str) -> Vec<&str> {
    text.match_indices("name: ")
        .map(|(at, key)| {
            let rest = &text[at + key.len()..];
            rest.split(['\n', ',', '}']).next().unwrap()
        })
        .collect()
}

#[test]
fn three_marks_in_one_channel_propose_an_fyi_rule_and_two_do_not() {
    let home = asks_home();
    mark(&home, "slack:C1:0", "not-ask");
    mark(&home, "slack:C1:1", "not-ask");
    assert!(proposals(&home, &[]).is_empty());
    mark(&home, "slack:C1:2", "not-ask");
    let item = accept(&home);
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
        "# my rules: keep this note\nrules:\n  # pages are noise\n  - name: wide\n    when: {source: pagerduty}\n    triage: noise\n",
    );
    accept(&home);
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
    assert_eq!(
        (found[0].kind, found[0].field, found[0].value.as_str()),
        ("personal", "from", "pat")
    );
    let item = accept(&home);
    assert_eq!(
        item["data"]["rule"]["when"],
        json!({"source": "slack", "from": "pat"})
    );
    assert_eq!(item["data"]["rule"]["personal"], true);
}

#[test]
fn dismissed_ask_notices_count_as_not_an_ask() {
    let home = asks_home();
    let notices: Vec<Value> = (0..3)
        .map(|n| json!({"key": format!("feed:slack:C1:{n}"), "refs": [format!("slack:C1:{n}")], "status": "dismissed"}))
        .collect();
    let found = proposals(&home, &notices);
    assert_eq!(found.len(), 1);
    assert_eq!(
        (found[0].value.as_str(), found[0].count),
        ("release-bot", 3)
    );
    assert!(proposals(&home, &notices[..2]).is_empty());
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
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/http");
    let out = home
        .command(&["work", "collect"])
        .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
        .env("CAREERBREW_HTTP_FIXTURES", fixtures)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    let said = text(&out);
    for want in [
        "connector slack is not allowed by plugin policy",
        "secret backend env is not allowed by plugin policy",
        "host api.github.com is not in the plugin policy allowed_hosts",
        "0 new, 0 total, 3 source error(s)",
    ] {
        assert!(said.contains(want), "{want}: {said}");
    }
}
