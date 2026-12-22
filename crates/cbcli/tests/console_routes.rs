//! Console routing across the live Python entry points and the Rust registry.
//! Each case owns its home, route file, event log and child process records.
mod common;
use careerbrew_cli::{command_name, registry::Registry};
use common::{base, prepare_setup, repo, routes, Home, Setup};
use serde_json::Value;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::process::{Command, Output};

const ACTIONS: &[&str] = &["actions", "--json"];
// The probe maps Python's None to a distinct status. It never runs a fallback.
const SKIPPED: i32 = 77;
const ROUTE: &str = "rc = console._native_route(sys.argv[1:]); sys.exit(77 if rc is None else rc)";
const STUB: &str = r#"#!/bin/sh
printf '%s\n' "$@" >> "$HOME/argv"
printf '%s\n' "$CAREERBREW_NATIVE_REPO" "$CAREERBREW_NATIVE_STDOUT_TTY" > "$HOME/context"
echo "native out"
echo "fake stderr" >&2
[ -z "$FAKE_SIGNAL" ] || kill -"$FAKE_SIGNAL" $$
exit "${FAKE_RC:-0}"
"#;

struct Case(Home);

impl Case {
    fn new(routes: &str) -> Self {
        let home = prepare_setup(&Setup {
            id: "routes",
            cli: &[],
            files: &[],
        });
        fs::write(home.home.join("routes"), format!("# header\n{routes}")).unwrap();
        let binary = home.home.join("native");
        fs::write(&binary, STUB).unwrap();
        fs::set_permissions(binary, fs::Permissions::from_mode(0o755)).unwrap();
        Self(home)
    }

    fn python(&self) -> Command {
        let mut cmd = Command::new(repo().join(".venv/bin/python"));
        base(&mut cmd, &self.0);
        cmd.env_remove("COLUMNS")
            .env("CAREERBREW_NATIVE_BIN", self.0.home.join("native"));
        cmd
    }

    fn probe(&self, code: &str, argv: &[&str]) -> Command {
        let mut cmd = self.python();
        cmd.env_remove("CAREERBREW_NATIVE_BIN")
            .arg("-c")
            .arg(format!(
                r#"
import os, sys
from pathlib import Path
from careerbrew import console
console.NATIVE_ROUTES = Path.home() / "routes"
console.NATIVE_BIN = Path.home() / "native"
sys.argv[0] = "careerbrew"
{code}
"#
            ))
            .args(argv);
        cmd
    }

    fn ran(&self, argv: &[&str]) {
        let path = self.0.home.join("argv");
        if argv.is_empty() {
            assert!(!path.exists(), "unexpected native attempt");
        } else {
            assert_eq!(
                fs::read_to_string(path)
                    .unwrap()
                    .lines()
                    .collect::<Vec<_>>(),
                argv
            );
        }
    }

    fn events(&self) -> Vec<Value> {
        let path = self.0.data.join("logs/events.jsonl");
        if !path.exists() {
            return Vec::new();
        }
        let log = fs::read_to_string(path).unwrap();
        assert!(!log.contains(self.0._dir.path().to_str().unwrap()));
        log.lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }
}

fn run(cmd: &mut Command, code: i32) -> Output {
    let out = cmd.output().unwrap();
    assert_eq!(
        out.status.code(),
        Some(code),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    out
}

#[test]
fn every_command_matches_the_console_route_table() {
    let case = Case::new("");
    let out = run(
        case.python().args([
            "-c",
            r#"
import json
from careerbrew import console
routes = console._native_routes()
print(json.dumps([str(console.NATIVE_ROUTES), routes,
                  [console._native_action(name.split('.'), routes) for name in routes]]))
"#,
        ]),
        0,
    );
    let actual: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        actual[0],
        repo().join("config/native-routes.txt").to_str().unwrap()
    );
    let routes = routes();
    assert!(routes.len() >= 281);
    assert_eq!(actual[1].as_object().unwrap().len(), routes.len());
    for name in [
        "actions",
        "machine.show",
        "plugin.list",
        "plugin.verify",
        "connectors.list",
        "data.status",
        "backup.verify",
    ] {
        assert_eq!(actual[1][name], "native", "{name}");
    }
    let registry = Registry::load().unwrap();
    let cli_names: Vec<_> = registry
        .rows
        .iter()
        .filter(|row| row.get("route").is_none())
        .map(|row| row.get("name").unwrap().as_str().unwrap())
        .collect();
    assert_eq!(cli_names.len(), routes.len());
    for (i, (name, route)) in routes.iter().enumerate() {
        assert!(matches!(route.as_str(), "native" | "python"));
        assert_eq!(actual[1][name], *route);
        assert_eq!(actual[2][i], *name);
        assert_eq!(cli_names[i], name);
        // The catalog has a separate parser and no command event key.
        if route == "native" && name != "actions" {
            let args = name.split('.').map(str::to_owned).collect::<Vec<_>>();
            assert_eq!(command_name(&args), Some(name.as_str()));
        }
    }
}

