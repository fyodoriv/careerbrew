// Named exception to clippy.toml: a test checks that a written stamp is strict RFC 3339 (#2095).
#![allow(clippy::disallowed_methods)]
//! Settings edits in a home with the initial backup list and a pinned planner.
mod common;
#[path = "common/oracle.rs"]
mod oracle;

use common::{strict, Home, Setup, Side};
use serde_json::{json, Value};
use std::fs;

const NOW: &str = "2001-02-03T04:05:06";
const SETTINGS:&str="# initial choices\nladder: generic-swe\ntarget_level: 'senior'\nbackup_targets: [~/Backups/careerbrew]\nproject_priority: [notes, docs]\ntitle: 'notes: #1 & more!'\n";

fn home(sealed: bool, terms: bool, settings: &str) -> Home {
    let h = oracle::prepare_setup(&Setup {
        id: "initial-settings",
        cli: &[],
        files: &[],
    });
    let snap = h._dir.path().join("snap");
    let root = snap.join("data");
    fs::create_dir_all(&root).unwrap();
    if terms {
        fs::write(
            root.join("sensitive-terms.txt"),
            "settings\npriority\ntelemetry\nbaseline\n",
        )
        .unwrap();
    }
    let raw = if sealed {
        let key =
            careerbrew_vault::synthetic::key_for_data(&root, &snap.join("home/backup.key"), true)
                .unwrap();
        careerbrew_vault::seal(&key, settings.as_bytes()).unwrap()
    } else {
        fs::write(root.join(".plaintext"), "").unwrap();
        settings.as_bytes().to_vec()
    };
    fs::write(root.join("settings.yaml"), raw).unwrap();
    h
}

fn bytes(h: &Home, name: &str) -> Vec<u8> {
    let raw = fs::read(h.data.join(name)).unwrap();
    if raw.starts_with(careerbrew_vault::MAGIC) {
        let key = fs::read_to_string(&h.key).unwrap();
        careerbrew_vault::open(Some(key.trim()), &raw).unwrap()
    } else {
        raw
    }
}

#[test]
fn initial_settings_match_python() {
    strict(NOW);
    for args in [
        &["work", "priority", "show"][..],
        &["work", "priority", "set", "docs", "--rank", "1"],
        &["work", "priority", "remove", "docs"],
        &["config", "set", "serve_port", "8800"],
        &["config", "unset", "ladder"],
        &["telemetry", "off"],
        &["time", "baseline", "pm_update", "12"],
    ] {
        let mut expected = None;
        for (sealed, terms) in [(false, false), (false, true), (true, false), (true, true)] {
            let h = home(sealed, terms, SETTINGS);
            oracle::assert_same(&h, args, true, "initial choices");
            let raw = fs::read(h.data.join("settings.yaml")).unwrap();
            assert_eq!(raw.starts_with(careerbrew_vault::MAGIC), sealed);
            let written = bytes(&h, "settings.yaml");
            if args.last() == Some(&"show") {
                assert_eq!(written, SETTINGS.as_bytes());
            } else {
                assert!(
                    written.starts_with(b"ladder: generic-swe\n") || args[1] == "unset",
                    "{args:?}"
                );
            }
            assert_eq!(expected.get_or_insert_with(|| written.clone()), &written);
        }
    }
}

#[test]
fn config_show_redacts_a_multiline_setting_as_one_row() {
    strict(NOW);
    let h = home(
        false,
        true,
        "pm_report_title: |-
  weekly status
  project priority
",
    );
    let args = ["config", "show"];
    let got = common::observe(&h, &args, &Side::Native);
    assert_eq!(got.code, Some(0), "{got:?}");
    assert!(got.stdout.contains("weekly status\nproject [REDACTED]"));
    assert!(!got.stdout.contains("project priority"));
    if common::repo().join(".venv/bin/python").is_file() {
        assert_eq!(got, common::observe(&h, &args, &Side::Python));
    }
}

#[test]
fn config_writes_windows_settings_as_python_does() {
    strict(NOW);
    let h = home(
        false,
        false,
        "serve_port: 9000\r\nretention: {ratio: 0.5}\r\n",
    );
    for args in [
        &["config", "set", "serve_port", "8800"][..],
        &["config", "unset", "serve_port"],
        &["telemetry", "off"],
    ] {
        let direct = common::observe(&h, args, &Side::Native);
        assert_eq!(direct.code, Some(0), "{direct:?}");
        assert!(!bytes(&h, "settings.yaml").contains(&b'\r'));
        if common::repo().join(".venv/bin/python").is_file() {
            assert_eq!(direct, common::observe(&h, args, &Side::Python));
        }
    }
}

