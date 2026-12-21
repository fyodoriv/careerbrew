//! Compare a selected step with its direct oracle in a disposable repository.
//! Only git and date are available to the runner. No interpreter or cargo.
use std::{
    fs,
    os::unix::fs::symlink,
    path::Path,
    process::{Command, Output},
};

pub fn compare(repo: &Path, step: &str, extra: bool, expected: &Output) {
    assert_ne!(
        repo,
        Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap()
    );
    let tools = tempfile::tempdir().unwrap();
    for tool in ["git", "date"] {
        let binary = [Path::new("/usr/bin"), Path::new("/bin")]
            .into_iter()
            .map(|dir| dir.join(tool))
            .find(|path| path.is_file())
            .unwrap();
        symlink(binary.canonicalize().unwrap(), tools.path().join(tool)).unwrap();
    }
    if !repo.join(".git").is_dir() {
        assert!(Command::new("git")
            .args(["init", "-q"])
            .current_dir(repo)
            .status()
            .unwrap()
            .success());
    }
    let mut command = Command::new(env!("CARGO_BIN_EXE_careerbrew-xtask"));
    command.env_clear();
    // The source fixture and direct checker use the test process's calendar.
    if step == "sources" {
        if let Some(zone) = std::env::var_os("TZ") {
            command.env("TZ", zone);
        }
    }
    let out = command
        .current_dir(repo)
        .env("PATH", tools.path())
        .env("NO_CACHE", "1")
        .env("CAREERBREW_EXTRA_KNOWLEDGE", if extra { "1" } else { "0" })
        .env("CHECK_STEPS", step)
        .args(["gate-steps", "fast"])
        .output()
        .unwrap();
    let mut stdout = expected.stdout.clone();
    let mut stderr = expected.stderr.clone();
    if expected.status.success() {
        stdout.extend_from_slice(format!("check.sh: steps {step} passed\n").as_bytes());
    } else {
        stderr.extend_from_slice(format!("check.sh: step '{step}' failed\n").as_bytes());
    }
    assert_eq!(out.status.success(), expected.status.success(), "{out:?}");
    assert_eq!(out.stdout, stdout, "{out:?}");
    assert_eq!(out.stderr, stderr, "{out:?}");
    let rows = fs::read_to_string(repo.join(".metrics/events.jsonl")).unwrap();
    let last: serde_json::Value = serde_json::from_str(rows.lines().last().unwrap()).unwrap();
    assert_eq!(last["name"], step);
    assert_eq!(last["ok"], expected.status.success());
    assert!(last.get("cached").is_none());
}
