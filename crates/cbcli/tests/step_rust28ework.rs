//! rust-28e (work group) native handlers: parity with the Python CLI in
//! synthetic homes for "work.project.import" and "work.project.absorb"
//! (their `ProjectError` lines before any project write, and since #452 a
//! CSV or JSON import that adds and updates records or prints its problem
//! lines), and since rust-28 (#452) the usual "work.linkedin" run.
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
/// (`step_rust28absorb.rs`); a link still goes to Python.
#[test]
fn work_project_absorb_refuses_a_link() {
    strict(NOW);
    let h = home("rust28e-absorb-refused", &[ZONE, PLAIN]);
    assert_refused(
        &h,
        &["work", "project", "absorb", "https://example.com/x"],
        "work.project.absorb link",
    );
}

/// Synthetic evidence for `work linkedin`: results, a signal, a ticket
/// key, a link and an old row (rust-28, #452).
const EVIDENCE: (&str, &str) = (
    "work/evidence.jsonl",
    concat!(
        "{\"at\": \"2026-10-01T10:00:00+00:00\", \"id\": \"n1\", \"impact\": \"cut cost by $40k a year\", \"kind\": \"note\", \"tags\": [\"impact\"], \"title\": \"Led the billing migration\"}\n",
        "{\"at\": \"2026-10-02T10:00:00+00:00\", \"id\": \"n2\", \"kind\": \"pr\", \"repo\": \"example/shopfront\", \"tags\": [\"ownership\"], \"title\": \"feat(api): add the order export to shopfront\"}\n",
        "{\"at\": \"2026-10-03T10:00:00+00:00\", \"id\": \"n3\", \"kind\": \"commit\", \"repo\": \"shopfront\", \"tags\": [\"quality\"], \"title\": \"PROJ-12: fix flaky checkout test\"}\n",
        "{\"at\": \"2026-10-04T10:00:00+00:00\", \"id\": \"n4\", \"kind\": \"commit\", \"tags\": [\"quality\", \"impact\"], \"title\": \"perf: improve search latency 40% for the Zephyrine pipeline\"}\n",
        "{\"at\": \"2026-10-05T10:00:00+00:00\", \"id\": \"n5\", \"kind\": \"slack\", \"tags\": [\"design\"], \"title\": \"Thanks for the big launch\"}\n",
        "{\"at\": \"2026-10-06T10:00:00+00:00\", \"id\": \"n6\", \"kind\": \"note\", \"tags\": [\"design\"], \"title\": \"Designed the event schema for BillingCore\"}\n",
        "{\"at\": \"2026-10-09T10:00:00+00:00\", \"id\": \"n9\", \"kind\": \"commit\", \"tags\": [\"quality\"], \"title\": \"docs: see https://example.com/a/b/c/d/e/f/g/h/i/j/k\"}\n",
        "{\"at\": \"2025-01-01T10:00:00+00:00\", \"id\": \"n10\", \"kind\": \"commit\", \"tags\": [\"ownership\"], \"title\": \"ci: automate the release in 3 days\"}\n",
    ),
);
/// No model: the fallback intro, as on a machine with no local model.
const LLM_OFF: (&str, &str) = ("CAREERBREW_LLM", "off");

fn with(mut h: Home, env: &[(&str, &str)]) -> Home {
    for (key, value) in env {
        h.env.push(((*key).to_owned(), (*value).to_owned()));
    }
    h
}

/// rust-28 (#452): the usual `work linkedin` runs natively: the block,
/// its file, the metric row, the `work.linkedin` event, and the lines
/// (with `--show`, `--role`, `--max` and `--since`).
#[test]
fn work_linkedin_usual_runs() {
    strict(NOW);
    let h = with(home("rust28m-linkedin-empty", &[ZONE, PLAIN]), &[LLM_OFF]);
    assert_same(&h, &["work", "linkedin"], true, "work.linkedin empty");
    assert_same(&h, &["work", "linkedin", "--show"], true, "empty, show");
    let h = with(
        home("rust28m-linkedin-evidence", &[ZONE, PLAIN, EVIDENCE]),
        &[LLM_OFF],
    );
    assert_same(&h, &["work", "linkedin", "--show"], true, "evidence, show");
    assert_same(
        &h,
        &[
            "work",
            "linkedin",
            "--role",
            "Senior engineer",
            "--max",
            "2",
            "--show",
        ],
        true,
        "role and max",
    );
    assert_same(
        &h,
        &["work", "linkedin", "--since", "2026-10-03", "--max", "0"],
        true,
        "since and max 0",
    );
    // A ticket key in the role: the leak check stops it (exit 2).
    assert_same(
        &h,
        &["work", "linkedin", "--role", "Engineer at Proj-1 PROJ-77"],
        true,
        "blocked",
    );
    // The model step: no local model answers on the runner, so both
    // sides log `llm.unavailable` and keep the fallback intro.
    let h = home("rust28m-linkedin-model", &[ZONE, PLAIN, EVIDENCE]);
    assert_same(&h, &["work", "linkedin", "--show"], true, "model route");
}

/// rust-28 (#452): a terms list and a profile, whose terms every printed
/// line is redacted with, and a sealed data folder.
#[test]
fn work_linkedin_with_terms_and_a_sealed_folder() {
    strict(NOW);
    let h = with(
        home(
            "rust28m-linkedin-terms",
            &[
                ZONE,
                PLAIN,
                EVIDENCE,
                ("sensitive-terms.txt", "# synthetic terms\nzephyrine\nab\n"),
                (
                    "profile.yaml",
                    "name: Your Name\nemployer: Your Employer\nsensitive: [billingcore]\n",
                ),
            ],
        ),
        &[LLM_OFF],
    );
    assert_same(&h, &["work", "linkedin", "--show"], true, "terms");
    let h = with(
        prepare_setup(&Setup {
            id: "rust28m-linkedin-sealed",
            cli: &[&["work", "note", "Shipped the synthetic search index"]],
            files: &[ZONE],
        }),
        &[LLM_OFF],
    );
    assert_same(&h, &["work", "linkedin", "--show"], true, "sealed");
}

/// rust-28 (#452): the forms that still go to Python.
#[test]
fn work_linkedin_refused_forms() {
    strict(NOW);
    let h = with(
        home("rust28m-linkedin-refused", &[ZONE, PLAIN, EVIDENCE]),
        &[LLM_OFF],
    );
    assert_refused(&h, &["work", "linkedin", "--pack"], "pack");
    let h = with(
        home(
            "rust28m-linkedin-plugin",
            &[ZONE, PLAIN, ("plugins.lock.json", "{}\n")],
        ),
        &[LLM_OFF],
    );
    assert_refused(&h, &["work", "linkedin"], "plugin");
}

/// rust-28 (#452): the usual run never hands a part of it to Python.
#[test]
fn work_linkedin_never_needs_python() {
    strict(NOW);
    let h = no_python(with(
        home("rust28m-linkedin-no-python", &[ZONE, PLAIN, EVIDENCE]),
        &[LLM_OFF],
    ));
    assert_same(&h, &["work", "linkedin", "--show"], true, "no python");
    let h = no_python(home(
        "rust28m-linkedin-no-python-model",
        &[ZONE, PLAIN, EVIDENCE],
    ));
    assert_same(&h, &["work", "linkedin"], true, "no python, model");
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
