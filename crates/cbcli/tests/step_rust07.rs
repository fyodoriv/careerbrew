//! Parity cases for the rust-07 native handlers: `"init"`,
//! `"machine.set"`, `"plugin.refresh"`,
//! `"machine.split-plugin-evidence"`, `"plugin.add"` and `"plugin.remove"`.
//!
//! Each case builds a synthetic home and compares the native binary with a
//! recorded Python answer (stdout, exit code, data-root files with content
//! digests, event rows). The recording also holds the console script to the
//! signed release answers.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
#[path = "python_need/home.rs"]
mod signed_home;

use common::*;
use oracle::{assert_same, compare_live, control, prepare_setup};
use serde_json::{json, Value};
use std::fs;

const NOW: &str = "2026-11-20T09:00:00+00:00";

#[test]
fn init_matches_python_in_an_empty_home() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "init-empty",
        cli: &[],
        files: &[],
    });
    assert!(assert_same(&home, &["init"], true, "init"));
}

#[test]
fn init_skips_files_that_are_already_there() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "init-partial",
        cli: &[],
        files: &[
            ("work/sources.yaml", "synthetic: kept\n"),
            ("mail.yaml", "synthetic: kept\n"),
        ],
    });
    assert!(assert_same(&home, &["init"], true, "init"));
}

#[test]
fn init_keeps_existing_links_and_directories_at_example_paths() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "init-keeps-existing-paths",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("my-mail.yaml", "synthetic: kept\n"),
            ("work/sources.yaml/local.txt", "keep this note\n"),
        ],
    });
    let snapshot = home._dir.path().join("snap").join("data");
    std::os::unix::fs::symlink("my-mail.yaml", snapshot.join("mail.yaml")).unwrap();
    assert!(assert_same(&home, &["init"], true, "init keeps paths"));
    assert_eq!(
        fs::read_link(home.data.join("mail.yaml")).unwrap(),
        std::path::Path::new("my-mail.yaml")
    );
    assert_eq!(
        fs::read(home.data.join("work/sources.yaml/local.txt")).unwrap(),
        b"keep this note\n"
    );
}

#[test]
fn init_matches_python_on_a_corporate_machine() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "init-corporate",
        cli: &[&["machine", "set", "corporate"]],
        files: &[],
    });
    assert!(assert_same(&home, &["init"], true, "init"));
}

#[test]
fn init_seals_new_files_in_an_encrypted_home() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "init-encrypted",
        cli: &[&["machine", "set", "personal"], &["data", "encrypt"]],
        files: &[],
    });
    assert!(assert_same(&home, &["init"], true, "init"));
}

#[test]
fn init_writes_plaintext_when_encryption_is_off() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "init-plaintext",
        cli: &[],
        files: &[(".plaintext", "")],
    });
    assert!(assert_same(&home, &["init"], true, "init"));
}

#[test]
fn init_after_init_matches_python() {
    strict(NOW);
    // A first `init` leaves profile.yaml behind, which `say` reads.
    let home = prepare_setup(&Setup {
        id: "init-twice",
        cli: &[&["init"]],
        files: &[],
    });
    assert!(assert_same(&home, &["init"], true, "init"));
}

#[test]
fn init_redacts_as_python() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "init-terms",
        cli: &[],
        files: &[("sensitive-terms.txt", "created\ncareer-ops\n")],
    });
    assert!(assert_same(&home, &["init"], true, "init"));
    let home = prepare_setup(&Setup {
        id: "init-profile",
        cli: &[],
        files: &[("profile.yaml", "name: data root\n")],
    });
    assert!(assert_same(&home, &["init"], true, "init"));
}

/// Negative controls: a malformed machine file, where Python prints
/// `error:` and exits 2, refuses natively (and writes nothing); an extra
/// argument is refused by the argument reader; and the comparison sees the
/// difference between a personal and a corporate home.
#[test]
fn init_negative_controls() {
    strict(NOW);
    let bad = prepare_setup(&Setup {
        id: "init-bad-machine",
        cli: &[],
        files: &[("machine.yaml", "role: [unclosed\n")],
    });
    assert!(!assert_same(&bad, &["init"], false, "init"));
    let native = observe(&bad, &["init"], &Side::Native);
    assert_eq!(native.code, Some(64));
    assert_eq!(
        native.files,
        vec![file_line("machine.yaml", b"role: [unclosed\n")]
    );
    let empty = prepare_setup(&Setup {
        id: "init-extra",
        cli: &[],
        files: &[],
    });
    assert_eq!(
        observe(&empty, &["init", "extra"], &Side::Native).code,
        Some(2)
    );
    let corporate = prepare_setup(&Setup {
        id: "init-corporate-control",
        cli: &[&["machine", "set", "corporate"]],
        files: &[],
    });
    let personal = observe(&empty, &["init"], &Side::Native);
    let python = control(&corporate, &["init"]);
    assert_ne!(personal.stdout, python.stdout);
    assert_ne!(personal.files, python.files);
    assert!(personal.stdout.contains("careerbrew ops install"));
    assert!(!python.stdout.contains("careerbrew ops install"));
}

/// A case with more than one output: Python's is recorded, native must match.
fn as_python(home: &Home, args: &[&str], run: impl Fn(&Side) -> Value) {
    let key = oracle::next_case();
    let want = oracle::answer(&key, oracle::start(home, args), || run(&Side::Python));
    assert_eq!(run(&Side::Native), want, "{key}");
}

fn machine_set(home: &Home, args: &[&str], must_serve: bool) -> bool {
    assert_same(home, args, must_serve, "machine.set")
}

#[test]
fn machine_set_personal_matches_python_in_an_empty_home() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "machine-set-empty",
        cli: &[],
        files: &[],
    });
    assert!(machine_set(
        &home,
        &["machine", "set", "personal", "--label", "desk-1"],
        true
    ));
    assert!(machine_set(&home, &["machine", "set", "personal"], true));
    // An empty label reads as no label, as `a.label or ""` does.
    assert!(machine_set(
        &home,
        &["machine", "set", "personal", "--label", ""],
        true
    ));
}

#[test]
fn machine_set_personal_keeps_the_label_and_key_order() {
    strict(NOW);
    // Plaintext, so the file's content digest is compared too.
    let home = prepare_setup(&Setup {
        id: "machine-set-relabel",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("machine.yaml", "label: lab_2.b/x\nrole: personal\n"),
        ],
    });
    assert!(machine_set(&home, &["machine", "set", "personal"], true));
    assert!(machine_set(
        &home,
        &["machine", "set", "personal", "--label", "Desk-9"],
        true
    ));
    let only_role = prepare_setup(&Setup {
        id: "machine-set-only-role",
        cli: &[],
        files: &[(".plaintext", ""), ("machine.yaml", "role: personal\n")],
    });
    assert!(machine_set(
        &only_role,
        &["machine", "set", "personal"],
        true
    ));
    let blank = prepare_setup(&Setup {
        id: "machine-set-blank",
        cli: &[],
        files: &[(".plaintext", ""), ("machine.yaml", "# synthetic\n")],
    });
    assert!(machine_set(
        &blank,
        &["machine", "set", "personal", "--label", "m1"],
        true
    ));
}

#[test]
fn machine_set_personal_after_corporate_and_sealed() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "machine-set-from-corporate",
        cli: &[&["machine", "set", "corporate"]],
        files: &[],
    });
    assert!(machine_set(&home, &["machine", "set", "personal"], true));
    let sealed = prepare_setup(&Setup {
        id: "machine-set-sealed",
        cli: &[
            &["machine", "set", "personal", "--label", "desk-1"],
            &["data", "encrypt"],
        ],
        files: &[],
    });
    assert!(machine_set(&sealed, &["machine", "set", "personal"], true));
}

