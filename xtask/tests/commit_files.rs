//! The commit-time check for ignored Rust sources and missing inventory rows,
//! run in a miniature checkout with the real rule file.
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

const RULE: &str = "xtask/src/inventory.rs";
const MAIN: &str = "docs/plans/2026-11-01-rust-code-inventory.csv";

fn source() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap()
}

fn git(root: &Path, args: &[&str]) -> Output {
    Command::new("git")
        .current_dir(root)
        .env("HOME", root)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .args(["-c", "user.name=Fixture", "-c", "user.email=test@localhost"])
        .args(args)
        .output()
        .unwrap()
}

fn write(root: &Path, files: &[(&str, &str)]) {
    for (name, body) in files {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, body).unwrap();
    }
    assert!(git(root, &["add", "--", "."]).status.success());
}

/// A committed base with the real rule file, then `files` staged as new.
fn fixture(ignore: &str, rule: &str, files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    assert!(git(root, &["init", "-q"]).status.success());
    let header = "path,disposition,task,reason\n";
    write(
        root,
        &[(".gitignore", ignore), (RULE, rule), (MAIN, header)],
    );
    assert!(git(root, &["commit", "-qm", "base"]).status.success());
    write(root, files);
    dir
}

fn rule() -> String {
    fs::read_to_string(source().join(RULE)).unwrap()
}

fn check(root: &Path) -> (i32, String) {
    let out = Command::new(source().join("scripts/check-commit-files.sh"))
        .current_dir(root)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    (
        out.status.code().unwrap(),
        String::from_utf8(out.stderr).unwrap(),
    )
}

#[test]
fn both_hooks_run_the_check() {
    let read = |name: &str| fs::read_to_string(source().join(name)).unwrap();
    assert!(read("lefthook.yml").contains("      run: scripts/check-commit-files.sh\n"));
    assert!(read("hooks/pre-commit").contains("\nscripts/check-commit-files.sh\n"));
}

#[test]
fn a_hidden_source_gets_the_lines_that_admit_it() {
    let ignore = "/crates/*\n!/crates/a b/\n/crates/a b/*\n!/crates/a b/Cargo.toml\n";
    let row = "crates/a b/Cargo.toml,keep-native,rust-00,Manifest\n";
    let dir = fixture(
        ignore,
        &rule(),
        &[
            ("crates/a b/Cargo.toml", ""),
            ("docs/plans/rust-inventory.d/a.csv", row),
        ],
    );
    let root = dir.path();
    for name in ["crates/a b/src/lib.rs", "crates/a b/target/x.rs"] {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "").unwrap();
    }
    let (code, error) = check(root);
    assert_eq!(code, 1, "{error}");
    let lines: Vec<&str> = error
        .lines()
        .filter(|line| line.starts_with(['!', '/']))
        .collect();
    assert_eq!(
        lines,
        [
            "!/crates/a b/src/",
            "/crates/a b/src/*",
            "!/crates/a b/src/lib.rs"
        ]
    );
    let admitted = format!("{ignore}{}\n", lines.join("\n"));
    fs::write(root.join(".gitignore"), admitted).unwrap();
    let ignored = git(root, &["check-ignore", "-q", "crates/a b/src/lib.rs"]);
    assert_eq!(ignored.status.code(), Some(1));
}

#[test]
fn a_hidden_source_with_a_pattern_name_is_refused() {
    let dir = fixture("*.rs\n!/xtask/src/inventory.rs\n", &rule(), &[]);
    fs::write(dir.path().join("xtask/src/new [1].rs"), "").unwrap();
    let (code, error) = check(dir.path());
    assert_eq!(code, 1, "{error}");
    assert!(error.contains("special characters: xtask/src/new [1].rs"));
}

#[test]
fn a_missing_row_gets_an_example_row() {
    let dir = fixture(
        "",
        &rule(),
        &[
            ("crates/a/src/lib.rs", ""),
            ("scripts/new one.sh", ""),
            ("notes.md", ""),
            ("Cargo.lock", ""),
        ],
    );
    let (code, error) = check(dir.path());
    assert_eq!(code, 1, "{error}");
    for row in [
        "crates/a/src/lib.rs,keep-native,rust-00,What this file does",
        "scripts/new one.sh,port,rust-27,What this file does",
        "Cargo.lock,keep-native,rust-00,What this file does",
        "docs/plans/rust-inventory.d/<your-change>.csv",
    ] {
        assert!(error.contains(row), "{row}: {error}");
    }
    assert!(!error.contains("notes.md"), "{error}");
}

#[test]
fn an_added_executable_needs_a_row() {
    let dir = fixture("", &rule(), &[]);
    write(dir.path(), &[("bin/tool", "")]);
    let chmod = git(dir.path(), &["update-index", "--chmod=+x", "bin/tool"]);
    assert!(chmod.status.success());
    let (code, error) = check(dir.path());
    assert_eq!(code, 1, "{error}");
    assert!(error.contains("No inventory row names bin/tool."));
}

#[test]
fn rows_from_the_main_file_and_a_fragment_pass() {
    let main = "path,disposition,task,reason\n\"a b.sh\",port,rust-27,Quoted\n";
    let fragment = "crates/a/src/lib.rs,keep-native,rust-00,Library";
    let dir = fixture(
        "",
        &rule(),
        &[
            ("a b.sh", ""),
            ("crates/a/src/lib.rs", ""),
            (MAIN, main),
            ("docs/plans/rust-inventory.d/a.csv", fragment),
        ],
    );
    assert_eq!(check(dir.path()), (0, String::new()));
}

#[test]
fn a_commit_with_no_new_file_passes() {
    let dir = fixture("", &rule(), &[]);
    assert_eq!(check(dir.path()), (0, String::new()));
}

#[test]
fn an_unreadable_kind_stops_the_commit() {
    let broken = rule().replace("const SOURCE_EXTENSIONS: ", "const OTHER: ");
    let dir = fixture("", &broken, &[("a.sh", "")]);
    let (code, error) = check(dir.path());
    assert_eq!(code, 1, "{error}");
    assert!(error.contains("cannot read SOURCE_EXTENSIONS"), "{error}");
}
