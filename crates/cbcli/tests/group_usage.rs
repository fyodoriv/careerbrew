//! Run every command group against the pinned CLI, including optional groups.
mod common;
#[allow(dead_code)]
#[path = "common/oracle.rs"]
mod oracle;

use careerbrew_cli::registry::Registry;
use serde_json::{json, Value};
use std::process::Command;

fn output(home: &common::Home, command: &mut Command, invalid: bool) -> Value {
    let out = common::parser_output(
        home,
        command,
        invalid,
        &["other", "data.set", "day.history", "telemetry.users"],
    );
    let text = |bytes| common::portable(String::from_utf8(bytes).unwrap(), &home.aliases);
    json!({"code": out.status.code(), "stdout": text(out.stdout), "stderr": text(out.stderr)})
}

#[test]
fn group_usage() {
    let registry = Registry::load().unwrap();
    let home = oracle::prepare_setup(&common::Setup {
        id: "group-usage",
        cli: &[],
        files: &[(".plaintext", "")],
    });
    // Help and version terminate parsing. Only startup options precede a group.
    let globals: Vec<_> = registry
        .help("")
        .unwrap()
        .split_once("\n\n")
        .unwrap()
        .0
        .split_ascii_whitespace()
        .filter_map(|w| w.strip_prefix('[')?.strip_suffix(']'))
        .filter(|w| w.starts_with("--") && *w != "--version")
        .collect();
    assert!(!globals.is_empty());
    let mut cases = vec![
        vec!["--ver"],
        vec!["--h"],
        vec!["--no-web", "--v"],
        vec!["--no-w"],
        vec!["--no-wa", "--no-we", "--no-r", "day", "syntheticprobe"],
    ];
    // A group is a parent of another help page, even when its usage wraps.
    for (name, _) in &registry.help {
        let prefix = format!("{name} ");
        if !name.is_empty()
            && !registry
                .help
                .iter()
                .any(|(child, _)| child.starts_with(&prefix))
        {
            continue;
        }
        for global in std::iter::once(None).chain(globals.iter().copied().map(Some)) {
            for tail in [None, Some("syntheticprobe"), Some("--syntheticprobe")] {
                let args: Vec<_> = name.split_whitespace().chain(tail).collect();
                // Bare startup launches the app. It has no required group name.
                if !args.is_empty() {
                    cases.push(global.into_iter().chain(args).collect());
                }
            }
        }
    }
    // Use real argv for decimals. The batch probe splits paths on dots.
    for global in std::iter::once(None).chain(globals.iter().copied().map(Some)) {
        for number in ["-1", "-1.5"] {
            cases.push(global.into_iter().chain(["day", number]).collect());
        }
    }
    // cli.main masks unknown data.set arguments. The two custom --days
    // validators also name the required form without repeating the value.
    let marker = "--name=syntheticprobe";
    cases.extend([
        vec![marker, "data", "set", "profile.yaml"],
        vec!["data", marker, "set", "profile.yaml"],
        vec!["data", marker, "set", "profile.yaml", "--unknown"],
        vec!["data", "set", "profile.yaml", "--unknown=syntheticprobe"],
        vec!["day", "history", "--days=syntheticprobe"],
        vec!["telemetry", "users", "--days=syntheticprobe"],
    ]);
    assert!(cases.iter().any(|args| args.len() >= 3));
    let expected = oracle::answer("groups", json!(cases), || {
        cases
            .iter()
            .map(|args| {
                output(
                    &home,
                    common::python(&home, args).env("CAREERBREW_NATIVE", "off"),
                    false,
                )
            })
            .collect::<Value>()
    });
    let answers = expected.as_array().unwrap();
    assert_eq!(cases.len(), answers.len());
    let mut failures = Vec::new();
    for (args, want) in cases.iter().zip(answers) {
        let mut cmd = Command::new(common::BIN);
        common::base(&mut cmd, &home);
        let got = output(&home, cmd.args(args), want["code"] == 2);
        if args.iter().any(|word| word.ends_with("=syntheticprobe")) {
            assert_eq!(got["code"], 2);
            assert!(
                !got.to_string().contains("syntheticprobe"),
                "argument value appeared in a parser diagnostic"
            );
        }
        if &got != want
            || got["code"] == 64
            || got["stderr"]
                .as_str()
                .unwrap()
                .contains("native: unsupported")
        {
            failures.push(format!("{args:?}: got {got}, expected {want}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
