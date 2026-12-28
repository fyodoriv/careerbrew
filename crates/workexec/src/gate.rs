//! The work day's truth rules (`workday/gate.py`): the generic next action,
//! the overdue test, the plugin exec gate and the next pass over today's
//! running rows (one retry after a timeout, then failed).

use crate::{field, now, parse_iso, read_json, text, Result, Stamp};
use careerbrew_workday::status;
use chrono::{DateTime, Duration, FixedOffset, NaiveDate};
use serde_json::{json, Value};
use std::path::Path;

pub const ERROR_CLASSES: &[&str] = status::ERROR_CLASSES;
pub const MAX_ATTEMPTS: i64 = status::MAX_ATTEMPTS;
const ASK: &str = "answer the ask in the end-of-steps questions, then run {step} again";

fn next_for(class: &str) -> &'static str {
    match class {
        "env" => "install or fix the tool or setting {step} needs, then run {step} again",
        "auth" => "sign in again or renew the token {step} uses (careerbrew secret set <name>), then run {step} again",
        "network" => "run {step} again when the network or the service is back",
        "conflict" => "resolve the conflict by hand, then run {step} again",
        _ => "read the log of {step}, fix the tool or the step, then run {step} again",
    }
}

/// The generic next action for a blocked or failed row; empty otherwise.
pub fn next_action(step: &str, state: &str, error_class: &str) -> String {
    match state {
        "blocked" => ASK.replace("{step}", step),
        "failed" => next_for(error_class).replace("{step}", step),
        _ => String::new(),
    }
}

/// A plugin's commands run only when the owner added it with `--allow-exec`.
pub fn may_run(root: &Path, origin: &str) -> Result<bool> {
    let Some(name) = origin.strip_prefix("plugin:") else {
        return Ok(true);
    };
    let lock = read_json(root, "plugins.lock.json", json!({"plugins": {}}))?;
    Ok(field(&lock, "plugins")
        .and_then(Value::as_object)
        .and_then(|plugins| plugins.get(name))
        .and_then(|entry| field(entry, "exec_allowed"))
        .is_some_and(|allowed| allowed.as_bool().unwrap_or(false)))
}

/// `type(e).__name__` for an `OSError` from `subprocess.run`.
fn os_error_class(error: &std::io::Error) -> &'static str {
    match error.raw_os_error() {
        Some(1 | 13) => "PermissionError",
        Some(2) => "FileNotFoundError",
        Some(20) => "NotADirectoryError",
        Some(21) => "IsADirectoryError",
        _ => "OSError",
    }
}

/// `gate.run_verify(command)`: (passed, why). Its output goes nowhere.
pub fn run_verify(command: &str) -> (bool, String) {
    run_command(command, 120.0, false)
}

/// Run only a command already approved by the caller's plugin gate.
pub(crate) fn run_command(command: &str, seconds: f64, cycle: bool) -> (bool, String) {
    use std::os::unix::process::ExitStatusExt;
    use std::process::{Command, Stdio};
    use std::time::Duration;
    use wait_timeout::ChildExt;

    let Ok(timeout) = Duration::try_from_secs_f64(seconds) else {
        return (false, "could not start (ValueError)".into());
    };
    let Ok(argv) = careerbrew_vault::cli::editor_argv(command) else {
        return (false, "could not start (ValueError)".to_owned());
    };
    let Some((program, rest)) = argv.split_first() else {
        return (false, "could not start (IndexError)".to_owned());
    };
    let mut child = Command::new(program);
    if cycle {
        child.env(crate::watch::SKIP_ENV, "skip");
    }
    let child = child
        .args(rest)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    let mut child = match child {
        Ok(child) => child,
        Err(error) => {
            return (
                false,
                format!("could not start ({})", os_error_class(&error)),
            )
        }
    };
    match child.wait_timeout(timeout) {
        Ok(None) | Err(_) => {
            kill_tree(child.id());
            let _ = child.wait();
            (false, format!("timed out after {seconds} s"))
        }
        Ok(Some(status)) if status.success() => (true, String::new()),
        Ok(Some(status)) => {
            let code = status
                .code()
                .unwrap_or_else(|| -status.signal().unwrap_or(1));
            (false, format!("exit {code}"))
        }
    }
}

/// Kill `root` and every program below it, found by parent id (#3058). The
/// command stays in the group of careerbrew, so Ctrl-C still reaches it. A
/// program whose parent ended before the limit is not found.
fn kill_tree(root: u32) {
    let Ok(root) = i32::try_from(root) else {
        return;
    };
    // Stop each one first, so that it starts nothing between two lists.
    // SAFETY: kill reads no memory; the caller has not reaped `root` yet.
    unsafe { libc::kill(root, libc::SIGSTOP) };
    let mut found = vec![root];
    loop {
        let before = found.len();
        for (pid, parent) in processes() {
            if found.contains(&parent) && !found.contains(&pid) {
                // SAFETY: kill reads no memory.
                unsafe { libc::kill(pid, libc::SIGSTOP) };
                found.push(pid);
            }
        }
        if found.len() == before {
            break;
        }
    }
    for pid in found {
        // SAFETY: kill reads no memory.
        unsafe { libc::kill(pid, libc::SIGKILL) };
    }
}

