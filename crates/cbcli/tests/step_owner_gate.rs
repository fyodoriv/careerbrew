//! A piped command in an ordinary home cannot claim owner input (#1462).
mod common;

use common::{assert_same, observe, prepare_setup, strict, with_env, Setup, Side};
use std::fs;

#[test]
fn owner_switch_alone_does_not_authorize_writes() {
    strict("2026-11-20T09:00:00");
    let mut home = prepare_setup(&Setup {
        id: "ordinary",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("goals.yaml", "long_term: []\n"),
            (
                "approvals.json",
                r#"[{"id":"aaaa0001","status":"pending","title":"Synthetic"}]"#,
            ),
        ],
    });
    with_env(&mut home, "CAREERBREW_TEST_OWNER", "1");
    with_env(&mut home, "CAREERBREW_EVENTS", "off");
    let cases: &[(&[&str], i32, &str)] = &[
        (
            &["goals", "set", "Synthetic", "--kind", "learn"],
            1,
            "only you set goals",
        ),
        (&["goals", "remove", "Synthetic"], 1, "only you set goals"),
        (
            &["goals", "add-long-term", "Synthetic", "--by", "2028-10-01"],
            1,
            "only you set goals",
        ),
        (
            &["approvals", "decide", "aaaa0001", "approved"],
            1,
            "only you set goals",
        ),
        (
            &["work", "task", "Synthetic", "--source", "user"],
            3,
            "only you add tasks directly",
        ),
        // No device code reaches a pipe (#2150).
        (
            &["connect", "outlook", "--client-id", "synthetic"],
            3,
            "Outlook sign-in shows a one-time code",
        ),
    ];
    let mut before = Vec::new();
    common::walk(&home.data, &home.data, &mut before);
    before.sort();
    let marker = home.data.with_file_name(".data.careerbrew-test-owner");
    for &(args, code, reason) in cases {
        let got = observe(&home, args, &Side::Native);
        assert_eq!(got.code, Some(code), "{args:?}");
        assert!(got.stdout.contains(reason), "{args:?}");
        assert!(!got.stdout.contains("TEST_OWNER") && !got.stdout.contains("test-owner"));
        assert_eq!(got.files, before, "{args:?}");
        assert!(!marker.exists());
    }
    let outlook = &["connect", "outlook", "--client-id", "synthetic"][..];
    let typed = piped(&home, outlook, true);
    assert_eq!(typed.status.code(), Some(3), "typed stdin, piped stdout");
    let args = cases[0].0;
    std::os::unix::fs::symlink(home.data.join(".plaintext"), &marker).unwrap();
    assert_eq!(
        common::observe_current(&home, args, &Side::Native).code,
        Some(1)
    );
    fs::remove_file(&marker).unwrap();
    // A marker with content is some other file, not the fixture's mark.
    fs::write(&marker, "unrelated").unwrap();
    let got = common::observe_current(&home, args, &Side::Native);
    assert_eq!(got.code, Some(1), "marker with content");
    assert!(got.stdout.contains("only you set goals"));
    common::mark_test_owner(&home.data);
    // A home that is a symlink stays unmarked, beside an empty marker.
    let real = home.data.with_file_name("real-data");
    fs::rename(&home.data, &real).unwrap();
    std::os::unix::fs::symlink(&real, &home.data).unwrap();
    let got = common::observe_current(&home, args, &Side::Native);
    assert_eq!(got.code, Some(1), "symlinked home");
    assert!(got.stdout.contains("only you set goals"));
    fs::remove_file(&home.data).unwrap();
    fs::rename(&real, &home.data).unwrap();
    // The marker alone is not enough: the switch must say 1.
    with_env(&mut home, "CAREERBREW_TEST_OWNER", "0");
    let got = common::observe_current(&home, args, &Side::Native);
    assert_eq!(got.code, Some(1), "switch off");
    with_env(&mut home, "CAREERBREW_TEST_OWNER", "1");
    let marked = common::observe_current(&home, outlook, &Side::Native);
    assert_eq!(
        marked.code,
        Some(64),
        "the marked home signs in with a pipe"
    );
    // The marked home takes the edit: the refusals above come from the gate.
    let edited = common::observe_current(&home, args, &Side::Native);
    assert_eq!(edited.code, Some(0));
    assert_ne!(edited.files, before);
}

/// Run the native program with stdin on a terminal or closed, and both
/// outputs in pipes.
fn piped(home: &common::Home, args: &[&str], typed: bool) -> std::process::Output {
    let (_controller, terminal) = common::terminal_pair();
    let mut cmd = std::process::Command::new(common::BIN);
    common::base(&mut cmd, home);
    cmd.args(args).stdin(if typed {
        terminal.into()
    } else {
        std::process::Stdio::null()
    });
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

/// A team file that turned invalid after install: both commands name the
/// plugin and the fix on stderr, with no Python (#2128).
#[test]
fn a_damaged_team_file_is_refused_with_the_fix() {
    strict("2026-11-20T09:00:00");
    let home = team_home("damaged-team-file", "team-a: []\n");
    for args in [&["settings", "team", "team-a"][..], &["config", "show"]] {
        let got = piped(&home, args, false);
        let stderr = String::from_utf8_lossy(&got.stderr);
        assert_eq!(got.status.code(), Some(1), "{args:?}");
        assert!(got.stdout.is_empty(), "{args:?}");
        assert!(
            stderr.starts_with("error: installed plugin example-plugin has an invalid manifest: "),
            "{args:?} {stderr}"
        );
        assert!(stderr.contains("(fix: "), "{args:?}");
    }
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

/// #2381: PyYAML reads these team files and this reader does not, so they are
/// handed over.
#[test]
fn a_team_file_that_only_pyyaml_reads_is_handed_over() {
    strict("2026-11-20T09:00:00");
    for (id, teams) in [
        (
            "two-merge-keys",
            "a: &a {work_start: '07:30'}\nb: &b {work_start: '08:00'}\nteam-a:\n  <<: *a\n  <<: *b\n",
        ),
        ("int-tag", "team-a: {work_wrap_minutes: !!int 5}\n"),
        ("nested-null-key", "team-a: {extra: {~: 1}}\n"),
        ("map-tag", "team-a: !!map {work_wrap_minutes: 5}\n"),
        // PyYAML refuses this one too.
        ("collection-key", "team-a: {extra: {[1]: 2}}\n"),
    ] {
        let home = team_home(id, teams);
        let show = &["config", "show"][..];
        let python = observe(&home, show, &Side::Python).code;
        assert_eq!(python == Some(0), id != "collection-key", "{id}");
        for args in [show, &["settings", "team", "team-a"]] {
            let got = piped(&home, args, false);
            let stderr = String::from_utf8_lossy(&got.stderr);
            assert_eq!(got.status.code(), Some(64), "{id} {args:?}: {stderr}");
            assert!(got.stdout.is_empty(), "{id} {args:?}");
        }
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
            "team-a:\n  work_days: [\n    mon,\n    tue\n  ]\n",
        ),
        ("low-map-close", "team-a: {\n  work_wrap_minutes: 5\n}\n"),
    ] {
        let home = team_home(id, teams);
        assert_same(&home, &["config", "show"], true, id);
        assert_same(&home, &["settings", "team", "team-a"], true, id);
    }
}
