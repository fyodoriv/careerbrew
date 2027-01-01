//! Native CLI handlers owned by `rust-28a` (see `steps/mod.rs`).
//!
//! `open` and `notify open` with no id: under `day/web.lock`, as
//! `server.start_background` does, the native binary reuses the tracked web
//! app when it answers to the stored token. If the port is free, it starts
//! the Rust server in the background and records its pid in `day/web.json`.
//! It is the only web server: a server an older version started is named on
//! stderr, stopped once the new one answers, and replaced (#1952).
//! Then it hands the signed-in link to the browser
//! (`BROWSER`, then the platform opener).
//! With no web token, or one that does not fit, it writes one as Python does,
//! or adopts the per-run token `day/web.json` held. `open` hands nothing to
//! Python (#1952): where it cannot go on it refuses. The sentence names a
//! missing key, a token file that does not read, the saved web state or the
//! notification file; other settings that do not read get a general one. A new
//! server that fails to launch, save its state or respond ends the command
//! here.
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
//! `serve` is the web server, or replaces the CLI process with the front
//! `CAREERBREW_WEB_BIN` names, so the tracked pid stays the one that listens.
use super::unowned::emit_fields;
use super::Ctx;
use crate::args::Parsed;
use crate::Outcome;
pub(super) use careerbrew_setup::scan::checkout_root;
use careerbrew_vault::canon::Canon;
use careerbrew_vault::transfer::Context;
use careerbrew_web::{server, token};
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

#[path = "rust28a_start.rs"]
mod start;
pub(in crate::steps) use start::evidence_source;
pub use start::{run_watcher, watch_turn_with_notifier};
pub(super) use start::{watch_on, watch_once};

#[path = "rust28a_checkup.rs"]
mod checkup;
pub(super) use checkup::pushable;
#[path = "rust28a_refresh.rs"]
mod refresh;

/// Validate project inputs during planning. Only a rebuild performs reads.
pub(super) fn watch_refresh(ctx: &super::Ctx, write: bool) -> Option<()> {
    let vault = super::rust24::vault_context()?;
    let every = super::rust24::load_projects(&vault.store(), &ctx.root)?;
    refresh_records(ctx, &vault, every, write)
}

/// The checks of that refresh on records not saved yet; it writes nothing.
pub(super) fn refresh_serves(
    ctx: &super::Ctx,
    every: Vec<(String, careerbrew_vault::canon::Canon)>,
) -> Option<()> {
    refresh_records(ctx, &super::rust24::vault_context()?, every, false)
}

fn refresh_records(
    ctx: &super::Ctx,
    vault: &careerbrew_vault::transfer::Context,
    every: Vec<(String, careerbrew_vault::canon::Canon)>,
    write: bool,
) -> Option<()> {
    let policy = careerbrew_setup::plugins::effective_policy().ok()?;
    let reading = super::rust24::project_reading(ctx, &policy)?;
    let now = super::rust18::py_now_utc(ctx)?;
    let allowed = policy["agent_may_read_business"] == true;
    if write {
        refresh::plan(ctx, vault, &reading, now, allowed, every)?.apply(ctx)?;
    } else {
        let mut every = every;
        super::rust28absorb::normalize_for_add(&mut every, false)?;
        refresh::prepare_jobs(
            ctx,
            vault,
            &reading,
            now,
            allowed,
            &every,
            &now.naive_utc().date().to_string(),
        )?;
    }
    Some(())
}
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
        "open" => open(name, args, ctx).or_else(|| refused(CANNOT_OPEN)),
        "notify.open" => {
            let clicked = take_click();
            let opened = open(name, args, ctx).or_else(|| refused(CANNOT_OPEN));
            if let Some(notifier) = clicked {
                if opened.as_ref().is_some_and(|out| out.code != 0) {
                    let target = args.text("id").unwrap_or_default();
                    // The command already ends with the error.
                    let _ =
                        careerbrew_live::notify::report_open_failure(&ctx.root, &notifier, target);
                }
            }
            opened
        }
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

/// The notifier whose click runs this command. It is read once and removed, so
/// the web server this command starts does not inherit it.
fn take_click() -> Option<String> {
    let notifier = std::env::var(careerbrew_live::notify::CLICK_ENV).ok();
    std::env::remove_var(careerbrew_live::notify::CLICK_ENV);
    notifier.filter(|path| !path.is_empty())
}

/// `careerbrew open [--view V]`, `careerbrew open --report R` and
/// `careerbrew notify open [id]`. A notification id is marked read before
/// the browser opens, also when the web app then fails to start, as in Python.
/// Every refusal comes before that write.
fn open(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let notify = name == "notify.open";
    // Python reads an empty id as none.
    let id = if notify {
        args.text("id").filter(|id| !id.is_empty())
    } else {
        None
    };
    // Before anything else: a start would fail at the token write instead.
    if let Some(said) = missing_key(&Context::from_env().ok()?) {
        return Some(said);
    }
    if let Some(report) = args.text("report").filter(|r| !notify && !r.is_empty()) {
        return open_report(ctx, report);
    }
    if let Some(id) = id {
        if super::rust14::readable(ctx, id).is_none() {
            if super::rust14::unknown_notification(ctx, id) != Some(true) {
                return refused(NOTIFICATIONS);
            }
            // Python marks it read first, which names the unknown id.
            let terms = match open_terms(ctx) {
                Ok(terms) => terms,
                Err(why) => return refused(&why),
            };
            let error = careerbrew_live::notify::act(&ctx.root, id, "read", "cli", None).err()?;
            let mut out = super::rust14::cli_error(ctx, name, "notifyerror", &error.message);
            out.stdout = crate::say_lines(&out.stdout, &terms);
            return Some(out);
        }
    }
    let view = match id {
        Some(id) => format!("notifications/{id}"),
        None if notify => "notifications".to_owned(),
        None => args.text("view").unwrap_or("today").to_owned(),
    };
    // Prepare the error path before starting a child. Reading terms after
    // the wait could fail and send a second start to Python.
    let terms = match open_terms(ctx) {
        Ok(terms) => terms,
        Err(why) => return refused(&why),
    };
    let Some(start) = started(ctx, &view) else {
        return cannot_start(ctx);
    };
    let (port, url) = match start {
        Ok(found) => found,
        Err(why) => {
            // Python marks the notification read before it finds the port held.
            if let Some(id) = id {
                // Nothing is handed over after this mark.
                let _ = careerbrew_live::notify::act(&ctx.root, id, "read", "cli", None);
            }
            return Some(start_error(ctx, name, &why, &terms));
        }
    };
    if notify {
        return notify_open(ctx, id, &view, &url, &terms);
    }
    // The desktop panel shows the app in its own browser: start or reuse the
    // server, open nothing, and print no token.
    if desktop() {
        return outcome(format!("http://127.0.0.1:{port}/\n"), 0);
    }
    if !server::open_browser(&url) {
        return outcome(
            format!(
                "could not open a browser here; run `careerbrew open` on the machine with your desktop (web app: http://127.0.0.1:{port}/)\n"
            ),
            1,
        );
    }
    let shown = if view.is_empty() { "today" } else { &view };
    let line = format!("opened the web app in your browser: http://127.0.0.1:{port}/#/{shown}");
    let shown = careerbrew_policy::outputs::redact(&line, &terms);
    outcome(format!("{shown}\n"), 0)
}

const NOTIFICATIONS: &str = "day/notifications.json or a notify setting cannot be read, so fix or restore that file and try again.";
const BROKEN_TOKEN: &str =
    "day/web-token.json cannot be read, so delete it and try again; open tabs must sign in again.";
const CANNOT_OPEN: &str = "The web app cannot open because a saved setting, term list, notification or web state file cannot be read, so check `careerbrew config` and logs/web.log, and try again.";
const NO_SERVER: &str = "No web server can start here, so run `uv sync`, build the web app with `cd web && npm ci && npm run build`, and try again. If you renamed the web server, set CAREERBREW_WEB_BIN to its current path.";

