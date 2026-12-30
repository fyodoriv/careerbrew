//! Parity cases for the `unowned` native handlers (`src/steps/unowned.rs`):
//! each served route key runs in fresh synthetic homes on both sides, plus
//! cases the handler must refuse and one negative control.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
use oracle::assert_same;
use oracle::prepare_setup;

use common::{
    assert_parity_after_init_with, observe, observe_current, restore, strict, Home, Observed,
    Setup, Side,
};
use std::io::Write;
use std::path::Path;
use std::process::Command;

const NOW: &str = "2026-11-20T09:00:00";
const TERMS: (&str, &str) = ("sensitive-terms.txt", "zebrafruit\n");

fn assert_recorded_python(home: &Home, args: &[&str], native: &Observed) {
    let want = oracle::answer(&oracle::next_case(), oracle::start(home, args), || {
        oracle::result(&observe(home, args, &Side::Python))
    });
    assert_eq!(oracle::result(native), want, "{args:?}");
}

const REVIEW: (&str, &str) = (
    "out/reports/review-20261119-080000.json",
    "{\"run\": \"review\", \"title\": \"Review\", \"status\": \"ok\", \"at\": \"2026-11-19T08:00:00\", \"seq\": 1, \"headline\": \"\", \"counts\": {\"metrics\": 3, \"ratio\": 0.25}, \"done\": [{\"label\": \"Read the metrics\", \"evidence\": \"3 rows\"}, {\"label\": \"Wrote the dashboard\"}], \"blockers\": [], \"next\": [{\"label\": \"Open the page\", \"command\": \"careerbrew open --report latest\"}], \"commands\": []}\n",
);
const CHECKUP: (&str, &str) = (
    "out/reports/checkup-20261120-090000.json",
    "{\"id\": \"stale\", \"run\": \"checkup\", \"title\": \"Checkup caf\\u00e9\", \"status\": \"blocked\", \"at\": \"2026-11-20T09:00:00\", \"seq\": 2, \"headline\": \"health: 4/5\", \"counts\": {\"failed\": 1, \"minutes\": 1.5, \"neg\": -2}, \"done\": [{\"label\": \"Ran doctor\", \"evidence\": \"5 checks\"}], \"blockers\": [{\"label\": \"A check failed\", \"why\": \"the synthetic tool is missing\", \"command\": \"scripts/setup.sh\"}, {\"label\": \"Second blocker\", \"why\": \"no fix yet\", \"command\": \"\"}], \"next\": [{\"label\": \"Fix the tool\"}, {\"label\": \"Rerun\", \"command\": \"scripts/checkup.sh\"}], \"commands\": [\"scripts/doctor.sh\"]}\n",
);
const NOT_A_PAGE: (&str, &str) = ("out/reports/notes.json", "{\"run\": \"x\"}\n");

fn refuses(setup: &Setup, args: &[&str], label: &str) {
    let home = prepare_setup(setup);
    assert_same(&home, args, false, label);
}

#[test]
fn report_latest_matches_python() {
    strict(NOW);
    // Route key: "report.latest".
    let home = prepare_setup(&Setup {
        id: "latest",
        cli: &[],
        files: &[REVIEW, CHECKUP, NOT_A_PAGE],
    });
    assert_same(&home, &["report", "latest"], true, "report.latest newest");
    assert_same(
        &home,
        &["report", "latest", "--json"],
        true,
        "report.latest json",
    );
    assert_same(
        &home,
        &["report", "latest", "--run", "review"],
        true,
        "report.latest one run",
    );
    assert_same(
        &home,
        &["report", "latest", "--run", "review", "--json"],
        true,
        "report.latest one run json",
    );
    assert_same(
        &home,
        &["report", "latest", "--run", "start"],
        true,
        "report.latest missing run",
    );
    let empty = prepare_setup(&Setup {
        id: "latest-empty",
        cli: &[],
        files: &[],
    });
    assert_same(
        &empty,
        &["report", "latest"],
        true,
        "report.latest no pages",
    );
    assert_same(
        &empty,
        &["report", "latest", "--run", "review"],
        true,
        "report.latest no pages one run",
    );
    let tie = Setup {
        id: "latest-tie",
        cli: &[],
        files: &[
            REVIEW,
            (
                "out/reports/start-20261119-080000.json",
                "{\"run\": \"start\", \"status\": \"ok\", \"at\": \"2026-11-19T08:00:00\", \"seq\": 1, \"done\": [], \"blockers\": [], \"next\": []}\n",
            ),
        ],
    };
    refuses(&tie, &["report", "latest"], "report.latest sort tie");
    let odd = Setup {
        id: "latest-odd-number",
        cli: &[],
        files: &[(
            "out/reports/start-20261119-080000.json",
            "{\"run\": \"start\", \"status\": \"ok\", \"at\": \"x\", \"seq\": 1, \"n\": 1e5, \"done\": [], \"blockers\": [], \"next\": []}\n",
        )],
    };
    refuses(
        &odd,
        &["report", "latest", "--json"],
        "report.latest exponent",
    );
    let redacted = Setup {
        id: "latest-terms",
        cli: &[],
        files: &[REVIEW, ("profile.yaml", "sensitive: [metrics, review]\n")],
    };
    assert_same(
        &prepare_setup(&redacted),
        &["report", "latest"],
        true,
        "report.latest redaction input",
    );
}

