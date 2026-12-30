//! rust-28e (work group) native handlers: parity with the Python CLI in
//! synthetic homes for "work.project.import" and "work.project.absorb"
//! (their `ProjectError` lines before any project write, and since #452 a
//! CSV or JSON import that adds and updates records or prints its problem
//! lines), and since rust-28 (#452) the usual "work.linkedin" run.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
use oracle::assert_same;
#[path = "common/model.rs"]
mod model;
use model::fake_model;
#[path = "common/seed.rs"]
pub mod seed;
use seed::prepare_setup;
#[path = "common/terminal.rs"]
mod terminal;
use terminal::assert_same_tty;
use terminal::observe_tty;

use common::*;

fn model_repo(h: &mut Home, port: u16) {
    model::model_repo(h, port, oracle::recording());
}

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
            "~synthetic-user/project-list.csv",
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
    // The model step with a route whose endpoint refuses the connection:
    // both sides log `llm.unavailable` and keep the fallback intro.
    let mut h = home("rust28m-linkedin-model", &[ZONE, PLAIN, EVIDENCE]);
    model_repo(&mut h, closed_port());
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
    let mut h = home("rust28m-linkedin-no-python-model", &[ZONE, PLAIN, EVIDENCE]);
    model_repo(&mut h, closed_port());
    let h = no_python(h);
    assert_same(&h, &["work", "linkedin"], true, "no python, model");
}

/// A port nothing listens on: it was bound, then let go.
fn closed_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.local_addr().unwrap().port()
}

/// rust-28 (#505): the model step with a model that answers: both sides
/// log `llm.call` on the local route and use its sentence as the intro of
/// `out/linkedin.md` and the printed block.
#[test]
fn work_linkedin_with_a_model_that_answers() {
    strict(NOW);
    let port = fake_model("Built synthetic billing tools for an online shop.");
    let mut h = home("rust28m-linkedin-answer", &[ZONE, PLAIN, EVIDENCE]);
    model_repo(&mut h, port);
    let h = no_python(h);
    assert_same(&h, &["work", "linkedin", "--show"], true, "model answers");
    let seen = observe(&h, &["work", "linkedin", "--show"], &Side::Native);
    assert!(
        seen.events
            .iter()
            .any(|row| row.contains("llm.call") && row.contains("local")),
        "{:?}",
        seen.events
    );
    // `files` holds "path size hash" rows, so the intro is read from the
    // terminal run: a pipe now gets only the hidden-block note (#788).
    let tty = observe_tty(&h, &["work", "linkedin", "--show"], &Side::Native);
    assert!(
        tty.stdout.contains("synthetic billing tools"),
        "{}",
        tty.stdout
    );
    assert_same_tty(
        &h,
        &["work", "linkedin", "--show"],
        "model answers on a terminal",
    );
}

/// #790: the role line stays as typed, also when a model answers.
#[test]
fn work_linkedin_role_survives_a_model_that_answers() {
    strict(NOW);
    let port = fake_model("Delivered platform outcomes.");
    let mut h = home("rust28m-linkedin-role-model", &[ZONE, PLAIN, EVIDENCE]);
    model_repo(&mut h, port);
    let h = no_python(h);
    for role in [
        "Lead Engineer, Platform",
        "Support Engineer",
        "Design Lead, Payments",
    ] {
        let tty = observe_tty(
            &h,
            &["work", "linkedin", "--role", role, "--show"],
            &Side::Native,
        );
        assert_eq!(tty.code, Some(0), "{role}: {}", tty.stdout);
        let saved = std::fs::read_to_string(h.data.join("out/linkedin.md")).unwrap();
        assert!(
            saved
                .lines()
                .next()
                .unwrap()
                .starts_with(&format!("{role}. ")),
            "{role}: {saved}"
        );
        assert!(
            tty.stdout
                .contains(&format!("{role}. Delivered platform outcomes.")),
            "{role}: {}",
            tty.stdout
        );
    }
}

