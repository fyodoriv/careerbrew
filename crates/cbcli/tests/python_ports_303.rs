//! Rust forms of four Python regression suites (#303): impact records
//! (#214), null mail fields (#801), review counts and the PM draft (#52)
//! and agent feed reviews (#425).
//! Some Python suites stay: Python still runs for the inputs the native
//! command refuses. Synthetic data only.

use careerbrew_sources::mail;
use serde_json::{json, Value};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
    sync::{Mutex, MutexGuard},
};

struct Home {
    dir: tempfile::TempDir,
    home: PathBuf,
    data: PathBuf,
    key: PathBuf,
    now: &'static str,
}

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

/// A fresh home. `plain` marks the data folder as not encrypted.
fn home(now: &'static str, plain: bool) -> Home {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let out = Home {
        home: root.join("home"),
        data: root.join("data"),
        key: root.join("key/backup.key"),
        dir,
        now,
    };
    fs::create_dir_all(&out.home).unwrap();
    fs::create_dir_all(&out.data).unwrap();
    if plain {
        put(&out, ".plaintext", "");
        put(&out, "settings.yaml", "timezone: Etc/UTC\n");
    }
    out
}

fn put(h: &Home, rel: &str, text: &str) {
    let path = h.data.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn get(h: &Home, rel: &str) -> String {
    fs::read_to_string(h.data.join(rel)).unwrap()
}

/// The exit code and stdout of one native command.
fn run_env(h: &Home, args: &[&str], extra: &[(&str, &str)]) -> (Option<i32>, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
        .env_clear()
        .current_dir(repo())
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", &h.home)
        .env("CAREERBREW_NATIVE_REPO", repo())
        .env("CAREERBREW_NATIVE_PYTHON", "off")
        .env("CAREERBREW_NOTIFY", "off")
        .env(
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(&h.data),
        )
        .env("CAREERBREW_KEY_FILE", &h.key)
        .env("CAREERBREW_EVENTS", "off")
        .env("DO_NOT_TRACK", "1")
        .env("COLUMNS", "80")
        .env("LINES", "24")
        .env("TZ", "Etc/UTC")
        .env("CAREERBREW_NOW", h.now)
        .envs(extra.iter().copied())
        .args(args)
        .output()
        .unwrap();
    (
        output.status.code(),
        String::from_utf8(output.stdout).unwrap(),
    )
}

fn run(h: &Home, args: &[&str]) -> (Option<i32>, String) {
    run_env(h, args, &[])
}

fn ok(h: &Home, args: &[&str]) -> String {
    let (code, out) = run(h, args);
    assert_eq!(code, Some(0), "{args:?} {out}");
    out
}

/// Points this process at `h` for a library call. Nextest gives each test its
/// own process; the lock keeps `cargo test` threads apart.
fn enter(h: &Home) -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    let guard = LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    env::set_current_dir(repo()).unwrap();
    env::set_var("HOME", &h.home);
    env::set_var(
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(&h.data),
    );
    env::set_var("CAREERBREW_KEY_FILE", &h.key);
    env::set_var("CAREERBREW_EVENTS", "off");
    env::set_var("CAREERBREW_NOW", h.now);
    env::remove_var("CAREERBREW_ENCRYPT");
    guard
}

fn weekday(day: chrono::NaiveDate) -> bool {
    use chrono::Datelike;
    day.weekday().num_days_from_monday() < 5
}

// ---------- #214: impact ----------

const TASK: &str = "tasks:\n- id: t001\n  title: Fix the synthetic retry\n  impact: 3\n  urgency: 3\n  estimate_h: 1.0\n";

fn impact_home() -> Home {
    let h = home("2026-10-21T10:00:00", true);
    put(&h, "work/tasks.yaml", TASK);
    h
}