/// Keep existing fields and preserve the output for labels PyYAML quotes.
#[test]
fn machine_set_refuses_what_python_must_run() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "machine-set-refusals",
        cli: &[],
        files: &[],
    });
    for args in [
        &["machine", "set", "corporate"][..],
        &["machine", "set", "personal", "--label", "yes"],
        &["machine", "set", "personal", "--label", "two words"],
        &["machine", "set", "personal", "--label", "9lives"],
    ] {
        assert!(machine_set(&home, args, true), "{args:?}");
    }
    const CASES: &[(&str, &[(&str, &str)])] = &[
        (
            "machine-set-extra-key",
            &[
                (".plaintext", ""),
                ("machine.yaml", "role: personal\nnote: synthetic\n"),
            ],
        ),
        (
            "machine-set-quoted",
            &[(".plaintext", ""), ("machine.yaml", "label: 'on'\n")],
        ),
        (
            "machine-set-bad",
            &[(".plaintext", ""), ("machine.yaml", "role: [unclosed\n")],
        ),
        (
            "machine-set-list",
            &[(".plaintext", ""), ("machine.yaml", "- personal\n")],
        ),
    ];
    for &(id, files) in CASES {
        let home = prepare_setup(&Setup {
            id,
            cli: &[],
            files,
        });
        let supported = matches!(id, "machine-set-extra-key" | "machine-set-quoted");
        assert_eq!(
            machine_set(&home, &["machine", "set", "personal"], supported),
            supported,
            "{id}"
        );
    }
}

#[test]
fn machine_set_redacts_as_python() {
    strict(NOW);
    let terms = prepare_setup(&Setup {
        id: "machine-set-profile",
        cli: &[],
        files: &[("profile.yaml", "name: personal\n")],
    });
    assert!(machine_set(&terms, &["machine", "set", "personal"], true));
    let native = observe(&terms, &["machine", "set", "personal"], &Side::Native);
    assert!(native.stdout.contains("[REDACTED]"), "{}", native.stdout);
}

#[test]
fn machine_set_corporate_preserves_a_used_work_home() {
    strict(NOW);
    let used = prepare_setup(&Setup {
        id: "machine-set-work-only-home",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("machine.yaml", "role: personal\nlabel: desk\n"),
            ("profile.yaml", "name: Synthetic Person\n"),
            ("work/note.md", "synthetic work note\n"),
        ],
    });
    assert!(machine_set(&used, &["machine", "set", "corporate"], true));
    assert_eq!(
        std::fs::read(used.data.join("work/note.md")).unwrap(),
        b"synthetic work note\n"
    );
    assert_eq!(
        std::fs::read(used.data.join("profile.yaml")).unwrap(),
        b"name: Synthetic Person\n"
    );
}

#[test]
fn corporate_transition_checks_report_paths_before_cleanup() {
    strict(NOW);
    let files = &[
        (".plaintext", ""),
        ("machine.yaml", "role: personal\n"),
        ("profile.yaml", "name: Synthetic Person\n"),
        ("jobs/.DS_Store", "synthetic folder metadata"),
        ("out/reports/archive/kept.md", "saved note\n"),
    ];
    let home = prepare_setup(&Setup {
        id: "corporate-check-reports-first",
        cli: &[],
        files,
    });
    // Python discovers the nested report directory after cleaning the job
    // folders. Rust stops first and leaves every record in place.
    let got = observe(&home, &["machine", "set", "corporate"], &Side::Native);
    assert_eq!(got.code, Some(2), "{got:?}");
    assert!(got
        .stdout
        .contains("a job-hunt report path is not a regular file"));
    for (name, content) in files {
        assert_eq!(fs::read(home.data.join(name)).unwrap(), content.as_bytes());
    }
}

#[test]
fn selecting_a_team_preserves_structured_settings_and_decimals() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "team-with-decimal-settings",
        cli: &[&["plugin", "add", "~/team-plugin"]],
        files: &[
            (".plaintext", ""),
            (
                "settings.yaml",
                "retention: {ratio: 0.5, labels: [work, notes]}\n",
            ),
            (
                concat!("../home", "/team-plugin/careerbrew-plugin.yaml"),
                "name: team-plugin\nversion: '1'\nteam_settings: teams.yaml\n",
            ),
            (
                concat!("../home", "/team-plugin/teams.yaml"),
                "default-team: {work_end: '16:30'}\n",
            ),
        ],
    });
    assert_same(
        &home,
        &["settings", "team", "default-team"],
        true,
        "structured team settings",
    );
    let saved = std::fs::read_to_string(home.data.join("settings.yaml")).unwrap();
    assert!(saved.contains("ratio: 0.5"));
}

#[test]
fn corporate_transition_removes_only_sample_files_and_derived_reports() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "machine-set-initialized-home",
        cli: &[&["init"]],
        files: &[
            (".plaintext", ""),
            ("work/note.md", "keep this note\n"),
            ("out/strategy.md", "synthetic generated strategy\n"),
            ("out/reports/preview.html", "synthetic generated report\n"),
            ("out/keep.md", "keep this file\n"),
        ],
    });
    assert!(machine_set(&home, &["machine", "set", "corporate"], true));
    assert!(!home.data.join("out/reports/preview.html").exists());
    assert!(!home.data.join("out/strategy.md").exists());
    assert!(home.data.join("out/keep.md").is_file());
    assert!(home.data.join("work/note.md").is_file());
}

#[test]
fn corporate_transition_clears_every_personal_review_file() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "personal-review",
        cli: &[],
        files: &[(".plaintext", "")],
    });
    let run = |args: &[&str]| observe(&home, args, &Side::Native);
    assert_eq!(run(&["init"]).code, Some(0));
    assert_eq!(run(&["machine", "set", "personal"]).code, Some(0));
    let review = run(&["review"]);
    let reports = home.data.join("out/reports");
    let summary: Value =
        serde_json::from_slice(&fs::read(reports.join("latest.json")).unwrap()).unwrap();
    let id = summary["id"].as_str().unwrap();
    assert!(id.starts_with("review-20261120-"));
    assert!(review.stdout.contains(&format!("{id}.html")));
    for ext in ["json", "html"] {
        let dated = fs::read(reports.join(format!("{id}.{ext}"))).unwrap();
        assert!(!dated.is_empty());
        assert_eq!(
            dated,
            fs::read(reports.join(format!("latest.{ext}"))).unwrap()
        );
    }
    assert_eq!(run(&["machine", "set", "corporate"]).code, Some(0));
    match fs::read_dir(reports) {
        Ok(mut entries) => assert!(entries.next().is_none(), "personal reports survived"),
        Err(error) => assert_eq!(error.kind(), std::io::ErrorKind::NotFound),
    }
}

/// Negative controls: two labels give different files, an invalid role is
/// refused by the argument reader, and a refusal writes nothing.
#[test]
fn machine_set_negative_controls() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "machine-set-control",
        cli: &[],
        files: &[(".plaintext", "")],
    });
    let a = observe(
        &home,
        &["machine", "set", "personal", "--label", "desk-1"],
        &Side::Native,
    );
    let b = control(&home, &["machine", "set", "personal", "--label", "desk-2"]);
    assert_eq!(a.stdout, "role set: personal\n");
    assert_ne!(a.files, b.files);
    let wrong = observe(&home, &["machine", "set", "lab"], &Side::Native);
    assert_eq!(wrong.code, Some(2));
    let used = prepare_setup(&Setup {
        id: "machine-set-with-job-data",
        cli: &[],
        files: &[(".plaintext", ""), ("jobs/note.md", "keep")],
    });
    let args = ["machine", "set", "corporate"];
    assert!(machine_set(&used, &args, true));
    let denied = observe(&used, &args, &Side::Native);
    assert_eq!(denied.code, Some(2));
    assert_eq!(
        std::fs::read(used.data.join("jobs/note.md")).unwrap(),
        b"keep"
    );
}

// ---------- "plugin.refresh" and "machine.split-plugin-evidence" ----------

const SOURCES: &str =
    "sources:\n- kind: repo\n  path: /srv/synthetic\n- kind: gh\n  repo: example/synthetic\n";
const CONNECTORS: &str = "connectors:\n- kind: tracker\n  host: tracker.example.com\n";

fn split(home: &Home, dry_run: bool, must_serve: bool) -> bool {
    let mut args = vec!["machine", "split-plugin-evidence"];
    if dry_run {
        args.push("--dry-run");
    }
    assert_same(home, &args, must_serve, "machine.split-plugin-evidence")
}

#[test]
fn plugin_refresh_matches_python_with_no_plugin_installed() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "refresh-none",
        cli: &[],
        files: &[(".plaintext", "")],
    });
    assert!(assert_same(
        &home,
        &["plugin", "refresh"],
        true,
        "plugin.refresh"
    ));
    let corporate = prepare_setup(&Setup {
        id: "refresh-none-corporate",
        cli: &[&["machine", "set", "corporate"]],
        files: &[(".plaintext", "")],
    });
    assert!(assert_same(
        &corporate,
        &["plugin", "refresh"],
        true,
        "plugin.refresh"
    ));
}

