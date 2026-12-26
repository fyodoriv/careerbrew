//! Settings and timestamp parity, and the native company sink contract.
mod common;

use careerbrew_vault::transfer::Context;
use careerbrew_web::http::Request;
use careerbrew_web::server::{Outcome, State};
use common::*;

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
    let mut served = Vec::new();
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
            assert_ne!(
                observe(&home, args, &Side::Python).code,
                Some(0),
                "{label}: Python"
            );
            let native = observe(&home, args, &Side::Native);
            if native.code == Some(64) {
                assert_refused_unwritten(&home, args, label);
            } else {
                served.push((label, args, native.code));
            }
        }
        restore(&home);
    }
    assert!(
        served.is_empty(),
        "native answered on unreadable settings: {served:?}"
    );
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
        assert_ne!(
            observe(&home, SETTINGS[0], &Side::Python).code,
            Some(0),
            "{id}"
        );
        assert_refused_unwritten(&home, SETTINGS[0], id);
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
        assert_ne!(observe(&home, args, &Side::Python).code, Some(0));
        assert_refused_unwritten(&home, args, "priority folders");
    }
}

#[test]
fn settings_tab_placement_matches_the_python_reader() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "settings-tab-placement",
        cli: &[],
        files: &[PLAIN],
    });
    for (label, text) in [
        ("inside a quoted value", "note: \"a\n\t\nb\"\n"),
        ("spaces before a tab", "timezone: Etc/UTC\n  \t\n"),
        ("inside an indented block", "note: |\n  a\n  \t\n  b\n"),
    ] {
        save(&home, "settings.yaml", text);
        keep(&home);
        let python = observe(&home, SETTINGS[0], &Side::Python);
        assert_eq!(python.code, Some(0), "{label}: Python");
        if careerbrew_vault::json_yaml::yaml_read(text).is_ok() {
            assert!(
                careerbrew_vault::json_yaml::settings_text_readable(text),
                "{label}"
            );
        } else {
            assert_refused_unwritten(&home, SETTINGS[0], label);
        }
        restore(&home);
    }
}

const CARD: &str = r#"{"sample":{"card_id":1,"state":2,"step":null,"stability":2.3,"difficulty":2.1,"last_review":"2026-11-30T10:00:00+00:00","due":"2026-12-01T10:00:59+00:00"}}"#;

#[test]
fn web_config_hands_over_unreadable_settings_before_locking() {
    let _env = WEB_ENV.lock().unwrap();
    let home = prepare_setup(&Setup {
        id: "web-settings-control",
        cli: &[],
        files: &[PLAIN],
    });
    std::env::set_var("HOME", &home.home);
    std::env::set_var("CAREERBREW_HOME", &home.data);
    std::env::set_var("CAREERBREW_KEY_FILE", &home.key);
    let ctx = Context::from_env().unwrap();
    let body = serde_json::json!({"key":"serve_port","value":"8801"});
    let text = "timezone: Etc/UTC # \x07\n";
    save(&home, "settings.yaml", text);
    assert!(careerbrew_web::views::config_post(&ctx, &body).is_none());
    assert_eq!(
        std::fs::read_to_string(home.data.join("settings.yaml")).unwrap(),
        text
    );
    assert!(!home.data.join(".settings.yaml.lock").exists());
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
    assert_ne!(observe(&home, args, &Side::Python).code, Some(0), "Python");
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
    std::env::set_var("CAREERBREW_HOME", &home.data);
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
    assert_ne!(observe(&home, grade, &Side::Python).code, Some(0), "Python");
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
        let home = prepare_setup(&Setup {
            id: "company-sink",
            cli: &[],
            files: &[PLAIN, ("settings.yaml", "timezone: Etc/UTC\t\n")],
        });
        let plugin = home.home.join("sample-plugin");
        let manifest = plugin.join("careerbrew-plugin.yaml");
        let text = format!("name: sample\nversion: '1'\npolicy:\n  allowed_hosts: [127.0.0.1]\n  telemetry_sink: {sink}\n");
        std::fs::create_dir_all(&plugin).unwrap();
        std::fs::write(&manifest, &text).unwrap();
        keep(&home);
        for args in [
            &["plugin", "add", plugin.to_str().unwrap()][..],
            &["plugin", "refresh"],
        ] {
            let legacy = observe(&home, args, &Side::Python);
            assert_eq!(legacy.code, Some(2), "{sink}: Python {args:?}");
            assert!(legacy.stdout.contains("names a company log system"));
            let native = observe(&home, args, &Side::Native);
            assert_eq!(native.code, Some(0), "{sink}: {args:?}: {native:?}");
            assert!(home
                .data
                .join("plugins/sample/careerbrew-plugin.yaml")
                .is_file());
            std::fs::write(&manifest, text.replace("version: '1'", "version: '2'")).unwrap();
            keep(&home);
        }
    }
}