#[test]
fn expected_then_measured_impact_is_kept_on_the_task_and_in_the_daily_update() {
    let h = impact_home();
    ok(
        &h,
        &[
            "work",
            "impact",
            "t001",
            "--expect",
            "fewer failed exports",
            "--who",
            "support",
            "--metric",
            "failed exports per day",
        ],
    );
    ok(
        &h,
        &[
            "work",
            "impact",
            "t001",
            "--result",
            "failed exports 40 to 3 per day",
            "--evidence",
            "https://example.com/pr/1",
        ],
    );
    let _env = enter(&h);
    let task = careerbrew_projects::priorities::load(&h.data).unwrap()[0].clone();
    assert_eq!(
        task["expected_impact"],
        json!({"hypothesis": "fewer failed exports", "who": "support", "metric": "failed exports per day"})
    );
    assert_eq!(
        task["measured_impact"]["result"],
        "failed exports 40 to 3 per day"
    );
    assert_eq!(
        task["measured_impact"]["evidence"],
        json!(["https://example.com/pr/1"])
    );
    let note = get(&h, "work/evidence.jsonl")
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .rfind(|row| row["kind"] == "note")
        .unwrap();
    assert_eq!(note["impact"], "failed exports 40 to 3 per day");
    assert_eq!(note["links"], json!(["https://example.com/pr/1"]));

    let day = json!({"day": "2026-10-21", "done": {}, "planned": [], "blockers": []});
    let lines = careerbrew_day::pm_report::lines(&h.data, &day, &[], &weekday, false).unwrap();
    assert!(
        lines
            .iter()
            .any(|line| line.contains("impact: failed exports 40 to 3 per day")),
        "{lines:?}"
    );
}

#[test]
fn a_result_that_cannot_be_checked_is_marked_not_sure() {
    let h = impact_home();
    ok(
        &h,
        &[
            "work",
            "impact",
            "t001",
            "--result",
            "support seems happier",
            "--not-sure",
        ],
    );
    let _env = enter(&h);
    let tasks = careerbrew_projects::priorities::load(&h.data).unwrap();
    assert_eq!(
        tasks[0]["measured_impact"]["result"],
        "Not sure: support seems happier"
    );
}

#[test]
fn empty_or_unknown_impact_is_refused() {
    let h = impact_home();
    for args in [
        &["work", "impact", "t001"][..],
        &["work", "impact", "t999", "--result", "x"],
    ] {
        let (code, out) = run(&h, args);
        assert_eq!(code, Some(2), "{out}");
        assert_eq!(out.matches("breaks US-87").count(), 1, "{out}");
    }
}

// ---------- #801: null mail fields ----------

fn jmap_nulls() -> Value {
    json!({"methodResponses": [
        ["Email/query", {"ids": ["j1"], "total": 1}, "0"],
        ["Email/get", {"list": [{"id": "j1", "messageId": null, "from": null, "subject": null, "receivedAt": null}]}, "1"]
    ]})
}

/// Both accounts' messages: JMAP answers with nulls, Graph with `graph`.
fn scan(graph: Value) -> Vec<mail::Message> {
    env::set_var("CB_FM", "test-value");
    env::set_var("CB_GRAPH", "test-value");
    let mut api_calls = 0;
    let mut jmap_http = |url: &str| -> careerbrew_sources::Result<Value> {
        if url.ends_with("/jmap/session") {
            return Ok(
                json!({"primaryAccounts": {"urn:ietf:params:jmap:mail": "acc-1"}, "apiUrl": "https://api.fastmail.com/jmap/api/"}),
            );
        }
        api_calls += 1;
        Ok(if api_calls == 1 {
            json!({"methodResponses": [["Mailbox/query", {"ids": ["box1"]}, "0"]]})
        } else {
            jmap_nulls()
        })
    };
    let account = json!({"name": "fastmail", "kind": "jmap", "token": "env:CB_FM"});
    let mut messages = mail::jmap(&account, &mut jmap_http).unwrap();
    let mut graph_http = |_: &str| -> careerbrew_sources::Result<Value> { Ok(graph.clone()) };
    let account = json!({"name": "work", "kind": "graph", "token": "env:CB_GRAPH"});
    messages.extend(mail::graph(&account, &mut graph_http).unwrap());
    messages
}

#[test]
fn null_subject_sender_and_date_read_as_empty_text() {
    let messages = scan(json!({"value": [
        {"id": "g1", "internetMessageId": null, "from": {"emailAddress": {"address": null}}, "subject": null, "receivedDateTime": null}
    ]}));
    for m in &messages {
        assert_eq!(
            (m.subject.as_str(), m.sender.as_str(), m.received.as_str()),
            ("", "", "")
        );
    }
    let ids: Vec<&str> = messages.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, ["j1", "g1"]);
    let groups = mail::classify(&messages);
    assert_eq!(groups["other"].as_array().unwrap().len(), 2);
    assert_eq!(groups["interview"], json!([]));
}