#[test]
fn split_plugin_evidence_matches_python_in_an_empty_home() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "split-empty",
        cli: &[],
        files: &[(".plaintext", "")],
    });
    assert!(split(&home, true, true));
    assert!(split(&home, false, true));
}

#[test]
fn split_plugin_evidence_counts_private_sources_and_connectors() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "split-counts",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("work/sources.yaml", SOURCES),
            ("work/connectors.yaml", CONNECTORS),
        ],
    });
    assert!(split(&home, true, true));
    assert!(split(&home, false, true));
    let native = observe(
        &home,
        &["machine", "split-plugin-evidence", "--dry-run"],
        &Side::Native,
    );
    assert!(native.stdout.contains(
        "work/sources.yaml: 2 -> 2 source(s); work/connectors.yaml: 1 -> 1 connector(s)"
    ));
    let empty = prepare_setup(&Setup {
        id: "split-empty-lists",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("work/sources.yaml", "sources: []\nnote: kept\n"),
            ("work/connectors.yaml", ""),
        ],
    });
    assert!(split(&empty, false, true));
}

#[test]
fn signed_terms_only_plugin_allows_replay_and_evidence_counts() {
    strict(NOW);
    // The recording has the zone that `oracle::prepare_setup` sets. This home
    // does not come from it, so a test run alone must set the zone itself.
    std::env::set_var("CAREERBREW_TEST_ZONE", "UTC");
    let mut h = signed_home::snapshot(true);
    signed_home::stable_release(&mut h);
    fake_tools(&mut h, &[("git", "test \"$3\" = log")]);
    let repo = h.home.to_str().unwrap();
    let args = ["learn", "replay", "measure", "--repo", repo];
    assert_same(&h, &args, true, "signed plugin replay");
    assert!(split(&h, false, true));
    assert!(split(&h, true, true));
}

#[test]
fn replay_and_evidence_counts_redact_existing_plugin_terms() {
    strict(NOW);
    let mut h = prepare_setup(&Setup {
        id: "replay-evidence-terms",
        cli: &[&["plugin", "add", "~/src"]],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            ("work/sources.yaml", "sources:\n- kind: git\n"),
            (concat!("../ho", "me/src/careerbrew-plugin.yaml"),
                "name: samplekit\nversion: '1'\nsensitive_terms: terms.txt\npolicy:\n  agent_may_read_business: false\n"),
            (concat!("../ho", "me/src/terms.txt"), "nothing to move\nreplay coverage\nrunnable\nsynthetic failure\n"),
        ],
    });
    fake_tools(&mut h, &[("git", "test \"$3\" = log")]);
    let repo = h.home.to_str().unwrap();
    for (args, term) in [
        (
            &["learn", "replay", "measure", "--repo", repo][..],
            "replay coverage",
        ),
        (
            &["learn", "replay", "measure", "--repo", repo, "--json"],
            "runnable",
        ),
        (&["machine", "split-plugin-evidence"], "nothing to move"),
        (
            &["machine", "split-plugin-evidence", "--dry-run"],
            "nothing to move",
        ),
    ] {
        let (out, _) = compare_live(&h, args, true, term);
        assert_eq!(out.code, Some(0), "{}", out.stdout);
        assert!(out.stdout.contains("[REDACTED]"), "{}", out.stdout);
        assert!(!out.stdout.contains(term));
    }
    let repo = h.home.display().to_string();
    fake_tools(&mut h, &[("git", "echo 'synthetic failure' >&2; exit 1")]);
    let args = ["learn", "replay", "measure", "--repo", &repo];
    let (out, _) = compare_live(&h, &args, true, "redacted Git failure");
    assert_eq!(out.code, Some(2));
    assert!(out.stdout.contains("[REDACTED]"));
    assert!(!out.stdout.contains("synthetic failure"));
}

#[test]
fn split_moves_local_plugin_evidence_into_the_private_store() {
    strict(NOW);
    let h = prepare_setup(&Setup {
        id: "split-plugin-file",
        cli: &[&["plugin", "add", "~/src"]],
        files: &[
            (".plaintext", ""),
            (
                concat!("../ho", "me/src/careerbrew-plugin.yaml"),
                "name: samplekit\nversion: '1'\nprovides:\n  evidence_sources: sources.yaml\n",
            ),
            (
                concat!("../ho", "me/src/sources.yaml"),
                "sources:\n- kind: git\n  path: ~/example\n",
            ),
        ],
    });
    let source = h.home.join("src/sources.yaml");
    restore(&h);
    let before = std::fs::read(&source).unwrap();
    assert!(split(&h, true, true));
    assert_eq!(std::fs::read(&source).unwrap(), before);
    assert!(!h.data.join("work/sources.yaml").exists());
    let args = ["machine", "split-plugin-evidence"];
    let run = |side: &Side| {
        let got = observe(&h, &args, side);
        assert_eq!(got.code, Some(0), "{got:?}");
        assert!(!got.stdout.contains("~/example"), "{got:?}");
        let shared = std::fs::read_to_string(&source).unwrap();
        assert!(shared.contains("sources: []"), "{shared}");
        let private = std::fs::read_to_string(h.data.join("work/sources.yaml")).unwrap();
        assert!(private.contains("~/example"), "{private}");
        json!([oracle::result(&got), shared])
    };
    as_python(&h, &args, run);
}

#[test]
fn split_moves_several_local_evidence_files_in_one_install() {
    strict(NOW);
    let h = prepare_setup(&Setup {
        id: "split-multiple-evidence-files",
        cli: &[&["plugin", "add", "~/src"]],
        files: &[
            (".plaintext", ""),
            (
                concat!("../ho", "me/src/careerbrew-plugin.yaml"),
                "name: samplekit\nversion: '1'\nprovides: {evidence_sources: [sources.yaml, tools.yaml]}\n",
            ),
            (
                concat!("../ho", "me/src/sources.yaml"),
                "sources: [{kind: git, path: '~/example'}]\n",
            ),
            (
                concat!("../ho", "me/src/tools.yaml"),
                "sources: [{kind: git, path: '~/example'}]\nconnectors: [{kind: jira, user: synthetic}]\n",
            ),
        ],
    });
    assert!(split(&h, true, true));
    let run = |side: &Side| {
        let got = observe(&h, &["machine", "split-plugin-evidence"], side);
        assert_eq!(got.code, Some(0), "{got:?}");
        assert!(got
            .stdout
            .contains("evidence sources work collect reads: 3 -> 2"));
        let edited = ["sources.yaml", "tools.yaml"]
            .map(|file| fs::read(h.home.join("src").join(file)).unwrap());
        json!([oracle::result(&got), edited])
    };
    as_python(&h, &["machine", "split-plugin-evidence"], run);

    // Intentional difference (#3216): Python overwrites an unsaved personal row.
    let saved = h._dir.path().join("snap").join("data");
    let installed = saved.join("plugins/samplekit/tools.yaml");
    let edited = b"connectors: [{kind: jira, user: another-synthetic-user}]\n";
    fs::write(&installed, edited).unwrap();
    for dry in [true, false] {
        let mut args = vec!["machine", "split-plugin-evidence"];
        if dry {
            args.push("--dry-run");
        }
        let got = oracle::native_stop(&h, &args, "machine.split-plugin-evidence");
        assert_eq!(got.code, Some(2), "{got:?}");
        assert!(got.stdout.contains("unsaved"));
        assert_eq!(
            fs::read(h.data.join("plugins/samplekit/tools.yaml")).unwrap(),
            edited
        );
    }
}

