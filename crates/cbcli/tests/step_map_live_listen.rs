//! Native proofs for proactive listening (#266), part of #2088: what one live
//! cycle does with each new event. Recorded pages and synthetic messages.

use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Duration, UNIX_EPOCH};

const NOW: &str = "2026-10-25T16:00:00+00:00";
const NOW_SECONDS: u64 = 1_792_944_000;
const HOLDING: &str = careerbrew_live::listen::HOLDING;
const ASK: &str = "1792936800.000100";
const REVIEW: &str = "1792936860.000200";
const NOTES: &str = "1792936920.000300";
const QUESTION: &str = "1792936980.000400";
const MINE: &str = "1792937040.000500";
const BOT: &str = "1792937100.000600";
const PR: &str = "https://github.com/example-shop/api/pull/";
const BUDGET: &str = "https://status.example.com/budget";
const MAY_READ: &str = "name: acme\nversion: 0.1.0\npolicy:\n  agent_may_read_business: true\n";
const MAY_READ_TREE: &str = "11ac8f1c619944e0103f18ddf3b0dbd4aa7050f4505205f77cc2d1ccd64de659";

struct Home {
    dir: tempfile::TempDir,
}

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

impl Home {
    /// A started live feed that holds the listening chat.
    fn new() -> Self {
        let home = Self {
            dir: tempfile::tempdir().unwrap(),
        };
        home.put("data/.plaintext", "");
        home.put("data/settings.yaml", "timezone: Etc/UTC\n");
        let budget = "tests/fixtures/http/status.example.com/budget.html";
        let budget = std::fs::read_to_string(repo().join(budget)).unwrap();
        home.put("http/status.example.com/budget.html", &budget);
        let sources = repo().join("tests/fixtures/live/listen/sources.yaml");
        let sources = std::fs::read_to_string(sources).unwrap();
        let inbox = home.path("inbox");
        home.put(
            "sources.yaml",
            &sources.replace("@DIR@", inbox.to_str().unwrap()),
        );
        let chat = repo().join("tests/fixtures/live/listen/chat.json");
        home.chat(&std::fs::read_to_string(chat).unwrap());
        let sources = home.path("sources.yaml");
        home.ok(&[
            "work",
            "live",
            "start",
            "--sources",
            sources.to_str().unwrap(),
        ]);
        home
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().canonicalize().unwrap().join(name)
    }

