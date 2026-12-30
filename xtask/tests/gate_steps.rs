//! Compare only filtered steps in disposable repos. Commands that could start a suite are stubs.
use serde_json::Value;
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Command, Output},
};

#[path = "support/new_git.rs"]
mod new_git;

fn git(root: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(root)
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
    String::from_utf8(out.stdout).unwrap().trim().into()
}

fn executable(path: &Path, body: &str) {
    fs::write(path, body).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

fn fixture() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "-q", "-b", "main"]);
    for d in [
        "scripts",
        "bin",
        "web/node_modules",
        "docs",
        ".metrics/data",
    ] {
        fs::create_dir_all(root.join(d)).unwrap();
    }
    fs::write(root.join(".gitignore"), ".metrics/\n").unwrap();
    fs::write(root.join("docs/README.md"), "(user-stories.md)\n").unwrap();
    fs::write(root.join("docs/user-stories.md"), "").unwrap();
    for name in ["check.sh", "checksum.sh", "input-key.sh", "check-docs.sh"] {
        fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .parent()
                .unwrap()
                .join("scripts")
                .join(name),
            root.join("scripts").join(name),
        )
        .unwrap();
    }
    for file in ["Cargo.toml", "web/package.json", "notice file"] {
        fs::write(root.join(file), "base\n").unwrap();
    }
    // Scan the fixture, never the build checkout.
    executable(
        &root.join("scripts/leak-check.sh"),
        "#!/bin/sh\nexec \"$REFERENCE_SCAN\" leak-check --repo \"$PWD\" --configured\n",
    );
    for cmd in ["scripts/e2e.sh", "bin/cargo", "bin/npm", "bin/gitleaks"] {
        let path = root.join(cmd);
        fs::write(&path,format!("#!/bin/sh\n[ -z \"$CHECK_STEPS$RUST_TEST_GROUP\" ] || exit 9\necho '{cmd}' \"$@\"\n[ \"$FAIL_CMD\" != '{cmd}' ]\n")).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }
    git(
        root,
        &[
            "add",
            ".gitignore",
            "Cargo.toml",
            "web/package.json",
            "notice file",
            "scripts",
            "bin",
        ],
    );
    git(root, &["commit", "-qm", "base"]);
    dir
}

#[test]
#[cfg(target_os = "linux")]
fn replay_requires_the_same_commit_and_every_unchanged_program() {
    let repo = fixture();
    let root = repo.path();
    let sha = git(root, &["rev-parse", "HEAD"]);
    let spec: Value = serde_json::from_str(include_str!("fixtures/component-parity.json")).unwrap();
    let mut names = std::collections::BTreeSet::from(["exercise-fixture-runner"]);
    for step in spec.as_object().unwrap().values() {
        if let Some(name) = step["bin"].as_str() {
            names.insert(name);
        }
    }
    let artifacts = root.join("artifacts.jsonl");
    let mut records = String::new();
    for name in names {
        let record = serde_json::json!({
            "reason": "compiler-artifact", "target": {"kind": ["bin"], "name": name},
            "features": [], "profile": {"test": false}, "executable": root.join("bin/cargo")
        });
        records.push_str(&format!("{record}\n"));
    }
    fs::write(&artifacts, &records).unwrap();
    let run = |action: &str, commit: &str, scratch: &Path, error: &str| {
        let out = Command::new(env!("CARGO_BIN_EXE_careerbrew-xtask"))
            .current_dir(root)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("GITHUB_ACTIONS", "true")
            .env("RUNNER_OS", "Linux")
            .env("GITHUB_WORKSPACE", root)
            .env("GITHUB_SHA", commit)
            .env("RUNNER_TEMP", scratch)
            .args(["gate-steps", action])
            .stdin(fs::File::open(&artifacts).unwrap())
            .output()
            .unwrap();
        assert_eq!(out.status.success(), error.is_empty(), "{action}: {out:?}");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains(error),
            "{action}: expected {error}, got {out:?}"
        );
    };
    let save = "save-components";
    let verify = "verify-components";
    run(save, "wrong", root, "commit mismatch");
    run(save, &sha, root, "");
    run(verify, &sha, root, "");
    run(verify, "wrong", root, "commit mismatch");
    git(root, &["commit", "--allow-empty", "-qm", "next"]);
    let next = git(root, &["rev-parse", "HEAD"]);
    run(verify, &next, root, "commit mismatch");

    let second = tempfile::tempdir().unwrap();
    run(save, &next, second.path(), "");
    let bin = second.path().join("component-bins/vault-store");
    fs::write(&bin, "replaced").unwrap();
    run(
        verify,
        &next,
        second.path(),
        "changed component: vault-store",
    );
    fs::remove_file(bin).unwrap();
    run(
        verify,
        &next,
        second.path(),
        "missing component: vault-store",
    );
    let incomplete = tempfile::tempdir().unwrap();
    fs::write(
        &artifacts,
        records
            .lines()
            .filter(|line| !line.contains("vault-store"))
            .collect::<Vec<_>>()
            .join("\n"),
    )
    .unwrap();
    run(
        save,
        &next,
        incomplete.path(),
        "missing component: vault-store",
    );
}

