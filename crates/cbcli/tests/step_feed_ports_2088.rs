//! Five feed cases that went to Python and now run natively (#2088), each
//! against recorded Python answers. All inputs are synthetic.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
use common::*;
use oracle::{assert_same, prepare_setup};

const NOW: &str = "2026-10-21T16:00:00";
const PLAIN: (&str, &str) = (".plaintext", "");
const SETTINGS: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n");
const CONNECTORS: (&str, &str) = (
    "work/connectors.yaml",
    "connectors:\n- {kind: slack, token: 'env:CB_TEST_TOKEN'}\n- {kind: pagerduty, token: 'env:CB_TEST_TOKEN'}\n",
);
const PAGERDUTY: &str = "connectors:\n- {kind: pagerduty, token: 'env:CB_TEST_TOKEN'}\n";
const RECORDED: &[(&str, &str)] = &[
    (
        "slack.com/api_auth.test.json",
        include_str!("../../../tests/fixtures/http/feed/slack.com/api_auth.test.json"),
    ),
    (
        "slack.com/api_search.messages.json",
        include_str!("../../../tests/fixtures/http/feed/slack.com/api_search.messages.json"),
    ),
    (
        "slack.com/api_conversations.replies.json",
        include_str!("../../../tests/fixtures/http/feed/slack.com/api_conversations.replies.json"),
    ),
    (
        "api.pagerduty.com/users_me.json",
        include_str!("../../../tests/fixtures/http/feed/api.pagerduty.com/users_me.json"),
    ),
    (
        "api.pagerduty.com/incidents.json",
        include_str!("../../../tests/fixtures/http/feed/api.pagerduty.com/incidents.json"),
    ),
    (
        "api.pagerduty.com/users_PME1_log_entries.json",
        include_str!(
            "../../../tests/fixtures/http/feed/api.pagerduty.com/users_PME1_log_entries.json"
        ),
    ),
];

fn home(id: &str, files: &[(&'static str, &'static str)]) -> Home {
    strict(NOW);
    let mut all = vec![PLAIN, SETTINGS];
    all.extend_from_slice(files);
    prepare_setup(&Setup {
        id: Box::leak(id.to_owned().into_boxed_str()),
        cli: &[],
        files: Box::leak(all.into_boxed_slice()),
    })
}