    fn put(&self, name: &str, text: &str) {
        let path = self.dir.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.path(name)).unwrap_or_default()
    }

    /// The source is fresh: its file time is the made-up now.
    fn chat(&self, text: &str) {
        self.put("inbox/chat.json", text);
        let file = std::fs::File::options()
            .write(true)
            .open(self.path("inbox/chat.json"))
            .unwrap();
        file.set_modified(UNIX_EPOCH + Duration::from_secs(NOW_SECONDS))
            .unwrap();
    }

    fn messages(&self, rows: &[Value]) {
        self.chat(&json!({ "messages": rows }).to_string());
    }

    /// The same messages in a changed file.
    fn again(&self) {
        let text = self.read("inbox/chat.json");
        self.chat(&format!("{text} "));
    }

    /// Links open only with the setting on and business data readable.
    fn open_links(&self) {
        self.put(
            "data/settings.yaml",
            "timezone: Etc/UTC\nlive_open_links: true\n",
        );
        self.may_read();
    }

    fn may_read(&self) {
        let at = "2026-10-01T09:00:00+00:00";
        let lock = json!({"plugins": {"acme": {"commands": [], "exec_allowed": false,
            "extends": null, "first_installed_at": at, "installed_at": at,
            "local_path": "/synthetic/p", "name": "acme", "origin": "plugin:acme",
            "source": "local-folder", "tree_sha256": MAY_READ_TREE, "version": "0.1.0"}}});
        self.put("data/plugins.lock.json", &lock.to_string());
        self.put("data/plugins/acme/careerbrew-plugin.yaml", MAY_READ);
    }

    fn run_with(&self, args: &[&str], stub: bool) -> Output {
        let mut command = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"));
        command
            .args(args)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", self.dir.path())
            .env("LOGNAME", "synthetic")
            .env(
                "CAREERBREW_HOME",
                careerbrew_vault::test_home::marked(self.path("data")),
            )
            .env("CAREERBREW_HTTP_FIXTURES", self.path("http"))
            .env("CB_SYNTH_LIVE_TOKEN", "synthetic")
            .env("CAREERBREW_NATIVE_REPO", repo())
            .env("CAREERBREW_NATIVE_PYTHON", "/nonexistent")
            .env("CAREERBREW_NOW", NOW)
            .env("CAREERBREW_NOTIFY", "off")
            .env("TZ", "UTC");
        if stub {
            // Every made-up host is public; `private.example` is this machine.
            command.env("CAREERBREW_RUST14_ADDRESS_STUB", "1");
        }
        command.output().unwrap()
    }

    fn run(&self, args: &[&str]) -> Output {
        self.run_with(args, true)
    }

    fn ok(&self, args: &[&str]) -> String {
        let out = self.run(args);
        assert_eq!(
            out.status.code(),
            Some(0),
            "{args:?}: {}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    }

    fn project(&self, name: &str, kind: &str, reference: &str) {
        self.ok(&["work", "project", "add", name]);
        self.ok(&["work", "project", "source", name, kind, reference]);
    }

    /// One cycle, and the record it saved.
    fn cycle(&self) -> Value {
        self.ok(&["work", "live", "cycle"]);
        self.record()
    }

    fn record(&self) -> Value {
        let log = self.read("data/work/live/cycles.jsonl");
        serde_json::from_str(log.lines().last().unwrap()).unwrap()
    }

    fn row(&self, ts: &str) -> Value {
        let id = format!("chat:{ts}");
        self.read("data/work/feed/events.jsonl")
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .find(|row| row["id"] == id.as_str())
            .unwrap()
    }

    /// The draft text, where business data may show.
    fn draft(&self, target: &str) -> String {
        let saved = std::fs::read_to_string(
            careerbrew_sessions::drafts::LocalBackend::new(&self.path("data")).path(target),
        )
        .unwrap();
        self.may_read();
        let shown = self.ok(&["draft", "show", target]);
        assert!(shown.contains(saved.trim_end()));
        saved
    }

    /// How many saved project updates the cycle wrote.
    fn updates(&self) -> Vec<String> {
        let saved =
            careerbrew_setup::value::yaml_read(&self.read("data/work/projects.yaml")).unwrap();
        saved["projects"]["shop-api"]["updates"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| {
                assert_eq!(row["kind"], "project");
                row["text"].as_str().unwrap().to_owned()
            })
            .collect()
    }
}

fn follow<'a>(record: &'a Value, ts: &str) -> &'a Value {
    let id = format!("chat:{ts}");
    record["followups"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == id.as_str())
        .unwrap()
}

