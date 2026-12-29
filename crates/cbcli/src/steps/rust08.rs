//! Native CLI handlers owned by `rust-08` (see `steps/mod.rs`).
//!
//! `pair init` and `pair join [key]` write the pairing key, as Python's
//! `sync.pair_init` and `sync.pair_join` do. With no key, `pair join` asks
//! for it hidden at a terminal, and reads one line from stdin otherwise; it
//! answers for every line, as a read cannot be given back to Python. Only
//! `pair init` on a real terminal prints the key.
//! A run hands off to Python (exit 64) before changing the key in these cases:
//! - `pair init` when the terminal flag and stdout disagree, or when
//!   stdin is a terminal and stdout is redirected;
//! - a key path inside the data folder, relative, or not plain;
//! - `pair join` with no key from a pipe when `PYTHONIOENCODING` or the locale's codeset
//!   leaves open how Python decodes stdin;
//! - a redaction source that could read differently from Python
//!   (`Ctx::say_terms`), or a `machine.yaml` Python could read otherwise.
//!
//! Redact each `say` text. Python prints the generated key directly.
use super::{Ctx, Said};
use crate::args::Parsed;
use crate::Outcome;
use careerbrew_vault::canon::Canon;
use std::io::{IsTerminal, Read};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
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
    // Read terms before writing the key. A late refusal would write it twice.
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
const KEY_RECOVERY: &str =
    "could not save the pairing key; check that its location is a writable file outside the data folder, then retry";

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

