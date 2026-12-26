//! `day inbox` in a home with a feed rules file (#1835): the owner's rules
//! decide which feed rule the marks suggest, each compared with Python.
mod common;
#[path = "common/oracle.rs"]
mod oracle;

use common::*;
use oracle::{assert_same, prepare_setup};

const NOW: &str = "2026-10-21T16:00:00+00:00";
const PLAIN: (&str, &str) = (".plaintext", "");
const RULES: &str = "work/feed-rules.yaml";

/// Three asks of one channel marked not-ask, and three of one sender marked
/// personal: with no owner rule, two feed rules are proposed.
const MARKED: (&str, &str) = (
    "work/feed/events.jsonl",
    concat!(
        r#"{"id":"slack:C1:0","source":"slack","kind":"message","at":"2026-10-21T14:00:00+00:00","channel":"release-bot","title":"one","ask_mark":"not-ask"}"#,
        "\n",
        r#"{"id":"slack:C1:1","source":"slack","kind":"message","at":"2026-10-21T14:01:00+00:00","channel":"release-bot","title":"two","ask_mark":"not-ask"}"#,
        "\n",
        r#"{"id":"slack:C1:2","source":"slack","kind":"message","at":"2026-10-21T14:02:00+00:00","channel":"release-bot","title":"three","ask_mark":"not-ask"}"#,
        "\n",
        r#"{"id":"slack:D1:0","source":"slack","kind":"dm","at":"2026-10-21T14:03:00+00:00","from":"Sample Person","title":"four","marked":true}"#,
        "\n",
        r#"{"id":"slack:D1:1","source":"slack","kind":"dm","at":"2026-10-21T14:04:00+00:00","from":"Sample Person","title":"five","marked":true}"#,
        "\n",
        r#"{"id":"slack:D1:2","source":"slack","kind":"dm","at":"2026-10-21T14:05:00+00:00","from":"Sample Person","title":"six","marked":true}"#,
        "\n",
    ),
);

/// The kept texts of one ask of each proposed rule, so that accept has events
/// to sort again.
const ORIGINALS: (&str, &str) = (
    "work/feed/originals.jsonl",
    concat!(
        r#"{"id":"slack:C1:0","at":"2026-10-21T14:00:00+00:00","text":"can you check the synthetic build?"}"#,
        "\n",
        r#"{"id":"slack:D1:0","at":"2026-10-21T14:03:00+00:00","text":"can you read the synthetic note?"}"#,
        "\n",
    ),
);

fn home(id: &'static str, rules: &'static str) -> Home {
    strict(NOW);
    let files = vec![PLAIN, MARKED, (RULES, rules)];
    let mut home = prepare_setup(&Setup {
        id,
        cli: &[],
        files: Box::leak(files.into_boxed_slice()),
    });
    // The console script must run the binary built here, not an older one.
    native_checkout(&mut home);
    home
}

