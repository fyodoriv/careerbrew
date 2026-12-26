//! Cases that need the query of a
//! Slack request: team searches, reply pages, one unreadable thread, open asks,
//! team feed and duplicate replies. Synthetic data; expected values are the
//! Python test's own constants.
mod port_home;
use port_home::Home;
use serde_json::{json, Value};
use std::path::PathBuf;

const NOW: &str = "2026-10-21T16:00:00";
const BASE: &str = "https://example.slack.com";
const PARENT: &str = "1792591200.000100";

/// Recorded Slack answers that each case writes itself.
struct Slack {
    dir: tempfile::TempDir,
}

impl Slack {
    fn new() -> Self {
        let slack = Self {
            dir: tempfile::tempdir().unwrap(),
        };
        slack.put(
            "api_auth.test",
            &json!({"ok": true, "user_id": "U0ME", "url": BASE}),
        );
        slack.search("", &[]);
        slack.replies("", &[]);
        slack
    }
    fn put(&self, name: &str, value: &Value) {
        let folder = self.dir.path().join("slack.com");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(format!("{name}.json")), value.to_string()).unwrap();
    }
    fn search(&self, part: &str, matches: &[Value]) {
        let answer = json!({"ok": true, "messages": {"matches": matches}});
        self.put(&named("api_search.messages", part), &answer);
    }
    fn replies(&self, part: &str, messages: &[Value]) {
        let answer = json!({"ok": true, "messages": messages});
        self.put(&named("api_conversations.replies", part), &answer);
    }
    fn path(&self) -> PathBuf {
        self.dir.path().to_path_buf()
    }
}

fn named(key: &str, part: &str) -> String {
    match part {
        "" => key.to_owned(),
        part => format!("{key}@{part}"),
    }
}

fn message(ts: &str, user: &str, text: &str, channel: &str) -> Value {
    let link = format!("{BASE}/archives/{channel}/p{}", ts.replace('.', ""));
    json!({"ts": ts, "user": user, "username": user, "text": text, "permalink": link,
        "channel": {"id": channel, "name": "eng"}})
}

fn home(team: &[(&str, &str)]) -> Home {
    let connectors = r#"{"connectors":[{"kind":"slack","token":"env:CB_TEST_TOKEN"}]}"#;
    let home = Home::new(&[("work/connectors.yaml", connectors)]);
    for (name, chat) in team {
        home.ok(NOW, &["work", "team", "add", name, "--chat", chat]);
    }
    home
}

fn envs(slack: &Slack) -> [(&'static str, String); 3] {
    [
        (
            "CAREERBREW_HTTP_FIXTURES",
            slack.path().to_str().unwrap().to_owned(),
        ),
        ("CB_TEST_TOKEN", "test-token-not-real".to_owned()),
        ("CAREERBREW_EVENTS", "on".to_owned()),
    ]
}

fn run(home: &Home, slack: &Slack, now: &str, args: &[&str]) -> String {
    let envs = envs(slack);
    let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let (code, out, err) = home.run_with(now, &envs, args);
    assert_eq!(code, 0, "{args:?}: {out}{err}");
    out
}

// Count opens of matching response files. Close events separate consecutive
// reads of one file so the kernel cannot combine repeated opens.
#[cfg(target_os = "linux")]
fn count_reads(slack: &Slack, part: &str) -> impl FnOnce() -> usize {
    use std::io::{ErrorKind, Read};
    use std::os::{fd::FromRawFd, unix::ffi::OsStrExt};
    let mut count = 0;
    // SAFETY: File owns the new descriptor and the names live through each call.
    let mut file = unsafe {
        let fd = libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC);
        assert!(fd >= 0);
        let file = std::fs::File::from_raw_fd(fd);
        for entry in std::fs::read_dir(slack.path().join("slack.com")).unwrap() {
            let path = entry.unwrap().path();
            if path.file_name().unwrap().to_str().unwrap().contains(part) {
                let name = std::ffi::CString::new(path.as_os_str().as_bytes()).unwrap();
                assert!(
                    libc::inotify_add_watch(
                        fd,
                        name.as_ptr(),
                        libc::IN_OPEN | libc::IN_CLOSE_NOWRITE
                    ) >= 0
                );
                count += 1;
            }
        }
        file
    };
    assert!(count > 0);
    move || {
        let mut bytes = [0; 4096];
        match file.read(&mut bytes) {
            Ok(n) => {
                assert!(n < bytes.len());
                n / (2 * std::mem::size_of::<libc::inotify_event>())
            }
            Err(error) if error.kind() == ErrorKind::WouldBlock => 0,
            Err(error) => panic!("{error}"),
        }
    }
}

