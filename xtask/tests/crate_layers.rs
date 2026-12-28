//! `crate-layers` (#1166) on a small made-up workspace.
use std::{fs, path::Path, process::Command};

fn write(root: &Path, path: &str, text: &str) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn package(root: &Path, name: &str, uses: &str) {
    write(
        root,
        &format!("crates/{name}/Cargo.toml"),
        &format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\n\n{uses}"),
    );
    write(root, &format!("crates/{name}/src/lib.rs"), "");
}

fn git(root: &Path, args: &[&str]) {
    let who = [
        "-c",
        "user.name=Test",
        "-c",
        "user.email=test@example.com",
        "-c",
        "commit.gpgsign=false",
        "-c",
        "core.hooksPath=/dev/null",
    ];
    let done = Command::new("git")
        .current_dir(root)
        .args(who)
        .args(args)
        .output()
        .unwrap();
    assert!(done.status.success(), "git {args:?}");
}

fn commit(root: &Path) {
    git(root, &["add", "."]);
    git(root, &["commit", "-qm", "change"]);
}

/// `low` <- `mid` <- `top`, and `side` alone; the first commit is main.
fn repo(layers: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(
        root,
        "Cargo.toml",
        "[workspace]\nmembers = [\"crates/*\"]\nresolver = \"2\"\n",
    );
    write(
        root,
        "Cargo.lock",
        "version = 4\n\n[[package]]\nname = \"low\"\nversion = \"0.1.0\"\n",
    );
    package(root, "low", "");
    package(root, "mid", "[dependencies]\nlow = { path = \"../low\" }\n");
    package(
        root,
        "top",
        "[dev-dependencies]\nmid = { path = \"../mid\" }\n",
    );
    package(root, "side", "");
    write(root, "config/rust-layers.json", layers);
    git(root, &["init", "-q"]);
    commit(root);
    git(root, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
    dir
}

const GOOD: &str = r#"{"layers":[
    {"name":"leaf","crates":["low","side"]},
    {"name":"domain","crates":["mid"]},
    {"name":"app","crates":["top"]}],
    "shared":["crates/top/registry/"]}"#;

fn run(root: &Path) -> (bool, String) {
    let done = Command::new(env!("CARGO_BIN_EXE_careerbrew-xtask"))
        .args(["crate-layers", "--repo"])
        .arg(root)
        .output()
        .unwrap();
    let text = [done.stdout, done.stderr].concat();
    (done.status.success(), String::from_utf8(text).unwrap())
}

fn affected_after(path: &str) -> String {
    let dir = repo(GOOD);
    write(dir.path(), path, "// changed\n");
    commit(dir.path());
    let (ok, text) = run(dir.path());
    assert!(ok, "{text}");
    text.lines()
        .find(|line| line.starts_with("affected crates:"))
        .unwrap_or_else(|| panic!("{text}"))
        .to_owned()
}

#[test]
fn good_layers_pass_and_name_the_widest_crate() {
    let dir = repo(GOOD);
    let (ok, text) = run(dir.path());
    assert!(ok, "{text}");
    assert!(text.contains("4 crates, 2 edges"), "{text}");
    assert!(text.contains("mid -> low\n"), "{text}");
    assert!(text.contains("top -> mid\n"), "{text}");
    assert!(
        text.contains("widest crate: low, a change in it rebuilds 2 other crates"),
        "{text}"
    );
    assert!(text.contains("(all: no change against main)"), "{text}");
}

#[test]
fn a_lower_layer_that_uses_a_higher_one_fails_with_the_edge() {
    let dir = repo(
        r#"{"layers":[
            {"name":"leaf","crates":["low","side","top"]},
            {"name":"domain","crates":["mid"]}],
            "shared":[]}"#,
    );
    let (ok, text) = run(dir.path());
    assert!(ok, "a higher layer may use a lower one: {text}");
    write(
        dir.path(),
        "config/rust-layers.json",
        r#"{"layers":[
            {"name":"leaf","crates":["mid","side"]},
            {"name":"domain","crates":["low","top"]}],
            "shared":[]}"#,
    );
    let (ok, text) = run(dir.path());
    assert!(!ok, "{text}");
    assert!(
        text.contains("mid (leaf) must not use low (domain)"),
        "{text}"
    );
}

#[test]
fn every_crate_has_exactly_one_layer() {
    let dir = repo(
        r#"{"layers":[{"name":"leaf","crates":["low","low","gone","mid","top"]}],
            "shared":[]}"#,
    );
    let (ok, text) = run(dir.path());
    assert!(!ok, "{text}");
    for want in [
        "names low twice",
        "names gone, which is not a crate",
        "side has no layer",
    ] {
        assert!(text.contains(want), "{want}: {text}");
    }
}

#[test]
fn a_change_reaches_its_crate_and_every_user() {
    assert_eq!(
        affected_after("crates/low/src/lib.rs"),
        "affected crates: 3/4: low mid top"
    );
    assert_eq!(
        affected_after("crates/side/src/lib.rs"),
        "affected crates: 1/4: side"
    );
}

#[test]
fn an_unknown_or_shared_file_reaches_every_crate() {
    for path in [
        "docs/note.md",
        "Cargo.lock",
        ".cargo/config.toml",
        "rust-toolchain.toml",
        ".github/workflows/ci.yml",
        "crates/loose.rs",
    ] {
        let line = affected_after(path);
        let want = format!("affected crates: 4/4 (all: no crate owns {path})");
        assert_eq!(line, want);
    }
    assert!(affected_after("crates/top/registry/list.json").contains("is read by another crate"));
}
