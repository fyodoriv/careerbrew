//! Team files that Python reads, compared with pinned Python answers (#2128, #2381).
//! They are apart from `step_owner_gate.rs`, whose tests prove unit test map
//! rows and so start no Python.
mod common;
#[path = "common/oracle.rs"]
mod oracle;

use common::{observe, strict, Setup, Side};
use oracle::{assert_same, prepare_setup};
use serde_json::json;

fn python_exit(home: &common::Home, args: &[&str]) -> Option<i32> {
    let code = oracle::answer(&oracle::next_case(), oracle::start(home, args), || {
        json!(observe(home, args, &Side::Python).code)
    });
    serde_json::from_value(code).unwrap()
}

/// The native program with stdin closed and both outputs in pipes.
fn piped(home: &common::Home, args: &[&str]) -> std::process::Output {
    let mut cmd = std::process::Command::new(common::BIN);
    common::base(&mut cmd, home);
    cmd.args(args).stdin(std::process::Stdio::null());
    cmd.output().unwrap()
}

/// A home with one installed plugin that has this team file.
fn team_home(id: &'static str, teams: &'static str) -> common::Home {
    let files = vec![
        (".plaintext", ""),
        (
            "plugins.lock.json",
            r#"{"plugins":{"example-plugin":{"name":"example-plugin","version":"1","origin":"plugin:example-plugin"}}}"#,
        ),
        (
            "plugins/example-plugin/careerbrew-plugin.yaml",
            "name: example-plugin\nversion: '1'\nteam_settings: teams.yaml\n",
        ),
        ("plugins/example-plugin/teams.yaml", teams),
    ];
    prepare_setup(&Setup {
        id,
        cli: &[],
        files: files.leak(),
    })
}

/// #2128: a merge key in a team file means what it means to PyYAML.
#[test]
fn a_team_file_with_a_merge_key_reads_as_python_does() {
    strict("2026-11-20T09:00:00");
    let home = team_home(
        "merge-team-file",
        "base: &base {work_start: '07:30'}\nteam-a:\n  <<: *base\n",
    );
    for args in [&["settings", "team", "team-a"][..], &["config", "show"]] {
        assert_same(&home, args, true, "merge-team-file");
    }
}

/// #2381: the shared reader builds what PyYAML builds from these team files.
#[test]
fn a_team_file_with_rare_yaml_answers_as_python_does() {
    strict("2026-11-20T09:00:00");
    for (id, teams) in [
        (
            "two-merge-keys",
            "a: &a {work_start: '07:30'}\nb: &b {work_start: '08:00'}\nteam-a:\n  <<: *a\n  <<: *b\n",
        ),
        ("int-tag", "team-a: {work_wrap_minutes: !!int 5}\n"),
        ("nested-null-key", "team-a: {extra: {~: 1}}\n"),
        ("map-tag", "team-a: !!map {work_wrap_minutes: 5}\n"),
        (
            "close-left-of-indent",
            "team-a:\n  work_days: [\n    0,\n    1\n]\n",
        ),
    ] {
        let home = team_home(id, teams);
        assert_same(&home, &["config", "show"], true, id);
        assert_same(&home, &["settings", "team", "team-a"], true, id);
    }
}

/// #2381: PyYAML reads these team files and the shared reader does not, so
/// they are handed over.
#[test]
fn a_team_file_that_only_pyyaml_reads_is_handed_over() {
    strict("2026-11-20T09:00:00");
    for (id, teams) in [
        ("set-tag", "team-a: {extra: !!set {a, b}}\n"),
        ("binary-tag", "team-a: {extra: !!binary aGk=}\n"),
    ] {
        let home = team_home(id, teams);
        let show = &["config", "show"][..];
        assert_eq!(python_exit(&home, show), Some(0), "{id}");
        for args in [show, &["settings", "team", "team-a"]] {
            let got = piped(&home, args);
            let stderr = String::from_utf8_lossy(&got.stderr);
            assert_eq!(got.status.code(), Some(64), "{id} {args:?}: {stderr}");
            assert!(got.stdout.is_empty(), "{id} {args:?}");
        }
    }
}

/// A key that is a list stops PyYAML, so native names the plugin and its file.
#[test]
fn a_team_file_that_pyyaml_refuses_is_named() {
    strict("2026-11-20T09:00:00");
    let home = team_home("collection-key", "team-a: {extra: {[1]: 2}}\n");
    let show = &["config", "show"][..];
    assert_ne!(python_exit(&home, show), Some(0));
    for args in [show, &["settings", "team", "team-a"]] {
        let got = piped(&home, args);
        let stderr = String::from_utf8_lossy(&got.stderr);
        assert_eq!(got.status.code(), Some(1), "{args:?}: {stderr}");
        assert!(
            stderr.contains(
                "plugins/example-plugin/teams.yaml, line 1: invalid team_settings mapping"
            ),
            "{args:?}: {stderr}"
        );
    }
}

/// #2381: a flow list or map closed at its key's indent. This reader reads
/// both, so the answer is Python's.
#[test]
fn a_team_file_with_a_low_flow_close_answers_as_python_does() {
    strict("2026-11-20T09:00:00");
    for (id, teams) in [
        (
            "low-list-close",
            "team-a:\n  work_days: [\n    0,\n    1\n  ]\n",
        ),
        ("low-map-close", "team-a: {\n  work_wrap_minutes: 5\n}\n"),
    ] {
        let home = team_home(id, teams);
        assert_same(&home, &["config", "show"], true, id);
        assert_same(&home, &["settings", "team", "team-a"], true, id);
    }
}
