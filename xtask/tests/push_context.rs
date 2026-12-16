use std::{
    fs,
    io::Write,
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Command, Stdio},
};

fn git(repo: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(repo)
        .args([
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@localhost",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=/dev/null",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap().trim().into()
}

fn repo() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "-q", "-b", "main"]);
    fs::create_dir(root.join("scripts")).unwrap();
    for (name, exit) in [("scripts/leak-check.sh", "PRIVACY"), ("gitleaks", "SECRET")] {
        let path = root.join(name);
        fs::write(
            &path,
            format!("#!/bin/sh\necho '{name}' \"$@\" >>calls\nexit \"${exit}\"\n"),
        )
        .unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }
    dir
}

fn compare(
    repo: &Path,
    base: &str,
    data: &[u8],
    privacy: &str,
    secret: &str,
    expected: i32,
) -> String {
    let run = |native| {
        fs::write(repo.join("calls"), "").unwrap();
        let mut cmd = if native {
            Command::new(env!("CARGO_BIN_EXE_verify-push-context"))
        } else {
            let mut c = Command::new("python3");
            c.arg(
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .parent()
                    .unwrap()
                    .join("scripts/verify-push-context.py"),
            );
            c
        };
        let mut child = cmd
            .current_dir(repo)
            .env_clear()
            .env("HOME", repo)
            .env("PATH", format!("{}:/usr/bin:/bin", repo.display()))
            .env("CAREERBREW_PUBLIC_ROOT", base)
            .env("PRIVACY", privacy)
            .env("SECRET", secret)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(data).unwrap();
        let out = child.wait_with_output().unwrap();
        assert_eq!(out.status.code(), Some(expected), "{out:?}");
        assert!(!format!("{out:?}").contains("REMOTE_CANARY"));
        (out, fs::read_to_string(repo.join("calls")).unwrap())
    };
    let old = run(false);
    assert_eq!(run(true), old);
    old.1
}

fn framed(rows: &str) -> String {
    format!("origin\0https://example.invalid/REMOTE_CANARY\0{rows}")
}

#[test]
fn bounded_records_fail_before_scans() {
    let dir = repo();
    let root = dir.path();
    let base = "1".repeat(40);
    let zero = "0".repeat(40);
    let row = format!("HEAD {base} refs/heads/topic {zero}\n");
    for data in [
        "".into(),
        framed(row.trim_end()),
        framed(&row.repeat(2)),
        framed(&row.repeat(1001)),
        framed(&"x".repeat(1024 * 1024)),
        framed(&row.replace("HEAD", "(delete)")),
        framed(&row.replace("refs/heads/topic", "bad")),
        framed(&row.replace(&base, &zero)),
        framed(&row.replace(&base, "bad")),
        framed(&row.replace("HEAD", "A\0B")),
        framed(&row).replace("origin", "bad\nremote"),
    ] {
        assert!(compare(root, &base, data.as_bytes(), "0", "0", 1).is_empty());
    }
    for data in [
        framed(""),
        framed(&row),
        framed(&format!("(delete) {zero} refs/heads/gone {base}\n")),
    ] {
        assert_eq!(
            compare(root, &base, data.as_bytes(), "0", "0", 0),
            "scripts/leak-check.sh\n"
        );
    }
}

#[test]
fn public_roots_and_all_commit_ranges() {
    let dir = repo();
    let root = dir.path();
    git(root, &["commit", "-qm", "base", "--allow-empty"]);
    let base = git(root, &["rev-parse", "HEAD"]);
    git(root, &["commit", "-qm", "tip", "--allow-empty"]);
    let tip = git(root, &["rev-parse", "HEAD"]);
    let data = framed(&format!(
        "HEAD {tip} refs/heads/a {base}\nHEAD {tip} refs/heads/b {}\n",
        "0".repeat(40)
    ));
    let log = compare(root, &base, data.as_bytes(), "0", "0", 0);
    assert_eq!(log.lines().count(), 3);
    assert!(log.contains(&format!("--log-opts=-m {base}..{tip}")));
    assert!(log.contains(&format!("--log-opts=-m {tip} --not --remotes=origin")));
    assert!(compare(root, &tip, data.as_bytes(), "0", "0", 1).is_empty());
    assert_eq!(
        compare(root, &base, data.as_bytes(), "7", "0", 7),
        "scripts/leak-check.sh\n"
    );
    assert_eq!(
        compare(root, &base, data.as_bytes(), "0", "1", 1)
            .lines()
            .count(),
        2
    );
}