/// #1382: a command a step test starts reaches a model server only when the
/// case declares it, so no run reaches the machine's own model.
#[test]
fn a_step_test_cannot_reach_an_undeclared_model_server() {
    strict(NOW);
    let (port, asked) = model::fake_reply(serde_json::json!({
        "choices": [{"message": {"role": "assistant", "content": "Synthetic intro."}}]
    }));
    let mut h = home("rust28m-linkedin-undeclared", &[ZONE, PLAIN, EVIDENCE]);
    model_repo(&mut h, port);
    let run = |h: &Home| {
        let seen = observe(h, &["work", "linkedin", "--show"], &Side::Native);
        assert_eq!(seen.code, Some(0), "{seen:?}");
        seen.events.join("\n")
    };
    let declared = run(&h);
    assert!(declared.contains("llm.call"), "{declared}");
    assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), 1);
    // The same route, with the server no longer declared.
    h.env.retain(|(key, _)| key != MODEL_SERVERS);
    let undeclared = run(&h);
    assert!(undeclared.contains("llm.unavailable"), "{undeclared}");
    assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), 1);
}

/// Eight equal-score rows from 2019 to 2026, one with a CamelCase suspect.
const TIED: (&str, &str) = (
    "work/evidence.jsonl",
    concat!(
        "{\"at\": \"2019-06-01\", \"id\": \"t1\", \"kind\": \"note\", \"tags\": [\"impact\"], \"title\": \"Shipped the alpha rollout\"}\n",
        "{\"at\": \"2020-06-01\", \"id\": \"t2\", \"kind\": \"note\", \"tags\": [\"impact\"], \"title\": \"Shipped the bravo rollout\"}\n",
        "{\"at\": \"2021-06-01\", \"id\": \"t3\", \"kind\": \"note\", \"tags\": [\"impact\"], \"title\": \"Shipped the charlie rollout\"}\n",
        "{\"at\": \"2022-06-01\", \"id\": \"t4\", \"kind\": \"note\", \"tags\": [\"impact\"], \"title\": \"Shipped the delta rollout\"}\n",
        "{\"at\": \"2023-06-01\", \"id\": \"t5\", \"kind\": \"note\", \"tags\": [\"impact\"], \"title\": \"Shipped the echo rollout\"}\n",
        "{\"at\": \"2024-06-01\", \"id\": \"t6\", \"kind\": \"note\", \"tags\": [\"impact\"], \"title\": \"Shipped the foxtrot rollout\"}\n",
        "{\"at\": \"2025-06-01\", \"id\": \"t7\", \"kind\": \"note\", \"tags\": [\"impact\"], \"title\": \"Shipped the ZorblaxGateway golf rollout\"}\n",
        "{\"at\": \"2026-06-01\", \"id\": \"t8\", \"kind\": \"note\", \"tags\": [\"impact\"], \"title\": \"Shipped the hotel rollout\"}\n",
    ),
);

