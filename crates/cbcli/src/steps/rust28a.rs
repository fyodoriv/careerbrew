//! Native CLI handlers owned by `rust-28a` (see `steps/mod.rs`).
//!
//! `open` and `notify open` with no id: under `day/web.lock`, as
//! `server.start_background` does, the native binary reuses the tracked web
//! app when it answers to the stored token. If the port is free, it starts
//! the selected backend in the background and records its pid in `day/web.json`.
//! Then it hands the signed-in link to the browser
//! (`BROWSER`, then the platform opener). Rare cases refuse (exit 64) and
//! With no web token yet, it writes the first one as Python does, after
//! every refusal it can know. Python runs the rare cases: an expired,
//! unreadable or per-run token, a program on the port, a slow tracked server, a missing native build, a server that does not answer
//! in time, a notification id (marked read first), and a run page.
//!
//! `checkup --offline` runs natively for the usual personal run
//! (`rust28a_checkup.rs`); every other checkup hands over as below.
//!
//! `start --no-refresh` in a home that holds only what `init` writes is
//! served natively (`rust28a_start.rs`, steps `rust-28h` and `rust-28j`).
//! Every other `start`, and `checkup`, are long or streaming runs: the native
//! binary checks its arguments, then hands the process over (`exec`) to the
//! checkout's Python with `CAREERBREW_NATIVE=off`, so the watcher and the
//! checkup steps print live, to the same terminal, with the
//! same exit code. The console script starts these routes with inherited
//! streams (`console.NATIVE_HANDOFF`). A missing Python refuses (exit 64).
//!
//! `serve` replaces the CLI process with the configured native front when
//! it is built. Otherwise it hands over to Python. In both cases the pid
//! recorded by `server.start_background` stays the pid that listens.
use super::unowned::emit_fields;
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

#[path = "rust28a_start.rs"]
mod start;

#[path = "rust28a_checkup.rs"]
mod checkup;
pub(super) use checkup::decode_error;

/// The route keys this module serves. Each one must be routed `native` in
/// `config/native-routes.txt` and have a parity case in
/// `crates/cbcli/tests/step_rust28a.rs`.
pub const COMMANDS: &[&str] = &["open", "notify.open", "start", "checkup", "serve"];

/// This module's entry in `super::STEPS`, collected by `build.rs`.
pub const STEP: super::Step = super::Step {
    id: "rust-28a",
    commands: COMMANDS,
    run,
};

/// `serve_port`'s default in `config.py`.
const DEFAULT_PORT: i64 = 8765;

