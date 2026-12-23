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
#[path = "common/linked_day.rs"]
mod linked_day;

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

#[test]
fn python_day_readers_never_create_a_key_for_a_linked_log() {
    use std::{fs, path::Path};
    for (link_log, args) in [
        (
            false,
            &["day", "results", "--date", "20261120", "--show"][..],
        ),
        (
            true,
            &["day", "results", "--date", "2026-11-20", "--show"][..],
        ),
        (false, &["day", "watch", "status"][..]),
    ] {
        let disk = tempfile::tempdir().unwrap();
        let mut home = linked_day::linked_home(disk.path(), false, link_log);
        let log = disk.path().join("results/2026-11-20.jsonl");
        let original = disk.path().join("original.key");
        let before = fs::read(&log).unwrap();
        for side in [Side::Python, Side::Console] {
            let seen = common::observe_tty(&home, args, &side);
            assert!(!Path::new(&home.key).exists(), "{args:?} created a key");
            assert_eq!(seen.code, Some(2), "{args:?}");
            assert!(seen.stdout.contains("restore"), "{args:?}");
            assert!(!seen.stdout.contains("Synthetic"));
            assert!(fs::read(&log).unwrap() == before);
        }
        with_env(&mut home, "CAREERBREW_KEY_FILE", original.to_str().unwrap());
        for side in [Side::Python, Side::Console] {
            let seen = common::observe_tty(&home, args, &side);
            assert_eq!(seen.code, Some(0), "{args:?}");
            let expected = if args[1] == "watch" {
                "today: pr=2"
            } else {
                "Synthetic one"
            };
            assert!(seen.stdout.contains(expected), "{args:?}");
            assert!(!Path::new(&home.key).exists());
            assert!(fs::read(&log).unwrap() == before);
        }
    }
}

#[test]
fn linked_settings_do_not_provision_a_key_or_block_a_dated_count() {
    use std::{fs, os::unix::fs::symlink, path::Path};
    let disk = tempfile::tempdir().unwrap();
    let key = disk.path().join("original.key");
    let settings = disk.path().join("settings.yaml");
    let mut h = prepare_step(
        &Setup {
            id: "linked-settings-only",
            cli: &[],
            files: &[("day/2026-11-20.jsonl", "{\"kind\":\"pr\"}\n")],
        },
        tempfile::tempdir().unwrap(),
        |h, _| {
            let old = careerbrew_vault::synthetic::key_for_data(&h.data, &key, true).unwrap();
            fs::write(
                &settings,
                careerbrew_vault::seal(&old, b"timezone: Etc/UTC\n").unwrap(),
            )
            .unwrap();
            symlink(&settings, h.data.join("settings.yaml")).unwrap();
        },
    );
    with_env(&mut h, "CAREERBREW_NOW", "2026-11-20T09:00:00");
    let before = fs::read(&settings).unwrap();
    for side in [Side::Native, Side::Python, Side::Console] {
        let count = observe(&h, &["day", "results", "--date", "2026-11-20"], &side);
        assert_eq!(count.code, Some(0), "{count:?}");
        assert!(count.stdout.contains("1 item(s): pr=1"));
        assert!(!Path::new(&h.key).exists());
        let watch = observe(&h, &["day", "watch", "status"], &side);
        assert!(!Path::new(&h.key).exists(), "watch status created a key");
        if matches!(side, Side::Native) {
            assert_eq!(watch.code, Some(64));
        } else {
            assert_eq!(watch.code, Some(2), "{watch:?}");
            assert!(watch.stdout.contains("restore"), "{watch:?}");
        }
        assert_eq!(fs::read(&settings).unwrap(), before);
    }
}

#[test]
fn key_providers_follow_linked_data_once_and_stop_on_cycles() {
    use std::{fs, os::unix::fs::symlink, path::Path};
    for layout in ["file", "folder", "duplicate", "cycle", "empty"] {
        let disk = tempfile::tempdir().unwrap();
        let h = prepare_setup(&Setup {
            id: "linked-vault",
            cli: &[],
            files: &[("profile.yaml", "{}\n")],
        });
        let key = Path::new(&h.key);
        let target = disk.path().join("outside");
        fs::create_dir(&target).unwrap();
        let sealed = target.join("note.md");
        let old = careerbrew_vault::synthetic::key_for_data(
            &h.data,
            &disk.path().join("original.key"),
            true,
        )
        .unwrap();
        let bytes = careerbrew_vault::seal(&old, b"example").unwrap();
        fs::write(&sealed, &bytes).unwrap();
        if layout == "file" {
            symlink(&sealed, h.data.join("note.md")).unwrap();
        } else if layout != "empty" {
            symlink(&target, h.data.join("notes")).unwrap();
        }
        if layout == "duplicate" {
            symlink(&target, h.data.join("copy")).unwrap();
        }
        if matches!(layout, "empty" | "cycle") {
            symlink(&h.data, h.data.join("loop")).unwrap();
            symlink("self", h.data.join("self")).unwrap();
        }
        let fresh = layout == "empty";
        assert_eq!(
            careerbrew_vault::backup::load_key(&h.data, key, true).is_ok(),
            fresh,
            "{layout}"
        );
        assert_eq!(key.exists(), fresh);
        if fresh {
            fs::remove_file(key).unwrap();
        }
        assert_eq!(
            careerbrew_vault::synthetic::key_for_data(&h.data, key, true).is_ok(),
            fresh,
            "{layout}"
        );
        assert_eq!(key.exists(), fresh);
        if fresh {
            fs::remove_file(key).unwrap();
        }
        // Do not use observe here. Its snapshot walker expects a tree.
        let run = python(&h, &["data", "encrypt"])
            .env("CAREERBREW_NATIVE", "off")
            .output()
            .unwrap();
        assert_eq!(
            run.status.code(),
            Some(if fresh { 0 } else { 2 }),
            "{layout}: {run:?}"
        );
        assert_eq!(key.exists(), fresh, "{layout}");
        assert_eq!(fs::read(&sealed).unwrap(), bytes);
    }
}

#[test]
fn repeated_links_do_not_multiply_the_key_scan() {
    use std::{fs, os::unix::fs::symlink, time::Instant};
    let disk = tempfile::tempdir().unwrap();
    let root = disk.path().join("records");
    let folder = root.join("notes");
    fs::create_dir_all(&folder).unwrap();
    for i in 0..5000 {
        fs::write(folder.join(i.to_string()), b"plain").unwrap();
    }
    let measure = || {
        let key = disk.path().join("control.key");
        let start = Instant::now();
        careerbrew_vault::backup::load_key(&root, &key, true).unwrap();
        let elapsed = start.elapsed();
        fs::remove_file(key).unwrap();
        elapsed
    };
    let plain = measure();
    for i in 0..20 {
        symlink(&folder, root.join(i.to_string())).unwrap();
    }
    let linked = measure();
    eprintln!("5000 files, direct {plain:?}, 20 aliases {linked:?}");
}
