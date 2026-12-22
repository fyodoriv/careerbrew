//! Native CLI handlers owned by `rust-08` (see `steps/mod.rs`).
//!
//! `pair init` and `pair join [key]` write the pairing key, as Python's
//! `sync.pair_init` and `sync.pair_join` do. With no key, `pair join` reads
//! one line from stdin, and answers for every line: a read cannot be given
//! back to Python. The key is never printed. A run refuses (exit 64, Python
//! then runs it) before any read or write when Python could read a terminal,
//! or print a path that `pathlib` would spell otherwise:
//! - `pair init` on a terminal (Python then prints the key itself), and
//!   `pair join` with no key on a terminal (Python shows a hidden prompt);
//! - a key path inside the data folder, relative, or not plain;
//! - a key path or a folder above it that is not a file or folder, or that
//!   this user cannot write;
//! - a redaction source that could read differently from Python
//!   (`Ctx::say_terms`), or a `machine.yaml` Python could read otherwise.
//!
//! Each line is one `say` text and is redacted as Python does.
use super::{Ctx, Said};
use crate::args::Parsed;
use crate::Outcome;
use careerbrew_vault::canon::Canon;
use std::io::{BufRead, IsTerminal};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

/// The route keys this module serves. Each one must be routed `native` in
/// `config/native-routes.txt` and have a parity case in
/// `crates/cbcli/tests/step_rust08.rs`.
pub const COMMANDS: &[&str] = &["pair.init", "pair.join"];

/// This module's entry in `super::STEPS`, collected by `build.rs`.
pub const STEP: super::Step = super::Step {
    id: "rust-08",
    commands: COMMANDS,
    run,
};

/// Runs one of `COMMANDS`; None refuses (exit 64) and Python runs it.
pub fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    // Both commands print through `say`. The terms are read before the
    // key is written: a refusal after the write would write it twice.
    let terms = ctx.say_terms()?;
    match name {
        "pair.init" => pair_init(ctx, &terms),
        "pair.join" => super::said(
            pair_join(args.text("key").unwrap_or(""), ctx)?,
            &terms,
            Said::One,
        ),
        _ => None,
    }
}

const CORPORATE_LINE: &str = "export level: none. careerbrew never copies corporate data to your personal machine; pairing only receives settings (ladder, target level) from your personal machine.";

/// True when `pathlib.Path` prints `path` unchanged (a private copy of the
/// `routed` rule).
fn plain_path(path: &str) -> bool {
    !(path.contains("//")
        || path.contains("/./")
        || path.starts_with("./")
        || path.ends_with("/.")
        || (path.len() > 1 && path.ends_with('/'))
        || path == ".")
}

/// The pairing key path Python's `sync.key_path()` returns, as it prints
/// it, or None for a form this port does not resolve (a relative or
/// `~user` path, a path `pathlib` would print otherwise, an unset `HOME`).
fn key_path() -> Option<PathBuf> {
    let home = std::env::var("HOME").ok()?;
    if !home.starts_with('/') || !plain_path(&home) {
        return None;
    }
    let path = match std::env::var("CAREERBREW_PAIR_KEY_FILE") {
        Ok(value) if !value.is_empty() => crate::events::expand_user(&value, Some(home.clone()))?,
        _ => format!("{}/.config/careerbrew/pair.key", home.trim_end_matches('/')),
    };
    if !path.starts_with('/') || !plain_path(&path) || path == "/" {
        return None;
    }
    Some(PathBuf::from(path))
}

/// True when Python's `_write_key` cannot fail on the path's shape: the
/// key path is missing or a regular file (not a symlink), and every folder
/// above it is a folder or missing.
fn writable_shape(path: &Path) -> bool {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_file() => {}
        Ok(_) => return false,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => return false,
    }
    let mut dir = path.parent();
    while let Some(folder) = dir {
        match std::fs::metadata(folder) {
            Ok(meta) => return meta.is_dir(),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return false,
        }
        dir = folder.parent();
    }
    false
}

/// The checks both commands share, before any write: the key path, its
/// shape, and that it lies outside the data folder.
fn checked_key_path(ctx: &Ctx) -> Option<PathBuf> {
    let root_text = ctx.root.to_str()?;
    if !root_text.starts_with('/') {
        return None;
    }
    let path = key_path()?;
    path.to_str()?;
    careerbrew_vault::keyfile::require_outside_data_root(&path, &ctx.root).ok()?;
    if !writable_shape(&path) {
        return None;
    }
    Some(path)
}

