use std::{fs, process::Command};

const OLD: &str = concat!("docs/", "plans/old.md");
const NEW: &str = concat!("docs/", "plans/2027-01-01-x.md");
const PASS: &str = "check-release-additions: 0 new files excluded from the public release.";

fn check(change: &str, code: i32, sentence: &str) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let git = |args: &[&str]| {
        let out = Command::new("git")
            .current_dir(root)
            .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
    };
    let write = |path: &str, content: &str| {
        let file = root.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, content).unwrap();
        git(&["add", "--", path]);
    };
    git(&["init", "-q", "-b", "topic"]);
    write(
        "config/public-release-exclude.txt",
        include_str!("../../config/public-release-exclude.txt"),
    );
    write(OLD, "old");
    write("move.md", "move");
    git(&["commit", "-qm", "base"]);
    if change != "missing" {
        git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    }
    match change {
        "delete" => git(&["rm", OLD]),
        "move" => git(&["mv", "move.md", NEW]),
        "missing" => write("x.md", "new"),
        path => write(path, "new"),
    }
    git(&["commit", "-qm", "change"]);
    let out = Command::new(env!("CARGO_BIN_EXE_careerbrew-xtask"))
        .current_dir(root)
        .arg("check-release-additions")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(code), "{out:?}");
    let message = if code == 0 { out.stdout } else { out.stderr };
    assert_eq!(String::from_utf8(message).unwrap().trim(), sentence);
}

#[test]
fn excluded_additions_and_moves_fail() {
    for change in [NEW, "move"] {
        check(
            change,
            1,
            concat!(
                "check-release-additions: the public release leaves out docs/",
                "plans/2027-01-01-x.md. Put a proof or plan in docs/proof/."
            ),
        );
    }
    check(
        concat!("docs/", "learnings/x.md"),
        1,
        concat!(
            "check-release-additions: the public release leaves out docs/",
            "learnings/x.md. Put a proof or plan in docs/proof/."
        ),
    );
}

#[test]
fn kept_files_and_old_paths_pass() {
    for change in [
        "docs/proof/x.md",
        "docs/plans/rust-inventory.d/x.csv",
        OLD,
        "delete",
    ] {
        check(change, 0, PASS);
    }
}

#[test]
fn missing_base_fails() {
    check(
        "missing",
        1,
        "check-release-additions: cannot find the merge base of HEAD and origin/main.",
    );
}
