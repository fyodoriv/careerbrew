// Named exception to clippy.toml: a test checks that a written stamp is strict RFC 3339 (#2095).
#![allow(clippy::disallowed_methods)]
//! Wrong-answer cases of `tests/unit` that only the Python suites held
//! (#1812, batch 3). One table test per behavior. Synthetic data only.

use careerbrew_day::{log_build, log_parts, pm_checks, pm_learn, pm_report, pm_text};
use careerbrew_projects::{project_priority, projects};
use chrono::{DateTime, Datelike, FixedOffset, NaiveDate};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    env, fs,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard},
};

struct Home {
    _dir: tempfile::TempDir,
    data: PathBuf,
    _env: MutexGuard<'static, ()>,
}

/// A fresh plain data root for library calls. The lock keeps `cargo test`
/// threads apart; nextest gives each test its own process.
fn home(now: &str, settings: &str) -> Home {
    static LOCK: Mutex<()> = Mutex::new(());
    let guard = LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().canonicalize().unwrap().join("data");
    fs::create_dir_all(&data).unwrap();
    env::set_var("HOME", dir.path());
    env::set_var(
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(&data),
    );
    env::set_var("CAREERBREW_KEY_FILE", dir.path().join("backup.key"));
    env::set_var("CAREERBREW_EVENTS", "off");
    env::set_var("CAREERBREW_ENCRYPT", "off");
    env::set_var("CAREERBREW_NOW", now);
    let out = Home {
        _dir: dir,
        data,
        _env: guard,
    };
    put(&out, ".plaintext", "");
    put(&out, "settings.yaml", settings);
    out
}