#[test]
fn report_list_matches_python() {
    strict(NOW);
    // Route key: "report.list".
    let home = prepare_setup(&Setup {
        id: "list",
        cli: &[],
        files: &[REVIEW, CHECKUP, NOT_A_PAGE],
    });
    assert_same(&home, &["report", "list"], true, "report.list default");
    assert_same(
        &home,
        &["report", "list", "--top", "1"],
        true,
        "report.list top 1",
    );
    assert_same(
        &home,
        &["report", "list", "--top", "-1"],
        true,
        "report.list negative top",
    );
    assert_same(
        &home,
        &["report", "list", "--json"],
        true,
        "report.list json",
    );
    assert_same(
        &home,
        &["report", "list", "--json", "--top", "0"],
        true,
        "report.list json empty",
    );
    let empty = prepare_setup(&Setup {
        id: "list-empty",
        cli: &[],
        files: &[],
    });
    assert_same(&empty, &["report", "list"], true, "report.list no pages");
    let bad = Setup {
        id: "list-bad-seq",
        cli: &[],
        files: &[(
            "out/reports/start-20261119-080000.json",
            "{\"run\": \"start\", \"status\": \"ok\", \"seq\": \"3\", \"done\": [], \"blockers\": [], \"next\": []}\n",
        )],
    };
    refuses(&bad, &["report", "list"], "report.list text seq");
    let home = prepare_setup(&Setup {
        id: "list-abbrev",
        cli: &[],
        files: &[REVIEW],
    });
    assert_same(
        &home,
        &["report", "list", "--to", "1"],
        false,
        "report.list abbreviation",
    );
}

const NOTES: &[(&str, &str)] = &[
    ("notes.txt", "a synthetic note\nsecond line\n"),
    ("jobs/leads.md", "# Leads\n- synthetic co\n"),
    ("work/plan.md", "synthetic plan\n"),
];

#[test]
fn data_decrypt_matches_python() {
    strict(NOW);
    // Route key: "data.decrypt".
    let sealed = prepare_setup(&Setup {
        id: "decrypt",
        cli: &[&["data", "encrypt"]],
        files: NOTES,
    });
    assert_same(&sealed, &["data", "decrypt"], true, "data.decrypt no yes");
    assert_same(
        &sealed,
        &["data", "decrypt", "--yes"],
        true,
        "data.decrypt sealed",
    );
    let plain = prepare_setup(&Setup {
        id: "decrypt-plain",
        cli: &[&["data", "encrypt"], &["data", "decrypt", "--yes"]],
        files: NOTES,
    });
    assert_same(
        &plain,
        &["data", "decrypt", "--yes"],
        true,
        "data.decrypt plaintext",
    );
    let no_key = Setup {
        id: "decrypt-no-key",
        cli: &[],
        files: NOTES,
    };
    refuses(
        &no_key,
        &["data", "decrypt", "--yes"],
        "data.decrypt no key",
    );
    let redacted = Setup {
        id: "decrypt-terms",
        cli: &[],
        files: &[("sensitive-terms.txt", "plaintext\n")],
    };
    assert_same(
        &prepare_setup(&redacted),
        &["data", "decrypt"],
        true,
        "data.decrypt redaction input",
    );
}

#[test]
fn data_decrypt_preserves_appended_terms() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "decrypt-appended-terms",
        cli: &[&["data", "encrypt"]],
        files: &[TERMS],
    });
    let path = home.data.join(TERMS.0);
    let decrypt = |side| {
        restore(&home);
        std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap()
            .write_all(b"encryption\n")
            .unwrap();
        let result = observe_current(&home, &["data", "decrypt", "--yes"], &side);
        assert_eq!(result.code, Some(0));
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            format!("{}encryption\n", TERMS.1)
        );
        assert!(home.data.join(".plaintext").is_file());
        assert!(!result.stdout.contains("encryption"));
        result
    };

    let expected = oracle::answer(
        "appended-terms",
        oracle::start(&home, &["data", "decrypt", "--yes", "encryption"]),
        || {
            let python = decrypt(Side::Python);
            assert_eq!(decrypt(Side::Console), python);
            oracle::result(&python)
        },
    );
    assert_eq!(oracle::result(&decrypt(Side::Native)), expected);
}

#[test]
fn data_encrypt_matches_python() {
    strict(NOW);
    // Route key: "data.encrypt".
    let plain = prepare_setup(&Setup {
        id: "encrypt",
        cli: &[&["data", "encrypt"], &["data", "decrypt", "--yes"]],
        files: NOTES,
    });
    assert_same(&plain, &["data", "encrypt"], true, "data.encrypt plaintext");
    let sealed = prepare_setup(&Setup {
        id: "encrypt-again",
        cli: &[&["data", "encrypt"]],
        files: NOTES,
    });
    assert_same(
        &sealed,
        &["data", "encrypt"],
        true,
        "data.encrypt already on",
    );
    let protected = prepare_setup(&Setup {
        id: "encrypt-with-terms",
        cli: &[&["data", "encrypt"], &["data", "decrypt", "--yes"]],
        files: &[("sensitive-terms.txt", "encrypted\n")],
    });
    assert_same(&protected, &["data", "encrypt"], true, "encrypt with terms");
    let no_key = Setup {
        id: "encrypt-no-key",
        cli: &[],
        files: NOTES,
    };
    refuses(&no_key, &["data", "encrypt"], "data.encrypt no key yet");
    let bundle = Setup {
        id: "encrypt-bundle",
        // Python's own `data encrypt` refuses a folder that holds a bundle,
        // so this home has no setup command.
        cli: &[],
        files: &[
            ("notes.txt", "synthetic\n"),
            ("old.cbk", "synthetic bundle\n"),
        ],
    };
    refuses(&bundle, &["data", "encrypt"], "data.encrypt bundle");
    let token_like = Setup {
        id: "encrypt-token-like",
        cli: &[&["data", "encrypt"], &["data", "decrypt", "--yes"]],
        files: &[("notes.txt", "gAAAA synthetic\n")],
    };
    refuses(
        &token_like,
        &["data", "encrypt"],
        "data.encrypt token-like file",
    );
}