#[test]
fn longest_name_and_the_full_argv_reach_the_child() {
    for (routes, argv) in [
        (
            "work.priority.set native\nwork.priority python",
            &["work", "priority", "set", "demo", "--rank", "1"][..],
        ),
        ("config.show native", &["config", "show"]),
        ("actions native", ACTIONS),
    ] {
        let case = Case::new(routes);
        let out = run(case.probe(ROUTE, argv).env("FAKE_RC", "3"), 3);
        case.ran(argv);
        assert_eq!(out.stdout, b"native out\n");
        assert_eq!(out.stderr, b"fake stderr\n");
    }
}

#[test]
fn the_console_passes_its_checkout_and_actual_terminal_state() {
    for (tty, want, spoof) in [("True", "1", "0"), ("False", "0", "1")] {
        let case = Case::new("actions native");
        let code = format!("sys.stdout.isatty = lambda: {tty}\n{ROUTE}");
        run(
            case.probe(&code, ACTIONS)
                .env("CAREERBREW_NATIVE_STDOUT_TTY", spoof),
            0,
        );
        let context = fs::read_to_string(case.0.home.join("context")).unwrap();
        assert_eq!(context, format!("{}\n{want}\n", repo().display()));
    }
}

#[test]
fn rollback_overrides_and_missing_routes() {
    for (route, key, value) in [
        ("actions python", "", ""),
        ("actions native", "CAREERBREW_NATIVE", "off"),
        ("actions native", "CAREERBREW_ROUTE_ACTIONS", "python"),
        ("actions python", "CAREERBREW_ROUTE_ACTIONS", "yes"),
        ("", "", ""),
    ] {
        let case = Case::new(route);
        if route.is_empty() {
            fs::remove_file(case.0.home.join("routes")).unwrap();
        }
        let mut cmd = case.probe(ROUTE, ACTIONS);
        if !key.is_empty() {
            cmd.env(key, value);
        }
        run(&mut cmd, SKIPPED);
        case.ran(&[]);
        assert!(case.events().is_empty());
    }
    let case = Case::new("config.show python");
    let argv = &["config", "show"];
    run(
        case.probe(ROUTE, argv)
            .env("CAREERBREW_ROUTE_CONFIG_SHOW", "native"),
        0,
    );
    case.ran(argv);
}

#[test]
fn root_arguments_and_unknown_names_skip_the_child() {
    let case = Case::new("actions native");
    for argv in [
        &["--version"][..],
        &["-h"],
        &["--bogus", "actions"],
        &[],
        &["--no-watch"],
        &["--no-web", "actions"],
        &["nosuch"],
    ] {
        run(&mut case.probe(ROUTE, argv), SKIPPED);
    }
    case.ran(&[]);
}

#[test]
fn only_pinned_help_width_routes() {
    let case = Case::new("actions native");
    run(&mut case.probe(ROUTE, &["actions", "--help"]), SKIPPED);
    let argv = &["actions", "-h"];
    run(case.probe(ROUTE, argv).env("COLUMNS", "120"), SKIPPED);
    case.ran(&[]);
    run(case.probe(ROUTE, argv).env("COLUMNS", "80"), 0);
    case.ran(argv);
}

#[test]
fn launch_failures_and_refusals_emit_one_content_free_event_and_no_output() {
    for failure in ["missing", "permissions", "interpreter", "refusal"] {
        let case = Case::new("actions native");
        let binary = case.0.home.join("native");
        let mut cmd = case.probe(ROUTE, ACTIONS);
        match failure {
            "missing" => {
                cmd.env("CAREERBREW_NATIVE_BIN", case.0.home.join("gone"));
            }
            "permissions" => {
                fs::set_permissions(binary, fs::Permissions::from_mode(0o644)).unwrap()
            }
            "interpreter" => fs::write(binary, "#!/nonexistent/interpreter\n").unwrap(),
            _ => {
                cmd.env("FAKE_RC", "64");
            }
        }
        let out = run(&mut cmd, SKIPPED);
        assert!(out.stdout.is_empty() && out.stderr.is_empty());
        let refused = failure == "refusal";
        case.ran(if refused { ACTIONS } else { &[] });
        let events = case.events();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0]["command"], "actions");
        assert_eq!(
            events[0]["reason"],
            if refused { "legacy" } else { "binary" }
        );
        assert!(!events[0].to_string().contains("fake stderr"));
        assert_eq!(
            events[0]["event"],
            if refused {
                "cli.native_unsupported"
            } else {
                "cli.native_fallback"
            }
        );
    }
}