fn invoke(
    root: &Path,
    native: bool,
    steps: &str,
    args: &[&str],
    fail: &str,
) -> (Output, Vec<Value>) {
    let events = root.join(".metrics/events.jsonl");
    if events.exists() {
        fs::write(&events, "").unwrap();
    }
    let mut cmd = if native {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_careerbrew-xtask"));
        cmd.arg("gate-steps");
        cmd
    } else {
        let mut cmd = Command::new("/bin/bash");
        cmd.arg("scripts/check.sh");
        cmd
    };
    let out = cmd
        .current_dir(root)
        .args(args)
        .env_clear()
        .env(
            "PATH",
            format!("{}:/usr/bin:/bin", root.join("bin").display()),
        )
        .env("HEAVY_RUN_HELD", "1")
        .env("CAREERBREW_NATIVE_TOOLS", "0")
        .env("CHECK_STEPS", steps)
        .env("FAIL_CMD", fail)
        .env("REFERENCE_SCAN", env!("CARGO_BIN_EXE_careerbrew-xtask"))
        .env("HOME", root)
        .env("CAREERBREW_HOME", root.join(".metrics/data"))
        .env("CAREERBREW_KEY_FILE", root.join(".metrics/key"))
        .env("CAREERBREW_ENCRYPT", "off")
        .env("CAREERBREW_EVENTS", "off")
        .env("RUST_TEST_GROUP", "workspace-rest")
        .output()
        .unwrap();
    let rows = fs::read_to_string(events)
        .unwrap_or_default()
        .lines()
        .map(|s| {
            let mut val: Value = serde_json::from_str(s).unwrap();
            let obj = val.as_object_mut().unwrap();
            assert!(obj.remove("ts").unwrap().as_str().unwrap().ends_with('Z'));
            assert!(obj.remove("seconds").unwrap().is_u64());
            val
        })
        .collect();
    (out, rows)
}

fn compare(root: &Path, steps: &str, args: &[&str], fail: &str, ok: bool) -> Vec<Value> {
    let old = invoke(root, false, steps, args, fail);
    assert_eq!(old.0.status.success(), ok, "{old:?}");
    assert_eq!(invoke(root, true, steps, args, fail), old);
    old.1
}

// Native stand-ins only. The shell and Rust gates must see the same
// external state without running a compiler or suite in the fixture.
struct Runners {
    repo: tempfile::TempDir,
    outside: tempfile::TempDir,
}

impl Runners {
    fn new(files: &[&str]) -> Self {
        let repo = fixture();
        let outside = tempfile::tempdir().unwrap();
        for tool in ["uv", "cargo", "npm", "pnpm"] {
            std::os::unix::fs::symlink(
                env!("CARGO_BIN_EXE_synthetic-fixture"),
                outside.path().join(tool),
            )
            .unwrap();
        }
        for name in files {
            fs::write(repo.path().join(name), "").unwrap();
        }
        fs::write(outside.path().join("fail"), "").unwrap();
        Self { repo, outside }
    }

