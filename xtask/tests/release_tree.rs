use std::{
    fs,
    os::unix::fs::{symlink, PermissionsExt},
    path::Path,
    process::{Command, Output},
};

const LIST: &str = "config/public-release-exclude.txt";
fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap()
}
fn git(dir: &Path, args: &[&str]) -> Vec<u8> {
    let out = Command::new("git")
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .args([
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=test@example.invalid",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    out.stdout
}
fn init(dir: &Path) {
    fs::create_dir_all(dir.join("config")).unwrap();
    git(dir, &["init", "-q"]);
}
fn commit(dir: &Path) {
    git(dir, &["add", "--", "config", "public"]);
    git(dir, &["commit", "-qm", "fixture"]);
}
fn run(dir: &Path, args: &[&str], native: bool) -> Output {
    let mut cmd = if native {
        Command::new(env!("CARGO_BIN_EXE_release-tree"))
    } else {
        let mut python = Command::new(root().join(".venv/bin/python"));
        python.arg(root().join("scripts/public-readiness.py"));
        python
    };
    cmd.current_dir(dir).args(args).output().unwrap()
}
fn compare(dir: &Path, args: &[&str], ok: bool) -> String {
    let reference = run(dir, args, false);
    assert_eq!(reference.status.success(), ok, "{reference:?}");
    assert_eq!(run(dir, args, true), reference, "{args:?}");
    String::from_utf8(reference.stdout).unwrap()
}

#[test]
fn exclusions_and_exports() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    init(dir);
    fs::create_dir_all(dir.join("public/omit")).unwrap();
    fs::write(
        dir.join(LIST),
        "# example\npublic/omit/\n!public/omit/keep.md\n",
    )
    .unwrap();
    for (name,data) in [
        ("omit/keep.md","kept"),("omit/two words.md","omit"),("omit/x.txt","omit"),
        ("guide.md","[link](omit/two%20words.md#h) [keep](omit/keep.md) [url](https://example.org)\npublic/omit/x.txt. public/omit/x.txt\n"),
        ("tool","run"),("one.gif","text"),("two","x\0x"),("three","%PDF-1.4"),("four","RIFF1234WAVE"),
    ]{fs::write(dir.join("public").join(name),data).unwrap()}
    fs::set_permissions(dir.join("public/tool"), fs::Permissions::from_mode(0o755)).unwrap();
    symlink("omit/x.txt", dir.join("public/link")).unwrap();
    commit(dir);
    fs::write(dir.join("public/tool"), "dirty").unwrap();
    fs::write(dir.join(LIST), "changed").unwrap();
    let status = git(dir, &["status", "--porcelain"]);
    let list = compare(
        dir,
        &[
            "--tree",
            "HEAD",
            "--list-dangling",
            "--list-binaries",
            "--tree-hash",
            "--release-tree-id",
        ],
        true,
    );
    assert!(
        list.starts_with("2\tpublic/guide.md\n1\tpublic/link\n"),
        "{list}"
    );
    assert_eq!(list.lines().count(), 7);
    assert_eq!(status, git(dir, &["status", "--porcelain"]));
    compare(dir, &["--released", "--tree-hash"], false);
    let expected = run(dir, &["--write-release-tree", "reference"], false);
    assert!(expected.status.success());
    assert_eq!(
        run(dir, &["--write-release-tree", "native"], true),
        expected
    );
    compare(dir, &["--write-release-tree", "native"], false);
    for folder in ["native", "reference"] {
        let exported = dir.join(folder);
        assert_eq!(fs::read(exported.join("public/tool")).unwrap(), b"run");
        assert_eq!(
            fs::read_link(exported.join("public/link")).unwrap(),
            Path::new("omit/x.txt")
        );
        assert!(!exported.join("public/omit/x.txt").exists());
        git(&exported, &["init", "-q"]);
        commit(&exported);
        let id = compare(
            &exported,
            &["--released", "--tree-hash", "--release-tree-id"],
            true,
        );
        assert!(list.ends_with(&id));
        compare(&exported, &["--released", "--list-dangling"], true);
    }
    let target = tempfile::tempdir().unwrap();
    symlink(target.path(), dir.join("linked")).unwrap();
    assert!(!run(dir, &["--write-release-tree", "linked"], true)
        .status
        .success());
    assert_eq!(target.path().read_dir().unwrap().count(), 0);
}
#[test]
fn invalid_lists_and_unknown_commits() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    init(dir);
    fs::write(dir.join("public"), "file").unwrap();
    fs::write(dir.join("config/other"), "other").unwrap();
    commit(dir);
    compare(dir, &["--tree", "unknown-ref", "--tree-hash"], false);
    // Python includes its own usage banner. Both reject an option as an operand.
    for arg in ["--tree", "--write-release-tree"] {
        for native in [false, true] {
            let out = run(dir, &[arg, "--help", "--tree-hash"], native);
            assert_eq!(out.status.code(), Some(2));
            assert!(out.stdout.is_empty());
            assert!(String::from_utf8(out.stderr)
                .unwrap()
                .contains(&format!("argument {arg}: expected one argument")));
        }
    }
    assert!(!dir.join("--help").exists());
    compare(dir, &["--tree-hash"], false);
    for rule in [
        "# nothing",
        "config/",
        "missing",
        "PUBLIC",
        "public\n!public",
        "public\n!extra",
        "public\nconfig/",
    ] {
        fs::write(dir.join(LIST), rule).unwrap();
        commit(dir);
        compare(dir, &["--release-tree-id"], false);
        compare(dir, &["--write-release-tree", "absent"], false);
        assert!(!dir.join("absent").exists());
    }
}