#[test]
fn nested_settings_keep_pyyaml_bytes() {
    strict(NOW);
    let long = "k".repeat(150);
    let text = format!("outer:\n  inner:\n    signed: -23\n    count: 0\n    values: [7, 42, '42']\n  {long}: 1234567890123\n");
    let args = ["config", "set", "serve_port", "8800"];
    let mut reference = None;
    for (sealed, terms) in [(false, false), (false, true), (true, false), (true, true)] {
        let h = home(sealed, terms, &text);
        let (got, _) = oracle::compare_live(&h, &args, true, "nested settings");
        assert_eq!(got.code, Some(0));
        let saved = bytes(&h, "settings.yaml");
        assert_eq!(reference.get_or_insert_with(|| saved.clone()), &saved);
    }
}

#[test]
fn settings_edits_preserve_a_finite_decimal_as_python_does() {
    strict(NOW);
    let h = home(false, false, "x: 1.5\n");
    let args = ["config", "set", "serve_port", "8800"];
    let direct = common::observe(&h, &args, &Side::Native);
    assert_eq!(direct.code, Some(0), "{direct:?}");
    let saved = bytes(&h, "settings.yaml");
    assert_eq!(saved, b"x: 1.5\nserve_port: 8800\n");
    // The replay runs without Python. The regular hosted suite compares both
    // observations and the stored bytes on the same snapshot.
    if common::repo().join(".venv/bin/python").is_file() {
        let python = common::observe(&h, &args, &Side::Python);
        assert_eq!(direct, python);
        assert_eq!(saved, bytes(&h, "settings.yaml"));
    }
}

#[cfg(target_os = "linux")]
#[test]
fn settings_writers_merge_edits_made_while_the_lock_is_held() {
    strict(NOW);
    let h = home(false, false, "ladder: generic-swe\n");
    common::restore(&h);
    let settings = h.data.join("settings.yaml");
    let lock_path = careerbrew_vault::lock::lock_path(&settings);
    let lock = careerbrew_vault::lock::acquire_exact(&lock_path).unwrap();
    let mut cmd = std::process::Command::new(common::BIN);
    common::base(&mut cmd, &h);
    let child = cmd
        .args(["config", "set", "serve_port", "8800"])
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let waiting = common::waiting_on_lock(&child, &lock_path);
    fs::write(&settings, "ladder: generic-swe\nwork_end: '16:30'\n").unwrap();
    drop(lock);
    let result = child.wait_with_output().unwrap();
    assert!(waiting, "the native writer must wait for the settings lock");
    assert!(result.status.success(), "{result:?}");
    let saved = fs::read_to_string(settings).unwrap();
    assert!(saved.contains("work_end: '16:30'"), "{saved}");
    assert!(saved.contains("serve_port: 8800"), "{saved}");
}

#[test]
fn ambiguous_inputs_refuse_before_the_lock() {
    strict(NOW);
    // A lone carriage return gets a named answer: the next test.
    for raw in [
        "x: &a hand\ny: *a\n",
        "x: !!str 1\n",
        "x: {<<: {key: a}}\n",
        "\u{feff}ladder: x\n",
        "a: 1 # n\u{85}b: 2\n",
        "a: 1 # n\u{2028}b: 2\n",
        "a: 1 # n\u{2029}b: 2\n",
        "x: 0xAF\n",
        "x: 2026-12-22\n",
        "x: old\nx: new\n",
    ] {
        let h = home(false, false, raw);
        let got = common::observe(&h, &["config", "set", "serve_port", "8800"], &Side::Native);
        assert_eq!(got.code, Some(64), "{raw:?}");
        assert_eq!(bytes(&h, "settings.yaml"), raw.as_bytes());
        assert!(!h.data.join(".settings.yaml.lock").exists());
        assert!(got.events.is_empty() && got.stdout.is_empty());
    }
}

/// Python rewrites a lone carriage return as a line feed. Native names the
/// line and writes nothing.
#[test]
fn a_lone_carriage_return_stops_native_where_python_rewrites_it() {
    strict(NOW);
    let h = home(false, false, "x: a\r");
    let args = ["config", "set", "serve_port", "8800"];
    let got = common::observe(&h, &args, &Side::Native);
    assert_eq!(got.code, Some(2), "{got:?}");
    assert_eq!(
        got.stdout,
        "settings.yaml line 1 has a carriage return without a line feed, \
         so use LF or CRLF line endings.\n"
    );
    assert_eq!(bytes(&h, "settings.yaml"), b"x: a\r");
    if common::repo().join(".venv/bin/python").is_file() {
        let python = common::observe(&h, &args, &Side::Python);
        assert_eq!(python.code, Some(0), "{python:?}");
        assert_eq!(bytes(&h, "settings.yaml"), b"x: a\nserve_port: 8800\n");
    }
}

