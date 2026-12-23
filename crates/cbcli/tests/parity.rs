//! rust-26 end-to-end parity over every registry command.
//!
//! For each action in the generated registry:
//! - it has exactly one line in `config/native-routes.txt`;
//! - a `native` route is either `actions` (rust-03, `cli.rs` and US-111) or
//!   one of `routed::COMMANDS`, and has scenarios in `CASES`;
//! - in each scenario's fresh synthetic home, the console script with the
//!   committed routes, and the native binary run directly (when the scenario
//!   says it serves), give the same stdout, exit code, data-root files and
//!   content-free event rows as the console script with `CAREERBREW_NATIVE=off`.
//!
//! The Python side is the repo's own `.venv` interpreter running
//! `python -m careerbrew`. Telemetry sends stay off (`DO_NOT_TRACK=1`): the
//! native binary never sends (docs/decisions/0010-native-pilot-hooks.md).
mod common;

use careerbrew_cli::registry::Registry;
use careerbrew_cli::routed::COMMANDS;
use careerbrew_cli::steps;
use common::*;

const CONNECTORS: &str =
    "connectors:\n- kind: github\n  token: env:SYNTHETIC_GH\n- kind: jira\n  token: keychain:synthetic\n";

/// A profile with two terms that the routed commands print: the synthetic
/// plugin's name and a connector kind.
const PROFILE_TERMS: &str = "name: Synthetic Person\nsensitive:\n  - acme\n  - github\n";

/// The routed commands that read only the data root (no backup).
const READERS: &[&str] = &[
    "machine.show",
    "plugin.list",
    "plugin.verify",
    "connectors.list",
    "data.status",
];

const ALL: &[&str] = &[
    "machine.show",
    "plugin.list",
    "plugin.verify",
    "connectors.list",
    "data.status",
    "backup.verify",
];

const SCENARIOS: &[Scenario] = &[
    Scenario {
        id: "empty-home",
        cli: &[],
        files: &[],
        serves: READERS,
        must_refuse: false,
        odd_key_path: false,
    },
    Scenario {
        id: "personal-labelled",
        cli: &[&["machine", "set", "personal", "--label", "desk-1"]],
        files: &[],
        serves: READERS,
        must_refuse: false,
        odd_key_path: false,
    },
    Scenario {
        id: "corporate",
        cli: &[&["machine", "set", "corporate"]],
        files: &[],
        serves: READERS,
        must_refuse: false,
        odd_key_path: false,
    },
    Scenario {
        id: "connectors-plaintext",
        cli: &[],
        files: &[("work/connectors.yaml", CONNECTORS)],
        serves: READERS,
        must_refuse: false,
        odd_key_path: false,
    },
    Scenario {
        id: "connectors-encrypted",
        cli: &[&["machine", "set", "personal"], &["data", "encrypt"]],
        files: &[("work/connectors.yaml", CONNECTORS)],
        serves: READERS,
        must_refuse: false,
        odd_key_path: false,
    },
    Scenario {
        id: "backup-made",
        cli: &[
            &["machine", "set", "personal"],
            &["data", "encrypt"],
            &["backup", "create"],
        ],
        files: &[("work/connectors.yaml", CONNECTORS)],
        serves: ALL,
        must_refuse: false,
        odd_key_path: false,
    },
    // Python's `say` reads its redaction terms in the next six homes. The
    // native binary reads the same terms and serves each reader (#302).
    Scenario {
        id: "plugin-installed",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-acme"]],
        files: &[],
        serves: READERS,
        must_refuse: false,
        odd_key_path: false,
    },
    Scenario {
        id: "redaction-input",
        cli: &[],
        files: &[("profile.yaml", "name: Synthetic Person\n")],
        serves: READERS,
        must_refuse: false,
        odd_key_path: false,
    },
    Scenario {
        id: "redacted-label",
        cli: &[&["machine", "set", "personal", "--label", "desk-1"]],
        files: &[("sensitive-terms.txt", "desk-1\n")],
        serves: READERS,
        must_refuse: false,
        odd_key_path: false,
    },
    Scenario {
        id: "redacted-plugin",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-acme"]],
        files: &[
            ("profile.yaml", PROFILE_TERMS),
            ("work/connectors.yaml", CONNECTORS),
        ],
        serves: READERS,
        must_refuse: false,
        odd_key_path: false,
    },
    Scenario {
        id: "redacted-encrypted",
        cli: &[
            &["machine", "set", "personal"],
            &["data", "encrypt"],
            &["backup", "create"],
        ],
        files: &[
            ("profile.yaml", PROFILE_TERMS),
            ("sensitive-terms.txt", "encryption\n"),
            ("work/connectors.yaml", CONNECTORS),
        ],
        serves: ALL,
        must_refuse: false,
        odd_key_path: false,
    },
    // Python stops with an error on a profile that is not a map. The native
    // binary refuses each command that prints a line.
    Scenario {
        id: "odd-profile",
        cli: &[],
        files: &[("profile.yaml", "- one\n- two\n")],
        serves: &[],
        must_refuse: false,
        odd_key_path: false,
    },
    Scenario {
        id: "malformed-machine",
        cli: &[],
        files: &[("machine.yaml", "role: [\n")],
        serves: &[],
        must_refuse: false,
        odd_key_path: false,
    },
    Scenario {
        id: "odd-key-path",
        cli: &[&["machine", "set", "personal"], &["data", "encrypt"]],
        files: &[],
        serves: &["machine.show", "connectors.list"],
        must_refuse: false,
        odd_key_path: true,
    },
];

