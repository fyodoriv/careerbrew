//! Each expected value is the output of the same `day/log.py`,
//! `day/pm_promises.py` or `work/priorities.py` function for the same
//! synthetic input (#1073).
use careerbrew_day::log_detail::{self, Group};
use careerbrew_day::pm_text::Ticket;
use careerbrew_day::promises::view;
use chrono::{Datelike, NaiveDate};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};

fn ranked() -> Vec<Value> {
    vec![
        json!({"name": "atlas", "match": ["acme/atlas", "DEMO-*"], "rank": 1}),
        json!({"name": "ledger", "match": ["ledger"], "rank": 2}),
    ]
}

#[test]
fn done_rows_name_their_source_like_python() {
    let row = json!({"id": "pr:acme/atlas#3", "kind": "pr", "source": "github", "origin": "agent",
        "at": "morning", "isDraft": true, "state": "open", "led": "", "recurring": 1});
    let url = "https://github.com/acme/atlas/pull/3";
    let links = BTreeMap::from([("pr:acme/atlas#3".to_owned(), url.to_owned())]);
    assert_eq!(
        log_detail::done_detail(&row, "DEMO-12 guide #4", &links, &ranked()),
        json!({"title": "DEMO-12 guide #4", "kind": "pr", "url": url, "repo": "acme/atlas",
            "project": "atlas", "why": "Found by the github source as a pr (from agent).",
            "related": ["DEMO-12", "#4", "#3"],
            "history": [{"at": "morning", "event": "pr recorded"}],
            "draft": true, "state": "open", "recurring": true})
    );
    assert_eq!(
        log_detail::done_detail(&json!({}), "note", &BTreeMap::new(), &[]),
        json!({"title": "note", "kind": "", "url": "", "repo": "", "project": "",
            "why": "Found by the watcher source as a item.", "related": [],
            "history": [{"at": "", "event": "item recorded"}]})
    );
}

#[test]
fn plan_rows_and_web_links_read_like_python() {
    let task = json!({"id": "t001", "title": "Write DEMO-5 guide", "source": "coach",
        "why": "see #9",
        "links": ["Pad=HTTPS://Pad.test/a", "https://",
            {"url": "https://github.com/acme/atlas/pull/3"}, {"url": "  "}],
        "added_at": "monday", "due": "friday", "done_at": ""});
    let of = Map::from_iter([("t001".to_owned(), json!("ledger"))]);
    assert_eq!(
        log_detail::plan_detail(&task, &of, "By score.", &ranked()),
        json!({"task": "t001", "title": "Write DEMO-5 guide", "url": "HTTPS://Pad.test/a",
            "project": "ledger", "priority": "atlas", "why": "By score. Added by coach: see #9",
            "related": ["DEMO-5", "#9"],
            "history": [{"at": "monday", "event": "added by coach"},
                {"at": "friday", "event": "due"}]})
    );
    let web = |url: &str| log_detail::web_url(&json!({"links": [url]}));
    assert_eq!(web("https://[::1]/x"), "https://[::1]/x");
    for url in [
        "https://a]b",
        "https://@/x",
        "ftp://x.test",
        "https:/one.test",
    ] {
        assert_eq!(web(url), "", "{url}");
    }
}

#[test]
fn owner_notes_read_like_python() {
    let a = json!({"id": "t1",
        "expected_impact": {"who": "users", "hypothesis": "fewer steps. ", "metric": "p95"}});
    let b = json!({"id": "t2", "expected_impact": {"who": "the team", "metric": "count"},
        "measured_impact": {"result": "ǆ faster.", "evidence": ["x", "y"]}});
    let unsure = json!({"id": "t3",
        "measured_impact": {"result": "Not sure: x", "evidence": ["a"]}});
    let rank = BTreeMap::from([("atlas".to_owned(), 1), ("ledger".to_owned(), 2)]);
    let why = |tasks: &[Option<&Value>]| log_detail::why("atlas", tasks, &rank);
    assert_eq!(
        log_detail::why("x", &[], &rank),
        "Not sure: no impact recorded yet (careerbrew work impact)."
    );
    assert_eq!(
        why(&[Some(&a), None]),
        "Not sure: helps users; expected: fewer steps; measured by p95; project 1 of 2 in your priority."
    );
    assert_eq!(
        why(&[Some(&a), Some(&b)]),
        "Helps users and the team; expected: fewer steps; checked: ǆ faster. (2 evidence links); project 1 of 2 in your priority."
    );
    assert_eq!(
        why(&[Some(&unsure)]),
        "Not sure: project 1 of 2 in your priority."
    );
}

