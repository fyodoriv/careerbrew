//! `careerbrew-native`: see the crate docs in `lib.rs`.
use careerbrew_cli::{events, run, Env};
use std::io::{IsTerminal, Write};
use std::os::unix::process::CommandExt;

fn main() {
    let started = std::time::Instant::now();
    let args: Vec<String> = match std::env::args_os()
        .skip(1)
        .map(|a| a.into_string())
        .collect()
    {
        Ok(args) => args,
        Err(_) => {
            eprintln!("native: unsupported argv");
            std::process::exit(careerbrew_cli::UNSUPPORTED);
        }
    };
    let get = |key: &str| std::env::var(key).ok();
    let env = Env {
        columns: get("COLUMNS"),
        stdout_is_terminal: std::io::stdout().is_terminal(),
        caps: events::Caps::from_env(get),
    };
    let exec_serve = args.first().is_some_and(|arg| arg == "serve")
        && get("CAREERBREW_NATIVE_EXEC").as_deref() == Some("1");
    let original_home = std::env::var_os("CAREERBREW_HOME");
    careerbrew_cli::routed::export_home(&args, &env.caps);
    let outcome = run(&args, &env);
    if exec_serve && outcome.code == careerbrew_cli::UNSUPPORTED {
        if let Some(mut python) = careerbrew_cli::steps::rust28a::python_handoff() {
            // Retry the original command with Python's own home resolution.
            match original_home {
                Some(home) => python.env("CAREERBREW_HOME", home),
                None => python.env_remove("CAREERBREW_HOME"),
            };
            let err = python.args(&args).exec();
            eprintln!("careerbrew serve: could not start Python: {err}");
        } else {
            eprintln!("careerbrew serve: could not find the Python interpreter");
        }
        std::process::exit(1);
    }
    let mut stdout = std::io::stdout().lock();
    if stdout
        .write_all(outcome.stdout.as_bytes())
        .and_then(|()| stdout.flush())
        .is_err()
    {
        std::process::exit(1);
    }
    drop(stdout);
    // A hand-over route's console script shares this process's streams, so
    // its refusal stays silent (Python then runs the command).
    let quiet =
        outcome.code == careerbrew_cli::UNSUPPORTED && get("CAREERBREW_NATIVE_HANDOFF").is_some();
    if !quiet {
        let _ = std::io::stderr().write_all(outcome.stderr.as_bytes());
    }
    if outcome.emit_event {
        let ms = started.elapsed().as_millis() as u64;
        match careerbrew_cli::command_name(&args) {
            Some(command) => events::emit_command(&env.caps, command, outcome.code == 0, ms),
            None => events::emit(&env.caps, ms),
        }
    }
    std::process::exit(outcome.code);
}