#[test]
fn split_moves_evidence_from_two_local_plugins() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "split-two-local-plugins",
        cli: &[
            &["plugin", "add", "~/first-source"],
            &["plugin", "add", "~/second-source"],
        ],
        files: &[
            (".plaintext", ""),
            (
                concat!("../ho", "me/first-source/careerbrew-plugin.yaml"),
                "name: first-demo\nversion: '1'\nprovides: {evidence_sources: source.yaml}\n",
            ),
            (
                concat!("../ho", "me/first-source/source.yaml"),
                "sources: [{kind: git, path: '~/example'}]\n",
            ),
            (
                concat!("../ho", "me/second-source/careerbrew-plugin.yaml"),
                "name: second-demo\nversion: '1'\nprovides: {evidence_sources: source.yaml}\n",
            ),
            (
                concat!("../ho", "me/second-source/source.yaml"),
                "connectors: [{kind: jira, user: synthetic}]\n",
            ),
        ],
    });
    assert!(split(&home, true, true));
    let run = |side: &Side| {
        let got = observe(&home, &["machine", "split-plugin-evidence"], side);
        assert_eq!(got.code, Some(0), "{got:?}");
        let edited = ["first-source", "second-source"]
            .map(|folder| fs::read(home.home.join(folder).join("source.yaml")).unwrap());
        json!([oracle::result(&got), edited])
    };
    as_python(&home, &["machine", "split-plugin-evidence"], run);
}

#[test]
fn split_reports_remote_evidence_without_a_local_checkout() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "split-remote-plugin-evidence",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "plugins.lock.json",
                r#"{"plugins":{"remote-demo":{"name":"remote-demo","version":"1","origin":"plugin:remote-demo","source":"https://example.com/plugin.git","local_path":null}}}"#,
            ),
            (
                "plugins/remote-demo/careerbrew-plugin.yaml",
                "name: remote-demo\nversion: '1'\nprovides: {evidence_sources: [team.yaml, work.yaml]}\n",
            ),
            (
                "plugins/remote-demo/team.yaml",
                "sources: [{kind: git, path: /synthetic/shared}]\n",
            ),
            (
                "plugins/remote-demo/work.yaml",
                "sources: [{kind: git, path: '~/example'}]\nconnectors: [{kind: jira}]\n",
            ),
        ],
    });
    assert!(split(&home, true, true));
    assert!(split(&home, false, true));
    let got = observe(&home, &["machine", "split-plugin-evidence"], &Side::Native);
    assert_eq!(got.code, Some(1), "{got:?}");
    assert!(got.stdout.contains("skip  plugin remote-demo work.yaml"));
    assert!(got
        .stdout
        .contains("evidence sources work collect reads: 3 -> 3"));
    assert!(!got.stdout.contains("~/example"));
    assert!(!home.data.join("work/sources.yaml").exists());
}

/// Every case where Python could install, deploy, fail or count otherwise
/// refuses natively, and the console script prints Python's result.
#[test]
fn plugin_refresh_and_split_refuse_what_python_must_run() {
    strict(NOW);
    // An empty lock or a command fragment with no plugin: native refreshes
    // as Python does (#2088).
    let lock = prepare_setup(&Setup {
        id: "refresh-lock",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("plugins.lock.json", "{\"plugins\": {}}"),
        ],
    });
    assert!(assert_same(
        &lock,
        &["plugin", "refresh"],
        true,
        "plugin.refresh"
    ));
    assert!(!split(&lock, true, false));
    assert_refused_unwritten(
        &lock,
        &[
            "learn",
            "replay",
            "measure",
            "--repo",
            lock.home.to_str().unwrap(),
        ],
        "missing plugin folder",
    );
    let fragment = prepare_setup(&Setup {
        id: "refresh-fragment",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("agentbrew/Agentfile.yaml", "commands: []\n"),
        ],
    });
    assert!(assert_same(
        &fragment,
        &["plugin", "refresh"],
        true,
        "plugin.refresh"
    ));
    // Entry shapes Python fails on: a null list, a list of words, a list
    // at the top of the file.
    const NULL: &[(&str, &str)] = &[(".plaintext", ""), ("work/sources.yaml", "sources:\n")];
    const WORDS: &[(&str, &str)] = &[
        (".plaintext", ""),
        ("work/sources.yaml", "sources:\n- repo\n"),
    ];
    const TOP: &[(&str, &str)] = &[(".plaintext", ""), ("work/sources.yaml", "- kind: repo\n")];
    for (id, files) in [
        ("split-null", NULL),
        ("split-words", WORDS),
        ("split-top-list", TOP),
    ] {
        let home = prepare_setup(&Setup {
            id,
            cli: &[],
            files,
        });
        let args = ["machine", "split-plugin-evidence"];
        // Python crashes on these malformed shapes and leaves the files.
        let key = format!("crash/{id}");
        let python = oracle::answer(&key, oracle::start(&home, &args), || {
            let got = observe(&home, &args, &Side::Python);
            assert_eq!(got.code, Some(1), "{id}: {got:?}");
            assert!(got.stdout.is_empty(), "{id}: {got:?}");
            assert!(
                got.events.iter().any(|row| row.contains("cli.error")),
                "{id}"
            );
            json!(got.files)
        });
        // Rust reports a recovery error and preserves the same files.
        let rust = observe(&home, &args, &Side::Native);
        assert_eq!(rust.code, Some(2), "{id}: {rust:?}");
        assert!(rust.stdout.contains("check work/sources.yaml"), "{id}");
        assert!(
            rust.events.iter().any(|row| row.contains("oserror")),
            "{id}"
        );
        assert_eq!(json!(rust.files), python, "{id}");
    }
}

#[test]
fn plugin_refresh_and_split_redact_as_python() {
    strict(NOW);
    let terms = prepare_setup(&Setup {
        id: "split-terms",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("sensitive-terms.txt", "nothing\nsources\ninstalled\n"),
        ],
    });
    assert!(split(&terms, true, true));
    assert!(split(&terms, false, true));
    assert!(assert_same(
        &terms,
        &["plugin", "refresh"],
        true,
        "plugin.refresh"
    ));
    for args in [
        &["machine", "split-plugin-evidence"][..],
        &["plugin", "refresh"],
    ] {
        let native = observe(&terms, args, &Side::Native);
        assert!(native.stdout.contains("[REDACTED]"), "{}", native.stdout);
    }
}

/// Negative controls: two homes with different counts print different
/// lines, a dry run and a real run differ, and an unknown flag or an extra
/// argument is refused by the argument reader.
#[test]
fn split_plugin_evidence_negative_controls() {
    strict(NOW);
    let empty = prepare_setup(&Setup {
        id: "split-control-empty",
        cli: &[],
        files: &[(".plaintext", "")],
    });
    let full = prepare_setup(&Setup {
        id: "split-control-full",
        cli: &[],
        files: &[(".plaintext", ""), ("work/sources.yaml", SOURCES)],
    });
    let a = observe(&empty, &["machine", "split-plugin-evidence"], &Side::Native);
    let b = control(&full, &["machine", "split-plugin-evidence"]);
    assert_eq!(a.code, Some(0));
    assert_ne!(a.stdout, b.stdout);
    let dry = observe(
        &empty,
        &["machine", "split-plugin-evidence", "--dry-run"],
        &Side::Native,
    );
    assert_ne!(dry, a);
    let unknown = observe(
        &empty,
        &["machine", "split-plugin-evidence", "--force"],
        &Side::Native,
    );
    assert_eq!(unknown.code, Some(2));
    assert!(unknown.events.is_empty());
    let extra = observe(&empty, &["plugin", "refresh", "extra"], &Side::Native);
    assert_eq!(extra.code, Some(2));
    assert!(extra.events.is_empty());
}

// ---- "plugin.add" and "plugin.remove" ----

/// A synthetic plugin folder outside the data root (under the test HOME),
/// so both sides copy, hash and record the same source path.
const PLUGIN_SRC: &[(&str, &str)] = &[
    (".plaintext", ""),
    (
        concat!("../ho", "me/src/careerbrew-plugin.yaml"),
        "# synthetic plugin\nname: synth-plugin\nversion: 0.1.0\n",
    ),
    (
        concat!("../ho", "me/src/notes/readme.md"),
        "synthetic notes\n",
    ),
    (
        concat!("../ho", "me/src/notes/deep/more.txt"),
        "more synthetic text\n",
    ),
    (
        concat!("../ho", "me/src/notes-b"),
        "a file beside a folder\n",
    ),
    (concat!("../ho", "me/src/.hidden"), "dot file\n"),
];

fn src(home: &Home) -> String {
    format!("{}/src", home.home.display())
}

fn refresh_home() -> Home {
    strict(NOW);
    prepare_setup(&Setup {
        id: "refresh-local",
        cli: &[&["plugin", "add", "~/src", "--allow-exec"]],
        files: PLUGIN_SRC,
    })
}

