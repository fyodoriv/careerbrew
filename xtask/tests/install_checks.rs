//! Differential controls for the install retry and opt-in doctor check.
#[path = "support/oracle.rs"]
mod oracle;
use serde_json::{json, Value};
use std::{
    fs,
    os::unix::fs::{symlink, PermissionsExt},
    path::Path,
    process::Command,
    time::Duration,
};
use wait_timeout::ChildExt;

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/..");
const TOOLS: &str = "evals/fixtures/artifact-proof/source-preflight-v3-tools";

#[test]
fn apt_skips_missing_locks_without_creating_them() {
    let dir = tempfile::tempdir().unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_wait-for-apt"))
        .current_dir(dir.path())
        .args(["lists", "frontend", "dpkg", "archives"])
        .spawn()
        .unwrap();
    assert!(child
        .wait_timeout(Duration::from_secs(2))
        .unwrap()
        .unwrap()
        .success());
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
}

fn hold_writer(path: &Path) -> fs::File {
    use std::os::fd::AsRawFd;
    let file = fs::File::create(path).unwrap();
    // SAFETY: the file stays open until the caller drops it.
    assert_eq!(
        unsafe { libc::lockf(file.as_raw_fd(), libc::F_TLOCK, 0) },
        0
    );
    file
}

#[test]
fn apt_waits_for_the_second_lock_even_when_the_first_is_missing() {
    let dir = tempfile::tempdir().unwrap();
    let writer = hold_writer(&dir.path().join("frontend"));
    let mut child = Command::new(env!("CARGO_BIN_EXE_wait-for-apt"))
        .current_dir(dir.path())
        .args(["lists", "frontend", "archives"])
        .spawn()
        .unwrap();
    assert!(child
        .wait_timeout(Duration::from_millis(250))
        .unwrap()
        .is_none());
    drop(writer);
    assert!(child
        .wait_timeout(Duration::from_secs(5))
        .unwrap()
        .unwrap()
        .success());
}

#[test]
fn apt_rechecks_the_free_list_lock_after_waiting_for_the_last_lock() {
    let dir = tempfile::tempdir().unwrap();
    let lists = dir.path().join("lists");
    fs::File::create(&lists).unwrap();
    let archives = hold_writer(&dir.path().join("archives"));
    let mut child = Command::new(env!("CARGO_BIN_EXE_wait-for-apt"))
        .current_dir(dir.path())
        .args(["lists", "frontend", "dpkg", "archives"])
        .spawn()
        .unwrap();
    assert!(child
        .wait_timeout(Duration::from_millis(250))
        .unwrap()
        .is_none());
    let writer = hold_writer(&lists);
    drop(archives);
    assert!(child
        .wait_timeout(Duration::from_millis(250))
        .unwrap()
        .is_none());
    drop(writer);
    assert!(child
        .wait_timeout(Duration::from_secs(5))
        .unwrap()
        .unwrap()
        .success());
}

#[test]
fn apt_waits_for_a_posix_writer_and_releases_the_lock() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("lock");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_wait-for-apt"));
    cmd.arg(&path);
    assert!(cmd.status().unwrap().success());
    assert!(!path.exists());
    let file = fs::File::create(&path).unwrap();
    use std::os::fd::AsRawFd;
    // SAFETY: file stays open for both lock operations.
    assert_eq!(unsafe { libc::lockf(file.as_raw_fd(), libc::F_LOCK, 0) }, 0);
    let mut child = cmd.spawn().unwrap();
    assert!(child
        .wait_timeout(Duration::from_millis(250))
        .unwrap()
        .is_none());
    drop(file);
    assert!(child
        .wait_timeout(Duration::from_secs(5))
        .unwrap()
        .unwrap()
        .success());
    assert!(cmd.status().unwrap().success());
    // A successful wait must leave the file unlocked for a new writer.
    let next = fs::OpenOptions::new().write(true).open(&path).unwrap();
    // SAFETY: next remains open for this nonblocking lock attempt.
    assert_eq!(
        unsafe { libc::lockf(next.as_raw_fd(), libc::F_TLOCK, 0) },
        0
    );
}

fn fixture(root: &Path) {
    let tools = root.join(TOOLS);
    fs::create_dir_all(&tools).unwrap();
    for name in ["package.json", "package-lock.json"] {
        fs::copy(Path::new(ROOT).join(TOOLS).join(name), tools.join(name)).unwrap();
    }
    let lock: Value =
        serde_json::from_slice(&fs::read(tools.join("package-lock.json")).unwrap()).unwrap();
    for (name, record) in lock["packages"].as_object().unwrap() {
        if name.is_empty() {
            continue;
        }
        let dir = tools.join(name);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("package.json"),
            json!({"version":record["version"]}).to_string(),
        )
        .unwrap();
    }
}

