#![cfg(unix)]

use careerbrew_vault::restic::Repository;
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

fn tree(root: &Path, dir: &Path) -> io::Result<BTreeMap<PathBuf, Vec<u8>>> {
    let mut files = BTreeMap::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            files.extend(tree(root, &path)?);
        } else {
            assert!(entry.file_type()?.is_file());
            files.insert(path.strip_prefix(root).unwrap().into(), fs::read(path)?);
        }
    }
    Ok(files)
}

#[test]
#[ignore = "the hosted restic workflow supplies the pinned executable"]
fn scratch_vault_round_trip() -> io::Result<()> {
    let scratch = tempfile::tempdir()?;
    let root = scratch.path();
    let repo = root.join("repository");
    let key = root.join("password");
    let stage = root.join("restore");
    let vault = root.join("vault");
    fs::create_dir(&repo)?;
    fs::create_dir_all(vault.join("sub"))?;
    fs::write(&key, b"synthetic-fixture-only\n")?;
    fs::write(vault.join("empty"), [])?;
    fs::write(vault.join("sub/odd\nname"), [0, 255, 10])?;
    fs::hard_link(vault.join("empty"), vault.join("another"))?;
    let expected = tree(&vault, &vault)?;
    for excluded in ["sub/cache", ".staging"] {
        fs::create_dir(vault.join(excluded))?;
        fs::write(vault.join(excluded).join("omit"), b"excluded")?;
    }
    symlink(&key, vault.join("external-link"))?;
    let binary = std::env::var_os("CAREERBREW_TEST_RESTIC").expect("missing restic executable");
    let restic = Repository::open(Path::new(&binary), &repo, &key)?;
    restic.init()?;
    assert!(restic.backup(root).is_err());
    let snapshot = restic.backup(&vault)?;
    fs::write(vault.join("empty"), b"changed after backup")?;
    restic.restore(&snapshot, &stage)?;
    assert_eq!(tree(&stage, &stage)?, expected);
    assert!(restic.restore(&snapshot, &stage).is_err());
    let reference = repo.join("snapshots").join(&snapshot);
    let dest = root.join("from-command");
    let command = std::process::Command::new(env!("CARGO_BIN_EXE_vault-sync"))
        .env("HOME", root)
        .env("CAREERBREW_HOME", &vault)
        .env("CAREERBREW_KEY_FILE", &key)
        .env("PATH", Path::new(&binary).parent().unwrap())
        .args(["backup", "restore"])
        .arg(reference)
        .arg(&dest)
        .output()?;
    assert!(command.status.success());
    assert_eq!(tree(&dest, &dest)?, expected);
    assert_eq!(restic.latest()?.unwrap().1, snapshot);
    assert_eq!(restic.verify(&snapshot, root)?, expected.len());
    let mut retained_ids = Vec::new();
    for version in 1..=10 {
        fs::write(vault.join("version"), [version])?;
        retained_ids.push(restic.backup(&vault)?);
    }
    restic.verify_and_retain(retained_ids.last().unwrap(), root)?;
    assert!(restic.restore(&snapshot, &root.join("expired")).is_err());
    for (index, id) in retained_ids.iter().enumerate() {
        let retained = root.join(format!("retained-{index}"));
        restic.restore(id, &retained)?;
        assert_eq!(fs::read(retained.join("version"))?, [(index + 1) as u8]);
    }
    let empty = root.join("empty-vault");
    fs::create_dir(&empty)?;
    let id = restic.backup(&empty)?;
    assert_eq!(restic.verify(&id, root)?, 0);
    Ok(())
}
