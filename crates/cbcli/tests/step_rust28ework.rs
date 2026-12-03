//! rust-28e (work group) native handlers: parity with the Python CLI in
//! synthetic homes for "work.project.import" and "work.project.absorb"
//! (their `ProjectError` lines before any project write, and since #452 a
//! CSV or JSON import that adds and updates records or prints its problem
//! lines), and the refusal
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

/// A named project and saved projects are served by the absorb write path
/// (`step_rust28absorb.rs`); since rust-28n a link with no project too.
#[test]
fn work_project_absorb_a_link_with_no_project() {
    strict(NOW);
    let h = no_python(home("rust28e-absorb-link", &[ZONE, PLAIN]));
    assert_same(
        &h,
        &["work", "project", "absorb", "https://example.com/x"],
        true,
        "work.project.absorb link",
    );
}

#[test]
fn work_linkedin_always_refuses() {
    strict(NOW);
    let h = home("rust28e-linkedin", &[ZONE, PLAIN]);
    assert_refused(&h, &["work", "linkedin"], "work.linkedin");
    assert_refused(&h, &["work", "linkedin", "--show"], "work.linkedin show");
}

/// Two saved projects with fixed identities (#452).
const SAVED: (&str, &str) = (
    "work/projects.yaml",
    "projects:\n  alpha:\n    incarnation_id: '00000000000000000000000000000000'\n    created_at: '2026-11-01T09:00:00+00:00'\n    memory: ''\n    stale_after_days: 7\n    sources: []\n    tasks: []\n  beta:\n    incarnation_id: '11111111111111111111111111111111'\n    created_at: '2026-11-01T09:00:00+00:00'\n    memory: ''\n    stale_after_days: 7\n    sources: []\n    tasks: []\n",
);

/// A CSV import that only changes saved records writes the same bytes, and
/// a dry run writes nothing but the lock: compared byte for byte.
#[test]
fn work_project_import_updates_and_dry_runs_natively() {
    strict(NOW);
    let h = home("rust28e-import-update", &[ZONE, PLAIN, SAVED]);
    for args in [
        &[
            "work",
            "project",
            "import",
            "tests/fixtures/rust28e/import-update.csv",
        ][..],
        &[
            "work",
            "project",
            "import",
            "tests/fixtures/rust28e/import-update.csv",
            "--dry-run",
        ],
        &[
            "work",
            "project",
            "import",
            "tests/fixtures/rust28e/import-new.csv",
            "--dry-run",
        ],
        &[
            "work",
            "project",
            "import",
            "tests/fixtures/rust28e/with-name.csv",
            "--dry-run",
        ],
    ] {
        assert_same(&h, args, true, "work.project.import update");
    }
}

/// New records hold a fresh `uuid4().hex`: in a plaintext folder the saved
/// text matches once each 32-hex identity is masked; every other output
/// (lines, events, file list) matches exactly.
#[test]
fn work_project_import_adds_records_natively() {
    strict(NOW);
    let mask = |h: &Home| -> String {
        let text = std::fs::read_to_string(h.data.join("work/projects.yaml")).unwrap();
        text.lines()
            .map(
                |line| match line.trim_start().strip_prefix("incarnation_id: ") {
                    Some(id) if id.trim_matches('\'').len() == 32 => "    incarnation_id: <id>",
                    _ => line,
                },
            )
            .collect::<Vec<_>>()
            .join("\n")
    };
    let names = |o: &Observed| -> Vec<String> {
        o.files
            .iter()
            .map(|f| f.split(' ').next().unwrap().to_owned())
            .collect()
    };
    for (id, files) in [
        ("rust28e-import-new", &[ZONE, PLAIN][..]),
        ("rust28e-import-new-saved", &[ZONE, PLAIN, SAVED][..]),
    ] {
        let h = home(id, files);
        let args = &[
            "work",
            "project",
            "import",
            "tests/fixtures/rust28e/import-new.csv",
        ];
        let want = observe(&h, args, &Side::Python);
        let want_text = mask(&h);
        let got = observe(&h, args, &Side::Native);
        let got_text = mask(&h);
        assert_eq!(got.code, want.code, "{id}");
        assert_eq!(got.stdout, want.stdout, "{id}");
        assert_eq!(got.events, want.events, "{id}");
        assert_eq!(names(&got), names(&want), "{id}");
        assert_eq!(got_text, want_text, "{id}");
        assert!(want_text.contains("checkout-analytics:"), "{id}");
    }
}

/// In a sealed folder the import writes a Fernet token: compared by size
/// (the identity and the IV are random, their lengths are not).
#[test]
fn work_project_import_adds_records_to_a_sealed_folder() {
    strict(NOW);
    let h = prepare_setup(&Setup {
        id: "rust28e-import-sealed",
        cli: &[&["config", "set", "timezone", "Etc/UTC"]],
        files: &[],
    });
    assert_same(
        &h,
        &[
            "work",
            "project",
            "import",
            "tests/fixtures/rust28e/import-new.csv",
        ],
        true,
        "work.project.import sealed",
    );
}