#[test]
fn doctor_matches_isolated_tooling_and_rejects_planted_faults() {
    for fault in [
        "good",
        "old",
        "major",
        "invalid",
        "npm",
        "missing",
        "version",
        "modules",
        "package",
        "metadata",
        "lock",
        "manifest",
        "engines",
        "scripts",
        "newer",
        "v20",
        "zero",
        "nonode",
        "npmold",
        "npmbad",
        "nonpm",
        "wrongversion",
        "lockmismatch",
    ] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fixture(root);
        for (name, version) in [
            (
                "node",
                match fault {
                    "old" => "v24.14.9",
                    "major" => "v25.0.0",
                    "invalid" => "v24.15.0beta",
                    "newer" => "v24.21.0",
                    "v20" => "v20.19.0",
                    "zero" => "v24.0.0",
                    "nonode" => "",
                    _ => "v24.15.0",
                },
            ),
            (
                "npm",
                match fault {
                    "npm" => "12.2.2",
                    "npmold" => "12.2.0",
                    "npmbad" => "not-a-version",
                    "nonpm" => "",
                    _ => "12.2.1",
                },
            ),
        ] {
            let exe = root.join(name);
            // An empty version stands for a missing tool: no output, exit 1.
            let body = if version.is_empty() {
                "exit 1".to_string()
            } else {
                format!("echo {version}")
            };
            fs::write(&exe, format!("#!/bin/sh\n{body}\n")).unwrap();
            fs::set_permissions(exe, fs::Permissions::from_mode(0o700)).unwrap();
        }
        let tools = root.join(TOOLS);
        let package = tools.join("node_modules/parse5/package.json");
        match fault {
            "missing" => fs::remove_file(package).unwrap(),
            "version" => fs::write(package, "{}").unwrap(),
            "modules" | "package" | "metadata" => {
                let target = match fault {
                    "modules" => tools.join("node_modules"),
                    "package" => tools.join("node_modules/parse5"),
                    _ => package,
                };
                let moved = root.join("outside");
                fs::rename(&target, &moved).unwrap();
                symlink(moved, target).unwrap();
            }
            "lock" => fs::write(tools.join("package-lock.json"), "{}").unwrap(),
            "wrongversion" => fs::write(package, r#"{"version":"7.3.0"}"#).unwrap(),
            "lockmismatch" => {
                let file = tools.join("package-lock.json");
                let mut lock: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
                lock["packages"]["node_modules/parse5"]["version"] = json!("7.3.0");
                fs::write(file, lock.to_string()).unwrap();
            }
            "manifest" | "engines" | "scripts" => {
                let file = tools.join("package.json");
                let mut data: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
                data[if fault == "manifest" {
                    "devDependencies"
                } else {
                    fault
                }] = json!({"extra":"1"});
                fs::write(file, data.to_string()).unwrap();
            }
            _ => {}
        }
        let mut rust = Command::new(env!("CARGO_BIN_EXE_check-artifact-preflight"));
        let path = std::env::join_paths(
            std::iter::once(root.to_owned())
                .chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
        )
        .unwrap();
        let run = |cmd: &mut Command| cmd.current_dir(root).env("PATH", &path).output().unwrap();
        // What the retired scripts/check-artifact-preflight.py printed.
        let expected = oracle::expected("install_checks", root);
        assert_eq!(
            expected.status.code(),
            Some(i32::from(fault != "good" && fault != "newer")),
            "{fault}"
        );
        assert!(expected.stderr.is_empty());
        assert_eq!(run(&mut rust), expected, "{fault}");
    }
}

/// The opt-in doctor block runs the native checker only when asked
/// (ported from tests/unit/test_artifact_preflight_doctor.py).
#[test]
fn the_optional_doctor_block_runs_the_native_checker_only_when_enabled() {
    let text = fs::read_to_string(Path::new(ROOT).join("scripts/doctor.sh")).unwrap();
    let (_, rest) = text
        .split_once("# Optional artifact source-preflight tooling.")
        .unwrap();
    let (block, _) = rest
        .split_once("# End optional artifact source-preflight tooling.")
        .unwrap();
    for enabled in [None, Some("0"), Some("1")] {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("bin");
        fs::create_dir(&bin).unwrap();
        let cargo = bin.join("cargo");
        fs::write(
            &cargo,
            "#!/bin/bash\nprintf '%s\\n' \"$*\" >> checker-calls\n",
        )
        .unwrap();
        fs::set_permissions(&cargo, fs::Permissions::from_mode(0o700)).unwrap();
        let mut cmd = Command::new("/bin/bash");
        cmd.arg("-c")
            .arg(format!("fails=0\n{block}\nexit \"$fails\""))
            .current_dir(dir.path())
            .env_clear()
            .env("PATH", format!("{}:/usr/bin:/bin", bin.display()));
        if let Some(value) = enabled {
            cmd.env("CAREERBREW_CHECK_ARTIFACT_PREFLIGHT", value);
        }
        let out = cmd.output().unwrap();
        assert!(out.status.success(), "{enabled:?}: {out:?}");
        let calls = fs::read_to_string(dir.path().join("checker-calls")).ok();
        let expected = (enabled == Some("1")).then(|| {
            "run --quiet --locked --offline -p careerbrew-xtask --bin check-artifact-preflight\n"
                .to_string()
        });
        assert_eq!(calls, expected, "{enabled:?}");
    }
}

#[test]
fn chromium_retries_wait_on_the_native_lock_with_a_deadline() {
    for (name, job) in [("gate-part", "part"), ("visual-pictures", "draw")] {
        let source =
            fs::read_to_string(Path::new(ROOT).join(format!(".github/workflows/{name}.yml")))
                .unwrap();
        let workflow = yaml_rust2::YamlLoader::load_from_str(&source).unwrap();
        let steps = workflow[0]["jobs"][job]["steps"].as_vec().unwrap();
        let index = steps
            .iter()
            .position(|step| step["id"].as_str() == Some("browser"))
            .unwrap();
        let wait = &steps[index + 1];
        let retry = &steps[index + 2];
        let trigger = retry["if"].as_str().unwrap();
        assert!(trigger.contains("steps.browser.outcome != 'success'"));
        assert_eq!(
            wait["if"].as_str().unwrap(),
            format!("runner.os == 'Linux' && {trigger}")
        );
        assert_eq!(wait["run"].as_str().unwrap(),"cargo build --locked -p careerbrew-xtask --bin wait-for-apt && sudo timeout 120s target/debug/wait-for-apt");
        assert_eq!(
            retry["run"].as_str(),
            Some("npx playwright install --with-deps chromium")
        );
    }
}