    fn command(&self, native: bool) -> Command {
        let mut cmd = if native {
            let mut cmd = Command::new(env!("CARGO_BIN_EXE_careerbrew-xtask"));
            cmd.arg("gate-steps");
            cmd
        } else {
            let mut cmd = Command::new("/bin/bash");
            cmd.arg("scripts/check.sh");
            cmd
        };
        cmd.current_dir(self.repo.path())
            .env_clear()
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin", self.outside.path().display()),
            )
            .env("FAKE_GATE_LOG", self.outside.path().join("calls"))
            .env("FAKE_GATE_FAILURE", self.outside.path().join("fail"))
            .env("CAREERBREW_NATIVE_TOOLS", "0")
            .env("HEAVY_RUN_HELD", "1");
        cmd
    }

    fn key(&self, step: &str) -> Vec<u8> {
        let scope = self.command(true).args(["inputs", step]).output().unwrap();
        assert!(scope.status.success());
        let scope = String::from_utf8(scope.stdout).unwrap();
        let spec = scope.strip_prefix(&format!("{step}\t")).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_careerbrew-xtask"))
            .current_dir(self.repo.path())
            .args(["input-key", "--repo", ".", "--"])
            .args(spec.split_whitespace())
            .output()
            .unwrap();
        assert!(out.status.success() && !out.stdout.is_empty(), "{out:?}");
        out.stdout
    }

    fn cache(&self, native: bool, step: &str) -> std::path::PathBuf {
        self.repo
            .path()
            .join(if native {
                ".metrics/native-cache"
            } else {
                ".metrics/cache"
            })
            .join(step)
    }

    fn seed(&self, step: &str) -> Vec<u8> {
        let key = self.key(step);
        for native in [false, true] {
            let path = self.cache(native, step);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, &key).unwrap();
            fs::File::open(path)
                .unwrap()
                .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1))
                .unwrap();
        }
        key
    }

    fn unchanged(&self, step: &str, key: &[u8]) {
        assert_eq!(self.key(step), key);
        for native in [false, true] {
            let path = self.cache(native, step);
            assert_eq!(fs::read(&path).unwrap(), key);
            assert_eq!(
                fs::metadata(path).unwrap().modified().unwrap(),
                std::time::UNIX_EPOCH + std::time::Duration::from_secs(1)
            );
        }
    }

    fn compare(&self, step: &str, group: &str, failure: &str, fresh: bool, ok: bool) -> String {
        let calls = self.outside.path().join("calls");
        fs::write(self.outside.path().join("fail"), failure).unwrap();
        let run = |native| {
            fs::write(&calls, "").unwrap();
            let out = self
                .command(native)
                .arg("fast")
                .env("CHECK_STEPS", step)
                .env("RUST_TEST_GROUP", group)
                .env("NO_CACHE", if fresh { "1" } else { "0" })
                .output()
                .unwrap();
            let trace = fs::read_to_string(&calls).unwrap();
            assert_eq!(out.status.success(), ok, "{step}: {out:?} {trace}");
            if !ok {
                assert!(
                    String::from_utf8_lossy(&out.stderr).contains(&format!("step '{step}' failed")),
                    "{out:?}"
                );
            }
            // check.sh probes Pyright even when other steps are selected.
            let trace = if step == "types" {
                trace
            } else {
                trace.replace("uv run --quiet pyright --version\n", "")
            };
            (out, trace)
        };
        let reference = run(false);
        assert_eq!(run(true), reference, "{step}, group={group}");
        reference.1
    }
}

#[test]
fn external_failures_override_legacy_passes() {
    for (step, command) in [
        ("format", "uv run ruff format --check ."),
        ("lint", "uv run ruff check ."),
        ("types", "uv run pyright"),
        ("web-types", "npm run --silent typecheck"),
        ("rust-fmt", "cargo fmt --all --check"),
        ("rust-clippy", "cargo clippy --all-targets -- -D warnings"),
        (
            "rust-test",
            "cargo test --workspace --exclude careerbrew-cli",
        ),
        ("rust-inventory", "cargo xtask migration inventory --check"),
    ] {
        let tools = Runners::new(&["pyproject.toml"]);
        tools.compare(step, "", "", false, true);
        assert!(!tools.cache(true, step).exists());
        let key = tools.seed(step);
        for fresh in [false, true] {
            let trace = tools.compare(step, "", command, fresh, false);
            assert!(trace.lines().any(|line| line == command));
        }
        tools.unchanged(step, &key);
    }
}

#[test]
fn replacing_a_tool_outside_git_cannot_keep_a_pass() {
    for (step, tool) in [
        ("format", "uv"),
        ("lint", "uv"),
        ("rust-test", "cargo"),
        ("rust-clippy", "cargo"),
        ("rust-fmt", "cargo"),
        ("rust-inventory", "cargo"),
        ("types", "npm"),
    ] {
        let inputs: &[&str] = if tool == "npm" {
            &["package.json"]
        } else {
            &["pyproject.toml"]
        };
        let tools = Runners::new(inputs);
        tools.compare(step, "", "", false, true);
        let key = tools.seed(step);
        let path = tools.outside.path().join(tool);
        fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink("/usr/bin/false", path).unwrap();
        tools.compare(step, "", "", false, false);
        tools.unchanged(step, &key);
    }
}

