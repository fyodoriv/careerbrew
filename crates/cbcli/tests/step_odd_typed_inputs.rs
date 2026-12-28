//! Settings and timestamp parity, and the native company sink contract.
mod common;
#[allow(dead_code)]
#[path = "common/oracle.rs"]
mod oracle;
#[path = "common/seed.rs"]
mod seed;

use careerbrew_vault::transfer::Context;
use careerbrew_web::http::Request;
use careerbrew_web::server::{Outcome, State};
use common::*;
use oracle::{assert_same, control};
use seed::prepare_setup;

const NOW: &str = "2026-12-03T09:00:00+00:00";
const PLAIN: (&str, &str) = (".plaintext", "");
/// Serialize the two web tests that change this test binary's environment.
static WEB_ENV: std::sync::Mutex<()> = std::sync::Mutex::new(());
const SETTINGS: [&[&str]; 4] = [
    &["config", "set", "serve_port", "8801"],
    &["time", "baseline", "pm_update", "12"],
    &["config", "unset", "serve_port"],
    &["telemetry", "off"],
];

fn save(home: &Home, rel: &str, text: &str) {
    let path = home.data.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

#[test]
fn settings_commands_leave_yaml_python_cannot_read_alone() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "settings-invalid-text",
        cli: &[],
        files: &[PLAIN],
    });
    for (label, text) in [
        ("tab-only line", "timezone: Etc/UTC\n\t\n"),
        ("BEL in comment", "timezone: Etc/UTC # \x07\n"),
        ("DEL in comment", "timezone: Etc/UTC # \x7f\n"),
        ("ESC in comment", "timezone: Etc/UTC # \x1b\n"),
    ] {
        save(
            &home,
            "settings.yaml",
            &format!("serve_port: 8800\ntelemetry_consent: 'yes'\n{text}"),
        );
        keep(&home);
        for args in SETTINGS {
            assert_ne!(control(&home, args).code, Some(0), "{label}: Python");
            assert_stopped_unwritten(&home, args, label);
        }
        restore(&home);
    }
    save(&home, "settings.yaml", "timezone: Etc/UTC\t\n");
    keep(&home);
    for args in SETTINGS {
        assert_same(&home, args, true, "trailing tab");
    }
}

#[test]
fn settings_rewrite_leaves_unreadable_indented_tab_lines_alone() {
    strict(NOW);
    for (id, text) in [
        ("tab-after-quoted", "timezone: 'Etc/UTC'\n  \t\n"),
        ("tab-after-comment", "# note\n  \t\nserve_port: 8800\n"),
        ("tab-after-nested-value", "plugins:\n  a:\n    b: 1\n  \t\n"),
    ] {
        let home = prepare_setup(&Setup {
            id,
            cli: &[],
            files: &[PLAIN],
        });
        save(&home, "settings.yaml", text);
        keep(&home);
        assert_ne!(control(&home, SETTINGS[0]).code, Some(0), "{id}");
        assert_stopped_unwritten(&home, SETTINGS[0], id);
    }
}

#[test]
fn priority_edits_check_settings_before_creating_summary_folders() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "priority-unreadable-settings",
        cli: &[],
        files: &[
            PLAIN,
            (
                "settings.yaml",
                "timezone: Etc/UTC # \x07\nproject_priority: [alpha]\n",
            ),
        ],
    });
    for args in [
        &["work", "priority", "set", "beta", "--rank", "1"][..],
        &["work", "priority", "remove", "alpha"],
    ] {
        assert_ne!(control(&home, args).code, Some(0));
        assert_stopped_unwritten(&home, args, "priority folders");
    }
}

