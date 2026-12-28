//! Writers that output alone cannot show: many processes on one evidence log
//! (`test_rust05e_mixed_writers.py`), many atomic writes of one file
//! (`test_rust05d_key_interop.py`) and a term appended to an unpadded sealed
//! terms file (`test_vault.py`). Synthetic data only.
use careerbrew_vault::{atomic, store::Store, synthetic};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Barrier;

fn home() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let (root, key) = (base.join("data"), base.join("key/backup.key"));
    std::fs::create_dir_all(&root).unwrap();
    synthetic::key_for_data(&root, &key, true).unwrap();
    (dir, root, key)
}

fn native(root: &Path, key: &Path, args: &[&str]) {
    let done = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
        .args(args)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", root.parent().unwrap())
        .env("CAREERBREW_HOME", careerbrew_vault::test_home::marked(root))
        .env("CAREERBREW_KEY_FILE", key)
        .env("CAREERBREW_EVENTS", "off")
        .env("CAREERBREW_NOW", "2026-11-20T09:00:00+00:00")
        .env("TZ", "UTC")
        .output()
        .unwrap();
    assert!(done.status.success(), "{args:?}: {done:?}");
}

#[test]
fn concurrent_processes_keep_every_evidence_row() {
    for seal in [true, false] {
        let (_dir, root, key) = home();
        if !seal {
            std::fs::write(root.join(careerbrew_vault::bulk::MARKER), "off\n").unwrap();
        }
        std::thread::scope(|scope| {
            for writer in 0..8 {
                let (root, key) = (&root, &key);
                scope.spawn(move || {
                    for row in 0..10 {
                        let title = format!("synthetic row {writer}-{row}");
                        native(root, key, &["work", "note", &title]);
                    }
                });
            }
        });
        let raw = std::fs::read(root.join("work/evidence.jsonl")).unwrap();
        assert_eq!(raw.starts_with(careerbrew_vault::MAGIC), seal);
        let secret = std::fs::read_to_string(&key).unwrap();
        let text = careerbrew_vault::open(Some(secret.trim()), &raw).unwrap();
        let text = String::from_utf8(text).unwrap();
        let rows: std::collections::BTreeSet<&str> = text.lines().collect();
        assert_eq!((text.lines().count(), rows.len()), (80, 80), "seal: {seal}");
    }
}

#[test]
fn concurrent_atomic_writers_leave_one_whole_file_and_no_temp() {
    let (_dir, root, key) = home();
    let secret = std::fs::read_to_string(&key).unwrap();
    let path = root.join("mixed.json");
    let start = Barrier::new(20);
    std::thread::scope(|scope| {
        for writer in 0..20 {
            let (path, start, secret) = (&path, &start, secret.trim());
            scope.spawn(move || {
                start.wait();
                atomic::write_text(path, Some(secret), true, &format!("w-{writer}")).unwrap();
            });
        }
    });
    let raw = std::fs::read(&path).unwrap();
    let text = careerbrew_vault::open(Some(secret.trim()), &raw).unwrap();
    assert!((0..20).any(|writer| text == format!("w-{writer}").into_bytes()));
    let names: Vec<_> = std::fs::read_dir(&root)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(names, ["mixed.json"]);
}

#[test]
fn decrypt_adds_the_newline_an_unpadded_terms_file_lacks() {
    let (_dir, root, key) = home();
    let keys = |create| synthetic::key_for_data(&root, &key, create);
    let terms = root.join("sensitive-terms.txt");
    let original = format!("{:<32}", "synthetic-term");
    Store::new(&root, true, &keys)
        .write_text(&terms, &original)
        .unwrap();
    let mut raw = std::fs::read(&terms).unwrap();
    assert!(!raw.ends_with(b"="), "the token must be unpadded");
    raw.extend_from_slice(b"zorblax\n");
    std::fs::write(&terms, raw).unwrap();
    native(&root, &key, &["data", "decrypt", "--yes"]);
    let plain = std::fs::read_to_string(&terms).unwrap();
    assert_eq!(plain, format!("{original}\nzorblax\n"));
}
