//! `careerbrew-native`: see the crate docs in `lib.rs`.
use careerbrew_cli::{events, handovers, Env, Invocation};
use std::io::{IsTerminal, Read, Write};

fn report_refusal(command: &str, message: &str) {
    // The console shares our streams and runs the command after a hand-over.
    if std::env::var_os("CAREERBREW_NATIVE_HANDOFF").is_none() {
        let _ = std::io::stderr().write_all(message.as_bytes());
        if std::env::var("CAREERBREW_FROM_LAUNCHER").as_deref() == Ok("1") {
            eprintln!("To switch back, run scripts/install-launcher.sh --python");
        }
    }
    handovers::record(command, true);
}

fn main() {
    let started = std::time::Instant::now();
    // Before anything reads a switch or starts a thread (#1577).
    careerbrew_cli::routed::drop_unmarked_switches();
    // Before an update can replace the file.
    careerbrew_vault::checkout::exe();
    if std::env::args_os().len() == 1 && careerbrew_cli::steps::work_visit::background() {
        return;
    }
    careerbrew_cli::routed::fold_dot_steps();
    let args: Vec<String> = match std::env::args_os()
        .skip(1)
        .map(|a| a.into_string())
        .collect()
    {
        Ok(args) => args,
        Err(_) => {
            report_refusal(
                "other",
                &format!(
                    "{}native: unsupported argv\n",
                    careerbrew_web::refusal::lines("argv", "argv", None)
                ),
            );
            std::process::exit(careerbrew_cli::UNSUPPORTED);
        }
    };
    if args
        .first()
        .is_some_and(|command| command == "checkup-runs")
    {
        std::process::exit(careerbrew_cli::checkup_runs::execute(&args[1..]));
    }
    if args
        .first()
        .is_some_and(|command| command == "status-sheet")
    {
        std::process::exit(careerbrew_live::status_sheet::execute(&args[1..]));
    }
    let get = |key: &str| std::env::var(key).ok();
    let env = Env {
        columns: get("COLUMNS"),
        stdout_is_terminal: std::io::stdout().is_terminal(),
        caps: events::Caps::from_env(get),
    };
    let line = Invocation::parse(args, &env);
    if let Some((name, rest)) = line.hidden() {
        internal(name, rest, &env);
    }
    let command = line.command();
    let daily = !matches!(line.group(), Some("telemetry" | "backup"));
    let count = line.count_call();
    careerbrew_cli::routed::export_home(command, &env.caps);
    careerbrew_cli::steps::claim_owner_ui();
    let outcome = line.run(&env);
    let mut stdout = std::io::stdout().lock();
    if stdout
        .write_all(outcome.stdout.as_bytes())
        .and_then(|()| stdout.flush())
        .is_err()
    {
        std::process::exit(1);
    }
    drop(stdout);
    if outcome.code == careerbrew_cli::UNSUPPORTED {
        report_refusal(command, &outcome.stderr);
    } else {
        let _ = std::io::stderr().write_all(outcome.stderr.as_bytes());
    }
    if outcome.emit_event {
        let ms = started.elapsed().as_millis() as u64;
        events::emit_command(&env.caps, command, outcome.code == 0, ms);
    }
    // After the `cli.run` row, as `cli.main` does. `telemetry` commands send
    // nothing, and Python's `backup` returns before the send.
    if (outcome.emit_event || events::did_run()) && daily {
        careerbrew_cli::steps::daily_send(&env);
    }
    // `--version` and `where` never reach Python, and launchers ask them often.
    if outcome.code != careerbrew_cli::UNSUPPORTED && count {
        handovers::record(command, false);
    }
    std::process::exit(outcome.code);
}

