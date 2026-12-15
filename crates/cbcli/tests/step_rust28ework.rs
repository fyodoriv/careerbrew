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

/// A fake OpenAI-compatible model on a local port: it answers every
/// `POST /v1/chat/completions` with `answer`.
fn fake_model(answer: &'static str) -> u16 {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let body = serde_json::json!({
        "choices": [{"message": {"role": "assistant", "content": answer}}]
    })
    .to_string();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(10)));
            let mut seen = Vec::new();
            let mut chunk = [0u8; 4096];
            let mut need = None;
            loop {
                if let Some(need) = need {
                    if seen.len() >= need {
                        break;
                    }
                } else if let Some(end) = seen.windows(4).position(|w| w == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&seen[..end]).to_ascii_lowercase();
                    let length = head
                        .lines()
                        .find_map(|line| line.strip_prefix("content-length:"))
                        .and_then(|value| value.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    need = Some(end + 4 + length);
                    continue;
                }
                match stream.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => seen.extend_from_slice(&chunk[..n]),
                }
            }
            let reply = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(reply.as_bytes());
            let _ = stream.flush();
        }
    });
    port
}

/// Points both sides at a synthetic checkout whose `config/models.yaml`
/// has one private local route on `port`: a copy of `src/careerbrew` and
/// `config`, and links to the rest of this checkout.
fn model_repo(h: &mut Home, port: u16) {
    let dir = h._dir.path().join("repo");
    std::fs::create_dir_all(dir.join("src")).unwrap();
    for entry in std::fs::read_dir(repo()).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name();
        if name == "src" || name == "config" {
            continue;
        }
        std::os::unix::fs::symlink(entry.path(), dir.join(&name)).unwrap();
    }
    copy_tree(&repo().join("src/careerbrew"), &dir.join("src/careerbrew"));
    copy_tree(&repo().join("config"), &dir.join("config"));
    std::fs::write(
        dir.join("config/models.yaml"),
        format!(
            "routes:\n  - name: local\n    provider: ollama\n    base_url: http://127.0.0.1:{port}/v1\n    model: synthetic:1b\n    private_data: true\n"
        ),
    )
    .unwrap();
    let dir = dir.display().to_string();
    with_env(h, "PYTHONPATH", &format!("{dir}/src"));
    with_env(h, "CAREERBREW_NATIVE_REPO", &dir);
    with_env(h, "NO_PROXY", "*");
    with_env(h, "no_proxy", "*");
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
    assert!(
        seen.files
            .iter()
            .any(|f| f.contains("synthetic billing tools")),
        "{:?}",
        seen.files
    );
    assert_same_tty(
        &h,
        &["work", "linkedin", "--show"],
        "model answers on a terminal",
    );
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
    let piped = observe(&h, &["work", "linkedin", "--show"], &Side::Python);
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
