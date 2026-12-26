//! scripts/native-suites.sh (docs/ci.md, "Run only some suites"): synthetic suites and changes.
use std::{fs, path::Path, process::Command};

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap()
}

fn git(repo: &Path, args: &[&str]) {
    let out = Command::new("git")
        .current_dir(repo)
        .args([
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@localhost",
            "-c",
            "commit.gpgSign=false",
            "-c",
            "core.hooksPath=/dev/null",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
}

fn write(repo: &Path, path: &str, body: &str) {
    let path = repo.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, body).unwrap();
}

fn repo() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path();
    git(repo, &["init", "-q"]);
    let script = fs::read_to_string(root().join("scripts/native-suites.sh")).unwrap();
    write(repo, "scripts/native-suites.sh", &script);
    for (path, body) in [
        ("crates/cbcli/tests/parity.rs", "// docs/read.md\n"),
        ("crates/cbcli/tests/step_demo.rs", "mod oracle;\n"),
        ("crates/cbcli/tests/step_demo_extra.rs", "mod oracle;\n"),
        ("crates/cbcli/tests/step_plain.rs", "mod common;\n"),
        ("crates/cbcli/src/steps/demo.rs", "\n"),
        ("crates/cbcli/src/steps/tested.rs", "#[cfg(test)]\n"),
        ("crates/cbcli/src/steps/alone.rs", "\n"),
        ("crates/cbcli/src/steps/lent.rs", "\n"),
        ("crates/cbcli/src/steps/listed.rs", "\n"),
        ("crates/cbcli/tests/step_lent.rs", "mod oracle;\n"),
        ("crates/cbcli/tests/step_listed.rs", "mod oracle;\n"),
        (
            "crates/cbcli/src/user.rs",
            "use super::{\n    listed, Ctx};\nfn f() { lent::g() }\n// demo::g\n",
        ),
    ] {
        write(repo, path, body);
    }
    git(repo, &["add", "."]);
    git(repo, &["commit", "-qm", "base"]);
    git(repo, &["branch", "base"]);
    dir
}

fn script(repo: &Path, args: &[&str]) -> (Option<i32>, String, String) {
    let out = Command::new("bash")
        .arg("scripts/native-suites.sh")
        .args(args)
        .current_dir(repo)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .output()
        .unwrap();
    (
        out.status.code(),
        String::from_utf8(out.stdout).unwrap().trim().to_owned(),
        String::from_utf8(out.stderr).unwrap(),
    )
}

#[test]
fn a_wrong_name_fails_with_near_names_and_no_name_never_passes() {
    let repo = repo();
    let repo = repo.path();
    assert_eq!(script(repo, &["check", "step_demo parity"]).0, Some(0));
    for args in [
        &["check"][..],
        &["check", "  "],
        &["check", "parity\nparity"],
    ] {
        assert_eq!(script(repo, args).0, Some(2), "{args:?}");
    }
    let (code, _, error) = script(repo, &["check", "parity step_dmeo"]);
    assert_eq!(code, Some(2));
    assert!(
        error.starts_with("No test program 'step_dmeo'") && error.contains(": step_demo "),
        "{error}"
    );
    for name in ["../parity", "step_demo.rs", "*"] {
        assert_eq!(script(repo, &["check", name]).0, Some(2), "{name}");
    }
}

#[test]
fn replay_gets_only_the_named_suites_with_recorded_answers() {
    let repo = repo();
    let repo = repo.path();
    assert_eq!(
        script(repo, &["replay", "step_plain step_demo parity"]).1,
        "step_demo"
    );
    assert_eq!(
        script(repo, &["replay", "parity"]),
        (Some(0), String::new(), String::new())
    );
}

#[test]
fn source_changes_add_the_suites_that_read_the_tree_also_from_a_subfolder() {
    let repo = repo();
    let repo = repo.path();
    for name in ["repository_contracts", "step_one_reader"] {
        write(repo, &format!("crates/cbcli/tests/{name}.rs"), "");
    }
    git(repo, &["add", "."]);
    git(repo, &["commit", "-qm", "tree suites"]);
    git(repo, &["branch", "-f", "base"]);
    write(repo, "xtask/src/lib.rs", "\n");
    assert_eq!(
        script(repo, &["changed", "base"]).1,
        "repository_contracts step_one_reader"
    );
    write(repo, "crates/cbcli/src/steps/demo.rs", "// changed\n");
    let out = Command::new("bash")
        .args(["../../scripts/native-suites.sh", "changed", "base"])
        .current_dir(repo.join("crates/cbcli"))
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        "repository_contracts step_demo step_demo_extra step_one_reader"
    );
}

