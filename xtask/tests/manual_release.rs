use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

const PREVIEW: &str = env!("CARGO_BIN_EXE_manual-release");
fn command(root: &Path, program: &str) -> Command {
    let mut c = Command::new(program);
    c.current_dir(root).env_remove("BASH_ENV").env_remove("ENV");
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
    fs::create_dir_all(root.join("crates/vault")).unwrap();
    fs::write(
        root.join("crates/vault/Cargo.toml"),
        "[package]\nname = \"careerbrew-vault\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    fs::write(
        root.join("Cargo.lock"),
        "[[package]]\nname = \"careerbrew-vault\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    git(root, &["add", "scripts/release.sh", "crates", "Cargo.lock"]);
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
    let path = root.join("Cargo.lock");
    fs::write(
        &path,
        fs::read_to_string(&path).unwrap().replace("0.1.0", "1.1.0"),
    )
    .unwrap();
    let out = run(root, "1.0.0", true);
    assert!(!out.status.success() && String::from_utf8_lossy(&out.stderr).contains("inconsistent"));
}

#[test]
fn release_keeps_installed_python_and_native_versions_together() {
    let dir = fixture();
    let root = dir.path();
    git(root, &["switch", "-qc", "release"]);
    let package = "name = \"careerbrew\"\nversion = \"0.1.0\"\n";
    fs::write(root.join("pyproject.toml"), format!("[project]\n{package}")).unwrap();
    let other = "[[package]]\nname = \"other\"\nversion = \"0.1.0\"\n";
    fs::write(
        root.join("uv.lock"),
        format!("[[package]]\n{package}{other}"),
    )
    .unwrap();
    git(root, &["add", "pyproject.toml", "uv.lock"]);
    git(root, &["commit", "-qm", "chore: include Python package"]);
    let preview = run(root, "0.2.0", true);
    assert!(preview.status.success(), "{preview:?}");
    let files: serde_json::Value = serde_json::from_slice(&preview.stdout).unwrap();
    let result = run(root, "0.2.0", false);
    assert!(result.status.success(), "{result:?}");
    for name in [
        "crates/vault/Cargo.toml",
        "Cargo.lock",
        "pyproject.toml",
        "uv.lock",
    ] {
        let body = fs::read_to_string(root.join(name)).unwrap();
        assert_eq!(files[name], body);
        assert!(body.contains("version = \"0.2.0\""));
    }
    assert!(fs::read_to_string(root.join("uv.lock"))
        .unwrap()
        .ends_with(other));
    assert!(git(root, &["status", "--porcelain"]).is_empty());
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
        for name in ["CHANGELOG.md", "crates/vault/Cargo.toml", "Cargo.lock"] {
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

/// #2244: the native program takes its version from the vault crate.
#[test]
fn release_moves_the_native_version_with_the_project_version() {
    let dir = fixture();
    let root = dir.path();
    let vault = "[package]\nname = \"careerbrew-vault\"\nversion = \"0.1.0\"\n";
    fs::create_dir_all(root.join("crates/vault")).unwrap();
    fs::write(root.join("crates/vault/Cargo.toml"), vault).unwrap();
    let other = "\n[[package]]\nname = \"other\"\nversion = \"0.1.0\"\n";
    let lock = format!("[[package]]\nname = \"careerbrew-vault\"\nversion = \"0.1.0\"\n{other}");
    fs::write(root.join("Cargo.lock"), &lock).unwrap();
    git(root, &["add", "crates", "Cargo.lock"]);
    git(root, &["commit", "-qm", "chore: add the crate"]);
    git(root, &["switch", "-qc", "release"]);
    let manifest = root.join("crates/vault/Cargo.toml");
    fs::write(&manifest, vault.replace("0.1.0", "0.1.5")).unwrap();
    let refused = run(root, "0.2.0", false);
    assert_eq!(refused.status.code(), Some(1), "{refused:?}");
    fs::write(&manifest, vault).unwrap();
    assert!(git(root, &["status", "--porcelain"]).is_empty());
    let done = run(root, "0.2.0", false);
    assert!(done.status.success(), "{done:?}");
    let read = |name: &str| fs::read_to_string(root.join(name)).unwrap();
    assert_eq!(
        read("crates/vault/Cargo.toml"),
        vault.replace("0.1.0", "0.2.0")
    );
    assert_eq!(read("Cargo.lock"), lock.replacen("0.1.0", "0.2.0", 1));
    assert!(git(root, &["status", "--porcelain"]).is_empty());
}

/// #304 removes `pyproject.toml` and `uv.lock`: the vault crate names the version.
#[test]
fn a_release_needs_no_python_files() {
    let dir = tempfile::tempdir().unwrap();
    let origin = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(origin.path(), &["init", "-q", "--bare", "-b", "main"]);
    git(root, &["init", "-q", "-b", "main"]);
    for (key, value) in [
        ("user.name", "Fixture"),
        ("user.email", "fixture@localhost"),
        ("commit.gpgsign", "false"),
        ("tag.gpgsign", "false"),
        ("core.hooksPath", "/dev/null"),
    ] {
        git(root, &["config", key, value]);
    }
    for folder in ["scripts", "crates/vault"] {
        fs::create_dir_all(root.join(folder)).unwrap();
    }
    fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .join("scripts/release.sh"),
        root.join("scripts/release.sh"),
    )
    .unwrap();
    let vault = "[package]\nname = \"careerbrew-vault\"\nversion = \"0.1.0\"\n";
    let lock = "[[package]]\nname = \"careerbrew-vault\"\nversion = \"0.1.0\"\n";
    fs::write(root.join("crates/vault/Cargo.toml"), vault).unwrap();
    fs::write(root.join("Cargo.lock"), lock).unwrap();
    git(root, &["add", "scripts", "crates", "Cargo.lock"]);
    git(root, &["commit", "-qm", "chore: initialize"]);
    let url = origin.path().to_str().unwrap();
    git(root, &["remote", "add", "origin", url]);
    git(root, &["push", "-q", "origin", "main"]);
    git(root, &["switch", "-qc", "release"]);

    let preview = run(root, "0.2.0", true);
    assert!(preview.status.success(), "{preview:?}");
    let files = serde_json::from_slice::<serde_json::Value>(&preview.stdout).unwrap();
    let done = run(root, "0.2.0", false);
    assert!(done.status.success(), "{done:?}");
    for name in ["CHANGELOG.md", "crates/vault/Cargo.toml", "Cargo.lock"] {
        assert_eq!(files[name], fs::read_to_string(root.join(name)).unwrap());
    }
    assert!(git(root, &["status", "--porcelain"]).is_empty());
    assert!(!root.join("pyproject.toml").exists());
    assert!(!root.join("uv.lock").exists());
    assert!(files.get("pyproject.toml").is_none() && files.get("uv.lock").is_none());

    git(root, &["push", "-q", "origin", "release:main"]);
    // `tag` reads and tags main, not this checkout, which is one commit ahead
    // and names another version in both version homes.
    fs::write(root.join("pyproject.toml"), "version = \"9.9.9\"\n").unwrap();
    let manifest = root.join("crates/vault/Cargo.toml");
    fs::write(&manifest, vault.replace("0.1.0", "9.9.9")).unwrap();
    git(root, &["add", "pyproject.toml", "crates"]);
    git(root, &["commit", "-qm", "chore: move past main"]);
    let tagged = run(root, "tag", false);
    assert!(tagged.status.success(), "{tagged:?}");
    assert_eq!(git(origin.path(), &["tag", "--list"]), "v0.2.0\n");
    assert_eq!(
        git(origin.path(), &["rev-parse", "v0.2.0^{commit}"]),
        git(root, &["rev-parse", "origin/main"])
    );
}

#[test]
fn readiness_installs_only_locked_runtime_wheels_while_the_lock_exists() {
    for (source, job, condition) in [
        (
            include_str!("../../.github/workflows/release-on-need.yml"),
            "release",
            "steps.plan.outputs.needed == 'true' && hashFiles('uv.lock') != ''",
        ),
        (
            include_str!("../../.github/workflows/public-readiness.yml"),
            "public-readiness",
            "hashFiles('uv.lock') != ''",
        ),
    ] {
        let docs = yaml_rust2::YamlLoader::load_from_str(source).unwrap();
        let steps = docs[0]["jobs"][job]["steps"].as_vec().unwrap();
        let mut setup = false;
        let mut synced = false;
        for step in steps {
            let command = step["run"].as_str().unwrap_or_default();
            let action = step["uses"].as_str().unwrap_or_default();
            if action.starts_with("astral-sh/setup-uv@") {
                assert_eq!(step["if"].as_str(), Some(condition));
                assert!(!setup);
                setup = true;
            }
            if command.contains("uv ") {
                assert!(setup && !synced);
                assert_eq!(step["if"].as_str(), Some(condition));
                assert_eq!(
                    command,
                    "uv sync --locked --no-install-project --no-dev --no-build"
                );
                synced = true;
            }
            if command.starts_with("scripts/public-readiness.sh") {
                assert!(synced);
            }
            assert!(!command.contains("python") && !action.contains("setup-python"));
        }
        assert!(setup && synced);
    }
}

#[test]
fn the_release_workflow_scans_notes_before_publication() {
    let workflow = include_str!("../../.github/workflows/release-on-need.yml");
    let docs = yaml_rust2::YamlLoader::load_from_str(workflow).unwrap();
    let job = &docs[0]["jobs"]["release"];
    let steps = job["steps"].as_vec().unwrap();
    // Another shell could drop the `-e` that makes a failed scan stop the job.
    assert!(docs[0]["defaults"].is_badvalue() && job["defaults"].is_badvalue());
    assert!(steps.iter().all(|step| step["shell"].is_badvalue()));
    let place = |name: &str| {
        let found = steps
            .iter()
            .position(|step| step["name"].as_str() == Some(name));
        found.unwrap_or_else(|| panic!("no step {name}"))
    };
    let scan_at = place("Privacy scan of the release notes");
    let publish_at = place("Publish the annotated tag and GitHub Release");
    assert!(scan_at < publish_at, "the notes go out before the scan");
    assert_eq!(
        steps[publish_at]["if"].as_str(),
        Some("steps.plan.outputs.needed == 'true'")
    );
    let scan = &steps[scan_at];
    assert_eq!(
        scan["env"]["NOTES"].as_str(),
        Some("${{ steps.plan.outputs.notes }}")
    );
    assert_eq!(
        steps[publish_at]["env"]["NOTES"].as_str(),
        scan["env"]["NOTES"].as_str()
    );
    assert_eq!(
        scan["if"].as_str(),
        Some("steps.plan.outputs.needed == 'true'")
    );
    assert_eq!(
        scan["run"].as_str(),
        Some(
            "scripts/native.sh privacy scan --file \"$NOTES\"\n\
             gitleaks stdin --no-banner --redact --ignore-gitleaks-allow < \"$NOTES\"\n"
        )
    );
    assert!(scan["continue-on-error"].is_badvalue());
}