fn internal(command: &str, rest: &[String], env: &Env) {
    match (command, rest) {
        ("present", [id]) => {
            std::process::exit(i32::from(!careerbrew_cli::steps::present_notification(
                id, env,
            )));
        }
        // Parse-only check for a stored Jobs study measurement. The request
        // goes on stdin and no CLI action is dispatched.
        ("__check-measurement", []) => {
            let mut body = String::new();
            let checked = std::io::stdin()
                .take(65_536)
                .read_to_string(&mut body)
                .ok()
                .and_then(|_| serde_json::from_str::<Vec<String>>(&body).ok())
                .and_then(|argv| careerbrew_cli::check_measurement_argv(&argv));
            std::process::exit(match checked {
                Some(true) => 0,
                Some(false) => 2,
                None => careerbrew_cli::UNSUPPORTED,
            });
        }
        ("__mcp-github-headers", [program]) => {
            let Some(headers) =
                careerbrew_cli::steps::github_headers(std::path::Path::new(program))
            else {
                std::process::exit(1);
            };
            std::process::exit(i32::from(
                std::io::stdout().write_all(headers.as_bytes()).is_err(),
            ));
        }
        // The native web front's own request: no command, so no parser and no
        // `cli.command` row.
        ("__web-daylog", []) => {
            let Some(body) = careerbrew_cli::steps::rust28c::web_daylog() else {
                // A child cannot pass the request's thread-local error to
                // the server. Exit 2 carries the repair on stdout.
                if let Some(error) = careerbrew_day::meetings::damage::take_problem() {
                    let sent = std::io::stdout().write_all(error.as_bytes());
                    std::process::exit(if sent.is_ok() { 2 } else { 1 });
                }
                std::process::exit(if careerbrew_cli::steps::rust28c::may_forward() {
                    careerbrew_cli::UNSUPPORTED
                } else {
                    1
                });
            };
            let written = std::io::stdout().write_all(body.as_bytes());
            std::process::exit(i32::from(written.is_err()));
        }
        // The web front's inbox decisions: the status line, then the body.
        // The body comes on stdin, so `ps` never shows the owner's text.
        ("__web-inbox", [path]) => {
            let mut body = String::new();
            let answer = std::io::stdin()
                .read_to_string(&mut body)
                .ok()
                .and_then(|_| careerbrew_cli::steps::rust28c::web_inbox(path, &body));
            let Some((status, text)) = answer else {
                std::process::exit(if careerbrew_vault::write_mark::started() {
                    1
                } else {
                    careerbrew_cli::UNSUPPORTED
                });
            };
            let written = write!(std::io::stdout(), "{status}\n{text}");
            std::process::exit(i32::from(written.is_err()));
        }
        // The web and Python launcher use this entry point to start the same loop.
        ("__day-watch-start", _) => {
            std::process::exit(careerbrew_cli::steps::rust28a::run_watcher(
                &[vec!["--start".into()], rest.to_vec()].concat(),
            ));
        }
        // The watcher loop `day watch on` starts: it runs until `day watch off`,
        // so it has no `cli.run` row.
        ("__day-watch", _) => {
            std::process::exit(careerbrew_cli::steps::rust28a::run_watcher(rest));
        }
        // The read-only LinkedIn server `Agentfile.yaml` runs: stdio, no registry command.
        ("linkedin-mcp", _) => {
            let caps = events::Caps::from_env(|key| std::env::var(key).ok());
            let home = careerbrew_cli::routed::export_entry_home(&caps);
            std::process::exit(careerbrew_cli::linkedin_mcp::main(rest, home));
        }
        // The run page of `scripts/report-html.sh`: a script's call, no registry command.
        ("__report-html", _) => {
            let caps = events::Caps::from_env(|key| std::env::var(key).ok());
            let home = careerbrew_cli::routed::export_entry_home(&caps);
            std::process::exit(careerbrew_cli::steps::report_html::main(rest, home));
        }
        // The telemetry line of `scripts/checkup.sh`: a script's call, no registry command.
        ("__telemetry-brief", []) => {
            let caps = events::Caps::from_env(|key| std::env::var(key).ok());
            let home = careerbrew_cli::routed::export_entry_home(&caps);
            let env = Env {
                columns: None,
                stdout_is_terminal: false,
                caps,
            };
            let line = home
                .then(|| careerbrew_cli::steps::telemetry_brief(&env))
                .flatten();
            let Some(line) = line else {
                eprintln!(
                    "telemetry: its records cannot be read; run `careerbrew telemetry status`"
                );
                std::process::exit(1);
            };
            std::process::exit(i32::from(writeln!(std::io::stdout(), "{line}").is_err()));
        }
        // The agent hooks row of `scripts/doctor.sh` (#1353): a script's call, read only.
        ("__agent-hooks", [checkout]) => {
            let var = |key| std::env::var_os(key).unwrap_or_default();
            let path: Vec<_> = std::env::split_paths(&var("PATH")).collect();
            let (row, code) = careerbrew_cli::agent_hooks::row(
                std::path::Path::new(checkout),
                std::path::Path::new(&var("HOME")),
                &path,
            );
            let written = writeln!(std::io::stdout(), "{row}");
            std::process::exit(if written.is_err() { 1 } else { code });
        }
        // The message board as `/work` reads it (#1959): no command of its own.
        ("__board", []) => {
            if !careerbrew_cli::routed::export_entry_home(&env.caps) {
                eprintln!("agent-board: set CAREERBREW_HOME to the data folder");
                std::process::exit(1);
            }
            let terms = careerbrew_setup::redaction::terms_from_env().unwrap_or_else(|reason| {
                eprintln!("agent-board: {reason}");
                std::process::exit(1);
            });
            let board = careerbrew_day::board::text(
                &[careerbrew_day::board::PROGRAM],
                careerbrew_day::board::DEADLINE,
                &terms,
            );
            std::process::exit(i32::from(
                std::io::stdout().write_all(board.as_bytes()).is_err(),
            ));
        }
        // The hand-over report (#1682): no command of its own, so not counted.
        ("__handovers", _) => {
            let report = handovers::report(rest.first().map(String::as_str) == Some("line"));
            let written = std::io::stdout().write_all(report.as_bytes());
            std::process::exit(i32::from(written.is_err()));
        }
        _ => {}
    }
}
