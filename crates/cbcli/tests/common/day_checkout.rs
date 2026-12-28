use crate::common::{with_env, Home};
use std::path::Path;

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

pub fn use_checkout(home: &mut Home, source: &Path) {
    with_env(home, "CAREERBREW_NATIVE_REPO", source.to_str().unwrap());
}
