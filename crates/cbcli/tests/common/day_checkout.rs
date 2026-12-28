use crate::common::Home;
use std::path::{Path, PathBuf};

pub fn copy_inputs(source: &Path, target: &Path) {
    std::fs::create_dir_all(target).unwrap();
    let mut copy = std::process::Command::new("/bin/cp");
    copy.arg("-R");
    for name in [
        "Agentfile.yaml",
        "Cargo.toml",
        "commands",
        "config",
        "skills",
    ] {
        copy.arg(source.join(name));
    }
    assert!(copy.arg(target).status().unwrap().success());
}

/// Built-in steps resolve beside the binary even with CAREERBREW_NATIVE_REPO.
/// Run it in the temporary checkout so Git sees only that tree for both paths.
pub fn isolate(home: &mut Home, source: &Path) -> PathBuf {
    let target = home._dir.path().join("day-checkout");
    copy_inputs(source, &target);
    assert!(std::process::Command::new("git")
        .env_clear()
        .args(["init", "--quiet", "--template="])
        .arg(&target)
        .status()
        .unwrap()
        .success());
    let bin = target.join("target/debug/careerbrew-native");
    std::fs::create_dir_all(bin.parent().unwrap()).unwrap();
    if std::fs::hard_link(crate::common::BIN, &bin).is_err() {
        std::fs::copy(crate::common::BIN, &bin).unwrap();
    }
    home.day_start_bin = bin;
    target.canonicalize().unwrap()
}