/// The numbered problem lines (rows, JSON items, graph problems in sheet
/// order), a JSON file of the wrong shape, and dry runs of quoted CRLF and
/// JSON sheets: served natively and the same as Python, byte for byte.
#[test]
fn work_project_import_problems_quoted_csv_and_json_natively() {
    strict(NOW);
    let h = no_python(home("rust28e-import-wider", &[ZONE, PLAIN, SAVED]));
    for file in [
        "import-duplicate.csv",
        "import-bad-link.csv",
        "import-problems.csv",
        "import-problems.json",
        "import-shape.json",
        "import-quoted.csv",
        "import-list.json",
    ] {
        let path = format!("tests/fixtures/rust28e/{file}");
        // A saving run of an adding sheet draws fresh identities: the
        // masked test below covers it.
        let adds = file.starts_with("import-quoted") || file.starts_with("import-list");
        for dry in [adds, true] {
            let mut args = vec!["work", "project", "import", path.as_str()];
            if dry {
                args.push("--dry-run");
            }
            assert_same(&h, &args, true, file);
        }
    }
}

/// A JSON import and a quoted CSV import that add records: compared as in
/// `work_project_import_adds_records_natively` (identities masked).
#[test]
fn work_project_import_adds_json_and_quoted_records_natively() {
    strict(NOW);
    for (id, file) in [
        ("rust28e-import-json", "import-list.json"),
        ("rust28e-import-quoted", "import-quoted.csv"),
    ] {
        let h = no_python(home(id, &[ZONE, PLAIN]));
        let path = format!("tests/fixtures/rust28e/{file}");
        let args = &["work", "project", "import", path.as_str()];
        let want = observe(&h, args, &Side::Python);
        let want_text = masked(&h);
        let got = observe(&h, args, &Side::Native);
        let got_text = masked(&h);
        assert_eq!(got.code, want.code, "{id}");
        assert_eq!(got.code, Some(0), "{id}");
        assert_eq!(got.stdout, want.stdout, "{id}");
        assert_eq!(got.events, want.events, "{id}");
        assert_eq!(got_text, want_text, "{id}");
    }
}

fn masked(h: &Home) -> String {
    let text = std::fs::read_to_string(h.data.join("work/projects.yaml")).unwrap();
    text.lines()
        .map(
            |line| match line.trim_start().strip_prefix("incarnation_id: ") {
                Some(id) if id.trim_matches('\'').len() == 32 => "    incarnation_id: <id>",
                _ => line,
            },
        )
        .collect::<Vec<_>>()
        .join("\n")
}

/// The native side may not hand any part of these runs to Python.
fn no_python(mut h: Home) -> Home {
    h.env.push((
        "CAREERBREW_NATIVE_PYTHON".to_owned(),
        "/nonexistent/python".to_owned(),
    ));
    h
}

/// rust-28n: non-ASCII CSV and JSON text, JSON integers, booleans and
/// nulls, and an ignored column: dry runs byte for byte, and a saving run
/// with identities masked. A non-ASCII ignored column name and a JSON
/// float still go to Python.
#[test]
fn work_project_import_non_ascii_natively() {
    strict(NOW);
    for (id, file) in [
        ("rust28n-import-csv", "import-unicode.csv"),
        ("rust28n-import-json", "import-unicode.json"),
    ] {
        let h = no_python(home(id, &[ZONE, PLAIN, SAVED]));
        let path = format!("tests/fixtures/rust28e/{file}");
        assert_same(
            &h,
            &["work", "project", "import", path.as_str(), "--dry-run"],
            true,
            file,
        );
        let args = &["work", "project", "import", path.as_str()];
        let want = observe(&h, args, &Side::Python);
        let want_text = masked(&h);
        let got = observe(&h, args, &Side::Native);
        let got_text = masked(&h);
        assert_eq!(got.code, want.code, "{id}");
        assert_eq!(got.code, Some(0), "{id}");
        assert_eq!(got.stdout, want.stdout, "{id}");
        assert_eq!(got.events, want.events, "{id}");
        assert_eq!(got_text, want_text, "{id}");
    }
    let h = home("rust28n-import-other", &[ZONE, PLAIN]);
    assert_refused(
        &h,
        &[
            "work",
            "project",
            "import",
            "tests/fixtures/rust28e/import-unicode-header.csv",
        ],
        "import a non-ASCII ignored column",
    );
    assert_refused(
        &h,
        &[
            "work",
            "project",
            "import",
            "tests/fixtures/rust28e/import-float.json",
        ],
        "import a JSON float",
    );
}