/// Names `day/web.json` with its data folder, private terms hidden. With no
/// term list, the folder stays out.
fn saved_server(root: &std::path::Path) -> String {
    let terms =
        crate::say_terms(root).or_else(|| careerbrew_setup::redaction::terms_or_reason(root).ok());
    let file = match terms {
        Some(terms) => {
            careerbrew_policy::outputs::redact(&root.join("day/web.json").to_string_lossy(), &terms)
        }
        None => "day/web.json".to_owned(),
    };
    format!("The saved web server does not fit your settings or cannot be read, so delete {file} and try again; open tabs must sign in again.")
}
const UNREADABLE_PAGES: &str = "A saved run page or the serve_port setting cannot be read, so check out/reports and `careerbrew config`, and try again.";

/// The terms `say` redacts, or why there is none. Python's order of two terms
/// of the same length is random, so terms that could overlap are no reason to
/// stop here.
fn open_terms(ctx: &Ctx) -> Result<Vec<String>, String> {
    match crate::say_terms(&ctx.root) {
        Some(terms) => Ok(terms),
        None => careerbrew_setup::redaction::terms_or_reason(&ctx.root),
    }
}

fn refused(why: &str) -> Option<Outcome> {
    Some(Outcome {
        stdout: format!("error: {why}\n"),
        stderr: String::new(),
        code: 2,
        emit_event: false,
    })
}

/// Sealed data and no key: Python's sentence for it.
pub(super) fn missing_key_text(vault: &Context) -> Option<String> {
    vault.missing_key_with_sealed_data().then(|| {
        format!(
            "the key at {} is missing but data files are encrypted (fix: restore the key from your password manager)",
            vault.key_file.display()
        )
    })
}

fn missing_key(vault: &Context) -> Option<Outcome> {
    refused(&missing_key_text(vault)?)
}

/// An unreadable token stops open. Startup replaces it under the web lock.
fn token_broken(vault: &Context, root: &std::path::Path) -> bool {
    let path = token::web_token_path(root);
    std::fs::symlink_metadata(&path).is_ok()
        && (std::fs::metadata(&path).is_err()
            || vault
                .store()
                .read_json(&path, Canon::Map(Vec::new()), true)
                .is_err())
}

/// The fix for a web file that does not read, for a start that leaves the web
/// step out.
pub(super) fn broken_web_file(vault: &Context, root: &std::path::Path) -> Option<String> {
    if token_broken(vault, root) {
        return Some(BROKEN_TOKEN.to_owned());
    }
    vault
        .store()
        .read_json(&root.join("day/web.json"), Canon::Null, false)
        .is_err()
        .then(|| saved_server(root))
}

/// No server can be reused or started: say what to fix.
fn cannot_start(ctx: &Ctx) -> Option<Outcome> {
    let vault = Context::from_env().ok()?;
    if vault.root != ctx.root {
        return None;
    }
    if token_broken(&vault, &ctx.root) {
        return refused(BROKEN_TOKEN);
    }
    let port = u16::try_from(serve_port(&vault)?).ok()?;
    let read = vault.store().read_json(
        &ctx.root.join("day/web.json"),
        Canon::Map(Vec::new()),
        false,
    );
    if read.is_err() {
        return refused(&saved_server(&ctx.root));
    }
    #[cfg(not(target_os = "linux"))]
    if let Err(why) = system_lsof() {
        return refused(why);
    }
    if background_serve_command(ctx, port).is_none() {
        return refused(&program_gone().unwrap_or_else(|| NO_SERVER.into()));
    }
    // A server could start, so the saved state stops it. Nothing is written
    // yet.
    refused(&saved_server(&ctx.root))
}