#[test]
fn a_null_subject_does_not_hide_the_interview_from_the_other_account() {
    let messages = scan(json!({"value": [
        {"id": "g2", "from": {"emailAddress": {"address": "Talent@Northco.example.com"}}, "subject": "Interview invite", "receivedDateTime": "2026-10-17T10:00:00Z"}
    ]}));
    assert_eq!(mail::classify(&messages)["interview"], json!(["g2"]));
}

// ---------- #52: review count, replaced row, PM draft ----------

fn review_home(pulls: &[(u32, Value)], seeded: &str) -> Home {
    let h = home("2026-10-16T16:00:00", true);
    put(&h, "settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n");
    put(
        &h,
        "work/connectors.yaml",
        "connectors:\n- kind: github\n  token: env:CB_T\n  user: me\n",
    );
    put(&h, "work/evidence.jsonl", seeded);
    let fixtures = h.dir.path().join("fixtures");
    let api = fixtures.join("api.github.com");
    fs::create_dir_all(&api).unwrap();
    let items: Vec<Value> = pulls
        .iter()
        .map(|(number, _)| {
            json!({"id": number, "number": number, "title": format!("Synthetic {number}"),
                "created_at": "2026-10-10T10:00:00Z", "state": "open",
                "html_url": format!("https://github.example.test/o/r/pull/{number}"),
                "repository_url": "https://api.github.com/repos/o/r"})
        })
        .collect();
    let search = json!({"total_count": items.len(), "items": items});
    fs::write(api.join("search_issues.json"), search.to_string()).unwrap();
    for (number, reviews) in pulls {
        let name = format!("repos_o_r_pulls_{number}_reviews.json");
        fs::write(api.join(name), reviews.to_string()).unwrap();
    }
    h
}

fn collect_reviews(pulls: &[(u32, Value)], seeded: &str) -> Vec<Value> {
    let h = review_home(pulls, seeded);
    let fixtures = h.dir.path().join("fixtures");
    let (code, out) = run_env(
        &h,
        &["work", "collect"],
        &[
            ("CB_T", "x"),
            ("CAREERBREW_HTTP_FIXTURES", fixtures.to_str().unwrap()),
        ],
    );
    assert_eq!(code, Some(0), "{out}");
    get(&h, "work/evidence.jsonl")
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter(|row| row["id"].as_str().unwrap().starts_with("github:reviews-"))
        .collect()
}

fn review(login: &str, at: &str) -> Value {
    json!({"user": {"login": login}, "submitted_at": at})
}

#[test]
fn review_count_uses_reviews_submitted_today() {
    let mine = json!([
        review("me", "2026-10-16T08:00:00Z"),
        review("me", "2026-10-16T12:00:00Z"),
        review("me", "2026-10-10T12:00:00Z")
    ]);
    let other = json!([
        review("someone", "2026-10-16T09:00:00Z"),
        review("me", "2026-09-01T09:00:00Z")
    ]);
    let rows = collect_reviews(&[(7, mine), (8, other)], "");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["id"], "github:reviews-2026-10-16");
    assert_eq!(rows[0]["title"], "Reviewed 1 pull requests");
}