#[test]
fn changed_story_input_fails_with_a_matching_legacy_key() {
    let tools = Runners::new(&[]);
    let root = tools.repo.path();
    fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../scripts/e2e.sh"),
        root.join("scripts/e2e.sh"),
    )
    .unwrap();
    fs::create_dir_all(root.join("tests/e2e")).unwrap();
    fs::write(
        root.join("tests/e2e/us-01-sample.sh"),
        "echo run >> \"$FAKE_GATE_LOG\"\ntest ! -s \"$FAKE_GATE_FAILURE\"\n",
    )
    .unwrap();
    let marker = tools.outside.path().join("fail");
    let calls = tools.outside.path().join("calls");
    let run = |native| {
        tools
            .command(native)
            .env("CHECK_STEPS", "e2e")
            .env("E2E_JOBS", "1")
            .output()
            .unwrap()
    };
    for native in [false, true] {
        fs::write(&marker, "").unwrap();
        fs::write(&calls, "").unwrap();
        let first = run(native);
        assert!(first.status.success(), "{first:?}");
        let key = tools.seed("e2e");
        fs::write(&marker, "broken").unwrap();
        let bad = run(native);
        assert!(!bad.status.success());
        assert!(String::from_utf8(bad.stderr)
            .unwrap()
            .contains("step 'e2e' failed"));
        assert_eq!(fs::read_to_string(&calls).unwrap(), "run\nrun\n");
        tools.unchanged("e2e", &key);
    }
}

#[test]
fn type_checks_do_not_mask_each_other() {
    let tools = Runners::new(&["package.json", "pyproject.toml"]);
    let js = "npm run --if-present typecheck";
    let probe = "uv run --quiet pyright --version";
    let py = "uv run pyright";
    let both = format!("{js}\n{probe}\n{py}\n");
    assert_eq!(tools.compare("types", "", "", false, true), both);
    assert!(!tools.cache(true, "types").exists());
    let key = tools.seed("types");
    for fresh in [false, true] {
        assert_eq!(tools.compare("types", "", py, fresh, false), both);
        assert_eq!(
            tools.compare("types", "", js, fresh, false),
            format!("{js}\n")
        );
        assert_eq!(
            tools.compare("types", "", probe, fresh, true),
            format!("{js}\n{probe}\n")
        );
    }
    tools.unchanged("types", &key);
    let js_only = Runners::new(&["package.json", "pnpm-lock.yaml"]);
    assert_eq!(
        js_only.compare("types", "", "", false, true),
        "pnpm run --if-present typecheck\n"
    );
}

#[test]
fn package_checks_run_by_exact_name_and_propagate_failure() {
    let tools = Runners::new(&[]);
    let dir = tools.repo.path().join("xtask/tests");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("gate_parts.rs"), "").unwrap();
    let trace = tools.compare("gate-tests", "", "", true, true);
    let package = trace
        .lines()
        .find(|line| line.contains(" -- --exact "))
        .unwrap();
    assert_eq!(
        package
            .split_once(" -- --exact ")
            .unwrap()
            .1
            .split_whitespace()
            .collect::<Vec<_>>(),
        [
            "server_is_ready_only_when_listening_even_if_web_build_is_missing",
            "occupied_port_never_announces_readiness",
            "the_policy_tables_keep_the_recorded_bytes",
            "feedback_destination_matches_the_live_package_and_author",
            "the_console_script_prints_its_checkout_from_another_directory",
        ]
    );
    tools.compare("gate-tests", "", package, true, false);
}

#[test]
fn grouped_cli_tests_always_run_in_separate_processes() {
    let tools = Runners::new(&[]);
    for group in [
        "",
        "new-user",
        "workspace-rest",
        "xtask-new-user",
        "cli-nextest",
    ] {
        let trace = tools.compare("rust-test", group, "", false, true);
        assert!(
            trace.contains("cargo nextest run -p careerbrew-cli "),
            "{group}: {trace}"
        );
        for line in trace.lines().filter(|line| line.starts_with("cargo test ")) {
            assert!(
                line.contains("--exclude careerbrew-cli")
                    || line.starts_with("cargo test --doc ")
                    || line.starts_with("cargo test -p careerbrew-xtask "),
                "{group} may run grouped CLI suites in a shared process: {line}"
            );
        }
    }
    let trace = tools.compare("rust-test", "", "cargo nextest --version", false, false);
    assert_eq!(trace, "cargo nextest --version\n");
}

