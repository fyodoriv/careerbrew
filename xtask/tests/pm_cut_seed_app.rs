//! The US-59 seed with the real program: it reads the encrypted seed and learns one cut.
#![cfg(unix)]
use serde_json::{json, Value};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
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

const BUILT_FIRST: &str = "run `cargo build --workspace --bins` first. This test starts the \
    pm-cut-seed and careerbrew-native beside it and rebuilds neither, so an old one stays in use.";

fn invoke(root: &Path, arg: &str) -> Output {
    let outside = root.parent().unwrap().join("unowned");
    // `scripts/check.sh` builds each workspace binary before these tests, so the program of the
    // `day` crate is beside this crate's own.
    let seed = Path::new(env!("CARGO_BIN_EXE_live-health-fixture")).with_file_name("pm-cut-seed");
    assert!(seed.is_file(), "no {}: {BUILT_FIRST}", seed.display());
    let output = Command::new(seed)
        .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
        .env_clear()
        .env(
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(&outside),
        )
        .env("CAREERBREW_KEY_FILE", outside.join("key"))
        .env("CAREERBREW_ENCRYPT", "off")
        .env("CAREERBREW_PM_CUT_WORLD", root)
        .env("CAREERBREW_SERVE_TOKEN", "us59")
        .arg(arg)
        .output()
        .unwrap();
    assert!(!outside.exists());
    assert!(output.stdout.is_empty());
    assert!(!String::from_utf8_lossy(&output.stderr).contains("us59"));
    output
}

#[test]
fn real_app_reads_the_encrypted_seed_and_learns_one_cut() {
    let (_temp, root) = world();
    let output = invoke(&root, "--check");
    assert!(
        output.status.success(),
        "{}\nIf the program is missing or old: {BUILT_FIRST}",
        String::from_utf8_lossy(&output.stderr)
    );
    let receipt = fs::read(root.join("seed.json")).unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&receipt).unwrap(),
        json!({
            "raw":"billing: next: reconcile amber invoices.\nOther: reviewed 4 PRs.",
            "kept":"billing: next: reconcile amber invoices.",
            "labels":["Other"]
        })
    );
    assert!(root.join("key").is_file());
    assert!(!invoke(&root, "--check").status.success());
    assert_eq!(fs::read(root.join("seed.json")).unwrap(), receipt);
}