#[test]
fn bulk_encryption_skips_links() {
    strict(NOW);
    let h = prepare_setup(&Setup {
        id: "encrypt-with-note-link",
        cli: &[],
        files: &[(".plaintext", ""), ("notes.txt", "synthetic\n")],
    });
    common::restore(&h);
    let link = h.data.join("alias.txt");
    std::os::unix::fs::symlink("notes.txt", &link).unwrap();
    let done = common::observe_current(&h, &["data", "encrypt"], &common::Side::Native);
    assert_eq!(done.code, Some(0), "{done:?}");
    assert!(std::fs::read(h.data.join("notes.txt"))
        .unwrap()
        .starts_with(careerbrew_vault::MAGIC));
    let done = common::observe_current(&h, &["data", "decrypt", "--yes"], &common::Side::Native);
    assert_eq!(done.code, Some(0), "{done:?}");
    assert_eq!(
        std::fs::read_link(&link).unwrap(),
        std::path::Path::new("notes.txt")
    );
    assert_eq!(std::fs::read_to_string(link).unwrap(), "synthetic\n");
}

#[test]
fn data_show_applies_the_target_policy_to_path_aliases() {
    strict(NOW);
    let h = prepare_setup(&Setup {
        id: "show-path-aliases",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("notes.txt", "synthetic personal note\n"),
            ("work/Plan.yaml", "topic: synthetic business note\n"),
        ],
    });
    let saved = h._dir.path().join("snap");
    std::fs::write(saved.join("home/outside.txt"), "synthetic outside note\n").unwrap();
    std::os::unix::fs::symlink("work/Plan.yaml", saved.join("data/alias.yaml")).unwrap();
    std::os::unix::fs::symlink(
        std::path::Path::new("../home").join("outside.txt"),
        saved.join("data/outside.txt"),
    )
    .unwrap();
    let absolute = h.data.join("notes.txt");
    for (name, code) in [
        ("./notes.txt", 0),
        (absolute.to_str().unwrap(), 0),
        ("alias.yaml", 3),
        ("outside.txt", 1),
    ] {
        let args = ["data", "show", name];
        let got = observe(&h, &args, &Side::Native);
        assert_eq!(got.code, Some(code), "{got:?}");
        assert!(!got.stdout.contains("synthetic business note"));
        assert!(!got.stdout.contains("synthetic outside note"));
        assert_recorded_python(&h, &args, &got);
    }
}

#[test]
fn data_show_matches_python() {
    strict(NOW);
    // Route key: "data.show".
    let plain = prepare_setup(&Setup {
        id: "show",
        cli: &[],
        files: NOTES,
    });
    assert_same(
        &plain,
        &["data", "show", "notes.txt"],
        true,
        "data.show top file",
    );
    assert_same(
        &plain,
        &["data", "show", "jobs/leads.md"],
        true,
        "data.show jobs file",
    );
    assert_same(
        &plain,
        &["data", "show", "private/notes.txt"],
        true,
        "data.show private prefix",
    );
    assert_same(
        &plain,
        &["data", "show", "work/plan.md"],
        true,
        "data.show business hidden",
    );
    assert_same(
        &plain,
        &["data", "show", "missing.txt"],
        true,
        "data.show missing",
    );
    assert_same(&plain, &["data", "show", "work"], true, "data.show folder");
    let offers = prepare_setup(&Setup {
        id: "show-offers",
        cli: &[],
        files: &[("jobs/market.yaml", "pay: []\n")],
    });
    assert_same(
        &offers,
        &["data", "show", "jobs/market.yaml"],
        true,
        "data.show offers hidden",
    );
    refuses(
        &Setup {
            id: "show-offers-keys",
            cli: &[],
            files: &[(
                "jobs/market.yaml",
                "exampleco:\n  pay: 1\npay:\n  - id: a\n    examplefield: {low: 1}\n",
            )],
        },
        &["data", "show", "jobs/market.yaml", "--keys"],
        "data.show offers keys",
    );
    let sealed = prepare_setup(&Setup {
        id: "show-sealed",
        cli: &[&["data", "encrypt"]],
        files: NOTES,
    });
    assert_same(
        &sealed,
        &["data", "show", "notes.txt"],
        true,
        "data.show sealed",
    );
    assert_same(
        &sealed,
        &["data", "show", "work/plan.md"],
        true,
        "data.show sealed hidden",
    );
    refuses(
        &Setup {
            id: "show-keys",
            cli: &[],
            files: NOTES,
        },
        &["data", "show", "notes.txt", "--keys"],
        "data.show keys",
    );
    refuses(
        &Setup {
            id: "show-dots",
            cli: &[],
            files: NOTES,
        },
        &["data", "show", "jobs/../notes.txt"],
        "data.show dot dot",
    );
    let protected = prepare_setup(&Setup {
        id: "show-terms",
        cli: &[],
        files: &[("notes.txt", "zebrafruit here\n"), TERMS],
    });
    let args = &["data", "show", "notes.txt"];
    assert_same(&protected, args, true, "data.show redaction input");
    let shown = observe(&protected, args, &Side::Native);
    assert!(shown.stdout.contains("[REDACTED] here"));
}

/// Negative control: the comparison sees a real difference between homes.
#[test]
fn the_comparison_detects_a_planted_difference() {
    strict(NOW);
    let one = prepare_setup(&Setup {
        id: "control-one",
        cli: &[],
        files: &[REVIEW],
    });
    let two = prepare_setup(&Setup {
        id: "control-two",
        cli: &[],
        files: &[REVIEW, CHECKUP],
    });
    let native = observe(&one, &["report", "latest"], &Side::Native);
    let python = oracle::control(&two, &["report", "latest"]);
    assert_ne!(native, python);
    assert!(native.stdout.contains("Review: OK at"));
    assert!(python.stdout.contains("checkup: blocked at"));
}

// ---------- report.public ----------

const GATE_SCRIPT: &str =
    "#!/bin/sh\nstep docs true\nstep unit true\nif true; then step lint true\nfi\n";