#[test]
fn staged_inventory_and_rust_groups_run_again() {
    let tools = Runners::new(&[]);
    tools.compare("rust-inventory", "", "", false, true);
    fs::write(tools.repo.path().join("unassigned.rs"), "// synthetic").unwrap();
    git(tools.repo.path(), &["add", "unassigned.rs"]);
    tools.compare("rust-inventory", "", "", false, false);
    for group in [
        "xtask",
        "xtask-nextest",
        "new-user",
        "workspace-rest",
        "xtask-new-user",
    ] {
        let trace = tools.compare("rust-test", group, "", false, true);
        assert!(trace.contains("cargo test"));
        assert_eq!(trace.contains("cargo nextest run"), group != "xtask");
        let first = trace.lines().next().unwrap();
        let failed = tools.compare("rust-test", group, first, false, false);
        if group == "xtask-new-user" {
            // The new-user tests still run after an xtask failure (#2004).
            assert!(
                failed.contains("cargo nextest run -p careerbrew-cli "),
                "{failed}"
            );
        } else {
            assert_eq!(failed, format!("{first}\n"));
        }
    }
    tools.compare("rust-test", "unknown", "", false, false);
}

#[test]
fn no_shell_dispatcher_or_reused_story_pass() {
    let dir = fixture();
    let root = dir.path();
    fs::remove_file(root.join("scripts/e2e.sh")).unwrap();
    fs::create_dir_all(root.join("tests/e2e")).unwrap();
    fs::write(
        root.join("tests/e2e/us-01-example.sh"),
        "test -z \"$CHECK_STEPS$RUST_TEST_GROUP\" || exit 44\necho run >> .metrics/runs\n",
    )
    .unwrap();
    let run = || invoke(root, true, "e2e", &[], "");
    for _ in 0..2 {
        let (out, rows) = run();
        assert!(out.status.success(), "{out:?}");
        assert_eq!(rows.len(), 1);
        assert!(rows[0].get("cached").is_none());
    }
    assert_eq!(
        fs::read_to_string(root.join(".metrics/runs")).unwrap(),
        "run\nrun\n"
    );
}

#[test]
fn native_policy_check_rejects_io_and_invalidates_a_cached_pass() {
    let dir = fixture();
    let root = dir.path();
    let policy = root.join("crates/policy");
    fs::create_dir_all(policy.join("src")).unwrap();
    fs::write(policy.join("Cargo.toml"), "[dependencies]\n").unwrap();
    let src = policy.join("src/lib.rs");
    fs::write(&src, "// std::fs\n").unwrap();
    let run = || invoke(root, true, "rust-policy-io,web-unit", &["fast"], "");
    let (first, rows) = run();
    assert!(first.status.success(), "{first:?}");
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["name"], "rust-policy-io");
    assert_eq!(run().1[0]["cached"], true);
    fs::write(src, "use std::fs;\n").unwrap();
    let (bad, rows) = run();
    assert!(!bad.status.success());
    assert!(String::from_utf8(bad.stdout)
        .unwrap()
        .contains("policy/src/lib.rs:1: std::fs"));
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["ok"], false);
}

#[test]
fn selected_steps_cache_and_invalidation() {
    let dir = fixture();
    let root = dir.path();
    let steps = "web-lint,docs,leaks rust-test secrets";
    let run = || compare(root, steps, &["fast"], "", true);
    let cached = |rows: Vec<Value>| {
        rows.into_iter()
            .filter(|r| r["cached"] == true)
            .map(|r| r["name"].as_str().unwrap().to_string())
            .collect::<Vec<_>>()
    };
    assert!(cached(run()).is_empty());
    assert_eq!(cached(run()), ["docs", "secrets", "web-lint"]);
    fs::write(root.join("RECURRING.md"), "note").unwrap();
    assert_eq!(cached(run()), ["web-lint"]);
    fs::write(root.join("notice file"), "changed").unwrap();
    assert!(cached(run()).is_empty());
}

#[test]
fn step_inputs_and_fail_fast() {
    let dir = fixture();
    let root = dir.path();
    compare(
        root,
        "",
        &[
            "inputs",
            "docs",
            "web-lint",
            "lint",
            "registry",
            "exercises",
            "e2e",
            "leaks",
            "unit",
        ],
        "",
        true,
    );
    compare(root, "docs,e2e,typo", &["fast"], "", false);
    fs::write(root.join("notice file"), "qxzprivatefixture").unwrap();
    fs::write(
        root.join(".metrics/data/sensitive-terms.txt"),
        "qxzprivatefixture",
    )
    .unwrap();
    let rows = compare(root, "leaks,web-unit", &["fast"], "", false);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["ok"], false);
    assert!(!invoke(root, true, "", &["fast"], "").0.status.success());
}

