//! Each case owns its Git history, PATH, fake guards and scan output.
#[path = "support/release_oracle.rs"]
mod reference;
use serde_json::{json, Value};
use std::{
    env, fs,
    os::unix::fs::{symlink, PermissionsExt},
    path::Path,
    process::Command,
};

const TOOL: &str = env!("CARGO_BIN_EXE_release-tree");
const SCAN: &str = "scripts/leak-check.sh";
const CLEAN: &str = "#!/bin/sh\necho 'privacy scan: 3 file(s), 0 finding(s)'\n";
const GUARD: &str = "#!/bin/sh\necho ran > guard-executed\n# gh_public_leak_guard\n";
const HOOK: &str = concat!(
    "#!/bin/sh\necho ran > guard-executed\n# OSS_READINESS_",
    "INTERNAL_PATTERN\n"
);
const LIST: &str = "tools/config/public-push-remotes.txt";

fn executable(root: &Path, name: &str, text: &str) {
    let path = root.join(name);
    fs::write(&path, text).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

fn command(root: &Path, exe: &Path) -> Command {
    let mut cmd = Command::new(exe);
    cmd.current_dir(root)
        .env_clear()
        .env("HOME", root)
        .env("PATH", root.join("bin"))
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1");
    cmd
}

fn git(root: &Path, args: &[&str]) {
    let out = command(root, Path::new("git"))
        .args([
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=test@example.invalid",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{args:?} {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn commit(root: &Path) {
    git(
        root,
        &[
            "add",
            "--",
            "scripts",
            "README.md",
            "pyproject.toml",
            "config",
            "excluded",
        ],
    );
    git(root, &["commit", "-qm", "fixture"]);
}

fn fixture() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for name in ["scripts", "config", "bin", "tools/bin", "tools/config"] {
        fs::create_dir_all(root.join(name)).unwrap();
    }
    // The developer Git wrapper uses dirname. Keep the real gh off this PATH.
    for name in ["git", "dirname"] {
        let tool = env::split_paths(&env::var_os("PATH").unwrap())
            .map(|d| d.join(name))
            .find(|p| p.is_file())
            .unwrap();
        symlink(tool, root.join("bin").join(name)).unwrap();
    }
    git(root, &["init", "-q", "--template="]);
    fs::write(root.join("config/public-release-exclude.txt"), "excluded\n").unwrap();
    fs::write(root.join("excluded"), "omitted").unwrap();
    fs::write(root.join("pyproject.toml"), "[project]\nname='Demo.Tool'\n").unwrap();
    fs::write(
        root.join("README.md"),
        "github.com:Example-1/Demo.Tool.git\ngithub.com/Example-2/Demo.Tool\n",
    )
    .unwrap();
    executable(root, SCAN, CLEAN);
    commit(root);
    executable(root, "tools/bin/gh", GUARD);
    symlink(root.join("tools/bin/gh"), root.join("bin/gh")).unwrap();
    fs::write(
        root.join(LIST),
        " GITHUB.com / Example-1 / demo.tool # synthetic-only\n",
    )
    .unwrap();
    fs::create_dir_all(root.join(".git/hooks")).unwrap();
    executable(root, ".git/hooks/pre-push", HOOK);
    dir
}

fn compare(root: &Path, revision: &str, override_list: bool, code: i32) -> Value {
    let expected = reference::answer(
        root,
        &[
            "--owner-guards",
            "--tree",
            revision,
            if override_list {
                "alternate"
            } else {
                "default"
            },
        ],
        || {
            let project = reference::pinned();
            let mut oracle = command(root, &project.join(".venv/bin/python"));
            oracle
                .args([
                    "-IB",
                    "-c",
                    r#"
import json, runpy, sys
m = runpy.run_path(sys.argv[1])
tree = m['Tree'](sys.argv[2])
assert not tree.problem
out = {'S2': m['s2'](tree), 'S14': m['s14'](tree)}
print(json.dumps(out, sort_keys=True, separators=(',',':')))
sys.exit(int(any(row[0] != 'pass' for row in out.values())))
"#,
                ])
                .arg(project.join("scripts/public-readiness.py"))
                .arg(revision);
            if override_list {
                oracle.env("DOTFILES_PUBLIC_PUSH_ALLOWLIST", root.join("alternate"));
            }
            oracle.output().unwrap()
        },
    );
    let mut rust = command(root, Path::new(TOOL));
    rust.arg("--owner-guards");
    if override_list {
        rust.env("DOTFILES_PUBLIC_PUSH_ALLOWLIST", root.join("alternate"));
    }
    let actual = reference::cargo_tree(root, revision, &mut rust);
    assert_eq!(
        expected.status.code(),
        Some(code),
        "{}",
        String::from_utf8_lossy(&expected.stderr)
    );
    assert_eq!(
        actual.status.code(),
        Some(code),
        "{}",
        String::from_utf8_lossy(&actual.stdout)
    );
    assert!(actual.stderr.is_empty());
    assert_eq!(actual.stdout, expected.stdout);
    assert!(!root.join("guard-executed").exists());
    serde_json::from_slice(&actual.stdout).unwrap()
}

#[test]
fn scanner_summary_exit_and_empty_inputs() {
    let dir = fixture();
    let p = dir.path();
    assert_eq!(compare(p, "HEAD", false, 0)["S2"], json!(["pass", 0, ""]));
    for (line, exit, state, hits) in [
        ("privacy scan: 4 file(s), 2 finding(s)", 1, "fail", 2),
        ("privacy scan: 2 file(s), 1 finding(s)", 0, "fail", 1),
        ("privacy scan: 4 file(s), 0 finding(s)", 1, "fail", 0),
        ("privacy scan: 0 file(s), 0 finding(s)", 0, "fail", 0),
        ("no summary", 0, "error", 0),
    ] {
        executable(p,SCAN,&format!("#!/bin/sh\necho synthetic-only\necho synthetic-only >&2\necho '{line}'\nexit {exit}\n"));
        commit(p);
        let result = compare(p, "HEAD", false, 1);
        assert_eq!(result["S2"][0], state);
        assert_eq!(result["S2"][1], hits);
    }
    fs::set_permissions(p.join(SCAN), fs::Permissions::from_mode(0o644)).unwrap();
    commit(p);
    assert_eq!(compare(p, "HEAD", false, 1)["S2"][0], "error");
}

#[test]
fn never_scan_a_different_checkout_or_index() {
    let dir = fixture();
    let root = dir.path();
    executable(root, SCAN, "#!/bin/sh\necho ran > guard-executed\n");
    assert_eq!(compare(root, "HEAD", false, 1)["S2"][0], "unmeasured");
    git(root, &["add", "--", SCAN]);
    executable(root, SCAN, CLEAN);
    assert_eq!(compare(root, "HEAD", false, 1)["S2"][0], "unmeasured");
    fs::write(root.join("excluded"), "updated").unwrap();
    commit(root);
    assert_eq!(compare(root, "HEAD~1", false, 1)["S2"][0], "unmeasured");
    compare(root, "HEAD", false, 0);
    for flag in [
        "--audit",
        "--review-status",
        "--tree-hash",
        "--write-release-tree",
    ] {
        let mut c = command(root, Path::new(TOOL));
        c.args(["--owner-guards", flag]);
        if flag == "--write-release-tree" {
            c.arg("copy");
        }
        assert_eq!(c.output().unwrap().status.code(), Some(2));
        assert!(!root.join("copy").exists());
    }
}

#[test]
fn guard_markers_are_bounded_and_the_first_repository_must_be_listed() {
    let dir = fixture();
    let root = dir.path();
    let hook = ".git/hooks/pre-push";
    fs::write(root.join(LIST), "github.com/example-2/demo.tool\n").unwrap();
    assert_eq!(compare(root, "HEAD", false, 1)["S14"][1], 1);
    executable(
        root,
        "tools/bin/gh",
        &format!("{}{GUARD}", " ".repeat(200_000)),
    );
    assert_eq!(compare(root, "HEAD", false, 1)["S14"][1], 2);
    executable(root, hook, &format!("{}{HOOK}", " ".repeat(1_000_000)));
    assert_eq!(compare(root, "HEAD", false, 1)["S14"][1], 3);
    executable(root, hook, HOOK);
    fs::set_permissions(root.join(hook), fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(compare(root, "HEAD", false, 1)["S14"][1], 3);
    fs::remove_file(root.join(hook)).unwrap();
    assert_eq!(compare(root, "HEAD", false, 1)["S14"][1], 3);
    fs::remove_file(root.join("bin/gh")).unwrap();
    assert_eq!(
        compare(root, "HEAD", false, 1)["S14"][2],
        "gh is not installed"
    );
    fs::write(root.join("README.md"), "github.com/Example-1/DemoXTool\n").unwrap();
    commit(root);
    assert_eq!(
        compare(root, "HEAD", false, 1)["S14"][2],
        "no link names the project's GitHub repository"
    );
}

#[test]
fn configured_hook_path_and_list_are_authoritative() {
    let dir = fixture();
    let root = dir.path();
    git(root, &["config", "core.hooksPath", "~/custom"]);
    assert_eq!(compare(root, "HEAD", true, 1)["S14"][1], 2);
    fs::create_dir(root.join("custom")).unwrap();
    executable(root, "custom/pre-push", HOOK);
    fs::write(root.join("alternate"), "github.com/example-1/demo.tool\n").unwrap();
    compare(root, "HEAD", true, 0);
    git(root, &["config", "core.hooksPath", "custom"]);
    compare(root, "HEAD", true, 0);
}

#[test]
fn never_execute_a_scanner_outside_the_selected_tree() {
    let dir = fixture();
    let root = dir.path();
    let tool = root.join(SCAN);
    let probe = "#!/bin/sh\necho ran > guard-executed\n";
    executable(root, "other", probe);
    fs::remove_file(&tool).unwrap();
    symlink("../other", &tool).unwrap();
    commit(root);
    for untracked in [false, true] {
        if untracked {
            fs::remove_file(&tool).unwrap();
            git(root, &["add", "-u", "--", SCAN]);
            git(root, &["commit", "-qm", "omit scanner"]);
            executable(root, SCAN, probe);
        }
        let out = command(root, Path::new(TOOL))
            .arg("--owner-guards")
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(1));
        let result: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(
            result["S2"],
            json!(["error", 0, "scripts/leak-check.sh is missing"])
        );
        assert!(!root.join("guard-executed").exists());
    }
}