/// (process id, parent id) of every process. Empty when `ps` does not run.
fn processes() -> Vec<(i32, i32)> {
    let listed = std::process::Command::new("/bin/ps")
        .args(["-A", "-o", "pid=,ppid="])
        .output();
    let Ok(listed) = listed else {
        return Vec::new();
    };
    String::from_utf8_lossy(&listed.stdout)
        .lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            Some((words.next()?.parse().ok()?, words.next()?.parse().ok()?))
        })
        .collect()
}

/// A `running` row whose start is more than `minutes` ago, or that cannot prove its start.
pub fn overdue(row: &Value, minutes: i64, at: DateTime<FixedOffset>) -> bool {
    if text(field(row, "status")) != "running" {
        return false;
    }
    let started = text(field(row, "started"));
    if started.is_empty() {
        return true;
    }
    match parse_iso(&started) {
        Some(Stamp::Aware(started)) => at - started > Duration::minutes(minutes),
        // Python cannot subtract a naive start from an aware clock either; it cannot prove it is inside its limit.
        Some(Stamp::Naive(_)) | None => true,
    }
}

/// The next pass over today's rows: retry each overdue step once, then mark it failed.
pub fn check(root: &Path, steps: &[Value], day: NaiveDate) -> Result<Value> {
    check_inner(root, steps, day, false)
}

pub(crate) fn check_inner(
    root: &Path,
    steps: &[Value],
    day: NaiveDate,
    miss_timeout: bool,
) -> Result<Value> {
    let names = steps
        .iter()
        .map(|s| text(field(s, "step")))
        .collect::<Vec<_>>();
    let limits = steps
        .iter()
        .filter(|s| !field(s, "long_running").is_some_and(|v| v.as_bool().unwrap_or(false)))
        .map(|s| {
            (
                text(field(s, "step")),
                field(s, "timeout").and_then(Value::as_i64).unwrap_or(0),
            )
        })
        .collect::<std::collections::BTreeMap<_, _>>();
    let at = now();
    let mut checked = 0;
    let mut retry = Vec::new();
    let mut failed = Vec::new();
    for row in status::rows(root, &names, day)? {
        let step = text(field(&row, "step"));
        let Some(limit) = limits.get(&step) else {
            continue;
        };
        if text(field(&row, "status")) != "running" {
            continue;
        }
        checked += 1;
        if !overdue(&row, *limit, at) || miss_timeout {
            continue;
        }
        let started = text(field(&row, "started"));
        if let Some(changed) = status::timed_out(root, &step, &names, &started, day)? {
            if text(field(&changed, "status")) == "waiting" {
                retry.push(step);
            } else {
                failed.push(step);
            }
        }
    }
    Ok(json!({"checked": checked, "retry": retry, "failed": failed}))
}

#[cfg(test)]
mod tests {
    use super::run_command;

    #[test]
    fn a_verify_that_hangs_fails_with_a_timeout() {
        assert_eq!(
            run_command("sleep 5", 0.5, false),
            (false, "timed out after 0.5 s".to_owned())
        );
    }

    #[test]
    fn a_time_limit_ends_the_programs_the_command_started() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("pid");
        let command = format!(
            "/bin/sh -c 'sleep 60 & echo $! > \"{}\"; wait'",
            file.display()
        );
        assert!(!run_command(&command, 2.0, true).0);
        assert_gone(pid_in(&file));
    }

    /// Not a case of its own: the careerbrew that the next test interrupts.
    #[test]
    fn interrupted_careerbrew() {
        if let Ok(file) = std::env::var("GATE_TEST_PID_FILE") {
            let command = format!("/bin/sh -c 'echo $$ > \"{file}\"; exec sleep 60'");
            run_command(&command, 60.0, true);
        }
    }

    /// Ctrl-C in a terminal ends the foreground group: careerbrew and the
    /// approved command that it waits for.
    #[test]
    fn ctrl_c_ends_the_command_with_careerbrew() {
        use std::os::unix::process::CommandExt;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("pid");
        let mut careerbrew = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "gate::tests::interrupted_careerbrew"])
            .env("GATE_TEST_PID_FILE", &file)
            .stdout(std::process::Stdio::null())
            .process_group(0)
            .spawn()
            .unwrap();
        let pid = pid_in(&file);
        let group = i32::try_from(careerbrew.id()).unwrap();
        // SAFETY: the test's own child leads this group.
        unsafe { libc::kill(-group, libc::SIGINT) };
        careerbrew.wait().unwrap();
        assert_gone(pid);
    }

    /// The process id that a command wrote as one full line.
    fn pid_in(file: &std::path::Path) -> i32 {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
        loop {
            let text = std::fs::read_to_string(file).unwrap_or_default();
            if let Some(line) = text.strip_suffix('\n') {
                return line.parse().unwrap();
            }
            assert!(std::time::Instant::now() < until, "no process id");
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }

    fn assert_gone(pid: i32) {
        // SAFETY: signal 0 only asks whether the process exists.
        let alive = || unsafe { libc::kill(pid, 0) } == 0;
        let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while alive() && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let left = alive();
        if left {
            // SAFETY: the test's own program.
            unsafe { libc::kill(pid, libc::SIGKILL) };
        }
        assert!(!left, "the program still runs");
    }
}