#[test]
fn replay_detects_a_dropped_clean_edit() {
    let dir = fixture();
    let root = dir.path();
    executable(
        &root.join("bin/git"),
        &format!(
            "#!/bin/sh\nexec '{}' \"$@\"\n",
            new_git::git_program().display()
        ),
    );
    let base = git(root, &["rev-parse", "HEAD"]);
    fs::write(root.join("notice file"), "incoming\n").unwrap();
    git(root, &["commit", "-qam", "incoming"]);
    let incoming = git(root, &["rev-parse", "HEAD"]);
    git(root, &["update-ref", "refs/remotes/origin/main", &incoming]);
    git(root, &["switch", "-qc", "topic", &base]);
    fs::write(root.join("Cargo.toml"), "branch\n").unwrap();
    git(root, &["commit", "-qam", "branch"]);
    compare(root, "merges", &["fast"], "", true);
    let dropped = git(
        root,
        &[
            "commit-tree",
            "HEAD^{tree}",
            "-p",
            "HEAD",
            "-p",
            &incoming,
            "-m",
            "dropped",
        ],
    );
    git(root, &["update-ref", "refs/heads/topic", &dropped]);
    compare(root, "merges", &["fast"], "", false);
}

/// The `merges` step on a merge that keeps the branch's whole file `name`.
/// All three texts are rows of that file.
fn whole_file_merge(name: &str, base: &str, incoming: &str, branch: &str, ok: bool) {
    let dir = fixture();
    let root = dir.path();
    let program = new_git::git_program();
    executable(
        &root.join("bin/git"),
        &format!("#!/bin/sh\nexec '{}' \"$@\"\n", program.display()),
    );
    let commit = |rows: &str| {
        fs::write(root.join(name), rows).unwrap();
        git(root, &["add", name]);
        git(root, &["commit", "-qm", "rows"]);
        git(root, &["rev-parse", "HEAD"])
    };
    let start = commit(base);
    let main = commit(incoming);
    git(root, &["update-ref", "refs/remotes/origin/main", &start]);
    git(root, &["switch", "-qc", "topic", &start]);
    let topic = commit(branch);
    let merge = git(
        root,
        &[
            "commit-tree",
            "HEAD^{tree}",
            "-p",
            &topic,
            "-p",
            &main,
            "-m",
            "joined",
        ],
    );
    git(root, &["update-ref", "refs/heads/topic", &merge]);
    compare(root, "merges", &["fast"], "", ok);
}

#[test]
fn a_table_that_holds_the_incoming_rows_dropped_nothing() {
    let base = "id\na\nb\nc\nd\ne\nf\ng\nh\n";
    let added = "id\na\nnew\nb\nc\nd\ne\nf\ng\nh\n";
    // The branch holds the same new row in another place.
    let holds = "id\na\nb\nc\nd\ne\nf\ng\nh\nown\nnew\n";
    whole_file_merge("list.csv", base, added, holds, true);
    // Without the row, the edit is lost.
    let lost = "id\na\nb\nc\nd\ne\nf\ng\nh\nown\n";
    whole_file_merge("list.csv", base, added, lost, false);
    // Two copies came in, one is there.
    let twice = "id\na\nnew\nnew\nb\nc\nd\ne\nf\ng\nh\n";
    whole_file_merge("list.csv", base, twice, holds, false);
    // A row that the incoming side removed is still there.
    let removed = "id\na\nc\nd\ne\nf\ng\nh\n";
    whole_file_merge("list.csv", base, removed, lost, false);
    // A second copy of a row came in: one copy in the branch loses it.
    let doubled = "id\na\na\nb\nc\nd\ne\nf\ng\nh\n";
    whole_file_merge("list.csv", base, doubled, lost, false);
    let both = "id\na\nb\nc\nd\ne\nf\ng\nh\nown\na\n";
    whole_file_merge("list.csv", base, doubled, both, true);
    // The incoming side changed the header: the old one is not enough.
    let renamed = "id,note\na\nnew\nb\nc\nd\ne\nf\ng\nh\n";
    whole_file_merge("list.csv", base, renamed, holds, false);
    // Only the case of the header differs.
    let shouted = "ID\na\nnew\nb\nc\nd\ne\nf\ng\nh\n";
    whole_file_merge("list.csv", base, shouted, holds, true);
    // The order of lines matters in any other file.
    whole_file_merge("list.txt", base, added, holds, false);
}

