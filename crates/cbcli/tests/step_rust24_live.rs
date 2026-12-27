//! A project case that no recording can hold, so it still compares with live
//! Python (#2247): the web version token comes from file inodes and write
//! times, which differ on each run.
mod common;

use careerbrew_web::version::{files_version, CHANGE_DIRS};
use common::*;

const PLAIN: (&str, &str) = (".plaintext", "");

#[test]
fn the_project_web_version_matches_python() {
    strict("2026-11-20T09:00:00");
    let home = prepare_setup(&Setup {
        id: "project-lock-version",
        cli: &[],
        files: &[PLAIN, ("work/projects.yaml", "projects: {alpha: {}}\n")],
    });
    let version = || {
        let mut cmd = std::process::Command::new(repo().join(".venv/bin/python"));
        base(&mut cmd, &home);
        let output = cmd
            .args([
                "-c",
                "from careerbrew import server; print(server.files_version(('work', 'day')))",
            ])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let token = files_version(&home.data, CHANGE_DIRS);
        assert_eq!(String::from_utf8(output.stdout).unwrap().trim(), token);
        token
    };
    let lock = home.data.join("work/.projects.yaml.lock");
    let before = version();
    std::fs::write(&lock, "").unwrap();
    assert_eq!(version(), before);
    std::fs::write(home.data.join("work/projects.yaml"), "projects: {}\n").unwrap();
    let after = version();
    assert_ne!(after, before);
    std::fs::write(lock, "unexpected content").unwrap();
    assert_ne!(version(), after);
}
