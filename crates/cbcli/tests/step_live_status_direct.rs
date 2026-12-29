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
use oracle::{answer, assert_same, prepare_setup, start};
use serde_json::json;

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
fn adapter_status_without_a_direct_cycle() {
    strict(NOW);
    let files = cycled("2026-11-20T08:57:00+00:00", "healthy", true);
    let home = prepare_setup(&Setup {
        id: "adapter-status",
        cli: &[],
        files: Box::leak(Box::new(files)),
    });
    like_python(&home, "US-97 adapter status after a cycle");
}

#[test]
fn invalid_kind_leaves_live_stopped() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "invalid-live-kind",
        cli: &[],
        files: &[(
            "bad.yaml",
            "sources: [{name: chat, kind: pager, adapter: file, inbox: x}]\n",
        )],
    });
    let path = home.data.join("bad.yaml");
    let args = ["work", "live", "start", "--sources", path.to_str().unwrap()];
    let (got, _) = oracle::compare_live(&home, &args, true, "US-97 bad source kind");
    assert_eq!(got.code, Some(2));
    assert!(!home.data.join(SOURCES).exists());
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
        "{limit: 1.5, big: 1.0e+22, neg: -0.0, whole: 2.0}",
        // Python reads an empty value of any type as `{}`.
        "[]",
        "0",
        "''",
    ] {
        let yaml = leak(format!("{NULL_INBOX}  pull: {pull}\n"));
        like_python(&home(&[(SOURCES, yaml), state, cycles]), pull);
    }
}

/// The receipt is bound to Python's identity of a `pull` with decimal
/// numbers, so the source is healthy only when the port writes them alike.
/// Python: `src/careerbrew/work/live.py:310` (`_identity`).
#[test]
fn a_pull_with_decimal_numbers_keeps_its_identity() {
    strict(NOW);
    const FLOAT_BINDING: &str = "bd98d63d2a9eab0520c4c5ecbfcad93658cff2626fa76d88553e951f66e6acd1";
    let yaml = leak(format!(
        "{NULL_INBOX}  pull: {{limit: 1.5, big: 1.0e+22, neg: -0.0, whole: 2.0, small: 1.0e-7}}\n"
    ));
    let state = leak(format!(
        r#"{{"running": true, "checked_at": "2026-11-20T08:59:30+00:00", "validated": {{"chat": {{"identity": "{FLOAT_BINDING}", "acquired_at": "2026-11-20T08:59:00+00:00"}}}}}}"#
    ));
    like_python(&home(&[(SOURCES, yaml), (STATE, state)]), "float identity");
}

/// A whole number past 64 bits keeps every digit in Python's identity.
/// Python: `src/careerbrew/work/live.py:316` (`json.dumps`).
#[test]
fn a_big_whole_number_in_a_pull_keeps_the_identity() {
    strict(NOW);
    const BIG_BINDING: &str = "8ba2b224f8e7d23a15f664cc591ff253ea4603d30dfd2a86f57f08e22475945e";
    let yaml = leak(format!(
        "{NULL_INBOX}  pull: {{n: 9223372036854775808, m: -123456789012345678901234567890}}\n"
    ));
    let state = leak(format!(
        r#"{{"running": true, "checked_at": "2026-11-20T08:59:30+00:00", "validated": {{"chat": {{"identity": "{BIG_BINDING}", "acquired_at": "2026-11-20T08:59:00+00:00"}}}}}}"#
    ));
    like_python(&home(&[(SOURCES, yaml), (STATE, state)]), "big identity");
}

/// The identity of `NULL_INBOX` as the status reads it, with its `origin`.
const USER_BINDING: &str = "da4b0761ad466c900489880a5edbf2ab7bb05598c4a994cc407bf62d8c5cab51";

/// The app copies an inbox file's own time, so any year can be saved.
/// Python: `src/careerbrew/work/health.py:29` (`_time`).
#[test]
fn an_inbox_file_time_of_any_year_is_shown_like_python() {
    strict(NOW);
    for at in [
        "1970-01-01T00:00:00+00:00",
        "1999-12-31T23:59:00+00:00",
        "2100-01-01T00:00:00+00:00",
        // Python cannot turn these two into UTC and prints no time.
        "0001-01-01T00:00:00+01:00",
        "9999-12-31T23:59:59-01:00",
    ] {
        let state = leak(format!(
            r#"{{"validated": {{"chat": {{"identity": "{USER_BINDING}", "acquired_at": "{at}"}}}}}}"#
        ));
        like_python(&home(&[(SOURCES, NULL_INBOX), (STATE, state)]), at);
    }
}

/// A pull that is not a mapping: Python stops with a sentence of its own.
/// Python: `src/careerbrew/work/live.py:107` (`check_source`).
#[test]
fn a_pull_that_is_not_a_mapping_is_refused_like_python() {
    strict(NOW);
    for pull in [
        "7",
        "[a]",
        "words",
        "1.5",
        "2026-11-20",
        ".nan",
        ".inf",
        "-.inf",
    ] {
        let yaml = leak(format!("{NULL_INBOX}  pull: {pull}\n"));
        like_python(&home(&[(SOURCES, yaml)]), pull);
    }
}

