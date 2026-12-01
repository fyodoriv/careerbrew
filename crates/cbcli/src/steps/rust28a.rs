//! Native CLI handlers owned by `rust-28a` (see `steps/mod.rs`).
//!
//! `open` and `notify open` with no id, when the tracked web app already runs
//! and answers to the stored token: the native binary checks it under
//! `day/web.lock`, as `server.start_background` does, and hands the signed-in
//! link to the browser (`BROWSER`, then the platform opener). Every case that
//! would start, stop or replace a server, write a notification, or open a run
//! page refuses (exit 64), and Python runs it.
//!
//! `start`, `serve` and `checkup` are long or streaming runs: the native
//! binary checks its arguments, then hands the process over (`exec`) to the
//! checkout's Python with `CAREERBREW_NATIVE=off`, so the web server, the
//! watcher and the checkup steps print live, to the same terminal, with the
//! same exit code. The console script starts these routes with inherited
//! streams (`cli.NATIVE_HANDOFF`). A missing Python refuses (exit 64).
use super::Ctx;
use crate::args::Parsed;
use crate::Outcome;
use careerbrew_vault::canon::Canon;
use careerbrew_vault::transfer::Context;
use careerbrew_web::{server, token};
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

/// The route keys this module serves. Each one must be routed `native` in
/// `config/native-routes.txt` and have a parity case in
/// `crates/cbcli/tests/step_rust28a.rs`.
pub const COMMANDS: &[&str] = &["open", "notify.open", "start", "serve", "checkup"];

/// `serve_port`'s default in `config.py`.
const DEFAULT_PORT: i64 = 8765;

/// Runs one of `COMMANDS`; None refuses (exit 64) and Python runs it.
pub fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    match name {
        "open" => open(args, ctx),
        "notify.open" => notify_open(args, ctx),
        "start" | "serve" | "checkup" => handoff(name, args),
        _ => None,
    }
}

fn outcome(stdout: String, code: i32) -> Option<Outcome> {
    Some(Outcome {
        stdout,
        stderr: String::new(),
        code,
        emit_event: true,
    })
}

/// `careerbrew open [--view V]`; `--report` refuses.
fn open(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    if args.text("report").is_some() {
        return None;
    }
    let view = args.text("view").unwrap_or("today");
    let (port, url) = running_url(ctx, view)?;
    if !server::open_browser(&url) {
        return outcome(
            format!(
                "could not open a browser here; run `careerbrew open` on the machine with your desktop (web app: http://127.0.0.1:{port}/)\n"
            ),
            1,
        );
    }
    let shown = if view.is_empty() { "today" } else { view };
    outcome(
        format!("opened the web app in your browser: http://127.0.0.1:{port}/#/{shown}\n"),
        0,
    )
}

/// `careerbrew notify open` with no id; an id marks it read first, so it refuses.
fn notify_open(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    if args.text("id").is_some() {
        return None;
    }
    let (_, url) = running_url(ctx, "notifications")?;
    if !server::open_browser(&url) {
        return outcome(
            "could not open a browser here; run `careerbrew notify open` on the machine with your desktop\n"
                .into(),
            1,
        );
    }
    outcome(
        "opened the web app in your browser: #/notifications\n".into(),
        0,
    )
}

/// The configured port and `server.app_url(port, view)`, only when the tracked
/// server already answers to the stored, unexpired token. None refuses: Python
/// then starts or replaces the server itself.
fn running_url(ctx: &Ctx, view: &str) -> Option<(i64, String)> {
    let vault = Context::from_env().ok()?;
    let port = serve_port(&vault)?;
    let day = ctx.root.join("day");
    let lock = day.join("web.lock");
    if !lock.is_file() {
        return None;
    }
    let fh = OpenOptions::new().append(true).open(&lock).ok()?;
    let _held = Held::exclusive(fh)?;
    let (tok, created) = token::stored_token(&vault)?;
    if token::now(&vault) >= token::expires(&vault, created) {
        return None;
    }
    let state = vault
        .store()
        .read_json(&day.join("web.json"), Canon::Map(Vec::new()), false)
        .ok()?;
    let sport = match field(&state, "port")? {
        Canon::Int(n) => u16::try_from(n.to_string().parse::<i64>().ok()?).ok()?,
        _ => return None,
    };
    if sport == 0 || !ping(sport, &tok) {
        return None;
    }
    let mut url = format!("http://127.0.0.1:{sport}/#token={tok}");
    if !view.is_empty() {
        let (base, frag) = url.split_once('#').unwrap_or((&url, ""));
        url = format!("{base}#/{}&{frag}", view.trim_matches('/'));
    }
    Some((port, url))
}

fn field<'a>(value: &'a Canon, key: &str) -> Option<&'a Canon> {
    match value {
        Canon::Map(items) => items
            .iter()
            .find(|(k, _)| matches!(k, Canon::Str(k) if k == key))
            .map(|(_, v)| v),
        _ => None,
    }
}

