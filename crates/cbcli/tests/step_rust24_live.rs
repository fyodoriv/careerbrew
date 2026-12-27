//! The project web version uses the file metadata of the current home.
mod common;

use careerbrew_web::version::{files_version, CHANGE_DIRS};
use common::*;
use std::os::unix::fs::MetadataExt;

const PLAIN: (&str, &str) = (".plaintext", "");

#[test]
fn the_project_web_version_counts_a_nonempty_lock() {
    strict("2026-11-20T09:00:00");
    let home = prepare_setup(&Setup {
        id: "project-lock-version",
        cli: &[],
        files: &[PLAIN, ("work/projects.yaml", "projects: {alpha: {}}\n")],
    });
    let row = |name| {
        let file = std::fs::metadata(home.data.join(name)).unwrap();
        let modified = i128::from(file.mtime()) * 1_000_000_000 + i128::from(file.mtime_nsec());
        format!("{name}:{}:{}:{modified}\n", file.ino(), file.size())
    };
    let version = || files_version(&home.data, CHANGE_DIRS);
    let projects = "work/projects.yaml";
    let lock_name = "work/.projects.yaml.lock";
    let lock = home.data.join(lock_name);
    let before = version();
    assert_eq!(before, careerbrew_day::sha256_hex(&row(projects))[..16]);
    std::fs::write(&lock, "").unwrap();
    assert_eq!(version(), before);
    std::fs::write(home.data.join(projects), "projects: {}\n").unwrap();
    let after = version();
    assert_eq!(after, careerbrew_day::sha256_hex(&row(projects))[..16]);
    assert_ne!(after, before);
    std::fs::write(lock, "unexpected content").unwrap();
    assert_ne!(version(), after);
    let rows = row(lock_name) + &row(projects);
    assert_eq!(version(), careerbrew_day::sha256_hex(&rows)[..16]);
}