#[test]
fn every_registry_action_has_one_route_line() {
    let reg = Registry::load().unwrap();
    let names: Vec<String> = reg
        .rows
        .iter()
        .map(|row| row.get("name").and_then(|n| n.as_str()).unwrap().to_owned())
        .collect();
    let routed: Vec<String> = routes().into_iter().map(|(name, _)| name).collect();
    assert_eq!(names, routed, "run: uv run python scripts/gen-registry.py");
}

#[test]
fn every_native_route_has_a_native_handler() {
    let served = |name: &str| COMMANDS.contains(&name) || steps::commands().any(|c| c == name);
    for (name, route) in routes() {
        assert!(route == "native" || route == "python", "{name}: {route}");
        if route == "native" {
            assert!(
                name == "actions" || served(&name),
                "{name} is routed native but careerbrew-native has no handler for it"
            );
        }
    }
    for name in COMMANDS.iter().copied().chain(steps::commands()) {
        assert!(
            routes().iter().any(|(n, r)| n == name && r == "native"),
            "{name} has a native handler but is not a registry action routed native"
        );
    }
}

/// Each step module's commands have a parity test file that names each of
/// them, and no command is served by two modules.
#[test]
fn every_step_command_has_a_parity_test() {
    let mut seen: Vec<&str> = COMMANDS.to_vec();
    for step in steps::STEPS {
        if step.commands.is_empty() {
            continue;
        }
        let module = step.id.replace('-', "");
        let path = repo().join(format!("crates/cbcli/tests/step_{module}.rs"));
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|_| panic!("{} has commands but no {}", step.id, path.display()));
        for name in step.commands {
            assert!(!seen.contains(name), "{name} is served twice");
            seen.push(name);
            assert!(
                text.contains(&format!("\"{name}\"")),
                "{} names no case for {name}",
                path.display()
            );
        }
    }
}

#[test]
fn every_native_routed_command_matches_python_in_every_scenario() {
    let native: Vec<String> = routes()
        .into_iter()
        .filter(|(name, route)| route == "native" && COMMANDS.contains(&name.as_str()))
        .map(|(name, _)| name)
        .collect();
    assert_eq!(
        native.len(),
        COMMANDS.len(),
        "every routed handler is switched on"
    );
    let mut cases = 0;
    for scenario in SCENARIOS {
        let home = prepare(scenario);
        for name in &native {
            let args = argv(name);
            let want = observe(&home, &args, &Side::Python);
            let direct = observe(&home, &args, &Side::Native);
            let refused = direct.code == Some(64);
            if refused {
                assert!(
                    !scenario.serves.contains(&name.as_str()),
                    "{name} refused in {}, which it must serve",
                    scenario.id
                );
                assert!(direct.stdout.is_empty(), "{name} in {}", scenario.id);
                assert!(direct.events.is_empty(), "{name} in {}", scenario.id);
            } else {
                assert_eq!(
                    direct, want,
                    "{name} in careerbrew-native in {}",
                    scenario.id
                );
            }
            if scenario.must_refuse {
                assert!(refused, "{name} must refuse in {}", scenario.id);
            }
            let mut console = observe(&home, &args, &Side::Console);
            if refused {
                // A refusal is logged once, content-free, before Python runs.
                let refusal = console
                    .events
                    .iter()
                    .position(|row| row.contains("cli.native_unsupported"))
                    .unwrap_or_else(|| panic!("{name}: no refusal row in {}", scenario.id));
                console.events.remove(refusal);
            }
            assert_eq!(
                console, want,
                "{name} via the console script in {}",
                scenario.id
            );
            cases += 1;
        }
    }
    assert_eq!(cases, SCENARIOS.len() * COMMANDS.len());
}

