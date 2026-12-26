//! Vault and watch-state cases compared with recorded Python answers.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
use common::{strict, with_env, Setup};
use oracle::{assert_same, prepare_setup};

const NOW: &str = "2026-11-20T09:00:00";
const ZONE: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\n");
const EVIDENCE: &str = "work/evidence.jsonl";

#[test]
fn appended_rows_read_back() {
    strict(NOW);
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
        files: &[
            ("settings.yaml", "ladder: generic-swe\n"),
            ("logs/x.jsonl", "{}\n"),
            ("out/promo.md", "Synthetic report\n"),
        ],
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
    let previous_root = std::env::var_os("CAREERBREW_HOME");
    std::env::set_var("CAREERBREW_HOME", &home.data);
    let state = careerbrew_day::watch::state(&home.data);
    if let Some(root) = previous_root {
        std::env::set_var("CAREERBREW_HOME", root);
    } else {
        std::env::remove_var("CAREERBREW_HOME");
    }
    let state = state.unwrap();
    assert_eq!(state["version"], 2);
    assert_eq!(state["state"], "paused");
    assert_eq!(state["reloads"], 0);
    assert_same(&home, &["day", "watch", "status"], true, "old watch state");
    let prior_home = std::env::var_os("CAREERBREW_HOME");
    std::env::set_var("CAREERBREW_HOME", &home.data);
    let state = careerbrew_day::watch::state(&home.data);
    match prior_home {
        Some(path) => std::env::set_var("CAREERBREW_HOME", path),
        None => std::env::remove_var("CAREERBREW_HOME"),
    }
    let state = state.unwrap();
    assert_eq!(state["version"], 2);
    assert_eq!(state["state"], "paused");
    assert_eq!(state["reloads"], 0);
}