const GATE_EVENTS: &str = concat!(
    "{\"event\": \"check.step\", \"name\": \"docs\", \"seconds\": 1.5, \"ok\": true, \"ts\": \"2026-11-19T10:00:00Z\"}\n",
    "{\"event\": \"check.step\", \"name\": \"unit\", \"seconds\": 30, \"ok\": false, \"ts\": \"2026-11-19T10:01:00Z\"}\n",
    "{\"event\": \"check.step\", \"name\": \"unit\", \"seconds\": 12.25, \"ok\": true, \"ts\": \"2026-11-20T08:00:00+01:00\"}\n",
    "{\"event\": \"check.step\", \"name\": \"docs\", \"seconds\": 2, \"ok\": true, \"ts\": \"2026-11-20T08:30:00\"}\n",
    "{\"event\": \"check.step\", \"name\": \"lint\", \"seconds\": 0, \"ok\": true, \"cached\": true, \"ts\": \"2026-11-20T08:31:00\"}\n",
    "{\"event\": \"check.step\", \"name\": \"lint\", \"seconds\": 0.1, \"ok\": false, \"ts\": \"2026-11-20T08:32:00.250000\"}\n",
    "{\"event\": \"check.step\", \"name\": \"mystery\", \"seconds\": 4, \"ok\": false, \"ts\": \"2026-11-20T08:33:00\"}\n",
    "{\"event\": \"check.step\", \"name\": \"docs\", \"seconds\": 3, \"ok\": true, \"ts\": \"2026-10-01T00:00:00Z\"}\n",
    "{\"event\": \"check.run\", \"ok\": true}\n",
    "\n",
);
const E2E: &str = "{\"results\": {\"us-01\": \"ok\", \"us-02\": \"fail\", \"us-03\": \"ok\"}}\n";
const REPO_CHECKUP: (&str, &str) = (
    "out/reports/repo-checkup-20261120-080000.json",
    "{\"run\": \"repo-checkup\", \"status\": \"blocked\", \"at\": \"2026-11-20T08:00:00\", \"seq\": 3, \"done\": [], \"blockers\": [{\"label\": \"x\", \"why\": \"y\"}], \"next\": [{\"id\": \"pr-12\", \"label\": \"a\"}, {\"id\": \"task-1\", \"label\": \"b\"}, {\"id\": \"pr-40\", \"label\": \"c\"}]}\n",
);

/// A synthetic checkout for `CAREERBREW_REPO_DIR`: the gate script and its
/// `.metrics` files, so no run reads the real repo's metrics.
fn synthetic_repo(dir: &Path, events: &str) {
    std::fs::create_dir_all(dir.join("scripts")).unwrap();
    std::fs::create_dir_all(dir.join(".metrics")).unwrap();
    std::fs::write(dir.join("scripts/check.sh"), GATE_SCRIPT).unwrap();
    std::fs::write(dir.join(".metrics/events.jsonl"), events).unwrap();
    std::fs::write(dir.join(".metrics/e2e-results.json"), E2E).unwrap();
}

/// One run with `CAREERBREW_REPO_DIR` set, plus every file in `extra`
/// (a folder outside the data root, reset with the home) and its content.
fn observe_repo(home: &Home, repo: &Path, args: &[&str], native: bool) -> Observed {
    let probe = || {
        let mut value = repo_run(home, repo, args, native);
        let replace = |s: &str| {
            s.replace(home._dir.path().to_str().unwrap(), "<root>")
                .replace(repo.to_str().unwrap(), "<repo>")
        };
        value.stdout = replace(&value.stdout);
        for file in &mut value.files {
            *file = replace(file);
        }
        value
    };
    if native {
        return probe();
    }
    let files = [
        "scripts/check.sh",
        ".metrics/events.jsonl",
        ".metrics/e2e-results.json",
    ]
    .map(|path| {
        let file = repo.join(path);
        file.try_exists()
            .unwrap()
            .then(|| std::fs::read(file).unwrap())
    });
    let saved = oracle::answer(
        &format!("public/{}", oracle::next_case()),
        serde_json::json!([oracle::start(home, args), files]),
        || oracle::result(&probe()),
    );
    oracle::observed(saved)
}

fn repo_run(home: &Home, repo: &Path, args: &[&str], native: bool) -> Observed {
    common::restore(home);
    let mut cmd = if native {
        let mut cmd = Command::new(common::BIN);
        cmd.args(args);
        common::base(&mut cmd, home);
        cmd
    } else {
        let mut cmd = common::python(home, args);
        cmd.env("CAREERBREW_NATIVE", "off");
        cmd
    };
    let output = cmd.env("CAREERBREW_REPO_DIR", repo).output().unwrap();
    let mut files = Vec::new();
    common::walk(&home.data, &home.data, &mut files);
    if let Ok(entries) = std::fs::read_dir(public_dir(home)) {
        for entry in entries {
            let path = entry.unwrap().path();
            let text = std::fs::read_to_string(&path).unwrap();
            files.push(format!("{}: {text}", path.display()));
        }
    }
    files.sort();
    let events = std::fs::read_to_string(home.data.join("logs/events.jsonl"))
        .unwrap_or_default()
        .lines()
        .map(common::normalize)
        .collect();
    Observed {
        code: output.status.code(),
        stdout: String::from_utf8(output.stdout).unwrap(),
        files,
        events,
    }
}

fn public_dir(home: &Home) -> std::path::PathBuf {
    home.home.parent().unwrap().join("public")
}

fn public_same(home: &Home, repo: &Path, args: &[&str], label: &str) {
    let want = observe_repo(home, repo, args, false);
    let got = observe_repo(home, repo, args, true);
    assert_ne!(got.code, Some(64), "{label}: {args:?} refused natively");
    assert_eq!(got, want, "{label}: {args:?}");
}

