//! Every order of up to three short inputs. The dry run stays together so
//! that no permutation can select a real telemetry send.
mod common;
#[allow(dead_code)]
#[path = "common/oracle.rs"]
mod oracle;

use careerbrew_day::sha256_hex;
use serde_json::{json, Value};
use std::process::Command;

fn orders() -> Vec<Vec<&'static str>> {
    let switches = [
        "--no-web",
        "--no-we",
        "--no-watch",
        "--no-wa",
        "--no-refresh",
        "--no-r",
    ];
    let words: Vec<_> = switches
        .into_iter()
        .chain([
            "--help",
            "--h",
            "-h",
            "--version",
            "--ver",
            "--syntheticprobe",
            "day",
            "work",
            "config",
            "show",
            "status",
            "where",
            "telemetry send --dry-run",
        ])
        .collect();
    let mut cases = Vec::new();
    let mut level = vec![Vec::new()];
    for _ in 0..3 {
        level = level
            .iter()
            .flat_map(|prefix| {
                words.iter().map(move |word| {
                    let mut args = prefix.clone();
                    args.extend(word.split_ascii_whitespace());
                    args
                })
            })
            .collect();
        for args in &level {
            let mut safe = args.clone();
            // Actual startup switches run separately in start_profile.
            if safe.iter().all(|word| switches.contains(word)) {
                safe.push("-h");
            }
            cases.push(safe);
        }
    }
    cases
}

fn digest(code: i32, stdout: &str, stderr: &str) -> Value {
    assert!(stdout.is_empty() || stderr.is_empty());
    let (stream, text) = if stderr.is_empty() {
        ("stdout", stdout)
    } else {
        ("stderr", stderr)
    };
    json!([code, stream, sha256_hex(text)])
}

fn invoke(home: &common::Home, args: &[&str], reference: bool, invalid: bool) -> Value {
    let mut cmd = if reference {
        common::python(home, args)
    } else {
        let mut cmd = Command::new(common::BIN);
        common::base(&mut cmd, home);
        cmd.args(args);
        cmd
    };
    cmd.env("CAREERBREW_NATIVE", "off")
        .env("CAREERBREW_NATIVE_REPO", common::repo());
    let out = common::parser_output(
        home,
        &mut cmd,
        invalid,
        &["other", "config.show", "telemetry.send"],
    );
    let portable = |bytes| {
        common::portable(String::from_utf8(bytes).unwrap(), &home.aliases)
            .replace(common::repo().to_str().unwrap(), "<checkout>")
    };
    let portable = |bytes| match reference {
        true => portable(bytes),
        false => {
            // Intentional difference (#2959): `config` shows aligned columns
            // and readable choices. Read them back as they were recorded.
            common::before_command_labels(&common::before_newer_options(&portable(bytes)))
        }
    };
    digest(
        out.status.code().unwrap(),
        &portable(out.stdout),
        &portable(out.stderr),
    )
}

// Reuse the pinned cli.rs batch probe verbatim. Each parse that exits
// prints a JSON status line after any stdout. A sentinel separates rows
// even when the parser returns normally and prints nothing.
fn record(home: &common::Home, cases: &[Vec<&str>]) -> Value {
    let root = common::repo();
    let source = std::fs::read_to_string(root.join("crates/cbcli/tests/cli.rs")).unwrap();
    let probe = source
        .split_once("fn bare_commands_report_every_required_argument_like_argparse(")
        .unwrap()
        .1
        .split_once("r#\"")
        .unwrap()
        .1
        .split_once("\"#")
        .unwrap()
        .0;
    let mut answers = Vec::new();
    for chunk in cases.chunks(256) {
        let mut cmd = Command::new(root.join(".venv/bin/python"));
        common::base(&mut cmd, home);
        cmd.args(["-P", "-s", "-B", "-c", probe]);
        for args in chunk {
            cmd.arg(args.join(".")).arg("syntheticseparator");
        }
        let out = cmd.output().unwrap();
        assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
        let text = String::from_utf8(out.stdout).unwrap();
        let mut lines = text.split_inclusive('\n');
        for args in chunk {
            let mut stdout = String::new();
            let mut answer = None;
            loop {
                let line = lines.next().unwrap();
                if let Ok((code, err)) = serde_json::from_str::<(i32, String)>(line) {
                    if err.contains("syntheticseparator") {
                        break;
                    }
                    assert!(answer.is_none());
                    answer = Some(digest(code, &stdout, &err));
                } else {
                    stdout.push_str(line);
                }
            }
            // The console owns where. Run only read-only commands and dry
            // runs when the parser selected a handler.
            if args.as_slice() == ["where"] || answer.is_none() {
                assert!(
                    args.as_slice() == ["where"]
                        || args.contains(&"config")
                        || args.contains(&"--dry-run"),
                    "{args:?}"
                );
                answer = Some(invoke(home, args, true, false));
            }
            answers.push(answer.unwrap());
        }
        assert!(lines.next().is_none());
    }
    json!(answers)
}

