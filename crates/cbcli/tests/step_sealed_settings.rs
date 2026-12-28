//! Pinned Python answers and disk checks for the second group in #1277.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
use common::{strict, Home, Setup};
use std::fs;

const NOW: &str = "2026-11-20T09:00:00";

fn home(sealed: bool, terms: bool) -> Home {
    let h = oracle::prepare_setup(&Setup {
        id: "sealed-settings",
        cli: &[],
        files: &[],
    });
    let root = h._dir.path().join("snap/data");
    fs::create_dir_all(&root).unwrap();
    if !sealed {
        fs::write(root.join(".plaintext"), "").unwrap();
    }
    if terms {
        fs::write(
            root.join("sensitive-terms.txt"),
            "telemetry\npractice\nbaseline\nladder\nserve_port\n",
        )
        .unwrap();
    }
    h
}

fn bytes(h: &Home, file: &str, sealed: bool) -> Vec<u8> {
    let raw = fs::read(h.data.join(file)).unwrap_or_else(|err| panic!("{file}: {err}"));
    assert_eq!(raw.starts_with(careerbrew_vault::MAGIC), sealed, "{file}");
    if sealed {
        let key = fs::read_to_string(&h.key).unwrap();
        careerbrew_vault::open(Some(key.trim()), &raw).unwrap()
    } else {
        raw
    }
}

