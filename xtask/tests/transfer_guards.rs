//! Backup, pairing and sync safety on fresh synthetic homes.
use careerbrew_vault::{
    backup, bulk, open, seal,
    store::Store,
    sync,
    synthetic_transfer::write_legacy_fixture,
    transfer::{Context, TransferError},
};
use std::{fs, os::unix::fs::symlink, path::Path, process::Command};

fn home() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join("records")).unwrap();
    dir
}

fn outside(message: &str) {
    assert!(message.contains("outside the data folder"), "{message}");
}

fn export(root: &Path, pair: &Path, dest: &Path) -> Result<(), sync::SyncError> {
    let keys = |_| panic!("an empty settings file needs no backup key");
    let store = Store::new(root, true, &keys);
    sync::export(
        dest,
        root,
        pair,
        sync::Role::Personal,
        "2026-01-01T00:00:00Z",
        &store,
    )?;
    Ok(())
}

#[test]
fn new_and_existing_keys_under_the_root_are_untouched() {
    const TEST: &str = "new_and_existing_keys_under_the_root_are_untouched";
    if let Ok(kind) = std::env::var("CB_KEY_CHILD") {
        let ctx = Context::from_env().unwrap();
        if kind == "backup" {
            outside(&ctx.cmd_backup_create().unwrap_err().message);
        } else {
            outside(
                &sync::pair_init(&ctx.pair_file, &ctx.root)
                    .unwrap_err()
                    .message,
            );
        }
        return;
    }
    let dir = home();
    let root = dir.path().join("records");
    let link = dir.path().join("alias");
    symlink(&root, &link).unwrap();
    for base in [&root, &link] {
        for kind in ["backup", "pair"] {
            let path = base.join("keys").join(kind);
            let refuse = || {
                let setting = if kind == "backup" {
                    "CAREERBREW_KEY_FILE"
                } else {
                    "CAREERBREW_PAIR_KEY_FILE"
                };
                let output = Command::new(std::env::current_exe().unwrap())
                    .args(["--exact", TEST])
                    .env_clear()
                    .env("CB_KEY_CHILD", kind)
                    .env("HOME", dir.path())
                    .env("CAREERBREW_HOME", &root)
                    .env("CAREERBREW_BACKUP_DIRS", dir.path().join("backups"))
                    .env("CAREERBREW_EVENTS", "off")
                    .env(setting, &path)
                    .current_dir(dir.path())
                    .output()
                    .unwrap();
                let log = String::from_utf8_lossy(&output.stdout);
                assert!(
                    output.status.success() && log.contains("1 passed"),
                    "{kind}: {log}"
                );
            };
            refuse();
            assert!(!path.try_exists().unwrap());
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, b"existing").unwrap();
            refuse();
            assert_eq!(fs::read(&path).unwrap(), b"existing");
            fs::remove_file(&path).unwrap();
        }
    }
}

#[test]
fn external_keys_and_bundles_round_trip() {
    let dir = home();
    let base = dir.path();
    let root = base.join("records");
    let key = base.join("backup.key");
    let pair = base.join("pair.key");
    let targets = [base.join("backups")];
    let first = backup::load_key(&root, &key, true).unwrap();
    assert!(backup::load_key(&root, &key, false).unwrap() == first);
    assert_eq!(
        write_legacy_fixture(&root, &key, &targets, "clean")
            .unwrap()
            .len(),
        1
    );
    fs::write(root.join("record.txt"), "synthetic").unwrap();
    let paths = write_legacy_fixture(&root, &key, &targets, "filled").unwrap();
    assert!(backup::verify(&paths[0], &key, &root, None).unwrap() > 0);

    let created = sync::pair_init(&pair, &root).unwrap();
    assert!(!created.is_empty());
    let saved = fs::read_to_string(&pair).unwrap();
    let sealed = seal(&created, b"synthetic").unwrap();
    assert_eq!(open(Some(&saved), &sealed).unwrap(), b"synthetic");
    let dest = base.join("external.cbsync");
    export(&root, &pair, &dest).unwrap();
    let raw = backup::decrypt_archive(&fs::read(dest).unwrap(), &created).unwrap();
    assert!(raw.starts_with(b"{"));
}