#[test]
fn explicit_argv_and_web_calls_skip_the_route_but_cli_main_uses_it() {
    let case = Case::new("actions native");
    for code in [
        "from careerbrew import cli; sys.exit(cli.main(sys.argv[1:]))",
        "from careerbrew import actions; sys.exit(actions.run('actions', {})['exit'])",
    ] {
        run(&mut case.probe(code, ACTIONS), 0);
        case.ran(&[]);
    }
    run(
        &mut case.probe("from careerbrew import cli; sys.exit(cli.main())", ACTIONS),
        0,
    );
    case.ran(ACTIONS);
}

#[test]
fn the_console_imports_the_cli_only_after_a_single_refusal() {
    for rc in ["0", "64"] {
        let case = Case::new("actions native");
        let code = r#"
rc = console.main()
print("imported", "careerbrew.cli" in sys.modules, file=sys.stderr)
sys.exit(rc)
"#;
        let out = run(case.probe(code, ACTIONS).env("FAKE_RC", rc), 0);
        case.ran(ACTIONS);
        let refusals = case
            .events()
            .iter()
            .filter(|event| event["event"] == "cli.native_unsupported")
            .count();
        if rc == "0" {
            assert_eq!(refusals, 0);
            assert_eq!(out.stderr, b"fake stderr\nimported False\n");
            assert_eq!(out.stdout, b"native out\n");
        } else {
            assert_eq!(refusals, 1);
            assert_eq!(out.stderr, b"imported True\n");
            let rows: Vec<Value> = serde_json::from_slice(&out.stdout).unwrap();
            assert!(!rows.is_empty());
        }
    }
}

#[test]
fn both_module_entry_points_run_and_a_served_action_avoids_the_cli_import() {
    let case = Case::new("");
    let out = run(
        case.python()
            .args(["-X", "importtime", "-m", "careerbrew"])
            .args(ACTIONS),
        0,
    );
    case.ran(ACTIONS);
    assert_eq!(out.stdout, b"native out\n");
    let imports = String::from_utf8(out.stderr).unwrap();
    assert!(imports.contains("careerbrew.console") && !imports.contains("careerbrew.cli"));
    let out = run(case.python().args(["-m", "careerbrew.cli", "--help"]), 0);
    assert!(!String::from_utf8(out.stderr).unwrap().contains("NameError"));
}

#[test]
fn signal_exit_and_interrupted_wait_use_shell_status_codes() {
    let case = Case::new("actions native");
    run(case.probe(ROUTE, ACTIONS).env("FAKE_SIGNAL", "9"), 137);
    let code = format!("from unittest.mock import patch\nwith patch('subprocess.run', side_effect=KeyboardInterrupt):\n    {ROUTE}");
    let out = run(&mut case.probe(&code, ACTIONS), 130);
    assert!(out.stderr.is_empty());
}

#[test]
fn only_a_supported_server_argv_replaces_the_original_process() {
    let case = Case::new("serve native");
    fs::write(
        case.0.home.join("native"),
        "#!/bin/sh\necho \"$$\" \"$CAREERBREW_NATIVE_HANDOFF\" \"$@\"\n",
    )
    .unwrap();
    let code = format!("print(os.getpid(), flush=True)\n{ROUTE}");
    for argv in [
        &["serve", "--port=8999"][..],
        &["serve", "--port", "x"],
        &["serve", "--port", "1", "--extra"],
    ] {
        let out = run(&mut case.probe(&code, argv), SKIPPED);
        assert_eq!(String::from_utf8(out.stdout).unwrap().lines().count(), 1);
    }
    let out = run(&mut case.probe(&code, &["serve", "--port", "8999"]), 0);
    let text = String::from_utf8(out.stdout).unwrap();
    let (pid, child) = text.split_once('\n').unwrap();
    assert_eq!(child, format!("{pid} 1 serve --port 8999\n"));
}