/// Python: `src/careerbrew/work/live.py:314` (`expanduser`).
#[test]
fn a_named_account_home_is_shown_like_python() {
    strict(NOW);
    let yaml = leak(NULL_INBOX.replace("/dev/null", "~nobody/inbox.json"));
    like_python(&home(&[(SOURCES, yaml)]), "~nobody");
}

/// A receipt bound to the named account's inbox is shown only when the
/// identity expands `~nobody`. That home differs by system, so each known
/// binding is tried and the one of this system must match.
/// Python: `src/careerbrew/work/live.py:315` (`expanduser().resolve()`).
#[test]
fn a_receipt_for_a_named_account_inbox_is_bound() {
    strict(NOW);
    let shown = [
        // `/nonexistent/inbox.json`
        "f26f8c48c1a259795dae3ab01a5242e2376e6d2f4b6ee28c8517746139a5d226",
        // `/private/var/empty/inbox.json`
        "80abfea5acf3df8547b3d32368d5d99e406c495db35709ab03989f0cb3738fd7",
    ]
    .into_iter()
    .filter(|binding| {
        let yaml = leak(NULL_INBOX.replace("/dev/null", "~nobody/inbox.json"));
        let state = leak(format!(
            r#"{{"validated": {{"chat": {{"identity": "{binding}", "acquired_at": "2026-11-20T08:41:07+00:00"}}}}}}"#
        ));
        let home = home(&[(SOURCES, yaml), (STATE, state)]);
        let args = ["work", "live", "status", "--json"];
        let got = observe(&home, &args, &Side::Native);
        got.stdout.contains("08:41:07")
    })
    .count();
    assert_eq!(shown, 1);
}

/// Python stops on `pull: .nan` (`check_source`), so no native cycle runs:
/// the same home with an empty pull is served.
#[test]
fn a_cycle_does_not_run_on_a_pull_that_is_not_a_number() {
    strict(NOW);
    let state = r#"{"running": true, "cycles": 0, "validated": {}, "cursors": {}}"#;
    let args = ["work", "live", "cycle"];
    for pull in [".nan", ".inf", "{}"] {
        let yaml = leak(format!("{NULL_INBOX}  pull: {pull}\n"));
        let home = home(&[(SOURCES, yaml), (STATE, state)]);
        if pull == "{}" {
            let got = observe(&home, &args, &Side::Native);
            assert_ne!(got.code, Some(64), "{got:?}");
        } else {
            assert_refused_unwritten(&home, &args, pull);
        }
    }
}