/// #788, #789, #790: a pipe gets counts only, a terminal gets the suspect
/// words and the block; equal scores keep the newest rows; the role keeps
/// its words.
#[test]
fn work_linkedin_gate_ties_and_role() {
    strict(NOW);
    let h = with(
        home("rust28m-linkedin-ties", &[ZONE, PLAIN, TIED]),
        &[LLM_OFF],
    );
    let piped = oracle::control(&h, &["work", "linkedin", "--show"]);
    assert!(
        !piped.stdout.contains("ZorblaxGateway") && !piped.stdout.contains("hotel"),
        "{}",
        piped.stdout
    );
    assert_same(&h, &["work", "linkedin", "--show"], true, "pipe hides text");
    let tty = observe_tty(&h, &["work", "linkedin", "--show"], &Side::Python);
    assert!(
        tty.stdout.contains("ZorblaxGateway")
            && tty.stdout.contains("hotel")
            && tty.stdout.contains("golf")
            && !tty.stdout.contains("alpha")
            && !tty.stdout.contains("bravo"),
        "{}",
        tty.stdout
    );
    assert_same_tty(&h, &["work", "linkedin", "--show"], "terminal shows newest");
    for role in [
        "Lead Engineer, Platform",
        "Support Engineer",
        "Design Lead, Payments",
    ] {
        let seen = observe_tty(
            &h,
            &["work", "linkedin", "--role", role, "--show"],
            &Side::Native,
        );
        assert!(
            seen.stdout.contains(&format!("{role}. Focused on impact.")),
            "{role}: {}",
            seen.stdout
        );
        assert_same_tty(&h, &["work", "linkedin", "--role", role, "--show"], role);
    }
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
        let (want, want_text) = import_control(&h, args, mask);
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

/// #737: under a non-UTC zone a new record still gets a UTC `created_at`
/// (`projects.py` schema docstring), the same text Python writes: the
/// pinned 09:00 in New York is 14:00 UTC.
#[test]
fn work_project_import_stamps_created_at_in_utc() {
    strict(NOW);
    const NEW_YORK: (&str, &str) = ("settings.yaml", "timezone: America/New_York\n");
    let h = home("rust28e-import-zone", &[NEW_YORK, PLAIN]);
    let args = &[
        "work",
        "project",
        "import",
        "tests/fixtures/rust28e/import-new.csv",
    ];
    let (want, want_text) = import_control(&h, args, masked_plain);
    let got = observe(&h, args, &Side::Native);
    let got_text = masked_plain(&h);
    assert_eq!(got.code, want.code);
    assert_eq!(got.stdout, want.stdout);
    assert_eq!(got_text, want_text);
    assert!(want_text.contains("created_at: '2026-11-30T14:00:00+00:00'"));
    assert!(!got_text.contains("-05:00"));
}

fn masked_plain(h: &Home) -> String {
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
        let (want, want_text) = import_control(&h, args, masked);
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
    let keys = |_create: bool| -> Result<String, careerbrew_vault::atomic::StoreError> {
        Ok(std::fs::read_to_string(&h.key).unwrap().trim().to_owned())
    };
    let store = careerbrew_vault::store::Store::new(&h.data, true, &keys);
    let text = store
        .read_text(&h.data.join("work/projects.yaml"), None, false)
        .unwrap()
        .unwrap();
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
/// with identities masked. Since rust-29n a non-ASCII ignored column name
/// and a JSON float are served too.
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
        let (want, want_text) = import_control(&h, args, masked);
        let got = observe(&h, args, &Side::Native);
        let got_text = masked(&h);
        assert_eq!(got.code, want.code, "{id}");
        assert_eq!(got.code, Some(0), "{id}");
        assert_eq!(got.stdout, want.stdout, "{id}");
        assert_eq!(got.events, want.events, "{id}");
        assert_eq!(got_text, want_text, "{id}");
    }
    let h = no_python(home("rust28n-import-other", &[ZONE, PLAIN]));
    for file in ["import-unicode-header.csv", "import-float.json"] {
        let path = format!("tests/fixtures/rust28e/{file}");
        import_parity(&h, &path, file);
    }
}

/// Keep the sheet outside the data root and the snapshot restored per run.
fn sheet(h: &Home, name: &str, text: &str) -> String {
    let path = h._dir.path().join(name);
    std::fs::write(&path, text).unwrap();
    path.display().to_string()
}

/// The saved projects with identities masked, or nothing when none are.
fn saved_text(h: &Home) -> String {
    if h.data.join("work/projects.yaml").exists() {
        masked(h)
    } else {
        String::new()
    }
}

