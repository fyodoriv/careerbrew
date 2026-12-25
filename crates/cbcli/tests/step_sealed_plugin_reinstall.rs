// Named exception to clippy.toml: a test checks that a written stamp is strict RFC 3339 (#2095).
#![allow(clippy::disallowed_methods)]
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
const SETTINGS: &str = "settings.yaml";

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
            &home
                ._dir
                .path()
                .join("snap")
                .join("home")
                .join("backup.key"),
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

fn lock_text(home: &Home, sealed: bool) -> String {
    let raw = fs::read(home.data.join(LOCK)).unwrap();
    let encrypted = raw.starts_with(careerbrew_vault::MAGIC) || raw.starts_with(b"gAAAAA");
    assert_eq!(encrypted, sealed);
    let plain = if sealed {
        let key = fs::read_to_string(&home.key).unwrap();
        careerbrew_vault::open(Some(key.trim()), &raw).unwrap()
    } else {
        raw
    };
    String::from_utf8(plain).unwrap()
}

fn lock_digest(home: &Home, sealed: bool) -> String {
    let path = home.home.canonicalize().unwrap();
    let portable = lock_text(home, sealed).replace(path.to_str().unwrap(), "<home>");
    careerbrew_day::sha256_hex(&portable)
}

#[test]
fn plugin_reinstall_in_an_encrypted_home_uses_the_live_clock() {
    let fixture = home(true, true);
    common::restore(&fixture);
    let key = fs::read_to_string(&fixture.key).unwrap();
    let settings = careerbrew_vault::seal(key.trim(), b"timezone: Etc/UTC\n").unwrap();
    fs::write(fixture.data.join("settings.yaml"), &settings).unwrap();
    let start = chrono::Utc::now().timestamp();
    let result = common::observe_configured(&fixture, ARGS, &Side::Native, |command| {
        command.env_remove("CAREERBREW_NOW");
    });
    let end = chrono::Utc::now().timestamp();
    assert_eq!(result.code, Some(0));
    let lock: Value = serde_json::from_str(&lock_text(&fixture, true)).unwrap();
    let entry = &lock["plugins"]["synth-plugin"];
    assert_eq!(entry["first_installed_at"], "2026-11-01T08:00:00+00:00");
    let installed =
        chrono::DateTime::parse_from_rfc3339(entry["installed_at"].as_str().unwrap()).unwrap();
    assert_eq!(installed.offset().local_minus_utc(), 0);
    assert!((start..=end).contains(&installed.timestamp()));
    assert_eq!(
        fs::read(fixture.data.join("settings.yaml")).unwrap(),
        settings
    );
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
        let fixture = home(true, false);
        common::restore(&fixture);
        let lock = fixture.data.join(LOCK);
        let before = fs::read(&lock).unwrap();
        let manifest = fs::read(fixture.data.join(INSTALLED)).unwrap();
        fs::remove_file(&fixture.key).unwrap();
        if wrong {
            let other = home(true, false);
            common::restore(&other);
            fs::copy(&other.key, &fixture.key).unwrap();
        }
        let result = common::observe_configured(&fixture, ARGS, &Side::Native, |command| {
            command.env_remove("CAREERBREW_NOW");
        });
        assert_eq!(result.code, Some(64));
        assert!(result.stdout.is_empty() && result.events.is_empty());
        assert_eq!(fs::read(lock).unwrap(), before);
        assert_eq!(fs::read(fixture.data.join(INSTALLED)).unwrap(), manifest);
        assert!(fixture.data.join("plugins/synth-plugin/old.md").is_file());
        assert_eq!(
            fs::read_dir(fixture.data.join("plugins")).unwrap().count(),
            1
        );
        assert_eq!(Path::new(&fixture.key).exists(), wrong);
    }
}

fn assert_settings_refused(fixture: &Home) {
    let watched = [LOCK, SETTINGS, INSTALLED, "plugins/synth-plugin/old.md"];
    let before = watched.map(|file| fs::read(fixture.data.join(file)).unwrap());
    let key = fs::read(&fixture.key).unwrap();
    let result = common::observe_configured(fixture, ARGS, &Side::Native, |command| {
        command.env_remove("CAREERBREW_NOW");
    });
    assert_eq!(result.code, Some(64));
    assert!(result.stdout.is_empty() && result.events.is_empty());
    assert_eq!(
        watched.map(|file| fs::read(fixture.data.join(file)).unwrap()),
        before
    );
    assert_eq!(fs::read(&fixture.key).unwrap(), key);
    assert_eq!(
        fs::read_dir(fixture.data.join("plugins")).unwrap().count(),
        1
    );
}

#[test]
fn plugin_reinstall_refuses_an_invalid_time_zone() {
    let fixture = home(true, false);
    common::restore(&fixture);
    fs::write(fixture.data.join(SETTINGS), "timezone: Mars/Olympus\n").unwrap();
    assert_settings_refused(&fixture);
}

#[test]
fn plugin_reinstall_checks_sealed_settings_with_a_plaintext_lock() {
    let fixture = home(true, false);
    common::restore(&fixture);
    let lock = lock_text(&fixture, true);
    fs::write(fixture.data.join(LOCK), lock).unwrap();
    let key = fs::read_to_string(&fixture.key).unwrap();
    let settings = careerbrew_vault::seal(key.trim(), b"timezone: Etc/UTC\n").unwrap();
    fs::write(fixture.data.join(SETTINGS), settings).unwrap();
    let other = home(true, false);
    common::restore(&other);
    fs::copy(&other.key, &fixture.key).unwrap();
    assert_settings_refused(&fixture);
}

#[test]
fn plugin_reinstall_preserves_nested_directory_permissions() {
    use std::os::unix::fs::PermissionsExt;

    let fixture = home(true, false);
    common::restore(&fixture);
    let nested = fixture.home.join("src/notes/restricted");
    fs::create_dir_all(&nested).unwrap();
    fs::set_permissions(&nested, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(nested.join("readme.md"), "synthetic notes\n").unwrap();
    let result = common::observe_current(&fixture, ARGS, &Side::Native);
    assert_eq!(result.code, Some(0));
    let installed = fixture.data.join("plugins/synth-plugin/notes/restricted");
    assert_eq!(
        fs::metadata(installed).unwrap().permissions().mode() & 0o777,
        0o700
    );
}
