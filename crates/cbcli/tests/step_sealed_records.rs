//! Mutations that a bare census command does not reach.
mod common;
#[path = "common/oracle.rs"]
mod oracle;

use common::{strict, Home, Setup};
use std::fs;

const TARGET: &str = "C123/1700000000.000100";
const NOW: &str = "2026-11-20T09:00:00";
// This small, tracked ASCII file is present in the pinned tree.
const INPUT: &str = "profile/examples/settings.yaml";
// Stands for the concepts file that `with_concepts_file` writes. Python took a
// file without a concepts list and emptied the deck; #3296 refuses one.
const CONCEPTS: &str = "CONCEPTS";

fn with_concepts_file(h: &Home, args: &[&str]) -> Vec<String> {
    let input = h.home.join("concepts.yaml");
    fs::write(
        h._dir.path().join("snap").join("home/concepts.yaml"),
        "concepts: []\n",
    )
    .unwrap();
    args.iter()
        .map(|arg| {
            if *arg == CONCEPTS {
                input.display().to_string()
            } else {
                (*arg).to_owned()
            }
        })
        .collect()
}

fn home(sealed: bool, terms: bool) -> Home {
    let h = oracle::prepare_setup(&Setup {
        id: "sealed-records",
        cli: &[],
        files: &[("settings.yaml", "run_pages: false\n")],
    });
    let snap = h._dir.path().join("snap");
    let root = snap.join("data");
    if sealed {
        careerbrew_vault::synthetic::key_for_data(&root, &snap.join("home/backup.key"), true)
            .unwrap();
    } else {
        fs::write(root.join(".plaintext"), "").unwrap();
    }
    if terms {
        fs::write(
            root.join("sensitive-terms.txt"),
            "imported\nreview\nsaved\n",
        )
        .unwrap();
    }
    h
}

fn draft() -> String {
    format!("drafts/{}.txt", &careerbrew_sessions::digest(TARGET)[..24])
}

fn cases() -> Vec<(Vec<&'static str>, Vec<String>)> {
    vec![
        (
            vec!["draft", "replace", TARGET, "--file", INPUT],
            vec![draft()],
        ),
        (
            vec!["data", "set", "profile.yaml", "--name", "New Name"],
            vec!["profile.yaml".into()],
        ),
        (vec!["review"], vec!["review.jsonl".into()]),
        (
            vec!["learn", "concepts", "alpha", CONCEPTS],
            vec![
                "learn/alpha/concepts.yaml".into(),
                "learn/alpha/srs/decks/concepts.yaml".into(),
            ],
        ),
    ]
}

#[test]
fn records_match_python_in_each_home() {
    strict(NOW);
    for (args, files) in cases() {
        let mut reference = None;
        for (sealed, terms) in [(false, false), (false, true), (true, false), (true, true)] {
            let h = home(sealed, terms);
            if args[0] == "data" {
                fs::write(
                    h._dir.path().join("snap/data/profile.yaml"),
                    "name: Old Name\nrole: engineer\n",
                )
                .unwrap();
            }
            if args[0] == "learn" {
                // No Python answer exists for a file with a concepts list here,
                // so the homes are compared with each other.
                let owned = with_concepts_file(&h, &args);
                let argv: Vec<&str> = owned.iter().map(String::as_str).collect();
                let got = common::observe(&h, &argv, &common::Side::Native);
                assert_eq!(got.code, Some(0), "{}", got.stdout);
            } else {
                oracle::assert_same(&h, &args, true, &files[0]);
            }
            let records: Vec<_> = files
                .iter()
                .map(|path| {
                    let bytes = fs::read(h.data.join(path)).unwrap();
                    assert_eq!(bytes.starts_with(careerbrew_vault::MAGIC), sealed, "{path}");
                    if sealed {
                        let key = fs::read_to_string(&h.key).unwrap();
                        careerbrew_vault::open(Some(key.trim()), &bytes).unwrap()
                    } else {
                        bytes
                    }
                })
                .collect();
            if let Some(expected) = &reference {
                assert_eq!(&records, expected, "{args:?}");
            } else {
                reference = Some(records);
            }
        }
    }
}

#[test]
fn an_unreadable_record_stays_intact() {
    strict(NOW);
    for (args, files) in cases() {
        for missing in [false, true] {
            let h = home(true, false);
            common::restore(&h);
            let other = home(true, false);
            common::restore(&other);
            let key = fs::read_to_string(&other.key).unwrap();
            let before = careerbrew_vault::seal(key.trim(), b"old record").unwrap();
            let path = h.data.join(files.last().unwrap());
            let snapshot = h._dir.path().join("snap/data").join(files.last().unwrap());
            fs::create_dir_all(snapshot.parent().unwrap()).unwrap();
            fs::write(&snapshot, &before).unwrap();
            if missing {
                fs::remove_file(h._dir.path().join("snap").join("home/backup.key")).unwrap();
            }
            let owned = with_concepts_file(&h, &args);
            let argv: Vec<&str> = owned.iter().map(String::as_str).collect();
            let got = common::observe(&h, &argv, &common::Side::Native);
            assert_eq!(fs::read(&path).unwrap(), before);
            assert_eq!(std::path::Path::new(&h.key).exists(), !missing);
            if args[0] == "data" {
                assert_eq!(got.code, Some(1), "{args:?}");
                assert_eq!(
                    got.stdout,
                    "profile update failed; check the profile and encryption key, then use the editor if needed\n",
                );
                let events = fs::read_to_string(h.data.join("logs/events.jsonl")).unwrap();
                let rows: Vec<_> = events
                    .lines()
                    .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
                    .collect();
                assert_eq!(rows.len(), 2);
                assert_eq!(rows[0]["event"], "data.set");
                assert_eq!(rows[0]["status"], "fail");
                assert_eq!(rows[1]["event"], "cli.run");
                assert_eq!(rows[1]["command"], "data.set");
                assert_eq!(rows[1]["status"], "fail");
                assert!(!h.data.join(".profile-set.lock").exists());
                let start = oracle::start_with(&h, &args, |name, text| {
                    if name == "profile.yaml" {
                        // The wrong key and nonce change on each run.
                        format!("unreadable profile record ({})", text.len())
                    } else {
                        text
                    }
                });
                let want = oracle::answer(
                    &format!("unreadable-profile-{missing}"),
                    serde_json::json!([start, missing]),
                    || {
                        let mut want = common::observe(&h, &args, &common::Side::Python);
                        assert_eq!(fs::read(&path).unwrap(), before);
                        assert_eq!(std::path::Path::new(&h.key).exists(), !missing);
                        // Python creates the lock before reading the profile.
                        let lock = common::file_line(".profile-set.lock", b"");
                        let lock_index = want.files.iter().position(|file| *file == lock).unwrap();
                        want.files.remove(lock_index);
                        oracle::result(&want)
                    },
                );
                assert_eq!(oracle::result(&got), want, "{args:?}");
            } else if args[0] == "review" {
                assert_eq!(got.code, Some(1), "{args:?}");
                assert!(
                    got.stdout.starts_with("error: The review cannot be built"),
                    "{}",
                    got.stdout
                );
            } else {
                assert_eq!(got.code, Some(64), "{args:?}");
                assert!(got.stdout.is_empty() && got.events.is_empty());
            }
            if files.len() > 1 {
                assert!(!h.data.join(&files[0]).exists());
            }
        }
    }
}