#[test]
fn corporate_or_unreadable_machine_refuses_before_consent() {
    strict(NOW);
    for machine in ["role: corporate\n", "role: [\n"] {
        let mut h = home(false, false, SETTINGS);
        common::with_env(&mut h, "CAREERBREW_POSTHOG_KEY", "");
        fs::write(h._dir.path().join("snap/data/machine.yaml"), machine).unwrap();
        let got = common::observe(&h, &["telemetry", "on"], &Side::Native);
        assert_eq!(got.code, Some(2), "{machine:?}");
        assert!(got.stdout.contains("PostHog") && got.events.is_empty());
        assert_eq!(bytes(&h, "settings.yaml"), SETTINGS.as_bytes());
        assert!(!h.data.join(".settings.yaml.lock").exists());
        assert!(!h.data.join("telemetry.json").exists());
    }
}

// The clock alone varies. Check its UTC seconds against the invocation
// interval before comparing every other state field with the frozen run.
fn consent(h: &Home, side: Side, unset: bool) -> Value {
    let start = chrono::Utc::now().timestamp();
    common::restore(h);
    let mut got = common::observe_configured(h, &["telemetry", "on"], &side, |cmd| {
        if unset {
            cmd.env_remove("DO_NOT_TRACK");
        }
    });
    let end = chrono::Utc::now().timestamp();
    assert_eq!(got.code, Some(0));
    let mut state: Value = serde_json::from_slice(&bytes(h, "telemetry.json")).unwrap();
    let stamp = state
        .as_object_mut()
        .unwrap()
        .remove("telemetry_consent_time")
        .unwrap();
    let stamp = stamp.as_str().unwrap();
    assert_eq!(stamp.len(), 20);
    assert!(stamp.ends_with('Z'));
    let at = chrono::DateTime::parse_from_rfc3339(stamp)
        .unwrap()
        .timestamp();
    assert!((start..=end).contains(&at), "{stamp}");
    // Replace the varying file digest with the checked, decoded state.
    got.files
        .retain(|entry| !entry.starts_with("telemetry.json "));
    json!({"run":oracle::result(&got),"state":state,"settings":String::from_utf8(bytes(h,"settings.yaml")).unwrap()})
}

#[test]
fn new_consent_uses_wall_time_and_preserves_state() {
    strict(NOW);
    for (id, original, state) in [
        ("new", SETTINGS, r#"{"offset":1,"keep":true}"#),
        (
            "incomplete",
            "telemetry_consent: 'yes'\n",
            r#"{"keep":true}"#,
        ),
        (
            "renew",
            "telemetry_consent: 'no'\n",
            r#"{"keep":true,"telemetry_consent_time":"2002-01-01T00:00:00Z"}"#,
        ),
        ("partial", SETTINGS, r#"{"keep":true}"#),
        ("key", SETTINGS, r#"{"keep":true}"#),
        ("no-key", SETTINGS, r#"{"keep":true}"#),
        ("unset", SETTINGS, r#"{"keep":true}"#),
    ] {
        for (sealed, terms) in [(false, false), (false, true), (true, false), (true, true)] {
            let mut h = home(sealed, terms, original);
            let root = h._dir.path().join("snap/data");
            fs::write(root.join("telemetry.json"), state).unwrap();
            // Only the consent command runs. Disable event collection and
            // provide no queued install or events for the key cases.
            let key = if id == "key" { "phc_synthetic0key" } else { "" };
            common::with_env(&mut h, "CAREERBREW_POSTHOG_KEY", key);
            if matches!(id, "key" | "no-key" | "unset") {
                common::with_env(&mut h, "CAREERBREW_EVENTS", "off");
                common::with_env(&mut h, "DO_NOT_TRACK", "0");
            }
            let unset = id == "unset";
            if id == "partial" {
                common::with_env(&mut h, "CAREERBREW_EVENTS", "off");
                fs::create_dir_all(root.join("logs")).unwrap();
                fs::write(root.join("logs/events.jsonl"), "{}\npart").unwrap();
            }
            let key = format!("consent-{id}-{sealed}-{terms}");
            let want = oracle::answer(
                &key,
                json!([oracle::start(&h, &["telemetry", "on"]), state, unset]),
                || {
                    let python = consent(&h, Side::Python, unset);
                    assert_eq!(consent(&h, Side::Console, unset), python);
                    python
                },
            );
            let actual = consent(&h, Side::Native, unset);
            assert_eq!(actual, want, "{key}");
            assert_eq!(actual["state"]["keep"], true);
            if id == "partial" {
                // Consent starts after every byte already in the log.
                assert_eq!(actual["state"]["offset"], 7);
            }
        }
    }
}