/// `machine.role() == "corporate"`, or None when Python could fail or read
/// `machine.yaml` otherwise (not a mapping, a repeated key, a read error).
fn corporate(ctx: &Ctx) -> Option<bool> {
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    if vault.root != ctx.root {
        return None;
    }
    let store = vault.store();
    let info = store
        .read_yaml(&ctx.root.join("machine.yaml"), Canon::Map(Vec::new()), true)
        .ok()?;
    let Canon::Map(items) = info else {
        return None;
    };
    let mut seen: Vec<&str> = Vec::new();
    let mut role = None;
    for (key, value) in &items {
        let Canon::Str(key) = key else {
            continue;
        };
        if seen.contains(&key.as_str()) {
            return None;
        }
        seen.push(key);
        if key == "role" {
            role = Some(value);
        }
    }
    Some(matches!(role, Some(Canon::Str(role)) if role == "corporate"))
}

fn served(stdout: String) -> Option<Outcome> {
    Some(Outcome {
        stdout,
        stderr: String::new(),
        code: 0,
        emit_event: true,
    })
}

fn pair_init(ctx: &Ctx, terms: &[String]) -> Option<Outcome> {
    // On a terminal Python prints the key itself. The console script runs
    // this binary with its output captured, so a terminal shows only on
    // stdin there: either one goes to Python.
    if ctx.terminal() || std::io::stdin().is_terminal() {
        return None;
    }
    let path = checked_key_path(ctx)?;
    let corporate = corporate(ctx)?;
    // Nothing is written before this point. A failed write is left to
    // Python, which makes the same folders and prints its own error.
    let written = format!(
        "pairing key written to {} (not printed: stdout is not a terminal). Copy it to your password manager yourself.",
        path.to_str()?
    );
    careerbrew_vault::sync::pair_init(&path, &ctx.root).ok()?;
    // One `say` call per text, each redacted on its own.
    let say = |text: &str| format!("{}\n", careerbrew_policy::outputs::redact(text, terms));
    let mut stdout = String::new();
    if corporate {
        stdout.push_str(&say(CORPORATE_LINE));
    }
    stdout.push_str(&say(&written));
    served(stdout)
}

/// Python's `Fernet(key.encode())`: `urlsafe_b64decode` skips what is not
/// base64, stops at a full padding, and must give 32 bytes.
fn accepts_key(key: &str) -> bool {
    let (mut quad, mut pads, mut bytes) = (0usize, 0usize, 0usize);
    for b in key.bytes() {
        if b == b'=' {
            if quad >= 2 {
                pads += 1;
                if quad + pads >= 4 {
                    return bytes == 32;
                }
            }
            continue;
        }
        if !(b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'-' | b'_')) {
            continue;
        }
        pads = 0;
        if quad > 0 {
            bytes += 1;
        }
        quad = (quad + 1) % 4;
    }
    quad == 0 && bytes == 32
}

/// `sys.stdin.readline().strip()`. Text that is not UTF-8 gives no key.
fn stdin_line() -> String {
    let mut raw = Vec::new();
    // A failed read leaves what arrived, which then decides the answer.
    let _ = std::io::stdin().lock().read_until(b'\n', &mut raw);
    // Only `\n` ends a line here: a `\r` inside one stays in the key.
    std::str::from_utf8(&raw)
        .unwrap_or("")
        .trim_matches(|c: char| c.is_whitespace() || ('\x1c'..='\x1f').contains(&c))
        .to_owned()
}

/// True when the write cannot fail on permissions: the key file, or else the
/// nearest folder that exists, is writable.
fn can_write(path: &Path) -> bool {
    path.ancestors()
        .find_map(|p| std::fs::metadata(p).ok())
        .is_some_and(|meta| !meta.permissions().readonly())
}

/// `sync._write_key`: the folders, the text, then mode 600.
fn write_key(path: &Path, key: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, key)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
}

fn pair_join(given: &str, ctx: &Ctx) -> Option<Outcome> {
    let piped = given.is_empty();
    // Every refusal comes before the read: Python could not read again.
    if piped && std::io::stdin().is_terminal() {
        return None;
    }
    let path = checked_key_path(ctx)?;
    if !can_write(&path) {
        return None;
    }
    let key = match piped {
        true => stdin_line(),
        false => given.to_owned(),
    };
    let failed = |class: &str, message: &str| {
        Some(super::rust14::cli_error(ctx, "pair.join", class, message))
    };
    if !accepts_key(&key) {
        return failed(
            "syncerror",
            "not a valid pairing key (fix: copy it exactly from `pair init`)",
        );
    }
    if write_key(&path, &key).is_err() {
        return failed("oserror", "could not write the pairing key");
    }
    served("paired\n".to_owned())
}