fn actions(record: &Value, ts: &str) -> Vec<String> {
    follow(record, ts)["actions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|action| action.as_str().unwrap().to_owned())
        .collect()
}

fn has(record: &Value, ts: &str, start: &str) -> bool {
    actions(record, ts)
        .iter()
        .any(|action| action.starts_with(start))
}

fn message(number: u32, text: &str, extra: Value) -> Value {
    let mut row = json!({"ts": format!("17929373{number:02}.000900"), "text": text,
        "actor": "other", "kind": "dm", "to_me": true,
        "thread": format!("chat:{number}"), "from": "Zed"});
    for (key, value) in extra.as_object().unwrap() {
        row[key] = value.clone();
    }
    row
}

fn ts(number: u32) -> String {
    format!("17929373{number:02}.000900")
}

#[test]
fn a_direct_ask_gets_a_holding_reply_draft_that_is_never_sent() {
    let home = Home::new();
    let record = home.cycle();
    let ask = follow(&record, ASK);
    assert_eq!(ask["class"], "needs you");
    assert_eq!(ask["verdict"], "answer");
    assert!(has(&record, ASK, "reply draft saved: chat:a1"), "{ask}");
    assert!(record["actions"].to_string().contains("never sent"));
    assert_eq!(home.draft("chat:a1"), HOLDING);
}

#[test]
fn every_new_event_gets_a_class_and_an_action() {
    let record = Home::new().cycle();
    for (ts, class) in [
        (ASK, "needs you"),
        (REVIEW, "needs you"),
        (NOTES, "worth knowing"),
        (QUESTION, "worth knowing"),
        (MINE, "worth knowing"),
        (BOT, "noise"),
    ] {
        assert_eq!(follow(&record, ts)["class"], class, "{ts}");
        assert!(!actions(&record, ts).is_empty(), "{ts}");
    }
    assert_eq!(record["followups"].as_array().unwrap().len(), 6);
    assert_eq!(actions(&record, BOT), ["nothing: noise"]);
}

#[test]
fn each_link_gets_research_or_the_reason_it_stayed_closed() {
    let home = Home::new();
    home.open_links();
    home.cycle();
    assert_eq!(
        home.row(ASK)["research"],
        json!([{"url": BUDGET, "opened": true, "by": "cycle",
            "summary": "Error budget: Budget left: 40 percent; the freeze deadline is 2026-10-30"}])
    );
    for (ts, why) in [(NOTES, "sign-in page"), (REVIEW, "github connector")] {
        let entry = home.row(ts)["research"][0].clone();
        assert_eq!(entry["opened"], false, "{entry}");
        assert_eq!(entry["by"], "cycle", "{entry}");
        assert!(entry["reason"].as_str().unwrap().contains(why), "{entry}");
    }
}

#[test]
fn with_reading_off_the_reason_stays_until_the_agent_reads() {
    let home = Home::new();
    home.put(
        "data/settings.yaml",
        "timezone: Etc/UTC\nlive_open_links: true\n",
    );
    home.cycle();
    let entry = home.row(ASK)["research"][0].clone();
    assert_eq!(entry["opened"], false, "{entry}");
    assert!(
        entry["reason"]
            .as_str()
            .unwrap()
            .contains("reading business data is off"),
        "{entry}"
    );
    let id = format!("chat:{ASK}");
    let pending = home.ok(&["work", "feed", "links", "--pending"]);
    assert!(pending.contains(&id), "{pending}");
    home.put(
        "read.json",
        &json!([{"url": BUDGET, "summary": "budget is 40 percent"}]).to_string(),
    );
    let read = home.path("read.json");
    home.ok(&["work", "feed", "research", &id, read.to_str().unwrap()]);
    let pending = home.ok(&["work", "feed", "links", "--pending"]);
    assert!(!pending.contains(&id), "{pending}");
}

#[test]
fn with_opening_off_nothing_is_fetched() {
    let home = Home::new();
    home.may_read();
    home.put(
        "data/work/connectors.yaml",
        "connectors: [{kind: github, token: 'env:CB_SYNTH_LIVE_TOKEN'}]\n",
    );
    let gh_reply = "http/api.github.com/repos_example-shop_api_pulls_9.json";
    let item_page = "http/github.com/example-shop_api_pull_9.html";
    for path in [gh_reply, item_page] {
        home.put(
            path,
            r#"{"number":9,"title":"Synthetic pull request","state":"open"}"#,
        );
    }
    without_fixture_reads(
        &home,
        &["http/status.example.com/budget.html", gh_reply, item_page],
        || {
            home.cycle();
        },
    );
    for ts in [ASK, REVIEW] {
        let entry = home.row(ts)["research"][0].clone();
        assert_eq!(entry["opened"], false, "{entry}");
        assert_eq!(entry["by"], "cycle", "{entry}");
        assert_eq!(entry["reason"], careerbrew_live::listen::LINKS_OFF);
    }
    let pending = home.ok(&["work", "feed", "links", "--pending"]);
    assert!(pending.contains(&format!("chat:{ASK}")), "{pending}");
}

#[test]
fn a_private_or_loopback_link_is_skipped() {
    for (url, stub) in [
        ("http://127.0.0.1:8080/x", false),
        (concat!("http://10.1.", "2.3/x"), false),
        ("http://localhost/x", false),
        ("http://private.example/x", true),
    ] {
        let home = Home::new();
        home.open_links();
        home.messages(&[message(1, &format!("look {url}"), json!({}))]);
        let fixture =
            careerbrew_sources::http::fixture_path(Path::new("http"), url, ".html").unwrap();
        let fixture = fixture.to_str().unwrap();
        home.put(fixture, "<title>Synthetic private page</title>");
        let out = without_fixture_reads(&home, &[fixture], || {
            home.run_with(&["work", "live", "cycle"], stub)
        });
        assert_eq!(out.status.code(), Some(0), "{url}");
        let entry = home.row(&ts(1))["research"][0].clone();
        assert_eq!(entry["opened"], false, "{url}: {entry}");
        assert!(
            entry["reason"]
                .as_str()
                .unwrap()
                .contains("private or local address"),
            "{url}: {entry}"
        );
    }
}

#[test]
fn a_sign_in_page_leaves_the_link_pending() {
    let home = Home::new();
    home.open_links();
    home.put(
        "http/status.example.com/budget.html",
        "<title>Sign in</title><form><input type='password'></form>",
    );
    home.cycle();
    let entry = home.row(ASK)["research"][0].clone();
    assert_eq!(entry["opened"], false, "{entry}");
    assert_eq!(entry["reason"], "page requires sign-in");
}

#[test]
fn a_page_over_the_size_cap_is_cut_before_it_is_read() {
    let home = Home::new();
    home.open_links();
    let filler = "x".repeat(careerbrew_live::listen::MAX_PAGE_BYTES);
    home.put(
        "http/status.example.com/budget.html",
        &format!("<title>Big</title><p>{filler}</p>\n<p>the deadline is past the cap</p>\n"),
    );
    home.cycle();
    let entry = home.row(ASK)["research"][0].clone();
    assert_eq!(entry["opened"], true, "{entry}");
    assert_eq!(entry["summary"], "Big", "{entry}");
}

#[test]
fn a_link_that_cannot_be_read_gives_a_reason_and_the_cycle_goes_on() {
    let home = Home::new();
    home.open_links();
    std::fs::remove_file(home.path("http/status.example.com/budget.html")).unwrap();
    let record = home.cycle();
    assert_eq!(record["status"], "ok");
    let entry = home.row(ASK)["research"][0].clone();
    assert_eq!(entry["opened"], false, "{entry}");
    assert_eq!(
        entry["reason"], "url could not be read (FileNotFoundError)",
        "{entry}"
    );
    assert!(has(&record, ASK, "reply draft saved"));
}

#[test]
fn a_project_reference_link_is_not_opened() {
    let home = Home::new();
    home.open_links();
    home.project("ops", "url", BUDGET);
    home.ok(&["work", "project", "reference", "ops", BUDGET]);
    without_fixture_reads(&home, &["http/status.example.com/budget.html"], || {
        home.cycle();
    });
    let entry = home.row(ASK)["research"][0].clone();
    assert_eq!(entry["opened"], false, "{entry}");
    assert!(
        entry["reason"].as_str().unwrap().contains("reference"),
        "{entry}"
    );
}

/// In recorded mode an attempted fetch opens the corresponding reply file.
fn without_fixture_reads<T>(home: &Home, paths: &[&str], run: impl FnOnce() -> T) -> T {
    #[cfg(target_os = "linux")]
    let mut watch = {
        use std::os::{fd::FromRawFd, unix::ffi::OsStrExt};
        // SAFETY: the descriptor is new and managed by File after creation.
        unsafe {
            let fd = libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC);
            assert!(fd >= 0, "{}", std::io::Error::last_os_error());
            let watch = std::fs::File::from_raw_fd(fd);
            for path in paths {
                let path = std::ffi::CString::new(home.path(path).as_os_str().as_bytes()).unwrap();
                let result = libc::inotify_add_watch(fd, path.as_ptr(), libc::IN_OPEN);
                assert!(result >= 0, "{path:?}: {}", std::io::Error::last_os_error());
            }
            watch
        }
    };
    #[cfg(not(target_os = "linux"))]
    let _ = (home, paths);
    let result = run();
    #[cfg(target_os = "linux")]
    {
        use std::io::{ErrorKind, Read};
        let read = watch.read(&mut [0; 256]);
        assert!(
            matches!(read, Err(error) if error.kind() == ErrorKind::WouldBlock),
            "unexpected read of a link response among {paths:?}"
        );
    }
    result
}