/// A dry run byte for byte, then the saving run with identities masked.
fn import_parity(h: &Home, path: &str, label: &str) {
    assert_same(
        h,
        &["work", "project", "import", path, "--dry-run"],
        true,
        label,
    );
    let args = &["work", "project", "import", path];
    let (want, want_text) = import_control(h, args, saved_text);
    let got = observe(h, args, &Side::Native);
    let got_text = saved_text(h);
    assert_eq!(got.code, want.code, "{label}");
    assert_eq!(got.stdout, want.stdout, "{label}");
    assert_eq!(got.events, want.events, "{label}");
    assert_eq!(got_text, want_text, "{label}");
}

/// rust-29n: JSON objects, floats, big integers, keys that meet after
/// lowercasing, non-ASCII ignored keys; CSV text PyYAML escapes, cased
/// letters past U+0530, another extension, and universal newlines.
#[test]
fn work_project_import_python_values_natively() {
    strict(NOW);
    let h = no_python(home("rust29n-import-values", &[ZONE, PLAIN, SAVED]));
    let files = [
        (
            "objects.json",
            concat!(
                "[{\"Name\": \"Float One\", \"name\": \"float-one\", \"title\": 1.5, ",
                "\"Group\": {\"b\": [1, null, true], \"a\": \"it's\"}, ",
                "\"trackers\": [2.0, null, \"T-1\"], \"\u{dc}n\u{ef}code\": 1, \"extra\": 1e400}, ",
                "{\"name\": \"big\", \"title\": 123456789012345678901234567890, ",
                "\"links\": [\"float-one\"], \"parent\": \"float-one\", \"group\": -0.0}]\n",
            ),
        ),
        (
            "escapes.txt",
            concat!(
                "name,title,group,parent,\u{54e}\u{565}\u{580},\u{10a0}\u{2d01}\r\n",
                "esc-one,\"bell\u{7} and\u{7f} and\u{feff}x\",\"a\u{85}b\u{2028}c\",,x,y\r\n",
                "\u{13a0} Esc-Two,T,\u{1e00}g,\u{1e00}esc-one,,\r\n",
            ),
        ),
        ("crlf.csv", "name,title\r\ncr-one,\"a\rb\"\r\n"),
    ];
    for (name, text) in files {
        let path = sheet(&h, name, text);
        import_parity(&h, &path, name);
    }
}

/// rust-29n: a sheet inside the data root is read through the store (no
/// newline change), in a plaintext folder and, sealed, in a sealed one.
#[test]
fn work_project_import_a_data_root_file_natively() {
    strict(NOW);
    let h = no_python(home(
        "rust29n-import-root",
        &[
            ZONE,
            PLAIN,
            ("sheet.csv", "name,title\r\nroot-one,\"x\ry\"\r\n"),
        ],
    ));
    let path = h.data.join("sheet.csv").to_str().unwrap().to_owned();
    import_parity(&h, &path, "data root sheet");
    let h = no_python(prepare_setup(&Setup {
        id: "rust29n-import-root-sealed",
        cli: &[&[
            "work",
            "project",
            "import",
            "tests/fixtures/rust28e/import-new.csv",
        ]],
        files: &[ZONE],
    }));
    let path = h
        .data
        .join("work/projects.yaml")
        .to_str()
        .unwrap()
        .to_owned();
    assert_same(
        &h,
        &["work", "project", "import", path.as_str()],
        true,
        "sealed data root file",
    );
    // A sealed sheet with real rows: the added project and its `\r` title
    // match Python only when the file was decrypted with no newline change.
    seal(&h, "sheet.csv", "name,title\r\nroot-one,\"x\ry\"\r\n");
    let raw = std::fs::read(h.data.join("sheet.csv")).unwrap();
    assert!(
        raw.starts_with(careerbrew_vault::MAGIC),
        "the sheet is sealed"
    );
    assert!(!String::from_utf8_lossy(&raw).contains("root-one"));
    let path = h.data.join("sheet.csv").to_str().unwrap().to_owned();
    import_parity(&h, &path, "sealed data root sheet");
    assert!(std::fs::read(h.data.join("work/projects.yaml"))
        .unwrap()
        .starts_with(careerbrew_vault::MAGIC));
    assert!(masked(&h).contains("root-one"));
}