fn scenario(id: &str) -> &'static Scenario {
    SCENARIOS.iter().find(|s| s.id == id).unwrap()
}

/// Each native web request gets a separate process so the CLI path, data
/// root and event settings cannot affect any other test in this binary.
fn web_read(home: &Home, name: &str, explicit_file: bool, native: bool) -> Observed {
    use std::process::Command;
    restore(home);
    let mut cmd = if native {
        let mut cmd = Command::new(std::env::current_exe().unwrap());
        cmd.args(["--exact", "web_read_actions_match_python", "--nocapture"]);
        cmd
    } else {
        let mut cmd = Command::new(repo().join(".venv/bin/python"));
        cmd.args([
            "-P",
            "-s",
            "-B",
            "-c",
            r#"
import json, sys
from careerbrew import actions
print(json.dumps(actions.run(sys.argv[1], {})))
"#,
            name,
        ]);
        cmd
    };
    base(&mut cmd, home);
    if native {
        cmd.env("CAREERBREW_NATIVE_BIN", BIN)
            .env("CAREERBREW_NATIVE_PYTHON", "/nonexistent")
            .env("CAREERBREW_TEST_WEB_READER", name)
            .env(
                "CAREERBREW_TEST_EXPLICIT_FILE",
                if explicit_file { "1" } else { "0" },
            );
    } else {
        cmd.env("CAREERBREW_NATIVE", "off");
    }
    let out = cmd.output().unwrap();
    assert!(out.status.success(), "{name}: {out:?}");
    let stdout = String::from_utf8(out.stdout).unwrap();
    let line = if native {
        stdout
            .split_once("WEB_RESULT=")
            .unwrap()
            .1
            .lines()
            .next()
            .unwrap()
    } else {
        stdout.trim_end()
    };
    let response: serde_json::Value = serde_json::from_str(line).unwrap();
    let mut files = Vec::new();
    walk(&home.data, &home.data, &mut files);
    files.sort();
    let events = std::fs::read_to_string(home.data.join("logs/events.jsonl"))
        .unwrap_or_default()
        .lines()
        .map(normalize)
        .collect();
    Observed {
        code: out.status.code(),
        stdout: response.to_string(),
        files,
        events,
    }
}

#[test]
fn web_read_actions_match_python() {
    use careerbrew_web::{actions_run, json};
    if let Ok(name) = std::env::var("CAREERBREW_TEST_WEB_READER") {
        assert!(ALL.contains(&name.as_str()));
        let body = if std::env::var("CAREERBREW_TEST_EXPLICIT_FILE").unwrap() == "1" {
            serde_json::json!({"values":{"file":"example.backup"}})
        } else {
            serde_json::json!({"values":{}})
        };
        let result = actions_run::post(&format!("/api/actions/{name}"), &body)
            .map(|answer| json::dumps(&answer.unwrap()))
            .unwrap_or_else(|| "null".to_owned());
        println!("WEB_RESULT={result}");
        return;
    }
    for id in [
        "empty-home",
        "corporate",
        "redacted-label",
        "redacted-plugin",
        "redacted-encrypted",
    ] {
        let setup = scenario(id);
        let home = prepare(setup);
        for name in setup.serves {
            let expected = web_read(&home, name, false, false);
            let actual = web_read(&home, name, false, true);
            assert_eq!(actual, expected, "{id} {name}");
            assert_eq!(actual.events.len(), 1, "{id} {name}");
            assert!(actual.events[0].contains("via\": \"ui\""), "{id} {name}");
        }
    }
    // With no backup at all, the web action has a native answer.
    let home = prepare(scenario("empty-home"));
    let expected = web_read(&home, "backup.verify", false, false);
    let actual = web_read(&home, "backup.verify", false, true);
    assert_eq!(actual, expected, "empty-home backup.verify");
    let home = prepare(scenario("backup-made"));
    let mut before = Vec::new();
    walk(&home.data, &home.data, &mut before);
    before.sort();
    let result = web_read(&home, "backup.verify", true, true);
    assert_eq!(result.stdout, "null");
    assert!(result.events.is_empty());
    assert_eq!(result.files, before);
}

