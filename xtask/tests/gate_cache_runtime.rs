//! Exercise the real gate scripts in disposable repositories. All project
//! tools are local stand-ins, so even the e2e probe runs no project suite.
use std::{
    collections::HashMap,
    fs,
    io::Write,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    time::{Duration, UNIX_EPOCH},
};
use wait_timeout::ChildExt;

#[path = "support/cache_cases.rs"]
mod cache_cases;
#[path = "support/gate_primary.rs"]
mod gate_primary;
#[path = "support/new_git.rs"]
mod new_git;
#[path = "support/process_identity.rs"]
mod process_identity;

struct Repo {
    dir: tempfile::TempDir,
    native_steps: Option<&'static str>,
}

const RUST: &str = "docs leaks rust-fmt rust-clippy rust-test rust-inventory";

fn stub(path: &Path, body: &str) {
    fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

fn success(out: Output) -> String {
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

fn failed(out: Output, step: &str) {
    assert!(!out.status.success(), "{out:?}");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains(&format!("step '{step}' failed")),
        "{out:?}"
    );
    assert!(
        !String::from_utf8_lossy(&out.stdout).contains(&format!("{step} cached")),
        "{out:?}"
    );
}

impl Repo {
    // Run the same assertions on the original gate and the corresponding
    // native steps. Give each its own index, tool stubs and cache.
    fn both(files: &[&str], steps: &'static str) -> [Self; 2] {
        [None, Some(steps)].map(|native_steps| Self::fixture(files, native_steps))
    }

    fn fixture(files: &[&str], native_steps: Option<&'static str>) -> Self {
        let repo = Self {
            dir: tempfile::tempdir().unwrap(),
            native_steps,
        };
        let scripts = repo.root().join("scripts");
        fs::create_dir_all(&scripts).unwrap();
        fs::create_dir(repo.home().join("bin")).unwrap();
        fs::create_dir(repo.home().join("synthetic")).unwrap();
        for name in ["check.sh", "checksum.sh", "input-key.sh"] {
            fs::copy(
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../scripts")
                    .join(name),
                scripts.join(name),
            )
            .unwrap();
        }
        for name in ["check-docs.sh", "leak-check.sh", "e2e.sh", "native.sh"] {
            stub(&scripts.join(name), "exit 0");
        }
        for name in ["uv", "npm", "cargo", "gitleaks"] {
            repo.tool(name, "exit 0");
        }
        // A script, not a link: a test that replaces it must not write to git.
        repo.tool(
            "git",
            &format!("exec '{}' \"$@\"", new_git::git_program().display()),
        );
        repo.write(".gitignore", ".metrics/\n");
        repo.write("notes.txt", "one\n");
        fs::create_dir(repo.root().join("docs")).unwrap();
        repo.write("docs/README.md", "(user-stories.md)\n");
        repo.write("docs/user-stories.md", "");
        for file in files {
            repo.write(file, "{}\n");
        }
        repo.git(&["init", "-q", "-b", "main"]);
        repo.git(&["add", "-A"]);
        repo.git(&["commit", "-qm", "fixture"]);
        repo
    }

    fn home(&self) -> &Path {
        self.dir.path()
    }
    fn root(&self) -> PathBuf {
        self.home().join("repo")
    }
    fn write(&self, path: &str, body: &str) {
        fs::write(self.root().join(path), body).unwrap();
    }
    fn tool(&self, name: &str, body: &str) {
        stub(&self.home().join("bin").join(name), body);
    }

    fn command(&self, name: &str) -> Command {
        let mut cmd = Command::new(name);
        cmd.current_dir(self.root())
            .env_clear()
            .env("HOME", self.home())
            .env(
                "PATH",
                std::env::join_paths([self.home().join("bin"), "/usr/bin".into(), "/bin".into()])
                    .unwrap(),
            )
            .env("LC_ALL", "C")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_ALLOW_PROTOCOL", "")
            .env("GIT_AUTHOR_NAME", "Test")
            .env("GIT_COMMITTER_NAME", "Test")
            .env("GIT_AUTHOR_EMAIL", "test@example.com")
            .env("GIT_COMMITTER_EMAIL", "test@example.com");
        cmd
    }

    fn git(&self, args: &[&str]) -> String {
        success(self.command("git").args(args).output().unwrap())
    }

    fn run(&self, fresh: bool, e2e: bool) -> Output {
        self.run_configured(fresh, e2e, |_| {})
    }

    fn run_configured(
        &self,
        fresh: bool,
        e2e: bool,
        configure: impl FnOnce(&mut Command),
    ) -> Output {
        let mut cmd = if let Some(steps) = self.native_steps {
            let mut cmd = self.command(env!("CARGO_BIN_EXE_careerbrew-xtask"));
            cmd.arg("gate-steps")
                .env("CHECK_STEPS", steps)
                .env("CAREERBREW_HOME", self.home().join("synthetic"))
                .env("CAREERBREW_KEY_FILE", self.home().join("key"))
                .env("CAREERBREW_ENCRYPT", "off")
                .env("CAREERBREW_EVENTS", "off")
                .env("E2E_JOBS", "1");
            cmd
        } else {
            let mut cmd = self.command("bash");
            cmd.arg("scripts/check.sh");
            cmd
        };
        if !e2e {
            cmd.arg("fast");
        }
        if fresh {
            cmd.env("NO_CACHE", "1");
        }
        configure(&mut cmd);
        let mut child = cmd
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        if child
            .wait_timeout(Duration::from_secs(60))
            .unwrap()
            .is_none()
        {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("synthetic gate timed out");
        }
        child.wait_with_output().unwrap()
    }

    fn fast(&self) -> Output {
        self.run(false, false)
    }

    fn events(&self) -> HashMap<String, bool> {
        self.events_for(false, |_| {})
    }

    fn events_for(&self, e2e: bool, configure: impl FnOnce(&mut Command)) -> HashMap<String, bool> {
        let log = self.root().join(".metrics/events.jsonl");
        let offset = fs::metadata(&log).map_or(0, |m| m.len() as usize);
        success(self.run_configured(false, e2e, configure));
        fs::read_to_string(log).unwrap()[offset..]
            .lines()
            .map(|line| {
                let event: serde_json::Value = serde_json::from_str(line).unwrap();
                (
                    event["name"].as_str().unwrap().to_owned(),
                    event["cached"].as_bool().unwrap_or(false),
                )
            })
            .collect()
    }

    fn key(&self, step: &str) -> String {
        let mut cmd = self.command("bash");
        cmd.arg("scripts/input-key.sh");
        if !step.is_empty() {
            let scope = success(
                self.command("bash")
                    .args(["scripts/check.sh", "inputs", step])
                    .output()
                    .unwrap(),
            );
            cmd.args(
                scope
                    .strip_prefix(&format!("{step}\t"))
                    .unwrap()
                    .split_whitespace(),
            );
        }
        let key = success(cmd.output().unwrap());
        assert!(!key.trim().is_empty());
        key
    }

    fn cache(&self, step: &str) -> PathBuf {
        self.root()
            .join(if self.native_steps.is_some() {
                ".metrics/native-cache"
            } else {
                ".metrics/cache"
            })
            .join(step)
    }

    fn seed(&self, step: &str, key: &str) {
        let path = self.cache(step);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, key).unwrap();
        fs::File::open(path)
            .unwrap()
            .set_modified(UNIX_EPOCH + Duration::from_secs(1))
            .unwrap();
    }

    fn unchanged(&self, step: &str, key: &str) {
        let path = self.cache(step);
        assert_eq!(fs::read_to_string(&path).unwrap(), key);
        assert_eq!(
            fs::metadata(path).unwrap().modified().unwrap(),
            UNIX_EPOCH + Duration::from_secs(1)
        );
    }

    fn calls(&self, expected: &str) {
        assert_eq!(
            fs::read_to_string(self.home().join("calls")).unwrap(),
            expected
        );
    }
}

