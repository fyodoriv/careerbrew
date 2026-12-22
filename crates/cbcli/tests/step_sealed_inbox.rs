//! The same inbox refresh in plaintext and encrypted homes.
mod common;
#[path = "common/oracle.rs"]
mod oracle;

use common::{strict, Home, Setup, Side};
use std::fs;
use std::path::Path;

const NOW: &str = "2026-11-20T09:00:00+00:00";
const INBOX: &str = "day/inbox.json";
const ARGS: &[&str] = &["day", "inbox"];
const KEPT: &str = r#"{"items":[{"id":"plugin-aaaa1111","type":"proposal","kind":"plugin","status":"dismissed","data":{"plugin":"demo","ref":"r1"}}]}"#;

fn home(sealed: bool, terms: bool, existing: bool) -> Home {
    let h = oracle::prepare_setup(&Setup {
        id: "sealed-inbox",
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
        fs::write(root.join("sensitive-terms.txt"), "proposal\ngoal\n").unwrap();
    }
    if existing {
        fs::create_dir_all(root.join("day")).unwrap();
        let bytes = match &key {
            Some(key) => careerbrew_vault::seal(key, KEPT.as_bytes()).unwrap(),
            None => KEPT.as_bytes().to_vec(),
        };
        fs::write(root.join(INBOX), bytes).unwrap();
    }
    h
}

#[test]
fn refreshes_like_python_and_preserves_decisions() {
    strict(NOW);
    for existing in [false, true] {
        let mut reference = None;
        for (sealed, terms) in [(false, false), (false, true), (true, false), (true, true)] {
            let h = home(sealed, terms, existing);
            oracle::assert_same(&h, ARGS, true, "day inbox");
            if oracle::recording() {
                // The console in the frozen checkout uses Python. Inspect the native bytes.
                assert_eq!(common::observe(&h, ARGS, &Side::Native).code, Some(0));
            }
            let bytes = fs::read(h.data.join(INBOX)).unwrap();
            assert_eq!(bytes.starts_with(careerbrew_vault::MAGIC), sealed);
            let text = if sealed {
                let key = fs::read_to_string(&h.key).unwrap();
                careerbrew_vault::open(Some(key.trim()), &bytes).unwrap()
            } else {
                bytes
            };
            let inbox: serde_json::Value = serde_json::from_slice(&text).unwrap();
            let items = inbox["items"].as_array().unwrap();
            assert!(items.iter().any(|i| i["kind"] == "goal"));
            assert_eq!(items.iter().any(|i| i["status"] == "dismissed"), existing);
            assert_eq!(reference.get_or_insert_with(|| text.clone()), &text);
        }
    }
}

#[test]
fn refuses_bad_keys_before_creating_a_lock_or_key() {
    strict(NOW);
    let other = home(true, false, true);
    common::restore(&other);
    let events = careerbrew_feed::feed::events_path(Path::new(""));
    for name in [
        INBOX,
        events.to_str().unwrap(),
        "work/tasks.yaml",
        "work/evidence.jsonl",
        "settings.yaml",
        "ladders/sample.yaml",
    ] {
        for missing in [true, false] {
            let h = home(true, false, false);
            common::restore(&h);
            let record = h.data.join(name);
            fs::create_dir_all(record.parent().unwrap()).unwrap();
            fs::copy(other.data.join(INBOX), record).unwrap();
            if missing {
                fs::remove_file(&h.key).unwrap();
            }
            let before = snapshot(&h.data);
            let got = common::observe_current(&h, ARGS, &Side::Native);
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
