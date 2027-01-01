//! Switches that exist only for tests work only in a marked test home
//! (#1577). The mark is an empty file `.<name>.careerbrew-test-owner` beside
//! the data root `<name>`, outside the records, so a backup never carries it.
//! The table is in `docs/test-switches.md`.

use std::path::Path;

/// Every test-only switch. A released program drops these from its
/// environment unless `CAREERBREW_HOME` is a marked test home.
pub const SWITCHES: &[&str] = &[
    "CAREERBREW_EXERCISES",
    "CAREERBREW_HTTP_FIXTURES",
    "CAREERBREW_ICLOUD_DIR",
    "CAREERBREW_LEVELS_URL",
    "CAREERBREW_LINKEDIN_MIN_GAP",
    "CAREERBREW_LINKEDIN_UPSTREAM",
    "CAREERBREW_MODEL_SERVERS",
    "CAREERBREW_NOW",
    "CAREERBREW_POSTHOG_API_URL",
    "CAREERBREW_PUBLIC_CARDS",
    "CAREERBREW_RELOAD_PRECHECK",
    "CAREERBREW_RUST06_ALLOWED",
    "CAREERBREW_RUST06_PLANT_WRITE",
    "CAREERBREW_RUST07_PLANT_WRITE",
    "CAREERBREW_RUST08_PLANT_WRITE",
    "CAREERBREW_RUST09_PLANT_WRITE",
    "CAREERBREW_RUST10_PLANT_WRITE",
    "CAREERBREW_RUST11_PLANT_WRITE",
    "CAREERBREW_RUST12_PLANT_WRITE",
    "CAREERBREW_RUST12_PYTHON",
    "CAREERBREW_RUST12_REPO",
    "CAREERBREW_RUST13_PLANT_WRITE",
    "CAREERBREW_RUST13_SOURCE_FAILURE",
    "CAREERBREW_RUST13_TRANSPORT_ERROR",
    "CAREERBREW_RUST13_WRITE_TRACE",
    "CAREERBREW_RUST14_ADDRESS_STUB",
    "CAREERBREW_RUST14_PLANT_WRITE",
    "CAREERBREW_RUST14_PLATFORM",
    "CAREERBREW_RUST15_PLANT_WRITE",
    "CAREERBREW_RUST16_PLANT_WRITE",
    "CAREERBREW_RUST17_PLANT_WRITE",
    "CAREERBREW_RUST18_PLANT_WRITE",
    "CAREERBREW_RUST20_EVENT_CONTROL",
    "CAREERBREW_RUST20_PLANT_WRITE",
    "CAREERBREW_RUST20_REPO",
    "CAREERBREW_RUST21_PLANT_UTC",
    "CAREERBREW_RUST21_PLANT_WRITE",
    "CAREERBREW_RUST22_PLANT",
    "CAREERBREW_RUST22_RUNNER",
    "CAREERBREW_RUST23_PLANT_WRITE",
    "CAREERBREW_RUST23_REPO",
    "CAREERBREW_RUST24_PLANT",
    "CAREERBREW_SERVE_TOKEN",
    "CAREERBREW_TEST_BUSINESS",
    "CAREERBREW_TEST_LOCALTIME",
    "CAREERBREW_TEST_SCREEN_DEADLINE",
    "CAREERBREW_TEST_WATCH_CLOCK",
    "CAREERBREW_TURN_LIMIT_S",
];

fn mark_path(root: &Path) -> Option<std::path::PathBuf> {
    let name = root.file_name()?.to_str()?;
    Some(root.with_file_name(format!(".{name}.careerbrew-test-owner")))
}

/// Whether `root` is a marked test home. A linked root is not one.
pub fn is_marked(root: &Path) -> bool {
    let Some((name, mark)) = root.file_name().zip(mark_path(root)) else {
        return false;
    };
    !root.with_file_name(name).is_symlink()
        && mark
            .symlink_metadata()
            .is_ok_and(|found| found.is_file() && found.len() == 0)
}

/// Removes every test-only switch from this process's environment unless
/// `root`, the data root this run resolves, is a marked test home. A released
/// program calls it first in `main`, before it reads a switch or starts a
/// thread or a program.
pub fn drop_unmarked_switches(root: Option<&Path>) {
    if root.is_some_and(is_marked) {
        return;
    }
    for name in SWITCHES {
        std::env::remove_var(name);
    }
}

/// For tests: marks the home a test is about to use, and gives it back.
/// A home whose mark cannot be written stays unmarked.
pub fn marked<P: AsRef<Path>>(root: P) -> P {
    if let Some(mark) = mark_path(root.as_ref()) {
        if let Some(parent) = mark.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(mark);
    }
    root
}