fn pull(home: &Home, slack: &Slack, now: &str) -> Vec<Value> {
    run(home, slack, now, &["work", "feed", "pull"]);
    rows(home, "work/feed/events.jsonl")
}

fn rows(home: &Home, path: &str) -> Vec<Value> {
    let text = home.read(path);
    text.lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn ids(rows: &[Value]) -> Vec<String> {
    let mut ids: Vec<String> = rows
        .iter()
        .map(|row| row["id"].as_str().unwrap().to_owned())
        .collect();
    ids.sort();
    ids
}

/// The ids of the open asks, as the web app lists them.
fn asks(home: &Home) -> (i64, Vec<String>) {
    let (status, body) = home.get(NOW, "/api/feed/asks").expect("served natively");
    assert_eq!(status, 200, "{body}");
    let ids = body["asks"].as_array().unwrap().iter();
    (
        body["total"].as_i64().unwrap(),
        ids.map(|row| row["id"].as_str().unwrap().to_owned())
            .collect(),
    )
}

#[test]
fn a_teammates_messages_and_mentions_are_searched() {
    let slack = Slack::new();
    let from = message("1792591600.000100", "U0SAM", "mine", "C0AAA");
    let mention = message("1792591700.000100", "U0BEE", "<@U0SAM> hi", "C0BBB");
    slack.search("query=from%3A%3C%40U0SAM%3E", &[from]);
    slack.search("query=%3C%40U0SAM%3E", &[mention]);
    let found = [
        "slack:C0AAA:1792591600.000100",
        "slack:C0BBB:1792591700.000100",
    ];
    let with_sam = home(&[("Sam Lee", "U0SAM")]);
    assert_eq!(ids(&pull(&with_sam, &slack, NOW)), found);
    let without = home(&[("Sam Lee", "U0SAM")]);
    without.ok(NOW, &["work", "team", "remove", "Sam Lee"]);
    #[cfg(target_os = "linux")]
    let reads = count_reads(&slack, "U0SAM");
    run(&without, &slack, NOW, &["work", "feed", "pull"]);
    #[cfg(target_os = "linux")]
    assert_eq!(reads(), 0);
    assert!(
        !without.data.join("work/feed/events.jsonl").exists()
            || rows(&without, "work/feed/events.jsonl").is_empty()
    );
}

#[test]
fn team_searches_rotate_through_the_roster() {
    let slack = Slack::new();
    let chats: Vec<String> = std::iter::once("U0SAM".to_owned())
        .chain((1..12).map(|n| format!("U0M{n:02}")))
        .collect();
    let names: Vec<String> = (0..12).map(|n| format!("Mate {n}")).collect();
    let team: Vec<(&str, &str)> = names
        .iter()
        .map(String::as_str)
        .zip(chats.iter().map(String::as_str))
        .collect();
    for (n, chat) in chats.iter().enumerate() {
        let found = message(&format!("17925916{n:02}.000100"), chat, "note", "C0AAA");
        slack.search(&format!("%40{chat}%3E"), &[found]);
    }
    let home = home(&team);
    let batch = |now: &str| {
        #[cfg(target_os = "linux")]
        let reads = count_reads(&slack, "api_search.messages@%40");
        let total = pull(&home, &slack, now).len();
        #[cfg(target_os = "linux")]
        assert!(reads() <= 10);
        total
    };
    let first = batch(NOW);
    assert!(
        (1..=5).contains(&first),
        "one pull searches at most five: {first}"
    );
    let mut last = first;
    for minutes in [15, 30, 45, 60, 75] {
        let now = format!("2026-10-21T{:02}:{:02}:00", 16 + minutes / 60, minutes % 60);
        let found = batch(&now);
        assert!(found - last <= 5, "one pull searches at most five: {found}");
        last = found;
    }
    assert_eq!(last, 12, "every teammate is searched within a few pulls");
}

#[test]
fn one_unreadable_thread_skips_only_that_thread() {
    let slack = Slack::new();
    let mut private = message("1792591300.000100", "U0BEE", "secret", "C0PRIV");
    private["channel"]["is_private"] = json!(true);
    slack.search(
        "to%3Ame",
        &[private, message(PARENT, "U0BEE", "open", "C0ENG")],
    );
    let said = |ts| message(ts, "U0ANA", "ok", "C0ENG");
    slack.replies("", &[said("1792591260.000300"), said("1792591270.000400")]);
    slack.put(
        "api_conversations.replies@channel=C0PRIV",
        &json!({"ok": false, "error": "missing_scope"}),
    );
    let home = home(&[]);
    let found = ids(&pull(&home, &slack, NOW));
    assert!(
        found.contains(&"slack:C0ENG:1792591260.000300".to_owned()),
        "{found:?}"
    );
    let events = rows(&home, "logs/events.jsonl");
    let last = events
        .iter()
        .rev()
        .find(|e| e["event"] == "work.feed.replies")
        .unwrap();
    assert_eq!(
        (&last["status"], &last["skipped"], &last["count"]),
        (&json!("ok"), &json!(1), &json!(2)),
        "{last}"
    );

    // A rate limit stops every thread.
    slack.put(
        "api_conversations.replies",
        &json!({"ok": false, "error": "ratelimited"}),
    );
    slack.put(
        "api_conversations.replies@channel=C0PRIV",
        &json!({"ok": false, "error": "ratelimited"}),
    );
    let limited = self::home(&[]);
    assert_eq!(
        pull(&limited, &slack, NOW).len(),
        2,
        "only the two searched messages"
    );
}

#[test]
fn a_long_thread_follows_the_next_page() {
    let slack = Slack::new();
    slack.search("to%3Ame", &[message("1.000100", "U0SAM", "root", "C0ENG")]);
    slack.put(
        "api_conversations.replies",
        &json!({"ok": true, "has_more": true, "response_metadata": {"next_cursor": "c2"},
            "messages": [{"ts": "1.000100", "user": "U0SAM"}, {"ts": "2.000100", "user": "U0SAM"}]}),
    );
    slack.replies("cursor=c2", &[json!({"ts": "3.000100", "user": "U0ANA"})]);
    let rows = pull(&home(&[]), &slack, NOW);
    let found: Vec<_> = rows.iter().map(|row| row["id"].as_str().unwrap()).collect();
    assert_eq!(
        found,
        [
            "slack:C0ENG:1.000100",
            "slack:C0ENG:2.000100",
            "slack:C0ENG:3.000100"
        ]
    );
}

#[test]
fn a_reply_that_mentions_me_is_an_ask_until_i_reply_in_the_thread() {
    let slack = Slack::new();
    slack.search("to%3Ame", &[message(PARENT, "U0SAM", "spec", "C0ENG")]);
    let mut thread = vec![
        json!({"ts": PARENT, "user": "U0SAM"}),
        json!({"ts": "1792591260.000300", "user": "U0ANA", "text": "<@U0ME> can you check the flag?"}),
    ];
    slack.replies("", &thread);
    let home = home(&[]);
    pull(&home, &slack, NOW);
    let ask = "slack:C0ENG:1792591260.000300".to_owned();
    assert!(asks(&home).1.contains(&ask));
    thread.push(json!({"ts": "1792591400.000500", "user": "U0ME", "text": "done"}));
    slack.replies("", &thread);
    pull(&home, &slack, NOW);
    assert!(!asks(&home).1.contains(&ask));
}

#[test]
fn team_feed_groups_teammate_events_and_the_note_line_names_them() {
    let slack = Slack::new();
    let spec = "the export spec is ready: <https://docs.example.com/d/1|spec>";
    let flag = "<@U0SAM> we decided to ship it behind a flag; tracking in https://tickets.example.com/PROJ-7";
    let mut direct = message("1792591500.000200", "U0SAM", "got a minute?", "D0SAM");
    direct["channel"] = json!({"id": "D0SAM", "name": "U0SAM", "is_im": true});
    slack.search(
        "to%3Ame",
        &[message(PARENT, "U0SAM", spec, "C0ENG"), direct],
    );
    slack.replies("", &[message("1792591260.000300", "U0ANA", flag, "C0ENG")]);
    let home = home(&[("Sam Lee", "U0SAM")]);
    pull(&home, &slack, NOW);
    home.write("work/export.md", "# export\n");
    home.ok(
        NOW,
        &[
            "work",
            "project",
            "add",
            "export",
            "--memory",
            "work/export.md",
        ],
    );
    home.ok(
        NOW,
        &["work", "project", "source", "export", "chat", "#eng"],
    );
    home.write(
        "research.json",
        r#"[{"url": "https://tickets.example.com/PROJ-7", "summary": "the flag rollout ticket"}]"#,
    );
    let file = home.data.join("research.json");
    let reply = "slack:C0ENG:1792591260.000300";
    home.ok(
        NOW,
        &["work", "feed", "research", reply, file.to_str().unwrap()],
    );
    let hidden = home.ok(NOW, &["work", "team", "feed"]);
    assert!(
        hidden.contains("match a project") && hidden.contains("titles hidden"),
        "{hidden}"
    );
    assert!(!hidden.contains("flag rollout"), "{hidden}");
    let (code, shown) = home.tty(NOW, &[], &["work", "team", "feed"]);
    assert_eq!(code, 0, "{shown}");
    for part in [
        "Sam Lee:",
        "https://tickets.example.com/PROJ-7: the flag rollout ticket",
    ] {
        assert!(shown.contains(part), "{part}: {shown}");
    }
    for (id, label) in [
        (reply, "  [export]  "),
        ("slack:D0SAM:1792591500.000200", "  [no project]  "),
    ] {
        let line = shown
            .lines()
            .find(|l| l.trim_end().ends_with(&format!("({id})")))
            .unwrap_or_else(|| panic!("{id}: {shown}"));
        assert!(line.contains(label), "{line}");
    }
    // Notes are business data, so only a terminal sync writes them.
    let (code, said) = home.tty(NOW, &[], &["work", "project", "sync"]);
    assert_eq!(code, 0, "{said}");
    let notes = home.read("work/export.md");
    let line = notes
        .lines()
        .find(|l| l.contains("p1792591260000300"))
        .unwrap_or_else(|| panic!("no note line: {said}{notes}"));
    assert_eq!(
        line,
        format!(
            "- 2026-10-21 slack: Sam Lee: U0ANA in #eng <{BASE}/archives/C0ENG/p1792591260000300?thread_ts={PARENT}&cid=C0ENG>"
        )
    );
    // Rebuild ownership from the note itself, without its previous sync state.
    std::fs::remove_file(home.data.join("work/memory-sync.json")).unwrap();
    careerbrew_memory::memory_sync::sync_in(&home.data).unwrap();
    let state: Value = serde_json::from_str(&home.read("work/memory-sync.json")).unwrap();
    let key = home.data.join("work/export.md");
    let own = &state["files"][key.to_str().unwrap()]["own"];
    assert!(own
        .as_array()
        .unwrap()
        .contains(&json!(careerbrew_memory::digest(line.trim()))));
}

#[test]
fn a_duplicate_reply_binds_to_the_thread_it_belongs_to() {
    let parent_id = format!("slack:C377:{PARENT}");
    let reply_ts = "1792591260.000200";
    let reply_id = format!("slack:C377:{reply_ts}");
    let alternate = "1792591140.000300";
    for case in ["P01", "C01", "C02", "C03", "C04"] {
        let mut url = format!("{BASE}/archives/C377/p{}", reply_ts.replace('.', ""));
        if let Some(ts) = match case {
            "C01" => Some(PARENT),
            "C04" => Some(alternate),
            _ => None,
        } {
            url.push_str(&format!("?thread_ts={ts}&cid=C377"));
        }
        let ask = message(
            PARENT,
            "U377ASK",
            "<@U0ME> check the synthetic rollout",
            "C377",
        );
        let user = if case == "C03" { "U0SAM" } else { "U0ME" };
        let mut reply = message(reply_ts, user, "Synthetic response", "C377");
        reply["permalink"] = json!(url);
        let slack = Slack::new();
        slack.search("to%3Ame", std::slice::from_ref(&ask));
        slack.replies(
            &format!("channel=C377&ts={PARENT}"),
            std::slice::from_ref(&ask),
        );
        slack.replies(&format!("ts={reply_ts}"), std::slice::from_ref(&reply));
        let home = home(&[("Sam Lee", "U0SAM")]);
        let check_pull = || {
            let events = rows(&home, "logs/events.jsonl");
            let pull = events
                .iter()
                .rev()
                .find(|e| e["event"] == "work.feed.pull")
                .unwrap();
            assert_eq!(
                (&pull["sources"], &pull["new"], &pull["errors"]),
                (&json!(1), &json!(1), &json!(0)),
                "{case}"
            );
        };
        assert_eq!(pull(&home, &slack, NOW).len(), 1, "{case}");
        check_pull();
        assert_eq!(asks(&home), (1, vec![parent_id.clone()]), "{case}");

        let search = if case == "C03" {
            "from%3A%3C%40U0SAM"
        } else {
            "from%3Ame"
        };
        slack.search(search, std::slice::from_ref(&reply));
        if case != "C02" {
            let bare = json!({"ts": reply_ts, "user": user, "text": "Synthetic response"});
            slack.replies(&format!("channel=C377&ts={PARENT}"), &[ask.clone(), bare]);
        }
        #[cfg(target_os = "linux")]
        let reads = count_reads(&slack, &format!("channel=C377&ts={PARENT}"));
        let stored = pull(&home, &slack, NOW);
        check_pull();
        #[cfg(target_os = "linux")]
        assert!(reads() > 0, "{case}");
        assert_eq!(
            ids(&stored),
            [parent_id.clone(), reply_id.clone()],
            "{case}"
        );
        let saved = stored
            .iter()
            .find(|row| row["id"] == reply_id.as_str())
            .unwrap();
        assert_eq!(saved["url"], url.as_str(), "{case}");
        assert_eq!(saved["source"], "slack");
        assert_eq!(
            saved["actor"],
            if case == "C03" { "other" } else { "me" },
            "{case}"
        );
        if case == "C04" {
            assert_eq!(saved["thread"], format!("slack:C377:{alternate}"));
        }
        if ["P01", "C01"].contains(&case) {
            assert_eq!(asks(&home), (0, vec![]), "{case}: {}", saved["thread"]);
            assert_eq!(saved["thread"], parent_id.as_str(), "{case}");
        } else {
            assert_eq!(asks(&home), (1, vec![parent_id.clone()]), "{case}");
        }
    }
}