/// `Path.as_uri` for an absolute POSIX path: every byte but the unreserved
/// ones and `/` is percent-encoded.
fn file_uri(path: &str) -> String {
    use std::fmt::Write;
    let mut out = String::from("file://");
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || b"/_.-~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

/// `careerbrew open --report R`: the run page through the web app when it is
/// built, else the page file. A start that cannot happen says why, as plain
/// `open` does.
fn open_report(ctx: &Ctx, wanted: &str) -> Option<Outcome> {
    use crate::registry::Json;
    let terms = match open_terms(ctx) {
        Ok(terms) => terms,
        Err(why) => return refused(&why),
    };
    let say = |text: String, code| outcome(super::say_text(&text, &terms), code);
    let port = serve_port(&Context::from_env().ok()?);
    let root = super::unowned::shown_root(ctx)?;
    let pages = super::unowned::summaries(&super::unowned::reports_folder(ctx));
    let (Some(_), Some(pages)) = (port, pages) else {
        return refused(UNREADABLE_PAGES);
    };
    // `report.resolve`: `latest`, a page id, or a run name (its newest page).
    let text = |page: &Json, key: &str| page.get(key).and_then(Json::as_str).map(str::to_owned);
    let found = pages.iter().find(|page| {
        wanted == "latest"
            || text(&page.json, "id").as_deref() == Some(wanted)
            || text(&page.json, "run").as_deref() == Some(wanted)
    });
    let Some(id) = found.and_then(|page| text(&page.json, "id")) else {
        return say(
            format!("no run page {wanted} (see: careerbrew report list)"),
            1,
        );
    };
    let page = format!("{root}/out/reports/{id}.html");
    let url = if checkout_root()?.join("web/dist/index.html").is_file() {
        let Some(start) = started(ctx, &format!("reports/{id}")) else {
            return cannot_start(ctx);
        };
        match start {
            Ok((_, url)) => url,
            Err(why) => return Some(start_error(ctx, "open", &why, &terms)),
        }
    } else {
        file_uri(&page)
    };
    if !server::open_browser(&url) {
        return say(
            format!("could not open a browser here; open {page} on the machine with your desktop"),
            1,
        );
    }
    say(format!("opened run page {id} in your browser ({page})"), 0)
}

/// Set by `web/src/desktop/work.ts` around `careerbrew open`.
const DESKTOP_OPEN: &str = "CAREERBREW_DESKTOP_OPEN";

fn desktop() -> bool {
    std::env::var_os(DESKTOP_OPEN).is_some_and(|value| value == "1")
}

/// `say` redacts the printed id; the link keeps it.
fn notify_open(
    ctx: &Ctx,
    id: Option<&str>,
    view: &str,
    url: &str,
    terms: &[String],
) -> Option<Outcome> {
    if let Some(id) = id {
        // The server runs by now: say what the write itself said.
        if let Err(error) = careerbrew_live::notify::act(&ctx.root, id, "read", "cli", None) {
            let mut out =
                super::rust14::cli_error(ctx, "notify.open", "notifyerror", &error.message);
            out.stdout = crate::say_lines(&out.stdout, terms);
            return Some(out);
        }
    }
    let (line, code) = if server::open_browser(url) {
        (format!("opened the web app in your browser: #/{view}\n"), 0)
    } else {
        let again = id.map_or_else(String::new, |id| format!(" {id}"));
        let line = format!(
            "could not open a browser here; run `careerbrew notify open{again}` on the machine with your desktop\n"
        );
        (line, 1)
    };
    super::said(outcome(line, code)?, terms, super::Said::One)
}

/// False when the web app does not start or no browser opens.
pub(super) fn open_notification_view(ctx: &Ctx, view: &str) -> bool {
    matches!(started(ctx, view), Some(Ok((_, url))) if server::open_browser(&url))
}

/// The running web app's port and address for `view`. A start that failed or
/// a port another program holds is an error to print, not a refusal: Python
/// would start a second server.
fn started(ctx: &Ctx, view: &str) -> Option<Result<(i64, String), String>> {
    let mut failed = None;
    if let Some(found) = running_url(ctx, view, &mut failed, None) {
        return Some(Ok(found));
    }
    Some(Err(failed?))
}

fn start_error(ctx: &Ctx, name: &str, why: &str, terms: &[String]) -> Outcome {
    let mut error = super::rust14::cli_error(ctx, name, "runtimeerror", why);
    error.stdout = crate::say_lines(&error.stdout, terms);
    error
}

fn startup_message(port: i64) -> String {
    format!(
        "the web app did not start on port {port}: another program may use it (fix: careerbrew config set serve_port <free port>, or stop the other one)"
    )
}

/// Python treats any falsy JSON state as an empty server record.
pub(super) fn server_pairs(state: Canon) -> Option<Vec<(Canon, Canon)>> {
    match state {
        Canon::Map(pairs) => Some(pairs),
        other if !super::rust13::truthy(&other) => Some(Vec::new()),
        _ => None,
    }
}

/// Err holds the error to print; with none, Python runs the command.
pub(super) fn start_url(ctx: &Ctx, port: i64) -> Result<(i64, String), Option<String>> {
    let mut failed = None;
    running_url(ctx, "", &mut failed, Some(port)).ok_or(failed)
}

/// Reuse the tracked server or start one under `day/web.lock`. `failed` says
/// why the command ends here; it is set before the first write, so a later
/// failure cannot retry.
fn running_url(
    ctx: &Ctx,
    view: &str,
    failed: &mut Option<String>,
    startup_port: Option<i64>,
) -> Option<(i64, String)> {
    // Another writer can leave a token file readable (#2063).
    careerbrew_vault::store::keep_token_files_private(&ctx.root);
    let vault = Context::from_env().ok()?;
    let port = startup_port.or_else(|| serve_port(&vault))?;
    #[cfg(not(target_os = "linux"))]
    if let Err(why) = system_lsof() {
        *failed = Some(why.to_owned());
        return None;
    }
    // Every refusal that can be known comes before the first write. A token
    // that must be settled first is written under the lock, then checked.
    let settle = token::stored_token(&vault).is_none();
    if !settle {
        start::web_ready(&vault, ctx, port)?;
    }
    let day = ctx.root.join("day");
    std::fs::create_dir_all(&day).ok()?;
    let lock = day.join("web.lock");
    let fh = OpenOptions::new()
        .append(true)
        .create(true)
        .open(&lock)
        .ok()?;
    let _held = Held::exclusive(fh)?;
    if settle {
        if startup_port.is_none() && token_broken(&vault, &ctx.root) {
            return None;
        }
        settle_token(&vault, ctx, port, failed)?;
        // Settled: a later refusal is one again, not a failed start.
        *failed = None;
        start::web_ready(&vault, ctx, port)?;
    }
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
        // A hand-over comes before the first write: a server must be able to
        // start. The port is checked later, with the holder of that port.
        let port16 = u16::try_from(port).ok()?;
        background_serve_command(ctx, port16)?;
        let tok = write_token(&vault, &ctx.root, "age")?;
        // The token is written: from here a failure is an error, not a hand-over.
        *failed = Some(startup_message(i64::from(port16)));
        Some(tok)
    } else {
        stored
    };
    let answers = stored
        .as_ref()
        .filter(|tok| sport != 0 && tracked_answers(sport, spid, tok));
    if answers.is_none()
        && i64::from(sport) == port
        && sport != 0
        && spid > 0
        && answering_pids(sport).is_some_and(|pids| pids.contains(&spid))
        && !runs_serve(spid)
        && !runs_named_front(spid)
    {
        *failed = Some(format!(
            "the web app cannot start on port {sport}: pid {spid} cannot be proven yours, so it keeps running. If you renamed the web server, set CAREERBREW_WEB_BIN to its current path. Otherwise choose a free serve_port."
        ));
        return None;
    }
    // A server an older version started is replaced (#1499, #1952).
    let kind = field(&state, "kind");
    let other = answers.is_some() && other_server(kind, field(&state, "build"), sport, spid);
    if other {
        // `server.start_background`: nothing stops until the new server can
        // take the port and has started on a spare one (#1499).
        let tok = stored.as_deref()?;
        let port16 = u16::try_from(port).ok()?;
        let holders = listening_pids(port16);
        // Only this user's careerbrew servers can be cleared off the port.
        let mine = user_listeners(port16, &holders);
        if holders.iter().any(|pid| {
            *pid != spid
                && !(mine.as_ref().is_some_and(|pids| pids.contains(pid)) && runs_serve(*pid))
        }) || (port16 != sport && holders.is_empty() && server::bind(port16).is_err())
        {
            *failed = Some(format!(
                "port {port} is taken, so the web app stays on port {sport} (fix: careerbrew config set serve_port <free port>)"
            ));
            return None;
        }
        if let Some(why) = program_gone() {
            *failed = Some(why);
            return None;
        }
        if let Err(cause) = starts_on_a_spare_port(ctx, tok) {
            *failed = Some(format!(
                "the new web server does not start, so the old one keeps running (see {}){cause}",
                ctx.root.join("logs/web.log").display()
            ));
            return None;
        }
        let logs = ctx.root.join("logs");
        let log = std::fs::create_dir_all(&logs).and_then(|()| {
            OpenOptions::new()
                .append(true)
                .create(true)
                .open(logs.join("web.log"))
        });
        if log.is_err() {
            *failed = Some(format!(
                "logs/web.log cannot be opened, so the old web server keeps running on port {sport} (fix: make it a writable file)"
            ));
            return None;
        }
        // A server that left the port needs no signal. If it still listens
        // elsewhere on the port, keep it out of the untracked cleanup.
        let answering = tracked_listener(sport, spid);
        if answering || listening_pids(sport).contains(&spid) || server::bind(sport).is_err() {
            if !answering || stop_answering(spid, sport, tok).is_none() {
                *failed = Some(format!(
                    "the older web server (pid {spid}, port {sport}) cannot be proven yours and stopped, so it keeps running (fix: stop it, then try again)"
                ));
                return None;
            }
            let was = match kind {
                Some(Canon::Str(kind)) if kind == "python" => "the Python web server",
                _ => "the web server an older careerbrew started",
            };
            // Stderr: the command's own answer stays as it was.
            eprintln!("stopped {was} (pid {spid}, port {sport}) to start the native one");
        }
    }
    let reused = answers.filter(|_| !other);
    let mut url = if let Some(tok) = reused {
        format!("http://127.0.0.1:{sport}/#token={tok}")
    } else {
        let port16 = u16::try_from(port).ok()?;
        // With the older server gone, each failure says so and how to start.
        let gone = other.then(|| {
            format!("the old web server stopped and the new one did not start on port {port16}; start it with: careerbrew open (see logs/web.log)")
        });
        failed.clone_from(&gone);
        // Every refusal that can be known comes before a stop or a write.
        let command = background_serve_command(ctx, port16)?;
        // The port setting changed: stop the old server too.
        if sport != 0
            && sport != port16
            && listening_pids(sport).contains(&spid)
            && user_listeners(sport, &[spid]).is_some_and(|mine| mine.contains(&spid))
            && runs_serve(spid)
        {
            stop_servers(ctx, &[spid], sport);
        }
        let tracked = if sport == port16 { spid } else { 0 };
        if let Err(why) = clear_port(ctx, port16, tracked) {
            *failed = Some(gone.unwrap_or(why));
            return None;
        }
        // From the token write onward a retry can repeat a side effect.
        *failed = Some(gone.unwrap_or_else(|| startup_message(i64::from(port16))));
        let tok = match stored {
            Some(tok) => tok,
            None => write_token(&vault, &ctx.root, "first")?,
        };
        if front_named() {
            note_named_front();
        }
        let mut cause = String::new();
        let started = start_server(ctx, &vault, command, &state_path, port16, &tok, &mut cause);
        // Only the message of a stopped older server names the log.
        if let (None, true, Some(why)) = (&started, other, failed.as_mut()) {
            why.push_str(&cause);
        }
        started?
    };
    if !view.is_empty() {
        let (base, frag) = url.split_once('#').unwrap_or((&url, ""));
        url = format!("{base}#/{}&{frag}", view.trim_matches('/'));
    }
    Some((port, url))
}

