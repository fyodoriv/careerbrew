//! The standard census does not supply a pending decision or staged project.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
use common::{strict, Home, Setup, Side};
use std::fs;

const NOW: &str = "2026-11-20T09:00:00";
const RECEIPT: &str = r#"[{"at":"2026-11-19T08:00:00+00:00","by":"agent","detail":"","id":"aaaa0001","status":"pending","title":"Synthetic pending"}]"#;
const TOUR: &str = r#"{"repo":"src","title":"Guide","steps":[{"file":"main.txt","line":1,"description":"Read the example."}]}"#;

struct Case {
    args: &'static [&'static str],
    records: &'static [&'static str],
}

const CASES: &[Case] = &[
    Case {
        args: &["approvals", "decide", "aaaa0001", "approved"],
        records: &["approvals.json"],
    },
    Case {
        args: &[
            "learn",
            "answer",
            "alpha",
            "deploy",
            "--result",
            "correct",
            "--confidence",
            "high",
            "--level",
            "apply",
            "--mode",
            "pretest",
        ],
        records: &["learn/alpha/model.json", "learn/alpha/log.jsonl"],
    },
    Case {
        args: &[
            "learn",
            "start",
            "alpha",
            "--file",
            "readme:profile/examples/settings.yaml",
        ],
        records: &[
            "learn/alpha/manifest.json",
            "learn/alpha/inputs/file/readme.yaml",
        ],
    },
    Case {
        args: &["learn", "tour", "add", "alpha", "intro"],
        records: &["learn/alpha/tours/intro.json"],
    },
];

fn home(case: &Case, sealed: bool, terms: bool) -> Home {
    let mut h = oracle::prepare_setup(&Setup {
        id: "sealed-learning",
        cli: &[],
        files: &[],
    });
    common::with_env(&mut h, "CAREERBREW_TEST_OWNER", "1");
    let snap = h._dir.path().join("snap");
    let root = snap.join("data");
    let folder = root.join("learn/alpha");
    fs::create_dir_all(&folder).unwrap();
    if terms {
        fs::write(
            root.join("sensitive-terms.txt"),
            "approved\ndeploy\nalpha\nintro\n",
        )
        .unwrap();
    }
    let key = if sealed {
        Some(
            careerbrew_vault::synthetic::key_for_data(&root, &snap.join("home/backup.key"), true)
                .unwrap(),
        )
    } else {
        fs::write(root.join(".plaintext"), "").unwrap();
        None
    };
    let write = |name: &str, text: &str| {
        let raw = match &key {
            Some(key) => careerbrew_vault::seal(key, text.as_bytes()).unwrap(),
            None => text.as_bytes().to_vec(),
        };
        fs::write(root.join(name), raw).unwrap()
    };
    match case.args[1] {
        "decide" => {
            // Each run restores the snapshot before it decides the receipt.
            common::mark_test_owner(&root);
            write("approvals.json", RECEIPT);
        }
        "answer" => write(
            "learn/alpha/concepts.yaml",
            "concepts:\n- id: deploy\n  section: ops\n",
        ),
        "tour" => {
            fs::create_dir_all(snap.join("home/src")).unwrap();
            fs::write(snap.join("home/src/main.txt"), "one\ntwo\n").unwrap();
            fs::write(snap.join("home/guide.json"), TOUR).unwrap();
            let manifest = serde_json::json!({"sources":[{"kind":"repo","label":"src","path":h.home.join("src")}]});
            write("learn/alpha/manifest.json", &manifest.to_string());
        }
        _ => {}
    }
    h
}

fn args<'a>(case: &Case, guide: &'a str) -> Vec<&'a str> {
    let mut args = case.args.to_vec();
    if args[1] == "tour" {
        args.push(guide);
    }
    args
}

#[test]
fn decisions_and_learning_match_python() {
    strict(NOW);
    for case in CASES {
        let mut reference = None;
        for (sealed, terms) in [(false, false), (false, true), (true, false), (true, true)] {
            let h = home(case, sealed, terms);
            let guide = h.home.join("guide.json");
            let args = args(case, guide.to_str().unwrap());
            if args[1] == "answer" {
                // #3349: this legacy deck has no title. Only its subject digest is new.
                oracle::compare_answer(&h, &args, case.records[0], "");
            } else {
                oracle::assert_same(&h, &args, true, case.records[0]);
            }
            let written: Vec<_> = case
                .records
                .iter()
                .map(|name| {
                    let raw = fs::read(h.data.join(name)).unwrap();
                    assert_eq!(raw.starts_with(careerbrew_vault::MAGIC), sealed, "{name}");
                    if sealed {
                        let key = fs::read_to_string(&h.key).unwrap();
                        careerbrew_vault::open(Some(key.trim()), &raw).unwrap()
                    } else {
                        raw
                    }
                })
                .collect();
            assert_eq!(reference.get_or_insert_with(|| written.clone()), &written);
        }
    }
}

#[test]
fn unreadable_destination_prevents_the_first_write() {
    strict(NOW);
    for case in CASES {
        for missing in [true, false] {
            let h = home(case, true, false);
            let guide = h.home.join("guide.json");
            let args = args(case, guide.to_str().unwrap());
            common::restore(&h);
            let other = home(case, true, false);
            common::restore(&other);
            let wrong = fs::read_to_string(&other.key).unwrap();
            let path = h.data.join(case.records.last().unwrap());
            let snapshot = h
                ._dir
                .path()
                .join("snap/data")
                .join(case.records.last().unwrap());
            fs::create_dir_all(snapshot.parent().unwrap()).unwrap();
            let old = careerbrew_vault::seal(wrong.trim(), b"existing record").unwrap();
            fs::write(snapshot, &old).unwrap();
            if missing {
                fs::remove_file(h._dir.path().join("snap").join("home/backup.key")).unwrap();
            }
            let got = common::observe(&h, &args, &Side::Native);
            assert_eq!(fs::read(&path).unwrap(), old);
            assert_eq!(std::path::Path::new(&h.key).exists(), !missing);
            if args[0] == "approvals" {
                assert_eq!(got.code, Some(2), "{args:?}");
                let message = if missing {
                    "is missing but data files are encrypted"
                } else {
                    "cannot decrypt a data file"
                };
                assert!(got.stdout.contains(message), "{args:?}");
                assert!(got.events.iter().any(|event| event.contains("vaulterror")));
                let start = oracle::start_with(&h, &args, |name, text| {
                    if name == "approvals.json" {
                        // The wrong key and nonce change on each run.
                        format!("unreadable approval record ({})", text.len())
                    } else {
                        text
                    }
                });
                let want = oracle::answer(
                    &format!("unreadable-approval-{missing}"),
                    serde_json::json!([start, missing]),
                    || {
                        let mut want = common::observe(&h, &args, &Side::Python);
                        let lock = common::file_line(".approvals.json.lock", b"");
                        want.files.retain(|file| file != &lock);
                        assert_eq!(fs::read(&path).unwrap(), old);
                        assert_eq!(std::path::Path::new(&h.key).exists(), !missing);
                        oracle::result(&want)
                    },
                );
                assert_eq!(oracle::result(&got), want, "{args:?}");
            } else {
                assert_eq!(got.code, Some(64), "{args:?}");
                assert!(got.stdout.is_empty(), "{args:?}");
                assert!(got.events.is_empty());
            }
            if case.records.len() > 1 {
                assert!(!h.data.join(case.records[0]).exists());
            }
        }
    }
}
