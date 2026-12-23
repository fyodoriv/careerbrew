//! Compare a local plugin reinstall with the frozen Python implementation.
mod common;
#[path = "common/oracle.rs"]
mod oracle;

use common::{strict, Home, Setup, Side};
use serde_json::{json, Value};
use std::{fs, path::Path};

const ARGS: &[&str] = &["plugin", "add", "~/src"];
const LOCK: &str = "plugins.lock.json";
const INSTALLED: &str = "plugins/synth-plugin/careerbrew-plugin.yaml";

fn home(sealed: bool, terms: bool) -> Home {
    let home = oracle::prepare_setup(&Setup {
        id: "plugin-reinstall",
        cli: &[],
        files: &[
            (
                concat!("../ho", "me/src/careerbrew-plugin.yaml"),
                "name: synth-plugin\nversion: 0.2.0\n",
            ),
            (INSTALLED, "name: synth-plugin\nversion: 0.1.0\n"),
            ("plugins/synth-plugin/old.md", "old synthetic notes\n"),
        ],
    });
    let root = home._dir.path().join("snap/data");
    let lock = r#"{"plugins":{"synth-plugin":{"name":"synth-plugin","version":"0.1.0","commands":[],"first_installed_at":"2026-11-01T08:00:00+00:00"}}}"#;
    if sealed {
        let key = careerbrew_vault::synthetic::key_for_data(
            &root,
            &home._dir.path().join("snap/home/backup.key"),
            true,
        )
        .unwrap();
        fs::write(
            root.join(LOCK),
            careerbrew_vault::seal(&key, lock.as_bytes()).unwrap(),
        )
        .unwrap();
    } else {
        fs::write(root.join(".plaintext"), "").unwrap();
        fs::write(root.join(LOCK), lock).unwrap();
    }
    if terms {
        fs::write(root.join("sensitive-terms.txt"), "synth-plugin\n").unwrap();
    }
    home
}

fn lock_digest(home: &Home, sealed: bool) -> String {
    let raw = fs::read(home.data.join(LOCK)).unwrap();
    let encrypted = raw.starts_with(careerbrew_vault::MAGIC) || raw.starts_with(b"gAAAAA");
    assert_eq!(encrypted, sealed);
    let plain = if sealed {
        let key = fs::read_to_string(&home.key).unwrap();
        careerbrew_vault::open(Some(key.trim()), &raw).unwrap()
    } else {
        raw
    };
    let path = home.home.canonicalize().unwrap();
    let portable = String::from_utf8(plain)
        .unwrap()
        .replace(path.to_str().unwrap(), "<home>");
    careerbrew_day::sha256_hex(&portable)
}

#[test]
fn plugin_reinstall_matches_python() {
    strict("2026-11-20T09:00:00+00:00");
    for (sealed, terms) in [(true, false), (true, true), (false, false), (false, true)] {
        let home = home(sealed, terms);
        let key = oracle::next_case();
        let expected = oracle::answer(&key, json!(oracle::start(&home, ARGS)), || {
            let result = common::observe(&home, ARGS, &Side::Python);
            assert_eq!(result.code, Some(0), "{}", result.stdout);
            json!({"result": oracle::result(&result), "lock": lock_digest(&home, sealed)})
        });
        let actual = common::observe(&home, ARGS, &Side::Native);
        assert_eq!(actual.code, Some(0), "sealed={sealed}, terms={terms}");
        assert_eq!(actual, oracle::observed(expected["result"].clone()));
        assert_eq!(Value::String(lock_digest(&home, sealed)), expected["lock"]);
    }
}

#[test]
fn plugin_reinstall_with_a_missing_or_wrong_key_leaves_home_intact() {
    strict("2026-11-20T09:00:00+00:00");
    for wrong in [false, true] {
        let home = home(true, false);
        common::restore(&home);
        let lock = home.data.join(LOCK);
        let before = fs::read(&lock).unwrap();
        let manifest = fs::read(home.data.join(INSTALLED)).unwrap();
        fs::remove_file(&home.key).unwrap();
        if wrong {
            let other = tempfile::tempdir().unwrap();
            let other_key = other.path().join("backup.key");
            careerbrew_vault::synthetic::key_for_data(other.path(), &other_key, true).unwrap();
            fs::copy(other_key, &home.key).unwrap();
        }
        let result = common::observe_current(&home, ARGS, &Side::Native);
        assert_eq!(result.code, Some(64));
        assert!(result.stdout.is_empty() && result.events.is_empty());
        assert_eq!(fs::read(lock).unwrap(), before);
        assert_eq!(fs::read(home.data.join(INSTALLED)).unwrap(), manifest);
        assert!(home.data.join("plugins/synth-plugin/old.md").is_file());
        assert_eq!(fs::read_dir(home.data.join("plugins")).unwrap().count(), 1);
        assert_eq!(Path::new(&home.key).exists(), wrong);
    }
}