#[test]
fn settings_rewrites_enforce_indentation_and_line_endings() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "settings-tab-placement",
        cli: &[],
        files: &[PLAIN],
    });
    let tab = "has a tab in its indentation, so replace the tab with spaces.";
    let carriage = "has a carriage return without a line feed, so use LF or CRLF line endings.";
    for (text, line, repair) in [
        ("a: 1\n\t# c\n", 2, tab),
        ("p:\n  a: 1\n  \t# c\n", 3, tab),
        ("project_priority:\n-\talpha\n", 2, tab),
        ("x:\n- -\ta\n", 2, tab),
        ("x:\n- - \ta\nserve_port: 1\n", 2, tab),
        // A dash behind `?` or `:` (review of #2296).
        ("? a\n: -\ta\n", 2, tab),
        ("? - \ta\n: 1\n", 1, tab),
        ("a: |\n  \tx\n", 2, tab),
        ("a: 'x'\r  \t\r", 1, carriage),
        ("note: |\n  \t\n  x\n", 2, tab),
        ("a: |\n  \t\nb: 1\n", 2, tab),
        ("project_priority:\n- alpha\n  \t\n", 3, tab),
        ("p:\n  a: 1\n    \t\n", 3, tab),
        ("timezone: Etc/UTC\n\n  \t\n", 3, tab),
        ("a: x y\n  \t\n", 2, tab),
        ("a:  1\n  \t\n", 2, tab),
        ("my-key: 1\n  \t\n", 2, tab),
        ("a: [1,\n  \t\n  2]\n", 2, tab),
        ("note: \"a\n\t\nb\"\n", 2, tab),
        ("timezone: Etc/UTC\n  \t\n", 2, tab),
        ("timezone: Etc/UTC\r\n\t# c\r\n", 2, tab),
        ("timezone: Etc/UTC\r\nserve_port: 8800\r", 2, carriage),
    ] {
        save(&home, "settings.yaml", text);
        keep(&home);
        assert_stopped_unwritten(&home, SETTINGS[0], text);
        let native = observe(&home, SETTINGS[0], &Side::Native);
        assert_eq!(
            native.stdout,
            format!("settings.yaml line {line} {repair}\n")
        );
    }
    for text in [
        "timezone: Etc/UTC\t\n",
        "note: \"a\tb\"\n",
        "a: 1 # x\ty\n",
        // Both PyYAML loaders read a tab line inside block text (#2381).
        "note: |\n  a\n  \t\n  b\n",
        "a: |2\n    x\n  \t\nb: 1\n",
        "timezone: Etc/UTC\r\n",
    ] {
        save(&home, "settings.yaml", text);
        keep(&home);
        assert_same(&home, SETTINGS[0], true, text);
        // Each edit starts without the previous command's timestamped events.
        restore(&home);
    }
}

#[test]
fn telemetry_on_checks_settings_before_saving_consent() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "telemetry-on-settings-indentation",
        cli: &[],
        files: &[PLAIN, ("settings.yaml", "timezone: Etc/UTC\n\t\n")],
    });
    assert_stopped_unwritten(&home, &["telemetry", "on"], "telemetry on");
    let got = observe(&home, &["telemetry", "on"], &Side::Native);
    assert!(got.stdout.contains("settings.yaml line 2 has a tab"));
}

