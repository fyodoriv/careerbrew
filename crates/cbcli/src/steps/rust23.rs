//! Native CLI handlers owned by `rust-23` (see `steps/mod.rs`).
use super::Ctx;
use crate::args::Parsed;
use crate::Outcome;
use std::fs;
use std::fs::{OpenOptions, TryLockError};

/// The route keys this module serves. Each one must be routed `native` in
/// `config/native-routes.txt` and have a parity case in
/// `crates/cbcli/tests/step_rust23.rs`.
pub const COMMANDS: &[&str] = &["day.watch"];

/// This module's entry in `super::STEPS`, collected by `build.rs`.
pub const STEP: super::Step = super::Step {
    id: "rust-23",
    commands: COMMANDS,
    run,
};

/// Runs one of `COMMANDS`; None refuses (exit 64) and Python runs it.
pub fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    match name {
        "day.watch" => day_watch(args, ctx),
        _ => None,
    }
}

/// `day watch status` on a folder with no watcher state, cursors or result
/// files: the fixed three lines Python prints. Every other action starts,
/// stops or signals a process, so it stays Python.
fn day_watch(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    if args.text("action")? != "status" {
        return None;
    }
    let day = ctx.root.join("day");
    if day.exists() {
        if !day.is_dir() {
            return None;
        }
        if day.join("watch.json").exists() || day.join("cursors.json").exists() {
            return None;
        }
        for entry in fs::read_dir(&day).ok()? {
            let name = entry.ok()?.file_name();
            if name.to_str()?.ends_with(".jsonl") {
                return None;
            }
        }
        let lock = day.join("watch.lock");
        if lock.exists() && !lock.is_file() {
            return None;
        }
    }
    // Python's `running()` opens the lock file "a+" and probes a shared lock.
    fs::create_dir_all(&day).ok()?;
    let fh = OpenOptions::new()
        .append(true)
        .read(true)
        .create(true)
        .open(day.join("watch.lock"))
        .ok()?;
    match fh.try_lock_shared() {
        Ok(()) => {
            let _ = fh.unlock();
        }
        Err(TryLockError::WouldBlock) | Err(TryLockError::Error(_)) => return None,
    }
    let stdout = "state: off  running: False  pid: None  code reloads: 0\n\
                  last cycle: -  added -  cpu - ms  memory - MB\n\
                  today: nothing yet\n"
        .to_string();
    Some(Outcome {
        stdout,
        stderr: String::new(),
        code: 0,
        emit_event: true,
    })
}
