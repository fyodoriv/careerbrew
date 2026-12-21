//! The fixture process must only write below its empty, marked US-59 directory.
use serde_json::{json, Value};
use std::{
    fs,
    os::unix::fs::{symlink, PermissionsExt},
    path::{Path, PathBuf},
    process::{Command, Output},
};

fn world() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap().join("pm-cut-browser");
    fs::create_dir(&root).unwrap();
    fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(root.join(".owner"), "US-59 isolated PM cut fixture\n").unwrap();
    (dir, root)
}

fn invoke(root: &Path, arg: &str) -> Output {
    let outside = root.parent().unwrap().join("unowned");
    let output = Command::new(env!("CARGO_BIN_EXE_pm-cut-seed"))
        .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
        .env_clear()
        .env("CAREERBREW_HOME", &outside)
        .env("CAREERBREW_KEY_FILE", outside.join("key"))
        .env("CAREERBREW_ENCRYPT", "off")
        .env("CAREERBREW_PM_CUT_WORLD", root)
        .env("CAREERBREW_SERVE_TOKEN", "synthetic-us-59")
        .arg(arg)
        .output()
        .unwrap();
    assert!(!outside.exists());
    assert!(output.stdout.is_empty());
    assert!(!String::from_utf8_lossy(&output.stderr).contains("synthetic-us-59"));
    output
}

#[test]
fn real_app_reads_the_encrypted_seed_and_learns_one_cut() {
    let (_temp, root) = world();
    let output = invoke(&root, "--check");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let receipt = fs::read(root.join("seed.json")).unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&receipt).unwrap(),
        json!({
            "raw":"billing: next: reconcile amber invoices.\nOther: reviewed 4 PRs.",
            "kept":"billing: next: reconcile amber invoices."
        })
    );
    assert!(root.join("key").is_file());
    assert!(!invoke(&root, "--check").status.success());
    assert_eq!(fs::read(root.join("seed.json")).unwrap(), receipt);
}

#[test]
fn rejects_wrong_mode_marker_and_preexisting_entries_before_seeding() {
    for case in ["mode", "marker", "symlink", "key", "seed", "port", "name"] {
        let (_temp, mut root) = world();
        let marker = root.join(".owner");
        let mut arg = "--check";
        match case {
            "mode" => fs::set_permissions(&root, fs::Permissions::from_mode(0o755)).unwrap(),
            "marker" => fs::write(marker, "different owner").unwrap(),
            "symlink" => {
                let other = root.parent().unwrap().join("marker");
                fs::rename(&marker, &other).unwrap();
                symlink(other, marker).unwrap();
            }
            "key" => symlink(root.parent().unwrap().join("unowned"), root.join("key")).unwrap(),
            "seed" => fs::write(root.join("seed.json"), "prior").unwrap(),
            "port" => arg = "0",
            "name" => {
                let other = root.with_file_name("wrong-name");
                fs::rename(&root, &other).unwrap();
                root = other;
            }
            _ => unreachable!(),
        }
        assert!(!invoke(&root, arg).status.success(), "{case}");
        assert!(!root.join("data").exists(), "{case}");
    }
}