// Issue #3145 case 1: 23:30 and 00:30 in Toronto are both 1 January in UTC.
#[test]
fn each_local_day_keeps_its_own_review_count() {
    let pulls = [
        (7, json!([review("me", "2027-01-01T04:30:00Z")])),
        (8, json!([review("me", "2027-01-01T05:30:00Z")])),
    ];
    let mut h = review_home(&pulls, "");
    put(
        &h,
        "settings.yaml",
        "timezone: America/Toronto\nrun_pages: false\n",
    );
    let fixtures = h.dir.path().join("fixtures");
    let env = [
        ("CB_T", "x"),
        ("CAREERBREW_HTTP_FIXTURES", fixtures.to_str().unwrap()),
    ];
    for now in ["2026-12-31T23:45:00", "2027-01-01T00:45:00"] {
        h.now = now;
        let (code, out) = run_env(&h, &["work", "collect"], &env);
        assert_eq!(code, Some(0), "{out}");
    }
    let rows: Vec<(Value, Value)> = get(&h, "work/evidence.jsonl")
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter(|row| row["id"].as_str().unwrap().starts_with("github:reviews-"))
        .map(|row| (row["id"].clone(), row["title"].clone()))
        .collect();
    assert_eq!(
        rows,
        [
            (
                json!("github:reviews-2026-12-31"),
                json!("Reviewed 1 pull requests")
            ),
            (
                json!("github:reviews-2027-01-01"),
                json!("Reviewed 1 pull requests")
            ),
        ]
    );
}

// A local GitHub keeps each request line and finds nothing.
#[test]
fn the_review_query_asks_only_for_pulls_updated_today() {
    use std::io::{BufRead, BufReader, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (sent, got) = std::sync::mpsc::channel::<String>();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut first = String::new();
            reader.read_line(&mut first).unwrap();
            let mut line = String::new();
            while reader.read_line(&mut line).unwrap() > 2 {
                line.clear();
            }
            sent.send(first).unwrap();
            let body = r#"{"total_count": 0, "items": []}"#;
            let head = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close";
            let _ = write!(
                stream,
                "{head}\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
        }
    });
    let h = home("2026-10-16T12:00:00+00:00", true);
    let connectors = format!(
        "connectors:\n- kind: github\n  token: env:CB_T\n  user: me\n  api: http://127.0.0.1:{port}\n"
    );
    put(&h, "work/connectors.yaml", &connectors);
    let (code, out) = run_env(&h, &["work", "collect"], &[("CB_T", "x")]);
    assert_eq!(code, Some(0), "{out}");
    let asked: Vec<String> = got.try_iter().collect();
    let review = asked.iter().find(|line| line.contains("reviewed-by"));
    assert!(
        review.is_some_and(|line| line.contains("updated%3A%3E%3D2026-10-16")),
        "{asked:?}"
    );
}

#[test]
fn a_repeated_id_with_a_new_title_replaces_the_stored_row() {
    let old = json!({"id": "github:reviews-2026-10-16", "kind": "github", "title": "Reviewed 1411 pull requests",
        "at": "2026-10-16T08:00:00+00:00", "tags": [], "origin": "user"});
    let pulls: Vec<(u32, Value)> = (1..=4)
        .map(|n| (n, json!([review("me", "2026-10-16T08:00:00Z")])))
        .collect();
    let rows = collect_reviews(&pulls, &format!("{old}\n"));
    let titles: Vec<&str> = rows.iter().map(|r| r["title"].as_str().unwrap()).collect();
    assert_eq!(titles, ["Reviewed 4 pull requests"]);
}

