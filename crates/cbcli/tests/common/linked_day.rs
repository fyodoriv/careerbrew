//! Sealed files shared by native replay and live fallback checks.
use crate::common::{prepare_step, with_env, Home, Setup};

pub const RESULTS: &str = concat!(
    "{\"id\": \"a\", \"kind\": \"pr\", \"title\": \"Synthetic one\"}\n",
    "{\"id\": \"b\", \"kind\": \"mail\", \"title\": \"Synthetic two\"}\n",
    "\n",
    "{\"id\": \"c\", \"title\": \"Synthetic three\"}\n",
    "{\"id\": \"d\", \"kind\": \"pr\"}\n",
);

pub fn linked_home(disk: &std::path::Path, linked_settings: bool, link_log: bool) -> Home {
    use std::{fs, os::unix::fs::symlink};

    // Keep all sealed files outside the scanned tree. A regular sealed
    // file gives the key provider a separate reason to refuse.
    let original = disk.join("original.key");
    let folder = disk.join("results");
    fs::create_dir(&folder).unwrap();
    let log = folder.join("2026-11-20.jsonl");
    let settings = disk.join("settings.yaml");
    let mut home = prepare_step(
        &Setup {
            id: "linked-results",
            cli: &[],
            files: &[],
        },
        tempfile::tempdir().unwrap(),
        |h, _| {
            fs::create_dir_all(&h.data).unwrap();
            let key = careerbrew_vault::synthetic::key_for_data(&h.data, &original, true).unwrap();
            let sealed = careerbrew_vault::seal(&key, RESULTS.as_bytes()).unwrap();
            fs::write(&log, sealed).unwrap();
            let day = h.data.join("day");
            if link_log {
                fs::create_dir(&day).unwrap();
                symlink(&log, day.join("2026-11-20.jsonl")).unwrap();
            } else {
                symlink(&folder, day).unwrap();
            }
            let zone = b"timezone: Etc/UTC\n";
            if linked_settings {
                fs::write(&settings, careerbrew_vault::seal(&key, zone).unwrap()).unwrap();
                symlink(&settings, h.data.join("settings.yaml")).unwrap();
            } else {
                fs::write(h.data.join("settings.yaml"), zone).unwrap();
            }
        },
    );
    with_env(&mut home, "CAREERBREW_NOW", "2026-11-20T09:00:00+00:00");
    home
}
