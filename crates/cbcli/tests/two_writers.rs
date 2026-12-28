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