#[test]
fn new_bundles_cannot_target_the_root_or_an_alias() {
    // The backup command reads the configured targets from the environment.
    // Run it in a child so no other test inherits the fixture.
    if std::env::var_os("CB_TRANSFER_CHILD").is_some() {
        let ctx = Context::from_env().unwrap();
        outside(&ctx.cmd_backup_create().unwrap_err().message);
        return;
    }
    let dir = home();
    let root = dir.path().join("records");
    let link = dir.path().join("alias");
    symlink(&root, &link).unwrap();
    let pair = dir.path().join("pair.key");
    sync::pair_init(&pair, &root).unwrap();
    for base in [&root, &link] {
        let target = base.join("backups");
        let output = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "new_bundles_cannot_target_the_root_or_an_alias"])
            .env_clear()
            .env("CB_TRANSFER_CHILD", "1")
            .env("HOME", dir.path())
            .env("CAREERBREW_HOME", &root)
            .env("CAREERBREW_BACKUP_DIRS", &target)
            .env("CAREERBREW_EVENTS", "off")
            .current_dir(dir.path())
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stdout)
        );
        assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
        assert!(!target.try_exists().unwrap());
        let dest = base.join("bundle.cbsync");
        outside(&export(&root, &pair, &dest).unwrap_err().message);
        assert!(!dest.try_exists().unwrap());
    }
}

#[test]
fn a_bundle_blocks_bulk_encryption_before_any_mutation() {
    for kind in ["backup", "sync", "extensionless"] {
        let dir = home();
        let base = dir.path();
        let root = base.join("records");
        let record = root.join("record.txt");
        fs::write(&record, b"synthetic record").unwrap();
        let key = base.join("backup.key");
        let saved = backup::load_key(&root, &key, true).unwrap();
        let source = if kind == "backup" {
            write_legacy_fixture(&root, &key, &[base.join("backups")], "test")
                .unwrap()
                .remove(0)
        } else {
            let pair = base.join("pair.key");
            sync::pair_init(&pair, &root).unwrap();
            let path = base.join("external.cbsync");
            export(&root, &pair, &path).unwrap();
            path
        };
        let bundle = if kind == "extensionless" {
            root.join("bundle-without-extension")
        } else {
            root.join(source.file_name().unwrap())
        };
        fs::copy(&source, &bundle).unwrap();
        let marker = root.join(bulk::MARKER);
        fs::write(&marker, b"synthetic marker").unwrap();
        let keys = |_| Ok(saved.clone());
        let store = Store::new(&root, true, &keys);
        let error = bulk::encrypt_all(&store).unwrap_err();
        assert!(matches!(error, bulk::BulkError::Bundle), "{kind}");
        assert_eq!(
            TransferError::from(error).message,
            "move backup and sync bundles outside the data folder before encryption",
            "{kind}"
        );
        assert_eq!(fs::read(record).unwrap(), b"synthetic record");
        assert!(fs::read(bundle).unwrap() == fs::read(source).unwrap());
        assert_eq!(fs::read(marker).unwrap(), b"synthetic marker");
    }
}

#[test]
fn a_missing_key_is_never_replaced_for_sealed_files() {
    for name in [
        "work/record.txt",
        "learn/sample/replay/7/.git/HEAD",
        "plugins/sample/config.yaml",
    ] {
        let dir = home();
        let base = dir.path();
        let root = base.join("records");
        let path = root.join(name);
        let key = base.join("backup.key");
        let backups = base.join("backups");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let saved = backup::load_key(&root, &key, true).unwrap();
        let original = seal(&saved, b"synthetic sealed record").unwrap();
        fs::write(&path, &original).unwrap();
        fs::remove_file(&key).unwrap();
        let error =
            write_legacy_fixture(&root, &key, std::slice::from_ref(&backups), "test").unwrap_err();
        assert_eq!(error.python_kind(), "VaultError");
        assert!(error.message(&path).contains("missing"));
        assert!(!key.try_exists().unwrap());
        assert!(fs::read(&path).unwrap() == original);
        assert!(!backups.try_exists().unwrap());
    }
}