#[test]
fn startup_checks_settings_before_asking_for_consent() {
    strict("2026-11-30T09:00:00");
    let mut home = prepare_setup(&Setup {
        id: "startup-settings-indentation",
        cli: &[],
        files: &[PLAIN],
    });
    native_checkout(&mut home);
    with_env(&mut home, "CAREERBREW_NATIVE_PYTHON", "/nonexistent/python");
    with_env(&mut home, "DO_NOT_TRACK", "0");
    with_env(&mut home, "CAREERBREW_POSTHOG_KEY", "phc_synthetic0000");
    with_env(&mut home, "CAREERBREW_TELEMETRY_URL", "http://127.0.0.1:9");
    let args = &["start", "--no-watch", "--no-web"];
    let clean = native_terminal_typed(&home, args, "n\n");
    assert_eq!(clean.code, Some(0), "{}", clean.stdout);
    assert!(clean
        .stdout
        .to_lowercase()
        .contains("share anonymous usage counts?"));
    restore(&home);
    let example = include_str!("../../../profile/examples/settings.yaml");
    let text = format!("{example}# note\n  \t\n");
    let line = text.lines().count();
    save(&home, "settings.yaml", &text);
    keep(&home);
    let entries = || {
        std::fs::read_dir(&home.data)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect::<std::collections::BTreeSet<_>>()
    };
    let before = entries();
    let got = native_terminal_typed(&home, args, "n\n");
    assert_eq!(got.code, Some(2), "{}", got.stdout);
    assert!(got
        .stdout
        .contains(&format!("settings.yaml line {line} has a tab")));
    assert!(!got
        .stdout
        .to_lowercase()
        .contains("share anonymous usage counts?"));
    assert_eq!(
        std::fs::read_to_string(home.data.join("settings.yaml")).unwrap(),
        text
    );
    assert_eq!(entries(), before);
}

const CARD: &str = r#"{"sample":{"card_id":1,"state":2,"step":null,"stability":2.3,"difficulty":2.1,"last_review":"2026-11-30T10:00:00+00:00","due":"2026-12-01T10:00:59+00:00"}}"#;

#[test]
fn web_config_refuses_settings_indentation_before_locking() {
    let _env = WEB_ENV.lock().unwrap();
    let home = prepare_setup(&Setup {
        id: "web-settings-control",
        cli: &[],
        files: &[PLAIN],
    });
    std::env::set_var("HOME", &home.home);
    std::env::set_var(
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(&home.data),
    );
    std::env::set_var("CAREERBREW_KEY_FILE", &home.key);
    let ctx = Context::from_env().unwrap();
    let body = serde_json::json!({"key":"serve_port","value":"8801"});
    let text = "timezone: Etc/UTC\n\t# comment\n";
    save(&home, "settings.yaml", text);
    assert_eq!(
        careerbrew_web::views::config_post(&ctx, &body),
        Some(Err((
            400,
            "settings.yaml line 2 has a tab in its indentation, so replace the tab with spaces."
                .into()
        )))
    );
    assert_eq!(
        std::fs::read_to_string(home.data.join("settings.yaml")).unwrap(),
        text
    );
    assert!(!home.data.join(".settings.yaml.lock").exists());
    save(&home, "settings.yaml", "timezone: Etc/UTC\t\n");
    assert!(matches!(
        careerbrew_web::views::config_post(&ctx, &body),
        Some(Ok(_))
    ));
    assert!(std::fs::read_to_string(home.data.join("settings.yaml"))
        .unwrap()
        .contains("serve_port: 8801"));
}

#[test]
fn learn_status_hands_over_a_card_state_with_second_sixty() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "learn-second-sixty",
        cli: &[&["learn", "start", "alpha", "--file", "readme:README.md"]],
        files: &[PLAIN],
    });
    let args = &["learn", "status", "alpha"];
    let state = "learn/alpha/srs/card-state.json";
    save(&home, state, CARD);
    keep(&home);
    assert_same(&home, args, true, "second 59");
    restore(&home);
    save(&home, state, &CARD.replace(":59+", ":60+"));
    keep(&home);
    assert_ne!(control(&home, args).code, Some(0), "Python");
    assert_refused_unwritten(&home, args, "second 60");
}