fn put(h: &Home, rel: &str, text: &str) {
    let path = h.data.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn weekday(day: NaiveDate) -> bool {
    day.weekday().num_days_from_monday() < 5
}

fn at(text: &str) -> DateTime<FixedOffset> {
    DateTime::parse_from_rfc3339(text).unwrap()
}

/// A day with these done `Shipped` and `Meetings` rows.
fn day(shipped: &[Value], meetings: &[Value], details: Value) -> Value {
    let titles = |rows: &[Value]| rows.iter().map(|r| r["title"].clone()).collect::<Vec<_>>();
    let mut details = details;
    details["done"] = json!({"Shipped": shipped, "Meetings": meetings});
    json!({"day": "2026-10-21", "tomorrow": "2026-10-22",
        "done": {"Shipped": titles(shipped), "Meetings": titles(meetings)},
        "planned": [], "blockers": [], "details": details})
}

fn lines(h: &Home, d: &Value, priority: &str) -> Vec<String> {
    let ranked = project_priority::entries_from(&json!(priority));
    pm_report::lines(&h.data, d, &ranked, &weekday, false).unwrap()
}

fn pr(title: &str, repo: &str, project: &str) -> Value {
    json!({"kind": "pr", "title": title, "repo": repo, "project": project})
}

fn meeting(title: &str, led: bool, recurring: bool) -> Value {
    json!({"kind": "meeting", "title": title, "project": "billing", "led": led, "recurring": recurring})
}

#[test]
fn the_calendar_marks_only_the_owners_meetings_as_led() {
    let event = |uid: &str, organizer: &str, more: &str| {
        format!("BEGIN:VEVENT\r\nUID:{uid}\r\nDTSTART:20261021T140000Z\r\nDTEND:20261021T150000Z\r\n{more}ORGANIZER:mailto:{organizer}\r\nSUMMARY:{uid}\r\nEND:VEVENT\r\n")
    };
    let ics = format!(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\n{}{}{}END:VCALENDAR\r\n",
        event("plan", "me@example.com", ""),
        event("sync", "me@example.com", "RRULE:FREQ=DAILY;COUNT=3\r\n"),
        event("review", "boss@example.com", ""),
    );
    use careerbrew_sources::calendar;
    let rows = calendar::parse_ics(
        &ics,
        NaiveDate::from_ymd_opt(2026, 10, 21).unwrap(),
        calendar::zone("Etc/UTC").unwrap(),
        &["me@example.com".into()],
    )
    .unwrap();
    let mut got = rows
        .iter()
        .map(|e| (e.title.as_str(), e.led, e.recurring))
        .collect::<Vec<_>>();
    got.sort_unstable();
    assert_eq!(
        got,
        [
            ("plan", true, false),
            ("review", false, false),
            ("sync", true, true)
        ]
    );
}

#[test]
fn the_pm_draft_names_led_work_and_ranks_small_work_and_reviews_last() {
    let h = home("2026-10-21T17:00:00+00:00", "timezone: Etc/UTC\n");
    let billing = "billing=acme/billing|*billing*";
    let led = day(
        &[],
        &[
            meeting("Billing planning with design and devs", true, false),
            meeting("Billing sync", true, true),
            meeting("Billing review by the boss", false, false),
        ],
        json!({}),
    );
    let line = &lines(&h, &led, billing)[0];
    assert!(
        line.starts_with("billing: led billing planning with design and devs"),
        "{line}"
    );
    assert!(
        line.contains("2 meetings") && !line.to_lowercase().contains("billing sync"),
        "{line}"
    );

    let standup = day(
        &[],
        &[meeting("Billing daily standup", true, false)],
        json!({}),
    );
    let line = &lines(&h, &standup, billing)[0];
    assert!(
        line.contains("1 meeting") && !line.contains("standup"),
        "{line}"
    );

    let signal = |kind: &str, channel: &str| {
        json!({"signals": [{"signal": kind, "channel": channel, "project": "billing",
            "url": "https://chat.example.com/p1"}]})
    };
    let shipped = [pr("Export invoices (#4)", "acme/billing", "billing")];
    let line = &lines(
        &h,
        &day(&shipped, &[], signal("launch", "billing-news")),
        billing,
    )[0];
    let head = "billing: launched ([announced in #billing-news](https://chat.example.com/p1)), export invoices";
    assert!(line.starts_with(head), "{line}");
    let got = lines(
        &h,
        &day(&[], &[], signal("check-in", "billing-initiative")),
        billing,
    );
    assert_eq!(
        got,
        ["billing: checked in on [#billing-initiative](https://chat.example.com/p1)."]
    );

    let small = [
        pr("ci: bump the lint action (#1)", "acme/billing", "billing"),
        pr("Close the ledger (#2)", "acme/billing", "billing"),
        pr(
            "chore: update config defaults (#3)",
            "acme/billing",
            "billing",
        ),
        pr("Export invoices (#5)", "acme/billing", "billing"),
    ];
    let line = &lines(&h, &day(&small, &[], json!({})), billing)[0];
    let head = "billing: close the ledger, export invoices, bump the lint action, and update config defaults (4 PRs";
    assert!(line.starts_with(head), "{line}");

    let next = json!({"planned": [{"title": "Review open PRs"}, {"title": "Migrate the ledger"}]});
    let body = lines(&h, &day(&[], &[], next), billing).join(" ");
    let place = |part: &str| body.find(part).unwrap_or_else(|| panic!("{body}"));
    assert!(
        place("migrate the ledger") < place("review open PRs"),
        "{body}"
    );
}

#[test]
fn a_kept_promise_keeps_its_chore_in_a_crowded_line() {
    let now = "2026-10-21T17:00:00";
    let url = "https://github.example.com/acme/billing/pull/9";
    let result = |i: usize, title: &str| {
        json!({"id":format!("pr:acme/billing#{i}"), "at":"2026-10-21T09:00",
            "kind":"pr", "title":title, "source":"evidence", "origin":"user"})
    };
    let mut shipped: Vec<_> = (1..9)
        .map(|i| result(i, &format!("Deliver billing feature {i}")))
        .collect();
    shipped.push(result(9, "chore: update build config"));
    for (closed, archived, suffix, visible) in [
        ("done", true, "", true),
        ("dropped", true, "", false),
        ("", false, "", false),
        ("done", true, "0", false),
    ] {
        let h = home(now, "timezone: Etc/UTC\nrun_pages: false\nproject_priority:\n- billing=acme/billing|*billing*\n");
        // Only the evidence record links the result ID to the promise URL.
        put(
            &h,
            "work/evidence.jsonl",
            &format!("{}\n", json!({"id":"pr:acme/billing#9","url":url})),
        );
        careerbrew_day::results::append(
            &h.data,
            &shipped,
            NaiveDate::from_ymd_opt(2026, 10, 21).unwrap(),
        )
        .unwrap();
        let archived = if archived {
            "    archived_at: '2026-10-21T10:00:00+00:00'\n"
        } else {
            ""
        };
        put(
            &h,
            "work/projects.yaml",
            &format!("projects:\n  update-build:\n    kind: promise\n{archived}    promise: {{closed: '{closed}'}}\n    sources: [{{kind: url, ref: '{url}{suffix}'}}]\n"),
        );
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
            .arg("__web-daylog")
            .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("CAREERBREW_LLM", "off")
            .env("HOME", h._dir.path())
            .env(
                "CAREERBREW_HOME",
                careerbrew_vault::test_home::marked(&h.data),
            )
            .env("CAREERBREW_KEY_FILE", h._dir.path().join("backup.key"))
            .env("CAREERBREW_NOW", now)
            .env("CAREERBREW_NATIVE_PYTHON", "off")
            .env("CAREERBREW_EVENTS", "off")
            .env("CAREERBREW_NOTIFY", "off")
            .env("DO_NOT_TRACK", "1")
            .env("TZ", "Etc/UTC")
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let view: Value = serde_json::from_slice(&output.stdout).unwrap();
        let details = view["log"]["details"]["done"]["Shipped"]
            .as_array()
            .unwrap();
        let chore = details
            .iter()
            .find(|r| r["title"] == "chore: update build config")
            .unwrap();
        assert_eq!(chore["url"], url);
        let got = view["pm"]["body"].as_str().unwrap();
        assert_eq!(got.lines().count(), 1, "{got}");
        assert_eq!(
            got.contains("update build config"),
            visible,
            "{closed}{suffix}: {got:?}"
        );
        assert!(got.contains("1 more"), "{got:?}");
    }
}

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

#[test]
fn the_saved_feed_row_holds_the_signal_and_never_the_message_text() {
    let h = home("2026-10-21T17:00:00+00:00", "timezone: Etc/UTC\n");
    let post = json!({"id": "slack:C1:6.0006", "source": "slack", "kind": "message",
        "at": "2026-10-21T15:00:00Z", "title": "You wrote in #billing-news", "actor": "me",
        "channel": "billing-news", "url": "https://chat.example.com/archives/C1/p0006",
        "thread": "slack:C1:6.0006", "text": "SECRET-CANARY-launch is now live"});
    careerbrew_feed::feed::ingest(&h.data, &[post], "user", "feed", &[], &NoComponents).unwrap();
    let rows = careerbrew_feed::feed::load(&h.data).unwrap();
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0]["signal"], "launch");
    assert!(!rows[0].to_string().contains("SECRET-CANARY"), "{rows:?}");
}

