//! Run every command group against the pinned CLI, including optional groups.
mod common;
#[allow(dead_code)]
#[path = "common/oracle.rs"]
mod oracle;

use careerbrew_cli::registry::Registry;
use serde_json::{json, Value};
use std::process::Command;

fn output(home: &common::Home, command: &mut Command, invalid: bool) -> Value {
    let out = common::parser_output(home, command, invalid, &["other"]);
    let text = |bytes| common::portable(String::from_utf8(bytes).unwrap(), &home.aliases);
    json!({"code": out.status.code(), "stdout": text(out.stdout), "stderr": text(out.stderr)})
}

#[test]
fn work_day_skill_opens_the_view() {
    let skill = include_str!("../../../skills/careerbrew-work-day/SKILL.md");
    assert!(skill.contains("`careerbrew open --view workday`"));
    assert!(!skill.contains("`careerbrew web`"));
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
    // The frozen parser predates board and study. Check its native errors directly.
    let (added, cases): (Vec<_>, Vec<_>) = cases
        .into_iter()
        .partition(|args| args.contains(&"board") || args.contains(&"study"));
    assert_eq!(added.len(), (globals.len() + 1) * 6);
    for args in added {
        let (group, choices) = if args.contains(&"study") {
            ("study", "next,answer,stats")
        } else {
            ("board", "add,next")
        };
        let mut cmd = common::native_command(&home, &args);
        let got = output(&home, &mut cmd, true);
        let reason = if args.contains(&"syntheticprobe") {
            format!(
                "argument sub: invalid choice: 'syntheticprobe' (choose from {})",
                choices.replace(",", ", ")
            )
        } else {
            "the following arguments are required: sub".to_owned()
        };
        let stderr = format!(
            "usage: careerbrew {group} [-h] {{{choices}}} ...\ncareerbrew {group}: error: {reason}\n"
        );
        assert_eq!(
            got,
            json!({"code":2,"stdout":"","stderr":stderr}),
            "{args:?}"
        );
    }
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
        let mut got = output(&home, cmd.args(args), want["code"] == 2);
        if args.contains(&"config") {
            got["stdout"] = common::before_command_labels(got["stdout"].as_str().unwrap()).into();
        }
        for stream in ["stdout", "stderr"] {
            got[stream] = common::before_newer_options(got[stream].as_str().unwrap()).into();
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