/// Writes `text` sealed at `rel` in the data root with the home's key, then
/// takes a new snapshot so every side starts from it.
fn seal(h: &Home, rel: &str, text: &str) {
    let key = std::fs::read_to_string(&h.key).unwrap().trim().to_owned();
    let keys = move |_create: bool| -> Result<String, careerbrew_vault::atomic::StoreError> {
        Ok(key.clone())
    };
    let store = careerbrew_vault::store::Store::new(&h.data, true, &keys);
    store.write_text(&h.data.join(rel), text).unwrap();
    let live = h.home.parent().unwrap();
    let snap = live.with_file_name("snap");
    std::fs::remove_dir_all(&snap).unwrap();
    copy_tree(live, &snap);
    // This snapshot carries one event from the previous failed import.
    // Fix only its generated timing fields. Keep the rest byte for byte.
    let log = snap.join("data/logs/events.jsonl");
    let mut text = std::fs::read_to_string(&log).unwrap();
    let row: serde_json::Value = serde_json::from_str(&text).unwrap();
    for (field, value) in [("ts", serde_json::json!(NOW)), ("ms", serde_json::json!(0))] {
        if let Some(old) = row.get(field) {
            let key = format!(r#""{field}": "#);
            text = text.replacen(&format!("{key}{old}"), &format!("{key}{value}"), 1);
        }
    }
    std::fs::write(log, text).unwrap();
}

/// rust-29n: an initialized home (the example `profile.yaml` with a
/// synthetic `sensitive` term) and a terms file no longer send import or
/// absorb to Python: every printed line is redacted as Python's `say` does.
#[test]
fn work_project_import_and_absorb_redact_in_an_initialized_home() {
    strict(NOW);
    const PROFILE: (&str, &str) = (
        "profile.yaml",
        "# Your profile. Synthetic example values.\nname: Your Name\nemployer: Your Employer\ncurrent_level: 3\nsensitive: [zephyrine]\n",
    );
    const TERMS: (&str, &str) = (
        "sensitive-terms.txt",
        "# synthetic terms\nbillingcore\nab\n",
    );
    let h = no_python(home(
        "rust29n-import-redact",
        &[ZONE, PLAIN, SAVED, PROFILE, TERMS],
    ));
    let files = [
        (
            "redact.csv",
            "name,title,BillingCore notes\r\nzephyrine-api,Zephyrine API,x\r\nplain-one,Plain,y\r\n",
        ),
        (
            "redact-bad.csv",
            "name,title,parent\r\nbillingcore-sync,T,zephyrine-missing\r\n",
        ),
    ];
    for (name, text) in files {
        let path = sheet(&h, name, text);
        import_parity(&h, &path, name);
    }
    assert_same(
        &h,
        &["work", "project", "import", "no-zephyrine-sheet.csv"],
        true,
        "work.project.import missing file with a term",
    );
    for reference in ["ZEPHYRINE-12", "t1234", "#billingcore", "zephyrine thing"] {
        assert_same(
            &h,
            &["work", "project", "absorb", reference],
            true,
            "work.project.absorb with terms",
        );
    }
    assert_same(
        &h,
        &["work", "project", "absorb", "alpha", "ZEPHYRINE-7"],
        true,
        "work.project.absorb named with terms",
    );
    // The example profile alone (no terms at all) is served too.
    let h = no_python(home(
        "rust29n-import-init-profile",
        &[
            ZONE,
            PLAIN,
            (
                "profile.yaml",
                "name: Your Name\nemployer: Your Employer\nsensitive: []\n",
            ),
        ],
    ));
    let path = sheet(&h, "init.csv", "name,title\r\ninit-one,Init\r\n");
    import_parity(&h, &path, "init profile");
    assert_same(
        &h,
        &["work", "project", "absorb", "PROJ-3"],
        true,
        "work.project.absorb init profile",
    );
}

/// rust-29n: absorb strips the ref as `research.detect` does, and a ref it
/// cannot tell prints the `ReadError` line.
#[test]
fn work_project_absorb_strips_and_prints_read_errors() {
    strict(NOW);
    let h = no_python(home("rust29n-absorb", &[ZONE, PLAIN]));
    for reference in [
        " t1234 ",
        "PROJ-12\t",
        "what is this",
        "it's odd",
        "no-slash",
    ] {
        assert_same(
            &h,
            &["work", "project", "absorb", reference],
            true,
            "work.project.absorb rest",
        );
    }
    let h = no_python(home("rust29n-absorb-saved", &[ZONE, PLAIN, SAVED]));
    assert_same(
        &h,
        &["work", "project", "absorb", "alpha", " a \"quoted\" one"],
        true,
        "work.project.absorb named read error",
    );
}

/// Keep all import output and the suite's existing identity mask.
/// A fresh incarnation ID changes the file digest, so check its name
/// and compare the masked project text separately.
fn import_control(
    h: &Home,
    args: &[&str],
    read: impl FnOnce(&Home) -> String,
) -> (Observed, String) {
    let key = format!("import/{}", oracle::next_case());
    // In-home sheets are already covered by the restored snapshot.
    let path = std::path::Path::new(args[3]);
    let sheet = if path.starts_with(&h.data) {
        None
    } else {
        assert!(path.starts_with("tests/fixtures/rust28e") || path.starts_with(h._dir.path()));
        Some(std::fs::read(repo().join(path)).unwrap())
    };
    let saved = oracle::answer(
        &key,
        serde_json::json!([oracle::start(h, args), sheet]),
        || {
            let mut out = observe(h, args, &Side::Python);
            for line in &mut out.files {
                if line.starts_with("work/projects.yaml ") {
                    *line = "work/projects.yaml".into();
                }
            }
            serde_json::json!([oracle::result(&out), read(h)])
        },
    );
    (
        oracle::observed(saved[0].clone()),
        saved[1].as_str().unwrap().to_owned(),
    )
}

fn sheet_redirect(
    h: &Home,
    cmd: &mut std::process::Command,
    listener: std::net::TcpListener,
) -> std::thread::JoinHandle<()> {
    use rustls::pki_types::{pem::PemObject, CertificateDer, PrivateKeyDer};
    let dir = h._dir.path();
    // Without a file of its own, OpenSSL 1.1.1 adds a second basicConstraints.
    std::fs::write(
        dir.join("openssl.cnf"),
        "[req]\ndistinguished_name = dn\n[dn]\n",
    )
    .unwrap();
    let made = std::process::Command::new("openssl")
        .current_dir(dir)
        .args([
            "req",
            "-x509",
            "-newkey",
            "rsa:2048",
            "-nodes",
            "-days",
            "1",
            "-subj",
            "/CN=docs.google.com",
            "-addext",
            "subjectAltName=DNS:docs.google.com",
            "-addext",
            "basicConstraints=critical,CA:FALSE",
            "-keyout",
            "server.key",
            "-out",
            "server.pem",
            "-config",
            "openssl.cnf",
        ])
        .output()
        .unwrap();
    assert!(made.status.success(), "{made:?}");
    cmd.env("SSL_CERT_FILE", dir.join("server.pem"));
    let tls = rustls::ServerConfig::builder()
        .with_no_client_auth()
        .with_single_cert(
            vec![CertificateDer::from_pem_file(dir.join("server.pem")).unwrap()],
            PrivateKeyDer::from_pem_file(dir.join("server.key")).unwrap(),
        )
        .unwrap();

    std::thread::spawn(move || {
        use std::io::{BufRead, BufReader, Write};
        fn headers(input: &mut impl BufRead) -> String {
            let mut line = String::new();
            input.read_line(&mut line).unwrap();
            loop {
                let mut next = String::new();
                assert!(input.read_line(&mut next).unwrap() > 0);
                if next == "\r\n" {
                    return line;
                }
            }
        }
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(std::time::Duration::from_secs(5)))
            .unwrap();
        assert!(
            headers(&mut BufReader::new(&mut stream)).starts_with("CONNECT docs.google.com:443 ")
        );
        stream
            .write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
            .unwrap();
        let mut link =
            rustls::StreamOwned::new(rustls::ServerConnection::new(tls.into()).unwrap(), stream);
        assert!(headers(&mut BufReader::new(&mut link)).starts_with("GET /spreadsheets/"));
        link.write_all(b"HTTP/1.1 302 Found\r\nLocation: https://blocked.invalid/private\r\nConnection: close\r\nContent-Length: 0\r\n\r\n").unwrap();
        link.flush().unwrap();
    })
}

