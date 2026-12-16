use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

const PREVIEW: &str = env!("CARGO_BIN_EXE_manual-release");
fn command(root: &Path, program: &str) -> Command {
    let mut c = Command::new(program);
    c.current_dir(root)
        .env("UV_OFFLINE", "1")
        .env("UV_PYTHON_DOWNLOADS", "never")
        .env(
            "UV_PYTHON",
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .parent()
                .unwrap()
                .join(".venv/bin/python"),
        )
        .env_remove("VIRTUAL_ENV")
        .env_remove("UV_PROJECT_ENVIRONMENT")
        .env_remove("BASH_ENV")
        .env_remove("ENV");
    c
}
fn git(root: &Path, args: &[&str]) -> String {
    let result = command(root, "git").args(args).output().unwrap();
    assert!(result.status.success(), "{result:?}");
    String::from_utf8(result.stdout).unwrap()
}
fn fixture() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "-q", "-b", "main"]);
    for (key, value) in [
        ("user.name", "Fixture"),
        ("user.email", "fixture@localhost"),
        ("commit.gpgsign", "false"),
        ("core.hooksPath", "/dev/null"),
    ] {
        git(root, &["config", key, value]);
    }
    fs::create_dir(root.join("scripts")).unwrap();
    fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .join("scripts/release.sh"),
        root.join("scripts/release.sh"),
    )
    .unwrap();
    fs::write(
        root.join("pyproject.toml"),
        "[project]\nname = \"careerbrew\"\nversion = \"0.1.0\"\nrequires-python = \">=3.12\"\n",
    )
    .unwrap();
    let lock = command(root, "uv").arg("lock").output().unwrap();
    assert!(lock.status.success(), "{lock:?}");
    git(
        root,
        &["add", "scripts/release.sh", "pyproject.toml", "uv.lock"],
    );
    git(root, &["commit", "-qm", "chore: initialize"]);
    dir
}
fn run(root: &Path, version: &str, native: bool) -> Output {
    let mut cmd = if native {
        command(root, PREVIEW)
    } else {
        let mut cmd = command(root, "/bin/bash");
        cmd.arg("scripts/release.sh");
        cmd
    };
    cmd.arg(version).output().unwrap()
}

#[test]
fn versions_branch_cleanliness_and_lock_agreement() {
    let dir = fixture();
    let root = dir.path();
    let reject = |version: &str| {
        let old = run(root, version, false);
        assert!(!old.status.success(), "{old:?}");
        assert_eq!(run(root, version, true), old);
    };
    for version in ["", "1.2", "v1.2.3", "1.2.3-rc1", "0.1.0", "0.0.9", "1.0.0"] {
        reject(version)
    }
    git(root, &["switch", "-qc", "preview"]);
    fs::write(root.join("CHANGELOG.md"), "uncommitted").unwrap();
    reject("1.0.0");
    let path = root.join("uv.lock");
    fs::write(
        &path,
        fs::read_to_string(&path).unwrap().replace("0.1.0", "1.1.0"),
    )
    .unwrap();
    let out = run(root, "1.0.0", true);
    assert!(!out.status.success() && String::from_utf8_lossy(&out.stderr).contains("inconsistent"));
}

#[test]
fn preview_matches_release_files_without_mutating_history() {
    for tagged in [false, true] {
        let dir = fixture();
        let root = dir.path();
        git(root, &["switch", "-qc", "preview"]);
        if tagged {
            git(root, &["update-ref", "refs/tags/v0.1.0", "HEAD"]);
            fs::write(root.join("CHANGELOG.md"), "# Changelog\n\n## Earlier\n").unwrap();
            git(root, &["add", "CHANGELOG.md"]);
            git(
                root,
                &["commit", "-qm", "feat: example (#12)", "-m", "omit body"],
            );
            git(root, &["commit", "--allow-empty", "-qm", "chore: no PR"]);
        }
        let head = git(root, &["rev-parse", "HEAD"]);
        let preview = run(root, "0.10.0", true);
        assert!(preview.status.success(), "{preview:?}");
        assert_eq!(git(root, &["rev-parse", "HEAD"]), head);
        assert!(git(root, &["status", "--porcelain"]).is_empty());
        let files = serde_json::from_slice::<serde_json::Value>(&preview.stdout).unwrap();
        let old = run(root, "0.10.0", false);
        assert!(old.status.success(), "{old:?}");
        for name in ["CHANGELOG.md", "pyproject.toml", "uv.lock"] {
            assert_eq!(files[name], fs::read_to_string(root.join(name)).unwrap());
        }
    }
}

#[test]
fn private_path_in_subject_is_not_printed() {
    let dir = fixture();
    let root = dir.path();
    git(root, &["switch", "-qc", "preview"]);
    let path = ["private", "example"].join("/");
    git(
        root,
        &[
            "commit",
            "--allow-empty",
            "-qm",
            &format!("fix: {path} (#4)"),
        ],
    );
    let out = run(root, "0.2.0", true);
    assert!(!out.status.success() && out.stdout.is_empty());
    assert_eq!(out.stderr, b"release: private path in a changelog entry\n");
}