/// `server._token` where no stored token fits: a token file that reads but
/// holds none is replaced, a per-run token in `day/web.json` is adopted, and a
/// tracked server gets a first one. Startup also replaces an unreadable token
/// under the web lock. A plain first start writes nothing here.
fn settle_token(vault: &Context, ctx: &Ctx, port: i64, failed: &mut Option<String>) -> Option<()> {
    if token::stored_token(vault).is_some() {
        return Some(());
    }
    let exists = std::fs::symlink_metadata(token::web_token_path(&ctx.root)).is_ok();
    let state_path = ctx.root.join("day/web.json");
    let state = vault
        .store()
        .read_json(&state_path, Canon::Map(Vec::new()), false)
        .ok()?;
    let tracked = !matches!(field(&state, "port"), None | Some(Canon::Null));
    let mut pairs = server_pairs(state)?;
    let at = pairs
        .iter()
        .position(|(name, _)| matches!(name, Canon::Str(name) if name == "token"));
    if !exists && !tracked && at.is_none() {
        return Some(());
    }
    // A server must be able to start before anything is written.
    let port16 = u16::try_from(port).ok()?;
    background_serve_command(ctx, port16)?;
    let old = match at.map(|at| pairs.remove(at).1) {
        Some(Canon::Str(old)) if token::token_shape(&old) => Some(old),
        _ => None,
    };
    // From the first write on a failure is an error, not a refusal.
    *failed = Some(startup_message(i64::from(port16)));
    if at.is_some() {
        // `web.json` keeps the pid and port only.
        vault
            .store()
            .write_json(&state_path, &Canon::Map(pairs))
            .ok()?;
    }
    match old {
        Some(old) => save_token(vault, &ctx.root, &old, "adopted")?,
        None => {
            write_token(vault, &ctx.root, "first")?;
        }
    }
    Some(())
}

/// The size and change time of a server program, saved with its server.
fn build_of(program: &std::path::Path) -> Option<String> {
    let size = std::fs::metadata(program).ok()?.len();
    Some(format!("{size}-{}", changed_at(program)?))
}

/// The change time of a program, in nanoseconds: a later build has a higher one.
fn changed_at(program: &std::path::Path) -> Option<u128> {
    let changed = std::fs::metadata(program).ok()?.modified().ok()?;
    let since = changed.duration_since(std::time::UNIX_EPOCH).ok()?;
    Some(since.as_nanos())
}

/// `changed_at` the program a start would launch now.
fn served_change() -> Option<u128> {
    let program = match std::env::var_os("CAREERBREW_WEB_BIN") {
        Some(named) if front_named() => PathBuf::from(named),
        _ => careerbrew_vault::checkout::exe()?,
    };
    changed_at(&program)
}

/// True when the tracked server is an older one and its pid holds the address
/// that answers. A listener on IPv6 only is another program.
/// Older means another kind than the Rust one, no saved build (#2011), or a
/// build changed before this program's. A newer server stays, so two builds
/// do not replace each other in turns.
pub(super) fn other_server(
    kind: Option<&Canon>,
    build: Option<&Canon>,
    port: u16,
    pid: i64,
) -> bool {
    let saved = match build {
        Some(Canon::Str(saved)) => saved
            .split_once('-')
            .and_then(|(_, changed)| changed.parse::<u128>().ok()),
        _ => None,
    };
    let current = matches!(kind, Some(Canon::Str(kind)) if kind == "native")
        && served_change().is_none_or(|ours| saved.is_some_and(|saved| saved >= ours));
    !current && tracked_listener(port, pid)
}

/// Linux can prove ownership without lsof. Keep an installed tool's
/// negative or inconclusive result final, including during a stop.
fn proc_only() -> bool {
    cfg!(target_os = "linux") && super::rust28b::start::which("lsof").is_none()
}

fn tracked_listener(port: u16, pid: i64) -> bool {
    if proc_only() {
        return verified_listener(port, pid);
    }
    answering_pids(port).is_some_and(|pids| pids.contains(&pid))
}

/// The holders of 127.0.0.1:`port`: only they can answer a ping there.
fn answering_pids(port: u16) -> Option<Vec<i64>> {
    lsof_pids(&[&format!("-i4TCP@127.0.0.1:{port}")], PROCESS_LOOKUP)
}

/// When the process `pid` started: with the pid, it names one process.
pub(super) fn started_at(pid: i64) -> Option<String> {
    process_field(pid, "lstart=", || {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        // The name in brackets can hold spaces; the start is field 22.
        let fields = stat.rsplit_once(')')?.1;
        fields.split_whitespace().nth(19).map(str::to_owned)
    })
}

fn process_command(pid: i64, field: &str) -> Command {
    let mut ps = Command::new("/bin/ps");
    ps.args(["-o", field, "-p", &pid.to_string()]);
    // A saved process identity must compare across chats. Preserve command names verbatim.
    if field == "lstart=" {
        ps.env("TZ", "UTC").env("LC_ALL", "C");
    }
    ps
}

/// macOS has no `/proc`. An unreadable field cannot prove identity.
fn process_field(pid: i64, field: &str, proc_field: impl Fn() -> Option<String>) -> Option<String> {
    PROCESS_LOOKUP.lookup(Instant::now, |limit| {
        if std::path::Path::new("/proc/self/stat").exists() {
            return proc_field().filter(|text| !text.trim().is_empty());
        }
        let ps = process_command(pid, field);
        let text = careerbrew_sources::transport::read_tool(ps, limit)?;
        let text = text.trim();
        (!text.is_empty()).then(|| text.to_owned())
    })
}

/// The holders of TCP `port` that are processes of this user.
fn user_listeners(port: u16, candidates: &[i64]) -> Option<Vec<i64>> {
    if candidates.is_empty() {
        return Some(Vec::new());
    }
    // SAFETY: getuid has no preconditions.
    let user = unsafe { libc::getuid() }.to_string();
    // Avoid scanning every file of every process of this user under tracing.
    let pids = candidates
        .iter()
        .map(i64::to_string)
        .collect::<Vec<_>>()
        .join(",");
    lsof_pids(
        &["-a", "-u", &user, "-p", &pids, &format!("-iTCP:{port}")],
        PROCESS_LOOKUP,
    )
}

/// Stops the tracked server: a careerbrew server of this user that answers the
/// token. Before each signal the same process must still hold the port.
fn stop_answering(pid: i64, port: u16, tok: &str) -> Option<()> {
    let started = started_at(pid)?;
    let ours = if proc_only() {
        verified_listener(port, pid)
    } else {
        user_listeners(port, &[pid])?.contains(&pid)
            && (runs_serve(pid) || runs_named_front(pid))
            && answering_pids(port)?.contains(&pid)
    };
    if !ours || !ping(port, pid, tok, 10) {
        return None;
    }
    for signal in ["-TERM", "-KILL"] {
        if !(tracked_listener(port, pid) && started_at(pid).as_ref() == Some(&started)) {
            return None;
        }
        let _ = Command::new("/bin/kill")
            .args([signal, &pid.to_string()])
            .output();
        if left_port(port, &[pid], Duration::from_secs(5))? {
            return Some(());
        }
    }
    None
}

/// The tracked server's ping. A busy machine can make it slow: while its pid
/// still listens, wait as long as Python does, so open tabs keep their server.
pub(super) fn tracked_answers(port: u16, pid: i64, tok: &str) -> bool {
    pid > 0 && (ping(port, pid, tok, 2) || ping(port, pid, tok, 10))
}

