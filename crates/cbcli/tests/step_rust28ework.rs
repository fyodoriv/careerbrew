//! rust-28e (work group) native handlers: parity with the Python CLI in
//! synthetic homes for "work.project.import" and "work.project.absorb"
//! (their `ProjectError` lines before any project write), and the refusal
//! of "work.linkedin" (a model call and a fresh Fernet token).
mod common;

use common::*;

const NOW: &str = "2026-11-30T09:00:00";
const ZONE: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\n");
/// The marker that keeps a data folder plaintext (`Store::encryption_enabled`).
const PLAIN: (&str, &str) = (".plaintext", "");

fn home(id: &'static str, files: &'static [(&'static str, &'static str)]) -> Home {
    prepare_setup(&Setup {
        id,
        cli: &[],
        files,
    })
}

#[test]
fn work_project_import_errors_before_any_write() {
    strict(NOW);
    let h = home("rust28e-import", &[ZONE, PLAIN]);
    for (args, label) in [
        (
            &["work", "project", "import", "https://example.com/a.csv"][..],
            "work.project.import other site",
        ),
        (
            &[
                "work",
                "project",
                "import",
                "ftp://example.com/a.csv",
                "--dry-run",
            ][..],
            "work.project.import other scheme",
        ),
        (
            &["work", "project", "import", "no-such-sheet.csv"][..],
            "work.project.import missing file",
        ),
        (
            &[
                "work",
                "project",
                "import",
                "tests/fixtures/rust28e/no-name.csv",
            ][..],
            "work.project.import no name column",
        ),
    ] {
        assert_same(&h, args, true, label);
    }
}

#[test]
fn work_project_import_refuses_writes_and_network_reads() {
    strict(NOW);
    let h = home("rust28e-import-refused", &[ZONE, PLAIN]);
    for args in [
        &[
            "work",
            "project",
            "import",
            "tests/fixtures/rust28e/with-name.csv",
            "--dry-run",
        ][..],
        &[
            "work",
            "project",
            "import",
            "https://docs.google.com/spreadsheets/d/abc/edit",
        ][..],
        &["work", "project", "import", "crates"][..],
    ] {
        assert_refused(&h, args, "work.project.import refused");
    }
}

#[test]
fn work_project_absorb_with_no_project() {
    strict(NOW);
    let h = home("rust28e-absorb", &[ZONE, PLAIN]);
    for reference in ["t1234", "PROJ-12", "#C0ABC12", "#team-chat"] {
        assert_same(
            &h,
            &["work", "project", "absorb", reference],
            true,
            "work.project.absorb no project",
        );
    }
}

#[test]
fn work_project_absorb_refuses_a_named_project_or_saved_projects() {
    strict(NOW);
    let h = home("rust28e-absorb-refused", &[ZONE, PLAIN]);
    assert_refused(
        &h,
        &["work", "project", "absorb", "alpha", "t1234"],
        "work.project.absorb named",
    );
    assert_refused(
        &h,
        &["work", "project", "absorb", "https://example.com/x"],
        "work.project.absorb link",
    );
    let h = home(
        "rust28e-absorb-saved",
        &[ZONE, PLAIN, ("work/projects.yaml", "projects: {}\n")],
    );
    assert_refused(
        &h,
        &["work", "project", "absorb", "t1234"],
        "work.project.absorb saved",
    );
}

#[test]
fn work_linkedin_always_refuses() {
    strict(NOW);
    let h = home("rust28e-linkedin", &[ZONE, PLAIN]);
    assert_refused(&h, &["work", "linkedin"], "work.linkedin");
    assert_refused(&h, &["work", "linkedin", "--show"], "work.linkedin show");
}
