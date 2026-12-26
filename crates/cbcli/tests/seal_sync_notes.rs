//! `work project sync` into a memory file that is not there yet, in a sealed
//! home. By its plain path and through a link, the new file is sealed
//! (#2088, #2431). Synthetic data only.
mod common;

use common::*;
use std::path::Path;

fn sealed(id: &'static str, projects: &'static str) -> Home {
    let setup = Setup {
        id,
        cli: &[],
        files: vec![
            ("settings.yaml", "timezone: Etc/UTC\n"),
            ("work/projects.yaml", projects),
            (
                "work/feed/events.jsonl",
                "{\"id\":\"ev-1\",\"source\":\"github\",\"triage\":\"ask\",\"title\":\"Synthetic review\",\"at\":\"2026-11-20T08:00:00+00:00\",\"url\":\"https://github.com/example/synthetic/pull/7\"}\n",
            ),
        ]
        .leak(),
    };
    // No Python: the plain path is what Python does, and it seals the file.
    let mut home = prepare_step(&setup, tempfile::tempdir().unwrap(), |_, _| {});
    native_checkout(&mut home);
    let notes = home.data.join("notes");
    std::fs::create_dir_all(&notes).unwrap();
    std::os::unix::fs::symlink(&notes, home.home.join("linked")).unwrap();
    careerbrew_vault::synthetic::key_for_data(&home.data, Path::new(&home.key), true).unwrap();
    keep(&home);
    home
}

#[test]
fn sync_seals_a_new_memory_file_and_reads_it_back() {
    strict("2026-11-20T09:00:00+00:00");
    let home = sealed(
        "seal-sync-plain",
        "projects:\n  alpha:\n    memory: notes/alpha.md\n    sources:\n    - {kind: url, ref: 'https://github.com/example/synthetic/pull/7', checked_at: null, status: ''}\n    tasks: []\n",
    );
    let args = ["work", "project", "sync"];
    let got = native_terminal(&home, &args);
    assert_eq!(got.code, Some(0), "{got:?}");
    let path = home.data.join("notes/alpha.md");
    let raw = std::fs::read(&path).unwrap();
    assert!(raw.starts_with(careerbrew_vault::MAGIC), "not sealed");
    assert!(
        !raw.windows(16).any(|at| at == b"Synthetic review"),
        "holds its text"
    );
    // `work project` reads the sealed file and leaves it as it is.
    let shown = observe_current(&home, &["work", "project", "show", "alpha"], &Side::Native);
    assert_eq!(shown.code, Some(0), "{shown:?}");
    keep(&home);
    let again = native_terminal(&home, &args);
    assert_eq!(again.code, Some(0), "{again:?}");
    assert_eq!(std::fs::read(&path).unwrap(), raw);
}

#[test]
fn sync_seals_a_new_memory_file_named_through_a_link() {
    strict("2026-11-20T09:00:00+00:00");
    let home = sealed(
        "seal-sync-link",
        "projects:\n  alpha:\n    memory: ~/linked/alpha.md\n    sources:\n    - {kind: url, ref: 'https://github.com/example/synthetic/pull/7', checked_at: null, status: ''}\n    tasks: []\n",
    );
    let got = native_terminal(&home, &["work", "project", "sync"]);
    assert_eq!(got.code, Some(0), "{got:?}");
    let raw = std::fs::read(home.data.join("notes/alpha.md")).unwrap();
    assert!(raw.starts_with(careerbrew_vault::MAGIC), "not sealed");
    assert!(
        !raw.windows(16).any(|at| at == b"Synthetic review"),
        "holds its text"
    );
}