#[test]
fn plugin_refresh_replaces_the_copy_and_keeps_first_install_and_permission() {
    use std::os::unix::fs::PermissionsExt;
    let mut home = refresh_home();
    let snap = home._dir.path().join("snap");
    let source = snap.join("home/src");
    let lock = snap.join("data/plugins.lock.json");
    let earlier = "2026-11-01T08:00:00+00:00";
    let original = std::fs::read_to_string(&lock).unwrap();
    assert!(original.contains(NOW));
    std::fs::write(lock, original.replace(NOW, earlier)).unwrap();
    std::fs::write(
        source.join("careerbrew-plugin.yaml"),
        "name: synth-plugin\nversion: 0.2.0\nsensitive_terms: terms.txt\npolicy:\n  agent_may_read_business: false\n",
    ).unwrap();
    std::fs::write(source.join("terms.txt"), "synth-plugin\n").unwrap();
    std::fs::remove_file(source.join(".hidden")).unwrap();
    std::fs::set_permissions(source.join("notes"), std::fs::Permissions::from_mode(0o750)).unwrap();
    // The source is outside the data folder: sign what changed.
    for name in ["careerbrew-plugin.yaml", "terms.txt"] {
        let text = std::fs::read_to_string(source.join(name)).unwrap();
        home.fixture.push_str(&text);
    }
    home.fixture.push_str("no .hidden, notes 0750");
    let args = ["plugin", "refresh"];
    assert!(assert_same(&home, &args, true, "plugin.refresh"));
    let result = observe(&home, &args, &Side::Native);
    assert_eq!(result.code, Some(0));
    assert!(!result.stdout.contains("synth-plugin"));
    assert!(!result.stdout.contains(&src(&home)));
    let installed = home.data.join("plugins/synth-plugin");
    assert!(!installed.join(".hidden").exists());
    assert_eq!(
        installed
            .join("notes")
            .metadata()
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o750
    );
    assert_eq!(
        installed.metadata().unwrap().permissions().mode() & 0o777,
        0o700
    );
    let lock: careerbrew_setup::serde_json::Value = careerbrew_setup::serde_json::from_slice(
        &std::fs::read(home.data.join("plugins.lock.json")).unwrap(),
    )
    .unwrap();
    let entry = &lock["plugins"]["synth-plugin"];
    assert_eq!(entry["first_installed_at"], earlier);
    assert_eq!(entry["installed_at"], NOW);
    assert_eq!(entry["exec_allowed"], true);
    assert_eq!(entry["version"], "0.2.0");
}

#[test]
fn plugin_refresh_keeps_a_sealed_lock_and_default_permissions() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "refresh-sealed",
        cli: &[&["plugin", "add", "~/src"]],
        files: &[(
            concat!("../ho", "me/src/careerbrew-plugin.yaml"),
            "name: synth-plugin\nversion: 0.1.0\n",
        )],
    });
    assert!(assert_same(
        &home,
        &["plugin", "refresh"],
        true,
        "plugin.refresh"
    ));
    let lock = std::fs::read(home.data.join("plugins.lock.json")).unwrap();
    assert!(lock.starts_with(b"gAAAAA") || lock.starts_with(b"CBV1\n"));
}

#[test]
fn plugin_refresh_refuses_before_writes() {
    // An edited installed copy is replaced; `step_plugin_init` compares it.
    for case in ["missing", "renamed", "commands", "link", "managed"] {
        let mut home = refresh_home();
        let snap = home._dir.path().join("snap");
        let source = snap.join("home/src");
        let manifest = source.join("careerbrew-plugin.yaml");
        match case {
            "missing" => std::fs::remove_dir_all(source).unwrap(),
            "renamed" => std::fs::write(manifest, "name: other\nversion: 1\n").unwrap(),
            "commands" => std::fs::write(
                manifest,
                "name: synth-plugin\nversion: 1\nprovides:\n  commands: commands/*.md\n",
            )
            .unwrap(),
            "link" => std::os::unix::fs::symlink("notes-b", source.join("link")).unwrap(),
            "managed" => {
                std::fs::create_dir_all(snap.join("data/agentbrew")).unwrap();
                std::fs::write(snap.join("data/agentbrew/Agentfile.yaml"), "commands: []\n")
                    .unwrap();
            }
            _ => unreachable!(),
        }
        // The case changes the source outside the data folder: sign it.
        let manifest = std::fs::read_to_string(snap.join("home/src/careerbrew-plugin.yaml"));
        home.fixture
            .push_str(&format!("{case}: {:?}", manifest.ok()));
        // A moved source, a link and a missing command get Python's line,
        // and a renamed manifest installs a second plugin.
        if matches!(case, "missing" | "link" | "commands" | "renamed") {
            assert!(assert_same(&home, &["plugin", "refresh"], true, case));
            continue;
        }
        let mut before = Vec::new();
        let baseline = snap.join("data");
        walk_with(&baseline, &baseline, &mut before, &home.aliases);
        before.sort();
        let result = observe(&home, &["plugin", "refresh"], &Side::Native);
        assert_eq!(result.code, Some(64), "{case}");
        assert!(
            result.stdout.is_empty() && result.events.is_empty(),
            "{case}"
        );
        assert_eq!(result.files, before, "{case}");
        assert!(!home.data.join("plugins/.staging").exists());
    }
}

#[test]
fn plugin_add_matches_python_on_a_first_install() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "plugin-add-first",
        cli: &[],
        files: PLUGIN_SRC,
    });
    let source = src(&home);
    assert!(assert_same(
        &home,
        &["plugin", "add", &source],
        true,
        "plugin.add"
    ));
    assert!(assert_same(
        &home,
        &["plugin", "add", &source, "--allow-exec"],
        true,
        "plugin.add"
    ));
    assert!(assert_same(
        &home,
        &["plugin", "add", "~/src"],
        true,
        "plugin.add"
    ));
}

#[test]
fn plugin_add_again_keeps_the_first_install_time() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "plugin-add-again",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                concat!("../ho", "me/src/careerbrew-plugin.yaml"),
                "name: synth-plugin\nversion: 0.2.0\n",
            ),
            (concat!("../ho", "me/src/notes/readme.md"), "new synthetic notes\n"),
            (
                "plugins/synth-plugin/careerbrew-plugin.yaml",
                "name: synth-plugin\nversion: 0.1.0\n",
            ),
            ("plugins/synth-plugin/old.md", "old synthetic notes\n"),
            (
                "plugins.lock.json",
                "{\n  \"plugins\": {\n    \"synth-plugin\": {\n      \"commands\": [],\n      \"exec_allowed\": true,\n      \"first_installed_at\": \"2026-11-01T08:00:00+00:00\",\n      \"installed_at\": \"2026-11-02T08:00:00+00:00\",\n      \"name\": \"synth-plugin\",\n      \"version\": \"0.1.0\"\n    }\n  }\n}",
            ),
        ],
    });
    let source = src(&home);
    assert!(assert_same(
        &home,
        &["plugin", "add", &source],
        true,
        "plugin.add"
    ));
}

#[test]
fn plugin_remove_matches_python_for_the_only_plugin() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "plugin-remove",
        cli: &[&["plugin", "add", "~/src"]],
        files: &[
            (".plaintext", ""),
            (
                concat!("../ho", "me/src/careerbrew-plugin.yaml"),
                "name: synth-plugin\nversion: 0.1.0\n",
            ),
            (
                concat!("../ho", "me/src/notes/readme.md"),
                "synthetic notes\n",
            ),
            ("out/derived.md", "derived\n"),
            ("cache/a/b.json", "{}\n"),
            ("jobs/strategy.json", "{}\n"),
            ("jobs/kept.yaml", "kept: true\n"),
        ],
    });
    assert!(assert_same(
        &home,
        &["plugin", "remove", "synth-plugin"],
        true,
        "plugin.remove"
    ));
}

#[test]
fn plugin_add_then_remove_then_add_matches_python() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "plugin-readd",
        cli: &[
            &["plugin", "add", "~/src"],
            &["plugin", "remove", "synth-plugin"],
        ],
        files: PLUGIN_SRC,
    });
    assert!(assert_same(
        &home,
        &["plugin", "add", "~/src"],
        true,
        "plugin.add"
    ));
    // Nothing is installed now: Python prints its error.
    assert!(assert_same(
        &home,
        &["plugin", "remove", "synth-plugin"],
        true,
        "plugin.remove"
    ));
}

