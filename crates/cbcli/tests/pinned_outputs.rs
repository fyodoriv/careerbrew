//! What commands and views write under a pinned clock, on bad numbers, and
//! with the free Pro data sample. Synthetic homes only (#1812).
// Named exception to clippy.toml: a test builds a fixed time from a literal (#2095).
#![allow(clippy::disallowed_methods)]

use careerbrew_vault::transfer::Context;
use careerbrew_web::http::Request;
use careerbrew_web::server::{Outcome, State};
use serde_json::{json, Value};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

const BIN: &str = env!("CARGO_BIN_EXE_careerbrew-native");

/// Held by each test that sets this process's environment: `cargo test` runs
/// the tests of one file at the same time.
static ENVIRONMENT: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn own_environment() -> std::sync::MutexGuard<'static, ()> {
    ENVIRONMENT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

struct Home {
    dir: tempfile::TempDir,
    data: PathBuf,
    now: String,
}

impl Home {
    fn new(now: &str, zone: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let home = Self {
            dir,
            data,
            now: now.to_owned(),
        };
        home.write(".plaintext", "");
        home.write("settings.yaml", &format!("timezone: {zone}\n"));
        // The owner of this temporary home, for owner-only commands.
        fs::write(home.dir.path().join(".data.careerbrew-test-owner"), "").unwrap();
        home
    }

    fn write(&self, name: &str, text: &str) {
        let path = self.data.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.data.join(name)).unwrap_or_default()
    }

    /// The exit code, then stdout and stderr together.
    fn run_in(&self, zone: &str, args: &[&str]) -> (i32, String) {
        self.run_env(zone, args, &[])
    }

    fn run_env(&self, zone: &str, args: &[&str], env: &[(&str, &str)]) -> (i32, String) {
        let out = Command::new(BIN)
            .args(args)
            .current_dir(repo())
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", self.dir.path())
            .env("CAREERBREW_HOME", &self.data)
            .env("CAREERBREW_KEY_FILE", self.dir.path().join("backup.key"))
            .env("CAREERBREW_EVENTS", "off")
            .env("CAREERBREW_NOW", &self.now)
            .env("CAREERBREW_TEST_OWNER", "1")
            .env("DO_NOT_TRACK", "1")
            .env("TZ", zone)
            .envs(env.iter().copied())
            .output()
            .unwrap();
        let text = [out.stdout, out.stderr].concat();
        (
            out.status.code().unwrap(),
            String::from_utf8_lossy(&text).into_owned(),
        )
    }

    fn run(&self, args: &[&str]) -> (i32, String) {
        self.run_in("UTC", args)
    }

    fn ok(&self, args: &[&str]) -> String {
        let (code, text) = self.run(args);
        assert_eq!(code, 0, "{args:?}: {text}");
        text
    }
}

/// Every file below `dir`, as text.
fn texts(dir: &Path) -> String {
    let mut out = String::new();
    for entry in fs::read_dir(dir).into_iter().flatten() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            out.push_str(&texts(&path));
        } else {
            out.push_str(&String::from_utf8_lossy(&fs::read(path).unwrap()));
        }
    }
    out
}

