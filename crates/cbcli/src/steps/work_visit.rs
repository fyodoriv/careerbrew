//! First visit and daily local display for /work. Only the date and retry flag persist.
use super::{rust31, work_measure, Ctx};
use careerbrew_workday as data;
use serde_json::Value;
use std::io::{IsTerminal, Write};
use std::process::{Command, Stdio};

const DATE: &str = "work/visit-date.json";

// Query item metadata only. Never fetch the password to check its presence.
fn present(key: &str) -> Option<bool> {
    careerbrew_sources::transport::check_backend("keychain").ok()?;
    let user = ["LOGNAME", "USER", "LNAME", "USERNAME"]
        .iter()
        .find_map(|name| std::env::var(name).ok().filter(|value| !value.is_empty()))?;
    let status = Command::new("security")
        .args(["find-generic-password", "-s", key, "-a", &user])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .ok()?;
    match status.code()? {
        0 => Some(true),
        44 => Some(false),
        _ => None,
    }
}

pub(super) fn retired(words: &str) -> bool {
    words
        .split_whitespace()
        .find(|s| *s != "--force")
        .is_some_and(|s| {
            matches!(
                s.trim_matches(['.', ',', ';', ':', '!', '?'])
                    .to_ascii_lowercase()
                    .as_str(),
                "setup" | "corporate" | "corporate-setup"
            )
        })
}

/// Only ask on confirmed absence. A locked or forbidden store is not a missing key.
pub fn question(config: &Value, present: impl Fn(&str) -> Option<bool>) -> Option<String> {
    for connector in config["connectors"].as_array()? {
        let Some(key) = connector["token"]
            .as_str()
            .and_then(|s| s.strip_prefix("keychain:"))
        else {
            continue;
        };
        if !key.is_empty()
            && !key.starts_with('-')
            && key
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
            && present(key) == Some(false)
        {
            return Some(format!("Can you run `careerbrew secret set {key}` in your terminal and type the token there?"));
        }
    }
    None
}

const LOCK: &str = "work/visit.lock";
const PENDING: &str = "work/visit-pending.json";
const RETRY: &str =
    "The daily checks could not be shown. Run careerbrew work measure in your terminal.\n";
const MODE: &str = "CAREERBREW_VISIT_WORKER";

pub fn inventory(scan: &careerbrew_setup::plugins::PythonInventory) -> String {
    let n = scan.uses.len();
    if scan.status() == "not complete" {
        format!(
            "careerbrew plugin list: scan not complete, {n} parts found so far still need Python"
        )
    } else {
        format!("careerbrew plugin list: {n} parts still need Python")
    }
}

// Each reader owns its context. Only the worker receives the result, in memory.
fn read(name: &str) -> Option<String> {
    let root = careerbrew_live::root().ok()?;
    let reg = super::Registry::load().ok()?;
    let env = crate::Env {
        columns: None,
        stdout_is_terminal: false,
        caps: crate::events::Caps::from_env(|key| std::env::var(key).ok()),
    };
    let ctx = &Ctx {
        root,
        env: &env,
        reg: &reg,
        reason: Default::default(),
    };
    let out = match name {
        "work tokens" => {
            let args = crate::args::parse(ctx.reg, "work.tokens", &[])?;
            rust31::run("work.tokens", &args, ctx)?
        }
        "metrics field --handovers" => crate::handover::report(ctx.env),
        "plugin list" => {
            use careerbrew_setup::plugins;
            return Some(inventory(&plugins::python_form(
                &plugins::installed().ok()?,
            )));
        }
        "work measure" => work_measure::screen(ctx)?,
        _ => return None,
    };
    (out.code == 0).then(|| format!("careerbrew {name}\n{}", out.stdout.trim_end()))
}

fn daily(stall: bool) -> String {
    use std::sync::mpsc::{channel, RecvTimeoutError};
    let mut screen = String::new();
    // Allow the measure reader its ten-minute archive budget. Leave two
    // minutes for display even if every reader reaches its deadline.
    for (name, seconds) in [
        ("work tokens", 40),
        ("metrics field --handovers", 40),
        ("plugin list", 80),
        ("work measure", 620),
    ] {
        let stalled = stall && name == "work tokens";
        let seconds = if stalled { 2 } else { seconds };
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            if stalled {
                // Marked homes can also exercise cleanup of a blocked reader's child.
                if let Some(tool) = super::rust28b::start::which("visit-stall") {
                    let _ = Command::new(tool).status();
                }
                loop {
                    std::thread::park();
                }
            }
            let _ = tx.send(read(name));
        });
        let line = match rx.recv_timeout(std::time::Duration::from_secs(seconds)) {
            Ok(Some(line)) => line,
            Err(RecvTimeoutError::Timeout) => {
                format!("careerbrew {name} did not finish. Run it in your terminal.")
            }
            _ => format!("careerbrew {name} failed"),
        };
        screen.push_str(&line);
        screen.push('\n');
    }
    screen.push_str("Only you decide if a result may leave this machine.\n");
    screen
}

fn dialog(mut command: Command, text: &str) -> bool {
    let Ok(mut child) = command
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    let sent = child
        .stdin
        .take()
        .is_some_and(|mut pipe| pipe.write_all(text.as_bytes()).is_ok());
    child.wait().is_ok_and(|status| status.success()) && sent
}