#[test]
fn plugin_add_and_remove_refuse_what_python_must_run() {
    strict(NOW);
    // A sealed home: the lock would be a new ciphertext on every run.
    let sealed = prepare_setup(&Setup {
        id: "plugin-add-sealed",
        cli: &[],
        files: &[(
            concat!("../ho", "me/src/careerbrew-plugin.yaml"),
            "name: synth-plugin\nversion: 0.1.0\n",
        )],
    });
    // The narrow handler refuses a sealed home; `plugin_install` serves it
    // (its lock is ciphertext, compared by size).
    assert!(assert_same(
        &sealed,
        &["plugin", "add", "~/src"],
        true,
        "sealed"
    ));
    // A manifest beyond name and version: `plugin_install` serves it, and
    // it must match Python, as a refused name and a float version do.
    for (id, manifest, served) in [
        (
            "plugin-add-provides",
            "name: synth-plugin\nversion: 0.1.0\nprovides:\n  rules: rules\n",
            true,
        ),
        ("plugin-add-bad-name", "name: Synth\nversion: 0.1.0\n", true),
        (
            "plugin-add-float-version",
            "name: synth-plugin\nversion: 1.0\n",
            true,
        ),
    ] {
        let files: &'static [(&'static str, &'static str)] = Box::leak(Box::new([
            (".plaintext", ""),
            (concat!("../ho", "me/src/careerbrew-plugin.yaml"), manifest),
            (concat!("../ho", "me/src/rules/a.md"), "synthetic rule\n"),
        ]));
        let home = prepare_setup(&Setup {
            id,
            cli: &[],
            files,
        });
        assert_eq!(
            assert_same(&home, &["plugin", "add", "~/src"], served, id),
            served,
            "{id}"
        );
    }
    // No manifest, a relative path and a redaction input.
    let home = prepare_setup(&Setup {
        id: "plugin-add-no-manifest",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (concat!("../ho", "me/src/readme.md"), "synthetic\n"),
        ],
    });
    assert!(assert_same(
        &home,
        &["plugin", "add", "~/src"],
        true,
        "no manifest"
    ));
    let terms = prepare_setup(&Setup {
        id: "plugin-add-terms",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("sensitive-terms.txt", "synthetic-codename\n"),
            (
                concat!("../ho", "me/src/careerbrew-plugin.yaml"),
                "name: synth-plugin\nversion: 0.1.0\n",
            ),
        ],
    });
    // `plugin_install` redacts with the terms Python reads, so it serves
    // this case and must match Python.
    assert!(assert_same(
        &terms,
        &["plugin", "add", "~/src"],
        true,
        "terms"
    ));
    // Removing one of two plugins preserves the other entry.
    let two = prepare_setup(&Setup {
        id: "plugin-remove-two",
        cli: &[&["plugin", "add", "~/src"], &["plugin", "add", "~/other"]],
        files: &[
            (".plaintext", ""),
            (
                concat!("../ho", "me/src/careerbrew-plugin.yaml"),
                "name: synth-plugin\nversion: 0.1.0\n",
            ),
            (
                concat!("../ho", "me/other/careerbrew-plugin.yaml"),
                "name: synth-other\nversion: 0.2.0\n",
            ),
        ],
    });
    assert!(assert_same(
        &two,
        &["plugin", "remove", "synth-plugin"],
        true,
        "two plugins"
    ));
    assert!(assert_same(
        &two,
        &["plugin", "remove", "synth-missing"],
        true,
        "not installed"
    ));
    let one = prepare_setup(&Setup {
        id: "plugin-remove-purge",
        cli: &[&["plugin", "add", "~/src"]],
        files: PLUGIN_SRC,
    });
    assert!(assert_same(
        &one,
        &["plugin", "remove", "synth-plugin", "--purge-data"],
        true,
        "purge"
    ));
}

/// Negative controls: a refused add writes no file, and the
/// comparison sees the difference `--allow-exec` makes.
#[test]
fn plugin_add_negative_controls() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "plugin-add-control",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                concat!("../ho", "me/src/careerbrew-plugin.yaml"),
                "name: synth-plugin\nversion: 0.1.0\nextends: other\n",
            ),
        ],
    });
    assert!(assert_same(
        &home,
        &["plugin", "add", "~/src"],
        true,
        "missing base"
    ));
    let refused = observe(&home, &["plugin", "add", "~/src"], &Side::Native);
    assert_eq!(refused.code, Some(2));
    assert_eq!(refused.files, vec![file_line(".plaintext", b"")]);
    let plain = prepare_setup(&Setup {
        id: "plugin-add-control-exec",
        cli: &[],
        files: PLUGIN_SRC,
    });
    let without = observe(&plain, &["plugin", "add", "~/src"], &Side::Native);
    let with = control(&plain, &["plugin", "add", "~/src", "--allow-exec"]);
    assert_ne!(without.stdout, with.stdout);
    assert_ne!(without.files, with.files);
}

#[test]
fn route302_team_selection_and_unsigned_update() {
    strict(NOW);
    const LOCK: (&str, &str) = (
        "plugins.lock.json",
        r#"{"plugins":{"example-plugin":{"name":"example-plugin","version":"1"}}}"#,
    );
    const MANIFEST:(&str,&str)=("plugins/example-plugin/careerbrew-plugin.yaml","name: example-plugin\nversion: '1'\nteam_settings: teams.yaml\nsettings_defaults: {work_start: '08:00'}\n");
    const TEAMS: (&str, &str) = (
        "plugins/example-plugin/teams.yaml",
        "team-a: {work_start: '07:30'}\nteam-b: {target_level: staff}\nbad: {work_start: wrong}\n",
    );
    let plain = prepare_setup(&Setup {
        id: "team",
        cli: &[],
        files: &[
            LOCK,
            MANIFEST,
            TEAMS,
            (".plaintext", ""),
            (
                "settings.yaml",
                "work_start: '09:00'\nselected_team: team-a\n",
            ),
        ],
    });
    let sealed = prepare_setup(&Setup {
        id: "sealed-team",
        cli: &[],
        files: &[LOCK, MANIFEST, TEAMS],
    });
    let empty = prepare_setup(&Setup {
        id: "absent",
        cli: &[],
        files: &[],
    });
    for home in [&plain, &sealed] {
        for team in ["team-a", "team-b", "missing"] {
            assert_same(home, &["settings", "team", team], true, "settings.team");
        }
        assert!(!assert_same(
            home,
            &["settings", "team", "bad"],
            false,
            "invalid"
        ));
    }
    for home in [&plain, &sealed, &empty] {
        assert_same(
            home,
            &["plugin", "update", "example-plugin", "v2"],
            true,
            "plugin.update",
        );
    }
    let signed = prepare_setup(&Setup {
        id: "signed",
        cli: &[],
        files: &[
            (
                "plugins.lock.json",
                r#"{"plugins":{"example-plugin":{"name":"example-plugin","tag":"v1"}}}"#,
            ),
            MANIFEST,
            TEAMS,
        ],
    });
    assert_refused(
        &signed,
        &["plugin", "update", "example-plugin", "v2"],
        "requires signature verification",
    );
    let two = prepare_setup(&Setup {
        id: "ambiguous",
        cli: &[],
        files: &[
            (
                "plugins.lock.json",
                r#"{"plugins":{"example-plugin":{"name":"example-plugin"},"other":{"name":"other"}}}"#,
            ),
            MANIFEST,
            TEAMS,
            (
                "plugins/other/careerbrew-plugin.yaml",
                "name: other\nversion: '1'\nteam_settings: teams.yaml\n",
            ),
            ("plugins/other/teams.yaml", "team-a: {}\n"),
        ],
    });
    assert_same(&two, &["settings", "team", "team-a"], true, "ambiguous");
}

/// `init` and `machine set` read nothing from a plugin but its terms.
#[test]
fn init_and_machine_set_match_python_in_a_plugin_home() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "init-plugin",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "plugins.lock.json",
                r#"{"plugins":{"example-plugin":{"name":"example-plugin","version":"1"}}}"#,
            ),
            (
                "plugins/example-plugin/careerbrew-plugin.yaml",
                "name: example-plugin\nversion: '1'\nsensitive_terms: terms.txt\n",
            ),
            ("plugins/example-plugin/terms.txt", "created\npersonal\n"),
        ],
    });
    for (args, label) in [
        (&["init"][..], "init"),
        (&["machine", "set", "personal"], "machine.set"),
    ] {
        assert!(assert_same(&home, args, true, label));
        let native = observe(&home, args, &Side::Native);
        assert!(native.stdout.contains("[REDACTED]"), "{}", native.stdout);
    }
    assert_refused_unwritten(
        &home,
        &["machine", "split-plugin-evidence"],
        "no origin in lock",
    );
}

