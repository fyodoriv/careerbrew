//! Finds a git that the `merges` step can use.
use std::{path::PathBuf, process::Command};

/// The first git on the test's own PATH that knows `merge-tree -X`, which the
/// `merges` step needs. Apple's `/usr/bin/git` can be too old for it (#1932).
pub fn git_program() -> PathBuf {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .map(|dir| dir.join("git"))
        .find(|git| {
            Command::new(git)
                .args(["merge-tree", "-h"])
                .env_clear()
                .env("PATH", "/usr/bin:/bin")
                .output()
                .is_ok_and(|out| {
                    String::from_utf8_lossy(&[out.stdout, out.stderr].concat())
                        .contains("strategy-option")
                })
        })
        .expect("no git on PATH knows `merge-tree -X`: install a newer git")
}