#[test]
fn only_the_owners_channel_posts_and_exact_meeting_notes_count() {
    let post = |changes: Value| {
        let mut row = json!({"id": "slack:C1:2", "thread": "slack:C1:2", "kind": "message",
            "actor": "me", "channel": "billing-news", "text": "Status: on track"});
        row.as_object_mut()
            .unwrap()
            .extend(changes.as_object().unwrap().clone());
        row
    };
    let live = "SECRET-CANARY-launch is now live";
    for (changes, want) in [
        (json!({"text": live}), "launch"),
        (json!({"thread": "slack:C1:1"}), "check-in"),
        (json!({}), ""),
        (json!({"text": live, "kind": "dm", "channel": ""}), ""),
        (json!({"text": live, "actor": "other"}), ""),
        (json!({"kind": "meeting-notes", "thread": "meeting:1"}), ""),
    ] {
        assert_eq!(
            careerbrew_feed::feed::signal(&post(changes.clone())),
            want,
            "{changes}"
        );
    }

    let event = |id: &str, signal: &str, thread: &str, more: Value| {
        let mut row = json!({"id": id, "signal": signal, "thread": thread, "actor": "me",
            "channel": "billing", "url": "u", "project": "billing", "at": "2026-10-21T15:00:00Z"});
        row.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        row
    };
    let events = [
        event("ask", "", "ask", json!({"actor": "other", "to_me": true})),
        event("reply", "check-in", "ask", json!({})),
        event("mine", "check-in", "other", json!({})),
        event("private", "launch", "p", json!({"personal": true})),
        event("theirs", "launch", "t", json!({"actor": "other"})),
    ];
    let day = NaiveDate::from_ymd_opt(2026, 10, 21).unwrap();
    let got = log_build::signals(&events, day, chrono_tz::Etc::UTC, &[]).unwrap();
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0]["signal"], "check-in");

    let rows =
        [json!({"id": "meeting:1", "kind": "meeting", "title": "Billing planning", "led": true})];
    let originals = BTreeMap::from([(
        "notes:1".to_owned(),
        json!({"original": {"goal": "Agree scope", "outcome": "Approved pilot"}}),
    )]);
    for (thread, personal, found) in [
        ("meeting:1", false, true),
        ("meeting:2", false, false),
        ("meeting:1", true, false),
    ] {
        let events = [
            json!({"id": "notes:1", "kind": "meeting-notes", "thread": thread, "personal": personal}),
        ];
        let got = log_parts::meeting_notes(&rows, &events, &originals, &[]).unwrap();
        let want = found.then_some("goal: Agree scope, outcome: Approved pilot");
        assert_eq!(
            got.get("meeting:1").map(String::as_str),
            want,
            "{thread} {personal}"
        );
    }
}

#[test]
fn pm_checks_need_facts_and_each_edited_line_gets_a_rule() {
    let row = json!({"kind": "pr", "title": "Build impact dashboard", "draft": true, "repo": "example/shop"});
    let shipped = [(
        "Shipped".to_owned(),
        vec!["Build impact dashboard".to_owned()],
    )];
    let found = |text: &str, rule: &str| {
        pm_checks::content_checks_for(text, &shipped, std::slice::from_ref(&row), &[])
            .iter()
            .any(|check| check.rule == rule)
    };
    for (text, broken) in [
        ("shop: Build impact dashboard.", true),
        ("shop: Build impact dashboard. In draft", false),
        ("shop: Shipped invoice export.", false),
        ("billing: Build impact dashboard.", false),
    ] {
        assert_eq!(found(text, "draft-state"), broken, "{text}");
    }
    for (title, text, broken) in [
        ("", "billing: all tickets closed, no action needed.", true),
        (
            "",
            "billing: fixed a crash that needed no user action.",
            false,
        ),
        (
            "Fixed recovery so no action is required from the owner",
            "billing: ",
            false,
        ),
        (
            "Fixed recovery: no action is required from the owner",
            "",
            false,
        ),
        (
            "fix: no action is required from the owner on restart",
            "",
            false,
        ),
        (
            "Status page: fixed recovery; no action required from the owner",
            "billing: ",
            false,
        ),
    ] {
        let text = format!("{text}{title}");
        let done = [("Other work".to_owned(), vec![title.to_owned()])];
        let got = pm_checks::content_checks_for(&text, &done, &[], &[]);
        assert_eq!(got.iter().any(|c| c.rule == "no-action"), broken, "{text}");
    }

    let h = home("2026-10-30T12:00:00+00:00", "timezone: Etc/UTC\n");
    let draft = lines(&h, &day(std::slice::from_ref(&row), &[], json!({})), "").join("\n");
    assert!(draft.contains("In draft"), "{draft}");
    let status = json!({"kind": "item", "title": "All tickets closed, no action needed"});
    for (title, kept_fragment) in [
        (
            "Fixed recovery so no action is required from the owner",
            "fixed recovery",
        ),
        (
            "Fixed recovery: no action is required from the owner",
            "no action",
        ),
        (
            "fix: no action is required from the owner on restart",
            "no action",
        ),
        (
            "Status page: fixed recovery; no action required from the owner",
            "fixed recovery",
        ),
    ] {
        let kept = json!({"kind": "item", "title": title});
        let draft = lines(&h, &day(&[status.clone(), kept], &[], json!({})), "").join("\n");
        assert!(
            !draft.to_lowercase().contains("no action needed"),
            "{draft}"
        );
        assert!(draft.to_lowercase().contains(kept_fragment), "{draft}");
    }

    let edit = |shown: &str, body: &str| {
        pm_learn::edit_rules(&[
            json!({"day": "2026-10-30", "draft": "Old raw line", "shown": shown, "body": body}),
        ])
    };
    let got = edit(
        "billing: Build dashboard.\nops: all closed, no action needed",
        "billing: Build dashboard. In draft\nhiring: Shared interview tool",
    );
    assert_eq!(got.len(), 2, "{got:?}");
    assert!(got.iter().all(|r| ["rule", "before", "after"]
        .iter()
        .all(|key| r[*key].as_str().is_some_and(|text| !text.is_empty()))));
    assert!(got
        .iter()
        .any(|r| r["rule"].as_str().unwrap().contains("draft")));
    assert!(edit("Owner's unchanged line", "Owner's unchanged line").is_empty());
    assert_eq!(pm_learn::MIN_TIMES, 2);
    let change = |shown: &str, body: &str| edit(shown, body)[0]["change"].clone();
    assert_eq!(change("a: keep\nb: remove", "a: keep"), "remove");
    assert_eq!(change("a: keep", "a: keep\nc: add"), "add");
    let shown = "billing: Fixed recovery so no action required from the owner";
    let got = edit(shown, &format!("{shown}; shared the runbook"));
    assert_eq!(got.len(), 1, "{got:?}");
    assert!(
        !got[0]["rule"].as_str().unwrap().contains("drop"),
        "{got:?}"
    );
}

const CUT: &str = "billing: next: reconcile amber invoices.";
const OTHER: &str = "Other: reviewed 4 PRs.";