#[test]
fn watcher_repairs_stale_titles_kinds_and_duplicate_ids_once() {
    let pulls: Vec<_> = (1..=4)
        .map(|n| (n, json!([review("me", "2026-10-16T08:00:00Z")])))
        .collect();
    for duplicate in [false, true] {
        let old = json!({"id":"github:reviews-2026-10-16","kind":"github","title":"Reviewed 1411 pull requests","at":"2026-10-16T12:00:00+00:00","tags":[],"origin":"user"});
        let plugin = json!({"id":"synth:42","kind":"external","title":"feat: invoice export","at":"2026-10-16T11:00:00+00:00","tags":[],"origin":"plugin:synth"});
        let second = if duplicate { &old } else { &plugin };
        let h = review_home(&pulls, &format!("{old}\n{second}\n"));
        let mut day = String::new();
        for mut row in [old, plugin]
            .into_iter()
            .take(if duplicate { 1 } else { 2 })
        {
            row["source"] = json!("evidence");
            day.push_str(&format!("{row}\n"));
        }
        let results = "day/2026-10-16.jsonl";
        put(&h, results, &day);
        let done = || {
            let view: Value = serde_json::from_str(&ok(&h, &["__web-daylog"])).unwrap();
            view["log"]["done"].clone()
        };
        let before = done();
        assert_eq!(before["Shipped"], json!(["Reviewed 1411 pull requests"]));
        if !duplicate {
            assert_eq!(before["Other work"], json!(["feat: invoice export"]));
        }
        if !duplicate {
            put(
                &h,
                "plugins.lock.json",
                r#"{"plugins":{"synth":{"name":"synth","origin":"plugin:synth","exec_allowed":true,"tree_sha256":"0"}}}"#,
            );
            put(
                &h,
                "plugins/synth/careerbrew-plugin.yaml",
                "name: synth\nversion: 0.1.0\nprovides:\n  evidence_sources: evidence.yaml\n",
            );
            put(
                &h,
                "plugins/synth/evidence.yaml",
                "sources:\n- kind: command\n  run: /bin/cat rows.jsonl\n",
            );
            put(&h,"plugins/synth/rows.jsonl","{\"id\":\"42\",\"kind\":\"pr\",\"title\":\"feat: invoice export\",\"at\":\"2026-10-16T11:00:00+00:00\"}\n");
        }
        let fixtures = h.dir.path().join("fixtures");
        for added in [if duplicate { 1 } else { 2 }, 0, 0] {
            let (code, out) = run_env(
                &h,
                &["day", "watch", "once"],
                &[
                    ("CB_T", "x"),
                    ("CAREERBREW_HTTP_FIXTURES", fixtures.to_str().unwrap()),
                ],
            );
            assert_eq!(code, Some(0), "{out}");
            assert!(
                out.starts_with(&format!("cycle: {added} new result")),
                "{out}"
            );
        }
        for name in ["work/evidence.jsonl", results] {
            let rows: Vec<Value> = get(&h, name)
                .lines()
                .map(|s| serde_json::from_str(s).unwrap())
                .collect();
            assert_eq!(
                rows.iter()
                    .filter(|r| r["id"] == "github:reviews-2026-10-16")
                    .map(|r| &r["title"])
                    .collect::<Vec<_>>(),
                [&json!("Reviewed 4 pull requests")]
            );
            if !duplicate {
                assert!(
                    rows.iter()
                        .any(|r| r["id"] == "synth:42" && r["kind"] == "pr"),
                    "{rows:?}"
                );
            }
        }
        let after = done();
        if !duplicate {
            assert_eq!(after["Other work"], json!([]));
            let mut shipped: Vec<String> =
                serde_json::from_value(after["Shipped"].clone()).unwrap();
            shipped.sort();
            assert_eq!(
                shipped,
                ["Reviewed 4 pull requests", "feat: invoice export"]
            );
        }
        let log = get(&h, "day/log-2026-10-16.md");
        assert!(
            log.contains("Reviewed 4 pull requests") && !log.contains("1411"),
            "{log}"
        );
        if !duplicate {
            assert!(log.contains("feat: invoice export"), "{log}");
        }
    }
}

#[test]
fn results_keep_the_last_copy_and_ignore_time_only_replays() {
    let h = home("2026-10-16T16:00:00+00:00", true);
    let _guard = enter(&h);
    let day = careerbrew_day::iso_day("2026-10-16").unwrap();
    let file = "day/2026-10-16.jsonl";
    let row =
        |kind, title, at| json!({"id": "synthetic:1", "kind": kind, "title": title, "at": at});
    let old = row("pr", "Earlier", "2026-10-16T08:00:00Z");
    let fresh = row("review", "Reviewed", "2026-10-16T09:00:00Z");
    let moved = row("review", "Reviewed", "2026-10-16T10:00:00Z");
    let dup = format!("{old}\n{fresh}\n");
    let single = format!("{fresh}\n");
    for (prior, incoming, changes) in [
        (&dup, vec![moved.clone()], 1),
        (&single, vec![moved], 0),
        (&single, vec![old, fresh.clone()], 0),
    ] {
        put(&h, file, prior);
        assert_eq!(
            careerbrew_day::results::append(&h.data, &incoming, day).unwrap(),
            changes
        );
        assert_eq!(
            careerbrew_day::results::load(&h.data, day).unwrap(),
            std::slice::from_ref(&fresh)
        );
        if changes == 0 {
            assert_eq!(&get(&h, file), prior);
        }
    }
}