#[test]
fn public_export_checks_the_plugin_term_in_the_payload() {
    strict(NOW);
    let repo_dir = tempfile::tempdir().unwrap();
    let repo = repo_dir.path().join("checkout");
    synthetic_repo(&repo, GATE_EVENTS);
    let h = prepare_setup(&Setup {
        id: "public-plugin",
        cli: &[],
        files: &[
            REPO_CHECKUP,
            REVIEW,
            (
                "plugins.lock.json",
                r#"{"plugins":{"demo":{"name":"demo","version":"1","origin":"plugin:demo"}}}"#,
            ),
            (
                "plugins/demo/careerbrew-plugin.yaml",
                "name: demo\nversion: '1'\nsensitive_terms: terms.txt\n",
            ),
            // Every valid public payload has this key.
            ("plugins/demo/terms.txt", "summary\n"),
        ],
    });
    let dir = public_dir(&h);
    let args = ["report", "public", "--json", "--out", dir.to_str().unwrap()];
    let python = observe_repo(&h, &repo, &args, false);
    assert!(python.stdout.contains("nothing was written"));
    assert!(!dir.exists());
    assert_eq!(observe_repo(&h, &repo, &args, true), python);
    assert!(!dir.exists());
}

#[test]
fn report_public_matches_python() {
    strict(NOW);
    // Route key: "report.public".
    let empty = prepare_setup(&Setup {
        id: "public-days",
        cli: &[],
        files: &[],
    });
    // The window check refuses before any repo file is read.
    assert_same(
        &empty,
        &["report", "public", "--days", "0"],
        true,
        "report.public days 0",
    );
    assert_same(
        &empty,
        &["report", "public", "--days", "367", "--json"],
        true,
        "report.public days 367",
    );
    assert_same(
        &prepare_setup(&Setup {
            id: "public-terms",
            cli: &[],
            files: &[("sensitive-terms.txt", "refused\n")],
        }),
        &["report", "public", "--days", "0"],
        true,
        "report.public redaction input",
    );

    let repo_dir = tempfile::tempdir().unwrap();
    let repo = repo_dir.path().join("checkout");
    synthetic_repo(&repo, GATE_EVENTS);
    let home = prepare_setup(&Setup {
        id: "public",
        cli: &[],
        files: &[REPO_CHECKUP, REVIEW],
    });
    public_same(&home, &repo, &["report", "public"], "report.public text");
    public_same(
        &home,
        &repo,
        &["report", "public", "--json"],
        "report.public json",
    );
    public_same(
        &home,
        &repo,
        &["report", "public", "--days", "1"],
        "report.public one day",
    );
    let out = public_dir(&home);
    let out = out.to_str().unwrap();
    public_same(
        &home,
        &repo,
        &["report", "public", "--out", out],
        "report.public out",
    );
    public_same(
        &home,
        &repo,
        &["report", "public", "--json", "--days", "7", "--out", out],
        "report.public json out",
    );
    let protected = prepare_setup(&Setup {
        id: "public-with-terms",
        cli: &[],
        files: &[
            REPO_CHECKUP,
            REVIEW,
            ("profile.yaml", "sensitive: [summary, wrote, gate]\n"),
        ],
    });
    public_same(
        &protected,
        &repo,
        &[
            "report",
            "public",
            "--json",
            "--out",
            public_dir(&protected).to_str().unwrap(),
        ],
        "sensitive profile blocks the export before writing",
    );
    assert!(!public_dir(&protected).exists());
    let inside = home.data.join("exports");
    public_same(
        &home,
        &repo,
        &["report", "public", "--out", inside.to_str().unwrap()],
        "report.public out inside the data root",
    );
    let bare = prepare_setup(&Setup {
        id: "public-bare",
        cli: &[],
        files: &[],
    });
    let none = repo_dir.path().join("no-metrics");
    std::fs::create_dir_all(none.join("scripts")).unwrap();
    public_same(
        &bare,
        &none,
        &["report", "public"],
        "report.public no metrics",
    );

    // A torn event line is skipped, as the gate can be appending.
    let torn = repo_dir.path().join("torn");
    synthetic_repo(
        &torn,
        &format!("{GATE_EVENTS}{{\"event\": \"check.step\", \"name\": \"do"),
    );
    public_same(
        &home,
        &torn,
        &["report", "public"],
        "report.public torn line",
    );
    // `--out` spellings that `Path.resolve()` accepts.
    let dir = public_dir(&home);
    let dir = dir.to_str().unwrap();
    for out in [
        format!("{dir}/"),
        format!("{dir}/./"),
        format!("{dir}/new/.."),
        "~/../public".to_owned(),
    ] {
        public_same(
            &home,
            &repo,
            &["report", "public", "--out", &out],
            "report.public out spelling",
        );
    }
}

// ---------- data.set ----------

const PLAIN: (&str, &str) = (".plaintext", "");
const PROFILE: (&str, &str) = (
    "profile.yaml",
    "# synthetic profile\nname: \"Old Name\"\nemployer: field before  # current\nrole: engineer\nskills:\n- rust\n- python\n",
);
const PROFILE_NULL: (&str, &str) = ("profile.yaml", "name:\nrole: engineer\n");
const PROFILE_ANCHOR: (&str, &str) = ("profile.yaml", "name: &a Old\nrole: *a\n");
const PROFILE_TAB: (&str, &str) = ("profile.yaml", "name:\tOld\n");