/// One saved edit that removed `label`'s line.
fn cut_row(label: &str, day: &str, saved: Option<&str>) -> Value {
    let raw = format!("{CUT}\n{label}: reviewed 4 PRs.");
    let mut row = json!({"day": day, "draft": raw, "shown": raw, "body": CUT});
    if let Some(saved) = saved {
        row["saved"] = json!(saved);
    }
    row
}

/// `left_out` and the `Other` candidate for this history and saved text.
fn projected(h: &Home, label: &str, rows: &[Value], body: &str) -> (Vec<String>, Value) {
    let learned = pm_learn::rules(&h.data, Some(rows)).unwrap();
    let raw = [CUT.to_owned(), format!("{label}: reviewed 4 PRs.")];
    let (left_out, context) =
        pm_learn::cut_projection(&h.data, &raw, body, &learned, rows).unwrap();
    (left_out, context["candidates"][0].clone())
}

#[test]
fn a_cut_label_is_reported_absent_only_when_the_text_really_lacks_it() {
    let h = home("2026-11-02T15:00:00-05:00", "timezone: America/New_York\n");
    for (label, text, absent) in [
        ("Other", "", true),
        ("Other", OTHER, false),
        ("Other", "+ Other: reviewed 4 PRs.", false),
        ("Other", "- **Other**: reviewed 4 PRs.", false),
        ("Other", "• _Other_: reviewed 4 PRs.", false),
        ("Other", "oThEr: reviewed 4 PRs.", false),
        ("Other", "billing: reviewed 4 PRs.", true),
        ("Other", "Different: reviewed 4 PRs.", true),
        (
            "Other",
            "[Other](https://example.com): reviewed 4 PRs.",
            false,
        ),
        ("Other", "# Other: reviewed 4 PRs.", false),
        ("Other", "> Other: reviewed 4 PRs.", false),
        ("Other", "```text\nOther: reviewed 4 PRs.\n```", false),
        ("Other", "1. Other: reviewed 4 PRs.", false),
        ("Other", "an unlabelled nonblank paragraph", false),
        ("Équipe", "Équipe: reviewed 4 PRs.", false),
        ("Équipe", "ÉQUIPE: reviewed 4 PRs.", false),
        ("Équipe", "E\u{301}quipe: reviewed 4 PRs.", false),
    ] {
        let rows = ["2026-10-26", "2026-10-27", "2026-10-28"]
            .map(|day| cut_row(label, day, Some("2026-10-28T19:00:00+00:00")));
        let (left_out, candidate) = projected(&h, label, &rows, &format!("{CUT}\n{text}"));
        let want: &[&str] = if absent { &[label] } else { &[] };
        assert_eq!(left_out, want, "{text}");
        assert_eq!(candidate["label"], label, "{text}");
    }
}

#[test]
fn a_cut_is_dated_by_its_newest_saved_edit_after_the_reset() {
    let h = home("2026-11-04T15:00:00-05:00", "timezone: America/New_York\n");
    put(
        &h,
        pm_learn::RESETS,
        r#"{"other": "2026-11-01T14:00:00+00:00"}"#,
    );
    let mut unrelated = cut_row("Other", "2026-10-31", Some("2026-11-03T20:00:00+00:00"));
    unrelated["shown"] = json!(CUT);
    unrelated["body"] = json!(format!("{CUT} Additional unrelated detail."));
    let rows = [
        cut_row("Other", "2026-10-18", Some("2026-10-29T19:00:00+00:00")),
        cut_row("Other", "2026-10-20", Some("2026-11-01T20:00:00+00:00")),
        cut_row("Other", "2026-10-21", Some("2026-11-02T20:00:00+00:00")),
        unrelated,
    ];
    let (_, candidate) = projected(&h, "Other", &rows, CUT);
    assert_eq!(
        candidate["recorded_at"], "2026-11-02T20:00:00+00:00",
        "{candidate}"
    );
    assert_eq!(candidate["report_day"], "2026-10-21", "{candidate}");
    assert_eq!(candidate["date_basis"], "saved", "{candidate}");

    fs::remove_file(h.data.join(pm_learn::RESETS)).unwrap();
    for saved in [None, Some("not-a-time"), Some("2026-10-27T15:00:00")] {
        let rows = ["2026-10-26", "2026-10-27"].map(|day| cut_row("Other", day, saved));
        let (_, candidate) = projected(&h, "Other", &rows, CUT);
        assert_eq!(candidate["recorded_at"], Value::Null, "{saved:?}");
        assert_eq!(candidate["report_day"], "2026-10-27", "{saved:?}");
        assert_eq!(candidate["date_basis"], "report-day", "{saved:?}");
    }
    let rows = ["invalid-day", ""].map(|day| cut_row("Other", day, None));
    let (_, candidate) = projected(&h, "Other", &rows, CUT);
    assert_eq!(candidate["report_day"], Value::Null, "{candidate}");
    assert_eq!(candidate["date_basis"], "unavailable", "{candidate}");
}

/// Every file under `dir` with its bytes.
fn files(dir: &std::path::Path, out: &mut BTreeMap<PathBuf, Vec<u8>>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files(&path, out);
        } else {
            out.insert(path.clone(), fs::read(&path).unwrap());
        }
    }
}

#[test]
fn a_repeated_pm_report_changes_no_file() {
    let h = home("2026-11-02T15:00:00-05:00", "timezone: America/New_York\n");
    let history = ["2026-10-26", "2026-10-27", "2026-10-28"]
        .map(|day| format!("{}\n", cut_row("Other", day, None)));
    put(&h, pm_learn::HISTORY, &history.concat());
    put(
        &h,
        &pm_learn::sent_relative("2026-10-21"),
        "synthetic existing sent update\n",
    );
    put(
        &h,
        &pm_learn::receipt_relative("2026-10-21"),
        r#"{"id": "slack:C373:373.000001"}"#,
    );
    let settings = pm_report::Settings {
        title: "PM update",
        via: "email",
        to: "",
        slack_source: false,
        ladder: ("generic-swe", "senior"),
    };
    let d = day(
        &[pr("Export invoices", "acme/billing", "billing")],
        &[],
        json!({}),
    );
    let report = || pm_report::report(&h.data, &d, &settings, &[], &weekday).unwrap();
    let kept = || {
        let mut out = BTreeMap::new();
        files(&h.data, &mut out);
        out
    };
    let (first, before) = (report(), kept());
    let saved = fs::read_to_string(h.data.join(pm_learn::HISTORY)).unwrap();
    assert!(saved.contains("2026-10-26"), "{saved}");
    assert_eq!(report(), first);
    assert_eq!(kept(), before);
}