#[test]
fn web_card_review_hands_over_a_card_state_with_second_sixty() {
    let _env = WEB_ENV.lock().unwrap();
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "web-second-sixty",
        cli: &[],
        files: &[
            PLAIN,
            (
                "tutor/decks/mine.yaml",
                "cards: [{id: sample, topic: Core, question: What is it?, answer: A sample.}]\n",
            ),
            ("tutor/card-state.json", CARD),
        ],
    });
    let dist = home.home.join("public-cards");
    std::fs::create_dir_all(&dist).unwrap();
    std::env::set_var("HOME", &home.home);
    std::env::set_var(
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(&home.data),
    );
    std::env::set_var("CAREERBREW_KEY_FILE", &home.key);
    std::env::set_var("CAREERBREW_NOW", NOW);
    std::env::set_var("CAREERBREW_PUBLIC_CARDS", &dist);
    let front = State::new(
        Context::from_env().unwrap(),
        8765,
        Some("synthetic".into()),
        dist,
    );
    let body = br#"{"rating":"good"}"#;
    let ask = |method: &str, target: &str, body: &[u8]| {
        front.handle(
            &Request {
                method: method.into(),
                target: target.into(),
                http09: false,
                headers: vec![
                    ("Host".into(), "127.0.0.1:8765".into()),
                    ("X-Careerbrew-Token".into(), "synthetic".into()),
                    ("Content-Length".into(), body.len().to_string()),
                ],
            },
            body,
        )
    };
    let target = "/api/cards/sample/review";
    assert!(
        matches!(ask("POST", target, body), Outcome::Answer(ref reply) if reply.status == 200),
        "second 59"
    );
    restore(&home);
    std::fs::create_dir_all(home.home.join("public-cards")).unwrap();
    save(
        &home,
        "tutor/card-state.json",
        &CARD.replace(":59+", ":60+"),
    );
    keep(&home);
    let grade = &["cards", "grade", "sample", "good"];
    assert_ne!(control(&home, grade).code, Some(0), "Python");
    restore(&home);
    let mut before = Vec::new();
    walk(&home.data, &home.data, &mut before);
    assert!(matches!(ask("GET", "/api/cards", b""), Outcome::Forward(_)));
    assert!(matches!(ask("POST", target, body), Outcome::Forward(_)));
    let mut after = Vec::new();
    walk(&home.data, &home.data, &mut after);
    before.sort();
    after.sort();
    assert_eq!(before, after);
}

#[test]
fn company_sinks_keep_native_add_and_refresh() {
    strict(NOW);
    for sink in [
        "{kind: 'off'}",
        "{kind: splunk-hec, url: 'http://127.0.0.1:9/hec', token: 'env:CB_SAMPLE_HEC'}",
    ] {
        let mut home = prepare_setup(&Setup {
            id: "company-sink",
            cli: &[],
            files: &[PLAIN, ("settings.yaml", "timezone: Etc/UTC\t\n")],
        });
        let plugin = home.home.join("sample-plugin");
        let manifest = plugin.join("careerbrew-plugin.yaml");
        home.oracle_inputs.push(manifest.clone());
        let text = format!("name: sample\nversion: '1'\npolicy:\n  allowed_hosts: [127.0.0.1]\n  telemetry_sink: {sink}\n");
        std::fs::create_dir_all(&plugin).unwrap();
        std::fs::write(&manifest, &text).unwrap();
        keep(&home);
        for args in [
            &["plugin", "add", plugin.to_str().unwrap()][..],
            &["plugin", "refresh"],
        ] {
            let legacy = control(&home, args);
            assert_eq!(legacy.code, Some(2), "{sink}: Python {args:?}");
            assert!(legacy.stdout.contains("names a company log system"));
            let native = observe(&home, args, &Side::Native);
            assert_eq!(native.code, Some(0), "{sink}: {args:?}: {native:?}");
            assert!(home
                .data
                .join("plugins/sample/careerbrew-plugin.yaml")
                .is_file());
            if args[1] == "add" {
                // Keep the installed plugin for refresh, without the setup log.
                std::fs::remove_file(home.data.join("logs/events.jsonl")).unwrap();
                // The settings lock is newer than the recorded inputs (#3063).
                std::fs::remove_file(home.data.join(".settings.yaml.lock")).unwrap();
                std::fs::write(&manifest, text.replace("version: '1'", "version: '2'")).unwrap();
                keep(&home);
            }
        }
    }
}
