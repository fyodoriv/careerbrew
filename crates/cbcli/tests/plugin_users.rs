//! Shared plugin checks use a fresh machine and a synthetic Git index.
mod common;

use careerbrew_setup::machine;
use common::{Home, Setup};
use std::{env, fs, process::Command};

fn run(home: &Home, args: &[&str], code: i32) -> String {
    let mut cmd = Command::new(common::BIN);
    common::base(&mut cmd, home);
    let output = cmd
        .args(args)
        .env("TZ", "UTC")
        .env("CAREERBREW_EVENTS", "off")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(code), "{args:?}");
    String::from_utf8(output.stdout).unwrap()
}

fn install(home: &Home, evidence: &str) {
    let folder = home._dir.path().join("source");
    fs::create_dir_all(&folder).unwrap();
    fs::write(
        folder.join("careerbrew-plugin.yaml"),
        "name: fixture\nversion: 0.1.0\nprovides: {evidence_sources: evidence.yaml}\n",
    )
    .unwrap();
    fs::write(folder.join("evidence.yaml"), evidence).unwrap();
    careerbrew_setup::plugins::add(&folder, false).unwrap();
}

#[test]
fn discovery_stops_after_two_levels() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["a/.git", "group/b/.git", "group/deep/x/c/.git", "notrepo"] {
        fs::create_dir_all(dir.path().join(name)).unwrap();
    }
    let mut found = machine::find_repos(dir.path(), 2);
    found.sort();
    assert_eq!(found, [dir.path().join("a"), dir.path().join("group/b")]);
}

// Only this test configures the process environment for the setup library.
#[test]
fn a_second_user_needs_an_install_and_a_personal_email() {
    common::strict("2026-11-30T09:00:00");
    let mut h = common::prepare_step(
        &Setup {
            id: "plugin-users",
            cli: &[],
            files: &[
                (".plaintext", ""),
                ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n"),
            ],
        },
        tempfile::tempdir().unwrap(),
        |_, _| {},
    );
    common::synthetic_index(&mut h);
    env::set_current_dir(common::repo()).unwrap();
    env::set_var("HOME", &h.home);
    env::set_var("CAREERBREW_HOME", &h.data);
    env::set_var("CAREERBREW_KEY_FILE", &h.key);
    env::set_var("CAREERBREW_EVENTS", "off");
    env::remove_var("CAREERBREW_ENCRYPT");
    let error = run(&h, &["machine", "new-user", "--email", "me@example.com"], 2);
    assert!(error.contains("install the company plugin first"));
    install(&h, "connectors:\n  - {kind: jira, base_url: 'https://jira.example.com', email: someone@example.com, token: 'keychain:x'}\n");
    let flagged = machine::per_user_values_in_plugins().unwrap();
    assert_eq!(flagged, ["plugin:fixture:evidence.yaml"]);
    let checks = machine::readiness_rows(&serde_json::json!({"shared":flagged}));
    let shared = checks
        .iter()
        .find(|row| row["check"] == machine::PER_USER_CHECK)
        .unwrap();
    assert_eq!(shared["ok"], false);
    assert!(shared["fix"].as_str().unwrap().contains("machine new-user"));
    let ready = run(&h, &["machine", "ready"], 1);
    let row = ready
        .lines()
        .find(|line| line.contains("per-person values"))
        .unwrap();
    assert_eq!(row.split_whitespace().next(), Some("FAIL"));
    assert!(ready.contains("machine new-user"));
    assert!(!ready.contains("someone@example.com"));
    install(&h, "sources: []\n");
    assert!(machine::per_user_values_in_plugins().unwrap().is_empty());
    common::fake_tools(&mut h, &[("git", "exit 1")]);
    let error = run(&h, &["machine", "new-user"], 2);
    assert!(error.contains("git config"));
}
