//! A manual sent update after the user has seen a draft.
mod common;
#[path = "common/oracle.rs"]
mod oracle;

use careerbrew_feed::feed;
use common::{strict, Home, Setup, Side};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

const NOW: &str = "2026-11-20T09:00:00";
const SHOWN: &str = "day/pm-shown-2026-11-20.json";
const SENT: &str = "day/pm-sent-2026-11-20.md";
const HISTORY: &str = "day/pm-edits.jsonl";
const DRAFT: &str = r#"{"raw":"Today: first draft","shown":"Today: first draft"}"#;

fn home(sealed: bool, terms: bool) -> Home {
    let h = oracle::prepare_setup(&Setup {
        id: "sealed-update",
        cli: &[],
        files: &[],
    });
    let snap = h._dir.path().join("snap");
    let root = snap.join("data");
    fs::create_dir_all(root.join("day")).unwrap();
    fs::write(snap.join("home/update.txt"), "Today: revised draft\n").unwrap();
    if terms {
        fs::write(root.join("sensitive-terms.txt"), "learned\nupdate\n").unwrap();
    }
    let draft = if sealed {
        let key =
            careerbrew_vault::synthetic::key_for_data(&root, &snap.join("home/backup.key"), true)
                .unwrap();
        careerbrew_vault::seal(&key, DRAFT.as_bytes()).unwrap()
    } else {
        fs::write(root.join(".plaintext"), "").unwrap();
        DRAFT.as_bytes().to_vec()
    };
    fs::write(root.join(SHOWN), draft).unwrap();
    h
}

#[test]
fn shown_updates_match_python() {
    strict(NOW);
    let mut reference = None;
    for (sealed, terms) in [(false, false), (false, true), (true, false), (true, true)] {
        let h = home(sealed, terms);
        let file = h.home.join("update.txt");
        let args = ["day", "pm-sent", file.to_str().unwrap()];
        oracle::assert_same(&h, &args, true, "shown draft");
        let records = [SENT, HISTORY].map(|name| {
            let bytes = fs::read(h.data.join(name)).unwrap();
            assert_eq!(bytes.starts_with(careerbrew_vault::MAGIC), sealed, "{name}");
            if sealed {
                let key = fs::read_to_string(&h.key).unwrap();
                careerbrew_vault::open(Some(key.trim()), &bytes).unwrap()
            } else {
                bytes
            }
        });
        assert_eq!(reference.get_or_insert_with(|| records.clone()), &records);
    }
}

// Include empty folders, locks and the CLI event log. The usual command
// comparison normalizes event rows and skips directories.
fn snapshot(dir: &Path) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    let mut entries = BTreeMap::new();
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
fn bad_key_preserves_sent_history_and_receipts() {
    strict(NOW);
    let other = home(true, false);
    common::restore(&other);
    let wrong = fs::read_to_string(&other.key).unwrap();
    let root = Path::new("");
    let feeds = [feed::events_path(root), feed::originals_path(root)];
    let files = [
        SHOWN,
        SENT,
        HISTORY,
        "day/pm-resets.json",
        "day/pm-sent-receipt-2026-11-20.json",
        "day/pm-sent-outcome-2026-11-20.json",
        "work/projects.yaml",
        "work/sources.yaml",
        "work/connectors.yaml",
        "settings.yaml",
    ];
    for path in files
        .map(Path::new)
        .into_iter()
        .chain(feeds.iter().map(PathBuf::as_path))
    {
        let name = path.display();
        for missing in [true, false] {
            let h = home(true, false);
            common::restore(&h);
            // Only the selected file needs a key. Exercise late reads too.
            fs::write(h.data.join(SHOWN), DRAFT).unwrap();
            if feeds.iter().any(|file| file == path) {
                // Clearing a manual update falls back to the feed when
                // pm_slack is set and there is no receipt.
                fs::write(
                    h.data.join("settings.yaml"),
                    "pm_slack: synthetic-recipient\n",
                )
                .unwrap();
                fs::write(h.data.join(SENT), "Previous update\n").unwrap();
                fs::write(h.home.join("update.txt"), "").unwrap();
            }
            let path = h.data.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            let old = careerbrew_vault::seal(wrong.trim(), b"old record").unwrap();
            fs::write(&path, &old).unwrap();
            if missing {
                fs::remove_file(&h.key).unwrap();
            }
            let before = snapshot(&h.data);
            let file = h.home.join("update.txt");
            let got = common::observe_current(
                &h,
                &["day", "pm-sent", file.to_str().unwrap()],
                &Side::Native,
            );
            assert!(
                snapshot(&h.data) == before,
                "{name}, missing={missing}, exit={:?}",
                got.code
            );
            assert_eq!(got.code, Some(64), "{name}, missing={missing}");
            assert!(got.events.is_empty() && got.stdout.is_empty());
            assert_eq!(Path::new(&h.key).exists(), !missing, "{name}");
        }
    }
}