/// `int(config.get("serve_port"))`; a saved value other than a plain int refuses.
fn serve_port(vault: &Context) -> Option<i64> {
    let saved = token::settings(vault)?;
    match field(&saved, "serve_port") {
        None => Some(DEFAULT_PORT),
        Some(Canon::Int(n)) => n
            .to_string()
            .parse::<i64>()
            .ok()
            .filter(|p| (1024..=65535).contains(p)),
        Some(_) => None,
    }
}

/// `server._ping`: GET /api/ping with the token answers 200 and `{"ok": true}`.
fn ping(port: u16, tok: &str) -> bool {
    let Ok(mut stream) = TcpStream::connect_timeout(
        &std::net::SocketAddr::from(([127, 0, 0, 1], port)),
        Duration::from_secs(2),
    ) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    let request = format!(
        "GET /api/ping HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Careerbrew-Token: {tok}\r\nAccept-Encoding: identity\r\nConnection: close\r\n\r\n"
    );
    if stream.write_all(request.as_bytes()).is_err() {
        return false;
    }
    let mut answer = Vec::new();
    if stream.read_to_end(&mut answer).is_err() && answer.is_empty() {
        return false;
    }
    let text = String::from_utf8_lossy(&answer);
    let Some((head, body)) = text.split_once("\r\n\r\n") else {
        return false;
    };
    let status_ok = head
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .is_some_and(|code| code.starts_with('2'));
    let compact = body.split_whitespace().collect::<String>();
    status_ok && compact.contains("\"ok\":true")
}

/// An exclusive `flock` on `day/web.lock`, released on drop. A lock another
/// process holds refuses instead of waiting.
struct Held(File);

impl Held {
    fn exclusive(fh: File) -> Option<Self> {
        match fh.try_lock() {
            Ok(()) => Some(Held(fh)),
            Err(TryLockError::WouldBlock) | Err(TryLockError::Error(_)) => None,
        }
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

/// The argv Python's parser reads for one handoff route, rebuilt from the
/// parsed arguments; None refuses.
fn handoff_argv(name: &str, args: &Parsed) -> Option<Vec<String>> {
    let mut argv = vec![name.to_owned()];
    match name {
        "serve" => {
            let port = args.int("port").unwrap_or(DEFAULT_PORT);
            argv.push("--port".into());
            argv.push(port.to_string());
        }
        "start" => {
            for (dest, flag) in [
                ("no_watch", "--no-watch"),
                ("no_web", "--no-web"),
                ("no_refresh", "--no-refresh"),
            ] {
                if args.flag(dest) {
                    argv.push(flag.into());
                }
            }
        }
        "checkup" => {
            if args.flag("offline") {
                argv.push("--offline".into());
            }
        }
        _ => return None,
    }
    Some(argv)
}

/// The checkout's Python: `CAREERBREW_NATIVE_PYTHON`, else `.venv/bin/python`
/// in `CAREERBREW_NATIVE_REPO` (the console script sets it), else in the
/// checkout the binary was built from.
fn python() -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let path = match std::env::var("CAREERBREW_NATIVE_PYTHON") {
        Ok(p) if p.starts_with('/') => PathBuf::from(p),
        Ok(_) => return None,
        Err(_) => {
            let repo = match std::env::var("CAREERBREW_NATIVE_REPO") {
                Ok(repo) if repo.starts_with('/') => PathBuf::from(repo),
                Ok(_) => return None,
                Err(_) => PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")),
            };
            repo.join(".venv/bin/python")
        }
    };
    let meta = std::fs::metadata(&path).ok()?;
    (meta.is_file() && meta.permissions().mode() & 0o111 != 0).then_some(path)
}

/// Replaces this process with `python -m careerbrew <argv>`; returns None
/// (refuse, nothing printed) only when the hand-over cannot start.
fn handoff(name: &str, args: &Parsed) -> Option<Outcome> {
    use std::os::unix::process::CommandExt;
    let argv = handoff_argv(name, args)?;
    let python = python()?;
    let _failed = Command::new(python)
        .arg("-m")
        .arg("careerbrew")
        .args(argv)
        .env("CAREERBREW_NATIVE", "off")
        .env_remove("CAREERBREW_NATIVE_HANDOFF")
        .exec();
    None
}
//! Native CLI handlers owned by `rust-28a` (see `steps/mod.rs`).
//!
//! `open` and `notify open` with no id, when the tracked web app already runs
//! and answers to the stored token: the native binary checks it under
//! `day/web.lock`, as `server.start_background` does, and hands the signed-in
//! link to the browser (`BROWSER`, then the platform opener). Every case that
//! would start, stop or replace a server, write a notification, or open a run
//! page refuses (exit 64), and Python runs it.
use super::Ctx;
use crate::args::Parsed;
use crate::Outcome;
use careerbrew_vault::canon::Canon;
use careerbrew_vault::transfer::Context;
use careerbrew_web::{server, token};
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

/// The route keys this module serves. Each one must be routed `native` in
/// `config/native-routes.txt` and have a parity case in
/// `crates/cbcli/tests/step_rust28a.rs`.
pub const COMMANDS: &[&str] = &["open", "notify.open"];

/// `serve_port`'s default in `config.py`.
const DEFAULT_PORT: i64 = 8765;

/// Runs one of `COMMANDS`; None refuses (exit 64) and Python runs it.
pub fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    match name {
        "open" => open(args, ctx),
        "notify.open" => notify_open(args, ctx),
        _ => None,
    }
}

