//! `day inbox` in a home with a feed rules file (#1835): the owner's rules
//! decide which feed rule the marks suggest, each compared with Python.
mod common;
#[path = "common/oracle.rs"]
mod oracle;

use common::*;
use oracle::{assert_same, prepare_setup, require_refusal};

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
fn a_rules_file_that_is_not_yaml_goes_to_python() {
    let h = home("rules-not-yaml", "rules: [");
    require_refusal(&h, &["day", "inbox"], "rules-not-yaml");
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
