//! A bare start in a home whose owner changed `profile.yaml`. The profile
//! only adds redaction terms, so the start stays native unless Python would
//! redact one of its texts.
use std::path::Path;
use std::process::{Command, Output};

const TASKS: &str = "tasks:
- id: t001
  title: Ship the synthetic billing export
  impact: 5
  urgency: 3
  estimate_h: 2
  due: '2026-11-27'
  status: open
";

fn start(base: &Path, profile: &str) -> Output {
    let data = base.join("data");
    std::fs::create_dir_all(data.join("work")).unwrap();
    for (name, body) in [
        (".plaintext", ""),
        ("work/tasks.yaml", TASKS),
        ("profile.yaml", profile),
    ] {
        std::fs::write(data.join(name), body).unwrap();
    }
    Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
        .args(["start", "--no-watch", "--no-web", "--no-refresh"])
        .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", base)
        .env("TZ", "UTC")
        .env("CAREERBREW_HOME", &data)
        .env("CAREERBREW_KEY_FILE", base.join("backup.key"))
        .env("CAREERBREW_NOW", "2026-11-30T09:00:00+00:00")
        .env("CAREERBREW_ENCRYPT", "off")
        .env("CAREERBREW_NATIVE_PYTHON", "/nonexistent/python")
        .env("DO_NOT_TRACK", "1")
        .output()
        .unwrap()
}

#[test]
fn a_changed_profile_starts_natively() {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let out = start(&base, "name: Jordan Synthetic\n");
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let page = std::fs::read_to_string(base.join("data/out/reports/latest.html")).unwrap();
    assert!(page.contains("synthetic billing export"), "{page}");
}

/// Python redacts the task title here, so the start stays with Python and
/// writes nothing.
#[test]
fn a_profile_term_on_the_page_keeps_the_start_with_python() {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let out = start(&base, "sensitive: [billing export]\n");
    assert_eq!(out.status.code(), Some(64), "{out:?}");
    assert!(out.stdout.is_empty(), "{out:?}");
    assert!(!base.join("data/out").exists() && !base.join("data/day").exists());
}