/// `logs/web.log`, open for one more server, and its length before that
/// server writes.
fn web_log(root: &std::path::Path) -> Option<(File, u64)> {
    let logs = root.join("logs");
    std::fs::create_dir_all(&logs).ok()?;
    let log = OpenOptions::new()
        .append(true)
        .create(true)
        .open(logs.join("web.log"))
        .ok()?;
    let length = log.metadata().ok()?.len();
    Some((log, length))
}

/// `; cause: …` for a message that names `logs/web.log`: why the start failed
/// and the last new line in the log after byte `from`. The old server writes
/// there too. Private terms are hidden in all that text before it is cut, all
/// matches at once: two terms can overlap. With no term list the line stays out.
fn cause_text(ctx: &Ctx, from: u64, why: &str) -> String {
    let line = open_terms(ctx).ok().and_then(|terms| {
        let mut log = File::open(ctx.root.join("logs/web.log")).ok()?;
        log.seek(SeekFrom::Start(from)).ok()?;
        let mut raw = Vec::new();
        log.read_to_end(&mut raw).ok()?;
        let text = careerbrew_policy::outputs::redact_union(&String::from_utf8_lossy(&raw), &terms);
        let last = text
            .lines()
            .map(str::trim)
            // Rust adds its backtrace hint after the line of a panic.
            .rfind(|line| !line.is_empty() && !line.starts_with("note: "))?;
        Some(format!(
            ": {}",
            careerbrew_policy::outputs::cut(last, 200, &terms)
        ))
    });
    format!("; cause: {why}{}", line.unwrap_or_default())
}

/// Ok when the server a start launches answers on a spare port, else the
/// cause. The trial and its children are stopped again; only its errors are
/// written, to `logs/web.log`.
fn starts_on_a_spare_port(ctx: &Ctx, tok: &str) -> Result<(), String> {
    let none = |why: &str| format!("; cause: {why}");
    let port = std::net::TcpListener::bind(("127.0.0.1", 0))
        .and_then(|probe| probe.local_addr())
        .map_err(|error| none(&format!("no spare port ({error})")))?
        .port();
    // A log that cannot be opened has its own message, after this trial.
    let (errors, from) = match web_log(&ctx.root) {
        Some((log, from)) => (std::process::Stdio::from(log), from),
        // No byte is past this one: an older line is no cause of this start.
        None => (std::process::Stdio::null(), u64::MAX),
    };
    let mut child = background_serve_command(ctx, port)
        .and_then(|cmd| spawn_server(cmd, errors))
        .ok_or_else(|| none("its program cannot be run"))?;
    let answered = answers_in_time(&mut child, port, tok);
    let answered = answered.map_err(|why| cause_text(ctx, from, &why));
    // `setsid` made the trial the leader of its own group.
    let _ = Command::new("/bin/kill")
        .args(["-KILL", "--", &format!("-{}", child.id())])
        .output();
    let _ = child.wait();
    answered
}

/// `server._write_token(token_urlsafe(32), reason)`; never printed.
fn write_token(vault: &Context, root: &std::path::Path, reason: &str) -> Option<String> {
    let tok = server::token_urlsafe();
    save_token(vault, root, &tok, reason)?;
    Some(tok)
}

fn save_token(vault: &Context, root: &std::path::Path, tok: &str, reason: &str) -> Option<()> {
    let created = token::local_now(vault)
        .format("%Y-%m-%dT%H:%M:%S%:z")
        .to_string();
    let text = |value: &str| Canon::Str(value.to_owned());
    vault
        .store()
        .write_json(
            &token::web_token_path(root),
            &Canon::Map(vec![
                (text("token"), text(tok)),
                (text("created"), text(&created)),
            ]),
        )
        .ok()?;
    emit_fields(root, "web.token", &[("status", text(reason))]);
    Some(())
}

/// `server.START_WAIT_SECONDS`.
const START_WAIT: Duration = Duration::from_secs(20);

/// Starts a server, detached.
fn spawn_server(mut cmd: Command, errors: std::process::Stdio) -> Option<std::process::Child> {
    use std::os::unix::process::CommandExt;
    use std::process::Stdio;
    extern "C" {
        fn setsid() -> std::ffi::c_int;
    }
    // The server outlives a desktop start, so it keeps none of its overrides.
    if desktop() {
        cmd.env_remove(DESKTOP_OPEN).env_remove("BROWSER");
    }
    cmd.env_remove("CAREERBREW_SERVE_TOKEN")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(errors);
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
    cmd.spawn().ok()
}

