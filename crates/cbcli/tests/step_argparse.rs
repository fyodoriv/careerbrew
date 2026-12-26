//! The argparse texts of the pinned Python parser, against the native binary:
//! help pages, missing arguments and conflicting options. The Python answers
//! are recorded (`part=record-steps`), so a replay starts no Python.
mod common;
#[path = "common/oracle.rs"]
mod oracle;

use careerbrew_cli::registry::Json;
use std::path::Path;
use std::process::Command;

const BIN: &str = env!("CARGO_BIN_EXE_careerbrew-native");

fn text(bytes: &[u8]) -> &str {
    std::str::from_utf8(bytes).unwrap()
}

/// The entries of the made-up home. A parse must leave none.
fn entries(home: &Path) -> usize {
    std::fs::read_dir(home).unwrap().count()
}

/// The stdout of `script` under the pinned Python parser.
fn python_stdout(key: &str, home: &Path, script: &str, args: &[String]) -> String {
    let answer = oracle::answer(key, serde_json::json!([script, args]), || {
        let root = common::repo();
        let out = Command::new(root.join(".venv/bin/python"))
            .current_dir(&root)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", home)
            .env("CAREERBREW_HOME", home)
            .env("CAREERBREW_EVENTS", "on")
            // The hand-over count would land under HOME (#1682).
            .env("XDG_STATE_HOME", "/dev/null")
            .env("DO_NOT_TRACK", "1")
            .env("COLUMNS", "80")
            .env("LINES", "24")
            .args(["-I", "-B", "-c", script])
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", text(&out.stderr));
        assert!(out.stderr.is_empty());
        serde_json::json!(text(&out.stdout))
    });
    answer.as_str().unwrap().to_owned()
}

#[test]
fn native_help_matches_every_parser_page() {
    use careerbrew_cli::{events::Caps, registry::Registry, run, Env};
    let home = tempfile::tempdir().unwrap();
    let reg = Registry::load().unwrap();
    let env = Env {
        columns: Some("80".into()),
        stdout_is_terminal: false,
        caps: Caps {
            home: Some(home.path().into()),
            events_on: true,
            via: "cli",
        },
    };
    assert!(reg.help.len() >= 334);
    // Have argparse itself resolve each abbreviated option, including
    // options on group parsers which are absent from the action rows.
    let paths: Vec<_> = reg.help.iter().map(|(p, _)| p.to_string()).collect();
    let script = r#"
import sys
from careerbrew.cli import build_parser
parser = build_parser()
for path in sys.argv[1:]:
    try:
        parser.parse_args([*path.split(), "--he"])
    except SystemExit as e:
        if e.code != 0:
            raise
    else:
        raise RuntimeError("help ran no parser exit")
"#;
    let parsed = python_stdout("help-pages", home.path(), script, &paths);
    let mut expected = String::new();
    for (path, page) in &reg.help {
        expected.push_str(page);
        let mut argv: Vec<_> = path.split_whitespace().map(str::to_owned).collect();
        for flag in ["--he", "--hel", "--help", "-h"] {
            argv.push(flag.into());
            let result = run(&argv, &env);
            assert_eq!(result.code, 0, "{argv:?}");
            assert!(result.stderr.is_empty() && !result.emit_event, "{argv:?}");
            assert_eq!(&result.stdout, page, "{argv:?}");
            argv.pop();
        }
    }
    assert_eq!(parsed, expected);
    assert_eq!(entries(home.path()), 0);
}

#[test]
fn bare_commands_report_every_required_argument_like_argparse() {
    use careerbrew_cli::registry::Registry;
    let reg = Registry::load().unwrap();
    let names: Vec<_> = reg
        .rows
        .iter()
        .filter(|row| {
            row.get("route").is_none()
                && row
                    .get("args")
                    .unwrap()
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|arg| arg.get("required") == Some(&Json::Bool(true)))
        })
        .map(|row| row.get("name").unwrap().as_str().unwrap())
        .collect();
    assert!(names.len() >= 141);
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let home = tempfile::tempdir().unwrap();
    let env = |cmd: &mut Command| {
        cmd.current_dir(&root)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", home.path())
            .env("CAREERBREW_HOME", home.path())
            .env("CAREERBREW_EVENTS", "on")
            // The hand-over count would land under HOME (#1682).
            .env("XDG_STATE_HOME", "/dev/null")
            .env("DO_NOT_TRACK", "1")
            .env("COLUMNS", "80")
            .env("LINES", "24");
    };

    // Parse in one reference process. Never call the selected handlers.
    let script = r#"