#[test]
fn all_short_orders_match_the_pinned_parser() {
    let home = oracle::prepare_setup(&common::Setup {
        id: "orders",
        cli: &[],
        files: &[(".plaintext", "")],
    });
    let cases = orders();
    let expected = oracle::answer("orders", json!(cases), || record(&home, &cases));
    let answers = expected.as_array().unwrap();
    assert_eq!(cases.len(), answers.len());
    let mut failures = Vec::new();
    for (args, want) in cases.iter().zip(answers) {
        let got = invoke(&home, args, false, want[0] == 2);
        if &got != want {
            failures.push(format!("{args:?}: got {got}, expected {want}"));
        }
    }
    assert!(
        failures.is_empty(),
        "{} differences\n{}",
        failures.len(),
        failures.join("\n")
    );
}

// The batch probe splits on dots and calls parse_args directly. These cases
// need intact decimals and cli.main's own treatment of unknown arguments.
#[test]
fn negative_choices_and_protected_values() {
    let home = oracle::prepare_setup(&common::Setup {
        id: "protected",
        cli: &[],
        files: &[(".plaintext", "")],
    });
    let mut cases = Vec::new();
    for prefix in [
        None,
        Some("--no-web"),
        Some("--no-watch"),
        Some("--no-refresh"),
    ] {
        for number in ["-1", "-1.5"] {
            cases.push((
                prefix
                    .into_iter()
                    .chain(["day", number])
                    .collect::<Vec<_>>(),
                "other",
            ));
        }
    }
    let marker = "--name=syntheticprobe";
    cases.extend([
        (vec![marker, "data", "set", "profile.yaml"], "other"),
        (vec!["data", marker, "set", "profile.yaml"], "other"),
        (
            vec!["data", marker, "set", "profile.yaml", "--unknown"],
            "other",
        ),
        (
            vec!["data", "set", "profile.yaml", "--unknown=syntheticprobe"],
            "data.set",
        ),
        (
            vec!["day", "history", "--days=syntheticprobe"],
            "day.history",
        ),
        (
            vec!["telemetry", "users", "--days=syntheticprobe"],
            "telemetry.users",
        ),
    ]);
    let expected = oracle::answer("protected", json!(cases), || {
        cases
            .iter()
            .map(|(args, _)| invoke(&home, args, true, false))
            .collect::<Value>()
    });
    let answers = expected.as_array().unwrap();
    assert_eq!(answers.len(), cases.len());
    for ((args, key), want) in cases.iter().zip(answers) {
        let mut cmd = Command::new(common::BIN);
        common::base(&mut cmd, &home);
        let out = common::parser_output(&home, cmd.args(args), true, &[*key]);
        assert_eq!(out.status.code(), Some(2));
        assert!(out.stdout.is_empty());
        let err = String::from_utf8(out.stderr).unwrap();
        assert!(
            !err.contains("syntheticprobe"),
            "argument value appeared on stderr"
        );
        let err = common::before_newer_options(&err);
        assert_eq!(&digest(2, "", &err), want, "{args:?}");
    }
}
