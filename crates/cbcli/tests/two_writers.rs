//! Two commands at the same time keep both changes (#3142). Each test holds the
//! lock of the other writer, starts the command, writes as the second session and
//! releases. Linux can see the command wait, so a command that takes no lock
//! fails the test every time.
#![cfg(target_os = "linux")]

mod common;

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use careerbrew_vault::lock::{acquire_exact, lock_path};

const NOW: &str = "2026-11-02T09:00:00+00:00";

fn home(files: &[(&'static str, &'static str)]) -> common::Home {
    common::strict(NOW);
    let mut all = vec![
        (".plaintext", ""),
        ("settings.yaml", "ladder: generic-swe\n"),
    ];
    all.extend_from_slice(files);
    common::prepare_step(
        &common::Setup {
            id: "initial-settings",
            cli: &[],
            files: Box::leak(all.into_boxed_slice()),
        },
        tempfile::tempdir().unwrap(),
        |_, _| {},
    )
}

/// The lock the other writers of `target` take, held.
fn file_lock(target: &Path) -> (File, PathBuf) {
    let lock = lock_path(target);
    (acquire_exact(&lock).unwrap(), lock)
}

/// Starts `argv` while `held` keeps it out. `other` writes as the second
/// session before the lock is released.
fn behind(h: &common::Home, held: (File, PathBuf), argv: &[&str], other: impl FnOnce()) -> Output {
    let (held, lock) = held;
    let mut cmd = Command::new(common::BIN);
    common::base(&mut cmd, h);
    let child = cmd
        .args(argv)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let waiting = common::waiting_on_lock(&child, &lock);
    other();
    drop(held);
    let out = child.wait_with_output().unwrap();
    assert!(waiting, "{argv:?} must wait for {lock:?}: {out:?}");
    out
}

/// Runs one command that must succeed.
fn run(h: &common::Home, argv: &[&str]) {
    let mut cmd = Command::new(common::BIN);
    common::base(&mut cmd, h);
    let out = cmd.args(argv).stdin(Stdio::null()).output().unwrap();
    assert!(out.status.success(), "{argv:?}: {out:?}");
}

fn text(path: &Path) -> String {
    fs::read_to_string(path).unwrap()
}

const BUNDLE: &[(&str, &str)] = &[
    (
        "imports/notion/manifest.json",
        r#"{"counts": {"pages": 0, "jobs": 0, "flashcards": 0, "plan": 0, "skills": 1, "stories": 0, "past_job": 0}}"#,
    ),
    ("imports/notion/pages.json", "[]"),
    ("imports/notion/jobs.json", "[]"),
    ("imports/notion/flashcards.json", "[]"),
    ("imports/notion/plan.json", "[]"),
    (
        "imports/notion/skills.json",
        r#"[{"id": "s1", "name": "Rust", "years": 3}]"#,
    ),
    ("imports/notion/stories.json", "[]"),
];

#[test]
fn a_notion_import_keeps_a_work_note_saved_meanwhile() {
    let h = home(BUNDLE);
    let evidence = h.data.join("work/evidence.jsonl");
    let out = behind(&h, file_lock(&evidence), &["import", "notion"], || {
        fs::write(
            &evidence,
            "{\"id\": \"n1\", \"kind\": \"note\", \"title\": \"Saved meanwhile\"}\n",
        )
        .unwrap();
    });
    assert!(out.status.success(), "{out:?}");
    assert!(
        text(&evidence).contains("Saved meanwhile"),
        "{}",
        text(&evidence)
    );
}

#[test]
fn a_notion_import_keeps_an_employer_saved_meanwhile() {
    let mut files = BUNDLE.to_vec();
    files.push(("profile.yaml", "employer: Oldcorp\n"));
    let h = home(&files);
    let profile = h.data.join("profile.yaml");
    let lock = h.data.join(".profile-set.lock");
    let held = (acquire_exact(&lock).unwrap(), lock);
    let out = behind(&h, held, &["import", "notion"], || {
        fs::write(&profile, "employer: Newcorp\n").unwrap();
    });
    assert!(out.status.success(), "{out:?}");
    let saved = text(&profile);
    assert!(
        saved.contains("Newcorp") && !saved.contains("Oldcorp"),
        "{saved}"
    );
    assert!(saved.contains("rust: 3"), "{saved}");
}

#[test]
fn a_draft_claimed_while_a_replace_waits_is_not_replaced() {
    let h = home(&[]);
    let target = "C0SYN/1700000000.000100";
    let file = h.home.join("draft.txt");
    let file_arg = file.to_str().unwrap();
    let replace = ["draft", "replace", target, "--file", file_arg];
    fs::write(&file, "Looks good, approved.").unwrap();
    run(&h, &replace);
    run(&h, &["work", "project", "add", "billing"]);
    run(
        &h,
        &["work", "session", "open", "billing", "--id", "sess-1"],
    );
    fs::write(&file, "Please rename the flag.").unwrap();
    let digest = careerbrew_sessions::digest(target);
    let lock = h.data.join(format!("drafts/.{}.lock", &digest[..24]));
    let held = (acquire_exact(&lock).unwrap(), lock);
    let draft = h.data.join(format!("drafts/{}.txt", &digest[..24]));
    let out = behind(&h, held, &replace, || {
        let claim = format!("slack-draft:{target}");
        run(
            &h,
            &["work", "claim", "take", &claim, "--session", "sess-1"],
        );
    });
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(said.contains("claimed by session sess-1"), "{out:?}");
    assert!(text(&draft).contains("Looks good"), "{}", text(&draft));
}

/// The synthetic pairing key and bundle of `step_rust06.rs`: the bundle sets
/// `ladder: generic-swe` and `target_level: senior`.
const PAIR_KEY: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const BUNDLE_TOKEN: &str = "gAAAAABrCk8VrawBtXrKv-XKzm3zpEi_Xj1BviNvXm_pum1ysLSlcpkScYs1zgYKO2Efwxa8iD1nIrChIY4sJtFOHtNdAf6sCfbHWqfhem5xsrhevOH5ouA5lFMxCREiB3Qx40nYPiryZOQFOr-AFlQr_HM-7LwdaYemQwD_WZDrvVuEI95Ibse-InDPNcB9NzLSvO01J6zN_tX3xvF7uLGwnblwmpwXbSbcpeW_Vt94NNS08DW_QoJjMNReSnEELnJhycIZnpOE";

#[test]
fn a_sync_import_keeps_a_setting_saved_meanwhile() {
    let h = home(&[("in.cbsync", BUNDLE_TOKEN)]);
    run(&h, &["pair", "join", PAIR_KEY]);
    run(&h, &["machine", "set", "corporate"]);
    let settings = h.data.join("settings.yaml");
    let file = h.data.join("in.cbsync");
    let argv = ["sync", "import", file.to_str().unwrap()];
    let out = behind(&h, file_lock(&settings), &argv, || {
        fs::write(&settings, "ladder: generic-swe\nwork_end: '16:30'\n").unwrap();
    });
    assert!(out.status.success(), "{out:?}");
    let saved = text(&settings);
    assert!(saved.contains("work_end: '16:30'"), "{saved}");
    assert!(saved.contains("target_level: senior"), "{saved}");
}