#[test]
fn anchor_and_learning_steps_use_the_working_tree_without_uv() {
    let dir = fixture();
    let root = dir.path();
    fs::create_dir_all(root.join("docs/plans")).unwrap();
    let table = root
        .join("docs/plans")
        .join("2026-11-04-rust-activation-fixture.tsv");
    fs::write(&table, "activation-manifest-v2\trev\tpartial\n").unwrap();
    let run = || invoke(root, true, "activation-anchors,learnings", &["fast"], "");
    let (first, events) = run();
    assert!(first.status.success(), "{first:?}");
    assert_eq!(events.len(), 2);
    assert_eq!(events[0]["name"], "activation-anchors");
    assert_eq!(events[1]["name"], "learnings");
    assert!(run().1.iter().all(|row| row["cached"] == true));
    fs::create_dir(root.join("docs/learnings")).unwrap();
    fs::write(root.join("docs/learnings").join("bad.md"), "bad").unwrap();
    let (bad, events) = run();
    assert!(!bad.status.success());
    assert_eq!(events[1]["ok"], false);
    fs::write(table, "old header").unwrap();
    let (stale, events) = run();
    assert!(!stale.status.success());
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["ok"], false);
}

#[test]
fn changing_terms_or_docs_cannot_keep_a_pass() {
    let dir = fixture();
    let root = dir.path();
    fs::write(root.join("notice file"), "qxzprivatefixture").unwrap();
    let steps = "docs,leaks,web-unit";
    compare(root, steps, &["fast"], "", true);
    let terms = root.join(".metrics/data/sensitive-terms.txt");
    fs::write(&terms, "qxzprivatefixture").unwrap();
    let rows = compare(root, steps, &["fast"], "", false);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["cached"], true);
    assert_eq!(rows[1]["name"], "leaks");
    assert_eq!(rows[1]["ok"], false);
    fs::write(&terms, "").unwrap();
    fs::write(root.join("docs").join("orphan.md"), "").unwrap();
    let rows = compare(root, steps, &["fast"], "", false);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["name"], "docs");
    assert_eq!(rows[0]["ok"], false);
}

#[test]
fn docs_and_leaks_work_without_wrappers_and_refuse_missing_keys() {
    let r = Runners::new(&[]);
    let root = r.repo.path();
    for name in ["check-docs.sh", "leak-check.sh"] {
        fs::remove_file(root.join("scripts").join(name)).unwrap();
    }
    let run = |mode: &str, folder: &str| {
        r.command(true)
            .current_dir(root.join(folder))
            .env("CHECK_STEPS", "docs,leaks")
            .env("CAREERBREW_HOME", root.join(".metrics/data"))
            .env("CAREERBREW_ENCRYPT", mode)
            .env("CAREERBREW_KEY_FILE", root.join(".metrics/key"))
            .env("HOME", root)
            .arg("fast")
            .output()
            .unwrap()
    };
    let ok = run("off", "");
    assert!(ok.status.success(), "{ok:?}");
    assert!(String::from_utf8(ok.stdout)
        .unwrap()
        .contains("0 finding(s)"));
    let bad = run("on", "");
    assert!(!bad.status.success());
    assert!(String::from_utf8(bad.stderr)
        .unwrap()
        .contains("cannot read configured terms"));
    assert!(!root.join(".metrics/key").exists());
    assert!(!run("off", "docs").status.success());
}