#[test]
fn a_review_asked_of_you_gets_notes_and_a_plain_ask_does_not() {
    let home = Home::new();
    home.open_links();
    let record = home.cycle();
    let id = format!("chat:{REVIEW}");
    let target = careerbrew_live::listen::review_target(&json!({ "id": id }));
    let wanted = format!("review notes drafted: {target}");
    assert!(actions(&record, REVIEW).contains(&wanted), "{record}");
    assert!(!has(&record, ASK, "review notes"));
    let notes = home.draft(&target);
    for want in [&format!("{PR}9"), "not posted", "Verdict:"] {
        assert!(notes.contains(want), "{want}: {notes}");
    }
}

#[test]
fn an_answered_ask_gets_no_review_notes() {
    let home = Home::new();
    home.messages(&[
        message(1, &format!("please review {PR}9"), json!({})),
        message(2, "on it", json!({"actor": "me", "thread": "chat:1"})),
    ]);
    let record = home.cycle();
    assert_eq!(follow(&record, &ts(1))["verdict"], "done");
    assert!(!has(&record, &ts(1), "review notes"), "{record}");
}

#[test]
fn an_event_joins_its_project_and_the_change_is_recorded_once() {
    let home = Home::new();
    home.project("shop-api", "repo", "example-shop/api");
    let record = home.cycle();
    assert_eq!(follow(&record, REVIEW)["project"], "shop-api");
    assert!(actions(&record, REVIEW).contains(&"project shop-api updated".to_owned()));
    let updates = home.updates();
    assert_eq!(updates.len(), 1, "{updates:?}");
    assert!(updates[0].contains("please review"), "{updates:?}");
    home.again();
    assert_eq!(home.cycle()["followups"], json!([]));
    assert_eq!(home.updates().len(), 1);
}

