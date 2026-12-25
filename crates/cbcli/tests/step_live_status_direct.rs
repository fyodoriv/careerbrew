//! `work live status` over a saved direct cycle (#1835, #1995): parity with
//! the Python CLI for what a home in daily use saves, and a sentence for what
//! only damage or a hand edit leaves there.
//!
//! Its own suite, so the answers record on Linux.
mod common;
#[allow(dead_code)]
#[path = "common/oracle.rs"]
mod oracle;

use common::*;
use oracle::{assert_same, prepare_setup};

const NOW: &str = "2026-11-20T09:00:00+00:00";
const DIRECT: &str = "work/feed/direct-cycle.json";
const STATE: &str = "work/live/state.json";
const STANDUP: &str = "work/standup.json";
const CYCLES: &str = "work/live/cycles.jsonl";
const SOURCES: &str = "work/live-sources.yaml";
const SETTINGS: &str = "settings.yaml";
const TOOLS: &str = "timezone: Etc/UTC\nfeed_tool_sources:\n- mcp__chat__*=chat\n";
/// `sha256` of the binding that `health.declared` builds for `TOOLS`.
const CHAT_BINDING: &str = "c342f0a1b64800c6982233f4a4650e3fa96274105138f129b7856e284120539f";
/// `sha256` of the binding of the file source below with the inbox `/dev/null`.
const NULL_BINDING: &str = "76f04eb07597ef9700e472bd714133110f6ec7c580b1710c74e9a3c6cea29732";
const NULL_INBOX: &str =
    "sources:\n- name: chat\n  kind: chat\n  required: true\n  adapter: file\n  inbox: /dev/null\n";

fn leak(text: String) -> &'static str {
    Box::leak(text.into_boxed_str())
}

fn receipt() -> &'static str {
    leak(format!(
        r#"{{"cycles": 2, "identity": "{CHAT_BINDING}", "required": ["chat"], "stored": ["chat"], "status": "ok", "checked_at": "2026-11-20T08:59:00+00:00", "acquired": {{"chat": "2026-11-20T08:58:00.012345+00:00"}}, "errors": false, "failed_sources": []}}"#
    ))
}

/// The home that `work feed cycle` leaves, with `changed` files on top.
fn home(changed: &[(&'static str, &'static str)]) -> Home {
    let mut files: Vec<(&'static str, &'static str)> = vec![
        (".plaintext", ""),
        (SETTINGS, TOOLS),
        (DIRECT, receipt()),
        (
            STATE,
            r#"{"attached": {}, "checked_at": "2026-11-20T08:59:00+00:00", "cursors": {}, "cycles": 0, "followed": [], "running": false, "seen": {}, "validated": {}}"#,
        ),
        (
            STANDUP,
            r#"{"rows": [], "groups": [], "saved_at": "2026-11-20T08:30:00+00:00"}"#,
        ),
    ];
    for &(name, text) in changed {
        files.retain(|(have, _)| *have != name);
        files.push((name, text));
    }
    prepare_setup(&Setup {
        id: "status-direct",
        cli: &[],
        files: files.leak(),
    })
}

/// The text and the JSON form, both like Python.
fn like_python(home: &Home, label: &str) {
    for argv in [
        &["work", "live", "status"][..],
        &["work", "live", "status", "--json"][..],
    ] {
        assert_same(home, argv, true, label);
    }
}