#[test]
fn evals_require_fresh_build_artifacts_and_recheck_external_state() {
    let r = Runners::new(&[]);
    let bin = r.outside.path();
    let cargo = bin.join("cargo");
    fs::remove_file(&cargo).unwrap();
    executable(
        &cargo,
        r#"#!/bin/sh
set -eu
[ -z "${CHECK_STEPS-}${RUST_TEST_GROUP-}" ]
[ "$*" = "build --locked --quiet --message-format=json-render-diagnostics -p careerbrew-cli -p careerbrew-voice --bin eval-cases --bin careerbrew-native" ]
cat "$ARTIFACTS"
[ "$MODE" != build ]
"#,
    );
    let runner = bin.join("eval cases");
    let cli = bin.join("native");
    executable(
        &runner,
        r#"#!/bin/sh
set -eu
[ -z "${CHECK_STEPS-}${RUST_TEST_GROUP-}" ]
[ "$1" = --cli ]
[ "$2" = "$EXPECTED_CLI" ]
echo called >>"$CALLS"
"$2"
"#,
    );
    executable(&cli, "#!/bin/sh\n[ \"$MODE\" != case ]\n");
    let artifact = |name: &str, path: &Path| {
        serde_json::json!({"reason":"compiler-artifact","target":{"kind":["bin"],"name":name},"executable":path}).to_string()
    };
    let first = artifact("eval-cases", &runner);
    let complete = format!(
        "{{\"reason\":\"build-script-executed\"}}\n{first}\n{}\n",
        artifact("careerbrew-native", &cli)
    );
    let calls = bin.join("eval-calls");
    let run = |mode: &str, artifacts: &str, enabled: &str| {
        fs::write(bin.join("artifacts"), artifacts).unwrap();
        fs::write(&calls, "").unwrap();
        let out = r
            .command(true)
            .env("CHECK_STEPS", "native-evals")
            .env("CHECK_EVALS", enabled)
            .env("RUST_TEST_GROUP", "xtask")
            .env("MODE", mode)
            .env("ARTIFACTS", bin.join("artifacts"))
            .env("CALLS", &calls)
            .env("EXPECTED_CLI", &cli)
            .arg("fast")
            .output()
            .unwrap();
        (out, fs::read_to_string(&calls).unwrap())
    };
    fs::remove_dir(r.repo.path().join("web/node_modules")).unwrap();
    let key = r.seed("native-evals");
    let (ok, log) = run("clean", &complete, "1");
    assert!(ok.status.success(), "{ok:?}");
    assert_eq!(log, "called\n");
    let (bad, log) = run("case", &complete, "1");
    assert!(!bad.status.success());
    assert_eq!(log, "called\n");
    for (mode, artifacts, enabled) in [
        ("build", complete.as_str(), "1"),
        ("clean", &first, "1"),
        ("clean", "invalid", "1"),
        ("clean", &format!("{complete}{first}"), "1"),
        ("clean", &complete, "0"),
    ] {
        let (out, log) = run(mode, artifacts, enabled);
        assert!(!out.status.success(), "{out:?}");
        assert!(log.is_empty());
    }
    r.unchanged("native-evals", &key);
}

#[test]
fn ordinary_evals_use_the_reference_and_never_reuse_external_labels() {
    let r = Runners::new(&[]);
    let script = r.repo.path().join("evals/run.sh");
    fs::create_dir(script.parent().unwrap()).unwrap();
    let run = || {
        r.command(true)
            .env("CHECK_STEPS", "evals")
            .env("CHECK_EVALS", "1")
            .arg("fast")
            .output()
            .unwrap()
    };
    let absent = run();
    assert!(!absent.status.success());
    assert!(String::from_utf8(absent.stderr)
        .unwrap()
        .contains("evals/run.sh is missing"));
    executable(
        &script,
        r#"#!/bin/sh
set -eu
[ -z "${CHECK_STEPS-}${RUST_TEST_GROUP-}" ]
echo reference
[ ! -s "$FAKE_GATE_FAILURE" ]
"#,
    );
    let key = r.seed("evals");
    let first = run();
    assert!(first.status.success(), "{first:?}");
    assert!(first.stdout.starts_with(b"reference\n"));
    fs::write(r.outside.path().join("fail"), "new labels").unwrap();
    let second = run();
    assert!(!second.status.success());
    assert!(second.stdout.starts_with(b"reference\n"));
    assert!(!r.outside.path().join("calls").exists());
    r.unchanged("evals", &key);
}

#[test]
fn a_python_file_left_without_pyproject_fails_the_gate() {
    let dir = fixture();
    let root = dir.path();
    fs::write(
        root.join("Cargo.toml"),
        "\n[workspace.metadata.careerbrew]\n",
    )
    .unwrap();
    fs::create_dir_all(root.join("crates/cbcli/registry")).unwrap();
    fs::create_dir_all(root.join("src/careerbrew")).unwrap();
    // The script asks `cargo xtask python-retired`: give it the real answer.
    executable(
        &root.join("bin/cargo"),
        "#!/bin/sh\n[ \"$*\" != 'xtask python-retired' ] || exec \"$REFERENCE_SCAN\" python-retired\n",
    );
    let left = root.join("src/careerbrew/left.py");
    for native in [false, true] {
        fs::write(&left, "").unwrap();
        let (out, _) = invoke(root, native, "format", &[], "");
        assert!(!out.status.success(), "native={native}: {out:?}");
        fs::remove_file(&left).unwrap();
        let (out, _) = invoke(root, native, "format", &[], "");
        assert!(out.status.success(), "native={native}: {out:?}");
    }
}