#[test]
fn replaced_runner_fails_with_and_without_legacy_success() {
    for (step, prefix) in [
        ("lint", "run ruff check"),
        ("format", "run ruff format"),
        ("types", "run pyright"),
    ] {
        for repo in Repo::both(&["pyproject.toml"], step) {
            success(repo.fast());
            let before = repo.key("");
            let key = repo.key(step);
            repo.seed(step, &key);
            repo.tool(
                "uv",
                &format!(r#"case "$*" in "{prefix}"|"{prefix} "*) exit 17 ;; esac"#),
            );
            assert_eq!(repo.key(""), before);
            assert_eq!(repo.key(step), key);
            for fresh in [false, true] {
                failed(repo.run(fresh, false), step);
                repo.unchanged(step, &key);
            }
        }
    }
}

#[test]
fn external_input_changes_even_when_runner_and_repository_do_not() {
    for (step, label) in [("e2e", "e2e"), ("web-types", "web"), ("types", "js")] {
        for repo in Repo::both(&["package.json"], step) {
            let e2e = step == "e2e";
            if step != "types" {
                fs::remove_file(repo.root().join("package.json")).unwrap();
            }
            if step == "web-types" {
                fs::create_dir_all(repo.root().join("web/node_modules")).unwrap();
                repo.write("web/package.json", "{}\n");
            }
            let runner = if e2e && repo.native_steps.is_some() {
                fs::create_dir_all(repo.root().join("tests/e2e")).unwrap();
                repo.root().join("tests/e2e/us-01-sample.sh")
            } else if e2e {
                repo.root().join("scripts/e2e.sh")
            } else {
                repo.home().join("bin/npm")
            };
            let flag = if step == "types" {
                "--if-present"
            } else {
                "--silent"
            };
            let guard = if e2e {
                String::new()
            } else {
                format!(r#"[ "$1 $2 $3" = "run {flag} typecheck" ] || exit 0"#)
            };
            stub(
                &runner,
                &format!(
                    r#"{guard}
echo {label} >> "$HOME/calls"
test ! -f "$HOME/bad""#
                ),
            );
            let bytes = fs::read(&runner).unwrap();
            let key = repo.key(step);
            success(repo.run(false, e2e));
            let call = format!("{label}\n");
            repo.calls(&call);
            let legacy = if step == "types" {
                key.as_str()
            } else {
                key.trim()
            };
            repo.seed(step, legacy);
            fs::write(repo.home().join("bad"), "").unwrap();
            failed(repo.run(false, e2e), step);
            assert_eq!(fs::read(runner).unwrap(), bytes);
            assert_eq!(repo.key(step), key);
            repo.calls(&call.repeat(2));
            if step == "types" {
                failed(repo.run(true, false), step);
                repo.calls(&call.repeat(3));
            }
            repo.unchanged(step, legacy);
        }
    }
}

#[test]
fn type_checks_preserve_order_skips_and_legacy_entries() {
    for (case, expected, passes) in [
        ("js-only", "js\n", false),
        ("python-only", "python\n", false),
        ("both", "js\npython\n", true),
        ("python-fails", "js\npython\n", false),
        ("js-fails", "js\n", false),
        ("unavailable", "js\n", true),
        ("no-cache-file", "js\npython\n", true),
        ("optional", "optional\n", true),
    ] {
        let python = !matches!(case, "js-only" | "optional");
        for repo in Repo::both(
            if python {
                &["package.json", "pyproject.toml"]
            } else {
                &["package.json"]
            },
            "docs types",
        ) {
            if case == "python-only" {
                fs::remove_file(repo.root().join("package.json")).unwrap();
            }
            let label = if case == "optional" { "optional" } else { "js" };
            let js_status = if matches!(case, "js-only" | "js-fails") {
                17
            } else {
                0
            };
            let py_status = if matches!(case, "python-only" | "python-fails") {
                19
            } else {
                0
            };
            let version_status = if case == "unavailable" { 5 } else { 0 };
            repo.tool(
                "npm",
                &format!(
                    r#"
if [ "$1 $2 $3" = "run --if-present typecheck" ]; then
  echo {label} >> "$HOME/calls"
  exit {js_status}
fi"#
                ),
            );
            repo.tool(
                "uv",
                &format!(
                    r#"
if [ "$1 $2 $3" = "run --quiet pyright" ]; then
  echo version >> "$HOME/version"
  exit {version_status}
fi
if [ "$1 $2" = "run pyright" ]; then
  echo python >> "$HOME/calls"
  exit {py_status}
fi"#
                ),
            );
            let key = repo.key("types");
            if case != "no-cache-file" {
                repo.seed("types", &key);
            }
            let runs = if matches!(case, "both" | "python-fails") {
                2
            } else {
                1
            };
            for n in 1..=runs {
                let out = repo.run(n == 2 && case == "python-fails", false);
                if passes {
                    let stdout = success(out);
                    if n == 2 {
                        assert!(stdout.contains("docs cached (inputs unchanged)"));
                    }
                } else {
                    failed(out, "types");
                }
                repo.calls(&expected.repeat(n));
                let version = repo.home().join("version");
                if python && case != "js-fails" {
                    assert_eq!(fs::read_to_string(version).unwrap(), "version\n".repeat(n));
                } else {
                    assert!(!version.exists());
                }
                assert_eq!(repo.key("types"), key);
                if case == "no-cache-file" {
                    assert!(!repo.cache("types").exists());
                } else {
                    repo.unchanged("types", &key);
                }
            }
        }
    }
}

#[test]
fn replaced_cargo_cannot_reuse_success() {
    for (command, step) in [
        ("fmt", "rust-fmt"),
        ("clippy", "rust-clippy"),
        ("test", "rust-test"),
        // The content steps also run `cargo xtask` (#452); fail only the inventory command.
        ("xtask migration", "rust-inventory"),
    ] {
        for repo in Repo::both(&["Cargo.toml"], RUST) {
            success(repo.fast());
            let events = repo.events();
            for name in [
                "rust-fmt",
                "rust-clippy",
                "rust-test",
                "rust-inventory",
                "leaks",
            ] {
                assert!(!events[name]);
            }
            assert!(events["docs"]);
            repo.tool(
                "cargo",
                &format!(r#"case "$*" in "{command}"*) exit 1;; esac"#),
            );
            failed(repo.fast(), step);
        }
    }
}

#[test]
fn cargo_observes_runtime_and_staged_sources() {
    for repo in Repo::both(&["Cargo.toml"], RUST) {
        let runtime = repo.home().join("runtime");
        fs::write(&runtime, "ok\n").unwrap();
        repo.tool(
            "cargo",
            r#"if [ "$1" = test ]; then test "$(cat "$HOME/runtime")" = ok; fi"#,
        );
        success(repo.fast());
        fs::write(runtime, "bad\n").unwrap();
        failed(repo.fast(), "rust-test");

        repo.tool("cargo", r#"if [ "$1 $2" = "xtask migration" ] && git ls-files --error-unmatch unassigned.rs >/dev/null 2>&1; then
  exit 1
fi"#);
        success(repo.fast());
        repo.write("unassigned.rs", "// synthetic source\n");
        repo.git(&["add", "unassigned.rs"]);
        failed(repo.fast(), "rust-inventory");
    }
}

fn index_repos() -> [Repo; 2] {
    Repo::both(&["Cargo.toml"], RUST).map(|repo| {
        repo.tool(
            "cargo",
            r#"if [ "$1" = test ]; then git show :notes.txt | cmp -s - notes.txt; fi"#,
        );
        repo
    })
}

#[test]
fn unstaging_without_changing_working_bytes_exposes_failure() {
    for repo in index_repos() {
        repo.write("notes.txt", "two\n");
        repo.git(&["add", "notes.txt"]);
        for _ in 0..2 {
            assert!(!repo.events()["rust-test"]);
        }
        repo.git(&["restore", "--staged", "notes.txt"]);
        for _ in 0..2 {
            failed(repo.fast(), "rust-test");
        }
    }
}

#[test]
fn changed_head_keeps_unrelated_cache() {
    for repo in index_repos() {
        success(repo.fast());
        repo.git(&["commit", "--allow-empty", "-qm", "new revision"]);
        let events = repo.events();
        assert!(!events["rust-test"] && !events["leaks"] && events["docs"]);
    }
}

#[test]
fn unmerged_index_cannot_reuse_a_rust_pass() {
    for repo in index_repos() {
        success(repo.fast());
        repo.git(&["rm", "--cached", "notes.txt"]);
        fs::write(repo.home().join("blob"), "synthetic\n").unwrap();
        let blob = repo.git(&["hash-object", "-w", "../blob"]);
        let mut child = repo
            .command("git")
            .args(["update-index", "--index-info"])
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stdin = child.stdin.take().unwrap();
        for stage in 1..=3 {
            writeln!(stdin, "100644 {} {stage}\tnotes.txt", blob.trim()).unwrap();
        }
        drop(stdin);
        assert!(child.wait().unwrap().success());
        for _ in 0..2 {
            let out = repo.fast();
            assert!(!out.status.success());
            assert!(!String::from_utf8_lossy(&out.stdout).contains("rust-test cached"));
        }
    }
}

#[test]
fn changes_during_cargo_test_do_not_seed_a_cached_pass() {
    for mutation in [
        "git add notes.txt",
        "git commit --allow-empty -qm synthetic",
        "printf three > notes.txt",
    ] {
        for repo in Repo::both(&["Cargo.toml"], RUST) {
            repo.write("notes.txt", "two\n");
            repo.tool(
                "cargo",
                &format!(
                    r#"if [ "$1" = test ] && [ ! -f .metrics/changed ]; then
  {mutation} || exit 1
  touch .metrics/changed
fi"#
                ),
            );
            for _ in 0..3 {
                assert!(!repo.events()["rust-test"]);
                assert!(repo.root().join(".metrics/changed").exists());
            }
        }
    }
}

#[test]
fn missing_git_identity_does_not_cache_rust_or_leaks() {
    for condition in [
        r#"[ "$1" = write-tree ]"#,
        r#"[ "$1" = rev-parse ] && [ "$2" = --verify ]"#,
    ] {
        for repo in index_repos() {
            success(repo.fast());
            repo.tool(
                "git",
                &format!(
                    r#"if {condition}; then exit 1; fi
exec /usr/bin/git "$@""#
                ),
            );
            for _ in 0..2 {
                let events = repo.events();
                assert!(!events["rust-test"] && !events["leaks"]);
            }
        }
    }
}

// #1111: fixed answers in place of a real group, so no case depends on time.
#[test]
fn cleanup_accepts_a_group_that_ends_after_one_error() {
    let mut answers = [libc::EPERM, libc::ESRCH].into_iter();
    assert_eq!(gate_primary::group_left(|| answers.next().unwrap()), None);
}

#[test]
fn cleanup_refuses_an_error_that_stays() {
    assert_eq!(gate_primary::group_left(|| libc::EPERM), Some(libc::EPERM));
}

#[test]
fn cleanup_accepts_a_group_that_is_gone() {
    assert_eq!(gate_primary::group_left(|| libc::ESRCH), None);
}

// The real probe, on a group this test owns until the end.
#[test]
fn cleanup_refuses_a_group_that_is_alive() {
    use std::os::unix::process::CommandExt;
    let mut leader = Command::new("sleep")
        .arg("60")
        .process_group(0)
        .spawn()
        .unwrap();
    let pid = leader.id() as libc::pid_t;
    let left = gate_primary::group_left(|| gate_primary::group_probe(pid));
    leader.kill().unwrap();
    leader.wait().unwrap();
    assert_eq!(left, Some(0));
}
