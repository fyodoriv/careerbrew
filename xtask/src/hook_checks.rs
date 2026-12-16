//! Opt-in equivalents of the fallback Git hooks. Git invokes hooks at the worktree root.
use crate::{check_docs_command, leak_check_command, push_context, repository_checks};
use std::{
    ffi::OsString,
    io::{self, IsTerminal},
    process::{Command, ExitCode, Stdio},
};

fn gitleaks(staged: bool) -> ExitCode {
    let mut cmd = Command::new("gitleaks");
    cmd.arg("git");
    if staged {
        cmd.arg("--staged");
    }
    cmd.args(["--no-banner", "--redact", "-l", "warn"]);
    if !staged {
        cmd.arg("--log-opts=-20");
    }
    match cmd
        .stdin(Stdio::null())
        .spawn()
        .and_then(|child| push_context::wait(child, 300))
    {
        Ok(status) => return ExitCode::from(status.code().unwrap_or(1) as u8),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let separator = if staged { ":" } else { " -" };
            eprintln!("gitleaks missing (fix{separator} brew install gitleaks)");
        }
        Err(_) => eprintln!("gitleaks unavailable"),
    }
    ExitCode::FAILURE
}

fn pre_commit() -> ExitCode {
    let status = gitleaks(true);
    if status != ExitCode::SUCCESS {
        return status;
    }
    let status = leak_check_command(&[
        "--configured".into(),
        "--staged".into(),
        "--repo".into(),
        ".".into(),
    ]);
    if status != ExitCode::SUCCESS {
        return status;
    }
    let status = check_docs_command(&["--repo".into(), ".".into()]);
    if status != ExitCode::SUCCESS {
        return status;
    }
    repository_checks::ignored()
}

fn pre_push() -> ExitCode {
    // The reference validator buffers its summary until its child scans
    // finish when Git pipes stdout. Preserve the order on both kinds of output.
    let buffered = !io::stdout().is_terminal()
        && std::env::var_os("PYTHONUNBUFFERED").is_none_or(|v| v.is_empty() || v == "0");
    let mut summary = None;
    let status = push_context::command(
        |line| {
            if buffered {
                summary = Some(line);
            } else {
                println!("{line}");
            }
        },
        || {
            Ok(leak_check_command(&[
                "--configured".into(),
                "--repo".into(),
                ".".into(),
            ]))
        },
    );
    if let Some(line) = summary {
        println!("{line}");
    }
    if status != ExitCode::SUCCESS {
        return status;
    }
    gitleaks(false)
}

pub fn command(args: &[OsString]) -> ExitCode {
    let run = match args {
        [name] if name == "pre-commit" => pre_commit,
        [name] if name == "pre-push" => pre_push,
        _ => {
            eprintln!("usage: cargo xtask hook pre-commit | pre-push");
            return ExitCode::from(2);
        }
    };
    if !Command::new("git")
        .args(["rev-parse", "--is-inside-work-tree", "--show-prefix"])
        .output()
        .is_ok_and(|out| out.status.success() && out.stdout == b"true\n\n")
    {
        eprintln!("hook: run from the worktree root");
        return ExitCode::FAILURE;
    }
    run()
}
