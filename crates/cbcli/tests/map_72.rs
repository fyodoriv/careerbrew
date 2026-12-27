//! Native work-feed cases (#2088): one local
//! event store for work tools. The expected values are the ones the Python
//! tests assert. Synthetic fixtures only.
mod common;
#[allow(dead_code)]
use common::*;
use serde_json::Value;
use std::fs;

const NOW: &str = "2026-10-21T16:00:00";
const PERSONAL: &str = "slack:D0PAT:1792596000.000500";
const CANARY: &str = "Zebraquartz-canary-body";
const CONNECTORS: &str = r#"{"connectors":[{"kind":"slack","token":"env:CB_TEST_TOKEN"},{"kind":"pagerduty","token":"env:CB_TEST_TOKEN"},{"kind":"outlook","token":"env:CB_TEST_TOKEN"}]}"#;
const RULES: &str = "rules:\n  - {name: family, when: {text: [dentist]}, personal: true}\n  - {name: alerts, when: {source: slack, channel: 'alerts-*'}, triage: noise}\n  - {name: helped, when: {source: slack, actor: me}, evidence: true}\n";

fn home(sealed: bool, files: &[(&str, &str)]) -> Home {
    strict(NOW);
    std::env::set_var("CAREERBREW_TEST_ZONE", "UTC");
    let mut h = prepare_setup(&Setup {
        id: "map-72",
        cli: &[],
        files: &[],
    });
    let root = h.data.clone();
    fs::create_dir_all(root.join("work")).unwrap();
    if !sealed {
        fs::write(root.join(".plaintext"), "").unwrap();
    }
    fs::write(root.join("settings.yaml"), "timezone: America/Toronto\n").unwrap();
    fs::write(root.join("work/connectors.yaml"), CONNECTORS).unwrap();
    for (path, text) in files {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let fixtures = repo().join("tests/fixtures/http/feed");
    with_env(
        &mut h,
        "CAREERBREW_HTTP_FIXTURES",
        fixtures.to_str().unwrap(),
    );
    with_env(&mut h, "CB_TEST_TOKEN", "test-token-not-real");
    with_env(&mut h, "CAREERBREW_NOTIFY", "off");
    h
}

fn run(h: &Home, args: &[&str]) -> Observed {
    observe_current(h, args, &Side::Native)
}

fn ok(h: &Home, args: &[&str]) -> Observed {
    let out = run(h, args);
    assert_eq!(out.code, Some(0), "{args:?}: {out:?}");
    out
}

fn text(h: &Home, rel: &str) -> String {
    fs::read_to_string(h.data.join(rel)).unwrap_or_default()
}

fn rows(h: &Home, rel: &str) -> Vec<Value> {
    text(h, rel)
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn event(h: &Home, id: &str) -> Value {
    rows(h, "work/feed/events.jsonl")
        .into_iter()
        .find(|row| row["id"] == id)
        .unwrap_or_else(|| panic!("no event {id}"))
}

fn evidence_ids(h: &Home) -> Vec<String> {
    rows(h, "work/evidence.jsonl")
        .iter()
        .map(|row| row["id"].as_str().unwrap().to_owned())
        .collect()
}

fn fixture_copy(h: &mut Home) -> std::path::PathBuf {
    let fixtures = h._dir.path().join("http-fixtures");
    copy_tree(&repo().join("tests/fixtures/http/feed"), &fixtures);
    with_env(h, "CAREERBREW_HTTP_FIXTURES", fixtures.to_str().unwrap());
    fixtures
}

fn add_message_canary(fixtures: &std::path::Path, snippet: &str) {
    let chat = fixtures.join("slack.com/api_search.messages.json");
    let body = fs::read_to_string(&chat).unwrap();
    assert!(
        body.contains(snippet),
        "the fixture must contain the target message"
    );
    fs::write(chat, body.replace(snippet, &format!("{snippet} {CANARY}"))).unwrap();
}

#[test]
fn a_pull_triages_each_event_and_adds_nothing_twice() {
    let mut h = home(false, &[]);
    let fixtures = fixture_copy(&mut h);
    add_message_canary(&fixtures, "is the PROJECTZEBRA migration on track?");
    let out = ok(&h, &["work", "feed", "pull"]);
    assert!(
        out.stdout
            .contains("pulled 3 source(s): 16 new, 0 updated, 0 error(s)"),
        "{out:?}"
    );
    assert!(!out.stdout.contains(CANARY), "{out:?}");
    assert!(text(&h, "work/feed/originals.jsonl").contains(CANARY));
    let expected = [
        ("slack:D0ALEX:1792591200.000100", "act"),
        ("slack:D0ALEX:1792593000.000200", "mine"),
        ("slack:C0BILL:1792594800.000300", "act"),
        ("slack:C0ALRT:1792595400.000400", "noise"),
        (PERSONAL, "mine"),
        ("pagerduty:Q1INC", "act"),
        ("pagerduty:Q2INC", "act"),
        ("pagerduty:R1ACK", "mine"),
        ("pagerduty:R2RES", "mine"),
        ("outlook:EVC", "fyi"),
        ("outlook:EVA", "mine"),
        ("outlook:EVB", "mine"),
        ("outlook:mail:M4", "act"),
        ("outlook:mail:M1", "act"),
        ("outlook:mail:M3", "mine"),
        ("outlook:mail:M2", "noise"),
    ];
    assert_eq!(rows(&h, "work/feed/events.jsonl").len(), expected.len());
    for (id, triage) in expected {
        assert_eq!(event(&h, id)["triage"], triage, "{id}");
    }
    let private = event(&h, "outlook:EVB");
    assert_eq!(private["personal"], true);
    assert_eq!(private["personal_by"], "source");
    let handled = event(&h, "pagerduty:R1ACK");
    assert_eq!(handled["evidence"], true);
    assert_eq!(handled["evidence_rule"], "page-handled");
    assert_eq!(event(&h, "slack:C0ALRT:1792595400.000400")["rule"], "bot");
    for row in rows(&h, "work/feed/events.jsonl") {
        assert!(row.get("text").is_none() && row.get("original").is_none());
    }
    let out = ok(&h, &["work", "feed", "show", "--show"]);
    assert!(
        out.stdout
            .contains("act=6, fyi=1, noise=2, mine=6; open asks=3"),
        "{out:?}"
    );
    assert!(out.stdout.contains("evidence=2; personal=1"), "{out:?}");
    assert!(out.stdout.contains("hidden: stdout is not a terminal"));
    assert!(
        !out.stdout.contains("Checkout latency") && !out.stdout.contains(CANARY),
        "{out:?}"
    );
    let shown = terminal_current(&h, &["work", "feed", "show", "--show", "--open"]);
    assert!(
        shown
            .stdout
            .contains("[act] pagerduty Page: Billing queue backlog"),
        "{shown:?}"
    );
    assert!(shown.stdout.contains("Mention from sam in #eng-billing"));
    assert!(shown
        .stdout
        .contains("Q4 plan: need your numbers by Friday"));
    let one = ok(
        &h,
        &["work", "feed", "open", "slack:C0BILL:1792594800.000300"],
    );
    assert!(
        one.stdout.contains("hidden: stdout is not a terminal"),
        "{one:?}"
    );
    assert!(
        !one.stdout.contains("Checkout latency") && !one.stdout.contains(CANARY),
        "{one:?}"
    );
    assert!(!shown.stdout.contains("rollout plan") && !shown.stdout.contains("DM from alex"));
    let again = ok(&h, &["work", "feed", "pull"]);
    assert!(again.stdout.contains(": 0 new,"), "{again:?}");
}

#[test]
fn originals_stay_encrypted_and_the_analysis_keeps_no_message_text() {
    // The canary sits in a message body of the fixtures' copy.
    let mut h = home(true, &[]);
    let fixtures = fixture_copy(&mut h);
    add_message_canary(&fixtures, "rollout plan");
    let key =
        careerbrew_vault::synthetic::key_for_data(&h.data, std::path::Path::new(&h.key), true)
            .unwrap();
    ok(&h, &["work", "feed", "pull"]);
    let open = |rel: &str| {
        let raw = fs::read(h.data.join(rel)).unwrap();
        assert!(raw.starts_with(careerbrew_vault::MAGIC), "{rel} is sealed");
        assert!(!String::from_utf8_lossy(&raw).contains(CANARY), "{rel}");
        String::from_utf8(careerbrew_vault::open(Some(key.trim()), &raw).unwrap()).unwrap()
    };
    assert!(open("work/feed/originals.jsonl").contains(CANARY));
    let analysis = open("work/feed/events.jsonl");
    assert!(!analysis.contains(CANARY) && !analysis.contains("rollout plan"));
    let log = text(&h, "logs/events.jsonl");
    assert!(log.contains(r#""event": "work.feed.pull""#), "{log}");
    assert!(!log.contains(CANARY) && !log.contains("Checkout"), "{log}");
}

#[test]
fn your_rules_run_first_on_the_kept_originals_and_a_bad_rule_is_refused() {
    let h = home(false, &[]);
    ok(&h, &["work", "feed", "pull"]);
    fs::write(h.data.join("work/feed-rules.yaml"), RULES).unwrap();
    let out = ok(&h, &["work", "feed", "retriage"]);
    assert!(out.stdout.contains("16"), "{out:?}");
    assert!(out.stdout.ends_with("3 changed\n"), "{out:?}");
    let personal = event(&h, PERSONAL);
    assert_eq!(personal["personal"], true);
    assert_eq!(personal["personal_by"], "rule:family");
    assert_eq!(
        personal["evidence"], false,
        "a personal event is never evidence"
    );
    assert_eq!(
        event(&h, "slack:D0ALEX:1792593000.000200")["evidence"],
        true
    );

    for (rules, rule, fix) in [
        (
            "rules:\n  - {when: {chanel: x}, triage: noise}\n",
            serde_json::json!({"when": {"chanel": "x"}, "triage": "noise"}),
            "unknown key chanel in when",
        ),
        (
            "rules:\n  - {when: {source: slack}, triage: urgent}\n",
            serde_json::json!({"when": {"source": "slack"}, "triage": "urgent"}),
            "triage is one of act, fyi, noise, mine",
        ),
    ] {
        let h = home(false, &[("work/feed-rules.yaml", rules)]);
        let said = careerbrew_feed::feed::rules_from(&[rule])
            .unwrap_err()
            .message;
        assert!(said.contains(fix), "{said}");
        let pulled = run(&h, &["work", "feed", "pull"]);
        assert_eq!(pulled.code, Some(1), "{pulled:?}");
        assert!(pulled.stdout.contains("3 error(s)"), "{pulled:?}");
        assert!(pulled.stdout.contains("rule 1: "), "{pulled:?}");
        assert!(!h.data.join("work/feed/events.jsonl").exists());
    }
}

#[test]
fn a_collect_reads_your_pages_and_meetings_and_skips_what_is_personal() {
    let h = home(false, &[]);
    ok(&h, &["work", "collect"]);
    let evidence = rows(&h, "work/evidence.jsonl");
    let titles = |kind: &str| -> Vec<&str> {
        evidence
            .iter()
            .filter(|row| row["kind"] == kind)
            .map(|row| row["title"].as_str().unwrap())
            .collect()
    };
    let mut pages = titles("pagerduty");
    pages.sort_unstable();
    assert_eq!(
        pages,
        [
            "Acknowledged page: Checkout latency over SLO",
            "Resolved incident: Search index stale"
        ]
    );
    assert!(evidence
        .iter()
        .filter(|row| row["kind"] == "pagerduty")
        .all(|row| row["tags"]
            .as_array()
            .unwrap()
            .contains(&"ownership".into())));
    assert_eq!(titles("outlook"), ["Organized: Design review"]);
    assert!(
        !h.data.join("work/feed/events.jsonl").exists(),
        "the evidence path reads, it does not fill the store"
    );
}

#[test]
fn a_personal_mark_drops_the_evidence_and_the_owner_mark_sticks() {
    let h = home(false, &[]);
    ok(&h, &["work", "feed", "pull"]);
    ok(&h, &["work", "collect"]);
    let has = |h: &Home, id: &str| evidence_ids(h).iter().any(|found| found == id);
    assert!(has(&h, "pagerduty:R1ACK"), "{:?}", evidence_ids(&h));
    ok(&h, &["work", "feed", "mark", "pagerduty:R1ACK", "personal"]);
    assert!(!has(&h, "pagerduty:R1ACK"));
    ok(&h, &["work", "feed", "mark", PERSONAL, "personal"]);
    assert!(
        !has(&h, "slack:1792596000.000500"),
        "the same event as recognition"
    );
    ok(&h, &["work", "collect"]);
    assert!(!has(&h, "pagerduty:R1ACK"), "the mark holds");
    assert!(!has(&h, "slack:1792596000.000500"), "the mark holds");
    ok(&h, &["work", "feed", "mark", "pagerduty:R1ACK", "work"]);
    ok(&h, &["work", "collect"]);
    assert!(has(&h, "pagerduty:R1ACK"), "{:?}", evidence_ids(&h));
}

#[test]
fn slack_recognition_skips_what_your_rules_keep_personal() {
    let h = home(false, &[("work/feed-rules.yaml", RULES)]);
    ok(&h, &["work", "collect"]);
    let ids = evidence_ids(&h);
    let slack: Vec<&String> = ids.iter().filter(|id| id.starts_with("slack:")).collect();
    assert_eq!(slack.len(), 4, "{ids:?}");
    assert!(
        !ids.iter().any(|id| id == "slack:1792596000.000500"),
        "{ids:?}"
    );
}

#[test]
fn plugin_events_leave_with_the_plugin_and_an_unknown_plugin_is_refused() {
    let lines = concat!(
        r#"{"id":"doc-7","at":"2026-10-21T15:00:00Z","title":"Review asked on the roadmap doc","source":"docs","kind":"comment","to_me":true,"text":"Synthetic roadmap"}"#,
        "\n",
        r#"{"id":"cal-9","at":"2026-10-21T16:00:00Z","title":"School pickup","source":"docs","actor":"me","personal":true}"#,
        "\n",
    );
    let h = home(false, &[("in/events.jsonl", lines)]);
    let file = h.data.join("in/events.jsonl");
    let add = [
        "work",
        "feed",
        "add",
        file.to_str().unwrap(),
        "--plugin",
        "acme",
    ];
    let out = run(&h, &add);
    assert_ne!(out.code, Some(0), "{out:?}");
    assert!(format!("{out:?}").contains("not installed"), "{out:?}");
    assert!(!h.data.join("work/feed/events.jsonl").exists());

    let h = home(
        false,
        &[
            ("in/events.jsonl", lines),
            (
                "plugins.lock.json",
                r#"{"plugins":{"acme":{"commands":[],"exec_allowed":false,"extends":null,"first_installed_at":"2026-10-01T09:00:00+00:00","installed_at":"2026-10-01T09:00:00+00:00","local_path":"/synthetic/p","name":"acme","origin":"plugin:acme","source":"local-folder","tree_sha256":"11ac8f1c619944e0103f18ddf3b0dbd4aa7050f4505205f77cc2d1ccd64de659","version":"1"}}}"#,
            ),
            (
                "plugins/acme/careerbrew-plugin.yaml",
                "name: acme\nversion: '1'\npolicy:\n  agent_may_read_business: false\n",
            ),
        ],
    );
    let file = h.data.join("in/events.jsonl");
    ok(
        &h,
        &[
            "work",
            "feed",
            "add",
            file.to_str().unwrap(),
            "--plugin",
            "acme",
        ],
    );
    assert_eq!(event(&h, "acme:doc-7")["triage"], "fyi");
    assert_eq!(event(&h, "acme:doc-7")["origin"], "plugin:acme");
    assert_eq!(event(&h, "acme:cal-9")["personal"], true);
    let bad = h.data.join("in/bad.jsonl");
    fs::write(
        &bad,
        format!("{lines}{{\"id\":\"x\",\"title\":\"no time\"}}\n"),
    )
    .unwrap();
    let before = text(&h, "work/feed/events.jsonl");
    let out = run(
        &h,
        &[
            "work",
            "feed",
            "add",
            bad.to_str().unwrap(),
            "--plugin",
            "acme",
        ],
    );
    assert_eq!(out.code, Some(2), "{out:?}");
    assert!(format!("{out:?}").contains("line 3: missing at"), "{out:?}");
    assert_eq!(text(&h, "work/feed/events.jsonl"), before);
    ok(&h, &["plugin", "remove", "acme", "--purge-data"]);
    for rel in ["work/feed/events.jsonl", "work/feed/originals.jsonl"] {
        assert!(!text(&h, rel).contains("acme:"), "{rel}");
    }
}

#[test]
fn originals_are_dropped_after_the_kept_days_and_the_analysis_stays() {
    let lines = concat!(
        r#"{"id":"old-1","at":"2026-10-10T10:00:00Z","title":"Old ask","text":"old text"}"#,
        "\n",
        r#"{"id":"new-1","at":"2026-10-21T10:00:00Z","title":"New ask","text":"new text"}"#,
        "\n",
    );
    let h = home(false, &[("in/events.jsonl", lines)]);
    fs::write(
        h.data.join("settings.yaml"),
        "timezone: America/Toronto\nfeed_keep_days: 1\n",
    )
    .unwrap();
    let file = h.data.join("in/events.jsonl");
    ok(&h, &["work", "feed", "add", file.to_str().unwrap()]);
    let originals = text(&h, "work/feed/originals.jsonl");
    assert!(originals.contains("new text") && !originals.contains("old text"));
    assert_eq!(rows(&h, "work/feed/events.jsonl").len(), 2);
}

#[test]
fn a_plugin_policy_blocks_a_feed_connector() {
    let h = home(
        false,
        &[
            (
                "plugins.lock.json",
                r#"{"plugins":{"acme":{"commands":[],"exec_allowed":false,"extends":null,"first_installed_at":"2026-10-01T09:00:00+00:00","installed_at":"2026-10-01T09:00:00+00:00","local_path":"/synthetic/p","name":"acme","origin":"plugin:acme","source":"local-folder","tree_sha256":"11ac8f1c619944e0103f18ddf3b0dbd4aa7050f4505205f77cc2d1ccd64de659","version":"1"}}}"#,
            ),
            (
                "plugins/acme/careerbrew-plugin.yaml",
                "name: acme\nversion: '1'\npolicy:\n  agent_may_read_business: true\n  allowed_connectors: [slack]\n",
            ),
        ],
    );
    let out = run(&h, &["work", "feed", "pull"]);
    assert_eq!(out.code, Some(1), "{out:?}");
    assert!(out.stdout.contains("2 error(s)"), "{out:?}");
    assert_eq!(
        out.stdout.matches("not allowed by plugin policy").count(),
        2,
        "{out:?}"
    );
}

#[test]
fn a_marked_page_leaves_the_day_log() {
    let h = home(false, &[]);
    ok(&h, &["work", "feed", "pull"]);
    ok(&h, &["work", "feed", "cycle", "--require", "pagerduty"]);
    // The log and its PM lines, with no connector to read.
    let log = || {
        fs::write(h.data.join("work/connectors.yaml"), r#"{"connectors":[]}"#).unwrap();
        ok(&h, &["day", "log"]);
        fs::write(h.data.join("work/connectors.yaml"), CONNECTORS).unwrap();
        text(&h, "day/log-2026-10-21.md").to_lowercase()
    };
    const PAGE: &str = "acknowledged page: checkout latency";
    let before = log();
    assert!(before.contains(PAGE), "{before}");
    ok(&h, &["work", "feed", "mark", "pagerduty:R1ACK", "personal"]);
    let marked = log();
    assert!(!marked.contains(PAGE), "{marked}");
}

#[test]
fn the_pagerduty_token_check_names_the_user() {
    let h = home(false, &[]);
    let out = ok(&h, &["connect", "pagerduty", "--ref", "env:CB_TEST_TOKEN"]);
    assert!(
        out.stdout.contains("pagerduty: token works for Test User"),
        "{out:?}"
    );
    assert!(!h.data.join("work/feed/events.jsonl").exists());
}

#[test]
fn a_private_calendar_entry_is_personal_and_busy() {
    let ics = "BEGIN:VCALENDAR\nVERSION:2.0\nBEGIN:VEVENT\nUID:1\nDTSTART:20261021T140000Z\nDTEND:20261021T150000Z\nSUMMARY:Physio\nCLASS:PRIVATE\nEND:VEVENT\nEND:VCALENDAR\n";
    let day = "2026-10-21".parse().unwrap();
    let zone = careerbrew_sources::calendar::zone("UTC").unwrap();
    let events = careerbrew_sources::calendar::parse_ics(ics, day, zone, &[]).unwrap();
    assert_eq!(events.len(), 1);
    assert!(events[0].personal && events[0].busy);
}

fn collected_feed_day(rules: &[(&str, &str)]) -> Home {
    let mut files = vec![
        (
            "day/calendars.yaml",
            "calendars:\n- {kind: graph, token: 'env:CB_TEST_TOKEN'}\n",
        ),
        (
            "settings.yaml",
            "timezone: America/Toronto\nrun_pages: false\n",
        ),
    ];
    files.extend_from_slice(rules);
    let mut h = home(false, &files);
    native_checkout(&mut h);
    ok(&h, &["work", "feed", "pull"]);
    ok(&h, &["day", "watch", "once"]);
    h
}

fn workday_report(h: &Home) -> Value {
    let out = ok(h, &["__web-daylog"]);
    serde_json::from_str(&out.stdout).unwrap()
}

#[test]
fn collection_keeps_personal_time_busy_and_out_of_evidence_and_pm() {
    let rules = concat!(
        "rules:\n",
        "- {name: family, when: {source: slack, text: [dentist]}, personal: true}\n",
        "- {name: personal-time, when: {source: outlook, text: ['Sprint planning']}, personal: true}\n",
    );
    let h = collected_feed_day(&[("work/feed-rules.yaml", rules)]);
    assert_eq!(event(&h, PERSONAL)["personal_by"], "rule:family");
    assert_eq!(
        event(&h, "outlook:EVC")["personal_by"],
        "rule:personal-time"
    );
    assert_eq!(event(&h, "outlook:EVB")["personal_by"], "source");
    let results = rows(&h, "day/2026-10-21.jsonl");
    for id in ["outlook:EVC", "outlook:EVB"] {
        let row = results.iter().find(|row| row["ref"] == id).unwrap();
        assert_eq!(row["personal"], true, "{row}");
    }

    let evidence = evidence_ids(&h);
    for id in ["slack:1792596000.000500", PERSONAL, "outlook:EVB"] {
        assert!(!evidence.iter().any(|found| found == id), "{evidence:?}");
    }
    assert!(evidence.iter().any(|id| id == "pagerduty:R1ACK"));

    ok(&h, &["day", "plan", "--date", "2026-10-21"]);
    let plan: Value = serde_json::from_str(&text(&h, "day/plan-2026-10-21.json")).unwrap();
    for (title, start, end) in [
        ("Sprint planning", "10:00", "11:00"),
        ("Dentist", "14:30", "15:30"),
    ] {
        let slot = plan["meetings"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["title"] == title)
            .unwrap();
        assert_eq!(&slot["start"].as_str().unwrap()[11..16], start);
        assert_eq!(&slot["end"].as_str().unwrap()[11..16], end);
    }

    let report = workday_report(&h);
    let pm = report["pm"]["body"].as_str().unwrap().to_lowercase();
    assert!(pm.contains("acknowledged page: checkout latency"), "{pm}");
    assert!(pm.contains("led design review"), "{pm}");
    assert!(
        !pm.contains("dentist") && !pm.contains("sprint planning"),
        "{pm}"
    );
    assert_eq!(
        report["log"]["done"]["Meetings"],
        serde_json::json!(["Design review"])
    );
    let markdown = report["markdown"].as_str().unwrap();
    assert!(
        !markdown.contains("Dentist") && !markdown.contains("Sprint planning"),
        "{markdown}"
    );
}

#[test]
fn the_log_and_pm_draft_keep_work_and_hide_private_and_marked_results() {
    let h = collected_feed_day(&[]);
    let before = workday_report(&h);
    let pm = before["pm"]["body"].as_str().unwrap().to_lowercase();
    assert!(pm.contains("led design review"), "{pm}");
    assert!(pm.contains("1 meeting"), "{pm}");
    assert!(pm.contains("4 shout-outs in slack"), "{pm}");
    assert!(pm.contains("acknowledged page: checkout latency"), "{pm}");
    assert!(!pm.contains("dentist"), "{pm}");
    assert_eq!(
        before["log"]["done"]["Meetings"],
        serde_json::json!(["Sprint planning", "Design review"])
    );

    ok(&h, &["work", "feed", "mark", PERSONAL, "personal"]);
    ok(&h, &["work", "feed", "mark", "outlook:EVC", "personal"]);
    let after = workday_report(&h);
    let pm = after["pm"]["body"].as_str().unwrap().to_lowercase();
    assert!(pm.contains("led design review"), "{pm}");
    assert!(pm.contains("3 shout-outs in slack"), "{pm}");
    assert!(!pm.contains("1 meeting") && !pm.contains("dentist"), "{pm}");
    assert_eq!(
        after["log"]["done"]["Meetings"],
        serde_json::json!(["Design review"])
    );
    assert!(!after["markdown"]
        .as_str()
        .unwrap()
        .contains("Sprint planning"));
    assert!(!after["markdown"].as_str().unwrap().contains("Dentist"));
}