/// Intentional difference (#784): the default loop no longer holds team
/// matching, which 2 of 5 sourced companies use, so its two checks are gone:
/// from the answer, the event's gap count and the saved run.
fn prep_check_without_team_match(h: &Home, args: &[&str], label: &str) {
    let case = oracle::replay_case(h, args, label);
    let native = common::observe(h, args, &common::Side::Native);
    let parse = |text: &str| serde_json::from_str::<serde_json::Value>(text).unwrap();
    let mut want = parse(case["python"]["stdout"].as_str().unwrap());
    let gaps = want["gaps"].as_array_mut().unwrap();
    gaps.retain(|gap| !gap["id"].as_str().unwrap().starts_with("team-match:"));
    let got = oracle::result(&native);
    assert_eq!(got["code"], case["python"]["code"], "{label}");
    assert_eq!(parse(&native.stdout), want, "{label}");
    let text = |value: &serde_json::Value| -> Vec<String> {
        serde_json::from_value(value.clone()).unwrap()
    };
    let events: Vec<String> = text(&case["python"]["events"])
        .iter()
        .map(|event| event.replace(r#"gaps": 28;"#, r#"gaps": 26;"#))
        .collect();
    assert_eq!(text(&got["events"]), events, "{label}");
    // The saved run holds one answer per check, so only its entry differs.
    let others = |value: &serde_json::Value| -> Vec<String> {
        let mut files = text(value);
        files.retain(|file| !file.starts_with("prep/demo.json "));
        files
    };
    assert_eq!(
        others(&got["files"]),
        others(&case["python"]["files"]),
        "{label}"
    );
}

#[test]
fn settings_and_learning_records_match_python() {
    strict(NOW);
    let cases: &[(&[&str], &str)] = &[
        (
            &[
                "ladder",
                "import",
                "tests/fixtures/plugin-acme/ladders/acme-eng.yaml",
            ],
            "ladders/acme-eng.yaml",
        ),
        (&["config", "set", "serve_port", "8800"], "settings.yaml"),
        (&["telemetry", "on"], "settings.yaml"),
        (&["telemetry", "off"], "settings.yaml"),
        (&["time", "baseline", "pm_update", "12"], "settings.yaml"),
        (
            &[
                "cards",
                "add",
                "First card",
                "First answer",
                "--deck",
                "practice",
            ],
            "tutor/decks/practice.yaml",
        ),
        (
            &["exercises", "sync", "two-sum"],
            "tutor/synced-solved.json",
        ),
        (&["prep", "check", "demo", "--json"], "prep/demo.json"),
    ];
    for &(args, file) in cases {
        let mut expected = None;
        for (sealed, terms) in [(false, false), (false, true), (true, false), (true, true)] {
            let h = home(sealed, terms);
            if args == ["telemetry", "on"] {
                let root = h._dir.path().join("snap/data");
                fs::write(root.join("settings.yaml"), "telemetry_consent: 'yes'\n").unwrap();
                fs::write(root.join("telemetry.json"),r#"{"install_id":"0123456789abcdef0123456789abcdef","telemetry_consent_time":"2026-11-01T09:00:00Z"}"#).unwrap();
            }
            if args[0] == "prep" {
                prep_check_without_team_match(&h, args, file);
            } else {
                oracle::assert_same(&h, args, true, file);
            }
            let record = bytes(&h, file, sealed);
            if args[0] == "prep" {
                let saved: serde_json::Value = serde_json::from_slice(&record).unwrap();
                let answers = saved["runs"][0]["answers"].as_object().unwrap();
                // The run keeps the 22 manual checks; 4 of the 26 gaps are automatic.
                assert_eq!(answers.len(), 22, "{saved}");
                assert!(
                    !answers.keys().any(|id| id.starts_with("team-match:")),
                    "{saved}"
                );
            }
            if let Some(plain) = &expected {
                assert_eq!(&record, plain, "{args:?}");
            } else {
                expected = Some(record);
            }
        }
    }
}

fn bundle(h: &Home) {
    let dir = h._dir.path().join("snap/data/imports/notion");
    fs::create_dir_all(&dir).unwrap();
    let mut counts = serde_json::Map::new();
    for name in [
        "pages",
        "jobs",
        "flashcards",
        "plan",
        "skills",
        "stories",
        "past_job",
    ] {
        counts.insert(name.into(), 0.into());
        fs::write(dir.join(format!("{name}.json")), "[]").unwrap();
    }
    fs::write(
        dir.join("manifest.json"),
        serde_json::json!({"counts": counts}).to_string(),
    )
    .unwrap();
}

#[test]
fn import_seals_the_bundle_and_its_outputs() {
    strict(NOW);
    for sealed in [false, true] {
        for terms in [false, true] {
            let h = home(sealed, terms);
            bundle(&h);
            oracle::assert_same(
                &h,
                &["import", "notion"],
                true,
                &format!("bundle sealed={sealed} terms={terms}"),
            );
            assert_eq!(bytes(&h, "imports/notion/pages.json", sealed), b"[]");
            for path in [
                "imports/notion/manifest.json",
                "library/notion/index.json",
                "jobs/notion-board.json",
                "jobs/applications.jsonl",
                "tutor/decks/notion.yaml",
                "work/evidence.jsonl",
                "prep/stories.yaml",
            ] {
                bytes(&h, path, sealed);
            }
        }
    }
}

#[test]
fn invalid_key_preserves_settings_and_old_pages() {
    strict(NOW);
    for args in [
        &["config", "set", "serve_port", "8800"][..],
        &["import", "notion"],
    ] {
        for wrong in [false, true] {
            let h = home(true, false);
            bundle(&h);
            common::restore(&h);
            let file = h.data.join(if args[0] == "config" {
                "settings.yaml"
            } else {
                "library/notion/old.md"
            });
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            let other = home(true, false);
            common::restore(&other);
            let key =
                careerbrew_vault::synthetic::key_for_data(&other.data, other.key.as_ref(), true)
                    .unwrap();
            let original = careerbrew_vault::seal(&key, b"{}\n").unwrap();
            if wrong {
                careerbrew_vault::synthetic::key_for_data(&h.data, h.key.as_ref(), true).unwrap();
            }
            fs::write(&file, &original).unwrap();
            let result = common::observe_current(&h, args, &common::Side::Native);
            assert_eq!(result.code, Some(64));
            assert!(result.stdout.is_empty() && result.events.is_empty());
            assert_eq!(fs::read(file).unwrap(), original);
            assert!(!h.data.join("library/notion/index.json").exists());
            assert_eq!(std::path::Path::new(&h.key).exists(), wrong);
        }
    }
}
