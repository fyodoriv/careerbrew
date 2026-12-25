//! A piped command in an ordinary home cannot claim owner input (#1462).
mod common;

use common::{observe, prepare_setup, strict, with_env, Setup, Side};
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
    const CODE: &str = "import os, pty, subprocess, sys
stdin = pty.openpty()[1] if sys.argv[1] == 'typed' else subprocess.DEVNULL
done = subprocess.run(sys.argv[2:], stdin=stdin, capture_output=True)
sys.stdout.buffer.write(done.stdout)
sys.stderr.buffer.write(done.stderr)
sys.exit(done.returncode)";
    let mut cmd = std::process::Command::new(common::repo().join(".venv/bin/python"));
    cmd.args(["-c", CODE, if typed { "typed" } else { "closed" }])
        .arg(common::BIN)
        .args(args);
    common::base(&mut cmd, home);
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

/// Python reads a merge key and this reader does not: not a damaged file.
#[test]
fn a_team_file_with_a_merge_key_is_handed_over() {
    strict("2026-11-20T09:00:00");
    let home = team_home(
        "merge-team-file",
        "base: &base {work_start: '07:30'}\nteam-a:\n  <<: *base\n",
    );
    for args in [&["settings", "team", "team-a"][..], &["config", "show"]] {
        let got = observe(&home, args, &Side::Native);
        assert_eq!(got.code, Some(64), "{args:?}");
        assert!(got.stdout.is_empty(), "{args:?}");
    }
}

/// A damaged file that Python stops on: the line names it, with Python's exit
/// code and no Python (#2116). A file Python may read is handed over.
#[test]
fn a_damaged_learn_or_settings_file_is_named() {
    strict("2026-11-20T09:00:00");
    let list = &["learn", "list"][..];
    let transcript = &["work", "feed", "transcript", "session.jsonl"][..];
    let cases: &[(&str, &[&str], &str, &str, i32)] = &[
        ("cut-manifest", list, "learn/x/manifest.json", "{\"a\": ", 2),
        ("list-model", list, "learn/x/model.json", "[1]", 1),
        ("cut-log", list, "learn/x/log.jsonl", "{\"a\": ", 2),
        ("text-concepts", list, "learn/x/concepts.yaml", "\"x\"", 1),
        ("list-settings", transcript, "settings.yaml", "[1]\n", 1),
        ("cut-concepts", list, "learn/x/concepts.yaml", "{", 64),
    ];
    for &(id, args, file, body, code) in cases {
        let mut files = vec![
            (".plaintext", ""),
            (
                file.to_owned().leak() as &str,
                body.to_owned().leak() as &str,
            ),
        ];
        if args == list && file != "learn/x/manifest.json" {
            files.push(("learn/x/manifest.json", r#"{"sources":[]}"#));
        }
        let home = prepare_setup(&Setup {
            id: id.to_owned().leak(),
            cli: &[],
            files: files.leak(),
        });
        // `learn list` answers only a home that has its key.
        if !std::path::Path::new(&home.key).exists() {
            use std::os::unix::fs::PermissionsExt;
            fs::write(&home.key, "MDAwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMDA=").unwrap();
            fs::set_permissions(&home.key, fs::Permissions::from_mode(0o600)).unwrap();
        }
        let got = piped(&home, args, false);
        assert_eq!(got.status.code(), Some(code), "{id}");
        let (line, other) = if code == 1 {
            (got.stderr, got.stdout)
        } else {
            (got.stdout, got.stderr)
        };
        let line = String::from_utf8_lossy(&line);
        if code == 64 {
            assert!(line.is_empty(), "{id} {line}");
        } else {
            assert!(line.starts_with(&format!("error: {file} ")), "{id} {line}");
            assert!(other.is_empty(), "{id}");
        }
    }
}