#[test]
fn data_set_matches_python() {
    strict(NOW);
    // Route key: "data.set".
    let both = [
        "data",
        "set",
        "profile.yaml",
        "--employer",
        "field after",
        "--name",
        "Pat Example",
    ];
    let home = prepare_setup(&Setup {
        id: "set-profile",
        cli: &[],
        files: &[PLAIN, PROFILE],
    });
    assert_same(&home, &both, true, "data.set both fields");
    assert_same(
        &home,
        &["data", "set", "profile.yaml", "--name", "Pat O'Example"],
        true,
        "data.set name only",
    );
    assert_same(
        &home,
        &["data", "set", "other.yaml", "--name", "Pat"],
        true,
        "data.set other file",
    );
    assert_same(
        &home,
        &["data", "set", "profile.yaml"],
        true,
        "data.set no fields",
    );
    assert_same(
        &home,
        &["data", "set", "profile.yaml", "--name", ""],
        true,
        "data.set empty name",
    );
    let null = prepare_setup(&Setup {
        id: "set-null",
        cli: &[],
        files: &[PLAIN, PROFILE_NULL],
    });
    assert_same(&null, &both, true, "data.set null name, appended employer");
    let missing = prepare_setup(&Setup {
        id: "set-missing",
        cli: &[],
        files: &[PLAIN],
    });
    assert_same(&missing, &both, true, "data.set missing profile");

    let unicode = ["data", "set", "profile.yaml", "--name", "Caf\u{e9} Example"];
    refuses(
        &Setup {
            id: "set-unicode",
            cli: &[],
            files: &[PLAIN, PROFILE],
        },
        &unicode,
        "data.set non-ASCII value",
    );
    assert_same(
        &prepare_setup(&Setup {
            id: "set-encrypted",
            cli: &[],
            files: &[PROFILE],
        }),
        &both,
        true,
        "data.set encrypted folder",
    );
    refuses(
        &Setup {
            id: "set-anchor",
            cli: &[],
            files: &[PLAIN, PROFILE_ANCHOR],
        },
        &both,
        "data.set anchor",
    );
    refuses(
        &Setup {
            id: "set-tab",
            cli: &[],
            files: &[PLAIN, PROFILE_TAB],
        },
        &both,
        "data.set tab",
    );
}

#[test]
fn data_set_preserves_structured_profile_fields_and_unicode() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "set-structured-profile",
        cli: &[],
        files: &[
            PLAIN,
            ("profile.yaml", "# keep\nname: 'Café' # keep too\nlinks:\n  homepage: https://example.com\nskills: [Rust, Python]\n"),
        ],
    });
    let args = ["data", "set", "profile.yaml", "--name", "René Example"];
    let native = observe(&home, &args, &Side::Native);
    assert_eq!(native.code, Some(0));
    let saved = std::fs::read_to_string(home.data.join("profile.yaml")).unwrap();
    assert_eq!(saved, "# keep\nname: \"René Example\" # keep too\nlinks:\n  homepage: https://example.com\nskills: [Rust, Python]\n");
    assert_recorded_python(&home, &args, &native);
}

#[test]
fn data_set_replaces_a_field_in_a_single_line_flow_profile() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "set-flow-profile",
        cli: &[],
        files: &[
            PLAIN,
            (
                "profile.yaml",
                "{name: \"Past, Name\", skills: [Rust, Python]}\n",
            ),
        ],
    });
    let args = ["data", "set", "profile.yaml", "--name", "Future Name"];
    let got = observe(&home, &args, &Side::Native);
    assert_eq!(got.code, Some(0), "{got:?}");
    assert_eq!(
        std::fs::read_to_string(home.data.join("profile.yaml")).unwrap(),
        "{name: \"Future Name\", skills: [Rust, Python]}\n"
    );
    assert_recorded_python(&home, &args, &got);
}

#[test]
fn data_set_keeps_an_indented_profile_and_document_markers() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "set-indented-profile",
        cli: &[],
        files: &[
            PLAIN,
            (
                "profile.yaml",
                "---\n  name: Past Name # keep\n  skills: [Rust]\n...\n",
            ),
        ],
    });
    let args = ["data", "set", "profile.yaml", "--name", "Future Name"];
    let got = observe(&home, &args, &Side::Native);
    assert_eq!(got.code, Some(0), "{got:?}");
    assert_eq!(
        std::fs::read_to_string(home.data.join("profile.yaml")).unwrap(),
        "---\n  name: \"Future Name\" # keep\n  skills: [Rust]\n...\n"
    );
    assert_recorded_python(&home, &args, &got);
}

#[test]
fn data_set_updates_a_single_line_field_in_a_multiline_flow_profile() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "set-multiline-flow-profile",
        cli: &[],
        files: &[
            PLAIN,
            (
                "profile.yaml",
                "{\n  skills: [Rust, Python],\n  name: Past Name\n}\n",
            ),
        ],
    });
    let args = ["data", "set", "profile.yaml", "--name", "Future Name"];
    let got = observe(&home, &args, &Side::Native);
    assert_eq!(got.code, Some(0), "{got:?}");
    assert_eq!(
        std::fs::read_to_string(home.data.join("profile.yaml")).unwrap(),
        "{\n  skills: [Rust, Python],\n  name: \"Future Name\"\n}\n"
    );
    assert_recorded_python(&home, &args, &got);
}

#[test]
fn data_set_preserves_profile_crlf_line_endings() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "set-profile-crlf",
        cli: &[],
        files: &[
            PLAIN,
            (
                "profile.yaml",
                "name: Past Name # keep\r\nskills: [Rust]\r\n",
            ),
        ],
    });
    let args = ["data", "set", "profile.yaml", "--name", "Future Name"];
    let got = observe(&home, &args, &Side::Native);
    assert_eq!(got.code, Some(0), "{got:?}");
    assert_eq!(
        std::fs::read(home.data.join("profile.yaml")).unwrap(),
        b"name: \"Future Name\" # keep\r\nskills: [Rust]\r\n"
    );
    assert_recorded_python(&home, &args, &got);
}

// ---------- review ----------

const PAGES_OFF: (&str, &str) = ("settings.yaml", "run_pages: false\n");
const UTC_ZONE: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\nrun_pages: true\n");