#[test]
fn one_project_gets_one_update_for_all_its_events() {
    let home = Home::new();
    home.project("shop-api", "repo", "example-shop/api");
    let quiet = json!({"kind": "message", "to_me": false});
    let rows: Vec<_> = (1..4)
        .map(|n| message(n, &format!("see {PR}{n}"), quiet.clone()))
        .collect();
    home.messages(&rows);
    home.cycle();
    let updates = home.updates();
    assert_eq!(updates.len(), 1, "{updates:?}");
    assert!(updates[0].contains("3 event(s)"), "{updates:?}");
}

#[test]
fn a_draft_you_wrote_is_kept() {
    let home = Home::new();
    home.put("mine.txt", "my own words, written earlier");
    let mine = home.path("mine.txt");
    home.ok(&[
        "draft",
        "replace",
        "chat:a1",
        "--file",
        mine.to_str().unwrap(),
    ]);
    let record = home.cycle();
    assert!(
        actions(&record, ASK).contains(&"draft kept: chat:a1 already has one".to_owned()),
        "{record}"
    );
    assert_eq!(home.draft("chat:a1"), "my own words, written earlier");
    home.again();
    assert_eq!(home.cycle()["followups"], json!([]));
    assert_eq!(home.draft("chat:a1"), "my own words, written earlier");
}

#[test]
fn a_small_thanks_gets_an_emoji_and_no_text_draft() {
    let home = Home::new();
    home.messages(&[message(1, "thanks!", json!({"thread": "chat:k1"}))]);
    let record = home.cycle();
    assert_eq!(actions(&record, &ts(1)), ["react :pray: (no text draft)"]);
    assert_eq!(
        home.run(&["draft", "show", "chat:k1"]).status.code(),
        Some(1)
    );
}

