// Named exception to clippy.toml: a test checks that a written stamp is strict RFC 3339 (#2095).
#![allow(clippy::disallowed_methods)]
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
//! The Python and console sides are recorded answers of the pinned Python
//! (#2247): only the recorder starts Python. Cases that no recording can
//! hold are in `parity_live.rs`. Telemetry sends stay off (`DO_NOT_TRACK=1`):
//! the native binary never sends (docs/decisions/0010-native-pilot-hooks.md).
mod common;
#[path = "common/oracle.rs"]
mod oracle;

use careerbrew_cli::registry::Registry;
use careerbrew_cli::routed::{BACKUP_WRITERS, COMMANDS};
use careerbrew_cli::steps;
use common::*;
use serde_json::{json, Value};

/// A time for the setup steps that write one down.
const SETUP_NOW: &str = "2026-11-19T09:00:00";

/// Python's side of a comparison: recorded once, then read without Python.
/// `probe` must not call another recorded helper.
fn recorded(inputs: Value, probe: impl FnOnce() -> Value) -> Value {
    oracle::answer(&oracle::next_case(), inputs, probe)
}

fn kept(seen: &Observed) -> Value {
    json!({"code": seen.code, "stdout": seen.stdout, "files": seen.files, "events": seen.events})
}

/// `common::observe`, with Python's and the console's runs recorded.
fn observe(home: &Home, args: &[&str], side: &Side) -> Observed {
    let name = match side {
        Side::Native => return common::observe(home, args, side),
        Side::Python => "python",
        Side::Console => "console",
    };
    oracle::observed(recorded(json!([oracle::start(home, args), name]), || {
        kept(&common::observe(home, args, side))
    }))
}

/// The home of a scenario. A plugin and a backup are added with the native
/// code on both sides: Python's own would differ on each recording.
fn prepare_recorded(scenario: &'static Scenario) -> Home {
    let backup: &[&str] = &["backup", "create"];
    let (cli, archive) = match scenario.cli.split_last() {
        Some((last, rest)) if *last == backup => (rest, true),
        _ => (scenario.cli, false),
    };
    let plugin = match cli {
        [["plugin", "add", source]] => Some(*source),
        _ => None,
    };
    let mut home = oracle::prepare_setup(&Setup {
        id: scenario.id,
        cli: if plugin.is_some() { &[] } else { cli },
        files: scenario.files,
    });
    if scenario.odd_key_path {
        home.key = home.key.replace("/backup.key", "//backup.key");
    }
    if let Some(source) = plugin {
        // The sealed lock names the source folder, so its size follows that
        // path. A copy in the home has one length in every checkout.
        let copy = home.home.join("plugin-source");
        copy_tree(&common::repo().join(source), &copy);
        let mut add = std::process::Command::new(BIN);
        add.args(["plugin", "add"]).arg(&copy);
        base(&mut add, &home);
        let done = add
            .env("CAREERBREW_TEST_NOW", SETUP_NOW)
            .env("CAREERBREW_NOW", SETUP_NOW)
            .output()
            .unwrap();
        assert!(done.status.success(), "plugin add: {done:?}");
        let _ = std::fs::remove_file(home.data.join("logs/events.jsonl"));
    }
    if archive {
        let written = careerbrew_vault::synthetic_transfer::write_legacy_fixture(
            &home.data,
            &home.home.join("backup.key"),
            &[home.home.join("Backups/careerbrew")],
            "20261119T090000000000Z",
        )
        .unwrap();
        // The archive's bytes hold file times, so its digest differs by run.
        let name = written[0].file_name().unwrap().to_str().unwrap();
        let digest = name.rsplit_once('-').unwrap().1.to_owned();
        home.aliases.push((digest, "<sha>.cbk"));
    }
    if plugin.is_some() || archive {
        home.fixture += &format!("\n{:?}", scenario.cli);
        let live = home.home.parent().unwrap();
        let snap = live.with_file_name("snap");
        std::fs::remove_dir_all(&snap).unwrap();
        copy_tree(live, &snap);
    }
    home
}

/// A home whose files the test itself writes, so it has no setup command.
fn prepare_own(setup: &Setup, init: impl FnOnce(&Home)) -> Home {
    // A clock pin without an offset takes the machine's zone.
    std::env::set_var("CAREERBREW_TEST_ZONE", "UTC");
    let mut home = prepare_step(setup, tempfile::tempdir().unwrap(), |home, _| init(home));
    home.aliases
        .push((home.home.display().to_string(), "<home>"));
    home.aliases
        .push((home._dir.path().display().to_string(), "<root>"));
    home
}

#[test]
fn editor_command_escapes_match_python_shlex() {
    let commands = [
        r#"test "\$HOME" != '$HOME'"#,
        "editor \"\\\x60\"",
        "editor \"line\\\nnext\"",
        "editor line\\\nnext",
        r#"editor "a\"b\\c\q""#,
        "editor\twide\u{a0}name\u{202f}with\u{2003}spaces\r\nnext",
    ];
    let printed = recorded(json!(commands), || {
        let home = oracle::prepare_setup(&Setup {
            id: "shlex-parity",
            cli: &[],
            files: &[],
        });
        let mut python = std::process::Command::new(repo().join(".venv/bin/python"));
        base(&mut python, &home);
        let output = python
            .args([
                "-P",
                "-s",
                "-c",
                "import json, shlex, sys; print(json.dumps([shlex.split(s) for s in sys.argv[1:]]))",
            ])
            .args(commands)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        json!(String::from_utf8(output.stdout).unwrap())
    });
    let expected: Vec<Vec<String>> = serde_json::from_str(printed.as_str().unwrap()).unwrap();
    assert_eq!(expected.len(), commands.len());
    for (command, argv) in commands.into_iter().zip(expected) {
        assert_eq!(
            careerbrew_vault::cli::editor_argv(command).unwrap(),
            argv,
            "{command:?}"
        );
    }
}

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
    assert_eq!(
        names, routed,
        "run: cargo xtask gen-registry --python .venv/bin/python"
    );
}