#[test]
fn changed_files_name_their_suites_and_shared_code_names_all() {
    for (paths, expected) in [
        (&[][..], "none"),
        (&["crates/cbcli/tests/parity.rs"], "parity"),
        (
            &["crates/cbcli/tests/common/oracle/step_demo.json"],
            "step_demo",
        ),
        (
            &["crates/cbcli/src/steps/demo.rs"],
            "step_demo step_demo_extra",
        ),
        (
            &[
                "docs/other.md",
                "xtask/src/lib.rs",
                ".github/workflows/x.yml",
            ],
            "none",
        ),
        (&["docs/read.md"], "all"),
        (&["crates/cbcli/src/steps/tested.rs"], "all"),
        (&["crates/cbcli/src/steps/alone.rs"], "all"),
        (&["crates/cbcli/src/steps/lent.rs"], "all"),
        (&["crates/cbcli/src/steps/listed.rs"], "all"),
        (&["xtask/src/other.rs"], "none"),
        (&[".gitignore", "tests/unit/test_x.py"], "none"),
        (&["crates/cbcli/tests/common/oracle.rs"], "all"),
        (
            &["crates/day/src/lib.rs", "crates/cbcli/tests/parity.rs"],
            "all",
        ),
    ] {
        for commit in [false, true] {
            let repo = repo();
            let repo = repo.path();
            for path in paths {
                let old = fs::read_to_string(repo.join(path)).unwrap_or_default();
                write(repo, path, &format!("{old}// changed\n"));
            }
            if commit && !paths.is_empty() {
                git(repo, &["add", "."]);
                git(repo, &["commit", "-qm", "change"]);
            }
            let (code, out, error) = script(repo, &["changed", "base"]);
            assert_eq!(
                (code, out.as_str()),
                (Some(0), expected),
                "{paths:?} {error}"
            );
        }
    }
}

fn pr_line(repo: &Path, body: &str) -> (Option<i32>, String, String) {
    let out = Command::new("bash")
        .args(["scripts/native-suites.sh", "pr-line"])
        .current_dir(repo)
        .env("PR_BODY", body)
        .output()
        .unwrap();
    (
        out.status.code(),
        String::from_utf8(out.stdout).unwrap().trim().to_owned(),
        String::from_utf8(out.stderr).unwrap(),
    )
}

#[test]
fn the_pull_request_line_names_up_to_five_suites_and_no_line_names_none() {
    let repo = repo();
    let repo = repo.path();
    for body in ["", "## Summary\n\nRun no Suites: here.", "  Suites: parity"] {
        assert_eq!(pr_line(repo, body), (Some(0), String::new(), String::new()));
    }
    // A text written on the web has CRLF lines.
    let (status, names, _) = pr_line(repo, "## Summary é\r\nSuites: step_demo  parity\r\nmore");
    assert_eq!((status, names.as_str()), (Some(0), "step_demo parity"));
}

#[test]
fn five_names_pass_and_recorded_lists_the_suites_with_answers() {
    let repo = repo();
    let repo = repo.path();
    let five = "parity step_demo step_demo_extra step_plain step_lent";
    let (status, names, _) = pr_line(repo, &format!("Suites: {five}"));
    assert_eq!((status, names.as_str()), (Some(0), five));
    let (status, names, _) = script(repo, &["recorded"]);
    assert_eq!(status, Some(0));
    assert_eq!(
        names.lines().collect::<Vec<_>>(),
        ["step_demo", "step_demo_extra", "step_lent", "step_listed"]
    );
}

#[test]
fn a_bad_pull_request_line_fails_and_runs_nothing_from_the_text() {
    let repo = repo();
    let repo = repo.path();
    for (body, reason) in [
        ("Suites:", "Name at least one suite"),
        ("Suites: parity nope", "No test program 'nope'"),
        ("Suites: $(touch${IFS}ran)", "No test program"),
        ("Suites: parity; touch ran", "No test program"),
        ("Suites: ../parity", "No test program '../parity'"),
        (
            "Suites: parity\nSuites: parity",
            "Keep one \"Suites:\" line",
        ),
        (
            "Suites: parity parity parity parity parity parity",
            "Name at most five suites",
        ),
    ] {
        let (status, names, error) = pr_line(repo, body);
        assert_eq!((status, names.as_str()), (Some(2), ""), "{body}");
        assert!(error.contains(reason), "{body}: {error}");
    }
    assert!(!repo.join("ran").exists());
}
