//! Vault and watch-state cases mapped from `tests/unit/test_vault.py` and
//! `test_hot_reload.py`, compared with Python's recorded answers.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
use common::{strict, with_env, Setup};
use oracle::{assert_same, prepare_setup};

const NOW: &str = "2026-11-20T09:00:00";
const ZONE: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\n");
const EVIDENCE: &str = "work/evidence.jsonl";

#[test]
fn appended_rows_stay_sealed_and_read_back() {
    strict(NOW);
    let one = prepare_setup(&Setup {
        id: "note-once",
        cli: &[&["work", "note", "Synthetic first row"]],
        files: &[ZONE],
    });
    assert_same(
        &one,
        &["work", "note", "Synthetic second row"],
        true,
        "a second sealed append",
    );
    let two = prepare_setup(&Setup {
        id: "note-twice",
        cli: &[
            &["work", "note", "Synthetic first row"],
            &["work", "note", "Synthetic second row"],
        ],
        files: &[ZONE],
    });
    assert_same(
        &two,
        &["data", "show", EVIDENCE, "--keys"],
        true,
        "both rows read back",
    );
}

#[test]
fn plaintext_files_are_counted_then_sealed() {
    strict(NOW);
    let plain = prepare_setup(&Setup {
        id: "hand-written",
        cli: &[],
        files: &[("settings.yaml", "ladder: generic-swe\n")],
    });
    assert_same(&plain, &["data", "status"], true, "status with plaintext");
    assert_same(&plain, &["data", "encrypt"], true, "encrypt plaintext");
    let sealed = prepare_setup(&Setup {
        id: "hand-written-sealed",
        cli: &[&["data", "encrypt"]],
        files: &[("settings.yaml", "ladder: generic-swe\n")],
    });
    assert_same(&sealed, &["data", "status"], true, "status after encrypt");
}

#[test]
fn a_wrong_key_is_a_named_error() {
    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "wrong-key",
        cli: &[&["data", "encrypt"]],
        files: &[("approvals.json", "[]")],
    });
    // Outside the live tree, which each observation restores.
    let other = home._dir.path().join("other.key");
    std::fs::write(&other, "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=\n").unwrap();
    with_env(&mut home, "CAREERBREW_KEY_FILE", other.to_str().unwrap());
    // `data show` words this error its own way; the receipt readers keep Python's.
    assert_same(&home, &["approvals", "list"], true, "wrong key");
}

#[test]
fn an_old_watch_state_file_is_read() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "old-watch-state",
        cli: &[],
        files: &[("day/watch.json", "{\"state\": \"paused\", \"pid\": null}")],
    });
    assert_same(&home, &["day", "watch", "status"], true, "old watch state");
}