#[test]
fn review_matches_python_in_a_folder_with_no_outcome_data() {
    strict(NOW);
    // Route key: "review".
    let fresh = prepare_setup(&Setup {
        id: "review-fresh",
        cli: &[],
        files: &[PLAIN],
    });
    assert_same(&fresh, &["review"], true, "review fresh, pages on");
    let off = prepare_setup(&Setup {
        id: "review-pages-off",
        cli: &[],
        files: &[PLAIN, PAGES_OFF],
    });
    assert_same(&off, &["review"], true, "review fresh, pages off");
    let zone = prepare_setup(&Setup {
        id: "review-utc",
        cli: &[],
        files: &[PLAIN, UTC_ZONE],
    });
    assert_same(&zone, &["review"], true, "review fresh, UTC zone");
    // A second run appends to the review log Python wrote.
    let again = prepare_setup(&Setup {
        id: "review-again",
        cli: &[&["review"]],
        files: &[PLAIN, PAGES_OFF],
    });
    assert_same(&again, &["review"], true, "review again, pages off");
    assert_same(
        &prepare_setup(&Setup {
            id: "review-terms",
            cli: &[],
            files: &[
                PLAIN,
                ("profile.yaml", "sensitive: [review, metric, measure]\n"),
            ],
        }),
        &["review"],
        true,
        "review redaction input",
    );
    // A pin to the minute once went to Python.
    let mut minute = prepare_setup(&Setup {
        id: "review-minute-pin",
        cli: &[],
        files: &[PLAIN],
    });
    common::with_env(&mut minute, "CAREERBREW_NOW", "2026-11-20T09:00");
    assert_same(
        &minute,
        &["review"],
        true,
        "review with a pin to the minute",
    );
}

const PROMO: (&str, &str) = (
    "metrics.jsonl",
    "{\"metric\": \"promo_coverage\", \"value\": 0.5, \"at\": \"2026-11-19T08:00:00+00:00\"}\n",
);

/// Intentional difference (#3188): one first answer is no retention data.
/// The record holds 1.0 and KEEP. Everything else is compared: the retention
/// line is left out of both outputs, the review row is mapped back, and the
/// dashboard, recorded as a hash of a page with that value, is left out.
fn same_but_retention(home: &Home, args: &[&str], label: &str) {
    if oracle::recording() {
        assert_same(home, args, true, label);
        return;
    }
    let mut case = oracle::replay_case(home, args, label);
    let mut native = observe(home, args, &Side::Native);
    assert!(
        native.stdout.contains("no-data  Retention [retention]"),
        "{native:?}"
    );
    let without = |text: &str| -> String {
        let lines = text.split_inclusive('\n');
        lines.filter(|line| !line.contains(" Retention ")).collect()
    };
    native.stdout = without(&native.stdout);
    let recorded = without(case["python"]["stdout"].as_str().unwrap());
    case["python"]["stdout"] = recorded.into();
    let page = |row: &str| row.starts_with("out/dashboard.html ");
    assert!(native.files.iter().any(|row| page(row)), "{native:?}");
    native.files.retain(|row| !page(row));
    let files = case["python"]["files"].as_array_mut().unwrap();
    files.retain(|row| !page(row.as_str().unwrap()));
    let row = std::fs::read_to_string(home.data.join("review.jsonl")).unwrap();
    let row = row
        .replace("\"retention\": null", "\"retention\": 1.0")
        .replace("\"retention\": \"no-data\"", "\"retention\": \"KEEP\"");
    let review = native
        .files
        .iter_mut()
        .find(|row| row.starts_with("review.jsonl "));
    *review.unwrap() = common::file_line("review.jsonl", row.as_bytes());
    oracle::compare(&case, &native, true, label);
}

/// A question answered again shows what stayed: here one of two repeats was
/// rated "again".
#[test]
fn review_counts_the_repeated_answers() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "review-repeated",
        cli: &[],
        files: &[
            PLAIN,
            PAGES_OFF,
            (
                "tutor/attempts.jsonl",
                concat!(
                    "{\"item\": \"arrays-two-pointers-1\", \"score\": 0.8, \"rating\": \"good\", \"at\": \"2026-11-10T10:00:00+00:00\"}\n",
                    "{\"item\": \"arrays-two-pointers-1\", \"score\": 0.8, \"rating\": \"good\", \"at\": \"2026-11-12T10:00:00+00:00\"}\n",
                    "{\"item\": \"arrays-two-pointers-1\", \"score\": 0.2, \"rating\": \"again\", \"at\": \"2026-11-14T10:00:00+00:00\"}\n",
                ),
            ),
        ],
    });
    let got = observe(&home, &["review"], &Side::Native);
    assert_eq!(got.code, Some(0), "{got:?}");
    let line = got
        .stdout
        .lines()
        .find(|line| line.split_whitespace().nth(1) == Some("Retention"))
        .unwrap_or_else(|| panic!("missing Retention row: {}", got.stdout));
    assert!(line.starts_with("PIVOT"), "{got:?}");
    assert!(line.contains(" 0.5 "), "{got:?}");
}

/// Each command `next_step` can suggest runs without a usage error. `open`
/// would start the web app, so its words are only parsed.
#[test]
fn every_next_step_command_runs() {
    strict(NOW);
    let source = include_str!("../src/steps/unowned.rs");
    let table = source.split_once("fn next_step").unwrap().1;
    let table = table.split_once("\n}\n").unwrap().0;
    let commands: Vec<&str> = table
        .split('"')
        .filter(|word| word.starts_with("careerbrew "))
        .collect();
    assert!(commands.len() >= 6, "{commands:?}");
    for command in commands {
        let args: Vec<&str> = command.split(' ').skip(1).collect();
        if args[0] == "open" {
            assert_eq!(args, ["open", "--view", "week"]);
            continue;
        }
        let home = prepare_setup(&Setup {
            id: "review-next-step",
            cli: &[],
            files: &[PLAIN],
        });
        let got = observe(&home, &args, &Side::Native);
        assert!(!matches!(got.code, Some(2 | 64)), "{command}: {got:?}");
    }
}