fn outcome(stdout: String, code: i32) -> Option<Outcome> {
    Some(Outcome {
        stdout,
        stderr: String::new(),
        code,
        emit_event: true,
    })
}

/// `careerbrew open [--view V]`; `--report` refuses.
fn open(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    if args.text("report").is_some() {
        return None;
    }
    let view = args.text("view").unwrap_or("today");
    let (port, url) = running_url(ctx, view)?;
    if !server::open_browser(&url) {
        return outcome(
            format!(
                "could not open a browser here; run `careerbrew open` on the machine with your desktop (web app: http://127.0.0.1:{port}/)\n"
            ),
            1,
        );
    }
    let shown = if view.is_empty() { "today" } else { view };
    outcome(
        format!("opened the web app in your browser: http://127.0.0.1:{port}/#/{shown}\n"),
        0,
    )
}

/// `careerbrew notify open` with no id; an id marks it read first, so it refuses.
fn notify_open(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    if args.text("id").is_some() {
        return None;
    }
    let (_, url) = running_url(ctx, "notifications")?;
    if !server::open_browser(&url) {
        return outcome(
            "could not open a browser here; run `careerbrew notify open` on the machine with your desktop\n"
                .into(),
            1,
        );
    }
    outcome(
        "opened the web app in your browser: #/notifications\n".into(),
        0,
    )
}

/// The configured port and `server.app_url(port, view)`, only when the tracked
/// server already answers to the stored, unexpired token. None refuses: Python
/// then starts or replaces the server itself.
fn running_url(ctx: &Ctx, view: &str) -> Option<(i64, String)> {
    let vault = Context::from_env().ok()?;
    let port = serve_port(&vault)?;
    let day = ctx.root.join("day");
    let lock = day.join("web.lock");
    if !lock.is_file() {
        return None;
    }
    let fh = OpenOptions::new().append(true).open(&lock).ok()?;
    let _held = Held::exclusive(fh)?;
    let (tok, created) = token::stored_token(&vault)?;
    if token::now(&vault) >= token::expires(&vault, created) {
        return None;
    }
    let state = vault
        .store()
        .read_json(&day.join("web.json"), Canon::Map(Vec::new()), false)
        .ok()?;
    let sport = match field(&state, "port")? {
        Canon::Int(n) => u16::try_from(n.to_string().parse::<i64>().ok()?).ok()?,
        _ => return None,
    };
    if sport == 0 || !ping(sport, &tok) {
        return None;
    }
    let mut url = format!("http://127.0.0.1:{sport}/#token={tok}");
    if !view.is_empty() {
        let (base, frag) = url.split_once('#').unwrap_or((&url, ""));
        url = format!("{base}#/{}&{frag}", view.trim_matches('/'));
    }
    Some((port, url))
}

fn field<'a>(value: &'a Canon, key: &str) -> Option<&'a Canon> {
    match value {
        Canon::Map(items) => items
            .iter()
            .find(|(k, _)| matches!(k, Canon::Str(k) if k == key))
            .map(|(_, v)| v),
        _ => None,
    }
}

/// `int(config.get("serve_port"))`; a saved value other than a plain int refuses.
fn serve_port(vault: &Context) -> Option<i64> {
    let saved = token::settings(vault)?;
    match field(&saved, "serve_port") {
        None => Some(DEFAULT_PORT),
        Some(Canon::Int(n)) => n
            .to_string()
            .parse::<i64>()
            .ok()
            .filter(|p| (1024..=65535).contains(p)),
        Some(_) => None,
    }
}

/// `server._ping`: GET /api/ping with the token answers 200 and `{"ok": true}`.
fn ping(port: u16, tok: &str) -> bool {
    let Ok(mut stream) = TcpStream::connect_timeout(
        &std::net::SocketAddr::from(([127, 0, 0, 1], port)),
        Duration::from_secs(2),
    ) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    let request = format!(
        "GET /api/ping HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Careerbrew-Token: {tok}\r\nAccept-Encoding: identity\r\nConnection: close\r\n\r\n"
    );
    if stream.write_all(request.as_bytes()).is_err() {
        return false;
    }
    let mut answer = Vec::new();
    if stream.read_to_end(&mut answer).is_err() && answer.is_empty() {
        return false;
    }
    let text = String::from_utf8_lossy(&answer);
    let Some((head, body)) = text.split_once("\r\n\r\n") else {
        return false;
    };
    let status_ok = head
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .is_some_and(|code| code.starts_with('2'));
    let compact = body.split_whitespace().collect::<String>();
    status_ok && compact.contains("\"ok\":true")
}

/// An exclusive `flock` on `day/web.lock`, released on drop. A lock another
/// process holds refuses instead of waiting.
struct Held(File);

impl Held {
    fn exclusive(fh: File) -> Option<Self> {
        match fh.try_lock() {
            Ok(()) => Some(Held(fh)),
            Err(TryLockError::WouldBlock) | Err(TryLockError::Error(_)) => None,
        }
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}
