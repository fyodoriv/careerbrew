//! Linux can observe which lock an active process is waiting to acquire.
#![cfg(target_os = "linux")]

mod common;

use std::fs;
use std::process::{Command, Stdio};

#[test]
fn settings_writers_merge_edits_made_while_the_lock_is_held() {
    common::strict("2001-02-03T04:05:06");
    let h = common::prepare_step(
        &common::Setup {
            id: "initial-settings",
            cli: &[],
            files: &[
                (".plaintext", ""),
                ("settings.yaml", "ladder: generic-swe\n"),
            ],
        },
        tempfile::tempdir().unwrap(),
        |_, _| {},
    );
    let settings = h.data.join("settings.yaml");
    let lock_path = careerbrew_vault::lock::lock_path(&settings);
    let lock = careerbrew_vault::lock::acquire_exact(&lock_path).unwrap();
    let mut cmd = Command::new(common::BIN);
    common::base(&mut cmd, &h);
    let child = cmd
        .args(["config", "set", "serve_port", "8800"])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let waiting = common::waiting_on_lock(&child, &lock_path);
    fs::write(&settings, "ladder: generic-swe\nwork_end: '16:30'\n").unwrap();
    drop(lock);
    let result = child.wait_with_output().unwrap();
    assert!(waiting, "the native writer must wait for the settings lock");
    assert!(result.status.success(), "{result:?}");
    let saved = fs::read_to_string(settings).unwrap();
    assert!(saved.contains("work_end: '16:30'"), "{saved}");
    assert!(saved.contains("serve_port: 8800"), "{saved}");
}