#[test]
fn a_pm_line_reads_like_python() {
    let item = |title: &str, note: &str| json!({"title": title, "noun": "PR", "repo": "", "reviews": 0, "state_note": note});
    let owned = |values: &[&str]| values.iter().map(|v| (*v).to_owned()).collect();
    let group = Group {
        done: vec![item("fix the guide", "In draft"), item("export", "Open PR")],
        next: owned(&["review PRs", "ship it", "Review: notes"]),
        late: owned(&["report (due friday)"]),
        impact: owned(&["9 fewer", "faster"]),
    };
    let ticket = Ticket::new(&[], &[]);
    assert_eq!(
        log_detail::line("atlas", &group, &ticket),
        "atlas: fix the guide and export (2 PRs); next: ship it, review PRs, and 1 more; overdue: report (due friday); impact: 9 fewer; faster. Open PR. In draft"
    );
    assert_eq!(log_detail::line("", &Group::default(), &ticket), "");
}

/// A promise record in the YAML that Python's writer stores.
fn promise(name: &str, title: &str, digest: &str, extra: &str, tail: &str) -> String {
    format!(
        "  {name}:\n    kind: promise\n    title: {title}\n    promise:\n      source: pm-update\n      pm_day: '2026-11-04'\n      identity_digest: {digest}\n      due: '2026-11-05'\n      weight: 100\n{extra}{tail}"
    )
}

// The only test here that reads a data root, so it owns the environment.
#[test]
fn yesterdays_promises_read_like_python() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("data");
    std::env::set_var("HOME", temp.path());
    std::env::set_var("CAREERBREW_HOME", &root);
    std::env::set_var("CAREERBREW_KEY_FILE", temp.path().join("backup.key"));
    std::env::set_var("CAREERBREW_EVENTS", "off");
    std::env::set_var("CAREERBREW_ENCRYPT", "off");
    std::fs::create_dir_all(root.join("work")).unwrap();
    std::fs::create_dir_all(root.join("day")).unwrap();
    // File order differs from name order: the unsent view keeps file order.
    let records = [
        "projects:\n".to_owned(),
        promise(
            "promise-4e9db2f4",
            "Zebra https://github.com/acme/atlas/pull/3",
            "3058071290bdc0156fa4259c",
            "",
            "",
        ),
        promise(
            "promise-265c5130",
            "Finish atlas export",
            "921d8289c9429bdaf7a71e81",
            "      pm_removed: true\n",
            "    parent: atlas\n",
        ),
        promise(
            "promise-1b698db0",
            "Old task",
            "42f620eda01e15c6233bb042",
            "      closed: done\n",
            "    archived_at: closed\n",
        ),
        "  atlas:\n    sources: []\n".to_owned(),
    ];
    std::fs::write(root.join("work/projects.yaml"), records.concat()).unwrap();
    let sent = root.join("day/pm-sent-2026-11-04.md");
    std::fs::write(
        &sent,
        "Tomorrow:\n- Zebra https://github.com/acme/atlas/pull/3\n- Finish atlas export\n- Old task\n",
    )
    .unwrap();
    let day = NaiveDate::from_ymd_opt(2026, 11, 5).unwrap();
    let works = |date: NaiveDate| date.weekday().num_days_from_monday() < 5;
    let live = BTreeSet::from(["atlas".to_owned()]);
    let rows = |seen: &Value| {
        seen["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| {
                json!([
                    row["promise"],
                    row["session_project"],
                    row["covered"],
                    row["status"]
                ])
            })
            .collect::<Vec<_>>()
    };

    let seen = view::view(&root, day, &works, &live).unwrap();
    assert_eq!(seen["missing"], false);
    assert_eq!(seen["needs_recording"], true);
    assert_eq!(seen["from"], "2026-11-04");
    assert_eq!(
        rows(&seen),
        [
            json!(["promise-4e9db2f4", "promise-4e9db2f4", false, "still open"]),
            json!(["promise-265c5130", "atlas", false, "not recorded"]),
            json!(["promise-1b698db0", "promise-1b698db0", false, "done"]),
        ]
    );
    assert_eq!(
        view::report_lines(&root, day, &works).unwrap(),
        [
            "Yesterday's promise: Zebra https://github.com/acme/atlas/pull/3 — still open.",
            "Yesterday's promise: Finish atlas export — not recorded.",
            "Yesterday's promise: Old task — done.",
        ]
    );

    std::fs::remove_file(sent).unwrap();
    let unsent = view::view(&root, day, &works, &live).unwrap();
    assert_eq!(unsent["missing"], true);
    assert_eq!(unsent["needs_recording"], false);
    assert_eq!(
        rows(&unsent),
        [
            json!(["promise-4e9db2f4", "promise-4e9db2f4", false, "still open"]),
            json!(["promise-1b698db0", "promise-1b698db0", false, "done"]),
        ]
    );
}
