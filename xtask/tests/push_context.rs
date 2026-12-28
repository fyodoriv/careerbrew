#[path = "support/oracle.rs"]
mod oracle;
use std::{
    fs,
    io::{Seek, Write},
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Command, Stdio},
    time::Duration,
};

use wait_timeout::ChildExt;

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
    compare_output(repo, base, data, privacy, secret, expected).1
}

fn compare_output(
    repo: &Path,
    base: &str,
    data: &[u8],
    privacy: &str,
    secret: &str,
    expected: i32,
) -> (std::process::Output, String) {
    fs::write(repo.join("calls"), "").unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_verify-push-context"));
    // A malformed record may be larger than a pipe buffer.
    let mut input = tempfile::tempfile().unwrap();
    input.write_all(data).unwrap();
    input.rewind().unwrap();
    let mut child = cmd
        .current_dir(repo)
        .env_clear()
        .env("HOME", repo)
        .env("PATH", format!("{}:/usr/bin:/bin", repo.display()))
        .env("CAREERBREW_PUBLIC_ROOT", base)
        .env("PRIVACY", privacy)
        .env("SECRET", secret)
        .stdin(input)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    if child
        .wait_timeout(Duration::from_secs(20))
        .unwrap()
        .is_none()
    {
        child.kill().unwrap();
        child.wait().unwrap();
        panic!("push verifier timed out");
    }
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(expected), "{out:?}");
    assert!(!format!("{out:?}").contains("REMOTE_CANARY"));
    assert_eq!(out, oracle::expected("push-context", repo));
    (out, fs::read_to_string(repo.join("calls")).unwrap())
}

fn refused(repo: &Path, base: &str, data: &str) {
    let (out, calls) = compare_output(repo, base, data.as_bytes(), "0", "0", 1);
    assert!(calls.is_empty());
    assert!(out.stdout.is_empty());
    let error = String::from_utf8_lossy(&out.stderr);
    assert!(error.contains("docs/migrate-to-public-history.md"));
    for word in data.split_whitespace().filter(|s| s.len() == 40) {
        assert!(!error.contains(word));
    }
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
        framed(&format!("{row}\0")),
        framed(&row.replace(&base, &"x".repeat(40))),
        framed(&format!(
            "(delete) {base} refs/heads/topic {}\n",
            "2".repeat(40)
        )),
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
        framed(&row.replace("HEAD", "refs/heads/topic")),
        framed(&row.replace("HEAD", "HEAD~1")),
        framed(&row.replace("HEAD", &base)),
        framed(&row.replace(&zero, &"2".repeat(40))),
        framed(&format!("{row}{}", row.replace("topic", "other"))),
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
    let scan = "gitleaks git --no-banner --redact -l warn --log-opts=-m";
    let first_range = format!("scripts/leak-check.sh\n{scan} {base}..{tip}\n");
    assert_eq!(
        log,
        format!("{first_range}{scan} {tip} --not --remotes=origin\n")
    );
    refused(root, &tip, &data);
    refused(root, &"3".repeat(40), &data);
    let tree = git(root, &["rev-parse", "HEAD^{tree}"]);
    let old = git(root, &["commit-tree", &tree, "-m", "other history"]);
    let mixed = git(
        root,
        &["commit-tree", &tree, "-p", &tip, "-p", &old, "-m", "mixed"],
    );
    git(root, &["merge-base", "--is-ancestor", &base, &mixed]);
    let zero = "0".repeat(40);
    for id in [&tree, &old, &mixed] {
        let rows = framed(&format!(
            "refs/tags/content {id} refs/tags/content {zero}\n"
        ));
        refused(root, &base, &rows);
    }
    let delete = framed(&format!("(delete) {zero} refs/heads/gone {old}\n"));
    assert_eq!(
        compare(root, &base, delete.as_bytes(), "0", "0", 0),
        "scripts/leak-check.sh\n"
    );
    assert_eq!(
        compare(root, &base, data.as_bytes(), "7", "0", 7),
        "scripts/leak-check.sh\n"
    );
    assert_eq!(
        compare(root, &base, data.as_bytes(), "0", "1", 1),
        first_range
    );
}

#[test]
fn verifier_pins_the_public_first_commit() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let first = "22e3e591b70dd8a5f8a1111355201b85c8f68ed5";
    let expected = format!("const ROOT: &str = \"{first}\";");
    assert!(fs::read_to_string(root.join("xtask/src/push_context.rs"))
        .unwrap()
        .lines()
        .any(|line| line == expected));
    let roots = git(root, &["rev-list", "--max-parents=0", "HEAD"]);
    assert_eq!(roots.lines().count(), 1);
    if roots != first {
        // The public release export has its own root and no remotes.
        assert!(git(root, &["remote"]).is_empty());
    }
}

/// Issue #4: the privacy scan gets the pushed commits, and no commit list that
/// it could trust for a remote other than `origin`.
#[test]
fn the_privacy_scan_gets_the_pushed_commits() {
    let dir = repo();
    let root = dir.path();
    fs::write(
        root.join("scripts/leak-check.sh"),
        "#!/bin/sh\nprintf '%s' \"$CAREERBREW_PUSH_TIPS\" >tips\n",
    )
    .unwrap();
    git(root, &["add", "-A"]);
    git(root, &["commit", "-qm", "init"]);
    let tip = git(root, &["rev-parse", "HEAD"]);
    let zero = "0".repeat(40);
    let row = format!("HEAD {tip} refs/heads/topic {zero}\n");
    for (data, expected) in [
        (framed(&row), tip.as_str()),
        (
            framed(&row).replace("origin", "elsewhere"),
            "unpublished-remote",
        ),
    ] {
        let mut input = tempfile::tempfile().unwrap();
        input.write_all(data.as_bytes()).unwrap();
        input.rewind().unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_verify-push-context"))
            .current_dir(root)
            .env_clear()
            .env("HOME", root)
            .env("PATH", format!("{}:/usr/bin:/bin", root.display()))
            .env("CAREERBREW_PUBLIC_ROOT", &tip)
            .env("SECRET", "0")
            .stdin(input)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        assert_eq!(fs::read_to_string(root.join("tips")).unwrap(), expected);
    }
}