/// The state and the cycle log that a running adapter feed saves.
fn cycled(at: &str, health: &str, running: bool) -> [(&'static str, &'static str); 3] {
    let state = format!(
        r#"{{"running": {running}, "started_at": "2026-11-20T08:00:00Z", "cycles": 4, "checked_at": "{at}", "cursors": {{"chat": "c-7"}}, "validated": {{"chat": {{"identity": "{NULL_BINDING}", "acquired_at": "{at}", "fingerprint": "f"}}}}, "last": {{"n": 4, "at": "{at}", "status": "failed", "not_stored": ["chat"], "counts": {{"ask": 1, "noise": 0}}}}}}"#
    );
    let row = |n: u8, actions: &str| {
        format!(
            r#"{{"n": {n}, "at": "{at}", "status": "failed", "not_stored": ["chat"], "actions": [{actions}], "sources": {{"chat": {{"health": "{health}", "stored": true, "age_seconds": 1.5, "source_identity": "{NULL_BINDING}"}}}}}}"#
        )
    };
    let cycles = format!(
        "{}\n\n{}\n",
        row(3, r#""old""#),
        row(4, r#""pull chat again \u00e9 \u2014 now", "second""#)
    );
    [
        (SOURCES, NULL_INBOX),
        (STATE, leak(state)),
        (CYCLES, leak(cycles)),
    ]
}

#[test]
fn saved_cycles_are_shown_like_python() {
    strict(NOW);
    for (label, at, health, running) in [
        (
            "after the receipt, healthy",
            "2026-11-20T08:59:30+00:00",
            "healthy",
            true,
        ),
        (
            "after the receipt, failed",
            "2026-11-20T08:59:30+00:00",
            "error",
            true,
        ),
        (
            "before the receipt",
            "2026-11-20T08:00:00+00:00",
            "error",
            true,
        ),
        ("stopped", "2026-11-20T08:59:30+00:00", "missing", false),
        (
            "in the future",
            "2026-11-20T10:00:00+00:00",
            "healthy",
            true,
        ),
    ] {
        like_python(&home(&cycled(at, health, running)), label);
    }
    // Rows and a last cycle without any source.
    let files = cycled("2026-11-20T08:59:30+00:00", "healthy", true);
    like_python(&home(&files[1..]), "no source");
    like_python(&home(&[(CYCLES, "")]), "empty log");
}

#[test]
fn every_inbox_and_pull_is_shown_like_python() {
    strict(NOW);
    let [_, state, cycles] = cycled("2026-11-20T08:59:30+00:00", "healthy", true);
    for inbox in [
        "inbox.jsonl",
        "./deeper/../inbox.jsonl",
        "/nonexistent/synthetic-inbox.json",
        "~/missing.json",
        "$HOME/inbox.json",
        "/dev",
        // Both of these are the bound `/dev/null`, so the receipt counts.
        "/dev/null/",
        "/dev/../dev/./null",
    ] {
        let yaml = leak(NULL_INBOX.replace("/dev/null", inbox));
        like_python(&home(&[(SOURCES, yaml), state, cycles]), inbox);
    }
    for pull in [
        "{hosts: chat.example.com, days: 7, all: true, none: null}",
        "{deep: [[a], {b: caf\u{e9}}], channels: []}",
    ] {
        let yaml = leak(format!("{NULL_INBOX}  pull: {pull}\n"));
        like_python(&home(&[(SOURCES, yaml), state, cycles]), pull);
    }
}

#[test]
fn any_usable_age_limit_is_shown_like_python() {
    strict(NOW);
    for limit in ["0", "-5", "10081", "1000000000"] {
        let settings = leak(format!("{TOOLS}live_source_max_age_minutes: {limit}\n"));
        like_python(&home(&[(SETTINGS, settings)]), limit);
    }
}

/// Exit 2, one sentence that names the file and the fault, nothing written.
#[test]
fn a_damaged_value_is_refused_with_a_sentence() {
    strict(NOW);
    const KIND: &str = "a field of the wrong type";
    const FORM: &str = "a time that is not YYYY-MM-DDTHH:MM:SS";
    const YEAR: &str = "a time before 2000 or after 2099";
    const LINE: &str = "content that cannot be read";
    let cases: &[(&'static str, &'static str, &str)] = &[
        (DIRECT, r#"{"errors": 0}"#, KIND),
        (DIRECT, r#"{"errors": "no"}"#, KIND),
        (DIRECT, r#"{"status": 1}"#, KIND),
        (DIRECT, r#"{"stored": "chat"}"#, KIND),
        (DIRECT, r#"{"required": null}"#, KIND),
        (DIRECT, r#"{"acquired": ["chat"]}"#, KIND),
        (DIRECT, r#"{"checked_at": 5}"#, KIND),
        (DIRECT, r#"{"checked_at": "2026-11-20"}"#, FORM),
        (DIRECT, r#"{"checked_at": "2026-11-20T08:59:60Z"}"#, FORM),
        (DIRECT, r#"{"checked_at": "2026-11-20T08:59:00z"}"#, FORM),
        (DIRECT, r#"{"checked_at": "2026-11-20t08:59:00Z"}"#, FORM),
        (
            DIRECT,
            r#"{"checked_at": "2026-11-20T08:59:00.123456789Z"}"#,
            FORM,
        ),
        (
            DIRECT,
            "{\"checked_at\": \"2026-11-20T08:59:00\u{2212}05:00\"}",
            FORM,
        ),
        (DIRECT, r#"{"checked_at": "1999-12-31T23:59:00Z"}"#, YEAR),
        (
            DIRECT,
            r#"{"acquired": {"chat": "2100-01-01T00:00:00Z"}}"#,
            YEAR,
        ),
        (STATE, r#"{"running": "no"}"#, KIND),
        (STATE, r#"{"cycles": "2"}"#, KIND),
        (STATE, r#"{"last": null}"#, KIND),
        (STATE, r#"{"last": {"n": 1}}"#, KIND),
        (
            STATE,
            r#"{"last": {"n": 4, "status": "failed", "at": null}}"#,
            KIND,
        ),
        (STATE, r#"{"cursors": "chat"}"#, KIND),
        (STATE, r#"{"checked_at": [1]}"#, KIND),
        (STATE, r#"{"validated": {"chat": 1}}"#, KIND),
        (STANDUP, r#"{"saved_at": 1}"#, KIND),
        (STANDUP, r#"{"saved_at": "yesterday"}"#, FORM),
        (CYCLES, "{\"n\": 1\n", LINE),
        (CYCLES, "[1]\n", KIND),
        (CYCLES, "{\"actions\": \"pull\"}\n", KIND),
        (CYCLES, "{\"sources\": {\"chat\": {\"stored\": 1}}}\n", KIND),
        (CYCLES, "{\"at\": \"then\"}\n", FORM),
        (
            SETTINGS,
            "feed_tool_sources: [mcp__chat__*=chat]\nlive_source_max_age_minutes: '15'\n",
            "live_source_max_age_minutes in settings.yaml",
        ),
        (
            SETTINGS,
            "live_source_max_age_minutes: 99999999999999999999\n",
            "live_source_max_age_minutes in settings.yaml",
        ),
        (
            SETTINGS,
            "live_source_max_age_minutes: 1000000001\n",
            "live_source_max_age_minutes in settings.yaml",
        ),
    ];
    for &(file, text, fault) in cases {
        let home = home(&[(file, text)]);
        for argv in [
            &["work", "live", "status"][..],
            &["work", "live", "status", "--json"][..],
        ] {
            let got = observe(&home, argv, &Side::Native);
            assert_eq!(got.code, Some(2), "{file} {text}: {got:?}");
            assert!(
                got.stdout.starts_with("error: ")
                    && got.stdout.contains(fault)
                    && got.stdout.contains("(fix: "),
                "{file} {text}: {got:?}"
            );
            if !fault.contains(' ') || [KIND, FORM, YEAR, LINE].contains(&fault) {
                assert!(got.stdout.contains(file), "{file} {text}: {got:?}");
            }
            assert!(!got.files.iter().any(|row| row.contains(".cycle.lock")));
        }
    }
}

/// Python reads each of these, so the command hands over before any write.
#[test]
fn a_named_home_and_an_old_inbox_file_go_to_python() {
    strict(NOW);
    for (label, file, text) in [
        (
            "named home",
            SOURCES,
            "sources:\n- name: chat\n  kind: chat\n  adapter: file\n  inbox: ~nobody/inbox.json\n",
        ),
        (
            "old inbox file",
            STATE,
            r#"{"validated": {"chat": {"acquired_at": "1999-12-31T23:59:00+00:00"}}}"#,
        ),
    ] {
        let home = home(&[(file, text)]);
        assert_refused_unwritten(&home, &["work", "live", "status"], label);
    }
}

#[test]
fn a_loop_of_links_is_refused_with_a_sentence() {
    strict(NOW);
    let yaml = leak(NULL_INBOX.replace("/dev/null", "~/loop"));
    let home = home(&[(SOURCES, yaml)]);
    // `observe` rebuilds the home, so the link goes in after it.
    restore(&home);
    std::os::unix::fs::symlink("loop", home.home.join("loop")).unwrap();
    let got = observe_current(&home, &["work", "live", "status"], &Side::Native);
    assert_eq!(got.code, Some(2), "{got:?}");
    assert!(
        got.stdout
            .contains("an inbox in work/live-sources.yaml cannot be resolved (fix: "),
        "{got:?}"
    );
}