/// Negative controls: the comparison sees a real difference, and the
/// refusal rules fire. The corporate and personal homes print different
/// `machine show` lines; a flag the native handler does not take, and a key
/// path `pathlib` would fold, are refused, not served.
#[test]
fn the_parity_comparison_detects_a_planted_difference() {
    let personal = observe(
        &prepare(scenario("personal-labelled")),
        &["machine", "show"],
        &Side::Native,
    );
    let corporate = observe(
        &prepare(scenario("corporate")),
        &["machine", "show"],
        &Side::Python,
    );
    assert_ne!(personal, corporate);
    assert!(personal.stdout.starts_with("role: personal label: desk-1"));
    assert!(corporate.stdout.starts_with("role: corporate"));
    let empty = prepare(scenario("empty-home"));
    let extra = observe(&empty, &["machine", "show", "--json"], &Side::Native);
    assert_eq!(extra.code, Some(64));
    let odd = prepare(scenario("odd-key-path"));
    assert_eq!(
        observe(&odd, &["data", "status"], &Side::Native).code,
        Some(64)
    );
    let python = observe(&odd, &["data", "status"], &Side::Python);
    assert!(python.stdout.contains("/backup.key"));
    assert!(!python.stdout.contains("//backup.key"));
    // The redaction homes print redacted lines on both sides, so the
    // scenarios compare real redaction. A profile that is not a map is
    // refused, not guessed.
    let label = prepare(scenario("redacted-label"));
    for side in [Side::Python, Side::Native] {
        let shown = observe(&label, &["machine", "show"], &side);
        assert_eq!(shown.stdout, "role: personal label: [REDACTED]\n");
    }
    let plugin = prepare(scenario("redacted-plugin"));
    for (args, line) in [
        (["plugin", "verify"], "ok  [REDACTED]\n"),
        (
            ["connectors", "list"],
            "[REDACTED]   secret=env allowed_by_policy=True\n",
        ),
    ] {
        let shown = observe(&plugin, &args, &Side::Native);
        assert!(shown.stdout.starts_with(line), "{args:?}: {}", shown.stdout);
    }
    let profile = prepare(scenario("odd-profile"));
    for args in [["machine", "show"], ["connectors", "list"]] {
        assert_eq!(observe(&profile, &args, &Side::Native).code, Some(64));
        assert_ne!(observe(&profile, &args, &Side::Python).code, Some(0));
    }
}