/// Python stops on each of these with a traceback: one sentence instead.
/// `json.dumps` at `src/careerbrew/work/live.py:315` cannot write a date, and
/// `expanduser` one line above raises for an unknown account.
#[test]
fn an_input_python_stops_on_is_refused_with_a_sentence() {
    strict(NOW);
    for (id, extra, inbox, fault) in [
        (
            "date",
            "  pull: {since: 2026-11-20}\n",
            "/dev/null",
            "holds a date",
        ),
        (
            "date-time-key",
            "  pull: {2026-11-20 08:00:00: a}\n",
            "/dev/null",
            "holds a date",
        ),
        (
            "mixed-keys",
            "  pull: {1: a, b: c}\n",
            "/dev/null",
            "mixes kinds of key",
        ),
        (
            "unknown-account",
            "",
            "~no-such-account-careerbrew/inbox.json",
            "cannot be resolved",
        ),
    ] {
        let yaml = leak(format!("{}{extra}", NULL_INBOX.replace("/dev/null", inbox)));
        let home = home(&[(SOURCES, yaml)]);
        let args = ["work", "live", "status"];
        let started = start(&home, &args);
        let got = observe(&home, &args, &Side::Native);
        assert_eq!(got.code, Some(2), "{id}: {got:?}");
        assert!(
            got.stdout.starts_with("error: ")
                && got.stdout.contains("work/live-sources.yaml")
                && got.stdout.contains(fault)
                && got.stdout.contains("(fix: "),
            "{id}: {got:?}"
        );
        let stops = answer(&format!("status-stops/{id}"), started, || {
            json!(observe(&home, &args, &Side::Python).code != Some(0))
        });
        assert_eq!(stops, json!(true), "{id}: Python serves it");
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

#[test]
fn status_preserves_mapping_order_and_escapes_nested_text() {
    strict(NOW);
    let state = r#"{
        "cycles": ["a\nb", {"z\nk":"x\ty","a":"b\rc"}],
        "last": {"n": 3, "status": "failed", "at": "now",
                 "not_stored": {"tickets": false, "chat": false}}
    }"#;
    let h = home(&[(STATE, state)]);
    let got = observe(&h, &["work", "live", "status"], &Side::Native);
    assert_eq!(got.code, Some(0), "{got:?}");
    assert_eq!(
        got.stdout.lines().next().unwrap(),
        r#"live feed: stopped; ['a\nb', {'z\nk': 'x\ty', 'a': 'b\rc'}] cycle(s); last 3 failed at now"#
    );
    assert!(
        got.stdout
            .lines()
            .any(|line| line == "  Not stored: tickets, chat"),
        "{got:?}"
    );
    assert_eq!(got.stdout.matches("not_stored").count(), 0);
    let got = observe(&h, &["work", "live", "status", "--json"], &Side::Native);
    assert_eq!(got.code, Some(0));
    let output: serde_json::Value = serde_json::from_str(&got.stdout).unwrap();
    assert_eq!(
        output["last"]["not_stored"],
        json!({"tickets": false, "chat": false})
    );
}

#[test]
fn status_reads_only_the_state_fields_it_uses() {
    strict(NOW);
    let samples: serde_json::Value =
        serde_json::from_str(include_str!("broken_inputs/samples.json")).unwrap();
    let saved = samples[STATE].as_str().unwrap();
    for (old, new) in [
        (r#""cursors": {}"#, r#""cursors": 0"#),
        (r#""cycles": 1"#, r#""cycles": 100000000000000000000"#),
        (r#""cycles": 1"#, r#""cycles": 7"#),
        ("{", r#"{"running": true, "#),
        ("null", "[]"),
        (r#""running": false"#, r#""running": null"#),
        ("false", r#""sample""#),
        (r#""seen": {}"#, r#""seen": []"#),
        (r#""seen": {}, "#, ""),
        ("10:00:00", "08:54:60"),
        ("2026-12-01T10:00:00+00:00", "sample"),
        (r#""validated": {}"#, r#""validated": 0"#),
        ("false", r#""no""#),
        (r#""cycles": 1"#, r#""cycles": "2""#),
        ("{", r#"{"checked_at": [1], "#),
        (r#""cursors": {}"#, r#""cursors": "chat""#),
        (r#""validated": {}"#, r#""validated": {"chat": 1}"#),
    ] {
        let raw = leak(saved.replacen(old, new, 1));
        assert_ne!(raw, saved);
        let input: serde_json::Value = serde_json::from_str(raw).unwrap();
        let h = prepare_setup(&Setup {
            id: "status-state",
            cli: &[],
            files: vec![(".plaintext", ""), (SETTINGS, TOOLS), (STATE, raw)].leak(),
        });
        let got = observe(&h, &["work", "live", "status"], &Side::Native);
        assert_eq!(got.code, Some(0), "{raw}: {got:?}");
        let running = if input["running"].is_null() || input["running"] == false {
            "stopped"
        } else {
            "running"
        };
        let cycles = input["cycles"].to_string();
        assert_eq!(
            got.stdout.lines().next().unwrap(),
            format!(
                "live feed: {running}; {} cycle(s)",
                cycles.trim_matches('"')
            )
        );
        let got = observe(&h, &["work", "live", "status", "--json"], &Side::Native);
        assert_eq!(got.code, Some(0), "{raw}: {got:?}");
        let output: serde_json::Value = serde_json::from_str(&got.stdout).unwrap();
        for key in ["running", "cycles", "started_at"] {
            assert_eq!(output[key], input[key], "{raw}");
        }
        if input["running"].is_null() {
            assert_eq!(output.get("running"), Some(&serde_json::Value::Null));
        }
        assert_eq!(output["last"], json!({}));
    }
    let h = home(&[(STATE, r#"{"last":{"n":4,"status":"failed","at":null}}"#)]);
    let got = observe(&h, &["work", "live", "status"], &Side::Native);
    assert_eq!(got.code, Some(0));
    assert!(got.stdout.contains("; last 4 failed at None\n"));
    for (key, raw) in [
        ("last", r#"{"last":{"n":1}}"#),
        ("last", r#"{"last":"sample"}"#),
        ("last", r#"{"last":7}"#),
        ("last", r#"{"last":100000000000000000000}"#),
        ("cursors", r#"{"cursors":"chat"}"#),
        ("validated", r#"{"validated":{"chat":1}}"#),
    ] {
        let h = home(&[(SOURCES, NULL_INBOX), (STATE, raw)]);
        for args in [
            &["work", "live", "status"][..],
            &["work", "live", "status", "--json"][..],
        ] {
            if key == "last" && args.contains(&"--json") {
                let got = observe(&h, args, &Side::Native);
                assert_eq!(got.code, Some(0));
                let input: serde_json::Value = serde_json::from_str(raw).unwrap();
                let output: serde_json::Value = serde_json::from_str(&got.stdout).unwrap();
                assert_eq!(output["last"], input["last"]);
                continue;
            }
            assert_damage(&h, args, &format!("error: work/live/state.json, item 1, key {key}: invalid live status record (fix: restore the file from a backup). Nothing was changed."));
        }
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