/// Reads a line with the echo off from before the prompt, as `getpass` does.
/// `rpassword` alone prompts first, so a fast paste would show on the screen.
fn hidden_line(prompt: &str) -> std::io::Result<String> {
    use std::os::fd::AsRawFd;

    let terminal = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/tty")?;
    let fd = terminal.as_raw_fd();
    // SAFETY: zero is a valid start value for the plain C struct.
    let mut saved = unsafe { std::mem::zeroed::<libc::termios>() };
    // SAFETY: `fd` is open and `saved` is writable.
    if unsafe { libc::tcgetattr(fd, &mut saved) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    let mut quiet = saved;
    // `rpassword` writes the prompt before it takes over the terminal. With
    // `ICANON` and `ISIG` off as well, a Ctrl-C or Ctrl-D typed in that gap
    // still reaches it.
    quiet.c_lflag &= !(libc::ECHO | libc::ICANON | libc::ISIG);
    // SAFETY: `fd` is open and `quiet` holds its own attributes.
    if unsafe { libc::tcsetattr(fd, libc::TCSAFLUSH, &quiet) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    // On Ctrl-C `rpassword` puts the quiet state back and raises SIGINT.
    // Ignore it, so the process lives to turn the echo on again.
    // SAFETY: `signal` sets and restores a disposition; no handler runs.
    let interrupt = unsafe { libc::signal(libc::SIGINT, libc::SIG_IGN) };
    let typed = rpassword::prompt_password(prompt);
    // SAFETY: puts back the attributes read above.
    unsafe { libc::tcsetattr(fd, libc::TCSAFLUSH, &saved) };
    // SAFETY: restores the value `signal` returned above.
    unsafe { libc::signal(libc::SIGINT, interrupt) };
    typed
}

/// The pairing key path Python's `sync.key_path()` returns, as it prints
/// it, or None for a form this port does not resolve (a relative or
/// `~user` path, a path `pathlib` would print otherwise, an unset `HOME`).
fn key_path() -> Option<PathBuf> {
    // `Path.home()` drops a slash at the end and doubled slashes.
    let home = super::pathlib_str(&std::env::var("HOME").ok()?);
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
fn key_path_is_writable(path: &Path, ctx: &Ctx) -> bool {
    careerbrew_vault::keyfile::require_outside_data_root(path, &ctx.root).is_ok()
        && writable_shape(path)
        && can_write(path)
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

const SHARED_KEY: &str = "Pairing and data keys need separate files. Nothing changed. Point CAREERBREW_PAIR_KEY_FILE at its own file, then retry.";

/// True when a pairing write at `destination` would replace the data key.
fn replaces_data_key(destination: &Path) -> bool {
    let env = std::env::var("CAREERBREW_KEY_FILE").ok();
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    careerbrew_vault::keyfile::key_path(env.as_deref(), &home)
        .ok()
        .and_then(|path| careerbrew_vault::keyfile::file_destination(&path).ok())
        .is_some_and(|data| careerbrew_vault::sync::same_key_file(destination, &data))
}

fn pair_init(ctx: &Ctx, terms: &[String]) -> Option<Outcome> {
    // Never send a key to a pipe on the strength of an environment flag.
    let terminal = ctx.terminal_write()?;
    if terminal != std::io::stdout().is_terminal() || (!terminal && std::io::stdin().is_terminal())
    {
        return None;
    }
    let path = key_path()?;
    let destination = careerbrew_vault::keyfile::file_destination(&path).ok()?;
    if replaces_data_key(&destination) {
        return super::said(super::recovery(SHARED_KEY), terms, Said::One);
    }
    if !ctx.root.is_absolute() || !key_path_is_writable(&destination, ctx) {
        return super::said(super::recovery(KEY_RECOVERY), terms, Said::One);
    }
    let corporate = corporate(ctx)?;
    let written = format!(
        "pairing key written to {} (not printed: stdout is not a terminal). Copy it to your password manager yourself.",
        path.to_str()?
    );
    let key = match careerbrew_vault::sync::pair_init(&destination, &ctx.root) {
        Ok(key) => key,
        Err(_) => return super::said(super::recovery(KEY_RECOVERY), terms, Said::One),
    };
    // One `say` call per text, each redacted on its own.
    let say = |text: &str| format!("{}\n", careerbrew_policy::outputs::redact(text, terms));
    let mut stdout = String::new();
    if corporate {
        stdout.push_str(&say(CORPORATE_LINE));
    }
    if terminal {
        stdout.push_str("pairing key (store it in your password manager, then `careerbrew pair join <key>` on the other machine):\n");
        stdout.push_str(&key);
        stdout.push('\n');
    } else {
        stdout.push_str(&say(&written));
    }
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

/// How Python's `sys.stdin` reads bytes that are not UTF-8.
#[derive(Clone, Copy, PartialEq)]
enum Stdin {
    /// The C and POSIX locales and UTF-8 mode: `surrogateescape`, so the
    /// line reads and then `key.encode()` fails.
    Escapes,
    /// Any other UTF-8 locale: `readline` raises `UnicodeDecodeError`.
    Strict,
}

/// The mode CPython picks from the environment, or None when this cannot
/// tell (`PYTHONIOENCODING`, or a locale with another codeset).
fn stdin_mode() -> Option<Stdin> {
    let var = |key: &str| std::env::var_os(key).filter(|value| !value.is_empty());
    if var("PYTHONIOENCODING").is_some() {
        return None;
    }
    if var("PYTHONUTF8").is_some_and(|value| value == "1") {
        return Some(Stdin::Escapes);
    }
    let Some(name) = var("LC_ALL")
        .or_else(|| var("LC_CTYPE"))
        .or_else(|| var("LANG"))
    else {
        return Some(Stdin::Escapes);
    };
    let name = name.into_string().ok()?;
    if matches!(
        name.as_str(),
        "C" | "POSIX" | "C.UTF-8" | "C.utf8" | "UTF-8"
    ) || !locale_exists(&name)?
    {
        // A locale the system lacks leaves Python in the C locale.
        return Some(Stdin::Escapes);
    }
    let codeset = name.split('@').next()?.rsplit_once('.')?.1;
    matches!(codeset.to_ascii_lowercase().as_str(), "utf-8" | "utf8").then_some(Stdin::Strict)
}

fn locale_exists(name: &str) -> Option<bool> {
    let name = std::ffi::CString::new(name).ok()?;
    // SAFETY: `name` is a C string, and a null base asks for a new object.
    let locale =
        unsafe { libc::newlocale(libc::LC_CTYPE_MASK, name.as_ptr(), std::ptr::null_mut()) };
    if locale.is_null() {
        return Some(false);
    }
    // SAFETY: `newlocale` returned this object, and nothing else holds it.
    unsafe { libc::freelocale(locale) };
    Some(true)
}

/// `sys.stdin.readline().strip()`: the key, or the decode error Python
/// raises. It reads in chunks as Python does, and a strict decoder sees each
/// whole chunk, also what follows the first line.
fn stdin_line(mode: Stdin) -> Result<String, String> {
    let mut input = std::io::stdin().lock();
    let mut raw = Vec::new();
    let mut pending = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        // A failed read leaves what arrived, which then decides the answer.
        let read = match input.read(&mut chunk) {
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            read => read.unwrap_or(0),
        };
        raw.extend_from_slice(&chunk[..read]);
        let last = read == 0 || chunk[..read].contains(&b'\n');
        if mode == Stdin::Strict {
            // As Python's decoder: an error counts from the bytes it was
            // given, a cut character and then this chunk.
            pending.extend_from_slice(&chunk[..read]);
            match std::str::from_utf8(&pending) {
                Ok(_) => pending.clear(),
                Err(error) if error.error_len().is_none() && read > 0 => {
                    pending.drain(..error.valid_up_to());
                }
                Err(_) => {
                    if let Some(message) = super::rust28a::decode_error(&pending) {
                        return Err(message);
                    }
                }
            }
        }
        if last {
            break;
        }
    }
    // Only `\n` ends a line here: a `\r` inside one stays in the key.
    let end = raw.iter().position(|b| *b == b'\n').unwrap_or(raw.len());
    Ok(std::str::from_utf8(&raw[..end])
        .unwrap_or("")
        .trim_matches(|c: char| c.is_whitespace() || ('\x1c'..='\x1f').contains(&c))
        .to_owned())
}

fn access(path: &Path, mode: libc::c_int) -> bool {
    std::ffi::CString::new(path.as_os_str().as_bytes()).is_ok_and(|path| {
        // SAFETY: `path` is a C string that outlives the call.
        unsafe { libc::access(path.as_ptr(), mode) == 0 }
    })
}

/// True when `write_key` cannot fail on permissions: this user owns and may
/// write the key file (`chmod` needs the owner), or may add to the nearest
/// folder that exists.
fn can_write(path: &Path) -> bool {
    match std::fs::metadata(path) {
        // SAFETY: `geteuid` has no preconditions.
        Ok(meta) => meta.uid() == unsafe { libc::geteuid() } && access(path, libc::W_OK),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => path
            .ancestors()
            .skip(1)
            .find(|folder| folder.exists())
            .is_some_and(|folder| access(folder, libc::W_OK | libc::X_OK)),
        Err(_) => false,
    }
}

fn pair_join(given: &str, ctx: &Ctx) -> Option<Outcome> {
    let piped = given.is_empty();
    // Every refusal comes before the read: Python could not read again.
    let hidden = piped && std::io::stdin().is_terminal();
    let path = key_path()?;
    let destination = careerbrew_vault::keyfile::file_destination(&path).ok()?;
    if replaces_data_key(&destination) {
        return Some(super::recovery(SHARED_KEY));
    }
    if !ctx.root.is_absolute()
        || careerbrew_vault::keyfile::require_outside_data_root(&destination, &ctx.root).is_err()
        || !writable_shape(&destination)
    {
        return Some(super::recovery(KEY_RECOVERY));
    }
    if !can_write(&destination) {
        let shown = path.to_str()?;
        if shown.contains(['\'', '\\']) || shown.chars().any(char::is_control) {
            return None;
        }
        return ctx.python_error(
            "pair.join",
            "permissionerror",
            &format!("[Errno 13] Permission denied: '{shown}'"),
        );
    }
    let mode = match piped && !hidden {
        true => Some(stdin_mode()?),
        false => None,
    };
    let failed = |class: &str, message: &str| {
        Some(super::rust14::cli_error(ctx, "pair.join", class, message))
    };
    let key = match mode {
        Some(mode) => match stdin_line(mode) {
            Ok(key) => key,
            Err(message) => return failed("unicodedecodeerror", &message),
        },
        None if hidden => match hidden_line("pairing key (hidden): ") {
            Ok(key) => key,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {
                return Some(Outcome {
                    stdout: String::new(),
                    stderr: String::new(),
                    code: 130,
                    emit_event: false,
                });
            }
            // Python's `EOFError`: Ctrl-D on an empty line.
            Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => {
                return failed("eoferror", "the input ended, so nothing was saved").map(|ended| {
                    Outcome {
                        stdout: format!("\n{}", ended.stdout),
                        code: 1,
                        ..ended
                    }
                });
            }
            Err(_) => {
                return failed(
                    "oserror",
                    "could not read the hidden input; use your terminal",
                );
            }
        },
        None => given.to_owned(),
    };
    if !accepts_key(&key) {
        return failed(
            "syncerror",
            "not a valid pairing key (fix: copy it exactly from `pair init`)",
        );
    }
    if careerbrew_vault::sync::write_key(&destination, &ctx.root, &key).is_err() {
        return Some(super::recovery(KEY_RECOVERY));
    }
    served("paired\n".to_owned())
}