#[test]
fn repeatable_options_consume_the_same_words_as_argparse() {
    use careerbrew_cli::args;
    use std::collections::BTreeSet;
    use std::process::Command;

    // Ask the live leaf parsers which words they assign to each destination.
    let h = prepare_setup(&Setup {
        id: "repeatable",
        cli: &[],
        files: &[],
    });
    let mut python = Command::new(repo().join(".venv/bin/python"));
    base(&mut python, &h);
    let out = python
        .args([
            "-P",
            "-s",
            "-c",
            r#"
import argparse, json
from careerbrew import actions, cli
for path, leaf in actions._leaves(cli.build_parser()):
    # A positional with fixed choices takes its first choice; any other takes its own name.
    positional = {a.dest: list(a.choices)[0] if a.choices else a.dest for a in leaf._actions if not a.option_strings}
    given = list(positional.values())
    for a in leaf._actions:
        if not isinstance(a, argparse._AppendAction):
            continue
        flag = a.option_strings[0]
        words = [flag, "first", flag, "next"]
        if a.nargs == "+":
            words = given + words + ["last"]
        else:
            words += given
        parsed = vars(leaf.parse_args(words))
        print(json.dumps([".".join(path), words, a.dest, parsed[a.dest],
                          {k: parsed[k] for k in positional}]))
"#,
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let reg = Registry::load().unwrap();
    let mut seen = BTreeSet::new();
    let mut commands = BTreeSet::new();
    type Case = (
        String,
        Vec<String>,
        String,
        Vec<String>,
        std::collections::BTreeMap<String, String>,
    );
    for line in String::from_utf8(out.stdout).unwrap().lines() {
        let (name, words, dest, expected, positional): Case = serde_json::from_str(line).unwrap();
        let parsed = args::parse(&reg, &name, &words).unwrap_or_else(|| panic!("{name} {words:?}"));
        assert_eq!(parsed.list(&dest), expected, "{name} {dest}");
        for (key, val) in positional {
            assert_eq!(parsed.text(&key), Some(val.as_str()), "{name} {key}");
        }
        commands.insert(name.clone());
        seen.insert((name, dest));
    }
    assert!(commands.len() >= 12 && seen.len() >= 17);
}

fn assert_usage_error(args: &[&str]) {
    // Let both write handlers run if the parser mistakenly accepts the input.
    let mut home = prepare_setup(&Setup {
        id: "ambiguous-lists",
        cli: &[],
        files: &[(".plaintext", "")],
    });
    with_env(&mut home, "CAREERBREW_NOW", "2026-11-20T09:00:00");
    let before = vec![file_line(".plaintext", b"")];
    let python = observe(&home, args, &Side::Python);
    assert_eq!(python.code, Some(2));
    assert_eq!(python.files, before);
    let native = observe(&home, args, &Side::Native);
    assert_eq!(native.code, Some(64));
    assert_eq!(native.files, before);
    let console = observe(&home, args, &Side::Console);
    assert_eq!(console.code, python.code);
    assert_eq!(console.files, python.files);
}

#[test]
fn separator_before_action_values_matches_python() {
    let mut home = prepare_setup(&Setup {
        id: "separator",
        cli: &[],
        files: &[(".plaintext", "")],
    });
    with_env(&mut home, "CAREERBREW_NOW", "2026-11-20T09:00:00");
    for args in [
        &["actions", "--", "day"][..],
        &["actions", "--json", "--", "config.show"],
        &["config", "set", "--", "work_end", "18:00"],
        &["machine", "set", "--label", "desk-1", "--", "personal"],
        &["work", "priority", "set", "--rank", "1", "--", "tools"],
        &["exercises", "sync", "--", "two-sum", "valid-anagram"],
    ] {
        assert_same(&home, args, true, "positional separator");
    }
    for args in [
        &["actions", "--", "--json"][..],
        &["machine", "set", "--label", "--", "personal"],
        &["work", "priority", "set", "--", "tools", "--rank", "1"],
        &["ops", "run", "--", "scan", "--help"],
    ] {
        assert_refused(&home, args, "ambiguous separator");
    }
}

#[test]
fn ambiguous_lists_project_after_match() {
    assert_usage_error(&["work", "priority", "set", "--match", "x*", "acme"]);
}

#[test]
fn ambiguous_lists_solved_across_option() {
    assert_usage_error(&[
        "exercises",
        "sync",
        "two-sum",
        "--leetcode",
        "",
        "three-sum",
    ]);
}

#[test]
fn attached_options_match_python_including_writes_and_errors() {
    let mut home = prepare_setup(&Setup {
        id: "attached-options",
        cli: &[],
        files: &[(".plaintext", "")],
    });
    with_env(&mut home, "CAREERBREW_NOW", "2026-11-20T09:00:00");
    for args in [
        &["machine", "set", "personal", "--label=desk-1"][..],
        &["machine", "set", "personal", "--label="],
        &["report", "list", "--top=-1"],
        &["work", "project", "list", "--status=inactive"],
        &[
            "work",
            "priority",
            "set",
            "tools",
            "--rank=2",
            "--match=a=b",
            "--match=docs",
        ],
    ] {
        assert_same(&home, args, true, "attached value");
    }
    assert_usage_error(&["work", "priority", "set", "tools", "--rank=bad"]);
    assert_usage_error(&["work", "project", "list", "--status=invalid"]);
    assert_usage_error(&["day", "check", "--json=1"]);
}

// py-fsrs 6.3.2 starts an easy review at 8.2956 days, rounded to 8.
// It rounds a draw from [6, 11), so 11 is also possible. Check the
// same instant in both files and its UTC day in the feedback first.
fn check_easy_due(card: &mut serde_json::Value, row: &mut serde_json::Value, stdout: &mut String) {
    use chrono::{DateTime, Duration};
    assert_eq!(row["score"].as_f64(), Some(1.0));
    assert_eq!(row["rating"], "easy");
    assert_eq!(row["missed"], serde_json::json!([]));
    assert_eq!(card["due"], row["due"]);
    let due = DateTime::parse_from_rfc3339(row["due"].as_str().unwrap()).unwrap();
    let at = DateTime::parse_from_rfc3339("2026-11-20T09:00:00+00:00").unwrap();
    assert!(
        (6..=11).any(|days| due == at + Duration::days(days)),
        "{due}"
    );
    let review = format!("next review {}.", due.date_naive());
    assert!(stdout.contains(&review), "{stdout}");
    *stdout = stdout.replacen(&review, "next review <day>.", 1);
    card["due"] = serde_json::json!("<due>");
    row["due"] = serde_json::json!("<due>");
}

#[test]
fn first_drill_grade_matches_python_and_a_repeat_forwards_unwritten() {
    compare_first_grade("clarify", false);
}

#[test]
fn a_perfect_first_grade_matches_python_within_the_scheduler_window() {
    compare_first_grade("clarify,approach,correct,complexity,test", true);
}

fn compare_first_grade(met: &str, easy: bool) {
    use serde_json::Value;
    let mut home = prepare_setup(&Setup {
        id: "first-drill",
        cli: &[],
        files: &[(".plaintext", ""), ("settings.yaml", "timezone: Etc/UTC\n")],
    });
    home.env
        .push(("CAREERBREW_NOW".into(), "2026-11-20T09:00:00+00:00".into()));
    let item = "arrays-two-pointers-1";
    let args = ["drill", "answer", item, "--met", met, "--seconds", "30"];
    let folder = home.data.join("tutor");
    let read = |name: &str| std::fs::read_to_string(folder.join(name)).unwrap();
    let snapshot = || {
        let mut cards: Value = serde_json::from_str(&read("cards.json")).unwrap();
        assert_eq!(cards.as_object().unwrap().len(), 1);
        // Both card constructors assign the current millisecond as the ID.
        let id = cards[item]
            .as_object_mut()
            .unwrap()
            .remove("card_id")
            .unwrap();
        assert!(id.as_u64().unwrap() > 0);
        let row = |name| serde_json::from_str::<Value>(&read(name)).unwrap();
        (cards, row("attempts.jsonl"), row("readiness.jsonl"))
    };
    let run = |side| {
        let mut result = observe(&home, &args, &side);
        assert_eq!(result.code, Some(0), "{result:?}");
        assert!(result.events.iter().any(|r| r.contains("tutor.attempt")));
        let paths = result
            .files
            .into_iter()
            .map(|s| s.split_once(' ').unwrap().0.to_owned())
            .collect::<Vec<_>>();
        let (mut cards, mut row, readiness) = snapshot();
        if easy {
            check_easy_due(&mut cards[item], &mut row, &mut result.stdout);
        }
        (result.stdout, result.events, paths, (cards, row, readiness))
    };
    let expected = run(Side::Python);
    assert_eq!(run(Side::Console), expected);
    assert_eq!(run(Side::Native), expected);
    let before = ["cards.json", "attempts.jsonl", "readiness.jsonl"].map(read);
    let again = observe_current(&home, &args, &Side::Native);
    assert_eq!(again.code, Some(64));
    assert!(again.stdout.is_empty());
    assert_eq!(again.events, expected.1);
    assert_eq!(
        ["cards.json", "attempts.jsonl", "readiness.jsonl"].map(read),
        before
    );
}

#[test]
fn concurrent_first_grades_keep_both_cards_and_rows() {
    use serde_json::Value;
    use std::fs;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    let mut home = prepare_setup(&Setup {
        id: "grade-pair",
        cli: &[],
        files: &[(".plaintext", ""), ("settings.yaml", "timezone: Etc/UTC\n")],
    });
    home.env
        .push(("CAREERBREW_NOW".into(), "2026-11-20T09:00:00+00:00".into()));
    let dir = home.data.join("tutor");
    let items = ["arrays-two-pointers-1", "hashmap-counting-1"];
    let spawn = |native: bool, item: &str| {
        let args = ["drill", "answer", item, "--met", "clarify"];
        let mut cmd = if native {
            let mut cmd = Command::new(BIN);
            base(&mut cmd, &home);
            cmd.args(args);
            cmd
        } else {
            let mut cmd = python(&home, &args);
            cmd.env("CAREERBREW_NATIVE", "off");
            cmd
        };
        cmd.stdout(Stdio::null()).spawn().unwrap()
    };
    let read = |name| fs::read_to_string(dir.join(name)).unwrap();
    let rows = |name| {
        read(name)
            .lines()
            .map(|row| serde_json::from_str::<Value>(row).unwrap())
            .collect::<Vec<_>>()
    };
    // On hosted Linux, wait for the kernel to report that a writer has
    // reached the lock. No assumption about process startup speed.
    #[cfg(target_os = "linux")]
    let waiting = |pid: u32| {
        fs::read_to_string("/proc/locks")
            .unwrap()
            .lines()
            .any(|line| {
                let mut fields = line.split_whitespace().skip(1);
                fields.next() == Some("->")
                    && fields.next() == Some("FLOCK")
                    && fields.nth(2).and_then(|value| value.parse::<u32>().ok()) == Some(pid)
            })
    };
    for (writers, same_card) in [
        ([false, false], false),
        ([true, true], false),
        ([false, true], false),
        ([true, true], true),
    ] {
        for trial in 0..if same_card { 1 } else { 10 } {
            restore(&home);
            let deadline = Instant::now() + Duration::from_secs(30);
            // Queue two first grades against the same empty schedule. For
            // different cards, stop the first writer at the final append.
            let pause = (trial == 0).then(|| {
                if same_card {
                    careerbrew_vault::lock::acquire_parent(&dir.join("cards.json")).unwrap()
                } else {
                    careerbrew_vault::lock::acquire_exact(&careerbrew_vault::lock::lock_path(
                        &dir.join("readiness.jsonl"),
                    ))
                    .unwrap()
                }
            });
            let mut first = spawn(writers[0], items[0]);
            let mut second = same_card.then(|| spawn(writers[1], items[0]));
            let mut held = true;
            if let Some(pause) = pause {
                loop {
                    #[cfg(target_os = "linux")]
                    let ready = waiting(first.id())
                        && second.as_ref().is_none_or(|child| waiting(child.id()));
                    #[cfg(not(target_os = "linux"))]
                    let ready = same_card
                        || dir
                            .join("attempts.jsonl")
                            .metadata()
                            .is_ok_and(|m| m.len() > 0);
                    if ready {
                        break;
                    }
                    if Instant::now() >= deadline || first.try_wait().unwrap().is_some() {
                        for child in std::iter::once(&mut first).chain(second.iter_mut()) {
                            let _ = child.kill();
                            let _ = child.wait();
                        }
                        panic!("grade did not reach the expected lock");
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
                if !same_card {
                    held = rows("attempts.jsonl").len() == 1
                        && !dir.join("readiness.jsonl").exists()
                        && matches!(
                            fs::File::open(&dir).unwrap().try_lock(),
                            Err(fs::TryLockError::WouldBlock)
                        );
                }
                drop(pause);
            }
            let mut children = [first, second.unwrap_or_else(|| spawn(writers[1], items[1]))];
            while children
                .iter_mut()
                .any(|child| child.try_wait().unwrap().is_none())
            {
                if Instant::now() >= deadline {
                    for child in &mut children {
                        let _ = child.kill();
                        let _ = child.wait();
                    }
                    panic!("grade writers stalled {writers:?} trial {trial}");
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            let mut codes = children.map(|mut child| child.wait().unwrap().code().unwrap());
            codes.sort();
            if same_card {
                assert_eq!(codes, [0, 64]);
                let cards: Value = serde_json::from_str(&read("cards.json")).unwrap();
                assert_eq!(cards.as_object().unwrap().len(), 1);
                assert!(cards[items[0]].is_object());
                assert_eq!(rows("attempts.jsonl").len(), 1);
                assert_eq!(rows("readiness.jsonl").len(), 1);
                continue;
            }
            assert_eq!(codes, [0, 0], "{writers:?} trial {trial}");
            assert!(held, "grade released the schedule early {writers:?}");
            let cards: Value = serde_json::from_str(&read("cards.json")).unwrap();
            assert_eq!(cards.as_object().unwrap().len(), 2);
            let attempts = rows("attempts.jsonl");
            assert_eq!(attempts.len(), 2);
            for item in items {
                assert!(cards[item].is_object());
                assert!(attempts.iter().any(|row| row["item"] == item));
            }
            let readiness = rows("readiness.jsonl");
            assert_eq!(readiness.len(), 2);
            assert!(readiness.iter().all(|row| row["readiness"].is_number()));
        }
    }
}

#[test]
fn unsupported_first_grades_forward_without_changing_files() {
    use std::fs;
    use std::os::unix::fs::symlink;
    // Also catch same-length edits and replaced links, which a file
    // count or the default parity snapshot alone cannot detect.
    fn unchanged(before: &std::path::Path, after: &std::path::Path) {
        let kind = before.symlink_metadata().unwrap().file_type();
        assert_eq!(
            kind,
            after.symlink_metadata().unwrap().file_type(),
            "{after:?}"
        );
        if kind.is_symlink() {
            assert_eq!(
                fs::read_link(before).unwrap(),
                fs::read_link(after).unwrap()
            );
        } else if kind.is_dir() {
            assert_eq!(
                fs::read_dir(before).unwrap().count(),
                fs::read_dir(after).unwrap().count(),
                "{after:?}"
            );
            for entry in fs::read_dir(before).unwrap() {
                let entry = entry.unwrap();
                unchanged(&entry.path(), &after.join(entry.file_name()));
            }
        } else {
            assert_eq!(
                fs::read(before).unwrap(),
                fs::read(after).unwrap(),
                "{after:?}"
            );
        }
    }

    #[derive(Debug, Clone, Copy)]
    enum Case {
        Plugin,
        EmptyRubric,
        Generated,
        OtherVoiceRepo,
        BadAttempt(&'static str),
        Link(&'static str),
        WrongType(&'static str),
        Broken(&'static str),
    }

    let mut cases = vec![
        Case::Plugin,
        Case::EmptyRubric,
        Case::Generated,
        Case::OtherVoiceRepo,
        Case::BadAttempt(r#"{"item":"arrays-two-pointers-1"}"#),
        Case::BadAttempt(r#"{"item":"arrays-two-pointers-1","score":"1"}"#),
    ];
    for path in [
        "tutor",
        "tutor/cards.json",
        "tutor/attempts.jsonl",
        "tutor/readiness.jsonl",
    ] {
        cases.extend([Case::Link(path), Case::WrongType(path)]);
        if path != "tutor" {
            cases.push(Case::Broken(path));
        }
    }
    for case in cases {
        let mut home = prepare_step(
            &Setup {
                id: "grade-refusal",
                cli: &[],
                files: &[(".plaintext", ""), ("settings.yaml", "timezone: Etc/UTC\n")],
            },
            tempfile::tempdir().unwrap(),
            |h, _| {
                let data = &h.data;
                let tutor = data.join("tutor");
                match case {
                    Case::Plugin => {
                        fs::write(data.join(steps::PLUGIN_LOCK), r#"{"plugins":{"demo":{"name":"demo","source":"local-folder","version":"1.0.0","origin":"plugin:demo"}}}"#).unwrap();
                        let dir = data.join("plugins/demo");
                        fs::create_dir_all(&dir).unwrap();
                        fs::write(
                            dir.join("careerbrew-plugin.yaml"),
                            "name: demo\nversion: 1.0.0\nprovides: {}\n",
                        )
                        .unwrap();
                    }
                    Case::EmptyRubric | Case::OtherVoiceRepo => {
                        let knowledge = h.home.join("knowledge");
                        fs::create_dir_all(knowledge.join("rubrics")).unwrap();
                        fs::write(knowledge.join("topics.yaml"), "items:\n- {id: arrays-two-pointers-1, topic: practice, rubric: coding}\n").unwrap();
                        fs::write(
                            knowledge.join("rubrics/coding.yaml"),
                            if matches!(case, Case::EmptyRubric) {
                                "id: coding\ncriteria: []\n"
                            } else {
                                // The voice checkout can grade the same ID under
                                // "practice" instead of the CLI's "data structures".
                                include_str!("../../../knowledge/rubrics/coding.yaml")
                            },
                        )
                        .unwrap();
                    }
                    Case::Generated => {
                        fs::create_dir(&tutor).unwrap();
                        fs::write(tutor.join("gap-items.yaml"), "items:\n- {id: arrays-two-pointers-1, topic: practice, rubric: coding}\n").unwrap();
                    }
                    Case::BadAttempt(row) => {
                        fs::create_dir(&tutor).unwrap();
                        fs::write(tutor.join("attempts.jsonl"), row).unwrap();
                    }
                    Case::Link("tutor") => {
                        fs::create_dir(data.join("target")).unwrap();
                        symlink("target", &tutor).unwrap();
                    }
                    Case::Link(name) => {
                        fs::create_dir(&tutor).unwrap();
                        let text = if name.ends_with("cards.json") {
                            "{}"
                        } else {
                            ""
                        };
                        fs::write(tutor.join("target"), text).unwrap();
                        symlink("target", data.join(name)).unwrap();
                    }
                    Case::WrongType("tutor") => fs::write(&tutor, "file").unwrap(),
                    Case::WrongType(name) => fs::create_dir_all(data.join(name)).unwrap(),
                    Case::Broken(name) => {
                        fs::create_dir(&tutor).unwrap();
                        fs::write(data.join(name), "{").unwrap();
                    }
                }
            },
        );
        let other = home.home.canonicalize().unwrap();
        if matches!(case, Case::EmptyRubric | Case::OtherVoiceRepo) {
            with_env(&mut home, "CAREERBREW_RUST23_REPO", other.to_str().unwrap());
        }
        if matches!(case, Case::EmptyRubric) {
            with_env(&mut home, "CAREERBREW_NATIVE_REPO", other.to_str().unwrap());
        }
        with_env(&mut home, "CAREERBREW_NOW", "2026-11-20T09:00:00+00:00");
        let live = home.home.parent().unwrap();
        let result = observe_current(
            &home,
            &["drill", "answer", "arrays-two-pointers-1"],
            &Side::Native,
        );
        assert_eq!(result.code, Some(64), "{case:?} {result:?}");
        assert!(result.stdout.is_empty(), "{case:?}");
        unchanged(&live.with_file_name("snap"), live);
    }
}