/// A home whose Slack and PagerDuty connectors read the recorded answers.
fn connected(id: &str, files: &[(&'static str, &'static str)]) -> Home {
    let mut all = files.to_vec();
    if !all.iter().any(|(rel, _)| *rel == CONNECTORS.0) {
        all.push(CONNECTORS);
    }
    let mut h = home(id, &all);
    let dir = h._dir.path().join("fixtures");
    for (rel, text) in RECORDED {
        let path = dir.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    with_env(&mut h, "CAREERBREW_HTTP_FIXTURES", dir.to_str().unwrap());
    with_env(&mut h, "CB_TEST_TOKEN", "test-token-not-real");
    with_env(&mut h, "CAREERBREW_NOTIFY", "off");
    h
}

fn text(h: &Home, rel: &str) -> String {
    std::fs::read_to_string(h.data.join(rel)).unwrap_or_default()
}

#[test]
fn a_line_with_no_id_time_or_title_is_named_and_nothing_is_written() {
    let cases: &[(&str, &'static str)] = &[
        ("no-id", "{\"at\":\"2026-10-21T10:00:00Z\",\"title\":\"A\"}\n"),
        (
            "no-time-after-a-good-line",
            "{\"id\":\"a\",\"at\":\"2026-10-21T10:00:00Z\",\"title\":\"A\"}\n\n{\"id\":\"b\",\"title\":\"B\"}\n{\n",
        ),
        (
            "blank-title",
            "{\"id\":\"a\",\"at\":\"2026-10-21T10:00:00Z\",\"title\":\"  \"}\n",
        ),
        (
            "false-values",
            "{\"id\":false,\"at\":0,\"title\":[],\"source\":false}\n",
        ),
        ("no-object", "[1, 2]\n"),
    ];
    for &(case, lines) in cases {
        for source in [&[][..], &["--source", "mail"][..]] {
            let h = home(
                &format!("2088-add-{case}-{}", source.len()),
                &[("in/events.jsonl", lines)],
            );
            let file = h.data.join("in/events.jsonl");
            let mut args = vec!["work", "feed", "add", file.to_str().unwrap()];
            args.extend_from_slice(source);
            restore(&h);
            let (line, key) = match case {
                "no-time-after-a-good-line" => (3, "at"),
                "blank-title" => (1, "title"),
                _ => (1, "id"),
            };
            assert_damage(&h,&args,&format!("error: in/events.jsonl, line {line}: key {key} is missing or empty (fix: supply id, at and title). Nothing was changed."));
            assert!(!h.data.join("work/feed/events.jsonl").exists(), "{case}");
        }
    }
}

/// Python's `_utc` quotes the bad time with `!r`, in single quotes.
#[test]
fn a_bad_time_is_quoted_as_python_quotes_it() {
    let error = careerbrew_feed::feed::utc(&serde_json::json!("yesterday")).unwrap_err();
    assert_eq!(
        error.message,
        "at 'yesterday' is not an ISO time such as 2026-10-21T14:03:00Z"
    );
}

/// Python stores the `str` of a number id or title, and reads a number time
/// as its text: `20261021` is a date, `5` is refused.
#[test]
fn a_number_in_a_line_is_stored_as_python_prints_it() {
    let cases: &[(&str, &'static str)] = &[
        (
            "whole",
            "{\"id\":42,\"at\":\"2026-10-21T10:00:00Z\",\"title\":-7}\n",
        ),
        (
            "decimal-and-large",
            "{\"id\":100000000000000000000,\"at\":\"2026-10-21T10:00:00Z\",\"title\":2.5}\n{\"id\":1.5,\"at\":\"2026-10-21T11:00:00Z\",\"title\":1e+20}\n",
        ),
        ("date-as-number", "{\"id\":\"a\",\"at\":20261021,\"title\":\"A\"}\n"),
        ("short-time", "{\"id\":\"a\",\"at\":5,\"title\":\"A\"}\n"),
        ("decimal-time", "{\"id\":\"a\",\"at\":1.5,\"title\":\"A\"}\n"),
        (
            "bad-time-after-a-good-line",
            "{\"id\":\"a\",\"at\":\"2026-10-21T10:00:00Z\",\"title\":\"A\"}\n{\"id\":\"b\",\"at\":\"next week\",\"title\":\"B\"}\n",
        ),
    ];
    for &(case, lines) in cases {
        let h = home(
            &format!("2088-number-{case}"),
            &[("in/events.jsonl", lines)],
        );
        let file = h.data.join("in/events.jsonl");
        let args = ["work", "feed", "add", file.to_str().unwrap()];
        if matches!(
            case,
            "short-time" | "decimal-time" | "bad-time-after-a-good-line"
        ) {
            restore(&h);
            let line = if case == "bad-time-after-a-good-line" {
                2
            } else {
                1
            };
            assert_damage(&h,&args,&format!("error: in/events.jsonl, line {line}: key at is not an ISO time (fix: write at as 2026-10-21T14:03:00Z). Nothing was changed."));
        } else {
            assert_same(&h, &args, true, case);
        }
    }
}

/// Name the first invalid field without echoing the source.
#[test]
fn a_bad_source_before_a_bad_time_names_only_the_key() {
    let line = "{\"id\":\"a\",\"at\":\"next week\",\"title\":\"A\",\"source\":\"Team Chat\"}\n";
    let h = home("2088-bad-source-and-time", &[("in/events.jsonl", line)]);
    let file = h.data.join("in/events.jsonl");
    let args = ["work", "feed", "add", file.to_str().unwrap()];
    restore(&h);
    assert_damage(&h,&args,"error: in/events.jsonl, line 1: key source is invalid (fix: use a short lowercase name). Nothing was changed.");
}

#[test]
fn malformed_json_stops_the_whole_feed_import() {
    let h = home(
        "2088-malformed-tail",
        &[(
            "in/events.jsonl",
            concat!(
                r#"{"id":"event","at":"2026-10-21T10:00:00Z","title":"Draft"}"#,
                "\n{\n",
            ),
        )],
    );
    restore(&h);
    let file = h.data.join("in/events.jsonl");
    assert_damage(
        &h,
        &["work", "feed", "add", file.to_str().unwrap(), "--source", "chat"],
        "error: in/events.jsonl, line 2: invalid JSON (fix: write one JSON object per line with id, at and title). Nothing was changed.",
    );
}

#[test]
fn nested_id_and_title_in_the_same_import_match_python() {
    let h = home(
        "2088-nested-fields",
        &[(
            "in/events.jsonl",
            concat!(
                r#"{"id":{"a":[true, null, 1.50]},"at":"2026-10-21T10:00:00Z","title":"Draft"}"#,
                "\n",
                r#"{"id":"other","at":"2026-10-21T11:00:00Z","title":{"a":[true, null, 1.50]}}"#,
                "\n",
            ),
        )],
    );
    let file = h.data.join("in/events.jsonl");
    let (got, _) = oracle::compare_live(
        &h,
        &["work", "feed", "add", file.to_str().unwrap()],
        true,
        "nested id and title",
    );
    assert_eq!(got.code, Some(0), "{got:?}");
}

/// Python prints these another way than the line writes them.
#[test]
fn feed_fields_use_python_spelling_and_keep_the_original() {
    for (case, id) in [
        ("yes", "true"),
        ("list", "[\"a\"]"),
        ("zeros", "1.50"),
        ("power", "1E3"),
        ("object", r#"{"z":true,"a":[1.50]}"#),
    ] {
        for key in ["id", "title", "kind", "text"] {
            let line = r#"{"id":"event","at":"2026-10-21T10:00:00Z","title":"A","kind":"message","text":"Body"}"#;
            let old = match key {
                "id" => "event",
                "title" => "A",
                "kind" => "message",
                _ => "Body",
            };
            let line = line.replace(&format!("\"{old}\""), id);
            let h = home(
                &format!("2088-{case}-{key}"),
                &[("in/events.jsonl", Box::leak(line.into_boxed_str()))],
            );
            let file = h.data.join("in/events.jsonl");
            let (got, _) = oracle::compare_live(
                &h,
                &["work", "feed", "add", file.to_str().unwrap()],
                true,
                case,
            );
            assert_eq!(got.code, Some(0), "{case} {key}: {got:?}");
        }
    }
}

#[test]
fn a_day_log_runs_beside_the_live_feed_records() {
    let mut h = home(
        "2088-daylog-live",
        &[
            (
                "day/2026-10-21.jsonl",
                "{\"id\":\"pr:1\",\"at\":\"2026-10-21T10:00:00\",\"kind\":\"pr\",\"title\":\"Fixed the checkout retry\",\"source\":\"evidence\",\"origin\":\"user\"}\n",
            ),
            ("work/live/state.json", "{\"sources\": {}}\n"),
            ("work/live/cycles.jsonl", "{\"at\": \"2026-10-21T15:00:00Z\"}\n"),
            ("work/feed/direct-cycle.json", "{}\n"),
            ("work/feed/feed-cycle.json", "{}\n"),
        ],
    );
    // `day log` reads this checkout's knowledge files.
    native_checkout(&mut h);
    assert_same(&h, &["day", "log"], true, "day log with live records");
    assert!(text(&h, "day/log-2026-10-21.md").contains("Fixed the checkout retry"));
}

#[test]
fn a_collect_keeps_out_what_the_owner_marked() {
    let h = connected(
        "2088-collect-marked",
        &[(
            "work/feed/events.jsonl",
            "{\"id\":\"slack:D0PAT:1792596000.000500\",\"source\":\"slack\",\"title\":\"A\",\"at\":\"2026-10-21T15:20:00Z\",\"marked\":true,\"personal\":true}\n\
             {\"id\":\"pagerduty:R1ACK\",\"source\":\"pagerduty\",\"title\":\"B\",\"at\":\"2026-10-21T13:05:00Z\",\"marked\":true,\"personal\":true}\n",
        )],
    );
    assert_same(&h, &["work", "collect"], true, "marked rows");
    let evidence = text(&h, "work/evidence.jsonl");
    assert!(!evidence.contains("1792596000.000500"), "{evidence}");
    assert!(!evidence.contains("pagerduty:R1ACK"), "{evidence}");
    assert!(evidence.contains("pagerduty:R2RES"), "{evidence}");
}

#[test]
fn a_collect_judges_by_the_owner_rules() {
    let h = connected(
        "2088-collect-rules",
        &[
            (
                "work/feed-rules.yaml",
                "rules:\n  - {name: home, when: {text: [dentist], actor: other}, personal: true}\n  - {name: search, when: {source: pagerduty, title: '*search*', status: resolved}, evidence: false}\n  - {name: mates, when: {team: true}, personal: true}\n  - {name: 0, when: , personal: false}\n",
            ),
            ("work/team.yaml", "team:\n- {name: Sam, chat: U0SAM}\n"),
        ],
    );
    assert_same(&h, &["work", "collect"], true, "owner rules");
    let evidence = text(&h, "work/evidence.jsonl");
    // The dentist rule, the search rule and the teammate rule each keep one out.
    for gone in ["1792596000.000500", "pagerduty:R2RES", "1792594800.000300"] {
        assert!(!evidence.contains(gone), "{gone}: {evidence}");
    }
    assert!(evidence.contains("pagerduty:R1ACK"), "{evidence}");
    assert!(evidence.contains("1792591200.000100"), "{evidence}");
}

/// A `<<` merge key in the rules file means what it means to PyYAML (#2088).
#[test]
fn a_rules_file_with_a_merge_key_is_served() {
    // Both values come only through the merge: the resolved search incident
    // becomes a personal row, and no evidence.
    let rules = "base: &b {personal: true, evidence: false}\nrules:\n  - {<<: *b, name: search, when: {source: pagerduty, title: '*search*', status: resolved}}\n";
    for (case, args) in [
        ("pull", &["work", "feed", "pull"][..]),
        ("collect", &["work", "collect"][..]),
    ] {
        // One connector: Python reads two in parallel, so their events come
        // in no fixed order.
        let h = connected(
            &format!("2088-merge-{case}"),
            &[
                ("work/connectors.yaml", PAGERDUTY),
                ("work/feed-rules.yaml", rules),
            ],
        );
        assert_same(&h, args, true, case);
        if case == "pull" {
            let events = text(&h, "work/feed/events.jsonl");
            let row = events
                .lines()
                .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
                .find(|row| row["id"] == "pagerduty:R2RES")
                .expect("the resolved incident");
            assert_eq!(row["personal"], true, "{row}");
        } else {
            let evidence = text(&h, "work/evidence.jsonl");
            assert!(evidence.contains("pagerduty:R1ACK"), "{evidence}");
            assert!(!evidence.contains("pagerduty:R2RES"), "{evidence}");
        }
    }
}

#[test]
fn a_bad_rules_file_is_named_with_the_fix() {
    let cases: &[(&str, &'static str)] = &[
        (
            "when-key",
            "rules:\n  - {when: {chanel: x}, triage: noise}\n",
        ),
        (
            "first-written-key",
            "rules:\n  - {when: {zeta: x, alpha: y}, triage: noise}\n",
        ),
        (
            "triage",
            "rules:\n  - {when: {source: slack}, triage: urgent}\n",
        ),
        ("rule-key", "rules:\n  - {whne: {}, also: 1, triage: fyi}\n"),
        ("not-a-rule", "rules:\n  - just words\n"),
        ("not-a-list", "rules:\n  source: slack\n"),
        ("when-form", "rules:\n  - {when: [slack], triage: fyi}\n"),
        (
            "bool-key",
            "rules:\n  - {when: {to_me: yes please}, triage: fyi}\n",
        ),
        (
            "word-key",
            "rules:\n  - {when: {channel: ['a', '']}, triage: fyi}\n",
        ),
        ("sets-nothing", "rules:\n  - {when: {source: slack}}\n"),
        ("personal-form", "rules:\n  - {personal: 1}\n"),
    ];
    for (case, rules) in cases {
        let h = connected(
            &format!("2088-pull-{case}"),
            &[
                ("work/connectors.yaml", PAGERDUTY),
                ("work/feed-rules.yaml", rules),
            ],
        );
        assert_same(&h, &["work", "feed", "pull"], true, case);
        assert!(!h.data.join("work/feed/events.jsonl").exists(), "{case}");
    }
    for (case, rules) in &cases[..2] {
        let h = connected(
            &format!("2088-collect-{case}"),
            &[("work/feed-rules.yaml", rules)],
        );
        assert_same(&h, &["work", "collect"], true, case);
        assert!(text(&h, "work/evidence.jsonl").is_empty(), "{case}");
    }
}

/// A `when` key that is a number is named as Python names it, natively.
#[test]
fn a_rule_key_that_is_not_text_is_named() {
    let mut h = connected(
        "2088-pull-number-key",
        &[
            ("work/connectors.yaml", PAGERDUTY),
            (
                "work/feed-rules.yaml",
                "rules:\n  - {when: {1: x}, triage: noise}\n",
            ),
        ],
    );
    with_env(&mut h, "CAREERBREW_NATIVE_PYTHON", "/nonexistent/python");
    let got = observe(&h, &["work", "feed", "pull"], &Side::Native);
    assert_eq!(got.code, Some(1), "{got:?}");
    assert!(got.stdout.contains("unknown key 1 in when"), "{got:?}");
    assert!(!h.data.join("work/feed/events.jsonl").exists());
}