/// Ok when the server answers the token before it ends or the wait does, else
/// which of the two came first.
fn answers_in_time(child: &mut std::process::Child, port: u16, tok: &str) -> Result<(), String> {
    let deadline = std::time::Instant::now() + START_WAIT;
    while std::time::Instant::now() < deadline {
        if let Ok(Some(status)) = child.try_wait() {
            // A server that lost its port says so only on its discarded stdout.
            return Err(if server::bind(port).is_err() {
                format!("another program took port {port}")
            } else {
                format!("it ended ({status})")
            });
        }
        if ping(port, i64::from(child.id()), tok, 1) {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err(format!("it did not answer in {} s", START_WAIT.as_secs()))
}

/// The start half of `server.start_background`.
fn start_server(
    ctx: &Ctx,
    vault: &Context,
    cmd: Command,
    state_path: &std::path::Path,
    port: u16,
    tok: &str,
    cause: &mut String,
) -> Option<String> {
    use std::process::Stdio;
    let (log, from) = web_log(&vault.root)?;
    let build = build_of(std::path::Path::new(cmd.get_program()));
    let mut child = spawn_server(cmd, Stdio::from(log))?;
    let pair = |pid: i64| {
        let mut pairs = vec![
            (Canon::Str("pid".into()), Canon::Int(pid.into())),
            (
                Canon::Str("port".into()),
                Canon::Int(i64::from(port).into()),
            ),
            (Canon::Str("kind".into()), Canon::Str("native".into())),
        ];
        if let Some(build) = &build {
            pairs.push((Canon::Str("build".into()), Canon::Str(build.clone())));
        }
        Canon::Map(pairs)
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
    match answers_in_time(&mut child, port, tok) {
        Ok(()) => return Some(format!("http://127.0.0.1:{port}/#token={tok}")),
        Err(why) => *cause = cause_text(ctx, from, &why),
    }
    let _ = child.kill();
    let _ = child.wait();
    let _ = vault
        .store()
        .write_json(state_path, &Canon::Map(Vec::new()));
    None
}

/// `server.stop_untracked(port)`: stops the careerbrew servers of this user on
/// `port` that nothing tracks, and the `tracked` one that no longer answers
/// (0 for none). Err names a program there that is not one of them.
fn stop_untracked(ctx: &Ctx, port: u16, tracked: i64) -> Result<(), String> {
    let own = i64::from(std::process::id());
    let holders: Vec<i64> = listening_pids(port)
        .into_iter()
        .filter(|pid| *pid != own)
        .collect();
    if holders.is_empty() {
        return Ok(());
    }
    let answers = answers_as_careerbrew(port);
    let mine = user_listeners(port, &holders);
    let (ours, others): (Vec<i64>, Vec<i64>) = holders.into_iter().partition(|pid| {
        (answers || *pid == tracked)
            && mine.as_ref().is_some_and(|pids| pids.contains(pid))
            && runs_serve(*pid)
    });
    if !others.is_empty() {
        let pids: Vec<String> = others.iter().map(i64::to_string).collect();
        return Err(format!(
            "the web app cannot start on port {port}: pid {} uses it and is not a careerbrew server (fix: careerbrew config set serve_port <free port>, or stop that program)",
            pids.join(", ")
        ));
    }
    stop_servers(ctx, &ours, port);
    Ok(())
}

/// `server._free_port_for_start`: returns once `port` is free. Err says why the
/// port stays taken.
fn clear_port(ctx: &Ctx, port: u16, tracked: i64) -> Result<(), String> {
    stop_untracked(ctx, port, tracked)?;
    // `lsof` may be missing from PATH, or the holder another user's. The
    // server's own socket options: a closed connection of the stopped server
    // does not hold the port.
    // As Python, try for 3 more seconds: one lookup can fail or time out, and
    // then the old server still holds the port (#2323).
    let end = std::time::Instant::now() + Duration::from_secs(3);
    loop {
        if server::bind(port).map(drop).is_ok() {
            return Ok(());
        }
        if std::time::Instant::now() >= end {
            return Err(startup_message(i64::from(port)));
        }
        std::thread::sleep(Duration::from_millis(100));
        stop_untracked(ctx, port, tracked)?;
    }
}

/// Stops these careerbrew servers and writes Python's `web.untracked` row.
fn stop_servers(ctx: &Ctx, pids: &[i64], port: u16) {
    if stop_pids(pids, port).is_none() {
        return;
    }
    emit_fields(
        &ctx.root,
        "web.untracked",
        &[
            ("status", Canon::Str("stopped".into())),
            ("count", Canon::Int(pids.len().into())),
        ],
    );
}

/// The command line of the process `pid`; empty when it cannot be read.
fn command_of(pid: i64) -> String {
    process_field(pid, "command=", || {
        let raw = std::fs::read(format!("/proc/{pid}/cmdline")).ok()?;
        Some(String::from_utf8_lossy(&raw).replace('\0', " "))
    })
    .unwrap_or_default()
}

/// True when the process runs `serve` of the front `CAREERBREW_WEB_BIN`
/// names, under any file name: Python replaces that server too. Python starts
/// `str(Path(value))`, which drops `.` parts, and this program the resolved
/// path, so the written, the Python and the resolved spelling all count.
/// Whole arguments are compared: another path can end in the same words.
/// macOS `ps` joins the arguments with spaces, so a path with a space can look
/// the same there; the user, listener, token and start-time checks decide then.
fn runs_named_front(pid: i64) -> bool {
    let Some(named) = std::env::var_os("CAREERBREW_WEB_BIN").filter(|bin| !bin.is_empty()) else {
        return false;
    };
    let named = PathBuf::from(named);
    let python: PathBuf = named
        .components()
        .filter(|part| *part != std::path::Component::CurDir)
        .collect();
    let resolved = named.canonicalize().ok();
    let fronts: Vec<PathBuf> = [named, python].into_iter().chain(resolved).collect();
    match std::fs::read(format!("/proc/{pid}/cmdline")) {
        Ok(raw) => {
            let words: Vec<&[u8]> = raw.split(|byte| *byte == 0).collect();
            // Argument 0, or the script an interpreter runs after its options.
            let options = words.iter().skip(1);
            let options = options.take_while(|word| word.starts_with(b"-")).count();
            let script = words.get(options + 1..options + 3);
            let mut pairs = [words.get(..2), script].into_iter().flatten();
            let found = pairs.any(|pair| {
                pair[1] == b"serve"
                    && fronts
                        .iter()
                        .any(|front| front.as_os_str().as_encoded_bytes() == pair[0])
            });
            found
        }
        // macOS has no `/proc`, and `ps` gives one text.
        Err(_) => {
            let text = format!("{} ", command_of(pid).trim());
            let after_interpreter = text
                .split_once(' ')
                .filter(|(first, _)| first.starts_with('/'))
                .map(|(_, mut rest)| {
                    while rest.starts_with('-') {
                        rest = rest.split_once(' ').map_or("", |(_, more)| more);
                    }
                    rest
                });
            fronts.iter().any(|front| {
                let run = format!("{} serve ", front.display());
                text.starts_with(&run)
                    || after_interpreter.is_some_and(|rest| rest.starts_with(&run))
            })
        }
    }
}

/// `server.is_careerbrew_server`: the process runs a careerbrew `serve`.
fn runs_serve(pid: i64) -> bool {
    let command = command_of(pid);
    let words: Vec<_> = command.split_whitespace().collect();
    words.windows(2).any(|pair| {
        let name = pair[0].rsplit('/').next().unwrap_or_default();
        pair[1] == "serve" && matches!(name, "careerbrew" | "careerbrew-native" | "web-component")
    })
}

/// The answer every careerbrew server gives a ping with no token.
fn answers_as_careerbrew(port: u16) -> bool {
    exchange(port, None, 2)
        .is_some_and(|(code, body)| code == "401" && body.contains("missing or wrong token"))
}

/// `server._stop`: SIGTERM, then SIGKILL, until none of `pids` listens.
fn stop_pids(pids: &[i64], port: u16) -> Option<()> {
    let starts = pids
        .iter()
        .map(|&pid| started_at(pid))
        .collect::<Option<Vec<_>>>()?;
    for signal in ["-TERM", "-KILL"] {
        let mine = user_listeners(port, pids)?;
        for (pid, start) in pids.iter().zip(&starts) {
            if !mine.contains(pid) || !runs_serve(*pid) || started_at(*pid)? != *start {
                return None;
            }
            let _ = Command::new("/bin/kill")
                .args([signal, &pid.to_string()])
                .output();
        }
        if left_port(port, pids, Duration::from_secs(3))? {
            return Some(());
        }
    }
    None
}

/// An absent answer is not evidence that a signalled process stopped.
/// Real lsof also exits 1 for no matches. In that case prove independently
/// that the server socket is free. Never escalate on an inconclusive poll.
fn left_port(port: u16, pids: &[i64], wait: Duration) -> Option<bool> {
    let end = Instant::now() + wait;
    // Filter by pid here. Adding -p makes lsof scan files even for a TCP poll.
    let socket = format!("-iTCP:{port}");
    loop {
        let listening = if proc_only() {
            pids.iter().any(|&pid| verified_listener(port, pid))
        } else {
            lsof_pids(&[&socket], STOP_POLL)
                .is_some_and(|held| pids.iter().any(|pid| held.contains(pid)))
        };
        if !listening {
            return server::bind(port).is_ok().then_some(true);
        }
        let remaining = end.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Some(false);
        }
        // Never start a check with only the tail of the grace period left.
        std::thread::sleep(remaining.min(Duration::from_millis(100)));
    }
}

/// Maximum duration of one attempt and of the whole lookup.
#[derive(Clone, Copy)]
pub struct LookupBudget {
    attempt: Duration,
    total: Duration,
}

pub const PROCESS_LOOKUP: LookupBudget = LookupBudget {
    attempt: Duration::from_secs(10),
    total: Duration::from_secs(15),
};

pub const STOP_POLL: LookupBudget = LookupBudget {
    attempt: Duration::from_secs(2),
    total: Duration::from_secs(4),
};

impl LookupBudget {
    /// Ask once more on failure (#2398, #2871). The clock measures elapsed
    /// time across both tries. A successful empty answer ends the lookup.
    pub fn lookup<T>(
        self,
        mut now: impl FnMut() -> Instant,
        mut ask: impl FnMut(Duration) -> Option<T>,
    ) -> Option<T> {
        let deadline = now() + self.total;
        ask(self.attempt).or_else(|| {
            let remaining = deadline.checked_duration_since(now())?;
            if remaining.is_zero() {
                return None;
            }
            ask(remaining.min(self.attempt))
        })
    }
}

/// Only positive matches prove ownership. A caller needing a free socket
/// must still bind it or use `left_port`.
fn listening_pids(port: u16) -> Vec<i64> {
    lsof_pids(&[&format!("-iTCP:{port}")], PROCESS_LOOKUP).unwrap_or_default()
}

fn lsof_pids(select: &[&str], budget: LookupBudget) -> Option<Vec<i64>> {
    #[cfg(target_os = "linux")]
    let program = "lsof";
    #[cfg(not(target_os = "linux"))]
    let program = system_lsof().ok()?;
    listener_pids(program, select, budget)
}

fn listener_pids(program: &str, select: &[&str], budget: LookupBudget) -> Option<Vec<i64>> {
    budget.lookup(Instant::now, |limit| {
        let mut command = Command::new(program);
        command.args(["-nP", "-t"]).args(select).arg("-sTCP:LISTEN");
        let (status, out) = careerbrew_sources::transport::quiet_tool(command, limit)?;
        if status.code() == Some(1) && out.is_empty() {
            return Some(Vec::new());
        }
        if !status.success() {
            return None;
        }
        let mut pids = out
            .split_whitespace()
            .map(|word| {
                let pid = word.parse::<i32>().ok()?;
                (pid > 0).then_some(i64::from(pid))
            })
            .collect::<Option<Vec<_>>>()?;
        pids.sort_unstable();
        pids.dedup();
        Some(pids)
    })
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

/// The server uses int(config.get("serve_port")), even for a quoted port.
fn port_number(value: &Canon) -> Option<i64> {
    let number = match value {
        Canon::Int(n) => n.to_string().parse().ok()?,
        Canon::Str(s) => careerbrew_projects::views::int_text(s)?,
        _ => return None,
    };
    (1024..=65535).contains(&number).then_some(number)
}

fn serve_port(vault: &Context) -> Option<i64> {
    let saved = token::settings(vault)?;
    match field(&saved, "serve_port") {
        None => Some(DEFAULT_PORT),
        Some(value) => port_number(value),
    }
}

/// `server._ping`: GET /api/ping with the token answers 200 and `{"ok": true}`.
fn ping(port: u16, pid: i64, tok: &str, secs: u64) -> bool {
    exchange(port, Some((pid, tok)), secs).is_some_and(|(code, body)| {
        code.starts_with('2')
            && body
                .split_whitespace()
                .collect::<String>()
                .contains("\"ok\":true")
    })
}

/// Only system locations are trusted for sign-in, independent of PATH.
pub fn listener_tool(available: impl Fn(&str) -> bool) -> Result<&'static str, &'static str> {
    ["/usr/bin/lsof", "/usr/sbin/lsof"]
        .into_iter()
        .find(|path| available(path))
        .ok_or("the web app needs lsof to verify the server. Install lsof in /usr/bin or /usr/sbin and try again.")
}

#[cfg(not(target_os = "linux"))]
fn system_lsof() -> Result<&'static str, &'static str> {
    use std::os::unix::fs::PermissionsExt;
    listener_tool(|path| {
        std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    })
}

/// Match the sole IPv4 loopback listener to an open socket of this user's
/// process. Missing or unreadable procfs data cannot establish ownership.
#[cfg(target_os = "linux")]
pub fn proc_listener(port: u16, pid: i64) -> bool {
    use std::os::unix::fs::MetadataExt;
    // SAFETY: getuid has no preconditions.
    let uid = unsafe { libc::getuid() };
    let process = PathBuf::from(format!("/proc/{pid}"));
    if !process.metadata().is_ok_and(|meta| meta.uid() == uid) {
        return false;
    }
    let Ok(tcp) = std::fs::read_to_string("/proc/net/tcp") else {
        return false;
    };
    let address = format!("{:08X}:{port:04X}", u32::from_ne_bytes([127, 0, 0, 1]));
    // Field 1 is the local address, 3 is the state (0A means LISTEN).
    let mut listeners = tcp.lines().filter_map(|line| {
        let mut fields = line.split_ascii_whitespace();
        (fields.nth(1)? == address && fields.nth(1)? == "0A").then_some(fields)
    });
    let Some(mut fields) = listeners.next() else {
        return false;
    };
    // Fields 7 and 9 are the socket uid and inode.
    if listeners.next().is_some() || fields.nth(3).and_then(|s| s.parse().ok()) != Some(uid) {
        return false;
    }
    let Some(inode) = fields
        .nth(1)
        .and_then(|s| s.parse::<u64>().ok())
        .filter(|&n| n != 0)
    else {
        return false;
    };
    let socket = PathBuf::from(format!("socket:[{inode}]"));
    std::fs::read_dir(process.join("fd")).is_ok_and(|mut entries| {
        entries.any(|entry| {
            entry
                .and_then(|fd| std::fs::read_link(fd.path()))
                .is_ok_and(|link| link == socket)
        })
    })
}

#[cfg(not(target_os = "linux"))]
fn lsof_listener(port: u16, pid: i64) -> bool {
    let Ok(program) = system_lsof() else {
        return false;
    };
    // SAFETY: getuid has no preconditions.
    let user = unsafe { libc::getuid() }.to_string();
    let owners = listener_pids(
        program,
        &[
            "-a",
            "-u",
            &user,
            "-p",
            &pid.to_string(),
            &format!("-i4TCP@127.0.0.1:{port}"),
        ],
        PROCESS_LOOKUP,
    );
    owners.is_some_and(|pids| pids == [pid])
}

fn verified_listener(port: u16, pid: i64) -> bool {
    #[cfg(target_os = "linux")]
    let owned = proc_listener(port, pid);
    #[cfg(not(target_os = "linux"))]
    let owned = lsof_listener(port, pid);
    owned && (runs_serve(pid) || runs_named_front(pid))
}

/// Process checks have their own bounded wait. Start the I/O timer only
/// after they succeed, so a slow lookup cannot exhaust the ping budget.
pub fn ping_deadline(
    secs: u64,
    verify: impl FnOnce() -> bool,
    now: impl FnOnce() -> Instant,
) -> Option<Instant> {
    verify().then(|| now() + Duration::from_secs(secs))
}

/// One `GET /api/ping`: the status code and the body.
fn exchange(port: u16, credentials: Option<(i64, &str)>, secs: u64) -> Option<(String, String)> {
    let Ok(mut stream) = TcpStream::connect_timeout(
        &std::net::SocketAddr::from(([127, 0, 0, 1], port)),
        Duration::from_secs(secs),
    ) else {
        return None;
    };
    let end = ping_deadline(
        secs,
        || credentials.is_none_or(|(pid, _)| verified_listener(port, pid)),
        Instant::now,
    )?;
    let tok = credentials.map_or("", |(_, token)| token);
    stream
        .set_write_timeout(Some(end.checked_duration_since(Instant::now())?))
        .ok()?;
    let request = format!(
        "GET /api/ping HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Careerbrew-Token: {tok}\r\nAccept-Encoding: identity\r\nConnection: close\r\n\r\n"
    );
    if stream.write_all(request.as_bytes()).is_err() {
        return None;
    }
    let mut answer = Vec::new();
    // A slow stream of bytes must not renew the ping timeout.
    let mut chunk = [0; 4096];
    loop {
        stream
            .set_read_timeout(Some(end.checked_duration_since(Instant::now())?))
            .ok()?;
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => answer.extend_from_slice(&chunk[..n]),
            Err(_) if !answer.is_empty() => break,
            Err(_) => return None,
        }
    }
    let text = String::from_utf8_lossy(&answer);
    let (head, body) = text.split_once("\r\n\r\n")?;
    let code = head.lines().next()?.split_whitespace().nth(1)?;
    Some((code.to_owned(), body.to_owned()))
}

/// An exclusive `flock` on `day/web.lock`, released on drop. It waits for
/// another start, as Python's `_web_lock` does.
struct Held(File);

impl Held {
    fn exclusive(fh: File) -> Option<Self> {
        fh.lock().ok()?;
        Some(Held(fh))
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
    if u16::try_from(port).is_err() {
        return refused("use a port from 0 through 65535");
    }
    careerbrew_vault::store::keep_token_files_private(&ctx.root);
    if !front_named() {
        serve_here(port, ctx);
    } else if let Some(mut front) = native_serve_command(port, ctx) {
        note_named_front();
        // `exec` replaces this process, so `main` cannot count it (#1682).
        crate::handovers::record("serve", false);
        let _ = front.exec();
    }
    cannot_serve(port)
}

/// The server could not start: say why, for a web app that is not built (the
/// words Python used), a taken port or a named front that does not run.
fn cannot_serve(port: i64) -> Option<Outcome> {
    if !web_dist()?.join("index.html").is_file() {
        return outcome(
            "web app not built: cd web && npm ci && npm run build\n".into(),
            1,
        );
    }
    match u16::try_from(port) {
        Ok(number) if server::bind(number).is_err() => outcome(
            format!(
                "port {port} is taken by another program (fix: stop it, or careerbrew config set serve_port <free port>)\n"
            ),
            1,
        ),
        _ => refused(&program_gone().unwrap_or_else(|| NO_SERVER.into())),
    }
}

/// Why no server can start when the file of this program is gone. A named
/// front is another file.
fn program_gone() -> Option<String> {
    let program = careerbrew_vault::checkout::exe()?;
    (!front_named() && !program.is_file()).then(|| {
        format!(
            "the careerbrew program is not at {} any more, so no web server can start (fix: run the command again; if that fails, install careerbrew again)",
            program.display()
        )
    })
}

/// `CAREERBREW_WEB_BIN` names a separate build of the server, which then has
/// to work.
fn front_named() -> bool {
    std::env::var_os("CAREERBREW_WEB_BIN").is_some_and(|bin| !bin.is_empty())
}

/// Says that the variable picks the server: it can name an old build.
fn note_named_front() {
    let named = std::env::var_os("CAREERBREW_WEB_BIN").unwrap_or_default();
    eprintln!(
        "careerbrew: the web app runs from CAREERBREW_WEB_BIN, {} (fix: unset CAREERBREW_WEB_BIN to use the built server)",
        PathBuf::from(named).display()
    );
}

/// `careerbrew serve` in this process (`server.run`). It returns only when
/// it cannot serve: no built web app, a port this process cannot take, or a
/// token that cannot be saved.
fn serve_here(port: i64, ctx: &Ctx) -> Option<()> {
    use std::io::IsTerminal;

    let vault = Context::from_env().ok()?;
    if vault.root != ctx.root {
        return None;
    }
    let dist = web_dist()?;
    if !dist.join("index.html").is_file() {
        return None;
    }
    let listener = server::bind(u16::try_from(port).ok()?).ok()?;
    let port = listener.local_addr().ok()?.port();
    let pinned = server::take_pinned_token();
    // A background start holds day/web.lock while it waits for this server:
    // read the token it wrote, and take the lock only to make a new one.
    let stored = token::stored_token(&vault)
        .filter(|(_, created)| token::now(&vault) < token::expires(&vault, *created));
    let state = server::State::new(vault, port, pinned.clone(), dist);
    let state = std::sync::Arc::new(state);
    let tok = match pinned.or(stored.map(|(tok, _)| tok)) {
        Some(tok) => tok,
        None => {
            let tok = state.web_token();
            // A token that was not saved signs nobody in.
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
        format!(
            "careerbrew web app: {base} (sign in with `careerbrew open`; the link with its token prints only in a terminal)"
        )
    };
    let _ = writeln!(
        out,
        "{first}\nlocal only (127.0.0.1); the token stays until `careerbrew web rotate-token` or web_token_max_days. Ctrl-C stops it."
    )
    .and_then(|()| out.flush());
    // Python ends with 0 on Ctrl-C and by the signal on SIGTERM.
    server::exit_on_signals(&[2]);
    state.start_views_warmer();
    // The server ends by a signal, so `main` cannot count it (#1682).
    crate::handovers::record("serve", false);
    server::run(listener, state);
    std::process::exit(0)
}

/// This binary serves the web app, and its pages were never built (Node.js is
/// optional). `start` then leaves the web step out.
fn web_not_built() -> bool {
    !front_named() && web_dist().is_some_and(|dist| !dist.join("index.html").is_file())
}

/// The built web app: `CAREERBREW_WEB_DIST`, else `web/dist` in the checkout.
fn web_dist() -> Option<PathBuf> {
    // An empty value is no value, as for `CAREERBREW_WEB_BIN`.
    match std::env::var_os("CAREERBREW_WEB_DIST").filter(|named| !named.is_empty()) {
        Some(named) => Some(PathBuf::from(named)),
        None => Some(checkout_root()?.join("web/dist")),
    }
}

fn background_serve_command(ctx: &Ctx, port: u16) -> Option<Command> {
    if front_named() {
        return native_serve_command(i64::from(port), ctx);
    }
    // This binary is the server (`serve_here`).
    if !web_dist()?.join("index.html").is_file() {
        return None;
    }
    let program = careerbrew_vault::checkout::exe().filter(|program| program.is_file())?;
    let mut command = Command::new(program);
    command.args(["serve", "--port", &port.to_string()]);
    Some(command)
}

fn native_serve_command(port: i64, ctx: &Ctx) -> Option<Command> {
    use std::os::unix::fs::PermissionsExt;

    let vault = Context::from_env().ok()?;
    if vault.root != ctx.root {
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
    let dist = web_dist()?;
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
        .env("CAREERBREW_NATIVE_BIN", careerbrew_vault::checkout::exe()?)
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
    // This process is replaced, so `main` cannot count the call (#1682).
    crate::handovers::record(name, true);
    let mut child = Command::new(python);
    if std::env::var("CAREERBREW_NATIVE_REASON").as_deref() == Ok("1") {
        child
            .env("CAREERBREW_PYTHON_HANDOFF", name)
            .env_remove("CAREERBREW_NATIVE_REASON");
    }
    // Disable routing of this command in Python, but let watch.start use
    // the native loop when global rollback did not request Python.
    if name == "start"
        && !std::env::var("CAREERBREW_NATIVE")
            .is_ok_and(|mode| mode.trim().eq_ignore_ascii_case("off"))
    {
        child.env("CAREERBREW_WATCH_NATIVE", "1");
        if let Some(binary) = careerbrew_vault::checkout::exe() {
            child.env("CAREERBREW_NATIVE_BIN", binary);
        }
    }
    let _failed = child
        .arg("-m")
        .arg("careerbrew")
        .args(argv)
        .env("CAREERBREW_NATIVE", "off")
        .env_remove("CAREERBREW_NATIVE_HANDOFF")
        .exec();
    None
}

#[test]
fn only_process_start_uses_a_fixed_locale_and_zone() {
    for field in ["lstart=", "command="] {
        let ps = process_command(42, field);
        assert_eq!(ps.get_program(), "/bin/ps");
        assert!(ps.get_args().eq(["-o", field, "-p", "42"]));
        let env: Vec<_> = ps
            .get_envs()
            .map(|(k, v)| (k.to_str().unwrap(), v.unwrap().to_str().unwrap()))
            .collect();
        if field == "lstart=" {
            assert_eq!(env, [("LC_ALL", "C"), ("TZ", "UTC")]);
        } else {
            assert!(env.is_empty());
        }
    }
}

#[cfg(test)]
mod uri_tests {
    /// The answers are CPython's `Path(p).as_uri()`.
    #[test]
    fn a_file_uri_escapes_as_python_does() {
        for (path, want) in [
            ("/a/b_c-d.e~/f.html", "file:///a/b_c-d.e~/f.html"),
            ("/My Data/r#1?.html", "file:///My%20Data/r%231%3F.html"),
            ("/\u{e9}/100%.html", "file:///%C3%A9/100%25.html"),
        ] {
            assert_eq!(super::file_uri(path), want);
        }
    }
}