#[test]
fn a_damaged_receipt_store_is_left_intact() {
    strict("2026-11-20T09:00:00+00:00");
    let mut home = prepare_setup(&Setup {
        id: "approvals-recovery",
        cli: &[],
        files: &[(".plaintext", ""), ("approvals.json", "{broken\n")],
    });
    mark_test_owner(&home.data);
    with_env(&mut home, "CAREERBREW_TEST_OWNER", "1");
    for args in [
        &["approvals", "list"][..],
        &["approvals", "guidance"],
        &["approvals", "show", "sample"],
        &["approvals", "request", "Synthetic request"],
        &["approvals", "decide", "sample", "approved"],
    ] {
        let result = observe_current(&home, args, &Side::Native);
        assert_eq!(result.code, Some(2), "{args:?}");
        assert!(result.stdout.contains("check the receipt file"), "{args:?}");
        assert_eq!(
            fs::read_to_string(home.data.join("approvals.json")).unwrap(),
            "{broken\n"
        );
        assert!(!home.data.join(".approvals.json.lock").exists());
    }
}

#[test]
fn a_blocked_receipt_lock_cannot_create_a_receipt() {
    let home = prepare_setup(&Setup {
        id: "approvals-blocked-lock",
        cli: &[],
        files: &[(".plaintext", ""), ("approvals.json", "[]\n")],
    });
    fs::create_dir(home.data.join(".approvals.json.lock")).unwrap();
    let result = observe_current(
        &home,
        &["approvals", "request", "Synthetic request"],
        &Side::Native,
    );
    assert_eq!(result.code, Some(2));
    assert!(result.stdout.contains("check the receipt file"));
    assert_eq!(
        fs::read_to_string(home.data.join("approvals.json")).unwrap(),
        "[]\n"
    );
    assert!(home.data.join(".approvals.json.lock").is_dir());
}

#[test]
fn a_pairing_path_collision_does_not_replace_the_directory() {
    let home = prepare_setup(&Setup {
        id: "pair-path-collision",
        cli: &[],
        files: &[(".plaintext", "")],
    });
    let key_path = home.home.join(".config/careerbrew/pair.key");
    fs::create_dir_all(&key_path).unwrap();
    fs::write(key_path.join("keep"), "existing").unwrap();
    let result = observe_current(&home, &["pair", "init"], &Side::Native);
    assert_eq!(result.code, Some(2));
    assert!(result.stdout.contains("check that its location"));
    assert_eq!(
        fs::read_to_string(key_path.join("keep")).unwrap(),
        "existing"
    );
}

/// The signed fixture makes a new key and commit on each run. These are the
/// parts of its release that differ, each with its own placeholder, so a value
/// in the wrong field is seen. The longest of two nested values comes first.
type Masks = Vec<(String, &'static str)>;

fn release_masks(signed: &Home) -> Masks {
    let keys = |create| {
        careerbrew_vault::synthetic::key_for_data(
            &signed.data,
            std::path::Path::new(&signed.key),
            create,
        )
    };
    let store = careerbrew_vault::store::Store::new(&signed.data, true, &keys);
    let lock = store
        .read_text(&signed.data.join("plugins.lock.json"), None, false)
        .unwrap()
        .unwrap();
    let lock: serde_json::Value = serde_json::from_str(&lock).unwrap();
    let entry = &lock["plugins"]["demo"];
    let text = |name: &str| entry[name].as_str().unwrap().to_owned();
    let dir = signed._dir.path().canonicalize().unwrap();
    let oid = text("tag_oid");
    vec![
        (text("signer"), "<signer>"),
        (text("signer_fingerprint"), "<fingerprint>"),
        (oid.clone(), "<tag-oid>"),
        (oid[..12].to_owned(), "<short-oid>"),
        (dir.display().to_string(), "<release-dir>"),
        (signed._dir.path().display().to_string(), "<release-tmp>"),
    ]
}

fn masked(home: &Home, masks: &Masks, text: &str) -> String {
    let text = masks.iter().fold(text.to_owned(), |text, (value, label)| {
        text.replace(value, label)
    });
    [(&home.home, "<home>"), (&home.data, "<data>")]
        .iter()
        .fold(text, |text, (path, label)| {
            text.replace(&path.display().to_string(), label)
        })
}

/// Every data file under `root`, unsealed and masked, without the event log:
/// its rows carry times.
fn release_files(home: &Home, root: &std::path::Path, key: &str, masks: &Masks) -> Value {
    let mut files = oracle::snapshot(
        root,
        std::path::Path::new(key),
        |text| masked(home, masks, text),
        |_, text| text,
    );
    files.as_object_mut().unwrap().remove("logs/events.jsonl");
    files
}

/// The exit code, output, events and every data file, with the random parts of
/// the release and of the home replaced.
fn release_view(home: &Home, got: &Observed, masks: &Masks) -> Value {
    let events: Vec<_> = got
        .events
        .iter()
        .map(|row| masked(home, masks, row))
        .collect();
    let files = release_files(home, &home.data, &home.key, masks);
    json!([got.code, masked(home, masks, &got.stdout), events, files])
}

/// What a release case starts from: the saved data of `home` and the files of
/// the signed plugin source. A change to either makes the recording stale.
fn release_inputs(home: &Home, signed: &Home, masks: &Masks) -> Value {
    let snap = home._dir.path().join("snap");
    let live = home._dir.path().canonicalize().unwrap().join("live");
    let key = home
        .key
        .replace(&live.display().to_string(), &snap.display().to_string());
    let data = snap.join(home.data.file_name().unwrap());
    let source = signed._dir.path().join("plugin");
    let mut names: Vec<_> = fs::read_dir(&source)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.is_file())
        .collect();
    names.sort();
    let source: Vec<_> = names
        .iter()
        .map(|path| {
            json!([
                path.file_name().unwrap().to_str().unwrap(),
                masked(signed, masks, &fs::read_to_string(path).unwrap()),
            ])
        })
        .collect();
    json!([release_files(home, &data, &key, masks), source])
}

fn same_release(label: &str, home: &Home, signed: &Home, args: &[&str], masks: &Masks) {
    let run = |side: &Side| release_view(home, &observe(home, args, side), masks);
    let shown: Vec<_> = args.iter().map(|arg| masked(home, masks, arg)).collect();
    let key = format!("{}/{label}", oracle::next_case());
    let inputs = json!([label, shown, release_inputs(home, signed, masks)]);
    let want = oracle::answer(&key, inputs, || {
        let python = run(&Side::Python);
        assert_eq!(run(&Side::Console), python, "{key}: console");
        python
    });
    assert_eq!(run(&Side::Native), want, "{key}");
}

#[test]
fn signed_plugin_release_add_refresh_and_update_match_python() {
    strict(NOW);
    let mut signed = signed_home::snapshot(true);
    signed.path.push_str(":/usr/bin:/bin");
    let keys = |create| {
        careerbrew_vault::synthetic::key_for_data(
            &signed.data,
            std::path::Path::new(&signed.key),
            create,
        )
    };
    let store = careerbrew_vault::store::Store::new(&signed.data, true, &keys);
    let release = store
        .read_text(&signed.data.join("plugins.lock.json"), None, false)
        .unwrap()
        .unwrap();
    let release: serde_json::Value = serde_json::from_str(&release).unwrap();
    let entry = &release["plugins"]["demo"];
    let source = format!("{}@v1", entry["source"].as_str().unwrap());
    let signer = entry["signer"].as_str().unwrap();
    let mut fresh = prepare_setup(&Setup {
        id: "signed-release-add",
        cli: &[],
        files: &[(".plaintext", "")],
    });
    fresh.path.push_str(":/usr/bin:/bin");
    let masks = release_masks(&signed);
    same_release(
        "add",
        &fresh,
        &signed,
        &["plugin", "add", &source, "--signer", signer],
        &masks,
    );
    for args in [
        &["plugin", "refresh"][..],
        &["plugin", "update", "demo", "v1"],
        &["plugin", "update", "demo", "no-release"],
    ] {
        same_release("install", &signed, &signed, args, &masks);
    }
    // A Finder file makes the installed copy differ; the release replaces it.
    let copy = signed._dir.path().join("snap/records/plugins/demo");
    std::fs::write(copy.join(".DS_Store"), "synthetic finder file\n").unwrap();
    for args in [
        &["plugin", "refresh"][..],
        &["plugin", "update", "demo", "v1"],
    ] {
        same_release("edited copy", &signed, &signed, args, &masks);
    }
}