#[test]
fn every_native_route_has_a_native_handler() {
    let served = |name: &str| {
        COMMANDS.contains(&name)
            || BACKUP_WRITERS.contains(&name)
            || steps::commands().any(|c| c == name)
    };
    for (name, route) in routes() {
        assert!(route == "native" || route == "python", "{name}: {route}");
        if route == "native" {
            assert!(
                name == "actions" || served(&name),
                "{name} is routed native but careerbrew-native has no handler for it"
            );
        }
    }
    for name in COMMANDS
        .iter()
        .chain(BACKUP_WRITERS)
        .copied()
        .chain(steps::commands())
    {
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
    let mut seen: Vec<&str> = COMMANDS.iter().chain(BACKUP_WRITERS).copied().collect();
    for step in steps::STEPS {
        if step.commands.is_empty() {
            continue;
        }
        // `rust-24` is step_rust24.rs, and a step named in words keeps them
        // apart: `levels-sign-in` is step_levels_sign_in.rs.
        let suite = |dash: &str| {
            let module = step.id.replace('-', dash);
            repo().join(format!("crates/cbcli/tests/step_{module}.rs"))
        };
        let path = Some(suite("_"))
            .filter(|path| path.is_file())
            .unwrap_or_else(|| suite(""));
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
        let home = prepare_recorded(scenario);
        for name in &native {
            let args = argv(name);
            let want = observe(&home, &args, &Side::Python);
            let mut direct = observe(&home, &args, &Side::Native);
            if name == "plugin.list" {
                common::recorded_flow_rows(&args, &mut direct.stdout);
            }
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

#[test]
fn corporate_ops_commands_stop_before_any_tool_runs() {
    let mut home = prepare_recorded(scenario("corporate"));
    native_checkout(&mut home);
    let marker = home._dir.path().join("tool-started");
    let checkout = home._dir.path().join("checkout");
    with_env(&mut home, "TOOL_MARKER", marker.to_str().unwrap());
    with_env(
        &mut home,
        "CAREERBREW_CAREER_OPS_DIR",
        checkout.to_str().unwrap(),
    );
    let trap = r#"echo "$0" >> "$TOOL_MARKER"; exit 17"#;
    fake_tools(&mut home, &[("git", trap), ("node", trap), ("npm", trap)]);
    for args in [
        &["jobs", "levels"][..],
        &["ops", "status"],
        &["ops", "coverage"],
        &["ops", "mode", "oferta"],
        &["ops", "install"],
        &["ops", "run", "scan"],
    ] {
        let (out, _) = oracle::compare_live(&home, args, true, "jobs role guard");
        assert_eq!(out.code, Some(2), "{args:?}");
        assert!(out.stdout.contains("`jobs` is personal-only"));
        assert!(!marker.exists() && !checkout.exists(), "{args:?}");
    }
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
        cmd.env("CAREERBREW_NATIVE", "off")
            .env("CAREERBREW_NATIVE_BIN", BIN);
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
    let mut response: serde_json::Value = serde_json::from_str(line).unwrap();
    if native && name == "plugin.list" {
        if let Some(serde_json::Value::String(text)) = response.get_mut("output") {
            common::recorded_flow_rows(&["plugin", "list"], text);
        }
    }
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
        stdout: portable(response.to_string(), &home.aliases),
        files,
        events,
    }
}

fn python_web_read(home: &Home, name: &str) -> Observed {
    oracle::observed(recorded(
        json!([oracle::start(home, &[]), "web read", name]),
        || kept(&web_read(home, name, false, false)),
    ))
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
        let home = prepare_recorded(setup);
        for name in setup.serves {
            let expected = python_web_read(&home, name);
            let actual = web_read(&home, name, false, true);
            assert_eq!(actual, expected, "{id} {name}");
            assert_eq!(actual.events.len(), 1, "{id} {name}");
            assert!(actual.events[0].contains("via\": \"ui\""), "{id} {name}");
        }
    }
    // With no backup at all, the web action has a native answer.
    let home = prepare_recorded(scenario("empty-home"));
    let mut expected = python_web_read(&home, "backup.verify");
    // Intentional difference from Python (#3275). Keep the repair and exit, omit arguments.
    let mut old: serde_json::Value = serde_json::from_str(&expected.stdout).unwrap();
    assert_eq!(old["exit"], 1);
    old["argv"] = json!([]);
    expected.stdout = old.to_string();
    let actual = web_read(&home, "backup.verify", false, true);
    assert_eq!(actual, expected, "empty-home backup.verify");
    let home = prepare_recorded(scenario("backup-made"));
    let mut before = Vec::new();
    walk(&home.data, &home.data, &mut before);
    before.sort();
    let result = web_read(&home, "backup.verify", true, true);
    let answer: serde_json::Value = serde_json::from_str(&result.stdout).unwrap();
    assert_eq!(answer["exit"], 2);
    assert_eq!(answer["argv"], json!([]));
    assert_eq!(
        answer["output"].as_str().unwrap().trim_end(),
        "error: backup file not found: example.backup"
    );
    assert_eq!(result.events.len(), 1);
    let event = &result.events[0];
    for field in [
        r#"event": "cli.error""#,
        r#"command": "backup.verify""#,
        r#"error": "filenotfounderror""#,
        r#"via": "ui""#,
    ] {
        assert!(event.split(';').any(|item| item == field), "{event}");
    }
    assert_eq!(result.files, before);
}

/// `cargo test` runs the tests of this file in one process. A pin that reached
/// the others gave one side of a running comparison content digests.
#[test]
fn a_pin_of_one_test_leaves_the_others_alone() {
    std::thread::spawn(|| {
        strict("2026-12-01T10:00:00");
        assert_eq!(pinned_now().as_deref(), Some("2026-12-01T10:00:00"));
        assert_eq!(file_line("a", b"x"), "a 1 af63f54c86021707");
    })
    .join()
    .unwrap();
    assert_eq!(file_line("a", b"x"), "a 1");
    assert_eq!(pinned_now(), None);
}

/// The web app's owner sees and changes what `actions.OWNER_UI` allows: the
/// server proves it to its child with the stored web token.
#[test]
fn web_owner_actions_match_python() {
    use careerbrew_web::{actions_run, json};
    if let Ok(name) = std::env::var("CAREERBREW_TEST_OWNER_ACTION") {
        let body =
            serde_json::from_str(&std::env::var("CAREERBREW_TEST_OWNER_BODY").unwrap()).unwrap();
        let result = actions_run::post(&format!("/api/actions/{name}"), &body)
            .map(|answer| json::dumps(&answer.unwrap()))
            .unwrap_or_else(|| "null".to_owned());
        println!("WEB_RESULT={result}");
        return;
    }
    strict_here("2026-12-01T10:00:00");
    let home = oracle::prepare_setup(&Setup {
        id: "web-owner",
        cli: &[&["web", "rotate-token", "--yes"]],
        // The token is made at the pinned time and checked against the wall
        // clock, so it lives long enough for any run date.
        files: &[
            (
                "settings.yaml",
                "timezone: Etc/UTC\nweb_token_max_days: 36500\n",
            ),
            (".plaintext", ""),
        ],
    });
    for (name, body) in [
        ("goals.show", r#"{"values":{}}"#),
        ("work.project.list", r#"{"values":{}}"#),
        ("work.claim.list", r#"{"values":{}}"#),
        ("work.priority.show", r#"{"values":{}}"#),
        ("work.promise.list", r#"{"values":{}}"#),
        ("work.session.list", r#"{"values":{}}"#),
        ("work.team.list", r#"{"values":{}}"#),
        ("signals", r#"{"values":{}}"#),
        (
            "work.task",
            r#"{"values":{"title":"Synthetic task"},"confirm":true}"#,
        ),
        (
            "connect",
            r#"{"values":{"kind":"outlook","client_id":"synthetic"},"confirm":true}"#,
        ),
        // Values the web server used to hand to Python (#1838).
        (
            "work.task",
            r#"{"values":{"title":"Synthetic task","why":"- shipped","hours":" 1_0 "},"confirm":true}"#,
        ),
        (
            "config.set",
            r#"{"values":{"key":"web_token_max_days","value":1.5}}"#,
        ),
        (
            "ops.run",
            r#"{"values":{"script":"no-such-script","args":"--dry-run 'two words'"}}"#,
        ),
    ] {
        // The setup's web token is random, so the home is not signed.
        let mut expected = recorded(json!([home.fixture, name, body]), || {
            json!(owner_action(&home, name, body, false))
        });
        // Intentional difference from Python (#3275). Compare every other field and all events.
        let mut response: serde_json::Value =
            serde_json::from_str(expected[0].as_str().unwrap()).unwrap();
        if response["exit"] != 0 {
            response["argv"] = json!([]);
            expected[0] = json!(response.to_string());
        }
        let actual = owner_action(&home, name, body, true);
        assert_eq!(json!(actual), expected, "{name}");
        assert_ne!(actual.0, "null", "{name}: handed to Python");
    }

    // The variable alone is not proof, and neither is a wrong or expired
    // token. The stored token, while it is current, is.
    let stored = std::fs::read_to_string(home.data.join("day/web-token.json")).unwrap();
    let stored: serde_json::Value = serde_json::from_str(&stored).unwrap();
    let line = format!("{}\n", stored["token"].as_str().unwrap());
    let mut old = stored.clone();
    old["created"] = "1800-01-01T00:00:00+00:00".into();
    let now = "2026-12-01T10:00:00";
    let back_then = "1800-01-02T00:00:00";
    for (proof, expired, at, exit) in [
        (None, false, now, 3),
        (Some("not-the-token\n"), false, now, 3),
        (Some(line.as_str()), true, now, 3),
        // A pin in the token's lifetime does not revive it.
        (Some(line.as_str()), true, back_then, 3),
        (Some(line.as_str()), false, now, 0),
    ] {
        restore(&home);
        if expired {
            std::fs::write(home.data.join("day/web-token.json"), old.to_string()).unwrap();
        }
        let mut command = std::process::Command::new(BIN);
        command.args(["work", "task", "Synthetic task", "--source", "user"]);
        base(&mut command, &home);
        command
            .env("CAREERBREW_NATIVE_VIA", "ui")
            .env("CAREERBREW_NOW", at)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped());
        if proof.is_some() {
            command.env("CAREERBREW_OWNER_PROOF", "stdin");
        }
        let mut child = command.spawn().unwrap();
        if let (Some(mut pipe), Some(line)) = (child.stdin.take(), proof) {
            std::io::Write::write_all(&mut pipe, line.as_bytes()).unwrap();
        }
        let done = child.wait_with_output().unwrap();
        let said = String::from_utf8_lossy(&done.stdout);
        assert_eq!(done.status.code(), Some(exit), "{at}: {said}");
        assert_eq!(
            said.contains("only you add tasks directly"),
            exit == 3,
            "{said}"
        );
    }
}

/// One Actions run over a fresh copy of `home`: the answer, and the files
/// that are there after it.
fn owner_action(home: &Home, name: &str, body: &str, native: bool) -> (String, Vec<String>) {
    use std::process::Command;
    restore(home);
    let mut cmd = if native {
        let mut cmd = Command::new(std::env::current_exe().unwrap());
        cmd.args(["--exact", "web_owner_actions_match_python", "--nocapture"]);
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
body = json.loads(sys.argv[2])
print(json.dumps(actions.run(sys.argv[1], body["values"], body.get("confirm", False))))
"#,
            name,
            body,
        ]);
        cmd
    };
    base(&mut cmd, home);
    let token_row = || {
        let mut files = Vec::new();
        walk(&home.data, &home.data, &mut files);
        files
            .into_iter()
            .find(|row| row.starts_with("day/web-token.json "))
            .unwrap()
    };
    let restored = token_row();
    cmd.env("CAREERBREW_NATIVE_BIN", BIN);
    if native {
        cmd.env("CAREERBREW_TEST_OWNER_ACTION", name)
            .env("CAREERBREW_TEST_OWNER_BODY", body);
    } else {
        cmd.env("CAREERBREW_NATIVE", "off");
    }
    let out = cmd.output().unwrap();
    assert!(out.status.success(), "{name}: {out:?}");
    let stdout = String::from_utf8(out.stdout).unwrap();
    let line = match stdout.split_once("WEB_RESULT=") {
        Some((_, rest)) => rest.lines().next().unwrap(),
        None => stdout.trim_end(),
    };
    let answer = match serde_json::from_str::<serde_json::Value>(line).unwrap() {
        serde_json::Value::Null => "null".to_owned(),
        answer => answer.to_string(),
    };
    // No action here may rotate, rewrite or empty the stored token.
    if native {
        assert_eq!(token_row(), restored, "{name}");
    }
    let mut files = Vec::new();
    walk(&home.data, &home.data, &mut files);
    files.sort();
    // The token is random, so its row is compared by name only.
    for row in &mut files {
        if row.starts_with("day/web-token.json ") {
            row.truncate("day/web-token.json".len());
        }
    }
    let answer = portable(answer, &home.aliases).replace(repo().to_str().unwrap(), "<repo>");
    (answer, files)
}

/// Public repositories can be checked on either machine role (#26).
/// Card statistics still require the personal role, including via Python.
#[test]
fn corporate_content_checks_keep_personal_cards_off_limits() {
    let home = prepare_recorded(scenario("corporate"));
    let (seen, _) = oracle::compare_live(&home, &["cards", "public-check"], true, "public cards");
    assert_eq!(seen.code, Some(0));
    assert!(seen.stdout.contains("public cards:"));
    for args in [
        &["cards", "stats"][..],
        &["cards", "explain-queue"],
        &["library", "show", "a1b2c3d4e5f6"],
        &["drill", "list"],
        &["drill", "next"],
    ] {
        let (refusal, served) = oracle::compare_live(&home, args, true, "corporate role");
        assert!(served, "{args:?}");
        assert_eq!(refusal.code, Some(2));
        assert!(refusal.stdout.contains("personal-only"));
    }
}

/// Negative controls: the comparison sees a real difference, and the
/// refusal rules fire. The corporate and personal homes print different
/// `machine show` lines; a flag `machine show` does not take prints the usage
/// error, and a key path `pathlib` would fold is refused, not served.
#[test]
fn the_parity_comparison_detects_a_planted_difference() {
    let personal = observe(
        &prepare_recorded(scenario("personal-labelled")),
        &["machine", "show"],
        &Side::Native,
    );
    let corporate = observe(
        &prepare_recorded(scenario("corporate")),
        &["machine", "show"],
        &Side::Python,
    );
    assert_ne!(personal, corporate);
    assert!(personal.stdout.starts_with("role: personal label: desk-1"));
    assert!(corporate.stdout.starts_with("role: corporate"));
    let empty = prepare_recorded(scenario("empty-home"));
    // The usage error goes to stderr, which `observe` does not keep.
    restore(&empty);
    let mut extra = std::process::Command::new(BIN);
    extra.args(["machine", "show", "--json"]);
    base(&mut extra, &empty);
    let extra = extra.output().unwrap();
    assert_eq!(extra.status.code(), Some(2));
    let usage = String::from_utf8_lossy(&extra.stderr);
    assert!(usage.contains("unrecognized arguments: --json"), "{usage}");
    let odd = prepare_recorded(scenario("odd-key-path"));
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
    let label = prepare_recorded(scenario("redacted-label"));
    for side in [Side::Python, Side::Native] {
        let shown = observe(&label, &["machine", "show"], &side);
        assert_eq!(shown.stdout, "role: personal label: [REDACTED]\n");
    }
    let plugin = prepare_recorded(scenario("redacted-plugin"));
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
    let profile = prepare_recorded(scenario("odd-profile"));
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

    // Python's leaf parsers say which words they assign to each destination.
    let printed = recorded(json!("repeatable options"), || {
        let h = oracle::prepare_setup(&Setup {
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
        json!(String::from_utf8(out.stdout).unwrap())
    });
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
    for line in printed.as_str().unwrap().lines() {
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
    let mut home = oracle::prepare_setup(&Setup {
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
    // Native words the usage error or leaves it to Python.
    assert!(matches!(native.code, Some(2 | 64)), "{args:?}");
    assert_eq!(native.files, before);
    let console = observe(&home, args, &Side::Console);
    assert_eq!(console.code, python.code);
    assert_eq!(console.files, python.files);
}

#[test]
fn separator_before_action_values_matches_python() {
    let mut home = oracle::prepare_setup(&Setup {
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
        if args == ["actions", "--", "day"] && !oracle::recording() {
            // Intentional difference (#27): the new `day start` confirm text.
            let case = oracle::replay_case(&home, args, "positional separator");
            let mut got = common::observe(&home, args, &Side::Native);
            // Intentional difference #3160: the native-only work brief is
            // outside the day prefix. It must already be absent before replay.
            assert!(!got.stdout.contains("careerbrew work brief"));
            assert!(!got.stdout.contains("careerbrew work start"));
            assert!(!got.stdout.contains("careerbrew work chat"));
            assert!(!got.stdout.contains("careerbrew board add"));
            assert!(!got.stdout.contains("careerbrew board next"));
            // Intentional difference #3166: the native day.start consent note.
            got.stdout = common::before_loaded_stamp(&recorded_repair_help(&got.stdout))
                // #1 intentional difference: the note names `day update --skip`.
                .replace("; a step left out on purpose takes --skip with the reason", "")
                // #170: the native command `day budget`.
                .replace(
                    "careerbrew day budget  - the monthly AI budget: save what the agent's usage tool reports (spent, limit, currency, time), or show it with the month-end projection\n",
                    "",
                )
                .replace("37 action(s);", "35 action(s);")
                .split_inclusive('\n')
                .filter(|line| !line.starts_with("careerbrew day question due  - "))
                .collect();
            oracle::compare(&case, &got, true, "positional separator");
            continue;
        }
        oracle::assert_same(&home, args, true, "positional separator");
    }
    let args = ["actions", "--", "--json"];
    assert_refused(&home, &args, "ambiguous separator");
    // The script's own `--help` comes after the separator.
    let script = ["ops", "run", "--", "scan", "--help"];
    // The pinned console script refuses to stream here, so Python and the
    // binary are compared directly.
    let want = recorded(json!([oracle::start(&home, &script)]), || {
        kept(&common::observe(&home, &script, &Side::Python))
    });
    let direct = common::observe(&home, &script, &Side::Native);
    assert_eq!(kept(&direct), want, "script words after a separator");
    // Python reads no flag after a separator, and a separator is no flag's
    // value: argparse's usage errors.
    for args in [
        &["machine", "set", "--label", "--", "personal"][..],
        &["work", "priority", "set", "--", "tools", "--rank", "1"],
    ] {
        let got = observe(&home, args, &Side::Native);
        assert_eq!(got.code, Some(2), "{got:?}");
        assert!(got.stdout.is_empty() && got.events.is_empty(), "{got:?}");
    }
}

#[test]
fn drill_progress_matches_the_saved_report_for_returning_learners() {
    const CARDS: (&str, &str) = (
        "tutor/cards.json",
        r#"{"beh-conflict-1":{"card_id":1,"state":2,"step":null,"stability":3.5,"difficulty":5.0,"due":"2026-11-20T09:00:00+00:00","last_review":"2026-11-19T09:00:00+00:00"}}"#,
    );
    const ANSWERS: (&str, &str) = (
        "tutor/attempts.jsonl",
        r#"{"item":"beh-conflict-1","at":"2026-11-18T09:00:00+00:00","score":0.4,"missed":["tradeoff","result","star"]}
{"item":"beh-conflict-1","at":"2026-11-19T09:00:00+00:00","score":0.8,"missed":["result"]}
"#,
    );
    const HISTORY: (&str, &str) = (
        "tutor/readiness.jsonl",
        r#"{"at":"2026-11-18T09:00:00+00:00","readiness":0.05}
{"at":"2026-11-19T09:00:00+00:00","readiness":0.12}
"#,
    );
    for setup in [
        Setup {
            id: "drill-progress-plain",
            cli: &[],
            files: &[(".plaintext", ""), CARDS, ANSWERS, HISTORY],
        },
        Setup {
            id: "drill-progress-sealed",
            cli: &[&["machine", "set", "personal"], &["data", "encrypt"]],
            files: &[CARDS, ANSWERS, HISTORY],
        },
    ] {
        let mut home = oracle::prepare_setup(&setup);
        with_env(&mut home, "CAREERBREW_NOW", "2026-11-20T09:00:00+00:00");
        let (seen, _) = oracle::compare_live(&home, &["drill", "progress"], true, setup.id);
        assert_eq!(seen.code, Some(0));
        assert!(seen.stdout.contains("over 2 attempt(s)"));
        let html = std::fs::read_to_string(home.data.join("out/progress.html")).unwrap();
        assert!(html.contains("2026-11-19 09:00"));
        assert!(html.contains("<b>1</b>due now"));
        let (_, most) = html.split_once("Most-missed rubric criteria").unwrap();
        assert!(most.find(">result<").unwrap() < most.find(">tradeoff<").unwrap());
        assert!(most.find(">tradeoff<").unwrap() < most.find(">star<").unwrap());
        if setup.id.ends_with("sealed") {
            assert!(std::fs::read(home.data.join(CARDS.0))
                .unwrap()
                .starts_with(careerbrew_vault::MAGIC));
        }
    }
    let bad = oracle::prepare_setup(&Setup {
        id: "drill-progress-malformed",
        cli: &[],
        files: &[
            (".plaintext", ""),
            CARDS,
            ANSWERS,
            ("tutor/readiness.jsonl", "{\"readiness\":1}\n"),
        ],
    });
    assert_refused_unwritten(&bad, &["drill", "progress"], "missing date");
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
fn drill_history_selects_a_review_then_a_weaker_topic() {
    const CARDS: (&str, &str) = (
        "tutor/cards.json",
        r#"{"beh-conflict-1":{"card_id":1,"state":2,"step":null,"stability":3.5,"difficulty":5.0,"due":"2026-11-20T09:00:00+00:00","last_review":"2026-11-17T09:00:00+00:00"}}"#,
    );
    const ROW: (&str, &str) = (
        "tutor/attempts.jsonl",
        "{\"item\":\"beh-conflict-1\",\"score\":1.0}\n",
    );
    // The behavioral lesson would sort ahead of arrays on ID alone.
    const GAP: (&str, &str) = ("tutor/gap-items.yaml", "items:\n- {id: aaa-gap, topic: behavioral, round: behavioral, rubric: behavioral, prompt: Explain}\n");
    let mut home = oracle::prepare_setup(&Setup {
        id: "drill-history",
        cli: &[],
        files: &[(".plaintext", ""), CARDS, ROW, GAP],
    });
    with_env(&mut home, "CAREERBREW_NOW", "2026-11-20T09:00:00+00:00");
    let next = &["drill", "next"];
    let json = &["drill", "next", "--json"];
    let (review, _) = oracle::compare_live(&home, next, true, "review at the due instant");
    assert!(review.stdout.starts_with("[review] beh-conflict-1 "));
    assert!(!review.stdout.contains("Lesson:"));
    let session = &["drill", "session"];
    let (preview, _) = oracle::compare_live(&home, session, true, "session due now");
    assert!(preview.stdout.starts_with("[review] beh-conflict-1 "));
    assert!(!preview.stdout.contains("Lesson:"));
    assert!(preview.stdout.contains("session done: 0 item(s)"));
    let (seen, _) = oracle::compare_live(&home, json, true, "review fields");
    let item: serde_json::Value = serde_json::from_str(&seen.stdout).unwrap();
    assert_eq!(item["mode"], "review");
    assert_eq!(item["id"], "beh-conflict-1");

    with_env(&mut home, "CAREERBREW_NOW", "2026-11-20T08:59:59+00:00");
    let (lesson, _) = oracle::compare_live(&home, next, true, "lesson before due");
    assert!(lesson.stdout.starts_with("[learn] arrays-two-pointers-1 "));
    assert!(lesson.stdout.contains("Lesson:"));
    let (preview, _) = oracle::compare_live(&home, session, true, "session before due");
    assert!(preview.stdout.starts_with("[learn] arrays-two-pointers-1 "));
    assert!(preview.stdout.contains("Lesson:"));
    let (seen, _) = oracle::compare_live(&home, json, true, "lesson fields");
    let item: serde_json::Value = serde_json::from_str(&seen.stdout).unwrap();
    assert_eq!(item["mode"], "learn");
    assert_eq!(item["topic"], "data structures");

    let mut ai = oracle::prepare_setup(&Setup {
        id: "drill-ai-review",
        cli: &[],
        files: &[
            (".plaintext", ""),
            CARDS,
            ROW,
            (
                "goals.yaml",
                "queue: [{id: g, kind: learn, title: Synthetic, topics: [ai engineering]}]\n",
            ),
        ],
    });
    with_env(&mut ai, "CAREERBREW_NOW", "2026-11-20T09:00:00+00:00");
    let (seen, _) = oracle::compare_live(&ai, json, true, "due review before AI");
    let item: serde_json::Value = serde_json::from_str(&seen.stdout).unwrap();
    assert_eq!(item["id"], "beh-conflict-1");
    assert_eq!(item["mode"], "review");

    with_env(&mut ai, "CAREERBREW_NOW", "2026-11-20T08:59:59+00:00");
    let (preview, _) = oracle::compare_live(&ai, session, true, "AI session in bank order");
    assert!(preview
        .stdout
        .starts_with("[learn] ai-sd-support-1-worked "));

    // Sessions use target topics only. The job strategy is for drill next.
    let staff = oracle::prepare_setup(&Setup {
        id: "staff-session",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "target_level: Staff-Engineer\n"),
            ("jobs/strategy.json", "broken"),
            ("tutor/gap-items.yaml", "items:\n- {id: aaa-staff, topic: staff behavioral, round: behavioral, rubric: behavioral, prompt: Explain}\n"),
        ],
    });
    let (preview, _) = oracle::compare_live(&staff, session, true, "staff session");
    assert!(preview.stdout.starts_with("[learn] aaa-staff "));

    let mut sealed = oracle::prepare_setup(&Setup {
        id: "sealed-drill-history",
        cli: &[&["machine", "set", "personal"], &["data", "encrypt"]],
        files: &[CARDS, ROW],
    });
    for name in [CARDS.0, ROW.0] {
        let bytes = std::fs::read(sealed.data.join(name)).unwrap();
        assert!(bytes.starts_with(careerbrew_vault::MAGIC), "{name}");
    }
    with_env(&mut sealed, "CAREERBREW_NOW", "2026-11-20T09:00:00+00:00");
    let (seen, _) = oracle::compare_live(&sealed, json, true, "sealed review");
    let item: serde_json::Value = serde_json::from_str(&seen.stdout).unwrap();
    assert_eq!(item["id"], "beh-conflict-1");
    assert_eq!(item["mode"], "review");

    let explicit = ["drill", "next", "--item", "beh-conflict-1", "--json"];
    let (seen, _) = oracle::compare_live(&sealed, &explicit, true, "learn a due item again");
    let item: serde_json::Value = serde_json::from_str(&seen.stdout).unwrap();
    assert_eq!(item["id"], "beh-conflict-1");
    assert_eq!(item["mode"], "learn");

    let (seen, _) = oracle::compare_live(
        &ai,
        &["drill", "next", "--item", "arrays-two-pointers-1"],
        true,
        "explicit item ahead of a due card and an AI goal",
    );
    assert!(seen.stdout.starts_with("[learn] arrays-two-pointers-1 "));
    assert!(seen.stdout.contains("Lesson:"));
    let broken = oracle::prepare_setup(&Setup {
        id: "missing-drill-score",
        cli: &[],
        files: &[
            (".plaintext", ""),
            CARDS,
            ("tutor/attempts.jsonl", "{\"item\":\"beh-conflict-1\"}\n"),
        ],
    });
    assert_refused_unwritten(&broken, next, "invalid attempt");
    assert_refused_unwritten(&broken, session, "invalid attempt in session");
    oracle::compare_live(
        &broken,
        &explicit,
        true,
        "explicit item ignores a broken attempt",
    );
}

#[test]
fn requesting_a_drill_skips_scheduling_and_leaves_history_alone() {
    let home = oracle::prepare_setup(&Setup {
        id: "explicit-drill",
        cli: &[],
        files: &[(".plaintext", ""), ("tutor/cards.json", "unreadable")],
    });
    let args = ["drill", "next", "--item", "beh-conflict-1"];
    let (lesson, _) = oracle::compare_live(&home, &args, true, "incomplete history");
    assert!(lesson.stdout.starts_with("[learn] beh-conflict-1 "));
    assert!(!home.data.join("jobs").exists());
    assert_eq!(
        std::fs::read(home.data.join("tutor/cards.json")).unwrap(),
        b"unreadable"
    );
    let (missing, _) = oracle::compare_live(
        &home,
        &["drill", "next", "--item", "no-such-drill"],
        true,
        "unknown item",
    );
    assert_eq!(missing.code, Some(1));
    assert_eq!(
        missing.stdout,
        "unknown item (see `careerbrew drill list`)\n"
    );
    assert_refused_unwritten(
        &home,
        &["drill", "next"],
        "automatic selection needs history",
    );
}

#[test]
fn attached_options_match_python_including_writes_and_errors() {
    let mut home = oracle::prepare_setup(&Setup {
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
        oracle::assert_same(&home, args, true, "attached value");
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
fn first_drill_grade_and_its_repeat_match_python() {
    compare_first_grade("clarify", false);
}

#[test]
fn a_perfect_first_grade_matches_python_within_the_scheduler_window() {
    compare_first_grade("clarify,approach,correct,complexity,test", true);
}

#[test]
fn weekly_drill_confirmations_are_recorded() {
    let mut home = oracle::prepare_setup(&Setup {
        id: "weekly-confirm",
        cli: &[],
        files: &[(".plaintext", ""), ("settings.yaml", "timezone: Etc/UTC\n")],
    });
    with_env(&mut home, "CAREERBREW_NOW", "2026-11-20T09:00:00+00:00");
    let attempts = || {
        let path = home.data.join("tutor/attempts.jsonl");
        if !path.exists() {
            return Vec::new();
        }
        std::fs::read_to_string(path)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
            .collect()
    };
    for item in [
        "sd-staff-feed-1-worked",
        "beh-staff-scope-1",
        "deep-dive-overview-1",
    ] {
        let before = attempts();
        let proposal = observe_current(
            &home,
            &[
                "drill",
                "speak",
                item,
                "--text",
                "requirements and tradeoffs",
            ],
            &Side::Native,
        );
        assert_eq!(proposal.code, Some(0), "{proposal:?}");
        assert_eq!(attempts(), before);
        let line = proposal
            .stdout
            .lines()
            .find_map(|s| s.trim().strip_prefix("careerbrew drill answer "))
            .unwrap();
        let words = careerbrew_voice::shlex::split(line).unwrap();
        assert_eq!(words[0], item);
        assert_eq!(words[1], "--met");
        let mut args = vec!["drill", "answer"];
        args.extend(words.iter().map(String::as_str));
        let confirmed = observe_current(&home, &args, &Side::Native);
        assert_eq!(confirmed.code, Some(0), "{confirmed:?}");
        let rows = attempts();
        assert_eq!(rows.len(), before.len() + 1);
        assert_eq!(rows[before.len()]["item"], item);
    }
}

fn compare_first_grade(met: &str, easy: bool) {
    use serde_json::Value;
    let mut home = oracle::prepare_setup(&Setup {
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
        let mut result = common::observe(&home, &args, &side);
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
    let start = oracle::start(&home, &args);
    let expected = recorded(json!([start, "first grade"]), || {
        let python = run(Side::Python);
        assert_eq!(run(Side::Console), python);
        json!(python)
    });
    assert_eq!(json!(run(Side::Native)), expected);
    // A repeat grade of the saved card matches Python too. Both start from the
    // same graded home.
    let live = home.home.parent().unwrap();
    let graded = live.with_file_name("graded");
    copy_tree(live, &graded);
    let repeat = |side| {
        std::fs::remove_dir_all(live).unwrap();
        copy_tree(&graded, live);
        let result = observe_current(&home, &args, &side);
        assert_eq!(result.code, Some(0), "{result:?}");
        let mut cards: Value = serde_json::from_str(&read("cards.json")).unwrap();
        // The first grade's ID is the clock of whichever side ran last.
        cards[item].as_object_mut().unwrap().remove("card_id");
        let mut rows = ["attempts.jsonl", "readiness.jsonl"].map(read);
        let mut stdout = result.stdout;
        if easy {
            // The scheduler fuzzes this interval too: check it, then mask it.
            let last: Value = serde_json::from_str(rows[0].lines().last().unwrap()).unwrap();
            assert_eq!(cards[item]["due"], last["due"]);
            let due = last["due"].as_str().unwrap().to_owned();
            let day = due.split_once('T').unwrap().0.to_owned();
            assert!(
                ("2026-11-28".."2026-12-20").contains(&day.as_str()),
                "{due}"
            );
            assert!(stdout.contains(&day), "{stdout}");
            stdout = stdout.replace(&day, "<day>");
            // The first grade's date is fuzzed too, so its row is masked apart.
            let (first, rest) = rows[0].split_once('\n').unwrap();
            let graded: Value = serde_json::from_str(first).unwrap();
            let first = first.replace(graded["due"].as_str().unwrap(), "<first due>");
            rows[0] = format!("{first}\n{}", rest.replace(&due, "<due>"));
            rows[1] = rows[1].replace(&due, "<due>");
            cards[item]["due"] = Value::from("<due>");
        }
        (stdout, result.events, cards, rows)
    };
    let want = recorded(json!([start, "repeat grade"]), || {
        json!(repeat(Side::Python))
    });
    assert_eq!(json!(repeat(Side::Native)), want);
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
            // The test mark (#1577) can be newer than the snapshot.
            let count = |folder: &std::path::Path| {
                fs::read_dir(folder)
                    .unwrap()
                    .filter(|entry| {
                        let name = entry.as_ref().unwrap().file_name();
                        !name.to_string_lossy().ends_with(".careerbrew-test-owner")
                    })
                    .count()
            };
            assert_eq!(count(before), count(after), "{after:?}");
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
        let mut home = prepare_own(
            &Setup {
                id: "grade-refusal",
                cli: &[],
                files: &[(".plaintext", ""), ("settings.yaml", "timezone: Etc/UTC\n")],
            },
            |h| {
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
        // The hand-over count (#1682) goes to the state folder, not to the home.
        let state = tempfile::tempdir().unwrap();
        with_env(&mut home, "XDG_STATE_HOME", state.path().to_str().unwrap());
        home.unrecorded.push("XDG_STATE_HOME");
        let live = home.home.parent().unwrap();
        let result = observe_current(
            &home,
            &["drill", "answer", "arrays-two-pointers-1"],
            &Side::Native,
        );
        if result.code == Some(64) {
            assert!(result.stdout.is_empty(), "{case:?}");
            unchanged(&live.with_file_name("snap"), live);
            continue;
        }
        // A served grade must match Python. A new card's ID is the clock.
        let graded = |side| {
            let args = ["drill", "answer", "arrays-two-pointers-1"];
            let mut result = common::observe(&home, &args, &side);
            let read = |name: &str| fs::read_to_string(home.data.join("tutor").join(name));
            let mut cards: Option<serde_json::Value> = read("cards.json")
                .ok()
                .and_then(|text| serde_json::from_str(&text).ok());
            if let Some(card) = cards
                .as_mut()
                .and_then(|cards| cards["arrays-two-pointers-1"].as_object_mut())
            {
                card.remove("card_id");
            }
            let rows = ["attempts.jsonl", "readiness.jsonl"].map(|name| read(name).ok());
            result.files.clear();
            (result.code, result.stdout, result.events, cards, rows)
        };
        // The case's files can be outside the data folder, so it is an input.
        let start = oracle::start(&home, &["drill", "answer"]);
        let want = recorded(json!([start, format!("{case:?}")]), || {
            json!(graded(Side::Python))
        });
        assert_eq!(json!(graded(Side::Native)), want, "{case:?}");
    }
}

#[test]
fn linked_settings_do_not_provision_a_key_or_block_a_dated_count() {
    use std::{fs, os::unix::fs::symlink, path::Path};
    let mut h = prepare_own(
        &Setup {
            id: "linked-settings-only",
            cli: &[],
            files: &[("day/2026-11-20.jsonl", "{\"kind\":\"pr\"}\n")],
        },
        |h| {
            let key = h._dir.path().join("original.key");
            let settings = h._dir.path().join("settings.yaml");
            let old = careerbrew_vault::synthetic::key_for_data(&h.data, &key, true).unwrap();
            fs::write(
                &settings,
                careerbrew_vault::seal(&old, b"timezone: Etc/UTC\n").unwrap(),
            )
            .unwrap();
            symlink(&settings, h.data.join("settings.yaml")).unwrap();
        },
    );
    let settings = h._dir.path().join("settings.yaml");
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
        let h = oracle::prepare_setup(&Setup {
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
        let mut encrypt = std::process::Command::new(BIN);
        base(&mut encrypt, &h);
        let run = encrypt.args(["data", "encrypt"]).output().unwrap();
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

#[test]
fn day_log_keeps_unread_project_notes_out_of_blockers() {
    let mut home = oracle::prepare_setup(&Setup {
        id: "log-unread-memory",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            (
                "work/tasks.yaml",
                r#"tasks:
- {id: t001, title: Ship the export, due: "2026-10-14", impact: 4, urgency: 4, estimate_h: 1, competencies: [impact]}
- {id: t002, title: Write the queue doc, due: "2026-10-19", impact: 3, urgency: 3, estimate_h: 1, competencies: [design]}
"#,
            ),
            (
                "work/projects.yaml",
                r#"projects:
  billing:
    sources: [{kind: memory, ref: notes/billing.md}]
  alpha:
    sources: [{kind: memory, ref: notes/alpha.md}]
"#,
            ),
        ],
    });
    native_checkout(&mut home);
    with_env(&mut home, "CAREERBREW_NOW", "2026-10-16T16:00:00");
    let (answer, _) = oracle::compare_live(&home, &["day", "log"], true, "unread memory on Friday");
    assert_eq!(answer.code, Some(0));
}

#[test]
fn day_log_lists_every_kind_of_unread_source_as_python_does() {
    let mut home = oracle::prepare_setup(&Setup {
        id: "log-local-doc",
        // Written here: `work project add` saves a random id and the time.
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            (
                "work/projects.yaml",
                "projects:\n  alpha:\n    sources:\n    - {kind: doc, ref: notes/spec.md}\n",
            ),
        ],
    });
    native_checkout(&mut home);
    with_env(&mut home, "CAREERBREW_NOW", "2026-10-16T16:00:00");
    let (answer, _) = oracle::compare_live(&home, &["day", "log"], true, "local doc source");
    assert_eq!(answer.code, Some(0));

    let mut home = oracle::prepare_setup(&Setup {
        id: "log-remote-sources",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            (
                "work/projects.yaml",
                r#"projects:
  alpha:
    sources:
    - {kind: memory, ref: "https://example.com/notes"}
    - {kind: url, ref: "https://example.com/a", checked_at: "2026-10-01T00:00:00Z"}
    - {kind: slack, ref: C1}
"#,
            ),
        ],
    });
    native_checkout(&mut home);
    with_env(&mut home, "CAREERBREW_NOW", "2026-10-16T16:00:00");
    let (answer, _) = oracle::compare_live(&home, &["day", "log"], true, "remote sources");
    assert_eq!(answer.code, Some(0));
}

#[test]
fn day_log_saves_stale_notes_in_the_same_order_as_python() {
    let mut home = oracle::prepare_setup(&Setup {
        id: "log-checked-notes",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            (
                "work/projects.yaml",
                r#"projects:
  beta:
    stale_after_days: 2
    sources:
    - {kind: memory, ref: exact.md, checked_at: "2026-10-14T12:00:00-04:00"}
    - {kind: memory, ref: almost.md, checked_at: "2026-10-14T11:59:59-04:00"}
    - {kind: memory, ref: tie.md, checked_at: "2026-10-08T16:00:00Z"}
  alpha:
    sources:
    - {kind: memory, ref: older.md, checked_at: "2026-10-08T15:59:00Z"}
    - {kind: memory, ref: oldest.md, checked_at: "2026-10-07T04:00:00Z"}
    - {kind: memory, ref: never.md}
"#,
            ),
        ],
    });
    native_checkout(&mut home);
    with_env(&mut home, "CAREERBREW_NOW", "2026-10-16T16:00:00");
    let (answer, _) = oracle::compare_live(&home, &["day", "log"], true, "checked notes on Friday");
    assert_eq!(answer.code, Some(0));
}

#[test]
fn privacy_scan_compares_the_index_and_working_tree_of_an_explicit_checkout() {
    use std::{fs, process::Command};
    let mut home = oracle::prepare_setup(&Setup {
        id: "scan-checkout",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("sensitive-terms.txt", "SyntheticCanaryTerm\n"),
        ],
    });
    let repo = home._dir.path().join("sample repo");
    let name = repo.to_str().unwrap();
    let scan = ["privacy", "scan", "--repo", name];
    let staged = ["privacy", "scan", "--repo", name, "--staged"];
    let compare = |home: &Home, args: &[&str], status: i32, label: &str| {
        let (result, _) = oracle::compare_live(home, args, true, label);
        assert_eq!(result.code, Some(status), "{label}");
        assert!(!result.stdout.contains("SyntheticCanaryTerm"));
        result.stdout
    };
    assert!(compare(&home, &scan, 1, "missing checkout").contains("scan-incomplete"));
    fs::create_dir(&repo).unwrap();
    let git = |args: &[&str]| {
        let status = Command::new("git")
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .current_dir(&repo)
            .args(args)
            .status()
            .unwrap();
        assert!(status.success());
    };
    git(&["init", "-q", "--template="]);
    let file = repo.join("example.txt");
    fs::write(&file, "Example document.\n").unwrap();
    oracle::sign_files(&mut home, &["sample repo/example.txt"]);
    git(&["add", "--", "example.txt"]);
    assert_eq!(
        compare(&home, &scan, 0, "clean"),
        "privacy scan: 1 file(s), 0 finding(s)\n"
    );
    fs::write(&file, "Introduction\nSyntheticCanaryTerm\n").unwrap();
    oracle::sign_files(&mut home, &["sample repo/example.txt"]);
    assert!(compare(&home, &scan, 1, "working copy").contains("example.txt:2:"));
    assert!(compare(&home, &staged, 0, "index still clean").contains("0 finding(s)"));
    git(&["add", "--", "example.txt"]);
    fs::write(&file, "Example document.\n").unwrap();
    oracle::sign_files(&mut home, &["sample repo/example.txt"]);
    assert!(compare(&home, &staged, 1, "index only").contains("example.txt:2:"));
    assert!(
        compare(&home, &scan, 1, "staged finding survives working edit").contains("example.txt:2:")
    );
    // A test run has no controlling terminal, so the reveal stops.
    compare(
        &home,
        &["privacy", "scan", "--repo", name, "--show"],
        2,
        "reveal needs a terminal",
    );
}

#[test]
fn privacy_scan_only_refuses_a_refresh_of_the_index_it_reads() {
    use std::{fs, os::unix::fs::PermissionsExt, process::Command};

    let home = oracle::prepare_setup(&Setup {
        id: "scan-index-refresh",
        cli: &[],
        files: &[(".plaintext", "")],
    });
    let scratch = tempfile::tempdir().unwrap();
    for name in ["selected", "other"] {
        let repo = scratch.path().join(name);
        fs::create_dir(&repo).unwrap();
        fs::write(repo.join("clean.txt"), "Example document.\n").unwrap();
        for args in [
            &["init", "-q", "--template="][..],
            &["add", "--", "clean.txt"],
        ] {
            let mut git = Command::new("/usr/bin/git");
            base(&mut git, &home);
            assert!(git
                .current_dir(&repo)
                .args(args)
                .status()
                .unwrap()
                .success());
        }
    }

    let wrapper = scratch.path().join("git");
    fs::write(
        &wrapper,
        r#"#!/bin/sh
set -eu
if [ "${3-}" = diff ] && [ "${4-}" = --cached ] && [ ! -e "$REFRESH_MARKER" ]; then
    /usr/bin/git -C "$REFRESH_REPO" update-index --force-write-index
    : > "$REFRESH_MARKER"
fi
exec /usr/bin/git "$@"
"#,
    )
    .unwrap();
    fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o700)).unwrap();
    let path = format!("{}:{}", scratch.path().display(), home.path);
    for (target, status) in [("other", 0), ("selected", 1)] {
        let marker = scratch.path().join(format!("refreshed-{target}"));
        let mut scan = Command::new(BIN);
        base(&mut scan, &home);
        let output = scan
            .args(["privacy", "scan", "--repo"])
            .arg(scratch.path().join("selected"))
            .env("PATH", &path)
            .env("REFRESH_REPO", scratch.path().join(target))
            .env("REFRESH_MARKER", &marker)
            .output()
            .unwrap();
        assert!(marker.is_file(), "the {target} index was not refreshed");
        assert_eq!(output.status.code(), Some(status), "{target}: {output:?}");
        let stdout = String::from_utf8(output.stdout).unwrap();
        assert_eq!(stdout.contains("scan-incomplete"), status == 1, "{stdout}");
    }
}

#[test]
fn staged_privacy_scan_reads_an_alternate_index_even_without_working_files() {
    use std::{fs, os::unix::fs::symlink, process::Command};

    let home = oracle::prepare_setup(&Setup {
        id: "scan-alternate-index",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("sensitive-terms.txt", "SyntheticCanaryTerm\n"),
        ],
    });
    let scratch = tempfile::tempdir().unwrap();
    let repo = scratch.path().join("repo");
    let index = scratch.path().join("alternate-index");
    fs::create_dir(&repo).unwrap();
    let git = |args: &[&str]| {
        let mut git = Command::new("/usr/bin/git");
        base(&mut git, &home);
        let status = git
            .current_dir(&repo)
            .env("GIT_INDEX_FILE", &index)
            .args(args)
            .status()
            .unwrap();
        assert!(status.success(), "{args:?}");
    };
    git(&["init", "-q", "--template="]);
    let unusual = "-odd\nname.txt";
    fs::write(repo.join(unusual), "SyntheticCanaryTerm\n").unwrap();
    fs::create_dir(repo.join("private")).unwrap();
    fs::write(repo.join("private/record.txt"), "synthetic text\n").unwrap();
    symlink("SyntheticCanaryTerm", repo.join("linked-draft")).unwrap();
    git(&["add", "--", unusual, "private/record.txt", "linked-draft"]);
    fs::remove_file(repo.join(unusual)).unwrap();
    fs::remove_file(repo.join("linked-draft")).unwrap();

    let mut scan = Command::new(BIN);
    base(&mut scan, &home);
    let output = scan
        .args(["privacy", "scan", "--staged", "--repo"])
        .arg(&repo)
        .env("GIT_INDEX_FILE", &index)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stdout = String::from_utf8(output.stdout).unwrap();
    for marker in [
        "linked-draft",
        "name.txt",
        "private/record.txt",
        "3 finding(s)",
    ] {
        assert!(stdout.contains(marker), "missing {marker}: {stdout}");
    }
    assert!(!stdout.contains("SyntheticCanaryTerm"), "{stdout}");
}
