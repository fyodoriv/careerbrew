//! A notes file that is not there yet, named through a link into the data
//! folder, is sealed like any other new file there (#2431). Synthetic data.
mod common;

use common::*;
use std::path::Path;

const NOW: &str = "2026-11-20T09:00:00+00:00";
const PULL: &str = "https://github.com/example/synthetic/pull/7";

/// A sealed home. `~/linked` points at the data folder's `notes`, and
/// `~/dangling.md` at a file there that does not exist.
fn sealed(id: &'static str, files: Vec<(&'static str, &'static str)>) -> Home {
    let setup = Setup {
        id,
        cli: &[],
        files: files.leak(),
    };
    // No Python: these runs are checked against what Python does, not it.
    let mut home = prepare_step(&setup, tempfile::tempdir().unwrap(), |_, _| {});
    native_checkout(&mut home);
    let notes = home.data.join("notes");
    std::fs::create_dir_all(&notes).unwrap();
    std::os::unix::fs::symlink(&notes, home.home.join("linked")).unwrap();
    std::os::unix::fs::symlink(notes.join("gamma.md"), home.home.join("dangling.md")).unwrap();
    // The key `careerbrew init` makes; `work collect` needs it first.
    careerbrew_vault::synthetic::key_for_data(&home.data, Path::new(&home.key), true).unwrap();
    keep(&home);
    home
}

fn assert_sealed(path: &Path, secret: &str, label: &str) {
    let raw = std::fs::read(path).unwrap_or_else(|error| panic!("{label}: {path:?}: {error}"));
    assert!(
        raw.starts_with(careerbrew_vault::MAGIC),
        "{label}: {path:?} is not sealed"
    );
    assert!(
        !raw.windows(secret.len()).any(|at| at == secret.as_bytes()),
        "{label}: {path:?} holds its text"
    );
}

/// `work project absorb` writes the notes of a document into the project.
#[test]
fn absorb_seals_a_new_notes_file_behind_a_link() {
    strict(NOW);
    let home = sealed(
        "seal-absorb",
        vec![
            ("settings.yaml", "timezone: Etc/UTC\n"),
            (
                "work/projects.yaml",
                "projects:\n  alpha:\n    memory: ~/linked/alpha.md\n    sources: []\n",
            ),
        ],
    );
    let doc = home.home.join("doc.md");
    std::fs::write(&doc, "Decided: synthetic decision text.\n").unwrap();
    keep(&home);
    let got = native_terminal(
        &home,
        &["work", "project", "absorb", "alpha", doc.to_str().unwrap()],
    );
    assert_eq!(got.code, Some(0), "{got:?}");
    assert_sealed(
        &home.data.join("notes/alpha.md"),
        "synthetic decision",
        "absorb",
    );
}

/// `work collect` syncs new items into the notes, by a linked folder and by
/// a link to a missing file.
#[test]
fn collect_seals_new_notes_files_behind_links() {
    strict(NOW);
    for (id, memory) in [
        ("seal-collect-folder", "~/linked/beta.md"),
        ("seal-collect-dangling", "~/dangling.md"),
    ] {
        let projects = format!(
            "projects:\n  alpha:\n    memory: {memory}\n    sources:\n    - {{kind: url, ref: '{PULL}', checked_at: null, status: ''}}\n"
        );
        let home = sealed(
            id,
            vec![
                ("settings.yaml", "timezone: Etc/UTC\n"),
                ("work/projects.yaml", Box::leak(projects.into_boxed_str())),
                (
                    "work/evidence.jsonl",
                    "{\"id\":\"ev-1\",\"kind\":\"pr\",\"title\":\"Synthetic review\",\"at\":\"2026-11-20T08:00:00+00:00\",\"url\":\"https://github.com/example/synthetic/pull/7\"}\n",
                ),
            ],
        );
        let got = native_terminal(&home, &["work", "collect"]);
        assert_eq!(got.code, Some(0), "{id}: {got:?}");
        // As in Python, the write replaces a link to a missing file with the
        // new file, and it is sealed there.
        let written = if memory == "~/dangling.md" {
            home.home.join("dangling.md")
        } else {
            home.data.join("notes/beta.md")
        };
        assert_sealed(&written, "Synthetic review", id);
    }
}