#[test]
fn native_refusals_carry_only_a_fixed_reason_to_the_local_table() {
    let case = Case::new("actions native\nconnect native\nmetrics.field native");
    let probe = |args: &[&str]| {
        let mut cmd = case.probe(ROUTE, args);
        cmd.env("CAREERBREW_NATIVE_BIN", common::BIN);
        cmd
    };
    let refused = ["actions", "--json=secret_argument"];
    for _ in 0..2 {
        let out = run(&mut probe(&refused), SKIPPED);
        assert!(out.stdout.is_empty() && out.stderr.is_empty());
    }
    run(
        &mut probe(&["connect", "outlook", "--client-id", "synthetic"]),
        SKIPPED,
    );
    run(probe(&refused).env("CAREERBREW_EVENTS", "off"), SKIPPED);
    run(&mut probe(ACTIONS), 0);
    let rows = case.events();
    let handovers: Vec<_> = rows
        .iter()
        .filter(|row| row["event"] == "cli.native_unsupported")
        .collect();
    assert_eq!(handovers.len(), 3);
    assert_eq!(handovers[0]["reason"], "arguments");
    assert_eq!(handovers[2]["reason"], "handler");
    assert!(!serde_json::to_string(&rows)
        .unwrap()
        .contains("secret_argument"));
    let out = run(&mut probe(&["metrics", "field", "--handovers"]), 0);
    let text = String::from_utf8(out.stdout).unwrap();
    assert_eq!(
        text.matches("actions arguments 2\nconnect handler 1\n")
            .count(),
        2
    );
    assert_eq!(case.events(), rows);
}

// A projects file makes Rust exec Python for checkup. The replacement
// interpreter enters the real console again but stops at the CLI boundary.
// Only Rust can set the delegation marker in this path.
fn delegated_checkup(case: &Case) {
    let home = &case.0;
    fs::create_dir_all(home.data.join("work")).unwrap();
    fs::write(home.data.join("work/projects.yaml"), "projects: {}\n").unwrap();
    let interpreter = home.home.join("interpreter");
    fs::write(
        &interpreter,
        r#"#!/bin/sh
[ "$1" = -m ] && [ "$2" = careerbrew ] || exit 11
shift 2
exec "$INTERPRETER" -c "$AT_ENTRY" "$@"
"#,
    )
    .unwrap();
    fs::set_permissions(&interpreter, fs::Permissions::from_mode(0o755)).unwrap();
    let out = run(
        case.probe(
            "sys.executable = str(Path.home() / 'interpreter'); sys.exit(console.main())",
            &["checkup", "--offline"],
        )
        .env("CAREERBREW_NATIVE_BIN", common::BIN)
        .env("INTERPRETER", repo().join(".venv/bin/python"))
        .env("AT_ENTRY", PYTHON_ENTRY),
        0,
    );
    assert_eq!(out.stdout, b"python checkup --offline\n");
    assert!(out.stderr.is_empty());
}

// The command itself must not need to write the log in the failure test.
const PYTHON_ENTRY: &str = r#"
from careerbrew import cli, console
cli.main = lambda args: print("python", *args)
raise SystemExit(console.main())
"#;

#[test]
fn a_failed_handover_log_cannot_suppress_python() {
    let case = Case::new("actions native\ncheckup native");
    let path = case.0.data.join("logs/events.jsonl");
    fs::create_dir_all(&path).unwrap();
    delegated_checkup(&case);
    for args in [ACTIONS, &["checkup", "--offline"]] {
        let out = run(case.probe(PYTHON_ENTRY, args).env("FAKE_RC", "64"), 0);
        assert!(out
            .stdout
            .ends_with(format!("python {}\n", args.join(" ")).as_bytes()));
    }
    let out = run(
        case.probe(PYTHON_ENTRY, ACTIONS)
            .env("CAREERBREW_NATIVE_BIN", case.0.home.join("missing")),
        0,
    );
    assert_eq!(out.stdout, b"python actions --json\n");
    assert!(path.is_dir());
}

#[test]
fn streamed_refusals_and_delegated_runs_are_counted_once() {
    let case = Case::new("checkup native");
    let args = ["checkup", "--offline"];
    fs::write(case.0.home.join("native"), "#!/bin/sh\nexit 64\n").unwrap();
    run(&mut case.probe(ROUTE, &args), SKIPPED);
    delegated_checkup(&case);
    run(
        case.probe(ROUTE, &args)
            .env("CAREERBREW_NATIVE", "off")
            .env("CAREERBREW_PYTHON_HANDOFF", "private_word"),
        SKIPPED,
    );
    let rows = case.events();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["reason"], "stream");
    assert_eq!(rows[1]["reason"], "delegate");
    assert!(rows.iter().all(|r| r["command"] == "checkup"));
}