fn show(mode: &str, text: &str, fixture: bool) -> bool {
    if fixture || mode == "fixture" {
        return fixture && dialog(Command::new("visit-display"), text);
    }
    if mode == "dialog" {
        let mut command = Command::new("/usr/bin/osascript");
        command.args(["-e", r#"use framework "Foundation"
use scripting additions
set bytesRead to current application's NSFileHandle's fileHandleWithStandardInput()'s readDataToEndOfFile()
set messageText to current application's NSString's alloc()'s initWithData:bytesRead encoding:4
display dialog (messageText as text) with title "Daily work checks" buttons {"OK"} default button 1"#]);
        return dialog(command, text);
    }
    std::fs::OpenOptions::new()
        .write(true)
        .open("/dev/tty")
        .is_ok_and(|mut tty| tty.is_terminal() && tty.write_all(text.as_bytes()).is_ok())
}

fn record(root: &std::path::Path, name: &'static str) -> Result<Option<String>, &'static str> {
    let path = root.join(name);
    match path.symlink_metadata() {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Ok(meta) if meta.is_file() => (),
        _ => return Err(name),
    }
    data::context()
        .map_err(|_| name)?
        .store()
        .read_text_nofollow(&path, false)
        .map(Some)
        .map_err(|_| name)
}

fn due(root: &std::path::Path) -> Result<Option<(Value, bool)>, &'static str> {
    let saved = record(root, DATE)?
        .map(|text| {
            let day = serde_json::from_str::<String>(&text).map_err(|_| DATE)?;
            day.parse::<chrono::NaiveDate>().map_err(|_| DATE)
        })
        .transpose()?;
    let pending = record(root, PENDING)?
        .map(|text| serde_json::from_str::<bool>(&text).map_err(|_| PENDING))
        .transpose()?
        .unwrap_or(false);
    let today = careerbrew_teacher::today(root);
    Ok((saved != Some(today)).then(|| (Value::String(today.to_string()), pending)))
}

fn stop_worker_group() -> ! {
    let worker = std::process::id() as libc::pid_t;
    // SAFETY: target only this process's own dedicated group, never the
    // caller's inherited group. The worker stays alive through the signal.
    unsafe {
        if worker > 1 && libc::getpgrp() == worker {
            libc::killpg(worker, libc::SIGKILL);
        }
    }
    std::process::exit(1)
}

// Enter before command dispatch, telemetry and handover recording. The worker
// owns a fresh process group. A timed-out reader cannot delay another reader
// or escape the worker lifetime, even if the dialog never returns.
pub fn background() -> bool {
    let Ok(mode) = std::env::var(MODE) else {
        return false;
    };
    // SAFETY: getpgrp reads only the calling process group id.
    if unsafe { libc::getpgrp() } != std::process::id() as i32 {
        return false;
    }
    std::env::remove_var(MODE);
    std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_secs(900));
        stop_worker_group();
    });
    if let Ok(root) = careerbrew_live::root() {
        let _ = careerbrew_vault::lock::try_with_exact_lock(&root.join(LOCK), || {
            let (today, _) = due(&root).ok()??;
            data::write_json(&root, PENDING, &Value::Bool(true)).ok()?;
            if careerbrew_setup::machine::role().ok()?.as_str() != "corporate" {
                return None;
            }
            let terms = crate::say_terms(&root)?;
            let fixture = careerbrew_vault::test_home::is_marked(&root);
            let mut safe = careerbrew_policy::outputs::redact(
                &daily(fixture && root.with_file_name("stall-tokens").exists()),
                &terms,
            );
            safe.retain(|c| !c.is_control() || matches!(c, '\n' | '\t'));
            if show(&mode, &safe, fixture) {
                data::write_json(&root, DATE, &today).ok()?;
                data::write_json(&root, PENDING, &Value::Bool(false)).ok()?;
            }
            Some(())
        });
    }
    // All store writes and the lock guard are finished. A reader that timed
    // out may still have a child, even after a successful display.
    stop_worker_group()
}

fn launch(ctx: &Ctx) -> std::io::Result<String> {
    use std::os::unix::process::CommandExt;
    let fixture = careerbrew_vault::test_home::is_marked(&ctx.root);
    let lock = ctx.root.join(LOCK);
    let pending = match careerbrew_vault::lock::try_with_exact_lock(&lock, || due(&ctx.root))? {
        Some(Ok(Some((_, pending)))) => pending,
        Some(Err(file)) => {
            return Ok(format!(
                "Cannot read {file}. Remove it and run /work again.\n"
            ))
        }
        _ => return Ok(String::new()),
    };
    if fixture && super::rust28b::start::which("visit-display").is_none() {
        return Ok(String::new());
    }
    let mode = if fixture {
        "fixture"
    } else if cfg!(target_os = "macos")
        && (!std::io::stdout().is_terminal() || !std::io::stdin().is_terminal())
    {
        "dialog"
    } else {
        "terminal"
    };
    let mut child = Command::new(std::env::current_exe()?)
        .env(MODE, mode)
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(if pending {
        RETRY.to_owned()
    } else {
        String::new()
    })
}

pub(super) fn start(ctx: &Ctx) -> String {
    let mut lines = String::new();
    if retired(&std::env::var("CAREERBREW_WORK_ARGS").unwrap_or_default()) {
        lines.push_str("`/work` does the setup itself.\n");
    }
    let role = careerbrew_setup::machine::role().unwrap_or_default();
    if role != "corporate" {
        return lines;
    }
    match data::read_yaml(&ctx.root, "work/connectors.yaml", Value::Null) {
        Ok(config) if config.is_null() || config["connectors"].is_array() => {
            if let Some(ask) = question(&config, present) {
                lines.push_str(&ask);
                lines.push('\n');
            }
        }
        _ => lines
            .push_str("Cannot read work/connectors.yaml. Repair the file and run /work again.\n"),
    }
    lines.push_str(&launch(ctx).unwrap_or_else(|_| RETRY.to_owned()));
    lines
}