/// Runs one of `COMMANDS`; None refuses (exit 64) and Python runs it.
pub fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    match name {
        "open" => open(args, ctx),
        "notify.open" => notify_open(args, ctx),
        "start" => start::start(args, ctx).or_else(|| handoff(name, args)),
        "checkup" => checkup::run(args, ctx).or_else(|| handoff(name, args)),
        "serve" => serve(args, ctx),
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
    let (port, url) = match running_url(ctx, view) {
        Ok(running) => running,
        Err(Failed::Refused(why)) => return ctx.python_error("open", "runtimeerror", &why),
        Err(_) => return None,
    };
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

/// `careerbrew notify open [id]`. An id is marked read before the browser
/// opens. Every refusal comes before that write; the web app starts first,
/// so a server that cannot start leaves the notification unread for Python.
fn notify_open(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let id = args.text("id");
    if let Some(id) = id {
        super::rust14::readable(ctx, id)?;
    }
    // `say` redacts the printed id; a list Rust cannot read is Python's.
    let terms = ctx.say_terms()?;
    let view = id.map_or_else(
        || "notifications".to_owned(),
        |id| format!("notifications/{id}"),
    );
    let running = running_url(ctx, &view);
    if matches!(running, Err(Failed::HandOver | Failed::TimedOut)) {
        return None;
    }
    // Python marks the notification read before it starts the web app.
    if let Some(id) = id {
        careerbrew_live::notify::act(&ctx.root, id, "read", "cli", None).ok()?;
    }
    let url = match running {
        Ok((_, url)) => url,
        Err(Failed::Refused(why)) => return ctx.python_error("notify.open", "runtimeerror", &why),
        Err(_) => return None,
    };
    let (line, code) = if server::open_browser(&url) {
        (format!("opened the web app in your browser: #/{view}\n"), 0)
    } else {
        let again = id.map_or_else(String::new, |id| format!(" {id}"));
        let line = format!("could not open a browser here; run `careerbrew notify open{again}` on the machine with your desktop\n");
        (line, 1)
    };
    super::said(outcome(line, code)?, &terms, super::Said::One)
}

/// The configured port and `server.app_url(port, view)`. Under `day/web.lock`
/// it reuses the tracked server when it answers to the stored, unexpired
/// token, and otherwise starts one as `server.start_background` does: the
/// chosen front or Python server, detached, with stderr in `logs/web.log`
/// and its pid stored in `day/web.json` before the wait. None refuses when
/// Python must refresh or adopt a token, handle a slow tracked process or
/// find who owns the port. It also refuses an unavailable launcher or a
/// server that did not answer within the wait (the
/// child is stopped and `day/web.json` cleared first, as Python does).
fn running_url(ctx: &Ctx, view: &str) -> Result<(i64, String), Failed> {
    let mut failed = Failed::HandOver;
    running_url_into(ctx, view, &mut failed).ok_or(failed)
}

/// Why there is no running web app.
pub(super) enum Failed {
    /// Python runs the whole command.
    HandOver,
    /// A server was started and did not answer within the wait.
    TimedOut,
    /// The port cannot be used; the message is Python's.
    Refused(String),
}

/// `running_url` for the start.
pub(super) fn start_url(ctx: &Ctx) -> Result<(i64, String), Failed> {
    running_url(ctx, "")
}

fn running_url_into(ctx: &Ctx, view: &str, failed: &mut Failed) -> Option<(i64, String)> {
    let vault = Context::from_env().ok()?;
    let port = serve_port(&vault)?;
    let day = ctx.root.join("day");
    std::fs::create_dir_all(&day).ok()?;
    let lock = day.join("web.lock");
    let fh = OpenOptions::new()
        .append(true)
        .create(true)
        .open(&lock)
        .ok()?;
    let _held = Held::exclusive(fh)?;
    let mut expired = false;
    let stored = match token::stored_token(&vault) {
        Some((tok, created)) => {
            expired = token::now(&vault) >= token::expires(&vault, created);
            Some(tok)
        }
        // A token file that does not read is never overwritten here.
        None if std::fs::symlink_metadata(token::web_token_path(&ctx.root)).is_ok() => return None,
        None => None,
    };
    let state_path = day.join("web.json");
    let state = vault
        .store()
        .read_json(&state_path, Canon::Map(Vec::new()), false)
        .ok()?;
    let sport = match field(&state, "port") {
        None | Some(Canon::Null) => 0,
        Some(Canon::Int(n)) => u16::try_from(n.to_string().parse::<i64>().ok()?).ok()?,
        Some(_) => return None,
    };
    let spid = match field(&state, "pid") {
        None | Some(Canon::Null) => 0,
        Some(Canon::Int(n)) => n.to_string().parse::<i64>().ok()?,
        Some(_) => return None,
    };
    // With no token yet, a tracked server or an old per-run token in
    // `day/web.json` (Python adopts it) stays Python's.
    if stored.is_none() && (sport != 0 || field(&state, "token").is_some()) {
        return None;
    }
    // `server._token`: a token past `web_token_max_days` is renewed first.
    // A running server reads the new one from the file.
    let stored = if expired {
        // A hand-over comes before the first write: with no tracked server
        // listening, one must be able to start.
        if !(sport != 0 && spid != 0 && listening_pids(sport).contains(&spid)) {
            let port16 = u16::try_from(port).ok()?;
            background_serve_command(&vault, ctx, port16)?;
        }
        Some(write_token(&vault, &ctx.root, "age")?)
    } else {
        stored
    };
    // A busy machine can make the tracked server slow: while its pid still
    // listens, wait as long as Python does, so open tabs keep their server.
    let reused = stored.as_ref().filter(|tok| {
        sport != 0
            && (ping(sport, tok, 2)
                || (spid != 0 && listening_pids(sport).contains(&spid) && ping(sport, tok, 10)))
    });
    let mut url = if let Some(tok) = reused {
        format!("http://127.0.0.1:{sport}/#token={tok}")
    } else {
        let port16 = u16::try_from(port).ok()?;
        // Every refusal that can be known comes before a stop or a write.
        background_serve_command(&vault, ctx, port16)?;
        // The port setting changed: stop the old server too.
        if sport != 0
            && sport != port16
            && listening_pids(sport).contains(&spid)
            && runs_serve(spid)
        {
            stop_servers(ctx, &[spid], sport);
        }
        let tracked = if sport == port16 { spid } else { 0 };
        if let Err(why) = clear_port(ctx, port16, tracked) {
            *failed = Failed::Refused(why);
            return None;
        }
        let tok = match stored {
            Some(tok) => tok,
            None => write_token(&vault, &ctx.root, "first")?,
        };
        let mut timed_out = false;
        let url = start_server(&vault, ctx, &state_path, port16, &tok, &mut timed_out);
        if url.is_none() && timed_out {
            *failed = Failed::TimedOut;
        }
        url?
    };
    if !view.is_empty() {
        let (base, frag) = url.split_once('#').unwrap_or((&url, ""));
        url = format!("{base}#/{}&{frag}", view.trim_matches('/'));
    }
    Some((port, url))
}

/// `server._write_token(token_urlsafe(32), reason)`; never printed.
fn write_token(vault: &Context, root: &std::path::Path, reason: &str) -> Option<String> {
    let tok = server::token_urlsafe();
    let created = token::local_now(vault)
        .format("%Y-%m-%dT%H:%M:%S%:z")
        .to_string();
    let text = |value: &str| Canon::Str(value.to_owned());
    vault
        .store()
        .write_json(
            &token::web_token_path(root),
            &Canon::Map(vec![
                (text("token"), text(&tok)),
                (text("created"), text(&created)),
            ]),
        )
        .ok()?;
    emit_fields(root, "web.token", &[("status", text(reason))]);
    Some(tok)
}

/// `server.START_WAIT_SECONDS`.
const START_WAIT: Duration = Duration::from_secs(20);

/// The start half of `server.start_background` for the selected backend.
fn start_server(
    vault: &Context,
    ctx: &Ctx,
    state_path: &std::path::Path,
    port: u16,
    tok: &str,
    timed_out: &mut bool,
) -> Option<String> {
    use std::os::unix::process::CommandExt;
    use std::process::Stdio;
    let mut cmd = background_serve_command(vault, ctx, port)?;
    let logs = ctx.root.join("logs");
    std::fs::create_dir_all(&logs).ok()?;
    let log = OpenOptions::new()
        .append(true)
        .create(true)
        .open(logs.join("web.log"))
        .ok()?;
    extern "C" {
        fn setsid() -> std::ffi::c_int;
    }
    cmd.env_remove("CAREERBREW_SERVE_TOKEN")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(log);
    // SAFETY: setsid is async-signal-safe; it runs in the child between fork
    // and exec, as Python's `start_new_session=True` does.
    unsafe {
        cmd.pre_exec(|| {
            if setsid() == -1 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let mut child = cmd.spawn().ok()?;
    let pair = |pid: i64| {
        Canon::Map(vec![
            (Canon::Str("pid".into()), Canon::Int(pid.into())),
            (
                Canon::Str("port".into()),
                Canon::Int(i64::from(port).into()),
            ),
        ])
    };
    if vault
        .store()
        .write_json(state_path, &pair(i64::from(child.id())))
        .is_err()
    {
        let _ = child.kill();
        let _ = child.wait();
        return None;
    }
    let deadline = std::time::Instant::now() + START_WAIT;
    while std::time::Instant::now() < deadline {
        if matches!(child.try_wait(), Ok(Some(_))) {
            break;
        }
        if ping(port, tok, 1) {
            return Some(format!("http://127.0.0.1:{port}/#token={tok}"));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let _ = child.kill();
    let _ = child.wait();
    let _ = vault
        .store()
        .write_json(state_path, &Canon::Map(Vec::new()));
    *timed_out = true;
    None
}

/// `server.stop_untracked(port)`: stops the careerbrew servers of this user on
/// `port` that nothing tracks, and the `tracked` one that no longer answers
/// (0 for none). Err says why the port stays taken.
fn clear_port(ctx: &Ctx, port: u16, tracked: i64) -> Result<(), String> {
    let own = i64::from(std::process::id());
    let holders: Vec<i64> = listening_pids(port)
        .into_iter()
        .filter(|pid| *pid != own)
        .collect();
    if !holders.is_empty() {
        let answers = answers_as_careerbrew(port);
        // SAFETY: getuid has no preconditions.
        let user = unsafe { libc::getuid() }.to_string();
        let mine = lsof_pids(&["-a", "-u", &user, &format!("-iTCP:{port}")]);
        let (ours, others): (Vec<i64>, Vec<i64>) = holders.into_iter().partition(|pid| {
            (answers || *pid == tracked) && mine.contains(pid) && runs_serve(*pid)
        });
        if !others.is_empty() {
            let pids: Vec<String> = others.iter().map(i64::to_string).collect();
            return Err(format!(
                "the web app cannot start on port {port}: pid {} uses it and is not a careerbrew server (fix: careerbrew config set serve_port <free port>, or stop that program)",
                pids.join(", ")
            ));
        }
        stop_servers(ctx, &ours, port);
    }
    // `lsof` may be missing from PATH, or the holder another user's. The
    // server's own socket options: a closed connection of the stopped server
    // does not hold the port.
    server::bind(port).map(drop).map_err(|_| start_failed(port))
}

/// Stops these careerbrew servers and writes Python's `web.untracked` row.
fn stop_servers(ctx: &Ctx, pids: &[i64], port: u16) {
    stop_pids(pids, port);
    emit_fields(
        &ctx.root,
        "web.untracked",
        &[
            ("status", Canon::Str("stopped".into())),
            ("count", Canon::Int(pids.len().into())),
        ],
    );
}

/// Python's message for a server that did not answer on `port`.
pub(super) fn start_failed(port: impl std::fmt::Display) -> String {
    format!("the web app did not start on port {port}: another program may use it (fix: careerbrew config set serve_port <free port>, or stop the other one)")
}

/// `server.is_careerbrew_server`: the process runs a careerbrew `serve`.
fn runs_serve(pid: i64) -> bool {
    let command = match std::fs::read(format!("/proc/{pid}/cmdline")) {
        Ok(raw) => String::from_utf8_lossy(&raw).replace('\0', " "),
        // macOS has no `/proc`.
        Err(_) => Command::new("/bin/ps")
            .args(["-o", "command=", "-p", &pid.to_string()])
            .output()
            .map(|out| String::from_utf8_lossy(&out.stdout).into_owned())
            .unwrap_or_default(),
    };
    let words: Vec<_> = command.split_whitespace().collect();
    words.windows(2).any(|pair| {
        let name = pair[0].rsplit('/').next().unwrap_or_default();
        pair[1] == "serve" && matches!(name, "careerbrew" | "careerbrew-native" | "web-component")
    })
}

/// The answer every careerbrew server gives a ping with no token.
fn answers_as_careerbrew(port: u16) -> bool {
    exchange(port, "", 2)
        .is_some_and(|(code, body)| code == "401" && body.contains("missing or wrong token"))
}

/// `server._stop`: SIGTERM, then SIGKILL, until none of `pids` listens.
fn stop_pids(pids: &[i64], port: u16) {
    for signal in ["-TERM", "-KILL"] {
        for pid in pids {
            let _ = Command::new("/bin/kill")
                .args([signal, &pid.to_string()])
                .output();
        }
        for _ in 0..30 {
            let held = listening_pids(port);
            if !pids.iter().any(|pid| held.contains(pid)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

/// `server.listening_pids`: pids that listen on TCP `port` (lsof); empty
/// when lsof is missing or finds none.
fn listening_pids(port: u16) -> Vec<i64> {
    lsof_pids(&[&format!("-iTCP:{port}")])
}

fn lsof_pids(select: &[&str]) -> Vec<i64> {
    let Ok(out) = Command::new("lsof")
        .args(["-nP", "-t"])
        .args(select)
        .arg("-sTCP:LISTEN")
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
    else {
        return Vec::new();
    };
    let mut pids: Vec<i64> = String::from_utf8_lossy(&out.stdout)
        .split_whitespace()
        .filter(|x| x.bytes().all(|b| b.is_ascii_digit()))
        .filter_map(|x| x.parse().ok())
        .collect();
    pids.sort_unstable();
    pids.dedup();
    pids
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
fn ping(port: u16, tok: &str, secs: u64) -> bool {
    exchange(port, tok, secs).is_some_and(|(code, body)| {
        code.starts_with('2')
            && body
                .split_whitespace()
                .collect::<String>()
                .contains("\"ok\":true")
    })
}

/// One `GET /api/ping`: the status code and the body.
fn exchange(port: u16, tok: &str, secs: u64) -> Option<(String, String)> {
    let Ok(mut stream) = TcpStream::connect_timeout(
        &std::net::SocketAddr::from(([127, 0, 0, 1], port)),
        Duration::from_secs(secs),
    ) else {
        return None;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(secs)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(secs)));
    let request = format!(
        "GET /api/ping HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Careerbrew-Token: {tok}\r\nAccept-Encoding: identity\r\nConnection: close\r\n\r\n"
    );
    if stream.write_all(request.as_bytes()).is_err() {
        return None;
    }
    let mut answer = Vec::new();
    if stream.read_to_end(&mut answer).is_err() && answer.is_empty() {
        return None;
    }
    let text = String::from_utf8_lossy(&answer);
    let (head, body) = text.split_once("\r\n\r\n")?;
    let code = head.lines().next()?.split_whitespace().nth(1)?;
    Some((code.to_owned(), body.to_owned()))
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
        "serve" => {
            argv.push("--port".into());
            argv.push(args.int("port").unwrap_or(DEFAULT_PORT).to_string());
        }
        _ => return None,
    }
    Some(argv)
}

fn checkout_root() -> Option<PathBuf> {
    match std::env::var("CAREERBREW_NATIVE_REPO") {
        Ok(repo) if repo.starts_with('/') => Some(PathBuf::from(repo)),
        Ok(_) => None,
        Err(_) => Some(PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))),
    }
}

/// The checkout's Python: `CAREERBREW_NATIVE_PYTHON`, else `.venv/bin/python`
/// in `CAREERBREW_NATIVE_REPO` (the console script sets it), else in the
/// checkout the binary was built from.
fn python() -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let path = match std::env::var("CAREERBREW_NATIVE_PYTHON") {
        Ok(p) if p.starts_with('/') => PathBuf::from(p),
        Ok(_) => return None,
        Err(_) => checkout_root()?.join(".venv/bin/python"),
    };
    let meta = std::fs::metadata(&path).ok()?;
    (meta.is_file() && meta.permissions().mode() & 0o111 != 0).then_some(path)
}

/// `python()` for other step modules: the interpreter Python's
/// `sys.executable` names in a checkout install.
pub(crate) fn checkout_python() -> Option<PathBuf> {
    python()
}

fn serve(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    use std::os::unix::process::CommandExt;

    let port = args.int("port").unwrap_or(DEFAULT_PORT);
    if let Some(mut front) = native_serve_command(port, ctx) {
        let _ = front.exec();
    }
    serve_here(port, ctx);
    handoff("serve", args).or_else(|| cannot_serve(port, ctx))
}

/// The Rust server could not start and no interpreter takes over: say why,
/// for a web app that is not built (Python's words) or a taken port.
fn cannot_serve(port: i64, ctx: &Ctx) -> Option<Outcome> {
    let vault = Context::from_env().ok()?;
    let wanted = vault.root == ctx.root && rust_server(&token::settings(&vault)?)?;
    if !wanted {
        return None;
    }
    if !checkout_root()?.join("web/dist/index.html").is_file() {
        return outcome(
            "web app not built: cd web && npm ci && npm run build\n".into(),
            1,
        );
    }
    server::bind(u16::try_from(port).ok()?)
        .is_err()
        .then_some(())?;
    outcome(
        format!("port {port} is taken by another program (fix: stop it, or careerbrew config set serve_port <free port>)\n"),
        1,
    )
}

/// Whether the saved settings name the Rust server. An unset `web_server` is
/// Python (#1499 changes that). None refuses a value Python must report.
fn rust_server(saved: &Canon) -> Option<bool> {
    match field(saved, "web_server") {
        None | Some(Canon::Null) => Some(false),
        Some(Canon::Str(value)) if value == "native" => Some(true),
        Some(Canon::Str(value)) if value == "python" => Some(false),
        Some(_) => None,
    }
}

/// A saved `web_server: native` with `CAREERBREW_WEB_BIN` set names a
/// separate front, which then has to work, as in Python.
fn front_named(saved: &Canon) -> bool {
    matches!(field(saved, "web_server"), Some(Canon::Str(value)) if value == "native")
        && std::env::var_os("CAREERBREW_WEB_BIN").is_some_and(|bin| !bin.is_empty())
}

/// `careerbrew serve` in this process (`server.run`). It returns only when
/// Python must serve: `web_server` python, team defaults, a named front that
/// does not run, or a port this process cannot take (Python prints that
/// error).
fn serve_here(port: i64, ctx: &Ctx) -> Option<()> {
    use std::io::IsTerminal;

    let vault = Context::from_env().ok()?;
    if vault.root != ctx.root || ctx.team_defaults_present() {
        return None;
    }
    let saved = token::settings(&vault)?;
    if !rust_server(&saved)? || front_named(&saved) {
        return None;
    }
    let dist = checkout_root()?.join("web/dist");
    if !dist.join("index.html").is_file() {
        return None;
    }
    let listener = server::bind(u16::try_from(port).ok()?).ok()?;
    let port = listener.local_addr().ok()?.port();
    let pinned = std::env::var("CAREERBREW_SERVE_TOKEN")
        .ok()
        .filter(|t| !t.is_empty());
    // A background start holds day/web.lock while it waits for this server:
    // read the token it wrote, and take the lock only to make a new one.
    let stored = token::stored_token(&vault)
        .filter(|(_, created)| token::now(&vault) < token::expires(&vault, *created));
    let state = std::sync::Arc::new(server::State::new(vault, port, pinned.clone(), dist));
    let tok = match pinned.or(stored.map(|(tok, _)| tok)) {
        Some(tok) => tok,
        None => {
            let tok = state.web_token();
            // A token that was not saved signs nobody in: Python says why.
            token::stored_token(&state.ctx)?;
            tok
        }
    };
    if let Some(python) = python() {
        state.handler_on_demand(python);
    }
    let base = format!("http://127.0.0.1:{port}/");
    let mut out = std::io::stdout();
    // The sign-in link with its token: only in your own terminal.
    let first = if out.is_terminal() {
        format!("careerbrew web app: {base}#token={tok}")
    } else {
        format!("careerbrew web app: {base} (sign in with `careerbrew open`; the link with its token prints only in a terminal)")
    };
    let _ = writeln!(
        out,
        "{first}\nlocal only (127.0.0.1); the token stays until `careerbrew web rotate-token` or web_token_max_days. Ctrl-C stops it."
    )
    .and_then(|()| out.flush());
    // Python ends with 0 on Ctrl-C and by the signal on SIGTERM.
    server::exit_on_signals(&[2]);
    state.start_asks_warmer();
    server::run(listener, state);
    std::process::exit(0)
}

fn background_serve_command(vault: &Context, ctx: &Ctx, port: u16) -> Option<Command> {
    let saved = token::settings(vault)?;
    let port_text = port.to_string();
    let mut command = if rust_server(&saved)? && !ctx.team_defaults_present() {
        if front_named(&saved) {
            return native_serve_command(i64::from(port), ctx);
        }
        // This binary is the server (`serve_here`). With no built web app
        // Python starts instead.
        if !checkout_root()?.join("web/dist/index.html").is_file() {
            return None;
        }
        Command::new(std::env::current_exe().ok()?)
    } else {
        let mut python = Command::new(python()?);
        python.args(["-m", "careerbrew"]);
        python
    };
    command.args(["serve", "--port", &port_text]);
    Some(command)
}

fn native_serve_command(port: i64, ctx: &Ctx) -> Option<Command> {
    use std::os::unix::fs::PermissionsExt;

    let vault = Context::from_env().ok()?;
    if vault.root != ctx.root || ctx.team_defaults_present() {
        return None;
    }
    let saved = token::settings(&vault)?;
    if !matches!(field(&saved, "web_server"), Some(Canon::Str(value)) if value == "native") {
        return None;
    }
    let port = u16::try_from(port).ok()?.to_string();
    let binary = PathBuf::from(std::env::var_os("CAREERBREW_WEB_BIN")?)
        .canonicalize()
        .ok()?;
    let meta = std::fs::metadata(&binary).ok()?;
    if !meta.is_file() || meta.permissions().mode() & 0o111 == 0 {
        return None;
    }
    let dist = checkout_root()?.join("web/dist");
    if !dist.join("index.html").is_file() {
        return None;
    }
    let mut front = Command::new(binary);
    front
        .args(["serve", "--port", &port])
        .arg("--python")
        .arg(python()?)
        .arg("--dist")
        .arg(dist)
        .env("CAREERBREW_HOME", &ctx.root)
        // The front starts its own Python handler for forwarded routes.
        .env("CAREERBREW_NATIVE", "off")
        .env_remove("CAREERBREW_NATIVE_HANDOFF");
    Some(front)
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
