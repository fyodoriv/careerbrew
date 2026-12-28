//! Wrong and empty session ids (#49, #99) and the quiet date in the project
//! answers (#125). Synthetic data only.

use serde_json::{json, Value};
use std::fs;
use std::path::Path;
use std::process::Command;

const NOW: &str = "2026-11-19T10:00:00+00:00";

/// A synthetic plain home with the projects `alpha` and `beta`.
fn home() -> tempfile::TempDir {
    let temp = tempfile::tempdir().unwrap();
    fs::create_dir_all(temp.path().join("data")).unwrap();
    fs::write(temp.path().join("data/.plaintext"), "").unwrap();
    fs::write(
        temp.path().join("data/settings.yaml"),
        "timezone: Etc/UTC\n",
    )
    .unwrap();
    for name in ["alpha", "beta"] {
        ok(temp.path(), &["work", "project", "add", name]);
    }
    temp
}

/// The exit code, standard output and standard error of one command.
fn run_as(home: &Path, env: &[(&str, &str)], args: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
        .args(args)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", home)
        .env("CAREERBREW_HOME", home.join("data"))
        .env("CAREERBREW_KEY_FILE", home.join("synthetic.key"))
        .env("CAREERBREW_EVENTS", "off")
        .env("CAREERBREW_LLM", "off")
        .env("CAREERBREW_NOW", NOW)
        .env("DO_NOT_TRACK", "1")
        .env("TZ", "UTC")
        .envs(env.iter().copied())
        .output()
        .unwrap();
    (
        out.status.code().unwrap(),
        String::from_utf8(out.stdout).unwrap(),
        String::from_utf8(out.stderr).unwrap(),
    )
}

fn ok(home: &Path, args: &[&str]) -> String {
    let (code, out, err) = run_as(home, &[], args);
    assert_eq!(code, 0, "{args:?}: {out}{err}");
    out
}

#[test]
fn project_set_and_show_name_the_quiet_date() {
    let temp = home();
    let set = |date| {
        ok(
            temp.path(),
            &["work", "project", "set", "alpha", "--quiet-until", date],
        )
    };
    assert!(set("2026-12-01").contains(", quiet until 2026-12-01\n"));
    let show = ["work", "project", "show", "alpha"];
    assert!(ok(temp.path(), &show).contains("\n  quiet until 2026-12-01\n"));
    let listed = ok(temp.path(), &["work", "project", "list", "--all", "--json"]);
    assert!(listed.contains("2026-12-01"), "{listed}");
    assert!(!set("none").contains("quiet until"));
    assert!(!ok(temp.path(), &show).contains("quiet until"));
}
