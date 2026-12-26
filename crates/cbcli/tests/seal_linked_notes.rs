//! A notes file that is not there yet, named through a link into the data
//! folder, is sealed like any other new file there (#2431). Synthetic data.
mod common;

use common::*;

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
    keep(&home);
    home
}

fn assert_sealed(home: &Home, name: &str, secret: &str, label: &str) {
    let path = home.data.join("notes").join(name);
    let raw = std::fs::read(&path).unwrap_or_else(|error| panic!("{label}: {name}: {error}"));
    assert!(
        raw.starts_with(careerbrew_vault::MAGIC),
        "{label}: {name} is not sealed"
    );
    assert!(
        !raw.windows(secret.len()).any(|at| at == secret.as_bytes()),
        "{label}: {name} holds its text"
    );
}

/// `work project absorb` starts the notes of a project.
#[test]
fn absorb_seals_a_new_notes_file_behind_a_link() {
    strict(NOW);
    let home = sealed(
        "seal-absorb",
        vec![
            ("settings.yaml", "timezone: Etc/UTC\n"),
            (
                "work/projects.yaml",
                "projects:\n  alpha:\n    memory: ~/linked/alpha.md\n    sources:\n    - {kind: tracker, ref: ABC-1, checked_at: null, status: ''}\n",
            ),
        ],
    );
    let got = observe(
        &home,
        &["work", "project", "absorb", "ABC-7"],
        &Side::Native,
    );
    assert_eq!(got.code, Some(0), "{got:?}");
    assert_sealed(&home, "alpha.md", "ABC-7", "absorb");
}

/// `work collect` syncs new items into the notes, by a linked folder and by
/// a link to a missing file.
#[test]
fn collect_seals_new_notes_files_behind_links() {
    strict(NOW);
    for (id, memory, name) in [
        ("seal-collect-folder", "~/linked/beta.md", "beta.md"),
        ("seal-collect-dangling", "~/dangling.md", "gamma.md"),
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
        assert_sealed(&home, name, "Synthetic review", id);
    }
}