#[test]
fn the_update_has_one_line_per_project_in_priority_order() {
    let h = home("2026-10-21T16:00:00+00:00", "timezone: Etc/UTC\n");
    let mut shipped = Vec::new();
    for (repo, count) in [("agentbrew", 6), ("dotfiles", 5), ("minsky", 4)] {
        for n in 1..=count {
            let title = format!("feat: {repo} step {n} (#{n})");
            shipped.push(pr(&title, &format!("example-org/{repo}"), "tooling"));
        }
    }
    shipped.push(pr(
        "Backfill old invoices for PROJ-55 (#7)",
        "acme/billing",
        "billing",
    ));
    shipped
        .push(json!({"kind": "jira", "title": "PROJ-57: Close the ledger", "project": "billing"}));
    for n in 1..=25 {
        let title = format!("fix: careerbrew commit number {n}");
        shipped.push(json!({"kind": "commit", "title": title, "repo": "careerbrew"}));
    }
    shipped.push(pr("docs: fix the typo in setup (#2)", "acme/docs", ""));
    shipped.push(pr("Fix the footer (#3)", "someone/website", ""));
    let details = json!({
        "planned": [
            {"title": "PROJ-60 Write the queue design doc", "project": "billing"},
            {"title": "Ship the export", "project": "tooling"},
            {"title": "Update the setup guide"},
        ],
        "blockers": [{"title": "Ship the export", "due": "2026-10-14", "project": "tooling"}],
    });
    let d = day(&shipped, &[meeting("Billing sync", false, false)], details);
    let first = "billing=PROJ-*|acme/billing|*billing*";
    let second = "tooling=*/agentbrew|*/dotfiles|*/minsky";
    let got = lines(&h, &d, &format!("{first}, {second}"));
    let labels = |lines: &[String]| {
        lines
            .iter()
            .map(|l| l.split(':').next().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        labels(&got),
        [
            "billing",
            "tooling",
            "careerbrew",
            "docs",
            "website",
            "Other"
        ],
        "{got:?}"
    );
    for (line, part) in [
        (0, "backfill old invoices"),
        (0, "close the ledger"),
        (0, "1 meeting"),
        (0, "next: write the queue design doc"),
        (1, "agentbrew step 1, agentbrew step 2"),
        (
            1,
            "and 7 more (15 PRs in 3 repos (agentbrew, dotfiles, minsky))",
        ),
        (1, "overdue: ship the export (due 2026-10-14)"),
        (2, "and 17 more (25 commits)"),
        (4, "website: fix the footer (1 PR)."),
        (5, "update the setup guide"),
    ] {
        assert!(got[line].contains(part), "{part}: {got:?}");
    }
    assert_eq!(got[4], "website: fix the footer (1 PR).");
    let body = got.join("\n");
    assert!(!body.contains("next: ship the export"), "{body}");
    for gone in [
        "PROJ-",
        "#",
        "feat:",
        "fix:",
        "docs: docs",
        "score",
        "priority",
    ] {
        assert!(!body.contains(gone), "{gone}: {body}");
    }
    let turned = lines(&h, &d, &format!("{second}, {first}"));
    assert_eq!(labels(&turned)[..2], ["tooling", "billing"], "{turned:?}");
}

#[test]
fn titles_lose_ticket_ids_but_keep_standard_names() {
    let both = "billing=PROJ-*|acme/billing|*billing*, tooling=*/agentbrew|*/dotfiles";
    for (setting, title, want) in [
        (
            both,
            "fix(web): no sideways scrolling (closes #67) (#94)",
            "no sideways scrolling",
        ),
        (both, "[PROJ-1] Add export", "add export"),
        (both, "PROJ-57: Close the ledger", "close the ledger"),
        (both, "Ship PROJ-9 retries", "ship retries"),
        (both, "API docs (utf-8 only)", "API docs (utf-8 only)"),
        (
            both,
            "fix: decode UTF-8 file names",
            "decode UTF-8 file names",
        ),
        (
            both,
            "Parse ISO-8601 dates for PROJ-56 (#8)",
            "parse ISO-8601 dates",
        ),
        (
            "",
            "fix(web): no sideways scrolling (closes #67) (#94)",
            "no sideways scrolling",
        ),
        ("", "[PROJ-1] Add export", "add export"),
        ("", "PROJ-57: Close the ledger", "close the ledger"),
        (
            "",
            "Backfill old invoices for PROJ-55",
            "backfill old invoices",
        ),
        ("", "Ship PROJ-9 retries", "ship retries"),
        ("", "API docs (utf-8 only)", "API docs (utf-8 only)"),
        (
            "",
            "fix: decode UTF-8 names in PROJ-12",
            "decode UTF-8 names",
        ),
        (
            "billing=OPS-*",
            "fix: decode UTF-8 names in PROJ-12",
            "decode UTF-8 names in PROJ-12",
        ),
        ("billing=OPS-*", "OPS-3 Add retries", "add retries"),
        (
            "platform=api-*|*/platform",
            "PROJ-12: fix login; decode UTF-8",
            "fix login; decode UTF-8",
        ),
        (
            "web-2",
            "PROJ-12: fix login; decode UTF-8",
            "fix login; decode UTF-8",
        ),
        (
            "sre=SRE",
            "PROJ-12: fix login; decode UTF-8",
            "fix login; decode UTF-8",
        ),
        (
            "billing=*billing*",
            "PROJ-12: fix login; decode UTF-8",
            "fix login; decode UTF-8",
        ),
        (
            "billing=PROJ, ops=OPS-*|api-*",
            "OPS-3: retry UTF-8 reads for PROJ-12",
            "retry UTF-8 reads",
        ),
    ] {
        let ranked = project_priority::entries_from(&json!(setting));
        let ticket = pm_text::Ticket::new(&ranked, &[]);
        assert_eq!(
            pm_text::plain(title, 70, &ticket),
            want,
            "{setting}: {title}"
        );
    }
    let ranked = project_priority::entries_from(&json!("billing=OPS-*"));
    let ticket = pm_text::Ticket::new(&ranked, &["https://jira.example.com/browse/PROJ-12"]);
    assert_eq!(pm_text::plain("retry PROJ-12", 70, &ticket), "retry");
}

#[test]
fn a_review_count_of_zero_is_dropped_from_the_pm_line() {
    let h = home("2026-10-16T16:00:00+00:00", "timezone: Etc/UTC\n");
    let rows = [
        json!({"kind": "github", "title": "Reviewed 4 pull requests", "repo": ""}),
        json!({"kind": "github", "title": "Reviewed 0 pull requests", "repo": "o/quiet"}),
    ];
    let got = lines(&h, &day(&rows, &[], json!({})), "");
    assert_eq!(got, ["Other: reviewed 4 PRs."]);
}

#[test]
fn a_tracker_ticket_keeps_its_line_and_loses_its_number() {
    let h = home("2026-10-16T16:00:00+00:00", "timezone: Etc/UTC\n");
    let row = json!({"kind": "jira", "title": "PROJ-7: Restart the server", "repo": "",
        "url": "https://jira.example.com/browse/PROJ-7"});
    let got = lines(&h, &day(&[row], &[], json!({})), "billing=OPS-*");
    assert_eq!(got, ["PROJ: restart the server (1 ticket)."]);
}

#[test]
fn a_repo_glob_priority_still_strips_ticket_keys_from_the_line() {
    let h = home("2026-10-16T16:00:00+00:00", "timezone: Etc/UTC\n");
    let row =
        json!({"kind": "github", "title": "PROJ-12: Fix login (#4)", "repo": "acme/api-gateway"});
    let d = day(&[row], &[], json!({}));
    for priority in [
        "platform=api-*|*/platform",
        "web-2",
        "sre=SRE",
        "billing=*billing*",
    ] {
        let got = lines(&h, &d, priority);
        assert_eq!(got, ["api-gateway: fix login (1 PR)."], "{priority}");
    }
}

#[test]
fn the_project_priority_setting_orders_the_open_tasks() {
    let h = home("2026-10-16T10:00:00+00:00", "timezone: Etc/UTC\n");
    put(
        &h,
        "work/tasks.yaml",
        "tasks:
- {id: t001, title: PROJ-61 Add retries, status: open, impact: 3, urgency: 3, estimate_h: 1}
- {id: t002, title: Polish the sync output, status: open, impact: 3, urgency: 3, estimate_h: 1, links: ['https://github.com/example-org/agentbrew/issues/9']}
",
    );
    let day = NaiveDate::from_ymd_opt(2026, 10, 16).unwrap();
    for (priority, want) in [
        ("", ["t001", "t002"]),
        ("tooling=*/agentbrew, billing=PROJ-*", ["t002", "t001"]),
        ("billing=PROJ-*, tooling=*/agentbrew", ["t001", "t002"]),
    ] {
        let settings = format!("timezone: Etc/UTC\nproject_priority: '{priority}'\n");
        put(&h, "settings.yaml", &settings);
        let ranked = careerbrew_projects::priorities::rank_with(&h.data, day, &|_, _| 0.0).unwrap();
        let ids = ranked.iter().map(|row| row["id"].as_str().unwrap());
        assert_eq!(ids.collect::<Vec<_>>(), want, "{priority}");
    }
}

#[test]
fn closed_today_counts_the_first_closure_on_the_local_day() {
    let _h = home("2026-11-03T12:00:00-04:00", "timezone: Etc/GMT+4\n");
    let row = |id: &str, thread: &str, clock: &str, actor: &str| {
        json!({"id": id, "thread": thread, "at": format!("2026-11-03T{clock}Z"), "actor": actor,
            "triage": if actor == "me" { "noise" } else { "act" }, "personal": false})
    };
    let with = |mut row: Value, key: &str, value: Value| {
        row[key] = value;
        row
    };
    let ask = |id: &str, thread: &str, clock: &str| row(id, thread, clock, "other");
    let reply = |id: &str, thread: &str, clock: &str| row(id, thread, clock, "me");
    let done = |id: &str, clock: &str, marked: &str| {
        let row = with(ask(id, id, clock), "ask_mark", json!("done"));
        with(row, "ask_marked_at", json!(format!("2026-11-03T{marked}Z")))
    };
    let prior = [
        done("prior", "03:15:00", "03:59:00"),
        reply("prior-reply", "prior", "04:30:00"),
    ];
    let and = |more: &[Value]| [prior.to_vec(), more.to_vec()].concat();
    let cases = [
        (
            "first reply decides the local day",
            vec![
                ask("a", "a", "03:40:00"),
                reply("a1", "a", "03:59:59"),
                reply("a2", "a", "04:01:00"),
                ask("b", "b", "03:50:00"),
                reply("b1", "b", "04:00:00"),
                reply("b2", "b", "05:00:00"),
                ask("b3", "b", "05:30:00"),
            ],
            1,
        ),
        ("open ask", and(&[ask("now", "now", "04:15:00")]), 0),
        (
            "manual done",
            and(&[done("now", "04:15:00", "05:00:00")]),
            1,
        ),
        (
            "done then replied",
            and(&[
                done("now", "04:15:00", "05:00:00"),
                reply("r", "now", "06:00:00"),
            ]),
            1,
        ),
        (
            "undone after a reply",
            and(&[ask("now", "now", "04:15:00"), reply("r", "now", "06:00:00")]),
            1,
        ),
        (
            "equal time, other thread, teammate and future",
            vec![
                ask("equal", "equal", "05:00:00"),
                reply("equal-reply", "equal", "05:00:00"),
                ask("unrelated", "unrelated", "05:10:00"),
                reply("elsewhere", "different", "06:00:00"),
                ask("mate", "mate", "05:20:00"),
                with(
                    ask("mate-reply", "mate", "06:00:00"),
                    "triage",
                    json!("noise"),
                ),
                ask("future", "future", "05:30:00"),
                reply("future-reply", "future", "16:00:01"),
            ],
            1,
        ),
        (
            "private, not an ask, undated mark",
            vec![
                with(ask("p", "p", "05:00:00"), "personal", json!(true)),
                reply("p-reply", "p", "06:00:00"),
                with(ask("n", "n", "05:10:00"), "ask_mark", json!("not-ask")),
                reply("n-reply", "n", "06:00:00"),
                with(
                    ask("legacy", "legacy", "05:20:00"),
                    "ask_mark",
                    json!("done"),
                ),
                ask("q", "q", "05:30:00"),
                with(reply("q-reply", "q", "06:00:00"), "personal", json!(true)),
            ],
            0,
        ),
    ];
    let now = at("2026-11-03T12:00:00-04:00");
    for (name, rows, want) in cases {
        let got = careerbrew_feed::feed::closed_today(&_h.data, &rows, now).unwrap();
        assert_eq!(got, want, "{name}");
    }
}

#[test]
fn a_live_cycle_publishes_the_standup_only_when_it_is_due() {
    let h = home(
        "2026-10-28T08:00:00+00:00",
        "timezone: Etc/UTC\nstandup_time: '10:00'\n",
    );
    put(
        &h,
        "work/standup.json",
        r#"{"rows":[{"title":"Checkout redesign","keys":["SHOP-12"],"aliases":["checkout"],"repos":[],"project":"","status":"In progress"}],"groups":[],"ticket_projects":[]}"#,
    );
    let event = |title: &str| json!({"id": format!("tickets:{title}"), "title": title, "project": "", "at": "2026-10-28T07:55:00Z"});
    for (now, last, title, want) in [
        ("08:00", "07:55", "SHOP-12 moved to review", Some("match")),
        ("08:00", "07:55", "Fixed the checkout button", Some("match")),
        ("08:00", "07:55", "Lunch order", None),
        ("08:00", "06:59", "Lunch order", Some("stale")),
        ("08:00", "", "Lunch order", Some("stale")),
        ("09:50", "09:45", "Lunch order", Some("standup next")),
    ] {
        env::set_var("CAREERBREW_NOW", format!("2026-10-28T{now}:00+00:00"));
        let state = if last.is_empty() {
            json!({})
        } else {
            json!({"standup_at": format!("2026-10-28T{last}:00+00:00")})
        };
        let got = careerbrew_day::standup::live_due(&h.data, &state, &[event(title)]);
        assert_eq!(got, Some(want), "{now} {last} {title}");
    }
    use careerbrew_live::live::standup_line;
    assert_eq!(
        standup_line(&json!({"status": "published", "rows": 1, "reason": "match"})),
        "standup: 1 rows published (match)"
    );
    assert_eq!(
        standup_line(&json!({"status": "skipped", "reason": "fresh"})),
        "standup: skipped, fresh"
    );
    assert_eq!(
        standup_line(&json!({"status": "failed", "error": "StandupError"})),
        "standup: failed (StandupError); the cycle goes on"
    );
}

#[test]
fn a_prep_project_is_done_only_after_all_four_gates() {
    let h = home("2026-11-02T09:00:00+00:00", "timezone: Etc/UTC\n");
    let root = h.data.as_path();
    let add = |name: &str, kind: &str, event_on: &str| {
        let options = projects::AddOptions {
            kind: kind.into(),
            event_on: event_on.into(),
            ..Default::default()
        };
        projects::add(root, name, options)
    };
    let prep = |name: &str| projects::show(root, name).unwrap()["prep"].clone();
    let gates = |name: &str| {
        prep(name)["gates"]
            .as_array()
            .unwrap()
            .iter()
            .map(|g| g["done"].as_bool().unwrap())
            .collect::<Vec<_>>()
    };
    let refused = |result: careerbrew_projects::Result<Value>, part: &str| {
        let message = result.unwrap_err().message;
        assert!(message.contains(part), "{part}: {message}");
    };
    for (kind, event_on, part) in [
        ("talk", "", "unknown project kind talk"),
        ("prep", "next tuesday", "looks like 2026-11-03"),
        ("", "2026-11-03", "only a prep project has an event day"),
    ] {
        refused(add("x", kind, event_on), part);
    }
    add("demo", "prep", "2026-11-03").unwrap();
    add("plain", "", "").unwrap();
    assert_eq!(prep("plain"), Value::Null);
    assert_eq!(gates("demo"), [false; 4]);
    assert_eq!(prep("demo")["gates"][1]["note"], "no links in the pack yet");
    refused(
        projects::gate(root, "plain", "tool", &[], false),
        "not a prep project",
    );
    refused(projects::quiz(root, "plain", 3, 0), "not a prep project");

    let link = "https://example.com/rubric".to_owned();
    projects::add_source(root, "demo", "url", &link).unwrap();
    projects::add_source(root, "demo", "doc", "pack.md").unwrap();
    projects::check(root, "demo", None, "").unwrap();
    assert_eq!(prep("demo")["gates"][1]["note"], "0 of 2 read by you");
    let one = std::slice::from_ref(&link);
    let other = ["https://example.com/other".to_owned()];
    refused(
        projects::gate(root, "demo", "links", &[], false),
        "wrong refs for gate",
    );
    refused(
        projects::gate(root, "demo", "links", &other, false),
        "has no link https://example.com/other",
    );
    refused(
        projects::gate(root, "demo", "tool", one, false),
        "wrong refs for gate",
    );
    refused(
        projects::gate(root, "demo", "quiz", &[], false),
        "gate is not marked by hand",
    );
    refused(
        projects::gate(root, "demo", "deck", &[], false),
        "gate is not marked by hand",
    );
    projects::gate(root, "demo", "links", one, false).unwrap();
    assert!(!gates("demo")[1], "one unread link keeps the gate open");
    projects::gate(root, "demo", "links", &["pack.md".to_owned()], false).unwrap();
    assert!(gates("demo")[1]);
    projects::gate(root, "demo", "links", one, true).unwrap();
    assert!(!gates("demo")[1]);
    projects::gate(root, "demo", "links", one, false).unwrap();
    projects::gate(root, "demo", "tool", &[], false).unwrap();
    projects::gate(root, "demo", "tool", &[], true).unwrap();
    assert!(!gates("demo")[0]);
    projects::gate(root, "demo", "tool", &[], false).unwrap();
    projects::gate(root, "demo", "questions", &[], false).unwrap();

    for (asked, missed) in [(0, 0), (3, 4), (5, -1), (501, 0)] {
        refused(
            projects::quiz(root, "demo", asked, missed),
            "a quiz asks 1 to",
        );
    }
    projects::quiz(root, "demo", 10, 3).unwrap();
    refused(projects::quiz(root, "demo", 2, 0), "asks each miss again");
    let error = projects::archive(root, "demo", true, false).unwrap_err();
    assert!(
        error
            .message
            .contains("not ready: 1 of 4 gate(s) open (quiz)"),
        "{error:?}"
    );
    projects::quiz(root, "demo", 3, 1).unwrap();
    assert!(!gates("demo")[3], "a re-quiz with a miss stays open");
    projects::quiz(root, "demo", 1, 0).unwrap();
    assert_eq!(prep("demo")["ready"], true);
    assert_eq!(prep("demo")["quizzes"], 3);
    let saved = projects::load(root).unwrap();
    assert_eq!(
        saved["demo"]["quizzes"][0],
        json!({"at": saved["demo"]["quizzes"][0]["at"], "asked": 10, "missed": 3}),
        "a quiz result holds no text"
    );
    projects::archive(root, "demo", true, false).unwrap();
    let day = NaiveDate::from_ymd_opt(2026, 11, 2).unwrap();
    add("cancelled", "prep", "2026-11-02T16:00").unwrap();
    assert!(!projects::gate_blocks(root, day).unwrap().is_empty());
    projects::archive(root, "cancelled", true, true).unwrap();
    assert!(
        projects::gate_blocks(root, day).unwrap().is_empty(),
        "an archived project with open gates"
    );
}

#[test]
fn agent_runs_keep_apart_and_the_change_version_moves() {
    use careerbrew_sessions::agents;
    use careerbrew_web::http::Request;
    use careerbrew_web::server::{Outcome, State};
    const TOKEN: &str = "synthetic-token-synthetic-token";
    let h = home("2026-10-21T14:00:00+00:00", "timezone: Etc/UTC\n");
    let root = h.data.as_path();
    let context = careerbrew_vault::transfer::Context::from_env().unwrap();
    let server = State::new(context, 8765, Some(TOKEN.to_owned()), h.data.join("dist"));
    let version = || {
        let request = Request {
            method: "GET".into(),
            target: "/api/changes".into(),
            headers: vec![
                ("Host".into(), "127.0.0.1:8765".into()),
                ("X-Careerbrew-Token".into(), TOKEN.into()),
            ],
            http09: false,
        };
        match server.handle(&request, b"") {
            Outcome::Answer(response) => {
                assert_eq!(response.status, 200);
                serde_json::from_slice::<Value>(&response.body).unwrap()["version"].clone()
            }
            Outcome::Forward(_) => panic!("the change version went to Python"),
        }
    };
    let record = |clock: &str, agent: &str, status: &str, project: &str, run: &str| {
        let now = at(&format!("2026-10-21T{clock}:00+00:00"));
        agents::record_at(root, agent, "Synthetic step", status, "", project, run, now).unwrap();
    };
    let view = |clock: &str| agents::view_at(root, at(clock)).unwrap();
    let before = version();
    record("14:00", "review-bot", "running", "billing", "");
    assert_ne!(version(), before);
    record("14:05", "fix-bot", "running", "ledger", "");
    record("14:10", "review-bot", "done", "billing", "");
    record("14:10", "standup-bot", "running", "", "");
    let got = view("2026-10-21T14:10:00+00:00");
    assert_eq!(
        got["counts"],
        json!({"running": 2, "quiet": 0, "done": 1, "failed": 0})
    );
    let groups = got["groups"].as_array().unwrap();
    let names = groups
        .iter()
        .map(|g| g["project"].clone())
        .collect::<Vec<_>>();
    assert_eq!(names, ["", "ledger", "billing"]);
    let billing = &groups[2]["runs"];
    assert_eq!(billing.as_array().unwrap().len(), 1);
    assert_eq!(billing[0]["events"], 2);
    assert_eq!(billing[0]["started_at"], "2026-10-21T14:00:00+00:00");

    let run = |clock: &str, run: &str| {
        agents::runs_at(root, at(clock))
            .unwrap()
            .into_iter()
            .find(|row| row["run"] == run)
            .unwrap()
    };
    let later = "2026-10-21T15:06:00+00:00";
    assert_eq!(run(later, "fix-bot")["status"], "quiet");
    put(
        &h,
        "settings.yaml",
        "timezone: Etc/UTC\nagent_quiet_minutes: 120\n",
    );
    assert_eq!(run(later, "fix-bot")["status"], "running");
    record("15:07", "review-bot", "done", "billing", "");
    let again = run(later, "review-bot");
    assert_eq!(again["events"], 3);
    assert_eq!(again["started_at"], "2026-10-21T14:00:00+00:00");
    record("15:08", "review-bot", "running", "billing", "");
    let again = run(later, "review-bot");
    assert_eq!(again["events"], 1);
    assert_eq!(again["started_at"], again["at"]);
    record("15:09", "review-bot", "running", "billing", "pr-7");
    record("15:09", "review-bot", "running", "billing", "pr-8");
    assert_eq!(run(later, "pr-7")["events"], 1);
    assert_eq!(run(later, "pr-8")["events"], 1);
}
