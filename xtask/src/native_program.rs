//! The program that a seed or server helper starts, checked before use.
//! `crates/day/src/bin/pm-cut-seed.rs` includes this file too.
use std::{
    path::Path,
    process::{Command, Stdio},
};

pub const RELEASE: &str = "target/release/careerbrew-native";
const BUILD: &str = "scripts/build-native.sh";

/// The message for a missing or old program. `root` is the repository root.
pub fn check(root: &Path, program: &Path) -> Result<(), String> {
    let name = program.display();
    if !root.join(program).is_file() {
        return Err(format!("no program at {name}; run {BUILD}"));
    }
    // Only a release build has a saved key. A copy with no build script has nothing to compare with.
    if program != Path::new(RELEASE) || !root.join(BUILD).is_file() {
        return Ok(());
    }
    let current = Command::new("bash")
        .args([BUILD, "--check"])
        .current_dir(root)
        .env_remove("CAREERBREW_NATIVE_BIN")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .status()
        .is_ok_and(|status| status.success());
    if current {
        Ok(())
    } else {
        Err(format!("{name} is old or does not run; run {BUILD}"))
    }
}
