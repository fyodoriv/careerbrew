//! Run every command group against the pinned CLI, including optional groups.
mod common;
#[allow(dead_code)]
#[path = "common/oracle.rs"]
mod oracle;

use careerbrew_cli::registry::Registry;
use serde_json::{json, Value};
use std::process::Command;

fn output(home: &common::Home, command: &mut Command) -> Value {
    common::restore(home);
    let out = command.env("CAREERBREW_EVENTS", "off").output().unwrap();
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
    let mut cases = Vec::new();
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
        for tail in [None, Some("bogus"), Some("--bogus")] {
            let args: Vec<_> = name.split_whitespace().chain(tail).collect();
            // Bare startup launches the app. It has no required group name.
            if !args.is_empty() {
                cases.push(args);
            }
        }
    }
    assert!(cases.iter().any(|args| args.len() >= 3));
    let expected = oracle::answer("groups", json!(cases), || {
        cases
            .iter()
            .map(|args| {
                output(
                    &home,
                    common::python(&home, args).env("CAREERBREW_NATIVE", "off"),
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
        let got = output(&home, cmd.args(args));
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