/// Homes and flags that once went to Python, compared with it (#1838).
#[test]
fn review_answers_what_went_to_python() {
    strict(NOW);
    let fresh: &[(&str, &str)] = &[PLAIN];
    let cases: [(Setup, &[&str], &str); 5] = [
        (
            Setup {
                id: "review-html",
                cli: &[],
                files: fresh,
            },
            &["review", "--html"],
            "review --html",
        ),
        (
            Setup {
                id: "review-data",
                cli: &[],
                files: &[PLAIN, PROMO],
            },
            &["review"],
            "review with outcome data",
        ),
        (
            Setup {
                id: "review-data-html",
                cli: &[],
                files: &[
                    PLAIN,
                    PROMO,
                    PAGES_OFF,
                    (
                        "tutor/attempts.jsonl",
                        "{\"item\": \"arrays-two-pointers-1\", \"score\": 0.8, \"rating\": \"good\", \"at\": \"2026-11-10T10:00:00+00:00\"}\n",
                    ),
                    (
                        "tutor/readiness.jsonl",
                        "{\"readiness\": 0.25, \"at\": \"2026-11-10T10:00:00+00:00\"}\n",
                    ),
                ],
            },
            &["review", "--html"],
            "review --html with outcome data",
        ),
        (
            Setup {
                id: "review-pages",
                cli: &[&["review"]],
                files: fresh,
            },
            &["review"],
            "review with earlier pages",
        ),
        (
            Setup {
                id: "review-goals",
                cli: &[],
                files: &[
                    PLAIN,
                    PROMO,
                    ("goals.yaml", "metrics:\n  promo_coverage:\n    success: 0.9\n"),
                ],
            },
            &["review"],
            "review own goals",
        ),
    ];
    for (setup, args, label) in cases {
        if label == "review --html with outcome data" {
            same_but_retention(&prepare_setup(&setup), args, label);
            continue;
        }
        assert_same(&prepare_setup(&setup), args, true, label);
    }
    assert_same(
        &prepare_setup(&Setup {
            id: "review-encrypted",
            cli: &[],
            files: &[("settings.yaml", "run_pages: false\n")],
        }),
        &["review"],
        true,
        "review encrypted folder",
    );
}

#[test]
fn review_refuses_a_damaged_setting() {
    strict(NOW);
    let setting = prepare_setup(&Setup {
        id: "review-setting-files",
        cli: &[],
        files: &[PLAIN, ("settings.yaml", "run_pages: 1\n")],
    });
    let native = observe(&setting, &["review"], &Side::Native);
    assert_eq!(native.code, Some(1), "{}", native.stdout);
    assert!(
        native
            .stdout
            .starts_with("error: The review cannot be built"),
        "{}",
        native.stdout
    );
    assert!(!setting.data.join("review.jsonl").exists());
}

/// Negative control: a review in a home with outcome data differs from the
/// fresh run the native handler serves.
#[test]
fn review_comparison_detects_outcome_data() {
    strict(NOW);
    let fresh = prepare_setup(&Setup {
        id: "review-control-fresh",
        cli: &[],
        files: &[PLAIN, PAGES_OFF],
    });
    let data = prepare_setup(&Setup {
        id: "review-control-data",
        cli: &[],
        files: &[
            PLAIN,
            PAGES_OFF,
            (
                "metrics.jsonl",
                "{\"metric\": \"promo_coverage\", \"value\": 0.5, \"at\": \"2026-11-19T08:00:00+00:00\"}\n",
            ),
        ],
    });
    let native = observe(&fresh, &["review"], &Side::Native);
    let python = oracle::control(&data, &["review"]);
    assert_ne!(native, python);
    assert!(native.stdout.lines().any(|line| line
        .starts_with("no-data  Promo coverage [promo_coverage]")
        && line.contains(" None ")));
    assert!(
        python.stdout.contains("promo_coverage           0.5"),
        "{}",
        python.stdout
    );
}

#[test]
fn review_matches_python_in_an_initialized_home() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "review-init",
        cli: &[&["init"]],
        files: &[PLAIN],
    });
    assert!(assert_same(&home, &["review"], true, "review after init"));
    let all: &[&[&str]] = &[&["review"]];
    assert_parity_after_init_with(
        prepare_setup,
        assert_same,
        ["review-terms", "review-sealed"],
        all,
        all,
    );
}

/// `review` ignores the settings keys that Python ignores.
#[test]
fn review_serves_a_setting_it_does_not_read() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "review-ignored-setting",
        cli: &[],
        files: &[PLAIN, ("settings.yaml", "work_start: '09:00'\n")],
    });
    assert!(assert_same(&home, &["review"], true, "ignored setting"));
}

#[test]
fn wrong_data_key_stops_encryption_changes() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "unreadable-data-recovery",
        cli: &[],
        files: &[(".plaintext", ""), ("notes.txt", "keep this record\n")],
    });
    let path = home.data.join("sealed.txt");
    let sealed = careerbrew_vault::seal(
        "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=",
        b"synthetic record",
    )
    .unwrap();
    let run = |args: &[&str], side: &Side| {
        restore(&home);
        std::fs::write(&path, &sealed).unwrap();
        let mut before = Vec::new();
        common::walk(&home.data, &home.data, &mut before);
        before.sort();
        let result = observe_current(&home, args, side);
        assert_eq!(result.code, Some(2), "{args:?}");
        assert_eq!(result.files, before, "{args:?}");
        assert_eq!(std::fs::read(&path).unwrap(), sealed);
        assert_eq!(
            std::fs::read_to_string(home.data.join("notes.txt")).unwrap(),
            "keep this record\n"
        );
        assert_eq!(std::fs::read(home.data.join(".plaintext")).unwrap(), b"");
        assert!(!Path::new(&home.key).exists());
        result
    };
    let encrypted = run(&["data", "encrypt"], &Side::Native);
    assert!(encrypted.stdout.contains("restore the data key"));

    let args = ["data", "decrypt", "--yes"];
    let decrypted = run(&args, &Side::Native);
    assert!(decrypted
        .stdout
        .contains("is missing but data files are encrypted"));
    // The key is missing and the sealed marker is planted after each restore.
    let want = oracle::answer(
        "decrypt-mixed-missing-key",
        serde_json::json!([oracle::start(&home, &args), "sealed", sealed.len()]),
        || {
            let python = run(&args, &Side::Python);
            serde_json::json!([python.code, python.stdout])
        },
    );
    assert_eq!(serde_json::json!([decrypted.code, decrypted.stdout]), want);
}