#[test]
fn signed_update_preserves_another_installed_plugin() {
    strict(NOW);
    let mut home = signed_home::snapshot(true);
    home.path.push_str(":/usr/bin:/bin");
    let source = home
        ._dir
        .path()
        .join("snap")
        .join("home")
        .join("other-source");
    fs::create_dir_all(&source).unwrap();
    fs::write(
        source.join("careerbrew-plugin.yaml"),
        "name: other-demo\nversion: '1'\n",
    )
    .unwrap();
    let source = home.home.join("other-source");
    let masks = release_masks(&home);
    let run = |side: &Side| {
        restore(&home);
        let args = ["plugin", "add", source.to_str().unwrap()];
        let add = oracle::setup_command(&home, &args).output().unwrap();
        assert!(add.status.success(), "{add:?}");
        let got = observe_current(&home, &["plugin", "update", "demo", "v1"], side);
        assert_eq!(got.code, Some(0), "{got:?}");
        assert!(home
            .data
            .join("plugins/other-demo/careerbrew-plugin.yaml")
            .is_file());
        release_view(&home, &got, &masks)
    };
    let inputs = json!([
        "update",
        "demo",
        "v1",
        "name: other-demo\nversion: '1'\n",
        release_inputs(&home, &home, &masks),
    ]);
    let want = oracle::answer("update/other-plugin", inputs, || run(&Side::Python));
    assert_eq!(run(&Side::Native), want);
}

#[test]
fn update_refuses_a_valid_signature_on_a_moved_installed_tag() {
    strict(NOW);
    let mut signed = signed_home::snapshot(true);
    signed.path.push_str(":/usr/bin:/bin");
    let repo = signed._dir.path().join("plugin");
    let git = |args: &[&str]| {
        let out = std::process::Command::new("/usr/bin/git")
            .current_dir(&repo)
            .env("HOME", signed._dir.path())
            .env("PATH", "/usr/bin:/bin")
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        out.stdout
    };
    let old = git(&["rev-parse", "v1^{commit}"]);
    git(&[
        "commit",
        "--allow-empty",
        "-qm",
        "test: move fixture release",
    ]);
    git(&["tag", "-fs", "v1", "-m", "moved synthetic release"]);
    git(&["verify-tag", "v1"]);
    assert_ne!(git(&["rev-parse", "v1^{commit}"]), old);
    restore(&signed);
    let lock = signed.data.join("plugins.lock.json");
    let before = std::fs::read(&lock).unwrap();
    let got = observe_current(&signed, &["plugin", "update", "demo", "v1"], &Side::Native);
    assert_eq!(got.code, Some(2));
    assert!(
        got.stdout.contains("installed release tag moved"),
        "{got:?}"
    );
    assert_eq!(std::fs::read(lock).unwrap(), before);
}

#[test]
fn damaged_setup_records_stop_before_changing_plugins_or_evidence() {
    strict(NOW);
    let broken_lock = prepare_setup(&Setup {
        id: "remove-damaged-lock",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("plugins.lock.json", "{broken\n"),
            (
                "plugins/demo/careerbrew-plugin.yaml",
                "name: demo\nversion: '1'\n",
            ),
        ],
    });
    assert_refused_unwritten(&broken_lock, &["plugin", "remove", "demo"], "damaged lock");
    assert_eq!(
        std::fs::read_to_string(broken_lock.data.join("plugins.lock.json")).unwrap(),
        "{broken\n"
    );
    assert!(broken_lock
        .data
        .join("plugins/demo/careerbrew-plugin.yaml")
        .is_file());

    let broken_sources = prepare_setup(&Setup {
        id: "split-damaged-sources",
        cli: &[],
        files: &[(".plaintext", ""), ("work/sources.yaml", "sources: [\n")],
    });
    let outcome = observe(
        &broken_sources,
        &["machine", "split-plugin-evidence"],
        &Side::Native,
    );
    assert_eq!(outcome.code, Some(2));
    assert!(outcome.stdout.contains("check work/sources.yaml"));
    assert_eq!(
        std::fs::read_to_string(broken_sources.data.join("work/sources.yaml")).unwrap(),
        "sources: [\n"
    );
    assert!(!broken_sources.data.join("work/connectors.yaml").exists());
}

#[test]
fn missing_installed_manifest_hands_removal_over_before_writing() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "remove-missing-manifest",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "plugins.lock.json",
                r#"{"plugins":{"demo":{"name":"demo","version":"1"}}}"#,
            ),
            ("plugins/demo/notes.txt", "synthetic\n"),
        ],
    });
    assert_refused_unwritten(&home, &["plugin", "remove", "demo"], "missing manifest");
}

#[test]
fn new_user_hands_over_an_unsupported_ladder_before_writing() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "new-user-malformed-ladder",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("profile.yaml", "name: Your Name\n"),
            ("plugins.lock.json", r#"{"plugins":{"demo":{"name":"demo","version":"1","origin":"plugin:demo"},"second":{"name":"second","version":"1","origin":"plugin:second"}}}"#),
            ("plugins/demo/careerbrew-plugin.yaml", "name: demo\nversion: '1'\n"),
            ("plugins/second/careerbrew-plugin.yaml", "name: second\nversion: '1'\n"),
            (
                "ladders/demo.yaml",
                "id: demo\nname: Demo\nlevels: [senior]\ncompetencies:\n- id: delivery\n  name: Delivery\n  signals: []\n  expect: {senior: synthetic}\n",
            ),
        ],
    });
    assert_refused_unwritten(
        &home,
        &[
            "machine",
            "new-user",
            "--email",
            "fixture@example.invalid",
            "--name",
            "Fixture",
            "--repos",
            "~",
        ],
        "non-native ladder",
    );
}

macro_rules! shared_plugin {
    ($provides:literal) => {
        &[
            (".plaintext", ""),
            (
                concat!("../ho", "me/shared/careerbrew-plugin.yaml"),
                concat!(
                    "name: shared\nversion: '1'\nprovides: {evidence_sources: ",
                    $provides,
                    "}\n"
                ),
            ),
            (concat!("../ho", "me/shared/evidence.yaml"), SOURCES),
        ]
    };
}

/// One local plugin whose source or installed copy changed after the install.
fn split_after(
    id: &'static str,
    files: &'static [(&'static str, &'static str)],
    change: fn(&std::path::Path, &std::path::Path),
) {
    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id,
        cli: &[&["plugin", "add", "~/shared"]],
        files,
    });
    let saved = home._dir.path().join("snap");
    let source = saved.join("home/shared");
    change(&source, &saved.join("data/plugins/shared"));
    // The source is outside the data folder: sign what the change left.
    let mut names: Vec<_> = std::fs::read_dir(&source)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    names.sort();
    for path in names {
        let text = std::fs::read_to_string(&path).unwrap();
        home.fixture.push_str(&text);
    }
    assert!(split(&home, true, true));
    assert!(split(&home, false, true));
}

#[test]
fn split_after_a_source_edit_matches_python() {
    split_after(
        "split-source-edit",
        shared_plugin!("evidence.yaml"),
        |source, _| {
            let text = format!("{SOURCES}- kind: gh\n  repo: example/second\n");
            std::fs::write(source.join("evidence.yaml"), text).unwrap();
        },
    );
}

#[test]
fn split_over_a_finder_file_matches_python() {
    split_after(
        "split-finder-file",
        shared_plugin!("evidence.yaml"),
        |_, copy| {
            std::fs::write(copy.join(".DS_Store"), "synthetic finder file\n").unwrap();
        },
    );
}

#[test]
fn split_counts_a_new_evidence_file_in_the_source_like_python() {
    split_after(
        "split-new-file",
        shared_plugin!("'evidence*.yaml'"),
        |source, _| {
            std::fs::write(source.join("evidence-extra.yaml"), SOURCES).unwrap();
        },
    );
}
