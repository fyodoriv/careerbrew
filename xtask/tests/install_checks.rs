//! Differential controls for the install retry and opt-in doctor check.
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
fn apt_waits_for_a_posix_writer_and_releases_the_lock() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("lock");
    let mut oracle = Command::new("python3");
    oracle.arg("-c").arg("import runpy,sys,pathlib;runpy.run_path(sys.argv[1])['wait_for_apt'](pathlib.Path(sys.argv[2]))").arg(Path::new(ROOT).join("scripts/wait-for-apt.py"));
    let mut native = Command::new(env!("CARGO_BIN_EXE_wait-for-apt"));
    for cmd in [&mut oracle, &mut native] {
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
        fs::remove_file(&path).unwrap();
    }
}

fn fixture(root: &Path) {
    let tools = root.join(TOOLS);
    fs::create_dir_all(&tools).unwrap();
    fs::create_dir(root.join("scripts")).unwrap();
    let checker = "scripts/check-artifact-preflight.py";
    fs::copy(Path::new(ROOT).join(checker), root.join(checker)).unwrap();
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
        "good", "old", "major", "invalid", "npm", "missing", "version", "modules", "package",
        "metadata", "lock", "manifest", "engines", "scripts",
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
                    _ => "v24.15.0",
                },
            ),
            ("npm", if fault == "npm" { "12.2.2" } else { "12.2.1" }),
        ] {
            let exe = root.join(name);
            fs::write(&exe, format!("#!/bin/sh\necho {version}\n")).unwrap();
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
        let mut python = Command::new("python3");
        python.arg("scripts/check-artifact-preflight.py");
        let mut rust = Command::new(env!("CARGO_BIN_EXE_check-artifact-preflight"));
        let path = std::env::join_paths(
            std::iter::once(root.to_owned())
                .chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
        )
        .unwrap();
        let run = |cmd: &mut Command| cmd.current_dir(root).env("PATH", &path).output().unwrap();
        let expected = run(&mut python);
        assert_eq!(
            expected.status.code(),
            Some(i32::from(fault != "good")),
            "{fault}"
        );
        assert!(expected.stderr.is_empty());
        assert_eq!(run(&mut rust), expected, "{fault}");
    }
}
