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
