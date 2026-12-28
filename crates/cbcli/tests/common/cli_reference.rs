//! Only the hosted recorder reads the original probes from the pinned tree.
use super::{common, oracle, BIN};
use serde_json::json;
use std::{path::Path, process::Command};

fn probe(name: &str) -> String {
    let source = std::fs::read_to_string(common::repo().join("crates/cbcli/tests/cli.rs")).unwrap();
    let function = source
        .split_once(&format!("fn {name}("))
        .unwrap()
        .1
        .split("\n#[test]")
        .next()
        .unwrap();
    function
        .split_once("r#\"")
        .unwrap()
        .1
        .split_once("\"#")
        .unwrap()
        .0
        .into()
}

pub fn parser(
    home: &Path,
    name: &str,
    args: &[&str],
    setting: Option<(&str, &str)>,
    stderr: &str,
) -> String {
    let key = format!("{}-{}", name, setting.map_or("default", |(k, _)| k));
    let result = oracle::answer(&key, json!([name, args, setting]), || {
        let root = common::repo();
        let mut cmd = Command::new(root.join(".venv/bin/python"));
        cmd.current_dir(&root)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", home)
            .env("CAREERBREW_HOME", home)
            .env("CAREERBREW_EVENTS", "on")
            .env("XDG_STATE_HOME", "/dev/null")
            .env("DO_NOT_TRACK", "1")
            .env("COLUMNS", "80")
            .env("LINES", "24");
        if name.starts_with("console_") {
            cmd.env("CAREERBREW_NATIVE_BIN", BIN);
        }
        if let Some((key, value)) = setting {
            cmd.env(key, value);
        }
        let out = cmd
            .args(["-I", "-B", "-c", &probe(name)])
            .args(args)
            .output()
            .unwrap();
        json!([
            out.status.code(),
            String::from_utf8(out.stdout).unwrap(),
            String::from_utf8(out.stderr).unwrap()
        ])
    });
    assert_eq!(result[0], 0, "{key}: {}", result[2]);
    assert_eq!(result[2], stderr, "{key}");
    result[1].as_str().unwrap().into()
}

pub fn console(home: &common::Home, kind: &str, args: &[&str], code: i32) -> String {
    let root = common::repo();
    let key = format!("{kind}-{}", args.join("-"));
    let result = oracle::answer(&key, json!([kind, args]), || {
        let mut cmd = if kind == "module" {
            common::python(home, args)
        } else {
            let mut cmd = Command::new(root.join(".venv/bin/python"));
            common::base(&mut cmd, home);
            let script = match kind {
                "dispatch" => probe("extra_arguments_and_python_rollback_reach_the_dispatcher"),
                "imports" => {
                    probe("console_queries_match_without_loading_the_cli_or_writing_events")
                }
                "version" => {
                    let source =
                        std::fs::read_to_string(root.join("crates/cbcli/tests/cli.rs")).unwrap();
                    source
                        .split_once("let argparse = console_probe(")
                        .unwrap()
                        .1
                        .split('"')
                        .nth(1)
                        .unwrap()
                        .to_owned()
                }
                _ => unreachable!(),
            };
            cmd.args(["-c", &script]).args(args);
            cmd
        };
        let out = cmd.env("CAREERBREW_NATIVE", "off").output().unwrap();
        let stdout = String::from_utf8(out.stdout)
            .unwrap()
            .replace(root.to_str().unwrap(), "<checkout>");
        json!([
            out.status.code(),
            stdout,
            String::from_utf8(out.stderr).unwrap()
        ])
    });
    assert_eq!(result[0], code, "{key}: {}", result[2]);
    assert_eq!(result[2], "");
    result[1]
        .as_str()
        .unwrap()
        .replace("<checkout>", root.to_str().unwrap())
}
