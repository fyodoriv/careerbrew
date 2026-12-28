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

/// Keep workflow sources inside their checkout, with no link to the runner's
/// Git metadata. Reuse the same checkout for every start in this home.
pub fn isolated(home: &Home, source: &Path) -> PathBuf {
    let target = home._dir.path().join("day-checkout");
    if !target.exists() {
        copy_inputs(source, &target);
        assert!(std::process::Command::new("git")
            .env_clear()
            .args(["init", "--quiet", "--template="])
            .arg(&target)
            .status()
            .unwrap()
            .success());
    }
    target.canonicalize().unwrap()
}