/// Serve `day inbox` as Python does, then give the kinds of the proposed
/// feed rules: `not-ask` and `personal`.
fn proposed(id: &'static str, rules: &'static str) -> Vec<String> {
    let h = home(id, rules);
    assert_same(&h, &["day", "inbox"], true, id);
    let got = observe(&h, &["day", "inbox"], &Side::Native);
    assert_eq!(got.code, Some(0), "{id}: {}", got.stdout);
    let text = std::fs::read_to_string(h.data.join("day/inbox.json")).unwrap();
    let saved: serde_json::Value = serde_json::from_str(&text).unwrap();
    let mut kinds: Vec<String> = saved["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| item["kind"] == "feed-rule")
        .map(|item| item["data"]["rule"]["name"].as_str().unwrap().to_owned())
        .collect();
    kinds.sort();
    kinds
}

const BOTH: [&str; 2] = ["not-ask-channel-release-bot", "personal-from-sample-person"];

#[test]
fn a_broken_rules_file_never_breaks_the_inbox() {
    // The same marks propose both rules when the file holds no rule.
    assert_eq!(proposed("rules-none", "rules: []\n"), BOTH);
    let broken = "rules: [{when: {chanel: x}, triage: noise}]";
    assert_eq!(proposed("rules-broken", broken), [""; 0]);
}

#[test]
fn an_owner_rule_for_a_place_stops_the_same_proposal() {
    let channel = "rules:\n- {when: {source: slack, channel: 'Release-*'}, triage: fyi}\n";
    assert_eq!(proposed("rules-channel", channel), [BOTH[1]]);
    let sender = "rules:\n- {when: {from: [sample person]}, personal: true}\n";
    assert_eq!(proposed("rules-sender", sender), [BOTH[0]]);
    // Another action or another source covers nothing.
    let noise = "rules:\n- {when: {channel: release-bot}, triage: noise}\n";
    assert_eq!(proposed("rules-noise", noise), BOTH);
    let mail = "rules:\n- {when: {source: mail, channel: release-bot}, triage: fyi}\n";
    assert_eq!(proposed("rules-mail", mail), BOTH);
    // A name that is not text and an empty `when` are rules Python takes.
    let odd = "rules:\n- {name: 5, when: null, triage: noise}\n- {when: {channel: release-bot}, triage: fyi}\n";
    assert_eq!(proposed("rules-odd-name", odd), [BOTH[1]]);
}

#[test]
fn a_file_with_no_list_of_rules_reads_as_python_reads_it() {
    for (id, text) in [
        ("rules-empty-file", ""),
        ("rules-comment", "# no rule yet\n"),
        ("rules-empty-map", "{}\n"),
        ("rules-other-key", "note: later\n"),
    ] {
        assert_eq!(proposed(id, text), BOTH, "{id}");
    }
    for (id, text) in [
        ("rules-null", "rules: null\n"),
        ("rules-text", "rules: later\n"),
        ("rules-top-list", "- one\n"),
        (
            "rules-number-value",
            "rules:\n- {when: {channel: 5}, triage: fyi}\n",
        ),
        ("rules-no-action", "rules:\n- {when: {channel: x}}\n"),
    ] {
        assert_eq!(proposed(id, text), [""; 0], "{id}");
    }
}

#[test]
fn a_rules_file_that_is_not_yaml_stops_before_writes() {
    let h = home("rules-not-yaml", "rules: [");
    restore(&h);
    assert_damage(&h,&["day","inbox"],"error: work/feed-rules.yaml, line 1: invalid rules YAML (fix: restore it from a backup). Nothing was changed.");
    std::fs::write(h.data.join(RULES), "rules: []").unwrap();
    assert_eq!(
        observe_current(&h, &["day", "inbox"], &Side::Native).code,
        Some(0)
    );
}

#[test]
fn a_rules_file_with_a_repeated_key_takes_the_last_value() {
    // `noise` wins, so the rule covers neither proposal.
    let twice = "rules:\n- {when: {channel: x}, triage: fyi, triage: noise}\n";
    assert_eq!(proposed("rules-repeated-key", twice), BOTH);
}

/// A merge key, a key written twice and an alias read as PyYAML reads them
/// (#1835).
#[test]
fn a_rules_file_in_rare_yaml_reads_as_python_reads_it() {
    let one = &BOTH[1..];
    for (id, text, want) in [
        (
            "rules-merge-when",
            "base: &base {channel: release-bot}\nrules:\n- {when: {<<: *base, source: slack}, triage: fyi}\n",
            one,
        ),
        (
            "rules-merge-rule",
            "base: &base {triage: fyi}\nrules:\n- {<<: *base, when: {channel: release-bot}}\n",
            one,
        ),
        (
            "rules-twice-when",
            "rules:\n- {when: {channel: alerts, channel: release-bot}, triage: fyi}\n",
            one,
        ),
        // PyYAML keeps the second list, and it is empty.
        (
            "rules-twice-list",
            "rules: [{when: {channel: release-bot}, triage: fyi}]\nrules: []\n",
            &BOTH[..],
        ),
        (
            "rules-alias",
            "action: &action fyi\nrules:\n- {when: {channel: release-bot}, triage: *action}\n",
            one,
        ),
    ] {
        assert_eq!(proposed(id, text), want, "{id}");
    }
}

/// A rare file whose value JSON cannot hold stays with Python.
#[test]
fn rare_metadata_does_not_change_rules() {
    for (id, text) in [
        (
            "rules-rare-date",
            "base: &base {channel: release-bot}\nsince: 2026-01-01\nrules:\n- {when: {<<: *base}, triage: fyi}\n",
        ),
        (
            "rules-rare-number-key",
            "base: &base {channel: release-bot}\n1: note\nrules:\n- {when: {<<: *base}, triage: fyi}\n",
        ),
        (
            "rules-rare-huge-number",
            "base: &base {channel: release-bot}\ncount: 99999999999999999999\nrules:\n- {when: {<<: *base}, triage: fyi}\n",
        ),
        (
            "rules-tab-indent",
            "rules:\n\t- {when: {channel: release-bot}, triage: fyi}\n",
        ),
    ] {
        let h=home(id,text);
        restore(&h);
        if id=="rules-tab-indent" {
            assert_damage(&h,&["day","inbox"],"error: work/feed-rules.yaml, line 2: invalid rules YAML (fix: restore it from a backup). Nothing was changed.");
        } else {
            let seen=observe_current(&h,&["day","inbox"],&Side::Native);
            assert_eq!(seen.code,Some(0),"{id}");
            restore(&h);
            std::fs::write(h.data.join(RULES),"rules: [{when: {channel: release-bot}, triage: fyi}]").unwrap();
            assert_eq!(seen.stdout,observe_current(&h,&["day","inbox"],&Side::Native).stdout);
        }
    }
}

/// A home where Python proposed the feed rules, and the id of the first one.
fn open_proposal(id: &'static str, text: &'static str) -> (Home, String) {
    let files = vec![PLAIN, MARKED, ORIGINALS, (RULES, text)];
    let mut h = prepare_setup(&Setup {
        id,
        cli: &[&["day", "inbox"]],
        files: Box::leak(files.into_boxed_slice()),
    });
    native_checkout(&mut h);
    let inbox = std::fs::read_to_string(h.data.join("day/inbox.json")).unwrap();
    let inbox: serde_json::Value = serde_json::from_str(&inbox).unwrap();
    let rule = inbox["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["kind"] == "feed-rule")
        .unwrap();
    let rule = rule["id"].as_str().unwrap().to_owned();
    (h, rule)
}

/// `day accept` writes the proposed rule into a rules file in rare YAML and
/// keeps the owner's text, as Python does.
#[test]
fn accept_keeps_a_rules_file_in_rare_yaml_as_python_does() {
    strict(NOW);
    for (id, text) in [
        (
            "accept-merge",
            "# my rules\nbase: &base {source: pagerduty}\nrules:\n  - {when: {<<: *base}, triage: noise}\n",
        ),
        (
            "accept-alias",
            "# my rules\nquiet: &quiet noise\nrules:\n- {when: {source: pagerduty}, triage: *quiet}\n",
        ),
    ] {
        let (h, rule) = open_proposal(id, text);
        assert_same(&h, &["day", "accept", &rule], true, id);
    }
}

/// A merge key in an inline list cannot take the new rule, so Python runs
/// `day accept`, and native leaves no new lock file behind.
#[test]
fn accept_hands_over_an_inline_list_before_it_takes_the_feed_lock() {
    strict(NOW);
    let id = "accept-inline";
    let (h, rule) = open_proposal(
        id,
        "base: &base {source: pagerduty}\nrules: [{when: {<<: *base}, triage: noise}]\n",
    );
    let lock = h.data.join("work/feed/.lock");
    assert!(!lock.exists(), "the setup must hold no feed lock");
    assert_refused(&h, &["day", "accept", &rule], id);
    assert!(!lock.exists(), "native left a lock file behind");
}
