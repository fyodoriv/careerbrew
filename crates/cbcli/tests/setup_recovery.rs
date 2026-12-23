//! A damaged record or blocked destination must keep the old state.
mod common;

use common::{mark_test_owner, observe_current, prepare_setup, strict, with_env, Setup, Side};
use std::fs;

#[test]
fn a_damaged_receipt_store_is_left_intact() {
    strict("2026-11-20T09:00:00+00:00");
    let mut home = prepare_setup(&Setup {
        id: "approvals-recovery",
        cli: &[],
        files: &[(".plaintext", ""), ("approvals.json", "{broken\n")],
    });
    mark_test_owner(&home.data);
    with_env(&mut home, "CAREERBREW_TEST_OWNER", "1");
    for args in [
        &["approvals", "list"][..],
        &["approvals", "guidance"],
        &["approvals", "show", "sample"],
        &["approvals", "request", "Synthetic request"],
        &["approvals", "decide", "sample", "approved"],
    ] {
        let result = observe_current(&home, args, &Side::Native);
        assert_eq!(result.code, Some(2), "{args:?}");
        assert!(result.stdout.contains("check the receipt file"), "{args:?}");
        assert_eq!(
            fs::read_to_string(home.data.join("approvals.json")).unwrap(),
            "{broken\n"
        );
        assert!(!home.data.join(".approvals.json.lock").exists());
    }
}

#[test]
fn a_blocked_receipt_lock_cannot_create_a_receipt() {
    let home = prepare_setup(&Setup {
        id: "approvals-blocked-lock",
        cli: &[],
        files: &[(".plaintext", ""), ("approvals.json", "[]\n")],
    });
    fs::create_dir(home.data.join(".approvals.json.lock")).unwrap();
    let result = observe_current(
        &home,
        &["approvals", "request", "Synthetic request"],
        &Side::Native,
    );
    assert_eq!(result.code, Some(2));
    assert!(result.stdout.contains("check the receipt file"));
    assert_eq!(
        fs::read_to_string(home.data.join("approvals.json")).unwrap(),
        "[]\n"
    );
    assert!(home.data.join(".approvals.json.lock").is_dir());
}

#[test]
fn a_pairing_path_collision_does_not_replace_the_directory() {
    let home = prepare_setup(&Setup {
        id: "pair-path-collision",
        cli: &[],
        files: &[(".plaintext", "")],
    });
    let key_path = home.home.join(".config/careerbrew/pair.key");
    fs::create_dir_all(&key_path).unwrap();
    fs::write(key_path.join("keep"), "existing").unwrap();
    let result = observe_current(&home, &["pair", "init"], &Side::Native);
    assert_eq!(result.code, Some(2));
    assert!(result.stdout.contains("check that its location"));
    assert_eq!(
        fs::read_to_string(key_path.join("keep")).unwrap(),
        "existing"
    );
}