import contextlib, io, json, sys
from careerbrew.cli import build_parser
parser = build_parser()
for name in sys.argv[1:]:
    with contextlib.redirect_stderr(io.StringIO()) as error:
        try:
            parser.parse_args(name.split("."))
        except SystemExit as exc:
            print(json.dumps([exc.code, error.getvalue()]))
"#;
    let args: Vec<_> = names.iter().map(|name| name.to_string()).collect();
    let parsed = python_stdout("bare-commands", home.path(), script, &args);
    let expected: Vec<(i32, String)> = parsed
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(expected.len(), names.len());
    for (name, (code, stderr)) in names.into_iter().zip(expected) {
        let mut cmd = Command::new(BIN);
        env(&mut cmd);
        let got = cmd.args(name.split('.')).output().unwrap();
        assert_eq!(code, 2, "{name}");
        assert_eq!(got.status.code(), Some(code), "{name}");
        assert_eq!(text(&got.stderr), stderr, "{name}");
        assert!(got.stdout.is_empty(), "{name}");
    }
    for (args, columns) in [
        (&["config", "set"][..], "120"),
        (&["config", "set", "work_start"], "80"),
        (&["config set"], "80"),
    ] {
        let mut cmd = Command::new(BIN);
        env(&mut cmd);
        let got = cmd.env("COLUMNS", columns).args(args).output().unwrap();
        // A missing argument is named; a joined command path still refuses.
        let want = if args.len() > 1 { 2 } else { 64 };
        assert_eq!(got.status.code(), Some(want), "{args:?}");
        assert!(got.stdout.is_empty());
    }
    assert_eq!(entries(home.path()), 0);
}

#[test]
fn option_groups_reject_every_ordered_conflict_before_dispatch() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let home = tempfile::tempdir().unwrap();
    let isolated = |cmd: &mut Command| {
        cmd.current_dir(&root)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", home.path())
            .env("CAREERBREW_HOME", home.path())
            .env("CAREERBREW_EVENTS", "on")
            // The hand-over count would land under HOME (#1682).
            .env("XDG_STATE_HOME", "/dev/null")
            .env("DO_NOT_TRACK", "1")
            .env("COLUMNS", "80")
            .env("LINES", "24");
    };

    // Generate both orders from the parser, without invoking handlers.
    let script = r#"
import contextlib, io, itertools, json
from careerbrew import actions, cli
parser = cli.build_parser()
for path, leaf in actions._leaves(parser):
    base = [*path, *(a.dest for a in leaf._actions if not a.option_strings and a.required)]
    for group in leaf._mutually_exclusive_groups:
        options = []
        for action in group._group_actions:
            words = [action.option_strings[0]]
            if action.nargs != 0:
                words.append(str(next(iter(action.choices))) if action.choices else "1")
            options.append(words)
        cases = [base + a + b for a,b in itertools.permutations(options,2)]
        if group.required:
            cases.append(base)
        if tuple(path) == ("day", "wrap"):
            cases.append(base + ["--at=16:30", "--hold"])
        elif tuple(path) == ("work", "project", "list"):
            cases.extend([base + ["--all", "--active", "--all"], base + ["--status=all", "--active"]])
        elif tuple(path) == ("work", "project", "rules-set"):
            cases.append(base + ["--yes"])
        for words in cases:
            with contextlib.redirect_stderr(io.StringIO()) as err:
                try:
                    parser.parse_args(words)
                except SystemExit as e:
                    print(json.dumps([words, e.code, err.getvalue()]))
"#;
    let parsed = python_stdout("option-groups", home.path(), script, &[]);
    let mut cases = 0;
    for line in parsed.lines() {
        let (argv, code, err): (Vec<String>, i32, String) = serde_json::from_str(line).unwrap();
        assert_eq!(code, 2);
        let mut native = Command::new(BIN);
        isolated(&mut native);
        let got = native.args(&argv).output().unwrap();
        assert_eq!(got.status.code(), Some(code), "{argv:?}");
        assert_eq!(text(&got.stderr), err, "{argv:?}");
        assert!(got.stdout.is_empty(), "{argv:?}");
        if cases == 0 {
            let piped = native.env_remove("COLUMNS").output().unwrap();
            assert_eq!(piped, got, "{argv:?}");
        }
        let other = native.env("COLUMNS", "120").output().unwrap();
        assert_eq!(other.status.code(), Some(2), "{argv:?}");
        assert_eq!(
            text(&other.stderr).lines().last(),
            err.lines().last(),
            "{argv:?}"
        );
        assert!(other.stdout.is_empty());
        cases += 1;
    }
    assert!(cases >= 21);
    assert_eq!(entries(home.path()), 0);
}