#[test]
fn the_report_has_one_line_for_each_goal_of_today() {
    let home = Home::new();
    home.put(
        "data/goals.yaml",
        &json!({"long_term": [{"id": "reviewer", "text": "Grow as a code reviewer", "by": null},
                {"id": "old", "text": "Old goal", "by": "2026-01-01"}],
            "queue": [{"id": "api-rollout", "kind": "custom", "title": "Ship the API rollout",
                "date": "2026-11-20", "topics": ["rollout"], "minutes_per_day": 30}],
            "history": []})
        .to_string(),
    );
    let out = home.ok(&["work", "live", "cycle"]);
    let record = home.record();
    let goals = record["goals"].as_array().unwrap();
    let ids: Vec<_> = goals.iter().map(|goal| goal["id"].clone()).collect();
    assert_eq!(goals.len(), 2, "{ids:?}");
    let rollout = goals
        .iter()
        .find(|goal| goal["id"] == "api-rollout")
        .unwrap();
    assert_eq!(rollout["moved"], 1);
    assert_eq!(rollout["news"], 2);
    assert_eq!(rollout["waits_you"], 1);
    assert_eq!(rollout["waits_on"], json!(["Dee Moss"]));
    for want in [
        "goal api-rollout: 1 moved (your actions today), 2 other update(s); waits: 1 on you, 1 on others",
        "goal reviewer: nothing moved today; nothing waits",
    ] {
        assert!(out.contains(want), "{want}: {out}");
    }
    assert!(!out.contains("Dee Moss"), "{out}");
    let named = careerbrew_live::listen::goal_line(rollout, true);
    assert_eq!(
        named,
        "goal api-rollout: 1 moved (your actions today), 2 other update(s); waits: 1 on you, 1 on Dee Moss"
    );
}

#[test]
fn the_report_and_the_record_hold_no_message_text_or_names() {
    let home = Home::new();
    let out = home.ok(&["work", "live", "cycle"]);
    assert!(out.contains("needs you"), "{out}");
    assert!(out.contains("reply draft saved: chat:a1"), "{out}");
    for secret in ["LISTENZEBRA", "Dee Moss", "error budget", "Ana Ruiz"] {
        assert!(!out.contains(secret), "{secret}: {out}");
    }
    let record = home.record().to_string();
    assert!(!record.contains("LISTENZEBRA") && !record.contains("error budget"));
    assert!(!home.draft("chat:a1").contains("LISTENZEBRA"));
}

#[test]
fn draft_show_hides_the_text_unless_business_data_may_show() {
    let home = Home::new();
    home.cycle();
    let hidden = home.ok(&["draft", "show", "chat:a1"]);
    let count = format!("{} characters", HOLDING.chars().count());
    assert!(
        hidden.contains(&count) && !hidden.contains(HOLDING),
        "{hidden}"
    );
    assert_eq!(home.draft("chat:a1"), HOLDING);
    assert_eq!(
        home.run(&["draft", "show", "chat:none"]).status.code(),
        Some(1)
    );
}

#[test]
fn a_bad_link_between_two_good_events_fails_alone() {
    let home = Home::new();
    home.project("shop-api", "repo", "example-shop/api");
    home.messages(&[
        message(1, &format!("please review {PR}1"), json!({})),
        message(2, "see https://[draft", json!({})),
        message(3, &format!("please review {PR}2"), json!({})),
    ]);
    let record = home.cycle();
    assert_eq!(record["status"], "ok");
    assert_eq!(record["followups"].as_array().unwrap().len(), 3);
    for number in [1, 3] {
        assert!(has(&record, &ts(number), "reply draft saved"), "{record}");
    }
    assert!(!record.to_string().contains("[draft"), "{record}");
    let updates = home.updates().len();
    assert_eq!(updates, 1);
    home.again();
    assert_eq!(home.cycle()["followups"], json!([]));
    assert_eq!(home.updates().len(), updates);
}

#[test]
fn a_failed_follow_up_is_named_and_the_cycle_still_counts_it() {
    let home = Home::new();
    home.put("data/work/live/review-sessions.json", "{");
    // The goal lines break too, and the cycle still finishes.
    home.put("data/goals.yaml", "{");
    let record = home.cycle();
    assert_eq!(record["status"], "ok");
    assert_eq!(record["goals"], json!([]));
    assert_eq!(record["n"], 1);
    let last = actions(&record, REVIEW).pop().unwrap();
    assert_eq!(last, "failed: StoreError");
    assert!(has(&record, ASK, "reply draft saved"), "{record}");
    home.again();
    assert_eq!(home.cycle()["followups"], json!([]));
}