/// 09:00 at UTC-4 is 13:00 in the stamps stored in UTC.
#[test]
fn saved_records_and_reports_carry_the_pinned_time() {
    let home = Home::new("2026-01-05T09:00:00", "Etc/GMT+4");
    let cases: [(&[&str], &str, &str); 8] = [
        (
            &["work", "task", "Fix the synthetic test"],
            "work/tasks.yaml",
            "2026-01-05T09:00",
        ),
        (
            &["work", "done", "t001", "0.5"],
            "metrics.jsonl",
            "2026-01-05T09:00",
        ),
        (
            &["work", "note", "shipped the synthetic export"],
            "work/evidence.jsonl",
            "2026-01-05T09:00",
        ),
        (
            &["approvals", "request", "Send the synthetic update"],
            "approvals.json",
            "2026-01-05T13:00",
        ),
        (
            &["jobs", "log", "Northwind", "practice", "applied"],
            "jobs/applications.jsonl",
            "2026-01-05T13:00",
        ),
        (
            &["prep", "check", "Amazon"],
            "prep/amazon.json",
            "2026-01-05T13:00",
        ),
        (
            &["exercises", "sync", "contains-duplicate"],
            "tutor/synced-solved.json",
            "2026-01-05T13:00",
        ),
        (
            &[
                "prep",
                "story",
                "Led the review",
                "--competencies",
                "leadership",
            ],
            "prep/stories.yaml",
            "added: '2026-01-05'",
        ),
    ];
    let mut wrong = Vec::new();
    for (args, file, stamp) in cases {
        let (code, out) = home.run(args);
        let saved = home.read(file);
        if code != 0 || !saved.contains(stamp) {
            wrong.push(format!("{args:?}: {code} {out} {saved}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    let tasks = home.read("work/tasks.yaml");
    for field in ["added_at", "done_at"] {
        assert!(
            tasks.lines().any(|line| {
                line.trim_start()
                    .strip_prefix(field)
                    .is_some_and(|value| value.contains("2026-01-05T09:00"))
            }),
            "{field}: {tasks}"
        );
    }
    // A review of this home with records, and its HTML page.
    home.ok(&["review", "--html"]);
    let saved = home.read("review.jsonl");
    assert!(saved.contains("2026-01-05T09:00"), "{saved}");
    let page = home.read("out/dashboard.html");
    assert!(page.contains("Generated 2026-01-05T13:00"), "{page}");

    // With no `timezone` setting a goal edit takes the machine's zone.
    let home = Home::new("2026-01-05T09:00:00", "Etc/GMT+4");
    home.write("settings.yaml", "");
    let (code, out) = home.run_in("Etc/GMT+4", &["goals", "set", "Learn hashing"]);
    assert_eq!(code, 0, "{out}");
    let saved = home.read("goals.yaml");
    assert!(saved.contains("2026-01-05T13:00"), "{saved}");
}

#[test]
fn a_pinned_card_review_is_saved_and_counted_today() {
    let home = Home::new("2026-01-05T09:00:00", "Etc/GMT+4");
    home.ok(&["cards", "grade", "kb-182800cfcc4c", "good"]);
    let saved: Value = serde_json::from_str(home.read("tutor/card-reviews.jsonl").trim()).unwrap();
    assert!(
        saved["at"]
            .as_str()
            .unwrap()
            .starts_with("2026-01-05T13:00"),
        "{saved}"
    );
    let stats = home.ok(&["cards", "stats"]);
    assert!(stats.contains("reviewed today 1 "), "{stats}");
}

#[test]
fn a_sync_bundle_keeps_the_pinned_utc_stamp() {
    let home = Home::new("2026-01-05T09:00:00", "Etc/GMT+4");
    home.ok(&["pair", "init"]);
    let bundle = home.dir.path().join("bundle.cbs");
    home.ok(&["sync", "export", bundle.to_str().unwrap()]);
    let token = fs::read(bundle).unwrap();
    let key = fs::read_to_string(home.dir.path().join(".config/careerbrew/pair.key")).unwrap();
    let bytes = [careerbrew_vault::MAGIC, token.as_slice()].concat();
    let plain = careerbrew_vault::open(Some(key.trim()), &bytes).unwrap();
    let saved: Value = serde_json::from_slice(&plain).unwrap();
    assert_eq!(saved["at"], "2026-01-05T13:00:00+00:00");
}

#[test]
fn mixed_legacy_ratios_leave_only_the_valid_calibration() {
    let home = Home::new("2026-10-19T09:00:00", "Etc/UTC");
    let samples = ["NaN", "Infinity", "0.0", "2.0"]
        .map(|value| {
            format!(
                "{{\"metric\":\"estimate_ratio\",\"value\":{value},\"at\":\"2026-10-18T10:00:00+00:00\"}}\n"
            )
        })
        .concat();
    home.write("metrics.jsonl", &samples);
    home.ok(&["work", "task", "Synthetic task"]);
    let plan = home.ok(&["day", "plan"]);
    assert!(plan.contains("estimates x2.0"), "{plan}");
    home.ok(&["review"]);
    let saved = home.read("review.jsonl");
    assert!(saved.contains("\"estimate_ratio\": 2.0"), "{saved}");
}

#[test]
fn the_removal_of_an_unknown_company_creates_no_prep_mark() {
    let home = Home::new("2026-10-19T09:00:00", "Etc/UTC");
    home.ok(&["changes"]);
    let path = "changes/snapshot.json";
    let mut snapshot: Value = serde_json::from_str(&home.read(path)).unwrap();
    snapshot["companies"]["synthetic-former-company"] = json!("old");
    home.write(path, &snapshot.to_string());
    let output = home.ok(&["changes"]);
    assert!(output.contains("synthetic-former-company"), "{output}");
    assert!(!home.data.join("prep/stale.json").exists());
}

/// A record that a command writes, or the line it prints, has the pinned time.
/// 09:00 at UTC-4 is 13:00 in a stamp stored in UTC.
#[test]
fn every_later_record_has_the_pinned_time() {
    let mut home = Home::new("2026-01-05T09:00:00", "Etc/GMT+4");
    let added = home.ok(&["cards", "add", "Synthetic question?", "Synthetic answer"]);
    let card = added.split_whitespace().nth(2).unwrap().to_owned();
    home.ok(&["approvals", "request", "Send the synthetic update"]);
    let approval = regex::Regex::new(r#""id":\s*"([^"]+)""#)
        .unwrap()
        .captures(&home.read("approvals.json"))
        .unwrap()[1]
        .to_owned();
    home.ok(&["work", "task", "Write the synthetic design"]);
    home.ok(&["goals", "set", "Learn hashing", "--kind", "learn"]);
    let fixtures = repo().join("tests/fixtures/http");
    let fixtures = [("CAREERBREW_HTTP_FIXTURES", fixtures.to_str().unwrap())];
    let sample = repo().join("knowledge/research/pro-data-sample");
    // The command, the file or folder it writes, and the text there.
    let cases: [(&[&str], &str, &str); 10] = [
        (
            &["approvals", "decide", &approval, "approved"],
            "approvals.json",
            "\"decided_at\": \"2026-01-05T13:00",
        ),
        (
            &["goals", "set", "Promotion case", "--kind", "promotion"],
            "goals.yaml",
            "replaced_at: '2026-01-05T13:00",
        ),
        (
            &["work", "done", "t001", "1"],
            "work/tasks.yaml",
            "done_at: '2026-01-05T09:00",
        ),
        (
            &["teach", "feedback", "The hint came too late."],
            "teach",
            "2026-01-05T13:00",
        ),
        (
            &["cards", "grade", &card, "good"],
            "tutor",
            "2026-01-05T13:00",
        ),
        (
            &[
                "drill",
                "answer",
                "arrays-two-pointers-1",
                "--met",
                "clarify",
            ],
            "tutor",
            "2026-01-05T13:00",
        ),
        (
            &["exercises", "sync", "--", "two-sum"],
            "tutor/synced-solved.json",
            "2026-01-05T13:00",
        ),
        (
            &["plugin", "add", sample.to_str().unwrap()],
            "plugins.lock.json",
            "\"first_installed_at\": \"2026-01-05T13:00",
        ),
        (
            &[
                "research",
                "page",
                "https://careers.example.com/interview-process",
            ],
            "research",
            "2026-01-05T13:00",
        ),
        (
            &["config", "set", "metrics_share", "true"],
            "settings.yaml",
            "metrics_share",
        ),
    ];
    let mut wrong = Vec::new();
    for (args, file, stamp) in cases {
        let (code, out) = home.run_env("UTC", args, &fixtures);
        let path = home.data.join(file);
        let saved = if path.is_dir() {
            texts(&path)
        } else {
            home.read(file)
        };
        if code != 0 || !saved.contains(stamp) {
            wrong.push(format!("{args:?}: {code} {out} {saved}"));
        }
    }
    let goals: Value = careerbrew_setup::value::yaml_read(&home.read("goals.yaml")).unwrap();
    let replacement = goals["queue"]
        .as_array()
        .unwrap()
        .iter()
        .find(|goal| goal["title"] == "Promotion case")
        .unwrap_or_else(|| panic!("{goals}"));
    assert_eq!(replacement["set_at"], "2026-01-05T13:00:00+00:00");
    // The card grade above wrote under `tutor` too, so read the attempt's row.
    let attempts = home.read("tutor/attempts.jsonl");
    let attempted = attempts.lines().any(|line| {
        let row: Value = serde_json::from_str(line).unwrap();
        let at = row["at"].as_str().unwrap_or_default();
        row["item"] == "arrays-two-pointers-1" && at.starts_with("2026-01-05T13:00")
    });
    if !attempted {
        wrong.push(format!("drill attempt: {attempts}"));
    }
    let lock = home.read("plugins.lock.json");
    if !lock.contains("\"installed_at\": \"2026-01-05T13:00") {
        wrong.push(format!("plugin installed_at: {lock}"));
    }
    for (args, line) in [
        (&["cards", "stats"][..], "reviewed today 1"),
        (&["metrics", "weekly"], "weekly-2026-W02"),
    ] {
        let (code, out) = home.run(args);
        if code != 0 || !out.contains(line) {
            wrong.push(format!("{args:?}: {code} {out}"));
        }
    }
    // A lesson that did not stick is a mistake. A home with no cards of its
    // own reaches one: a card before it is rated, another step is skipped.
    let fresh = Home::new("2026-01-05T09:00:00", "Etc/GMT+4");
    fresh.ok(&[
        "goals",
        "set",
        "AI engineering",
        "--kind",
        "learn",
        "--topics",
        "ai engineering",
        "--minutes",
        "600",
    ]);
    let mut kinds = Vec::new();
    for _ in 0..30 {
        let step: Value = serde_json::from_str(&fresh.ok(&["teach", "next", "--json"])).unwrap();
        let id = step["id"].as_str().unwrap_or_default();
        let kind = step["kind"].as_str().unwrap_or_default().to_owned();
        let answer: &[&str] = match kind.as_str() {
            "lesson" => &["--confirm", "not-yet"],
            "card" => &["--rating", "good"],
            _ => &["--skip"],
        };
        let mut args = vec!["teach", "complete", id, "--seconds", "5"];
        args.extend(answer);
        fresh.ok(&args);
        let done = kind == "lesson";
        kinds.push(kind);
        if done {
            break;
        }
    }
    let saved = fresh.read("tutor/mistakes.jsonl");
    if !saved.contains("2026-01-05T13:00") {
        wrong.push(format!("mistake: {kinds:?} {saved}"));
    }
    // The bundle is sealed with the pairing key.
    home.ok(&["pair", "init"]);
    let bundle = home.dir.path().join("bundle.enc");
    home.ok(&["sync", "export", bundle.to_str().unwrap()]);
    let key = fs::read_to_string(home.dir.path().join(".config/careerbrew/pair.key")).unwrap();
    let sealed = fs::read(&bundle).unwrap();
    let plain = careerbrew_vault::backup::decrypt_archive(&sealed, key.trim()).unwrap();
    let plain = String::from_utf8(plain).unwrap();
    let exported: Value = serde_json::from_str(&plain).unwrap();
    let at = exported["at"].as_str().unwrap_or_default();
    if !at.starts_with("2026-01-05T13:00") {
        wrong.push(format!("sync export: {plain}"));
    }
    // A stamp at 20:00 at UTC-4 is the next day in UTC.
    home.now = "2026-01-05T20:00:00".to_owned();
    home.ok(&["teach", "feedback", "Late synthetic note."]);
    let saved = texts(&home.data.join("teach"));
    if !saved.contains("2026-01-06T00:00:00") {
        wrong.push(format!("late: {saved}"));
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The promotion case halves evidence 12 months after the pinned day, not the
/// wall clock's. Review counts from the pinned day: a note made now is 0 days
/// old, today's plan is not the last workday's, and a task done today was a
/// followed suggestion.
#[test]
fn review_and_the_promotion_case_count_from_the_pinned_time() {
    let mut home = Home::new("2025-02-01T09:00:00", "Etc/GMT+4");
    home.ok(&[
        "work",
        "note",
        "Mentored a new hire",
        "--tags",
        "leadership",
    ]);
    let page = |home: &mut Home, now: &str| {
        home.now = now.to_owned();
        home.ok(&["work", "promo", "--level", "senior"]);
        home.read("out/promo-generic-swe-senior.html")
    };
    let leadership = "Leadership and mentoring</td><td>";
    for (now, share) in [
        ("2026-01-05T09:00:00", "50%"),
        ("2026-03-02T09:00:00", "25%"),
    ] {
        let page = page(&mut home, now);
        assert!(
            page.contains(&format!("{leadership}{share}")),
            "{now}: {page}"
        );
    }

    let home = Home::new("2026-01-05T09:00:00", "Etc/GMT+4");
    home.ok(&["work", "note", "shipped order export", "--tags", "delivery"]);
    home.write(
        "day/plan-2026-01-05.json",
        r#"{"day": "2026-01-05", "schedule": [{"task": "t001"}]}"#,
    );
    home.ok(&["review"]);
    let saved = home.read("review.jsonl");
    for value in [
        "\"evidence_freshness_days\": 0.0",
        "\"plan_done_rate\": null",
    ] {
        assert!(saved.contains(value), "{value}: {saved}");
    }
    fs::remove_file(home.data.join("day/plan-2026-01-05.json")).unwrap();
    home.ok(&[
        "work",
        "task",
        "Write the queue design doc",
        "--impact",
        "5",
        "--urgency",
        "5",
    ]);
    let next = home.ok(&["day", "next"]);
    home.ok(&["work", "done", "t001", "1.5"]);
    home.ok(&["review"]);
    let saved = home.read("review.jsonl");
    let last = saved.lines().last().unwrap();
    assert!(
        last.contains("\"suggestion_follow_rate\": 1.0"),
        "{next}: {last}"
    );
}

/// A company change since the saved snapshot makes a pivot result on the
/// pinned day and marks interview prep stale.
#[test]
fn a_noted_company_change_is_dated_at_the_pinned_time() {
    let mut home = Home::new("2026-01-05T09:00:00", "Etc/GMT+4");
    let checkout = repo();
    // A cycle runs natively in a home with the example settings.
    for name in [
        "day/calendars.yaml",
        "mail.yaml",
        "profile.yaml",
        "sensitive-terms.txt",
        "settings.yaml",
        "work/sources.yaml",
    ] {
        let example = checkout.join("profile/examples").join(name);
        home.write(name, &fs::read_to_string(example).unwrap());
    }
    home.write("day/watch.json", r#"{"state":"off"}"#);
    let watch = |home: &Home| {
        let env = [
            ("CAREERBREW_NATIVE_REPO", checkout.to_str().unwrap()),
            ("CAREERBREW_NOTIFY", "off"),
        ];
        let (code, out) = home.run_env("UTC", &["day", "watch", "once"], &env);
        assert_eq!(code, 0, "{out}");
        out
    };
    watch(&home);
    let mut snapshot: Value = serde_json::from_str(&home.read("changes/snapshot.json")).unwrap();
    let companies = snapshot["companies"].as_object_mut().unwrap();
    let id = companies.keys().next().unwrap().clone();
    companies.insert(id, json!("0000000000000000"));
    snapshot["pages"] = json!({"synthetic-source": "previous-hash"});
    home.write("changes/snapshot.json", &snapshot.to_string());
    // The watcher reads the company data again an hour of real time later, so
    // the record of its last read goes.
    fs::remove_file(home.data.join("day/cursors.json")).unwrap();
    home.now = "2026-01-05T11:00:00+00:00".to_owned();
    let out = watch(&home);
    let saved: Value = serde_json::from_str(&home.read("changes/snapshot.json")).unwrap();
    assert_eq!(saved["pages"], snapshot["pages"]);
    let results = home.read("day/2026-01-05.jsonl");
    let pivot = results
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .find(|row| {
            row["id"]
                .as_str()
                .is_some_and(|id| id.starts_with("pivot:company:"))
        })
        .unwrap_or_else(|| panic!("missing company pivot: {out} {results}"));
    assert_eq!(pivot["at"], "2026-01-05T11:00:00+00:00", "{pivot}");
    let stale = home.read("prep/stale.json");
    assert!(!stale.is_empty(), "changed company has no stale prep mark");
    let marks: Value = serde_json::from_str(&stale).unwrap();
    let marks = marks.as_object().unwrap();
    assert_eq!(marks.len(), 1);
    let mark = marks.values().next().unwrap();
    assert_eq!(mark["reason"], "company changed");
    assert_eq!(mark["at"], "2026-01-05");
}

/// A GitHub fetch asks for the days before the pinned day.
#[test]
fn a_connector_window_counts_back_from_the_pinned_time() {
    use std::io::{BufRead, BufReader, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (seen, requests) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
            let _ = seen.send(lines.next().unwrap().unwrap());
            for line in lines.by_ref() {
                if line.unwrap().is_empty() {
                    break;
                }
            }
            let body = r#"{"items": [], "value": []}"#;
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    let home = Home::new("2026-01-05T09:00:00", "Etc/GMT+4");
    home.write(
        "work/connectors.yaml",
        &format!("connectors:\n- {{kind: github, api: '{base}', token: 'env:SYNTH_TOKEN', user: synth-user, days: 7}}\n- {{kind: outlook, api: '{base}', token: 'env:SYNTH_TOKEN', days: 7}}\n"),
    );
    let (code, out) = home.run_env("UTC", &["work", "collect"], &[("SYNTH_TOKEN", "synthetic")]);
    let request = requests.try_iter().collect::<Vec<_>>().join("\n");
    assert!(
        request.contains("created%3A%3E%3D2025-12-29"),
        "{code} {out} {request}"
    );
    assert!(
        request.lines().any(|line| line.contains(
            "/me/calendarView?startDateTime=2025-12-29T13:00:00Z&endDateTime=2026-01-05T13:00:00Z"
        )),
        "{code} {out} {request}"
    );
    home.write(
        "mail.yaml",
        &format!("accounts:\n- {{kind: graph, api: '{base}', token: 'env:SYNTH_TOKEN'}}\n"),
    );
    let (code, out) = home.run_env(
        "UTC",
        &["mail", "scan", "--days", "1"],
        &[
            ("SYNTH_TOKEN", "synthetic"),
            ("CAREERBREW_NATIVE_PYTHON", "/nonexistent/python"),
        ],
    );
    assert_eq!(code, 0, "{out}");
    let requests = requests.try_iter().collect::<Vec<_>>();
    assert!(
        requests.iter().any(
            |request| request.contains("/me/mailFolders/inbox/messages?")
                && request.contains("receivedDateTime%20ge%202026-01-04T13:00:00Z")
        ),
        "{out} {requests:?}"
    );
}

/// At 20:00 at UTC-4 the UTC date is already the next day.
#[test]
fn a_late_step_counts_today_in_any_machine_zone() {
    let mut home = Home::new("2026-01-03T20:00", "Etc/GMT+4");
    home.write(
        "goals.yaml",
        "queue:\n- {id: g, kind: custom, title: Practice, minutes_per_day: 2}\n",
    );
    let added = home.ok(&["cards", "add", "Synthetic question?", "Synthetic answer"]);
    let card = added.split_whitespace().nth(2).unwrap();
    home.ok(&["cards", "grade", card, "again"]);
    home.now = "2026-01-05T20:00".to_owned();
    let next: Value = serde_json::from_str(&home.ok(&["teach", "next", "--json"])).unwrap();
    assert_eq!(next["kind"], "card", "{next}");
    let id = next["id"].as_str().unwrap();
    home.ok(&[
        "teach",
        "complete",
        id,
        "--rating",
        "good",
        "--seconds",
        "120",
        "--json",
    ]);
    let saved = home.read("teach/steps.jsonl");
    let row: Value = serde_json::from_str(saved.lines().last().unwrap()).unwrap();
    assert_eq!(row["at"], "2026-01-06T00:00:00+00:00", "{row}");
    // The step timer runs on the wall clock, so a slow command adds a second.
    let seconds = row["seconds"].as_i64().unwrap();
    assert!((120..180).contains(&seconds), "{row}");
    for zone in [
        "Etc/GMT+4",
        "Europe/Berlin",
        "Australia/Sydney",
        "Pacific/Kiritimati",
    ] {
        let (code, out) = home.run_in(zone, &["teach", "next", "--json"]);
        assert_eq!(code, 0, "{zone}: {out}");
        let step: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(step["kind"], "done", "{zone}: {step}");
        let today = &step["summary"];
        assert_eq!(
            (&today["steps"], &today["minutes"]),
            (&json!(1), &json!(2)),
            "{zone}"
        );
    }
}

#[test]
fn project_checks_stamp_utc_go_stale_by_age_and_sort_stale_first() {
    let mut home = Home::new("2026-10-01T09:00:00+00:00", "UTC");
    home.ok(&["work", "project", "add", "billing", "--stale-after", "1w"]);
    home.ok(&["work", "project", "source", "billing", "doc", "doc-42"]);
    home.ok(&["work", "project", "source", "billing", "tracker", "PROJ-1"]);
    home.ok(&["work", "project", "check", "billing"]);
    let saved = home.read("work/projects.yaml");
    assert!(
        saved.matches("2026-10-01T09:00:00+00:00").count() >= 2,
        "{saved}"
    );
    let line = |home: &Home, name: &str| {
        let list = home.ok(&["work", "project", "list"]);
        let found = list.lines().find(|line| line.starts_with(name));
        found.unwrap_or_else(|| panic!("{list}")).to_owned()
    };
    for (now, stale) in [
        ("2026-10-08T08:00:00+00:00", "stale 0"),
        ("2026-10-08T10:00:00+00:00", "stale 2"),
    ] {
        home.now = now.to_owned();
        assert!(line(&home, "billing").contains(stale), "{now}");
    }
    let (code, out) = home.run(&["work", "project", "check", "nope"]);
    assert_ne!(code, 0);
    assert!(out.contains("careerbrew work project add nope"), "{out}");
    for (name, source) in [("aa-fresh", "d1"), ("zz-old", "d2")] {
        home.ok(&["work", "project", "add", name]);
        home.ok(&["work", "project", "source", name, "doc", source]);
    }
    home.ok(&["work", "project", "check", "aa-fresh"]);
    let list = home.ok(&["work", "project", "list"]);
    assert!(
        list.find("zz-old").unwrap() < list.find("aa-fresh").unwrap(),
        "{list}"
    );
}

#[test]
fn hours_are_finite_and_an_unknown_task_names_a_real_command() {
    let home = Home::new("2026-10-19T09:00:00", "UTC");
    for bad in ["nan", "inf", "-inf", "1e-9", "1e6"] {
        let (code, out) = home.run(&["work", "task", "x", &format!("--hours={bad}")]);
        assert_eq!(code, 2, "{bad}: {out}");
        assert!(
            out.contains("hours must be a number from 0.05"),
            "{bad}: {out}"
        );
    }
    assert_eq!(home.read("work/tasks.yaml"), "");
    home.ok(&["work", "task", "ok", "--hours", "1"]);
    let saved = home.read("work/tasks.yaml");
    for bad in ["nan", "inf", "-inf", "1e-9", "1e6"] {
        let (code, out) = home.run(&["work", "done", "--", "t001", bad]);
        assert_eq!(code, 2, "{bad}: {out}");
        assert!(
            out.contains("hours must be a number from 0.05"),
            "{bad}: {out}"
        );
    }
    assert_eq!(home.read("work/tasks.yaml"), saved);
    assert_eq!(home.read("metrics.jsonl"), "");
    let (code, out) = home.run(&["work", "done", "t999", "1"]);
    assert_ne!(code, 0);
    assert!(
        out.contains("unknown task t999") && out.contains("work plan"),
        "{out}"
    );
    assert!(!out.contains("work tasks"), "{out}");

    // Saved estimates and ratios from before the check.
    let tasks: String = [".nan", ".inf", "-1", "abc", "null"]
        .iter()
        .enumerate()
        .map(|(n, hours)| format!("- {{id: t00{n}, title: legacy {n}, impact: 3, urgency: 3, estimate_h: {hours}, competencies: [], status: open}}\n"))
        .collect();
    home.write("work/tasks.yaml", &format!("tasks:\n{tasks}"));
    home.write(
        "metrics.jsonl",
        "{\"metric\": \"estimate_ratio\", \"value\": NaN, \"at\": \"2026-10-18T10:00:00+00:00\"}\n",
    );
    home.ok(&["work", "plan"]);
    // Both sides plan each such task with the usual hour and a ratio of 1.0.
    let out = home.ok(&["day", "plan"]);
    assert!(out.contains("estimates x1.0"), "{out}");
    let plan: Value = serde_json::from_str(&home.read("day/plan-2026-10-19.json")).unwrap();
    let schedule = plan["schedule"].as_array().unwrap();
    assert!(!schedule.is_empty(), "{plan}");
    assert!(
        schedule.iter().all(|block| {
            let (Some(start), Some(end)) = (block["start"].as_str(), block["end"].as_str()) else {
                return false;
            };
            start < end
        }),
        "{plan}"
    );
}

/// Views answer in process, so this is the one test that sets the environment.
#[test]
fn views_send_valid_json_and_label_tasks_by_title_and_project() {
    let home = Home::new("2026-10-19T09:00:00", "UTC");
    let mut tasks = "tasks:\n- {id: t001, title: write the design doc, impact: 4, urgency: 4, estimate_h: 1, competencies: [design], status: open, due: '2026-10-21'}\n".to_owned();
    for n in 2..=31 {
        tasks.push_str(&format!("- {{id: t{n:03}, title: big ticket {n}, impact: 2, urgency: 2, estimate_h: 6, competencies: [], status: open}}\n"));
    }
    home.write("work/tasks.yaml", &tasks);
    home.write(
        "work/projects.yaml",
        "projects:\n  checkout:\n    sources: []\n    tasks: [t001]\n",
    );
    home.write(
        "metrics.jsonl",
        "{\"metric\": \"estimate_ratio\", \"value\": NaN, \"at\": \"2026-10-18T10:00:00+00:00\"}\n",
    );
    let _environment = own_environment();
    std::env::set_var("HOME", home.dir.path());
    std::env::set_var("CAREERBREW_HOME", &home.data);
    std::env::set_var("CAREERBREW_KEY_FILE", home.dir.path().join("backup.key"));
    std::env::set_var("CAREERBREW_NOW", &home.now);
    std::env::set_var("CAREERBREW_EVENTS", "off");
    std::env::set_var("DO_NOT_TRACK", "1");
    let state = State::new(
        Context::from_env().unwrap(),
        4173,
        Some("synthetic".into()),
        home.dir.path().join("dist"),
    );
    let send = |method: &str, target: &str, body: &str| {
        let request = Request {
            method: method.into(),
            target: target.into(),
            headers: vec![
                ("Host".into(), "127.0.0.1:4173".into()),
                ("X-Careerbrew-Token".into(), "synthetic".into()),
                ("Content-Length".into(), body.len().to_string()),
            ],
            http09: false,
        };
        let Outcome::Answer(reply) = state.handle(&request, body.as_bytes()) else {
            panic!("{target} handed over");
        };
        let text = String::from_utf8(reply.body).unwrap();
        // `serde_json` refuses a bare NaN or Infinity.
        let value: Value = serde_json::from_str(&text).unwrap_or_else(|e| panic!("{e}: {text}"));
        (reply.status, value)
    };
    let get = |target: &str| {
        let (status, value) = send("GET", target, "");
        assert_eq!(status, 200, "{target}: {value}");
        value
    };
    let raw = regex::Regex::new(r"\bt\d{3}\b").unwrap();
    let plain = |v: &Value| !raw.is_match(v.as_str().unwrap());

    let focus = get("/api/focus");
    let horizons = focus["horizons"].as_array().unwrap();
    let items: Vec<_> = horizons
        .iter()
        .flat_map(|h| h["items"].as_array().unwrap())
        .collect();
    assert!(items.iter().all(|item| plain(&item["title"])), "{focus}");
    let mine: Vec<_> = items
        .iter()
        .filter(|item| item["ref"] == "t001" && item["title"] != items[0]["title"])
        .collect();
    assert!(
        !mine.is_empty() && mine.iter().all(|item| item["project"] == "checkout"),
        "{focus}"
    );

    let today = get("/api/today");
    let schedule = today["plan"]["schedule"].as_array().unwrap();
    let row = schedule.iter().find(|row| row["task"] == "t001").unwrap();
    assert_eq!(row["project"], "checkout");
    assert!(
        plain(today["next"].get("plain").unwrap_or(&today["next"]["text"])),
        "{today}"
    );
    let week = get("/api/week?days=3");
    let last = week["days"].as_array().unwrap().last().unwrap().clone();
    assert!(!last["unplaced"].as_array().unwrap().is_empty());
    assert!(
        last["unplaced_titles"]
            .as_array()
            .unwrap()
            .iter()
            .all(plain),
        "{last}"
    );
    let work = get("/api/work");
    let tasks = work["tasks"].as_array().unwrap();
    let task = tasks.iter().find(|task| task["id"] == "t001").unwrap();
    assert_eq!(task["project"], "checkout");
    assert_eq!(
        task["parts"]["due_days"], 2,
        "days left from the pinned day"
    );

    get("/api/review");
    let (status, answer) = send("POST", "/api/tasks/t999/done", r#"{"hours": 1}"#);
    assert_eq!(status, 404, "{answer}");
    assert!(
        !answer["error"].as_str().unwrap().contains("work tasks"),
        "{answer}"
    );
}

#[test]
fn time_saved_tells_measured_from_estimated_and_refuses_unknown_actions() {
    let home = Home::new("2026-10-26T09:00:00", "UTC");
    home.write(
        "logs/events.jsonl",
        "{\"ts\": \"2026-10-20T15:00:00Z\", \"event\": \"cli.run\", \"command\": \"work.standup\", \"saves\": \"standup\", \"status\": \"ok\", \"ms\": 60000}\n",
    );
    let saved = || {
        let value: Value =
            serde_json::from_str(&home.ok(&["metrics", "time-saved", "--json"])).unwrap();
        let week = &value["weeks"][0];
        assert_eq!(week["week"], "2026-W43", "{value}");
        (
            value["measured_baselines"].clone(),
            week["minutes_saved"].clone(),
        )
    };
    assert_eq!(saved(), (json!(0), json!(9.0)));
    home.ok(&["time", "baseline", "standup", "12"]);
    assert_eq!(saved(), (json!(1), json!(11.0)));
    // An unknown action is refused and nothing changes.
    let before = home.read("settings.yaml");
    let (code, out) = home.run(&["time", "baseline", "lunch", "5"]);
    assert_eq!(code, 2, "{out}");
    assert!(out.contains("invalid choice: 'lunch'"), "{out}");
    assert_eq!(home.read("settings.yaml"), before);

    // One baseline setting for each action, under the action's own id.
    let config = home.ok(&["config", "show"]);
    let keys: BTreeSet<_> = regex::Regex::new(r"time_baseline_(\w+)")
        .unwrap()
        .captures_iter(&config)
        .map(|c| c[1].to_owned())
        .collect();
    let actions = careerbrew_reports::time_saved::ACTIONS;
    assert_eq!(keys, actions.iter().map(|a| a.0.to_owned()).collect());
}

#[test]
fn the_pro_data_sample_loads_and_its_link_shows_only_when_set() {
    let home = Home::new("2026-10-19T09:00:00", "UTC");
    let sample = repo().join("knowledge/research/pro-data-sample");
    home.ok(&["plugin", "add", sample.to_str().unwrap()]);
    assert!(home.ok(&["plugin", "verify"]).contains("pro-data-sample"));
    let pages = || {
        home.ok(&[
            "work",
            "promo",
            "--ladder",
            "gitlab-backend",
            "--level",
            "staff",
        ]);
        home.ok(&["interview", "gitlab"]);
        (
            home.read("out/promo-gitlab-backend-staff.html"),
            home.read("out/interview-gitlab.md"),
        )
    };
    let (promo, guide) = pages();
    assert!(!promo.is_empty() && !guide.is_empty());
    assert!(!promo.contains("waitlist") && !guide.contains("waitlist"));
    for bad in [
        "javascript:alert(1)",
        "example.com/pro-data",
        "https://",
        "https://a b",
        "https://a\"b",
        "https://a<b>",
        "ftp://example.com",
    ] {
        let (code, out) = home.run(&["config", "set", "pro_data_url", bad]);
        assert!(code != 0 && out.contains("http"), "{bad}: {code} {out}");
    }
    assert!(!home.read("settings.yaml").contains("pro_data_url"));
    let link = "https://example.com/pro-data?from=careerbrew&x=1";
    home.ok(&["config", "set", "pro_data_url", link]);
    let (promo, guide) = pages();
    assert_eq!(promo.matches("<a ").count(), 1, "{promo}");
    assert!(promo.contains("href=\"https://example.com/pro-data?from=careerbrew&amp;x=1\""));
    assert_eq!(guide.matches(link).count(), 1, "{guide}");
    home.ok(&["config", "set", "pro_data_url", ""]);
    assert!(!pages().1.contains(link));
}

#[test]
fn the_pro_data_sample_has_dated_changelogs_and_known_sources() {
    let yaml = |path: PathBuf| -> Value {
        careerbrew_setup::value::yaml_read(&fs::read_to_string(path).unwrap()).unwrap()
    };
    let sample = repo().join("knowledge/research/pro-data-sample");
    let known = yaml(repo().join("knowledge/sources.yaml"))["sources"].clone();
    let date = regex::Regex::new(r"^\d{4}-\d{2}-\d{2}$").unwrap();
    for company in ["datadog", "gitlab", "stripe"] {
        let file = format!("knowledge/companies/{company}.yaml");
        let mut data = yaml(sample.join(&file));
        let log = data.as_object_mut().unwrap().remove("changelog").unwrap();
        let log = log.as_array().unwrap();
        assert!(!log.is_empty(), "{company}");
        for row in log {
            assert!(
                date.is_match(row["date"].as_str().unwrap()),
                "{company}: {row}"
            );
            assert!(!row["text"].as_str().unwrap().is_empty(), "{company}");
        }
        let steps = data["loop"].as_array().unwrap();
        assert!(!steps.is_empty(), "{company}");
        let mut cited = data["sources"].as_array().cloned().unwrap_or_default();
        for step in steps {
            let sources = step["sources"].as_array().unwrap();
            assert!(!sources.is_empty(), "{company}");
            cited.extend(sources.clone());
        }
        for id in cited {
            assert!(known.get(id.as_str().unwrap()).is_some(), "{company}: {id}");
        }
        assert_eq!(
            data,
            yaml(repo().join(&file)),
            "{company}: copy the base loop again"
        );
    }
    let ladder = yaml(sample.join("ladders/gitlab-backend.yaml"));
    assert!(!ladder["changelog"].as_array().unwrap().is_empty());
}

#[test]
fn the_pro_data_sample_loads_through_the_plugin_path() {
    let home = Home::new("2026-10-19T09:00:00", "UTC");
    let sample = repo().join("knowledge/research/pro-data-sample");
    home.ok(&["plugin", "add", sample.to_str().unwrap()]);
    let _environment = own_environment();
    std::env::set_var("HOME", home.dir.path());
    std::env::set_var("CAREERBREW_HOME", &home.data);
    std::env::set_var("CAREERBREW_KEY_FILE", home.dir.path().join("backup.key"));
    let verified = careerbrew_setup::plugins::verify().unwrap();
    assert_eq!(verified, [("pro-data-sample".to_owned(), true)]);
    let ladders = careerbrew_career::promo::ladders().unwrap();
    let ladder = &ladders["gitlab-backend"];
    assert_eq!(ladder["origin"], "plugin:pro-data-sample");
    let levels = ["intermediate", "senior", "staff"];
    assert_eq!(ladder["levels"], json!(levels));
    for competency in ladder["competencies"].as_array().unwrap() {
        for key in ["expect", "descriptions"] {
            let named: BTreeSet<&str> = competency[key]
                .as_object()
                .unwrap()
                .keys()
                .map(String::as_str)
                .collect();
            assert_eq!(named, BTreeSet::from(levels), "{key}: {competency}");
        }
    }
    let at = chrono::DateTime::parse_from_rfc3339("2026-10-19T09:00:00+00:00").unwrap();
    let assessed = careerbrew_career::promo::assess("gitlab-backend", "staff", &at).unwrap();
    assert_eq!(assessed.level, "staff");
    let vault = Context::from_env().unwrap();
    let base = repo().join("knowledge");
    let companies = careerbrew_teacher::interview::companies(&vault, &base).unwrap();
    let changelog = careerbrew_vault::canon::Canon::Str("changelog".into());
    for name in ["datadog", "gitlab", "stripe"] {
        let company = careerbrew_teacher::interview::find_company(&companies, name)
            .flatten()
            .unwrap_or_else(|| panic!("no company {name}"));
        let entry = company.iter().find(|(key, _)| *key == changelog);
        assert!(
            matches!(entry, Some((_, careerbrew_vault::canon::Canon::List(rows))) if !rows.is_empty()),
            "{name}: the plugin's copy is the one read"
        );
    }
}

/// A mail scan searches from the days before the pinned day.
#[test]
fn a_mail_window_counts_back_from_the_pinned_time() {
    use std::io::{BufRead, BufReader, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (seen, searches) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let lines = BufReader::new(stream.try_clone().unwrap()).lines();
            let _ = stream.write_all(b"* OK synthetic IMAP ready\r\n");
            for line in lines.map_while(Result::ok) {
                let (tag, command) = line.split_once(' ').unwrap();
                let action = command.split(' ').next().unwrap().to_ascii_uppercase();
                let reply = match action.as_str() {
                    "CAPABILITY" => "* CAPABILITY IMAP4rev1\r\n",
                    "SEARCH" => {
                        let _ = seen.send(command.to_ascii_uppercase());
                        "* SEARCH\r\n"
                    }
                    _ => "",
                };
                let sent = write!(stream, "{reply}{tag} OK {action} complete\r\n");
                if sent.is_err() || action == "LOGOUT" {
                    break;
                }
            }
        }
    });
    let home = Home::new("2026-01-05T09:00:00", "Etc/GMT+4");
    home.write(
        "mail.yaml",
        &format!("accounts:\n- {{kind: imap, name: demo, host: 127.0.0.1, port: {port}, starttls: false, user: 'env:SYNTH_MAIL', password: 'env:SYNTH_MAIL'}}\n"),
    );
    let env = [
        ("SYNTH_MAIL", "synthetic"),
        ("CAREERBREW_NATIVE_PYTHON", "/nonexistent/python"),
    ];
    let (code, out) = home.run_env("UTC", &["mail", "scan"], &env);
    let asked = searches.try_iter().collect::<Vec<_>>().join("\n");
    assert!(asked.contains("SINCE 29-DEC-2025"), "{code} {out} {asked}");
}

/// A page change marks its company's prep stale with the pinned day.
#[test]
fn a_stale_prep_mark_has_the_pinned_day() {
    let home = Home::new("2026-01-05T09:00:00", "Etc/GMT+4");
    home.ok(&["changes"]);
    let path = "changes/snapshot.json";
    let mut snapshot: Value = serde_json::from_str(&home.read(path)).unwrap();
    // The fetch finds no source for this saved page.
    let amazon = fs::read_to_string(repo().join("knowledge/companies/amazon.yaml")).unwrap();
    let amazon: Value = careerbrew_setup::value::yaml_read(&amazon).unwrap();
    let id = amazon["remote_policy"]["sources"][0].as_str().unwrap();
    snapshot["pages"] = json!({id: "0000000000000000"});
    home.write(path, &snapshot.to_string());
    let output = home.ok(&["changes", "--fetch"]);
    assert!(output.contains("prep marked stale for Amazon"), "{output}");
    let marks: Value = serde_json::from_str(&home.read("prep/stale.json")).unwrap();
    assert_eq!(marks["amazon"]["at"], "2026-01-05", "{marks}");
}

/// A bound adapter receipt still uses the safe age when settings are oversized.
#[test]
fn live_status_uses_the_default_for_an_oversized_age_limit() {
    let mut home = Home::new("2026-01-05T09:00:00", "Etc/UTC");
    let source = json!({
        "name": "synthetic",
        "kind": "chat",
        "adapter": "connector",
        "connector": "synthetic",
        "required": true
    });
    home.write(
        "work/live-sources.yaml",
        &json!({"sources": [source]}).to_string(),
    );
    home.write(
        "settings.yaml",
        &format!("live_source_max_age_minutes: {}\n", i64::MAX),
    );
    let mut bound = careerbrew_live::live::check_source(&source, "synthetic source").unwrap();
    bound["origin"] = json!("user");
    bound["max_age_minutes"] = json!(i64::MAX);
    let identity = careerbrew_live::json_digest(&bound).unwrap();
    home.write(
        "work/live/state.json",
        &json!({
            "running": true,
            "checked_at": "2026-01-05T09:00:00+00:00",
            "validated": {
                "synthetic": {"identity": identity, "acquired_at": "2026-01-05T08:59:00+00:00"}
            }
        })
        .to_string(),
    );
    let out = home.ok(&["work", "live", "status"]);
    assert!(
        out.contains("source health: healthy; 1 of 1 required"),
        "{out}"
    );
    home.now = "2026-01-05T09:14:01".to_owned();
    let out = home.ok(&["work", "live", "status"]);
    assert!(
        out.contains("source health: stale; 0 of 1 required"),
        "{out}"
    );
}

/// A UTC pin with `+00:00` is the same moment as the plain pin in a UTC home,
/// so these writers serve both and save the same record (#2153).
#[test]
fn writers_serve_a_utc_offset_pin_as_the_plain_pin() {
    let saved = ["2026-01-05T09:00:00", "2026-01-05T09:00:00+00:00"].map(|now| {
        let home = Home::new(now, "UTC");
        let request = home.ok(&["approvals", "request", "T", "--detail", "D", "--by", "me"]);
        let id = request.split_whitespace().nth(1).unwrap();
        home.ok(&["goals", "set", "Learn hashing"]);
        home.ok(&["cards", "grade", "kb-182800cfcc4c", "good"]);
        [
            home.read("approvals.json").replace(id, "ID"),
            home.read("goals.yaml"),
            home.read("tutor/card-reviews.jsonl"),
        ]
    });
    assert!(saved[0].iter().all(|text| !text.is_empty()), "{saved:?}");
    assert_eq!(saved[0], saved[1]);
}
