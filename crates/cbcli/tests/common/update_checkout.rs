//! A checkout for the `day start --update-only` tests that does not depend on
//! what this repository holds. The update runs `uv sync` only in a checkout
//! with `pyproject.toml`, and #304 deletes that file (#2630).

use super::common::{with_env, Home};
use std::path::Path;

/// Links every entry of `real` into a folder of the test (copies the two
/// workflow source folders), adds or
/// leaves out `pyproject.toml`, and names that folder as careerbrew's own
/// checkout.
pub fn linked_checkout(h: &mut Home, real: &Path, python_project: bool) {
    // While answers are recorded, the recorded console script names its own
    // tree for the native child. This launcher restores the folder set below.
    super::common::native_checkout(h);
    let top = h._dir.path().join("checkout");
    std::fs::create_dir_all(&top).unwrap();
    let top = top.canonicalize().unwrap();
    for entry in std::fs::read_dir(real).unwrap() {
        let name = entry.unwrap().file_name();
        if name == "commands" || name == "skills" {
            // The step inventory refuses a source that leads out of the checkout.
            let copied = std::process::Command::new("/bin/cp")
                .arg("-R")
                .arg(real.join(&name))
                .arg(top.join(&name))
                .status()
                .unwrap();
            assert!(copied.success(), "{name:?}");
        } else if !["pyproject.toml", ".venv", "target"]
            .iter()
            .any(|n| name == *n)
        {
            std::os::unix::fs::symlink(real.join(&name), top.join(&name)).unwrap();
        }
    }
    if python_project {
        let text = "[project]\nname = \"careerbrew\"\n";
        std::fs::write(top.join("pyproject.toml"), text).unwrap();
    }
    let shown = top.display().to_string();
    // Before the wider names, so the folder reads as the repository does.
    h.aliases.insert(0, (shown.clone(), "<repo>"));
    with_env(h, "CAREERBREW_NATIVE_REPO", &shown);
    // The replay launcher sets the checkout from this name.
    with_env(h, "BUILD_ROOT", &shown);
    with_env(h, "FAKE_TOP", &shown);
    // The recorded Python works in the tree it was imported from, not in this
    // folder. `observe` gives its fake tools that tree, and the recorded
    // inputs do not include the name.
    let python_top = super::common::repo().display().to_string();
    with_env(h, "PYTHON_TOP", &python_top);
    h.unrecorded.push("PYTHON_TOP");
}
