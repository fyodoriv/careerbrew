//! Corporate readiness in a synthetic home before and after encryption.
mod common;

use careerbrew_setup::{machine, plugins};
use common::{Home, Setup};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

fn run(h: &Home, args: &[&str], expected: i32) -> String {
    let mut cmd = Command::new(common::BIN);
    common::base(&mut cmd, h);
    let out = cmd
        .args(args)
        .env("TZ", "UTC")
        .env("CAREERBREW_EVENTS", "off")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(expected), "{args:?}");
    String::from_utf8(out.stdout).unwrap()
}

fn check(h: &Home, name: &str, ok: bool) {
    // Other readiness rows fail on this deliberately incomplete home.
    let out = run(h, &["machine", "ready"], 1);
    let mut rows = out.lines().filter(|line| line.contains(name));
    let row = rows.next().unwrap_or_else(|| panic!("missing {name}"));
    assert_eq!(
        row.split_whitespace().next(),
        Some(if ok { "ok" } else { "FAIL" }),
        "{name}"
    );
    assert!(rows.next().is_none(), "duplicate {name}");
}

fn reader_leftovers(h: &Home) {
    let name = "no job-hunt folders on this machine";
    let folder = h.data.join("tutor");
    fs::create_dir_all(&folder).unwrap();
    check(h, name, true);
    for file in ["readiness.jsonl", ".readiness.jsonl.123.abc.tmp"] {
        let path = folder.join(file);
        fs::write(&path, "{}\n").unwrap();
        check(h, name, false);
        fs::remove_file(path).unwrap();
    }
    fs::write(folder.join(".DS_Store"), [0]).unwrap();
    fs::write(folder.join(".readiness.jsonl.lock"), "").unwrap();
    check(h, name, true);
    machine::set_role("corporate", "").unwrap();
    assert!(!folder.exists());
}

fn install_plugin(h: &Home, terms: &str) {
    let source = h._dir.path().join("source");
    fs::create_dir_all(source.join("ladders")).unwrap();
    fs::write(source.join("ladders/fixture.yaml"),
        "id: fixture-eng\nlevels: [senior]\ncompetencies:\n  - {id: d, name: D, weight: 1, signals: {}, expect: {senior: 1}}\n").unwrap();
    fs::write(source.join("terms.txt"), terms).unwrap();
    fs::write(source.join(plugins::MANIFEST),
        "name: fixture\nversion: 0.1.0\nprovides: {ladders: ladders/*.yaml}\nsensitive_terms: terms.txt\n").unwrap();
    run(h, &["plugin", "add", source.to_str().unwrap()], 0);
    // The native encrypt command requires an existing key outside the home.
    careerbrew_vault::backup::load_key(&h.data, h.key.as_ref(), true).unwrap();
}

#[test]
fn overlapping_plugin_terms_refuse_encryption_without_writes() {
    common::strict("2026-11-30T09:00:00");
    // Force a possible old tempdir suffix. The final 5 matches the other
    // term's initial S, so the order of equal-length replacements matters.
    let suffix = ".tmpabc125";
    let terms = [format!("SampleOne{suffix}"), format!("SampleTwo{suffix}")];
    assert!(careerbrew_policy::canary::overlapping_ties(&terms));
    let h = common::prepare_step(
        &Setup {
            id: "machine-overlapping-terms",
            cli: &[],
            files: &[
                (".plaintext", ""),
                ("machine.yaml", "role: corporate\n"),
                ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n"),
            ],
        },
        tempfile::tempdir().unwrap(),
        |h, _| install_plugin(h, &format!("{}\n", terms.join("\n"))),
    );
    common::assert_refused_unwritten(&h, &["data", "encrypt"], "overlapping terms");
}

fn plugin_after_encryption(h: &Home) {
    // Fixed, distinct lengths. Assemble the terms outside the scanned text.
    let terms = concat!("SampleOne", "Qzk\n", "SampleTwo", "Vjqk\n");
    install_plugin(h, terms);
    run(h, &["data", "encrypt"], 0);
    assert!(!h.data.join(".plaintext").exists());
    assert_eq!(plugins::verify().unwrap(), [("fixture".to_owned(), true)]);
    let installed = fs::read(h.data.join("plugins/fixture/terms.txt")).unwrap();
    assert!(!installed.starts_with(careerbrew_vault::MAGIC));
    assert_eq!(installed, terms.as_bytes());
    check(h, "installed plugins match their lock hashes", true);
    check(h, "the careerbrew repo has no company terms", true);
    assert!(!run(h, &["data", "status"], 0).contains("still plaintext"));
}

// Only this test changes the parent environment. The setup library uses that
// environment and the example profile from the checkout.
#[test]
fn readiness_uses_file_contents_and_preserves_installed_plugins() {
    common::strict("2026-11-30T09:00:00");
    let mut h = common::prepare_step(
        &Setup {
            id: "machine-readiness",
            cli: &[],
            files: &[
                (".plaintext", ""),
                ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n"),
            ],
        },
        tempfile::tempdir().unwrap(),
        |_, _| {},
    );
    common::synthetic_index(&mut h);
    env::set_current_dir(common::repo()).unwrap();
    env::set_var("HOME", &h.home);
    env::set_var("CAREERBREW_HOME", &h.data);
    env::set_var("CAREERBREW_KEY_FILE", &h.key);
    env::set_var("CAREERBREW_EVENTS", "off");
    env::remove_var("CAREERBREW_ENCRYPT");
    machine::set_role("corporate", "").unwrap();
    reader_leftovers(&h);
    plugin_after_encryption(&h);
}

#[test]
fn encrypt_without_a_key_forwards_without_changing_files() {
    fn contents(folder: &Path) -> std::collections::BTreeMap<PathBuf, Vec<u8>> {
        fs::read_dir(folder)
            .unwrap()
            .map(|entry| {
                let path = entry.unwrap().path();
                // This fixture has only regular files. A new folder also fails.
                assert!(path.symlink_metadata().unwrap().is_file());
                let bytes = fs::read(&path).unwrap();
                (path, bytes)
            })
            .collect()
    }
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("records");
    let home = root.path().join("home");
    fs::create_dir(&data).unwrap();
    fs::create_dir(&home).unwrap();
    fs::write(data.join(".plaintext"), "").unwrap();
    fs::write(data.join("settings.yaml"), "timezone: UTC\n").unwrap();
    let key = home.join("backup.key");
    assert!(!key.exists());
    let before = (contents(&home), contents(&data));
    let output = Command::new(common::BIN)
        .env_clear()
        .current_dir(common::repo())
        .env("HOME", &home)
        .env("CAREERBREW_HOME", &data)
        .env("CAREERBREW_KEY_FILE", &key)
        .env("TZ", "UTC")
        // The hand-over count would land under HOME (#1682).
        .env("XDG_STATE_HOME", "/dev/null")
        .args(["data", "encrypt"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(64));
    assert!(output.stdout.is_empty());
    assert_eq!(output.stderr, b"native: unsupported data.encrypt\n");
    assert_eq!((contents(&home), contents(&data)), before);
}
