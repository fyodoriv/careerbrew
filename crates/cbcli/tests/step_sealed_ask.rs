//! A live session with a link recheck reaches the question writer.
mod common;
#[path = "common/oracle.rs"]
mod oracle;

use common::{strict, Home, Setup, Side};
use std::fs;
use std::path::Path;

const NOW: &str = "2026-11-20T09:00:00+00:00";
const DAY: &str = "day/work-2026-11-20.json";
const CARRIED: &str = "day/work-2026-11-06.json";
const PROJECTS: &str = "work/projects.yaml";
const SESSIONS: &str = "work/sessions.json";
const ASK: &[&str] = &[
    "work",
    "session",
    "ask",
    "sess-1",
    "Ready?",
    "--recheck",
    "https://example.com/open",
];

fn home(sealed: bool, terms: bool) -> Home {
    let h = oracle::prepare_setup(&Setup {
        id: "sealed-ask",
        cli: &[],
        files: &[],
    });
    let snap = h._dir.path().join("snap");
    let root = snap.join("data");
    fs::create_dir_all(&root).unwrap();
    let key = if sealed {
        Some(
            careerbrew_vault::synthetic::key_for_data(&root, &snap.join("home/backup.key"), true)
                .unwrap(),
        )
    } else {
        fs::write(root.join(".plaintext"), "").unwrap();
        None
    };
    if terms {
        fs::write(root.join("sensitive-terms.txt"), "question\nsess-1\n").unwrap();
    }
    for (rel, text) in [
        (PROJECTS, "projects:\n  sample: {}\n"),
        (
            SESSIONS,
            r#"{"claims":[],"sessions":[{"day":"2026-11-20","ended":"","id":"sess-1","project":"sample","started":"2026-11-20T08:00:00+00:00"}]}"#,
        ),
        (DAY, r#"{"rows":[],"keep":true}"#),
        (CARRIED, r#"{"questions":[]}"#),
    ] {
        let path = root.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let bytes = match &key {
            Some(key) => careerbrew_vault::seal(key, text.as_bytes()).unwrap(),
            None => text.as_bytes().to_vec(),
        };
        fs::write(path, bytes).unwrap();
    }
    h
}

#[test]
fn saves_a_session_question_like_python() {
    strict(NOW);
    let mut reference = None;
    for (sealed, terms) in [(false, false), (false, true), (true, false), (true, true)] {
        let h = home(sealed, terms);
        oracle::assert_same(&h, ASK, true, "session question");
        let bytes = fs::read(h.data.join(DAY)).unwrap();
        assert_eq!(bytes.starts_with(careerbrew_vault::MAGIC), sealed);
        let text = if sealed {
            let key = fs::read_to_string(&h.key).unwrap();
            careerbrew_vault::open(Some(key.trim()), &bytes).unwrap()
        } else {
            bytes
        };
        let day: serde_json::Value = serde_json::from_slice(&text).unwrap();
        assert_eq!(day["keep"], true);
        assert_eq!(day["questions"].as_array().unwrap().len(), 1);
        assert_eq!(reference.get_or_insert_with(|| text.clone()), &text);
    }
}

#[test]
fn refuses_bad_keys_before_either_lock() {
    strict(NOW);
    let other = home(true, false);
    common::restore(&other);
    for name in [SESSIONS, PROJECTS, DAY, CARRIED] {
        for missing in [true, false] {
            let h = home(true, false);
            common::restore(&h);
            // Leave only the selected file sealed to exercise late reads.
            let plain = home(false, false);
            common::restore(&plain);
            for rel in [SESSIONS, PROJECTS, DAY, CARRIED] {
                let from = if rel == name { &other } else { &plain };
                fs::copy(from.data.join(rel), h.data.join(rel)).unwrap();
            }
            if missing {
                fs::remove_file(&h.key).unwrap();
            }
            let before = snapshot(&h.data);
            let got = common::observe_current(&h, ASK, &Side::Native);
            assert_eq!(got.code, Some(64), "{name}, missing={missing}");
            assert!(got.stdout.is_empty() && got.events.is_empty());
            assert!(before == snapshot(&h.data), "{name}, missing={missing}");
            assert_eq!(Path::new(&h.key).exists(), !missing);
        }
    }
}

fn snapshot(dir: &Path) -> std::collections::BTreeMap<std::path::PathBuf, Option<Vec<u8>>> {
    let mut entries = std::collections::BTreeMap::new();
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            entries.extend(snapshot(&path));
            entries.insert(path, None);
        } else {
            let bytes = fs::read(&path).unwrap();
            entries.insert(path, Some(bytes));
        }
    }
    entries
}

#[test]
fn damaged_plain_day_in_keyless_home_creates_nothing() {
    strict(NOW);
    for broken in ["{", r#"{"rows":[],"keep":1.5}"#, r#"{"questions":{}}"#] {
        let h = home(false, false);
        common::restore(&h);
        fs::remove_file(h.data.join(".plaintext")).unwrap();
        fs::write(h.data.join(DAY), broken).unwrap();
        assert!(!Path::new(&h.key).exists());
        let before = snapshot(&h.data);
        let got = common::observe_current(&h, ASK, &Side::Native);
        assert_eq!(got.code, Some(64));
        assert!(got.stdout.is_empty() && got.events.is_empty());
        assert!(
            !Path::new(&h.key).exists() && before == snapshot(&h.data),
            "side effect for {broken}"
        );
    }
}