fn pm_report(h: &Home, done: Value) -> Value {
    let day = json!({"day": "2026-10-16", "tomorrow": "2026-10-19", "done": done, "planned": [], "blockers": []});
    let settings = careerbrew_day::pm_report::Settings {
        title: "PM update",
        via: "email",
        to: "",
        slack_source: false,
        ladder: ("generic-swe", "senior"),
    };
    careerbrew_day::pm_report::report(&h.data, &day, &settings, &[], &weekday).unwrap()
}

#[test]
fn edited_pm_draft_is_saved_per_day() {
    use careerbrew_web::http::Request;
    use careerbrew_web::server::{Outcome, State};
    const TOKEN: &str = "synthetic-token-synthetic-token";
    let h = home("2026-10-16T16:00:00", true);
    let _env = enter(&h);
    assert_eq!(pm_report(&h, json!({}))["edited"], false);
    let context = careerbrew_vault::transfer::Context::from_env().unwrap();
    let server = State::new(context, 8765, Some(TOKEN.to_owned()), h.home.join("dist"));
    let save = |text: &str| {
        let body = json!({"day": "2026-10-16", "text": text}).to_string();
        let request = Request {
            method: "POST".into(),
            target: "/api/pm/draft".into(),
            headers: vec![
                ("Host".into(), "127.0.0.1:8765".into()),
                ("X-Careerbrew-Token".into(), TOKEN.into()),
                ("Content-Length".into(), body.len().to_string()),
            ],
            http09: false,
        };
        match server.handle(&request, body.as_bytes()) {
            Outcome::Answer(response) => assert_eq!(response.status, 200),
            Outcome::Forward(_) => panic!("the draft save went to Python"),
        }
    };
    save("My own words");
    let pm = pm_report(&h, json!({}));
    assert_eq!(pm["body"], "My own words");
    assert_eq!(pm["edited"], true);
    assert_ne!(pm["draft"], pm["body"]);
    save("");
    assert_eq!(
        pm_report(&h, json!({}))["edited"],
        false,
        "an empty save resets to the draft"
    );
}

#[test]
fn pm_draft_groups_done_work_by_ticket_prefix() {
    let h = home("2026-10-16T16:00:00", true);
    let _env = enter(&h);
    let done = json!({"Shipped": ["PROJ-1 export", "PROJ-2 import", "fix: flaky test"]});
    let body = pm_report(&h, done)["body"].as_str().unwrap().to_owned();
    assert_eq!(
        body.lines().collect::<Vec<_>>(),
        [
            "PROJ: export and import (2 changes).",
            "Other: flaky test (1 change)."
        ]
    );
}

// ---------- #425: agent feed reviews ----------

/// No plugin declares a feed source.
struct NoComponents;

impl careerbrew_feed::ComponentProvider for NoComponents {
    fn declaration(&self, _: &Path) -> careerbrew_feed::Result<careerbrew_feed::Declaration> {
        Ok(Default::default())
    }
    fn complete(&self, _: &Path, _: &[String], _: &Value) -> careerbrew_feed::Result<()> {
        Ok(())
    }
    fn required_gaps(&self, _: &Path) -> careerbrew_feed::Result<Vec<String>> {
        Ok(Vec::new())
    }
    fn track_fresh(&self, _: &[(Value, String)]) -> careerbrew_feed::Result<()> {
        Ok(())
    }
}

fn ingest(h: &Home, events: &[Value]) {
    careerbrew_feed::feed::ingest(&h.data, events, "user", "feed", &[], &NoComponents).unwrap();
}

fn analyze(h: &Home, id: &str, review: &str) -> (Option<i32>, String) {
    run(h, &["work", "feed", "analyze", id, "--json", review])
}