#[test]
fn refused_sheet_names_the_host_and_csv_recovery() {
    strict(NOW);
    for (redirect, sensitive) in [(false, false), (true, false), (true, true)] {
        const fn files(policy: &'static str) -> [(&'static str, &'static str); 4] {
            [
                ZONE,
                PLAIN,
                (
                    "plugins.lock.json",
                    r#"{"plugins":{"demo":{"name":"demo","version":"1","origin":"plugin:demo"}}}"#,
                ),
                ("plugins/demo/careerbrew-plugin.yaml", policy),
            ]
        }
        const DIRECT: [(&str, &str); 4] =
            files("name: demo\nversion: '1'\npolicy:\n  allowed_hosts: [example.invalid]\n");
        const REDIRECT: [(&str, &str); 4] =
            files("name: demo\nversion: '1'\npolicy:\n  allowed_hosts: [docs.google.com]\n");
        let h = if redirect {
            home("redirect-sheet", &REDIRECT)
        } else {
            home("blocked-sheet", &DIRECT)
        };
        restore(&h);
        if sensitive {
            std::fs::write(h.data.join("sensitive-terms.txt"), "blocked.invalid\n").unwrap();
        }
        let mut cmd = std::process::Command::new(BIN);
        base(&mut cmd, &h);
        let proxy = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        cmd.env(
            "HTTPS_PROXY",
            format!("http://{}", proxy.local_addr().unwrap()),
        );
        let server = redirect.then(|| sheet_redirect(&h, &mut cmd, proxy.try_clone().unwrap()));
        let got = cmd
            .args([
                "work",
                "project",
                "import",
                "https://docs.google.com/spreadsheets/d/synthetic/edit",
            ])
            .output()
            .unwrap();
        assert_eq!(got.status.code(), Some(2));
        let out = String::from_utf8(got.stdout).unwrap();
        let host = if sensitive {
            "[REDACTED]"
        } else if redirect {
            "blocked.invalid"
        } else {
            "docs.google.com"
        };
        assert_eq!(
            out,
            format!("error: host {host} is not in the plugin policy allowed_hosts\n")
        );
        if let Some(server) = server {
            server.join().unwrap();
        }
        proxy.set_nonblocking(true).unwrap();
        assert_eq!(
            proxy.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
        let events = std::fs::read_to_string(h.data.join("logs/events.jsonl")).unwrap();
        let errors: Vec<_> = events
            .lines()
            .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
            .filter(|row| row["event"] == "cli.error")
            .collect();
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0]["error"], "connectorerror");
        let err = String::from_utf8(got.stderr).unwrap();
        assert!(err.contains("download the sheet as CSV"), "{err}");
        if sensitive {
            assert!(!out.contains("blocked.invalid"));
            assert!(!err.contains("blocked.invalid"));
        }
        assert!(!h.data.join("work/projects.yaml").exists());
    }
}
