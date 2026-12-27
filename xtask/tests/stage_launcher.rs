use std::{
    fs,
    os::unix::fs::{symlink, PermissionsExt},
    path::Path,
    process::{Command, Output},
};

const STAGE: &str = env!("CARGO_BIN_EXE_stage-launcher");

fn executable(path: &Path, content: &str) {
    fs::write(path, content).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

fn compare(linked: bool, force: bool, foreign: bool) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().canonicalize().unwrap();
    let root = dir.join("sample checkout");
    let bin = dir.join("bin");
    let cli = dir.join("candidate's CLI");
    let launcher = bin.join("careerbrew");
    fs::create_dir(&root).unwrap();
    fs::create_dir(&bin).unwrap();
    if linked {
        fs::write(root.join(".git"), "gitdir: unused\n").unwrap();
    }
    if foreign {
        fs::write(&launcher, "mine\n").unwrap();
    }
    executable(&cli, "#!/bin/sh\nprintf '<%s>\\n' \"$@\"\nexit 7\n");
    executable(&dir.join("uv"),"#!/bin/sh\n[ \"$1 $2 $3 $4\" = \"run --project $ROOT careerbrew\" ] || exit 3\nshift 4\nexec \"$CLI\" \"$@\"\n");
    let run = |mut cmd: Command| -> Output {
        cmd.current_dir(&dir)
            .env_clear()
            .env("PATH", format!("{}:/usr/bin:/bin", dir.display()))
            .env("HOME", &dir)
            .env("ROOT", &root)
            .env("CLI", &cli)
            .env("CAREERBREW_BIN_DIR", &bin)
            .env("CAREERBREW_LAUNCHER_FORCE", if force { "1" } else { "0" })
            .output()
            .unwrap()
    };
    let stage = |native| {
        let mut cmd = if native {
            Command::new(STAGE)
        } else {
            let mut cmd = Command::new("/bin/bash");
            cmd.arg(
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .parent()
                    .unwrap()
                    .join("scripts/install-launcher.sh"),
            );
            // The staged launcher starts the Python way.
            cmd.arg("--python");
            cmd
        };
        cmd.arg(&root);
        if native {
            cmd.arg(&bin).arg(&cli);
        }
        let out = run(cmd);
        assert!(out.status.success(), "{out:?}");
        if foreign {
            assert_eq!(fs::read_to_string(&launcher).unwrap(), "mine\n");
        } else if linked && !force {
            assert!(!launcher.exists());
        }
        let mut results = vec![out];
        if !foreign && (!linked || force) {
            for args in [vec!["where"], vec!["--one", "a b", "", "$HOME", "*"]] {
                let mut cmd = Command::new(&launcher);
                cmd.args(args);
                results.push(run(cmd));
            }
            assert_eq!(
                results[1].stdout,
                format!("{}\n", root.display()).as_bytes()
            );
            assert_eq!(results[2].status.code(), Some(7));
        }
        results
    };
    let reference = stage(false);
    if !foreign && launcher.exists() {
        fs::remove_file(&launcher).unwrap();
    }
    assert_eq!(stage(true), reference);
    assert_eq!(stage(true), reference);
}

#[test]
fn installed_forwarding_rerun_and_ownership() {
    compare(false, false, false);
    compare(true, false, false);
    compare(true, true, false);
    compare(false, false, true);
}

#[test]
fn preserve_symlinks_and_reject_invalid_cli() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let bin = dir.join("bin");
    fs::create_dir(&bin).unwrap();
    let launcher = bin.join("careerbrew");
    let cli = dir.join("missing");
    let stage = || {
        Command::new(STAGE)
            .args([dir, &bin, &cli])
            .output()
            .unwrap()
    };
    assert!(!stage().status.success());
    assert!(!launcher.exists());
    symlink(&cli, &launcher).unwrap();
    assert!(stage().status.success());
    assert_eq!(fs::read_link(&launcher).unwrap(), cli);
}