#[test]
fn analyze_removes_only_the_reviewed_event_from_pending() {
    let h = home("2026-12-01T13:00:00", true);
    let _env = enter(&h);
    let events: Vec<Value> = [12, 11, 10]
        .iter()
        .map(|hour| {
            json!({"id": format!("sample-{hour}"), "source": "chat",
                "at": format!("2026-12-01T{hour}:00:00Z"), "title": "Queue fixture"})
        })
        .collect();
    ingest(&h, &events);
    let row = json!({"summary": "Review the sample", "project": "sample", "needs_user": true});
    assert_eq!(analyze(&h, "sample-11", &row.to_string()).0, Some(0));
    assert_ne!(analyze(&h, "sample-10", "[]").0, Some(0));
    let (code, pending) = run_env(
        &h,
        &["work", "feed", "pending"],
        &[("CAREERBREW_NATIVE_STDOUT_TTY", "1")],
    );
    assert_eq!(code, Some(0));
    assert!(!pending.contains("sample-11"), "{pending}");
    let at = |id| pending.find(id).unwrap_or_else(|| panic!("{pending}"));
    assert!(at("sample-10") < at("sample-12"), "{pending}");
}

#[test]
fn a_review_survives_ingest_and_retriage_and_stays_encrypted() {
    let h = home("2026-12-01T13:00:00", false);
    let _env = enter(&h);
    careerbrew_vault::backup::load_key(&h.data, &h.key, true).unwrap();
    let event = json!({"id": "sample-1", "source": "chat", "at": "2026-12-01T11:00:00Z", "title": "Sample event"});
    ingest(&h, std::slice::from_ref(&event));
    let review = json!({"summary": "REVIEWCANARY check the sample", "project": "sample", "needs_user": true});
    let (code, out) = analyze(&h, "sample-1", &review.to_string());
    assert_eq!(code, Some(0), "{out}");
    let mut renamed = event.clone();
    renamed["title"] = json!("Renamed sample event");
    ingest(&h, &[renamed]);
    careerbrew_feed::feed::retriage(&h.data).unwrap();
    let rows = careerbrew_feed::feed::load(&h.data).unwrap();
    assert_eq!(rows[0]["title"], "Renamed sample event");
    assert_eq!(rows[0]["agent_analysis"], review);
    let asks = careerbrew_feed::feed::open_asks(&h.data, None, false).unwrap();
    assert_eq!(asks.len(), 1);
    assert_eq!(asks[0]["title"], review["summary"]);
    let stored = fs::read(careerbrew_feed::feed::events_path(&h.data)).unwrap();
    assert!(!stored.windows(12).any(|part| part == b"REVIEWCANARY"));
    let mut quiet = review.clone();
    quiet["needs_user"] = json!(false);
    assert_eq!(analyze(&h, "sample-1", &quiet.to_string()).0, Some(0));
    assert_eq!(ok(&h, &["work", "feed", "pending"]), "0 pending event(s)\n");
    let asks = careerbrew_feed::feed::open_asks(&h.data, None, false).unwrap();
    assert_eq!(asks, Vec::<Value>::new());
}

#[test]
fn a_stored_review_decides_the_open_asks_before_the_triage() {
    let h = home("2026-12-01T13:00:00", true);
    let _env = enter(&h);
    let row = |id: &str, triage: &str, needs_user: Option<bool>| {
        let mut row =
            json!({"id": id, "at": "2026-12-01T11:00:00Z", "title": id, "triage": triage});
        if let Some(needs_user) = needs_user {
            row["agent_analysis"] =
                json!({"summary": "Reviewed", "project": "sample", "needs_user": needs_user});
        }
        row
    };
    let rows = [
        row("act-quiet", "act", Some(false)),
        row("fyi-asked", "fyi", Some(true)),
        row("act-unread", "act", None),
    ];
    let asks = careerbrew_feed::feed::open_asks(&h.data, Some(&rows), false).unwrap();
    let shown: Vec<_> = asks
        .iter()
        .map(|ask| {
            (
                ask["id"].as_str().unwrap(),
                ask["title"].as_str().unwrap(),
                ask["project"].as_str(),
            )
        })
        .collect();
    assert_eq!(
        shown,
        [
            ("fyi-asked", "Reviewed", Some("sample")),
            ("act-unread", "act-unread", None)
        ]
    );
}

#[test]
fn review_validation_and_the_restricted_queue_are_content_free() {
    let h = home("2026-12-01T13:00:00", true);
    let _env = enter(&h);
    ingest(
        &h,
        &[json!({"id": "IDCANARY", "at": "2026-12-01T11:00:00Z", "title": "TITLECANARY"})],
    );
    assert_eq!(
        ok(&h, &["work", "feed", "pending"]).trim(),
        "1 pending event(s)"
    );
    let review = json!({"summary": "SUMMARYCANARY", "project": "", "needs_user": true});
    assert_eq!(analyze(&h, "IDCANARY", &review.to_string()).0, Some(0));
    let stored = get(&h, "work/feed/events.jsonl");
    let mut number = review.clone();
    number["needs_user"] = json!(1);
    let mut extra = review.clone();
    extra["extra"] = json!(true);
    let mut blank = review.clone();
    blank["summary"] = json!(" ");
    let mut long = review.clone();
    long["project"] = json!("x".repeat(121));
    for bad in [number, extra, blank, long, json!({})] {
        let (code, _) = analyze(&h, "IDCANARY", &bad.to_string());
        // 2 is a native refusal of the input; 64 hands it to Python's check.
        assert!(matches!(code, Some(2 | 64)), "{bad} {code:?}");
        assert_eq!(get(&h, "work/feed/events.jsonl"), stored, "{bad}");
    }
    assert_eq!(analyze(&h, "missing", &review.to_string()).0, Some(2));
    let rows = careerbrew_feed::feed::load(&h.data).unwrap();
    let reviews: Vec<&Value> = rows.iter().map(|row| &row["agent_analysis"]).collect();
    assert_eq!(reviews, [&review]);
}

#[test]
fn reversing_an_ask_mark_restores_only_the_target_ask() {
    let h = home("2026-12-01T13:00:00", true);
    let _env = enter(&h);
    let feed =
        |id: &str| json!({"id": id, "source": "chat", "at": "2026-12-01T11:00:00Z", "title": id});
    ingest(&h, &[feed("target"), feed("other")]);
    let review = json!({"summary": "Review this", "project": "sample", "needs_user": true});
    for id in ["target", "other"] {
        assert_eq!(analyze(&h, id, &review.to_string()).0, Some(0));
    }

    for (mark, expected) in [
        ("not-ask", false),
        ("ask", true),
        ("done", false),
        ("ask", true),
    ] {
        let row = careerbrew_feed::feed::mark_ask(&h.data, "target", mark).unwrap();
        let asks = careerbrew_feed::feed::open_asks(&h.data, None, false).unwrap();
        assert_eq!(
            asks.iter().any(|ask| ask["id"] == "target"),
            expected,
            "{mark}"
        );
        assert!(asks.iter().any(|ask| ask["id"] == "other"), "{mark}");
        assert_eq!(row.get("ask_marked_at").is_none(), expected, "{mark}");
    }
}

#[test]
fn saving_task_links_keeps_the_target_and_migrates_the_legacy_field() {
    use careerbrew_projects::priorities;

    let h = home("2026-12-01T13:00:00", true);
    let _env = enter(&h);
    put(
        &h,
        "work/tasks.yaml",
        "tasks:\n- id: t001\n  title: Earlier example\n  link: https://example.test/old\n",
    );
    let inputs: Vec<_> = ["Ticket = https://example.test/new?q=a=b", "not-a-url"]
        .into_iter()
        .map(String::from)
        .chain((1..=8).map(|index| format!("https://example.test/more/{index}")))
        .collect();
    let added = priorities::add(&h.data, "Sample task", 3, 3, json!(1.0), None, &inputs).unwrap();
    assert_eq!(added["id"], "t002");
    let saved = get(&h, "work/tasks.yaml");
    let saved = careerbrew_setup::value::yaml_read(&saved).unwrap();
    let earlier = &saved["tasks"][0];
    assert!(earlier.get("link").is_none());
    assert_eq!(
        earlier["links"],
        json!([{"label": "", "url": "https://example.test/old"}])
    );

    let links = saved["tasks"][1]["links"].as_array().unwrap();
    assert_eq!(links.len(), 8);
    assert_eq!(
        links[0],
        json!({"label": "Ticket", "url": "https://example.test/new?q=a=b"})
    );
    assert_eq!(links[1], json!({"label": "", "url": "not-a-url"}));
    assert!(!priorities::is_web(links[1]["url"].as_str().unwrap()));
    assert_eq!(links[7]["url"], "https://example.test/more/6");
}
