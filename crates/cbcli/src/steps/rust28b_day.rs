//! The plain `day start` (`workday/start.run` and `cmd_day_start`), owned by
//! step rust28b (rust-28k): build the plan, fast-forward careerbrew's own
//! checkout, check the shell, the MCP servers, the work command and the goal
//! hook, settle sign-in, recheck the last handoff, save the day's start
//! record and print the same JSON or text.
//!
//! It serves the day start home `rust15::plan_with` accepts (plain or
//! sealed; settings, day files, locks, projects with no PM promise, the
//! machine record and dated handoffs; a saved start record), with every
//! checkout the day reads (`work_checkouts`, a step's `checkout:` uses and
//! its source), each labelled when stdout is not a terminal; the
//! `work_signin_probe` run and its question record (rust-29h); and every
//! handoff recheck (a sign-in probe, a review link with no GitHub
//! connector, a plugin's command). A primary agent folder asks agentbrew
//! for its commands report, as Python does. It refuses (exit 64), before
//! any write but the folders and locks `plan.build` makes too:
//! - a plugin's step;
//! - a project whose promise came from a PM update (`pm_promises.view`);
//! - a probe or recheck command `shlex` may split differently, a checkout
//!   path pathlib would normalize (relative, `~user`, `//`, `.` parts);
//! - an MCP config where Python and this reader may differ (non-ASCII, a
//!   TOML 1.1 form, a date in TOML, a bracketed host with a `%` zone or an
//!   IPv4 part);
//! - a `~/.config/agentbrew/Agentfile.yaml` this reader cannot parse;
//! - a `SHELL` or `CAREERBREW_GOAL_ACTIVE` that is not UTF-8, a `SHELL`
//!   ending in `..`, a bash version that is not ASCII digits;
//! - a plugin lock or unreadable redaction terms.
use super::start::{primary_agents, refresh_one, shown, toplevel, which, NOT_TOUCHED};
#[path = "rust28b_day_gate.rs"]
mod gate_part;
pub(super) use gate_part::{gate, sync, SECONDS};
#[path = "rust28b_day_rest.rs"]
pub(crate) mod rest;
#[path = "rust29o_day_run.rs"]
pub(crate) mod run;
use crate::args::Parsed;
use crate::steps::rust14::{context_ok, event_version_ok, get};
use crate::steps::rust15::{
    local_path, plan_locks, plan_locks_ready, plan_with, step_source, Opts,
};
use crate::steps::Ctx;
use crate::Outcome;
use careerbrew_setup::plugins::Installed;
use careerbrew_vault::canon::Canon;
use chrono::NaiveDate;
use serde_json::{Map, Value};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// One JSON value in Python's insertion order.
#[derive(Clone)]
enum J {
    S(String),
    B(bool),
    I(i64),
    L(Vec<J>),
    M(Vec<(&'static str, J)>),
}

fn s(text: impl Into<String>) -> J {
    J::S(text.into())
}

fn names(items: &[String]) -> J {
    J::L(items.iter().map(|n| s(n.clone())).collect())
}

/// `json.dumps(value)`: `", "` and `": "` separators, ASCII escapes.
fn dump(value: &J, out: &mut String) {
    match value {
        J::S(text) => crate::render::py_string(text, out),
        J::B(b) => out.push_str(if *b { "true" } else { "false" }),
        J::I(n) => out.push_str(&n.to_string()),
        J::L(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                dump(item, out);
            }
            out.push(']');
        }
        J::M(pairs) => {
            out.push('{');
            for (i, (key, item)) in pairs.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                crate::render::py_string(key, out);
                out.push_str(": ");
                dump(item, out);
            }
            out.push('}');
        }
    }
}

fn to_value(value: &J) -> Value {
    match value {
        J::S(text) => Value::String(text.clone()),
        J::B(b) => Value::Bool(*b),
        J::I(n) => Value::from(*n),
        J::L(items) => Value::Array(items.iter().map(to_value).collect()),
        J::M(pairs) => {
            let mut map = Map::new();
            for (key, item) in pairs {
                map.insert((*key).to_owned(), to_value(item));
            }
            Value::Object(map)
        }
    }
}

/// Characters Python's `str.isspace()` (and `\s`) accepts.
fn py_space(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

/// Python's truth value of a JSON value.
fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
    }
}

/// `subprocess.run(argv, capture_output=True, stdin=DEVNULL,
/// timeout=seconds)`: (exit code, stdout, stderr), or None when the command
/// cannot start or runs past `seconds`, also when it ended but a child of its
/// own still holds an output open (#704).
fn capture(argv: &[&str], cwd: Option<&Path>, seconds: u64) -> Option<(i32, Vec<u8>, Vec<u8>)> {
    use std::os::unix::process::ExitStatusExt;
    let mut command = Command::new(argv[0]);
    command
        .args(&argv[1..])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(dir) = cwd {
        command.current_dir(dir);
    }
    let mut child = command.spawn().ok()?;
    let deadline = Instant::now() + Duration::from_secs(seconds);
    let done = careerbrew_vault::capture::read_within(&mut child, deadline).ok()??;
    let code = done
        .status
        .code()
        .unwrap_or_else(|| -done.status.signal().unwrap_or(0));
    Some((code, done.stdout, done.stderr))
}

/// `start._run`: (exit code, stripped stdout or else stderr); 127 and ""
/// when the command cannot start or runs past ten seconds.
fn run(argv: &[&str]) -> (i32, String) {
    let Some((code, out, err)) = capture(argv, None, 10) else {
        return (127, String::new());
    };
    let chosen = if out.is_empty() { err } else { out };
    let text = String::from_utf8_lossy(&chosen);
    (code, text.trim_matches(py_space).to_owned())
}

/// `Path(text).name`, or None where pathlib and Rust differ (`..`).
fn py_name(text: &str) -> Option<String> {
    if text == ".." || text.ends_with("/..") || text.ends_with("/../") {
        return None;
    }
    Some(
        Path::new(text)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_owned(),
    )
}

fn env_text(key: &str) -> Option<String> {
    match std::env::var(key) {
        Ok(value) => Some(value),
        Err(std::env::VarError::NotPresent) => Some(String::new()),
        Err(_) => None,
    }
}

/// `start.preflight`'s fixed rows: shell, sed, bash, python3, push guard.
fn shell_rows(shell_env: &str) -> Option<Vec<J>> {
    let name = py_name(shell_env)?;
    let shell = if name.is_empty() {
        "unknown".to_owned()
    } else {
        name
    };
    let zsh = shell == "zsh";
    let mut out = vec![J::M(vec![
        ("check", s("shell")),
        ("value", s(shell)),
        ("ok", J::B(true)),
        ("status", s(if zsh { "warn" } else { "ok" })),
        (
            "safe",
            s(if zsh {
                "zsh does not split $F into words: loop over an array, or `${=F}`, or run the line with bash -c"
            } else {
                "quote every \"$var\"; loop over arrays, not split strings"
            }),
        ),
    ])];
    let (rc, text) = run(&["sed", "--version"]);
    let gnu = rc == 0 && text.contains("GNU");
    let (sed_rc, sed_path) = if gnu {
        (0, "sed".to_owned())
    } else {
        run(&["sh", "-c", "command -v sed"])
    };
    let bsd = sed_rc == 0
        && !sed_path.is_empty()
        && rc != 0
        && text.to_lowercase().contains("illegal option");
    let known = gnu || bsd;
    out.push(J::M(vec![
        ("check", s("sed")),
        ("value", s(if gnu { "GNU" } else if bsd { "BSD" } else { "unknown" })),
        ("ok", J::B(known)),
        ("status", s(if known { "warn" } else { "fail" })),
        (
            "safe",
            s(if gnu {
                "GNU sed is first on PATH, so `sed -i ''` fails: edit files with the Edit tool or Python, or `perl -pi -e`"
            } else if bsd {
                "BSD sed needs `sed -i ''`, which GNU sed refuses: edit files with the Edit tool or Python, or `perl -pi -e`"
            } else {
                "check that sed is installed and its version probe works before using it"
            }),
        ),
    ]));
    let (rc, text) = run(&["bash", "-c", "echo ${BASH_VERSINFO[0]}"]);
    if !text.is_ascii() {
        return None; // `str.isdigit` and `int` read other digits
    }
    let major: u64 = if rc == 0 && !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit()) {
        text.parse().ok()?
    } else {
        0
    };
    out.push(J::M(vec![
        ("check", s("bash")),
        (
            "value",
            s(if major > 0 {
                major.to_string()
            } else {
                "missing".to_owned()
            }),
        ),
        ("ok", J::B(major >= 4)),
        (
            "safe",
            s(if major >= 4 {
                "bash 4 or later: `declare -A` and `mapfile` work"
            } else {
                "bash 3 has no `declare -A` or `mapfile`: use a plain list, or Python"
            }),
        ),
    ]));
    let (rc, text) = run(&["sh", "-c", "command -v python3"]);
    let found = rc == 0 && !text.is_empty();
    out.push(J::M(vec![
        ("check", s("python3")),
        ("value", s(if found { shown(&text) } else { "missing".to_owned() })),
        ("ok", J::B(found)),
        ("status", s(if found { "warn" } else { "fail" })),
        (
            "safe",
            s(if found {
                "bare python3 lacks a project's packages: run tests with `uv run python -m unittest` (or pytest), or the project's `.venv/bin/python`"
            } else {
                "python3 is missing: restore it on PATH or use the project's verified interpreter"
            }),
        ),
    ]));
    out.push(J::M(vec![
        ("check", s("push guard")),
        ("value", s("on")),
        ("ok", J::B(true)),
        ("status", s("warn")),
        (
            "safe",
            s("a `$VAR` in a gh or git write is blocked: write the literal value in the command"),
        ),
    ]));
    Some(out)
}

// ---------- MCP servers (`mcp_check.check`) ----------

const DEFAULT_LAUNCHD_PATH: &str = "/usr/bin:/bin:/usr/sbin:/sbin";
const GITHUB_REPAIR: &str = "after the owner approves changing Claude connector settings, run careerbrew day start --fix --yes; reconnect with the host's supported tool and recheck; no token belongs in chat";
const OWNERSHIP_UNREADABLE: &str =
    "connector source ownership is unreadable; repair the agentbrew source registry and retry";
const AGENTBREW_OWNS: &str = "agentbrew owns this connector: change its registered source, then run agentbrew sync; do not edit the generated Claude settings";

fn mcp_row(check: String, value: String, ok: bool, safe: String) -> J {
    J::M(vec![
        ("check", s(check)),
        ("value", s(value)),
        ("ok", J::B(ok)),
        ("safe", s(safe)),
    ])
}

/// `mcp_check._launchctl(var)`: Some(None) when the probe fails; None
/// refuses output Python cannot decode (its `ValueError` changes the row).
fn launchctl(var: &str) -> Result<Option<String>, ()> {
    let Some((code, out, err)) = capture(&["launchctl", "getenv", var], None, 5) else {
        return Ok(None);
    };
    let (Ok(out), Ok(_)) = (String::from_utf8(out), String::from_utf8(err)) else {
        return Err(());
    };
    Ok((code == 0).then(|| out.trim_matches(py_space).to_owned()))
}

/// `str(server.get(key) or "")`; None refuses a value `str` would spell
/// (a number, a list).
fn text_field(server: &Map<String, Value>, key: &str) -> Option<String> {
    match server.get(key) {
        Some(Value::String(text)) => Some(text.clone()),
        Some(value) if truthy(value) => None,
        _ => Some(String::new()),
    }
}

/// `VAR.findall(text)` for `\$\{([A-Za-z_][A-Za-z0-9_]*)(?::-[^}]*)?\}`.
fn var_names(text: &str, out: &mut std::collections::BTreeSet<String>) {
    let b = text.as_bytes();
    let mut i = 0;
    while i + 1 < b.len() {
        if b[i] == b'$' && b[i + 1] == b'{' {
            let start = i + 2;
            let mut end = start;
            if end < b.len() && (b[end].is_ascii_alphabetic() || b[end] == b'_') {
                end += 1;
                while end < b.len() && (b[end].is_ascii_alphanumeric() || b[end] == b'_') {
                    end += 1;
                }
                let name = &text[start..end];
                if end < b.len() && b[end] == b'}' {
                    out.insert(name.to_owned());
                    i = end + 1;
                    continue;
                }
                if b[end..].starts_with(b":-") {
                    if let Some(close) = b[end + 2..].iter().position(|c| *c == b'}') {
                        out.insert(name.to_owned());
                        i = end + 2 + close + 1;
                        continue;
                    }
                }
            }
        }
        i += 1;
    }
}

/// `mcp_check._vars_in(server)`, sorted. None refuses.
fn vars_in(server: &Map<String, Value>) -> Option<Vec<String>> {
    let mut found = std::collections::BTreeSet::new();
    var_names(&text_field(server, "url")?, &mut found);
    for key in ["headers", "http_headers"] {
        if let Some(Value::Object(headers)) = server.get(key) {
            for value in headers.values() {
                var_names(value.as_str()?, &mut found);
            }
        }
    }
    if let Some(Value::Object(refs)) = server.get("env_http_headers") {
        for value in refs.values() {
            if let Some(name) = value.as_str().filter(|n| !n.is_empty()) {
                found.insert(name.to_owned());
            }
        }
    }
    if let Some(name) = server
        .get("bearer_token_env_var")
        .and_then(Value::as_str)
        .filter(|n| !n.is_empty())
    {
        found.insert(name.to_owned());
    }
    Some(found.into_iter().collect())
}

/// `mcp_check._github_auth_header(server)` is not None. None refuses.
fn github_header(server: &Map<String, Value>) -> Option<bool> {
    let url = text_field(server, "url")?;
    let Ok(split) = rest::urlsplit(&url)? else {
        return Some(false);
    };
    let Ok(port) = split.port() else {
        return Some(false);
    };
    if split.scheme != "https"
        || !matches!(
            split.hostname().as_deref(),
            Some("github.com" | "api.github.com" | "api.githubcopilot.com")
        )
        || split.has_userinfo()
        || !matches!(port, None | Some(443))
    {
        return Some(false);
    }
    let kind = match server.get("type") {
        None => "http",
        Some(Value::String(kind)) => kind.as_str(),
        Some(_) => return Some(false),
    };
    if !matches!(kind, "http" | "sse") || server.contains_key("headersHelper") {
        return Some(false);
    }
    let Some(Value::Object(headers)) = server.get("headers") else {
        return Some(false);
    };
    let keys: Vec<&String> = headers
        .keys()
        .filter(|k| k.is_ascii() && k.eq_ignore_ascii_case("authorization"))
        .collect();
    if keys.len() != 1 {
        return Some(false);
    }
    let Some(value) = headers[keys[0].as_str()].as_str() else {
        return Some(false);
    };
    // `(?i:Bearer)\s+\$\{GITHUB_TOKEN\}`, the whole value.
    if value.len() < 6 || !value.is_char_boundary(6) || !value[..6].eq_ignore_ascii_case("bearer") {
        return Some(false);
    }
    let rest = &value[6..];
    let tail = rest.trim_start_matches(py_space);
    Some(tail.len() < rest.len() && tail == "${GITHUB_TOKEN}")
}

/// `mcp_check._check_source_ownership(name)`: Some(Some(message)) for its
/// `ValueError`. None refuses a registry this YAML reader cannot read.
fn ownership(home: &Path, name: &str) -> Option<Option<String>> {
    let path = home.join(".config/agentbrew/state.yaml");
    if !path.exists() && !path.is_symlink() {
        return Some(None);
    }
    let unreadable = Some(Some(OWNERSHIP_UNREADABLE.to_owned()));
    let Ok(text) = std::fs::read_to_string(&path) else {
        return unreadable;
    };
    let state = careerbrew_vault::json_yaml::yaml_read(&text).ok()?;
    if !matches!(state, Canon::Map(_)) {
        return unreadable;
    }
    let items = match get(&state, "mcpServers") {
        None => Vec::new(),
        Some(Canon::List(items)) => items.clone(),
        Some(_) => return unreadable,
    };
    let mut owned = false;
    for item in &items {
        match (item, get(item, "name")) {
            (Canon::Map(_), Some(Canon::Str(n))) => owned |= n == name,
            _ => return unreadable,
        }
    }
    Some(owned.then(|| AGENTBREW_OWNS.to_owned()))
}

/// `mcp_check._github_cli_token()`.
pub(super) fn github_cli_token() -> Option<String> {
    probe_token(Command::new(which("gh")?), Duration::from_secs(8))
}

fn probe_token(mut command: Command, timeout: Duration) -> Option<String> {
    let mut child = command
        .args(["auth", "token", "--hostname", "github.com"])
        .env_remove("GH_TOKEN")
        .env_remove("GITHUB_TOKEN")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let finish = |child: &mut std::process::Child| {
        let _ = child.kill();
        let _ = child.wait();
    };
    let Some(mut pipe) = child.stdout.take() else {
        finish(&mut child);
        return None;
    };
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut data = Vec::new();
        let mut chunk = [0u8; 4097];
        loop {
            match pipe.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => {
                    data.extend_from_slice(&chunk[..n]);
                    if data.len() > 4096 {
                        let _ = send.send(None);
                        return;
                    }
                }
                Err(_) => {
                    let _ = send.send(None);
                    return;
                }
            }
        }
        let _ = send.send(Some(data));
    });
    let deadline = Instant::now() + timeout;
    let data = match receive.recv_timeout(timeout) {
        Ok(Some(data)) => data,
        _ => {
            finish(&mut child);
            return None;
        }
    };
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(5));
            }
            _ => {
                finish(&mut child);
                return None;
            }
        }
    };
    if !status.success() {
        return None;
    }
    let text = String::from_utf8(data).ok()?;
    let token = text.trim_matches(py_space);
    (!token.is_empty() && !token.chars().any(|c| py_space(c) || (c as u32) < 32))
        .then(|| token.to_owned())
}

/// `os.access(path, os.X_OK)`, through `test -x`.
fn x_ok(path: &str) -> bool {
    Command::new("/bin/test")
        .args(["-x", path])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// `shutil._access_check(path, os.X_OK)`: exists, executable, no folder.
fn access_check(path: &str) -> bool {
    std::fs::metadata(path).is_ok_and(|m| !m.is_dir()) && x_ok(path)
}

/// `(isabs(command) and os.access(command, X_OK)) or which(command,
/// path=launchd_path)`.
fn command_found(command: &str, launchd_path: &str) -> bool {
    if command.starts_with('/') && x_ok(command) {
        return true;
    }
    if command.contains('/') {
        return access_check(command);
    }
    let mut seen: Vec<&str> = Vec::new();
    for dir in launchd_path.split(':') {
        if seen.contains(&dir) {
            continue;
        }
        seen.push(dir);
        let name = if dir.is_empty() {
            command.to_owned()
        } else {
            Path::new(dir).join(command).display().to_string()
        };
        if access_check(&name) {
            return true;
        }
    }
    false
}

/// `socket.create_connection((host, port), timeout=1)` succeeds.
fn port_open(host: &str, port: u32) -> bool {
    use std::net::{TcpStream, ToSocketAddrs};
    let Ok(port) = u16::try_from(port) else {
        return false;
    };
    let Ok(addrs) = (host, port).to_socket_addrs() else {
        return false;
    };
    addrs
        .into_iter()
        .any(|a| TcpStream::connect_timeout(&a, Duration::from_secs(1)).is_ok())
}

/// `mcp_check.check(entries, repair_host=host)` over a non-empty map: Err
/// is a `ValueError` (launchd output that does not decode, a URL or port
/// `urlsplit` refuses), which makes the host one unreadable row.
fn host_rows(host: &str, servers: &Map<String, Value>, home: &Path) -> Option<Result<Vec<J>, ()>> {
    check_servers(host, servers, home, launchctl, github_cli_token)
}

fn check_servers(
    host: &str,
    servers: &Map<String, Value>,
    home: &Path,
    launchctl: impl Fn(&str) -> Result<Option<String>, ()>,
    github_cli_token: impl Fn() -> Option<String>,
) -> Option<Result<Vec<J>, ()>> {
    let Ok(launchd_path) = launchctl("PATH") else {
        return Some(Err(()));
    };
    let launchd_path = launchd_path
        .filter(|p| !p.is_empty())
        .unwrap_or_else(|| DEFAULT_LAUNCHD_PATH.to_owned());
    let mut rows = Vec::new();
    for (name, server) in servers {
        let server = server.as_object()?;
        let check = format!("mcp {host}:{name}");
        let mut values: Vec<(String, Option<String>)> = Vec::new();
        for var in vars_in(server)? {
            let Ok(value) = launchctl(&var) else {
                return Some(Err(()));
            };
            values.push((var, value));
        }
        let empty: Vec<&str> = values
            .iter()
            .filter(|(_, v)| v.as_deref().is_some_and(str::is_empty))
            .map(|(k, _)| k.as_str())
            .collect();
        let header = host == "claude" && github_header(server)?;
        if !empty.is_empty() {
            let mut safe = format!(
                "the desktop app sees {} empty: `launchctl setenv {} <value>`, then restart the app",
                empty.join(", "),
                empty[0]
            );
            if header && empty == ["GITHUB_TOKEN"] {
                safe = ownership(home, name)?.unwrap_or_else(|| GITHUB_REPAIR.to_owned());
            }
            rows.push(mcp_row(check, "empty launchd var".into(), false, safe));
            continue;
        }
        let token = values
            .iter()
            .find(|(k, _)| k == "GITHUB_TOKEN")
            .and_then(|(_, v)| v.clone())
            .unwrap_or_default();
        if header && !token.is_empty() {
            if let Some(github) = github_cli_token() {
                if careerbrew_setup::preflight::github_mismatch(&token, &github) {
                    rows.push(mcp_row(
                        check,
                        "GitHub credential mismatch".into(),
                        false,
                        ownership(home, name)?.unwrap_or_else(|| {
                            careerbrew_setup::preflight::GITHUB_MISMATCH_REPAIR.to_owned()
                        }),
                    ));
                    continue;
                }
            }
        }
        let url = text_field(server, "url")?;
        if !url.is_empty() {
            let Ok(split) = rest::urlsplit(&url)? else {
                return Some(Err(()));
            };
            if let Some(host_name) = split.hostname() {
                if matches!(host_name.as_str(), "localhost" | "127.0.0.1" | "::1") {
                    let Ok(port) = split.port() else {
                        return Some(Err(()));
                    };
                    let port = match port {
                        Some(p) if p != 0 => p,
                        _ if split.scheme == "https" => 443,
                        _ => 80,
                    };
                    if !port_open(&host_name, port) {
                        rows.push(mcp_row(
                            check,
                            format!("port {port} closed"),
                            false,
                            format!("nothing answers on localhost:{port}: start the app that serves it (an IDE), or remove the server"),
                        ));
                    }
                }
            }
            continue;
        }
        let command = text_field(server, "command")?;
        if command.contains('\0') {
            return None;
        }
        if !command.is_empty() && !command_found(&command, &launchd_path) {
            rows.push(mcp_row(
                check,
                "command not on launchd PATH".into(),
                false,
                format!("the desktop app cannot find `{command}`: use its full path in the config, or `launchctl setenv PATH ...`, then restart the app"),
            ));
        }
    }
    if rows.is_empty() {
        rows.push(mcp_row(
            format!("mcp {host}"),
            format!("{} servers", servers.len()),
            true,
            "every MCP server resolves in the desktop app's launchd env".into(),
        ));
    }
    Some(Ok(rows))
}

/// `mcp_check.servers(path, strict=True)`: Ok holds the enabled entries,
/// Err is Python's `ValueError`. None refuses a file only Python reads.
fn mcp_servers(text: &str, toml: bool) -> Option<Result<Map<String, Value>, ()>> {
    let data = if toml {
        match rest::toml_loads(text)? {
            Ok(data) => data,
            Err(()) => return Some(Err(())),
        }
    } else {
        match serde_json::from_str::<Value>(text) {
            Ok(data) => data,
            Err(_) if text.contains("NaN") || text.contains("Infinity") || text.contains("\\u") => {
                return None
            }
            Err(_) => return Some(Err(())),
        }
    };
    let Value::Object(top) = data else {
        return Some(Err(()));
    };
    let found = match top.get(if toml { "mcp_servers" } else { "mcpServers" }) {
        None | Some(Value::Null) => return Some(Ok(Map::new())),
        Some(Value::Object(found)) => found,
        Some(_) => return Some(Err(())),
    };
    for entry in found.values() {
        let Some(entry) = entry.as_object() else {
            return Some(Err(()));
        };
        match entry.get("enabled") {
            Some(Value::Bool(false)) => continue,
            None | Some(Value::Bool(true)) => {}
            Some(_) => return Some(Err(())),
        }
        for field in ["headers", "http_headers", "env_http_headers"] {
            match entry.get(field) {
                None | Some(Value::Null) => {}
                Some(Value::Object(map)) if map.values().all(Value::is_string) => {}
                Some(_) => return Some(Err(())),
            }
        }
    }
    Some(Ok(found
        .iter()
        .filter(|(_, v)| v.is_object() && v.get("enabled") != Some(&Value::Bool(false)))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()))
}

/// `mcp_check.check()`: on macOS, the rows for the Claude and Codex
/// configs; elsewhere none. None refuses (exit 64).
fn mcp_rows(home: &Path) -> Option<Vec<J>> {
    if !cfg!(target_os = "macos") {
        return Some(Vec::new());
    }
    config_rows(home)
}

/// The rows of the two host configs. It runs on every platform, for tests.
fn config_rows(home: &Path) -> Option<Vec<J>> {
    let mut out = Vec::new();
    for (host, key, default) in [
        (
            "claude",
            "CAREERBREW_CLAUDE_CONFIG",
            home.join(".claude.json"),
        ),
        (
            "codex",
            "CAREERBREW_CODEX_CONFIG",
            home.join(".codex/config.toml"),
        ),
    ] {
        let value = env_text(key)?;
        let path = if value.is_empty() {
            default
        } else {
            expand(&value, home)?
        };
        if !path.exists() && !path.is_symlink() {
            continue;
        }
        let unreadable = mcp_row(
            format!("mcp {host} config"),
            "config unreadable or invalid".into(),
            false,
            format!("repair the {host} MCP config syntax/readability, then retry; config values are not shown"),
        );
        let toml = path.extension().is_some_and(|e| e == "toml");
        let Some(text) = std::fs::read(&path)
            .ok()
            .and_then(|bytes| String::from_utf8(bytes).ok())
        else {
            out.push(unreadable);
            continue;
        };
        let servers = match mcp_servers(&text, toml)? {
            Ok(servers) => servers,
            Err(()) => {
                out.push(unreadable);
                continue;
            }
        };
        if !servers.is_empty() {
            match host_rows(host, &servers, home)? {
                Ok(rows) => out.extend(rows),
                Err(()) => out.push(unreadable),
            }
        }
    }
    Some(out)
}

// ---------- the work command (`workflow_check.check`) ----------

/// `re.sub(r"(?ms)^\s*(```|~~~).*?^\s*\1[^\n]*$", "", text)`: each fenced
/// block, from its opening line to its first closing line, leaves the text.
/// Only the `~/` paths outside the blocks matter, so the blank lines the
/// pattern also takes are kept.
fn strip_fences(text: &str) -> String {
    let lines: Vec<&str> = text.split('\n').collect();
    let marker = |line: &str| {
        let rest = line.trim_start_matches(py_space);
        if rest.starts_with("```") {
            Some("```")
        } else if rest.starts_with("~~~") {
            Some("~~~")
        } else {
            None
        }
    };
    let mut keep = vec![true; lines.len()];
    let mut i = 0;
    while i < lines.len() {
        if let Some(open) = marker(lines[i]) {
            if let Some(close) = (i + 1..lines.len()).find(|&j| marker(lines[j]) == Some(open)) {
                for k in keep.iter_mut().take(close + 1).skip(i) {
                    *k = false;
                }
                i = close + 1;
                continue;
            }
        }
        i += 1;
    }
    lines
        .iter()
        .zip(&keep)
        .map(|(line, kept)| if *kept { *line } else { "" })
        .collect::<Vec<_>>()
        .join("\n")
}

/// `workflow_check` path scan: `careerbrew_setup::preflight::home_paths`, so
/// the native check and the setup preflight read paths one way (#933).
fn home_paths(text: &str) -> Vec<(String, bool)> {
    careerbrew_setup::preflight::home_paths(text)
}

/// `Path(p.rstrip(".:")).expanduser().exists()` for a `~/` path.
fn home_path_exists(raw: &str, home: &Path) -> bool {
    let stripped = raw.trim_end_matches(['.', ':']);
    let expanded = format!("{}{}", home.display(), &stripped[1..]);
    let path: PathBuf = Path::new(&expanded).components().collect();
    path.exists()
}

/// `Path(text).expanduser()` for a step file; None refuses `~user`.
fn expand(text: &str, home: &Path) -> Option<PathBuf> {
    if text == "~" || text.starts_with("~/") {
        Some(PathBuf::from(format!("{}{}", home.display(), &text[1..])))
    } else if text.starts_with('~') {
        None
    } else {
        Some(PathBuf::from(text))
    }
}

/// `workflow_check.command_report(repo)`: agentbrew's commands report, or
/// Null. None refuses output only Python's JSON reader takes.
fn command_report(repo: &Path) -> Option<Value> {
    let Some(binary) = which("agentbrew") else {
        return Some(Value::Null);
    };
    let binary = binary.display().to_string();
    let argv = [binary.as_str(), "commands", "list", "--json"];
    let Some((code, out, err)) = capture(&argv, Some(repo), 15) else {
        return Some(Value::Null);
    };
    let (Ok(out), Ok(_)) = (String::from_utf8(out), String::from_utf8(err)) else {
        return Some(Value::Null);
    };
    if code != 0 {
        return Some(Value::Null);
    }
    match serde_json::from_str::<Value>(&out) {
        Ok(report) => Some(report),
        Err(_) if out.contains("NaN") || out.contains("Infinity") || out.contains("\\u") => None,
        Err(_) => Some(Value::Null),
    }
}

/// `agent_workflows.command_report_ready(report, [source], required)`.
pub(crate) fn report_ready(report: &Value, source: &str, required: &[&str]) -> bool {
    let Some(map) = report.as_object() else {
        return false;
    };
    if !matches!(map.get("version"), Some(Value::Number(n)) if n.to_string() == "1") {
        return false;
    }
    let Some(commands) = map.get("commands").and_then(Value::as_array) else {
        return false;
    };
    let rows = careerbrew_setup::workflow::command_rows(commands, source);
    if rows.len() != 1 {
        return false;
    }
    let Some(targets) = rows[0].get("targets").and_then(Value::as_array) else {
        return false;
    };
    required.iter().all(|agent| {
        let found: Vec<&Value> = targets
            .iter()
            .filter(|t| t.get("agent").and_then(Value::as_str) == Some(*agent))
            .collect();
        found.len() == 1
            && found[0].get("ready") == Some(&Value::Bool(true))
            && found[0].get("status").and_then(Value::as_str) == Some("ready")
            && found[0]
                .get("path")
                .and_then(Value::as_str)
                .is_some_and(|p| p.starts_with('/'))
    })
}

/// Every `*.md` under `dir` (`Path.rglob`), symbolic links left out as
/// Python leaves them out. None refuses a folder it cannot list.
fn markdown_under(dir: &Path, out: &mut Vec<PathBuf>) -> Option<()> {
    for entry in std::fs::read_dir(dir).ok()? {
        let path = entry.ok()?.path();
        let meta = std::fs::symlink_metadata(&path).ok()?;
        if meta.file_type().is_symlink() {
            continue;
        }
        if path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.ends_with(".md"))
        {
            out.push(path.clone());
        }
        if meta.is_dir() {
            markdown_under(&path, out)?;
        }
    }
    Some(())
}

/// `workflow_check.reported_bodies(report, source, required)`. None
/// refuses.
fn reported_bodies(report: &Value, source: &str, required: &[&str]) -> Option<Vec<String>> {
    let mut texts = Vec::new();
    let Some(map) = report.as_object() else {
        return Some(texts);
    };
    let one = match map.get("version") {
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64() == Some(1.0),
        _ => false,
    };
    let Some(commands) = map.get("commands").and_then(Value::as_array) else {
        return Some(texts);
    };
    if !one {
        return Some(texts);
    }
    for row in careerbrew_setup::workflow::command_rows(commands, source) {
        let Some(targets) = row.get("targets").and_then(Value::as_array) else {
            continue;
        };
        for target in targets {
            if !target.is_object() {
                continue;
            }
            match target.get("agent") {
                Some(Value::Array(_) | Value::Object(_)) => return None, // unhashable
                Some(Value::String(agent)) if required.contains(&agent.as_str()) => {}
                _ => continue,
            }
            let Some(path) = target.get("path").and_then(Value::as_str) else {
                continue;
            };
            let selected = Path::new(path);
            if !path.starts_with('/') || selected.is_symlink() {
                continue;
            }
            let mut candidates = Vec::new();
            if selected.is_dir() {
                markdown_under(selected, &mut candidates)?;
            } else {
                candidates.push(selected.to_path_buf());
            }
            for candidate in candidates {
                if candidate.is_symlink() {
                    continue;
                }
                if let Some(text) = std::fs::read(&candidate)
                    .ok()
                    .and_then(|bytes| String::from_utf8(bytes).ok())
                {
                    texts.push(text);
                }
            }
        }
    }
    Some(texts)
}

/// The end of `start.labels`: each plugin's source checkout shows as
/// `plugin:<name>`.
pub(super) fn plugin_labels(installed: &[Installed], labels: &mut Vec<(String, String)>) {
    for p in installed.iter().filter(|p| !local_path(p).is_empty()) {
        if let Some(top) = toplevel(Path::new(local_path(p))) {
            let path = shown(&top);
            if !labels.iter().any(|(k, _)| *k == path) {
                labels.push((path, format!("plugin:{}", p.name)));
            }
        }
    }
}

/// The Agentfiles `check` reads for `workSteps`.
fn default_agentfiles(repo: &Path, home: &Path, installed: &[Installed]) -> Vec<PathBuf> {
    let mut files = vec![
        repo.join("Agentfile.yaml"),
        home.join(".config/agentbrew/Agentfile.yaml"),
    ];
    for p in installed.iter().filter(|p| !local_path(p).is_empty()) {
        files.push(Path::new(local_path(p)).join("Agentfile.yaml"));
    }
    files
}

/// `workflow_check.plugin_preflight(declared, show=may_show_business())`: the
/// lines of the failed checks over the plugins' own Agentfiles, steps and
/// step files; empty with no plugin. None refuses.
pub(in crate::steps) fn plugin_preflight(
    ctx: &Ctx,
    plan: &crate::steps::rust15::Plan,
) -> Option<Vec<String>> {
    let (steps, installed) = (plan.steps.as_slice(), plan.installed.as_slice());
    if installed.is_empty() {
        return Some(Vec::new());
    }
    let repo = crate::steps::unowned::repo_root()?;
    let home = PathBuf::from(std::env::var("HOME").ok()?);
    if !home.is_absolute() {
        return None;
    }
    let required = primary_agents(&home)?;
    let report = if required.is_empty() {
        Value::Null
    } else {
        command_report(&repo)?
    };
    let mut files = std::collections::BTreeSet::new();
    for p in installed {
        if !local_path(p).is_empty() {
            files.insert(Path::new(local_path(p)).join("Agentfile.yaml"));
        }
        files.insert(p.root.join("Agentfile.yaml"));
    }
    let files: Vec<PathBuf> = files.into_iter().collect();
    let found = check_facts(
        &repo,
        &home,
        steps,
        &required,
        &report,
        &files,
        Some(installed),
        &plan.skipped,
    )?;
    let mut lines: Vec<String> = found
        .rows()
        .into_iter()
        .filter(|row| !row.1)
        .map(|(check, _, value, safe)| format!("{check}: {value}. {safe}"))
        .collect();
    if !crate::steps::rust16::business_hidden(ctx) {
        lines.extend(found.lost);
        for path in &found.missing {
            lines.push(format!("missing instruction path: {path}"));
        }
        for step in &found.unresolved {
            lines.push(format!("unresolved step: {step}"));
        }
    }
    Some(lines)
}

/// What `workflow_check.check` finds.
struct Facts {
    ready: bool,
    missing: std::collections::BTreeSet<String>,
    optional: std::collections::BTreeSet<String>,
    lost: std::collections::BTreeSet<String>,
    unresolved: Vec<String>,
}

impl Facts {
    /// The four rows: `check`, `ok`, `value` and `safe`.
    fn rows(&self) -> [(&'static str, bool, String, &'static str); 4] {
        let ready = if self.ready {
            "ready"
        } else {
            "missing, stale or readiness unavailable"
        };
        let optional = if self.optional.is_empty() {
            String::new()
        } else {
            format!(", {} optional path(s) not found", self.optional.len())
        };
        [
            ("installed-command", self.ready, ready.to_owned(), "preserve and adopt edited /work copies into the source, then run agentbrew sync; never remove an unknown owner edit"),
            ("command-paths", self.missing.is_empty(), format!("{} missing path(s){optional}", self.missing.len()), "repair the missing ~/ paths in the installed /work source, then agentbrew sync"),
            ("plan-steps", self.lost.is_empty(), format!("{} missing legacy step(s)", self.lost.len()), "move Agentfile workSteps into the plugin manifest work_steps, then careerbrew plugin refresh"),
            ("step-files", self.unresolved.is_empty(), format!("{} unresolved step(s)", self.unresolved.len()), "repair each source_error in careerbrew day run --json; restore its declared file in its owning source"),
        ]
    }
}

/// The texts `check` reads for a plugin's step when `plugin_roots` holds its
/// origin: its own fields, then its file. False for a file it cannot read
/// inside the plugin.
fn plugin_texts(step: &Value, file: &Path, root: &Path, texts: &mut Vec<String>) -> Option<bool> {
    for key in ["about", "verify", "cycle", "review_ask_cycle"] {
        match step.get(key) {
            None => {}
            Some(value) => texts.push(value.as_str()?.to_owned()),
        }
    }
    for key in ["watch", "uses", "scope"] {
        match step.get(key) {
            None => {}
            Some(Value::Array(items)) => {
                for item in items {
                    texts.push(item.as_str()?.to_owned());
                }
            }
            Some(_) => return None,
        }
    }
    let inside = std::fs::canonicalize(file)
        .ok()
        .zip(std::fs::canonicalize(root).ok())
        .is_some_and(|(file, root)| file.starts_with(root));
    let text = inside.then(|| std::fs::read_to_string(file).ok()).flatten();
    let read = text.is_some();
    texts.extend(text);
    Some(read)
}

/// `check`'s facts. `plugins` is `plugin_roots`: with it, a step with no file
/// is not counted, and a plugin step's own texts are read too.
#[allow(clippy::too_many_arguments)]
fn check_facts(
    repo: &Path,
    home: &Path,
    steps: &[Value],
    required: &[&str],
    report: &Value,
    agentfiles: &[PathBuf],
    plugins: Option<&[Installed]>,
    skipped: &[careerbrew_workday::gate::Skipped],
) -> Option<Facts> {
    let (ready, first, installed) = match careerbrew_setup::workflow::work_command(repo).ok()? {
        Some((path, text)) => {
            let source = path.to_str()?;
            (
                required.is_empty() || report_ready(report, source, required),
                text,
                reported_bodies(report, source, required)?,
            )
        }
        None => (false, String::new(), Vec::new()),
    };
    let mut texts = vec![first];
    texts.extend(installed);
    let mut unresolved = Vec::new();
    for step in steps {
        let name = step.get("step").and_then(Value::as_str)?;
        let origin = step.get("from").and_then(Value::as_str).unwrap_or("");
        let root = plugins.and_then(|list| {
            list.iter()
                .find(|p| origin.strip_prefix("plugin:") == Some(p.name.as_str()))
        });
        let file = match step.get("path").and_then(Value::as_str) {
            Some(path) if !path.is_empty() => Some(expand(path, home)?),
            _ => None,
        };
        // Python adds the step's fields before it looks at the file.
        let mut own = Vec::new();
        let read = match (&root, &file) {
            (Some(p), Some(file)) => plugin_texts(step, file, &p.root, &mut own)?,
            (Some(p), None) => {
                plugin_texts(step, Path::new(""), &p.root, &mut own)?;
                true
            }
            (None, _) => true,
        };
        texts.extend(own);
        match &file {
            None if plugins.is_none() => unresolved.push(name.to_owned()),
            None => {}
            Some(file) if !file.is_file() || !read => unresolved.push(name.to_owned()),
            Some(_) => {}
        }
    }
    let mut missing: std::collections::BTreeSet<String> = Default::default();
    let mut optional: std::collections::BTreeSet<String> = Default::default();
    for text in &texts {
        for (p, fallback) in home_paths(&strip_fences(text)) {
            if !home_path_exists(&p, home) {
                if fallback {
                    optional.insert(p);
                } else {
                    missing.insert(p);
                }
            }
        }
    }
    let mut lost = careerbrew_setup::preflight::unplanned_steps(steps, agentfiles);
    // A step the gate left out is planned, not lost (issue #35).
    for step in skipped {
        lost.remove(&format!("unplanned Agentfile step: {}", step.step));
    }
    Some(Facts {
        ready,
        missing,
        optional,
        lost,
        unresolved,
    })
}

/// `workflow_check.check(declared)` with its default Agentfiles; `required`
/// names the primary agents, whose installed `/work` copies agentbrew
/// reports. None refuses.
fn workflow_rows(
    repo: &Path,
    home: &Path,
    steps: &[Value],
    required: &[&str],
    installed: &[Installed],
    skipped: &[careerbrew_workday::gate::Skipped],
) -> Option<Vec<J>> {
    let report = if required.is_empty() {
        Value::Null
    } else {
        command_report(repo)?
    };
    let files = default_agentfiles(repo, home, installed);
    workflow_rows_with_report(repo, home, steps, required, &report, &files, skipped)
}

fn workflow_rows_with_report(
    repo: &Path,
    home: &Path,
    steps: &[Value],
    required: &[&str],
    report: &Value,
    agentfiles: &[PathBuf],
    skipped: &[careerbrew_workday::gate::Skipped],
) -> Option<Vec<J>> {
    let found = check_facts(
        repo, home, steps, required, report, agentfiles, None, skipped,
    )?;
    let rows = found.rows().into_iter().map(|(check, ok, value, safe)| {
        J::M(vec![
            ("check", s(check)),
            ("ok", J::B(ok)),
            ("value", s(value)),
            ("safe", s(safe)),
        ])
    });
    Some(rows.collect())
}

/// `cron_check.check(env)` with no saved loop (the plan home has none).
/// `cron_check.check`: the goal hook beside the session crons still running.
/// None refuses a loop record Python stops on.
fn cron_row(goal: &str, root: &Path) -> Option<J> {
    let active = goal.to_lowercase();
    let known = matches!(active.as_str(), "0" | "1" | "true" | "false");
    let on = matches!(active.as_str(), "1" | "true");
    let state = if on {
        "active"
    } else if known {
        "inactive"
    } else {
        "unknown"
    };
    // The loader makes `day/`, so a home with no loop record skips it.
    let loops = if root.join("day/loops.json").exists() {
        careerbrew_workexec::watch::load(root).ok()?
    } else {
        Value::Null
    };
    let crons = loops["loops"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|row| row["kind"] == "cron" && !truthy(&row["stopped"]))
        .count();
    Some(J::M(vec![
        ("check", s("goal and cron")),
        ("ok", J::B(crons == 0 || (known && !on))),
        ("value", s(format!("goal hook {state}; {crons} active session cron(s)"))),
        ("safe", s("session cron jobs fire only while idle: run careerbrew day loop catch-up at each turn start; the host supplies CAREERBREW_GOAL_ACTIVE=1 only while its goal hook is active")),
    ]))
}

// ---------- the home beyond the plan ----------

/// `pm_promises.view` over `projects.records()` finds no PM promise and
/// raises nothing. None refuses.
pub(crate) fn projects_ok(root: &Path) -> Option<()> {
    let rel = "work/projects.yaml";
    if !root.join(rel).exists() {
        return Some(());
    }
    let data = careerbrew_workday::read_yaml(root, rel, Value::Object(Map::new())).ok()?;
    let projects = match &data {
        Value::Object(top) => top.get("projects").cloned().unwrap_or(Value::Null),
        other if !truthy(other) => Value::Null,
        _ => return None,
    };
    let projects = match projects {
        Value::Object(projects) => projects,
        other if !truthy(&other) => return Some(()),
        _ => return None,
    };
    for project in projects.values() {
        let project = project.as_object()?;
        match project.get("promise") {
            Some(Value::Object(promise)) => {
                if promise.get("source").and_then(Value::as_str) == Some("pm-update")
                    && !promise
                        .get("pm_day")
                        .and_then(Value::as_str)
                        .is_some_and(crate::steps::rust16::day_form)
                {
                    return None;
                }
            }
            Some(other) if truthy(other) => return None,
            _ => {}
        }
    }
    Some(())
}

/// `machine.info()` reads as a mapping (`machine_rule` asks it for the
/// role). None refuses.
pub(in crate::steps) fn machine_ok(root: &Path) -> Option<()> {
    if !root.join("machine.yaml").exists() {
        return Some(());
    }
    let data =
        careerbrew_workday::read_yaml(root, "machine.yaml", Value::Object(Map::new())).ok()?;
    (data.is_object() || !truthy(&data)).then_some(())
}

/// What `end.morning` reads, checked before any write.
struct Morning {
    /// The newest handoff day before today, and its items.
    from: Option<NaiveDate>,
    items: Vec<Map<String, Value>>,
    /// Today's open question records (`questions.open_records`).
    live: Vec<Value>,
}

/// A recheck `questions.check_one` runs here as Python does: a command
/// splits as `shlex` does (`questions.run_verify` errors otherwise), and
/// the sign-in probe is one `rest::probe` runs. None refuses.
fn recheck_ok(recheck: &str, probe: &str) -> Option<()> {
    match careerbrew_workday::questions::kind(recheck).as_str() {
        "command" => rest::probe_ok(recheck),
        "signin" if !probe.is_empty() => rest::probe_ok(probe),
        _ => Some(()),
    }
}

/// An optional text field: absent or falsy, or a string. None refuses.
fn opt_text(item: &Map<String, Value>, key: &str) -> Option<String> {
    match item.get(key) {
        Some(Value::String(text)) => Some(text.clone()),
        Some(value) if truthy(value) => None,
        _ => Some(String::new()),
    }
}

/// The stop of a command that lists the handoffs by name: Python fails there
/// on a sync copy. None when the day folder holds no copy.
pub(crate) fn handoff_copy_stop(root: &Path, terms: &[String], story: &str) -> Option<Outcome> {
    let name = handoff_copy_name(root)?;
    let message = format!(
        "day/{name} is a copy of a handoff file; move or delete it, then run the command again"
    );
    Some(crate::steps::rust16::fail(
        &crate::steps::say_text(&message, terms),
        story,
    ))
}

/// The first handoff copy in the day folder, by name.
fn handoff_copy_name(root: &Path) -> Option<String> {
    std::fs::read_dir(root.join("day"))
        .ok()?
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| crate::steps::rust15::handoff_copy(&format!("day/{name}")))
        .min()
}

/// `end.last_handoff_day(today)`, its items and the open questions. None
/// refuses.
fn morning_plan(root: &Path, today: NaiveDate, probe: &str) -> Option<Morning> {
    let mut from: Option<NaiveDate> = None;
    if let Ok(entries) = std::fs::read_dir(root.join("day")) {
        for entry in entries {
            let name = entry.ok()?.file_name().into_string().ok()?;
            let Some(stem) = name
                .strip_prefix("handoff-")
                .and_then(|rest| rest.strip_suffix(".json"))
            else {
                continue;
            };
            if stem.len() != 10 {
                return None; // `date.fromisoformat` reads other forms
            }
            let day = NaiveDate::parse_from_str(stem, "%Y-%m-%d").ok()?;
            if day < today && from.is_none_or(|best| day > best) {
                from = Some(day);
            }
        }
    }
    let live = careerbrew_workday::questions::open_records(root, today).ok()?;
    let Some(day) = from else {
        return Some(Morning {
            from,
            items: Vec::new(),
            live,
        });
    };
    let rel = format!("day/handoff-{day}.json");
    let stored = careerbrew_workday::read_json(root, &rel, Value::Object(Map::new())).ok()?;
    let items = match &stored {
        Value::Object(top) => match top.get("items") {
            None => Vec::new(),
            Some(Value::Array(items)) => items.clone(),
            Some(_) => return None,
        },
        other if !truthy(other) => Vec::new(),
        _ => return None,
    };
    let mut out = Vec::new();
    for item in items {
        let Value::Object(item) = item else {
            return None;
        };
        item.get("id").and_then(Value::as_str)?;
        let section = item.get("section").and_then(Value::as_str)?;
        if section == "questions" {
            opt_text(&item, "question")?;
        } else {
            let recheck = opt_text(&item, "recheck")?;
            opt_text(&item, "source")?;
            if !recheck.is_empty() {
                recheck_ok(&recheck, probe)?;
            }
        }
        out.push(item);
    }
    for q in &live {
        let recheck = q.get("recheck").and_then(Value::as_str).unwrap_or("");
        recheck_ok(recheck, probe)?;
    }
    Some(Morning {
        from,
        items: out,
        live,
    })
}

/// One pending session of the last work day. Its project name and saved next
/// step show only where business text may show.
fn carried_j(pending: &careerbrew_workday::morning::Pending, hidden: bool, terms: &[String]) -> J {
    let mut row = vec![
        ("id", s(pending.id.clone())),
        ("day", s(pending.day.clone())),
        ("handoff", J::B(!pending.next.is_empty())),
    ];
    if !hidden {
        row.push(("project", s(pending.project.clone())));
        if !pending.next.is_empty() {
            let next = careerbrew_policy::outputs::redact(&pending.next, terms);
            row.push(("next", s(next)));
        }
    }
    J::M(row)
}

fn say_carried(rows: &[J], reopen: bool, say: &mut impl FnMut(&str)) {
    let Some(first) = rows.first() else {
        return;
    };
    let ask = if reopen {
        "reopen each one now (work_session_reopen is on)"
    } else {
        "offer them to the user; open none until the user picks"
    };
    say(&format!(
        "pending from {}: {} session(s); {ask}",
        jt(first, "day"),
        rows.len()
    ));
    for row in rows {
        let (project, id) = (jt(row, "project"), jt(row, "id"));
        let next = match jf(row, "handoff") {
            Some(J::B(true)) if jt(row, "next").is_empty() => {
                "a handoff is saved: careerbrew work session list --json"
            }
            Some(J::B(true)) => jt(row, "next"),
            _ => "no handoff yet",
        };
        if project.is_empty() {
            say(&format!("  {id}: {next}"));
            say("    the project name is hidden here: run careerbrew day start in your terminal");
            continue;
        }
        say(&format!("  {project} ({id}): {next}"));
        say(&format!(
            "    careerbrew work session open {project} --id <new session id>; sections: careerbrew work session handoff {id} template"
        ));
    }
}

/// The text lines `cmd_day_start` prints for the morning recheck: a count
/// line, each item that did not close, and where to see the open items.
fn say_handoff(handoff: &J, say: &mut impl FnMut(&str)) {
    fn field<'a>(m: &'a J, key: &str) -> Option<&'a J> {
        match m {
            J::M(pairs) => pairs.iter().find(|(k, _)| *k == key).map(|(_, v)| v),
            _ => None,
        }
    }
    fn text<'a>(m: &'a J, key: &str) -> &'a str {
        match field(m, key) {
            Some(J::S(v)) => v.as_str(),
            _ => "",
        }
    }
    let from = text(handoff, "from");
    let items: &[J] = match field(handoff, "items") {
        Some(J::L(items)) => items,
        _ => &[],
    };
    if from.is_empty() {
        for item in items {
            say(&format!("    [{}] {}", text(item, "id"), text(item, "why")));
        }
        return;
    }
    let count = |st: &str| items.iter().filter(|i| text(i, "state") == st).count();
    say(&format!(
        "  handoff from {from}: {} item(s) rechecked: {} still open, {} closed (dropped), {} for an agent to check, {} unknown",
        items.len(),
        count("open"),
        count("closed"),
        count("agent"),
        count("unknown")
    ));
    for i in items {
        if text(i, "state") != "closed" {
            say(&format!(
                "    [{}] {} {}: {}",
                text(i, "id"),
                text(i, "section"),
                text(i, "state"),
                text(i, "why")
            ));
        }
    }
    say("  the open items: careerbrew day handoff show");
}

/// `end.morning(today)`: each item of the last handoff, rechecked; a closed
/// one leaves the handoff. None stops (an unexpected error).
fn morning(root: &Path, plan: &Morning, until: Instant) -> Option<J> {
    use careerbrew_workday::questions::{check_until, close};
    use rest::StartRechecks;
    let Some(from) = plan.from else {
        return Some(J::M(vec![("from", s("")), ("items", J::L(Vec::new()))]));
    };
    let mut out = Vec::new();
    let (mut closed, mut open) = (0, 0);
    for item in &plan.items {
        let id = item.get("id").and_then(Value::as_str)?;
        let section = item.get("section").and_then(Value::as_str)?;
        // Hand-added h- items have no question record. Older linked items
        // may use their own question id instead of a separate field.
        let manual = section == "questions"
            && id.starts_with("h-")
            && opt_text(item, "question")?.is_empty();
        let (state, why) = if manual {
            ("open".to_owned(), "no recheck: close it by hand".to_owned())
        } else if section == "questions" {
            let key = opt_text(item, "question")?;
            let key = if key.is_empty() { id } else { key.as_str() };
            let live = plan
                .live
                .iter()
                .find(|q| q.get("id").and_then(Value::as_str) == Some(key));
            match live {
                None => (
                    "closed".to_owned(),
                    "the question was closed since".to_owned(),
                ),
                Some(q) => {
                    let (state, why) = check_until(root, q, &StartRechecks, until).ok()?;
                    if state == "closed" {
                        let qid = q.get("id").and_then(Value::as_str)?;
                        let day =
                            careerbrew_workday::day(q.get("day").and_then(Value::as_str)?).ok()?;
                        if close(root, qid, &why, day, Some(q)).ok()? {
                            (state, why)
                        } else {
                            (
                                "open".to_owned(),
                                "the question changed during its recheck".to_owned(),
                            )
                        }
                    } else {
                        (state, why)
                    }
                }
            }
        } else {
            let recheck = opt_text(item, "recheck")?;
            if recheck.is_empty() {
                (
                    "open".to_owned(),
                    "no recheck: verify it live before acting".to_owned(),
                )
            } else {
                let source = opt_text(item, "source")?;
                let source = if source.is_empty() {
                    "agent".to_owned()
                } else {
                    source
                };
                let q = serde_json::json!({"recheck": recheck, "source": source});
                check_until(root, &q, &StartRechecks, until).ok()?
            }
        };
        if state == "closed" {
            careerbrew_day::handoff::done(root, id, from).ok()?;
            closed += 1;
        }
        if state == "open" {
            open += 1;
        }
        out.push(J::M(vec![
            ("id", s(id)),
            ("section", s(section)),
            ("state", s(state)),
            ("why", s(why)),
        ]));
    }
    careerbrew_workday::emit(
        root,
        "workday.morning",
        serde_json::json!({"items": out.len(), "closed": closed, "open": open}),
    )
    .ok()?;
    Some(J::M(vec![
        ("from", s(from.format("%Y-%m-%d").to_string())),
        ("items", J::L(out)),
    ]))
}

/// `start.needs_attention` over a row this module built: (label, row text).
fn attention(row: &J) -> Option<(&'static str, String)> {
    let J::M(pairs) = row else {
        return None;
    };
    let field = |key: &str| pairs.iter().find(|(k, _)| *k == key).map(|(_, v)| v);
    let text = |key: &str| match field(key) {
        Some(J::S(t)) => t.clone(),
        _ => String::new(),
    };
    let warn = text("status") == "warn";
    let ok = matches!(field("ok"), Some(J::B(true)));
    if !warn && ok {
        return None;
    }
    Some((
        if warn { "warn" } else { "trap" },
        format!("{} {}: {}", text("check"), text("value"), text("safe")),
    ))
}

fn preflight_lines(rows: &[J]) -> impl Iterator<Item = String> + '_ {
    rows.iter()
        .filter_map(attention)
        .map(|(label, text)| format!("  {label}  {text}"))
}

fn start_json(record: &J) -> String {
    let mut out = String::new();
    dump(record, &mut out);
    out.push('\n');
    out
}

#[test]
fn legacy_preflight_rows_keep_their_guidance_and_json() {
    let row = |name, value, ok, safe, status: Option<&str>| {
        let mut fields = vec![
            ("check", s(name)),
            ("value", s(value)),
            ("ok", J::B(ok)),
            ("safe", s(safe)),
        ];
        if let Some(status) = status {
            fields.push(("status", s(status)));
        }
        J::M(fields)
    };
    let rows = vec![
        row("shell", "zsh", true, "use an array", Some("warn")),
        row("legacy", "old", false, "legacy guidance", None),
        row("mcp synthetic", "failed", false, "repair", None),
        row("normal", "ok", true, "none", None),
    ];
    assert_eq!(
        rows.iter().filter(|row| attention(row).is_some()).count(),
        3
    );
    assert_eq!(
        preflight_lines(&rows).collect::<Vec<_>>(),
        [
            "  warn  shell zsh: use an array",
            "  trap  legacy old: legacy guidance",
            "  trap  mcp synthetic failed: repair",
        ]
    );
    let output = start_json(&J::M(vec![("preflight", J::L(rows))]));
    let report: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(
        report["preflight"],
        serde_json::json!([
            {"check":"shell","value":"zsh","ok":true,"safe":"use an array","status":"warn"},
            {"check":"legacy","value":"old","ok":false,"safe":"legacy guidance"},
            {"check":"mcp synthetic","value":"failed","ok":false,"safe":"repair"},
            {"check":"normal","value":"ok","ok":true,"safe":"none"},
        ])
    );
}

/// `start.SIGNIN_ASK`.
const SIGNIN_ASK: &str = "Sign in once in the shared browser for today's sign-in steps ({steps}), then run `careerbrew day start` again. Until then they run after every other step.";

/// A field of a mapping this module built.
fn jf<'a>(m: &'a J, key: &str) -> Option<&'a J> {
    match m {
        J::M(pairs) => pairs.iter().find(|(k, _)| *k == key).map(|(_, v)| v),
        _ => None,
    }
}

/// A text field of a mapping this module built, or "".
fn jt<'a>(m: &'a J, key: &str) -> &'a str {
    match jf(m, key) {
        Some(J::S(v)) => v.as_str(),
        _ => "",
    }
}

/// A list field of a mapping this module built, or none.
fn jl<'a>(m: &'a J, key: &str) -> &'a [J] {
    match jf(m, key) {
        Some(J::L(items)) => items,
        _ => &[],
    }
}

/// A saved question record in `questions.record`'s key order.
fn question_j(q: &Value) -> Option<J> {
    let text =
        |key: &'static str| -> Option<(&'static str, J)> { Some((key, s(q.get(key)?.as_str()?))) };
    let list = |key: &'static str| -> Option<(&'static str, J)> {
        let items = q.get(key)?.as_array()?;
        let items = items
            .iter()
            .map(|v| v.as_str().map(s))
            .collect::<Option<Vec<_>>>()?;
        Some((key, J::L(items)))
    };
    let mut pairs = vec![
        text("id")?,
        text("step")?,
        text("text")?,
        list("options")?,
        text("pick")?,
        text("createdAt")?,
        text("recheck")?,
        text("source")?,
        text("closed")?,
        text("closedAt")?,
    ];
    if q.get("steps").is_some() {
        pairs.push(list("steps")?);
    }
    Some(J::M(pairs))
}

/// The plain `day start`, with or without `--json`.
pub fn day_start(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let mut started = false;
    start_day(args, ctx, &mut started).or_else(|| {
        started.then(|| {
            crate::steps::rust16::fail(
                "could not finish starting the work day; check the saved start record and retry",
                "US-102",
            )
        })
    })
}

fn start_day(args: &Parsed, ctx: &Ctx, started: &mut bool) -> Option<Outcome> {
    use careerbrew_workday::questions;
    if !context_ok(ctx) || !event_version_ok() {
        return None;
    }
    let terms = ctx.say_terms()?;
    let json = args.flag("json");
    let root = ctx.root.as_path();
    if let Some(stop) = run::goals_stop(root)? {
        return Some(stop);
    }
    let growth = careerbrew_projects::growth::grow_goal(root).ok()?.is_some();
    // A home in daily use also holds the records of other features (#1995).
    let opts = Opts {
        started: true,
        growth,
        sessions: true,
        team: true,
        used: true,
        records: true,
        ended: true,
        stamped: true,
        pages_off: true,
        ..Opts::default()
    };
    let plan = plan_with(ctx, opts)?;
    let repo = crate::steps::unowned::repo_root()?;
    let home = PathBuf::from(std::env::var("HOME").ok()?);
    if !home.is_absolute() {
        return None;
    }
    // `config.get("work_signin_probe") or ""` and `config.get("work_checkouts")`.
    let settings =
        careerbrew_workday::read_yaml(root, "settings.yaml", Value::Object(Map::new())).ok()?;
    let probe = rest::signin_probe(&settings)?;
    let wanted: Vec<String> = match settings.get("work_checkouts") {
        None => vec!["careerbrew".to_owned()],
        Some(Value::Array(items)) => items
            .iter()
            .map(|v| v.as_str().map(str::to_owned))
            .collect::<Option<_>>()?,
        Some(_) => return None,
    };

    let day = careerbrew_workday::today();
    // Python stops on a handoff name longer than a date (a sync copy).
    if let Some(stop) = handoff_copy_stop(root, &terms, "US-102") {
        return Some(stop);
    }
    // Validate the handoff before step_source can create the plugins folder.
    let handoff = morning_plan(root, day, probe)?;

    let mut sources = Vec::new();
    let mut need_signin = Vec::new();
    for step in &plan.steps {
        let name = step.get("step").and_then(Value::as_str)?.to_owned();
        if name.contains('\\') {
            return None; // a label is a `re.sub` replacement
        }
        let from = step.get("from").and_then(Value::as_str)?;
        if !matches!(from, "careerbrew" | "settings") && !from.starts_with("plugin:") {
            return None;
        }
        let uses: Vec<&str> = match step.get("uses") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Array(items)) => items.iter().map(Value::as_str).collect::<Option<_>>()?,
            Some(_) => return None,
        };
        let mut outs = Vec::new();
        for u in &uses {
            if let Some(raw) = u.strip_prefix("checkout:") {
                outs.push((raw.to_owned(), rest::checkout_path(raw, &home)?));
            }
        }
        if uses.iter().any(|u| u.starts_with("browser:")) {
            need_signin.push(name.clone());
        }
        if let Some(path) = step.get("path").and_then(Value::as_str) {
            if !path.is_empty() {
                expand(path, &home)?;
            }
        }
        sources.push((
            name,
            outs,
            step_source(root, step, &plan.installed, &mut Default::default())?,
        ));
    }
    projects_ok(root)?;
    machine_ok(root)?;
    let agents = primary_agents(&home)?;
    let agentfile = home.join(".config/agentbrew/Agentfile.yaml");
    if agentfile.exists() {
        let text = std::fs::read_to_string(&agentfile).ok()?;
        careerbrew_vault::json_yaml::yaml_read(&text).ok()?;
    }
    careerbrew_setup::workflow::repository(&repo).ok()?;
    let shell_env = env_text("SHELL")?;
    py_name(&shell_env)?;
    let goal = env_text("CAREERBREW_GOAL_ACTIVE")?;
    for key in ["CAREERBREW_CLAUDE_CONFIG", "CAREERBREW_CODEX_CONFIG"] {
        let value = env_text(key)?;
        if !value.is_empty() {
            expand(&value, &home)?;
        }
    }

    // `start.checkouts(declared)`: each `work_checkouts` entry, then each
    // step's `checkout:` uses and source, once each, with why; a dev
    // checkout is watched before a clone of its remote.
    let self_top = toplevel(&repo);
    let want_self = wanted.iter().any(|w| w == "careerbrew");
    let mut found: Vec<(String, Vec<String>, bool)> = Vec::new();
    let mut add = |top: Option<String>, why: String, dev: bool| {
        let Some(top) = top else { return };
        if !want_self && Some(&top) == self_top.as_ref() {
            return;
        }
        match found.iter_mut().find(|(t, _, _)| *t == top) {
            Some((_, reasons, is_dev)) => {
                if !reasons.contains(&why) {
                    reasons.push(why);
                }
                *is_dev |= dev;
            }
            None => found.push((top, vec![why], dev)),
        }
    };
    for w in &wanted {
        if w == "careerbrew" {
            add(toplevel(&repo), "careerbrew".to_owned(), true);
        } else {
            let path = rest::checkout_path(w, &home)?;
            add(toplevel(Path::new(&path)), "setting".to_owned(), true);
        }
    }
    for p in plan.installed.iter().filter(|p| !local_path(p).is_empty()) {
        add(
            toplevel(Path::new(local_path(p))),
            format!("plugin:{}", p.name),
            true,
        );
    }
    for (name, outs, source) in &sources {
        for (_, path) in outs {
            add(toplevel(Path::new(path)), format!("uses:{name}"), true);
        }
        add(source.clone(), format!("step:{name}"), false);
    }
    let mut priority: Vec<usize> = (0..found.len()).collect();
    priority.sort_by_key(|&i| !found[i].2);
    let mut first_of: Vec<(String, usize)> = Vec::new();
    let mut duplicate_of = vec![String::new(); found.len()];
    for i in priority {
        let key = rest::remote_key(&found[i].0);
        if key.is_empty() {
            continue;
        }
        match first_of.iter().find(|(k, _)| *k == key) {
            Some((_, first)) => duplicate_of[i] = shown(&found[*first].0),
            None => first_of.push((key, i)),
        }
    }

    // `start.labels(declared)`: every checkout but careerbrew's own, and
    // each `checkout:` path, shows as its first reason.
    let self_shown = shown(
        &self_top
            .clone()
            .unwrap_or_else(|| repo.display().to_string()),
    );
    let mut labels: Vec<(String, String)> = Vec::new();
    for (top, why, _) in &found {
        let path = shown(top);
        if path != self_shown {
            labels.push((path, why[0].clone()));
        }
    }
    plugin_labels(&plan.installed, &mut labels);
    for (name, outs, _) in &sources {
        for (raw, path) in outs {
            for key in [raw.clone(), shown(path)] {
                if !labels.iter().any(|(k, _)| *k == key) {
                    labels.push((key, format!("uses:{name}")));
                }
            }
        }
    }
    let hidden = crate::steps::rust16::business_hidden(ctx);
    // The shell and MCP rows read and write nothing, so they run before
    // the first write: a form only Python reads refuses with no fetch done.
    let mut checks = shell_rows(&shell_env)?;
    checks.extend(mcp_rows(&home)?);
    // The folder rows run again after the fast-forwards, on the new files. A
    // folder that only Python reads must refuse before a checkout moves.
    let folders = workflow_rows(
        &repo,
        &home,
        &plan.steps,
        &agents,
        &plan.installed,
        &plan.skipped,
    )?;

    // The sweep after the start reads these two. A store it cannot read
    // refuses here. Read without creating the agent folder or a vault key.
    careerbrew_sessions::sessions::load(root).ok()?;
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    vault
        .store()
        .read_jsonl(&root.join("work/agents/events.jsonl"), false)
        .ok()?;

    let cron = cron_row(&goal, root)?;

    // Open the plan's sent-day and feed lock files before reconciling promises.
    // Once reconciliation starts, Python must not repeat the command.
    plan_locks_ready(root, &plan)?;
    if !need_signin.is_empty() && !probe.is_empty() {
        // `questions.record` must take the ask (its text has a length limit).
        let text = SIGNIN_ASK.replace("{steps}", &need_signin.join(", "));
        questions::record(
            "start",
            &text,
            None,
            "",
            "careerbrew:signin",
            "careerbrew",
            "signin",
            Some(&need_signin),
        )
        .ok()?;
    }
    // The first write. Every hand-over is above it.
    crate::steps::rust15::make_copies_dir(root, &plan.steps)?;
    *started = true;
    plan_locks(root, &plan)?;
    {
        use careerbrew_day::{
            pm_learn,
            promises::{PromiseRecorder, WithWriter},
        };
        let reconcile = pm_learn::with_sent_lock(root, &plan.prior, || {
            if let Some(sent) = pm_learn::pm_sent_text_locked(root, &plan.prior)? {
                let revision = pm_learn::outcome_revision_locked(root, &plan.prior)?;
                WithWriter(super::super::rust17::save_pm_projects).record(
                    root,
                    &plan.prior,
                    &sent,
                    &revision,
                )?;
            }
            Ok(())
        });
        if reconcile.is_err() {
            return Some(crate::steps::rust16::fail(
                "could not read or reconcile the prior sent PM update",
                "US-102",
            ));
        }
    }
    let mut refresh = Vec::new();
    for (i, (top, why, _)) in found.iter().enumerate() {
        let row = if self_top.as_ref() == Some(top) {
            match super::start::work_hold::refresh_installation(top) {
                Ok(row) => row,
                Err(message) => return Some(super::start::work_hold::failure(json, message)),
            }
        } else {
            refresh_one(top)
        };
        refresh.push((row, why.clone(), duplicate_of[i].clone()));
    }
    // Python's preflight builds the plan again: a refresh may bring a step's
    // file. A checkout has moved, so nothing refuses from here on.
    let fresh = plan_with(ctx, opts);
    let steps = fresh.as_ref().map_or(&plan.steps, |p| &p.steps);
    let skipped = fresh.as_ref().map_or(&plan.skipped, |p| &p.skipped);
    let rows = workflow_rows(&repo, &home, steps, &agents, &plan.installed, skipped);
    checks.extend(rows.unwrap_or(folders));
    checks.push(cron);
    let (status, why) = if need_signin.is_empty() {
        ("none needed", String::new())
    } else if probe.is_empty() {
        (
            "no probe",
            "set work_signin_probe to check sign-in before stage 1".to_owned(),
        )
    } else {
        match rest::probe(probe) {
            (true, _) => ("ok", String::new()),
            (false, why) => ("failed", why),
        }
    };
    let handoff_questions = handoff
        .items
        .iter()
        .filter(|item| item.get("section").and_then(Value::as_str) == Some("questions"))
        .filter_map(|item| {
            opt_text(item, "question")
                .filter(|key| !key.is_empty())
                .or_else(|| opt_text(item, "id"))
        })
        .collect::<Vec<_>>();
    let until = questions::sweep_deadline();
    let mut handoff = morning(root, &handoff, until)?;
    let J::M(fields) = &mut handoff else {
        return None;
    };
    let (_, J::L(items)) = fields.iter_mut().find(|(key, _)| *key == "items")? else {
        return None;
    };
    for chat in careerbrew_projects::promises::due_chat(root, day).ok()? {
        let (name, due) = (chat.name, chat.date);
        if !items
            .iter()
            .any(|item| matches!(jf(item, "id"), Some(J::S(id)) if id == &name))
        {
            items.push(J::M(vec![
                ("id", s(name)),
                ("section", s("promises")),
                ("state", s("agent")),
                (
                    "why",
                    s(format!("Recheck chat promise due {due} before PM work.")),
                ),
            ]));
        }
    }
    let refresh_rows: Vec<J> = refresh
        .iter()
        .map(|(r, why, dup)| {
            J::M(vec![
                ("path", s(r.path.clone())),
                ("status", s(r.status)),
                ("before", s(r.before.clone())),
                ("after", s(r.after.clone())),
                ("behind", J::I(r.behind)),
                ("for", names(why)),
                ("duplicate_of", s(dup.clone())),
            ])
        })
        .collect();
    let traps = checks.iter().filter(|c| attention(c).is_some()).count();
    let mut record = vec![
        ("at", s(careerbrew_workday::stamp())),
        ("refresh", J::L(refresh_rows)),
        ("preflight", J::L(checks)),
        (
            "signin",
            J::M(vec![
                ("status", s(status)),
                ("steps", names(&need_signin)),
                ("why", s(why)),
            ]),
        ),
        ("handoff", handoff),
    ];
    careerbrew_workday::status::save_start(root, &to_value(&J::M(record.clone())), day).ok()?;
    let mut asks = Vec::new();
    if status == "failed" {
        // A probe that fails again asks again.
        let text = SIGNIN_ASK.replace("{steps}", &need_signin.join(", "));
        let ask = questions::record(
            "start",
            &text,
            None,
            "",
            "careerbrew:signin",
            "careerbrew",
            "signin",
            Some(&need_signin),
        )
        .ok()?;
        asks.push(question_j(&questions::save(root, &ask, day, true).ok()?)?);
    }
    if matches!(status, "ok" | "none needed") {
        let why = if status == "ok" {
            "signed in"
        } else {
            "no step needs sign-in"
        };
        questions::close(root, "signin", why, day, None).ok()?;
    }
    record.push(("questions", J::L(asks)));
    // Each other open recheck runs too. The handoff's own questions and the
    // sign-in ask were checked above.
    let mut checked = vec!["signin".to_owned()];
    checked.extend(handoff_questions.iter().cloned());
    let answered = questions::sweep_until(root, day, &rest::StartRechecks, &checked, until);
    if !answered.unchecked.is_empty() {
        let ids = answered.unchecked.iter().map(|id| s(id.clone()));
        record.push(("unchecked", J::L(ids.collect())));
    }
    if !answered.closed.is_empty() {
        record.push((
            "answered",
            J::L(
                answered
                    .closed
                    .iter()
                    .map(|(id, why)| J::M(vec![("id", s(id.clone())), ("why", s(why.clone()))]))
                    .collect(),
            ),
        ));
    }
    let moved = refresh
        .iter()
        .filter(|(r, _, _)| super::start::moved(r.status))
        .count();
    let left = refresh
        .iter()
        .filter(|(r, _, _)| NOT_TOUCHED.contains(&r.status))
        .count();
    careerbrew_workday::emit(
        root,
        "workday.start",
        serde_json::json!({
            "checkouts": refresh.len(),
            "fast_forwarded": moved,
            "not_touched": left,
            "traps": traps,
            "signin": status.replace(' ', "-"),
        }),
    )
    .ok()?;

    // `work.sessions.sweep` (issue #47); the saved record has no `sessions`.
    let (ended, stale) = careerbrew_sessions::sessions::sweep(root).ok()?;
    if !ended.is_empty() || !stale.is_empty() {
        careerbrew_workday::emit(
            root,
            "work.session",
            serde_json::json!({
                "action": "sweep",
                "status": "ok",
                "ended": ended.len(),
                "stale": stale.len(),
            }),
        )
        .ok()?;
        record.push((
            "sessions",
            J::M(vec![("ended", names(&ended)), ("stale", names(&stale))]),
        ));
    }

    // #57: after the sweep, so a session it ended frees its loop. A damaged
    // loop store never stops the day; `day loop status` names it.
    let earlier = careerbrew_workexec::watch::close_earlier(root).unwrap_or_default();
    if !earlier.ended.is_empty() || !earlier.archived.is_empty() {
        record.push((
            "earlier_loops",
            J::M(vec![
                ("ended", names(&earlier.ended)),
                ("archived", names(&earlier.archived)),
            ]),
        ));
    }

    // #32: what the last work day left, and the sessions that lost their
    // handoff (#60). The text names both first; it opens nothing.
    let carried = careerbrew_workday::morning::carried(root, day).ok()?;
    if !carried.is_empty() {
        record.push((
            "carried",
            J::L(
                carried
                    .iter()
                    .map(|p| carried_j(p, hidden, &terms))
                    .collect(),
            ),
        ));
    }
    let unsaved = careerbrew_sessions::sessions::unsaved(root).ok()?;
    if !unsaved.is_empty() {
        record.push(("handoff_missing", names(&unsaved)));
    }
    let reopen = settings.get("work_session_reopen") == Some(&Value::Bool(true));

    let stderr = if growth {
        crate::steps::rust30::keep_proposal(ctx, &repo)
    } else {
        String::new()
    };
    // `cmd_day_start`: a folder name may name the company.
    let mut got = if hidden {
        rest::redact(&J::M(record), &labels)
    } else {
        J::M(record)
    };
    // The amounts are for this screen only (#170): the saved record and the
    // event above hold none of them.
    let budget = careerbrew_workday::budget::day_start(
        root,
        careerbrew_teacher::now_local(root).with_timezone(&careerbrew_tutor::local_zone(root)),
    );
    if let (J::M(fields), false) = (&mut got, budget.is_empty()) {
        fields.push(("ai_budget", J::L(budget.iter().map(s).collect())));
    }
    let mut stdout = String::new();
    if json {
        stdout = start_json(&got);
    } else {
        // Match cmd_day_start's say calls. A value can itself contain a newline.
        let mut say = |text: &str| stdout.push_str(&crate::steps::say_text(text, &terms));
        say_carried(jl(&got, "carried"), reopen, &mut say);
        for id in &unsaved {
            say(&careerbrew_sessions::sessions::rebuild_line(id));
        }
        for r in jl(&got, "refresh") {
            let st = jt(r, "status");
            let note = if super::start::moved(st) {
                let behind = match jf(r, "behind") {
                    Some(J::I(n)) => *n,
                    _ => 0,
                };
                let kept = if st == super::start::FF_KEPT {
                    " (local changes kept)"
                } else {
                    ""
                };
                format!(
                    "fast-forwarded {behind} commit(s) {} -> {}{kept}",
                    jt(r, "before"),
                    jt(r, "after")
                )
            } else if NOT_TOUCHED.contains(&st) {
                format!("not touched: {st}")
            } else {
                format!("{st} at {}", jt(r, "before"))
            };
            let dup = jt(r, "duplicate_of");
            let dup = if dup.is_empty() {
                String::new()
            } else {
                format!(" (same remote as {dup}: not watched)")
            };
            say(&format!("  {}  {note}{dup}", jt(r, "path")));
        }
        let plugin_moved = jl(&got, "refresh").iter().any(|r| {
            super::start::moved(jt(r, "status"))
                && matches!(jl(r, "for").first(), Some(J::S(why)) if why.starts_with("plugin:"))
        });
        if plugin_moved {
            say("  a plugin's folder moved: careerbrew plugin refresh installs the new version");
        }
        for line in preflight_lines(jl(&got, "preflight")) {
            say(&line);
        }
        let trap_file =
            careerbrew_setup::resolved(&repo).join("skills/careerbrew-work-day/shell-traps.md");
        say(&format!(
            "  every step reads the shell traps first: {}",
            shown(&trap_file.display().to_string())
        ));
        let sign = jf(&got, "signin")?;
        let steps: Vec<&str> = jl(sign, "steps")
            .iter()
            .map(|v| match v {
                J::S(t) => t.as_str(),
                _ => "",
            })
            .collect();
        if status == "failed" {
            say(&format!(
                "  sign-in probe failed ({}): {} need sign-in; operator-turn browser steps stay blocked until sign-in succeeds; other browser steps run after independent work",
                jt(sign, "why"),
                steps.join(", ")
            ));
            for q in jl(&got, "questions") {
                say(&format!("  needs you: {}", jt(q, "text")));
            }
        } else if status == "no probe" {
            say(&format!(
                "  sign-in: no probe set for {} (careerbrew config set work_signin_probe '<command>')",
                steps.join(", ")
            ));
        }
        if jf(&got, "sessions").is_some() {
            say(&format!(
                "  sessions: {} from an earlier day archived with their handoff; {} still open from an earlier day (listed as stale, not counted against work_session_cap)",
                ended.len(),
                stale.len()
            ));
        }
        if let Some(loops) = jf(&got, "earlier_loops") {
            let list = |key: &str| {
                let items = jl(loops, key)
                    .iter()
                    .filter_map(|v| match v {
                        J::S(t) => Some(t.as_str()),
                        _ => None,
                    })
                    .collect::<Vec<_>>();
                if items.is_empty() {
                    "none".to_owned()
                } else {
                    items.join(", ")
                }
            };
            say(&format!(
                "  loops from earlier days: ended {}; archived {} (not started by careerbrew, so not signalled: stop one with its own tool if it still runs)",
                list("ended"),
                list("archived")
            ));
        }
        say_handoff(jf(&got, "handoff")?, &mut say);
        if jf(&got, "answered").is_some() {
            for closed in jl(&got, "answered") {
                say(&format!(
                    "  question {} closed: {}",
                    jt(closed, "id"),
                    jt(closed, "why")
                ));
            }
        }
        if jf(&got, "unchecked").is_some() {
            for id in jl(&got, "unchecked") {
                if let J::S(id) = id {
                    let why = careerbrew_workday::questions::NOT_CHECKED;
                    say(&format!("  question {id} open: {why}"));
                }
            }
        }
        if let Some(line) = crate::steps::rust15::waiting_line(root, day) {
            say(&line);
        }
        for line in &budget {
            say(&format!("  {line}"));
        }
        say(&format!(
            "work day start: {} checkout(s), {moved} fast-forwarded, {left} not touched; {traps} shell trap(s); sign-in {status}; {} question(s)",
            refresh.len(),
            jl(&got, "questions").len()
        ));
    }
    Some(Outcome {
        stdout,
        stderr,
        code: 0,
        emit_event: true,
    })
}

#[cfg(test)]
mod workflow_tests {
    #[test]
    fn capture_ends_at_its_limit_when_a_child_keeps_the_output() {
        let tmp = tempfile::tempdir().unwrap();
        let pid = tmp.path().join("pid");
        let script = "sleep 60 & echo $! > \"$1\"; echo started";
        let argv = ["/bin/sh", "-c", script, "sh", pid.to_str().unwrap()];
        let start = std::time::Instant::now();
        let result = super::capture(&argv, None, 1);
        let elapsed = start.elapsed();
        let left = fs::read_to_string(pid).unwrap();
        let killed = std::process::Command::new("/bin/kill")
            .arg(left.trim())
            .status()
            .unwrap();
        assert!(result.is_none());
        assert!(killed.success());
        assert!(elapsed.as_secs() < 10, "{elapsed:?}");
    }

    use super::{to_value, workflow_rows_with_report, Value};
    use serde_json::json;
    use std::fs;

    #[test]
    fn workflow_rows_check_the_selected_command_and_installed_copies() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().canonicalize().unwrap();
        let config = repo.join("Agentfile.yaml");
        let source = repo.join("commands/work.md");
        let wrapper = repo.join("agent/commands/work.md");
        fs::create_dir_all(source.parent().unwrap()).unwrap();
        fs::create_dir_all(wrapper.parent().unwrap()).unwrap();
        let check = |steps: &[Value], report: &Value, hosts: &[&str]| {
            let rows = workflow_rows_with_report(
                &repo,
                &repo,
                steps,
                hosts,
                report,
                std::slice::from_ref(&config),
                &[],
            )
            .unwrap();
            let rows: Vec<_> = rows.iter().map(to_value).collect();
            let names: Vec<_> = rows.iter().map(|r| r["check"].as_str().unwrap()).collect();
            assert_eq!(
                names,
                [
                    "installed-command",
                    "command-paths",
                    "plan-steps",
                    "step-files"
                ]
            );
            rows
        };
        fs::write(&config, "workSteps: [/lost]\n").unwrap();
        fs::write(
            &source,
            "Follow ~/missing/file.md\n```sh\n~/ignore-code-block\n```\n",
        )
        .unwrap();
        fs::write(&wrapper, "yesterday").unwrap();
        let rows = check(
            &[json!({"step": "/careerbrew", "path": null})],
            &json!({"version": 1, "commands": []}),
            &["codex"],
        );
        assert!(rows.iter().all(|row| row["ok"] == false));
        assert!(rows[0]["safe"].as_str().unwrap().contains("preserve"));
        assert!(rows[2]["safe"].as_str().unwrap().contains("work_steps"));
        assert_eq!(rows[1]["value"], "1 missing path(s)");
        assert!(!json!(rows).to_string().contains("ignore-code-block"));

        fs::write(&source, "Current instructions\n").unwrap();
        fs::write(&wrapper, "Transformed wrapper\n").unwrap();
        fs::write(&config, "workSteps: [/careerbrew]\n").unwrap();
        let mut report = json!({"version":1, "commands":[{"sourcePath":source,
            "targets":[{"agent":"codex","path":wrapper,"ready":true,"status":"ready"}]}]});
        let steps = [json!({"step":"/careerbrew","path":source})];
        assert!(check(&steps, &report, &["codex"])
            .iter()
            .all(|r| r["ok"] == true));

        fs::remove_file(&config).unwrap();
        assert_eq!(
            check(&[], &report, &["codex", "claude-code"])[0]["ok"],
            false
        );
        report["commands"][0]["sourcePath"] = json!(repo.join("another-source.md"));
        assert_eq!(check(&[], &report, &["codex"])[0]["ok"], false);
        assert_eq!(
            fs::read_to_string(&source).unwrap(),
            "Current instructions\n"
        );

        let custom = repo.join("entrypoints/work.md");
        fs::create_dir(custom.parent().unwrap()).unwrap();
        fs::rename(&source, &custom).unwrap();
        fs::write(&config, "commands: [./entrypoints/work.md]\n").unwrap();
        report["commands"][0]["sourcePath"] = json!(custom);
        assert_eq!(check(&[], &report, &["codex"])[0]["ok"], true);

        let target = repo.join("custom-target");
        let old = target.join("resources/old.md");
        fs::create_dir_all(old.parent().unwrap()).unwrap();
        let body = "Read ~/removed-checkout/old.md\n```sh\n~/ignored-in-code\n```\n";
        fs::write(&old, body).unwrap();
        report["commands"][0]["targets"][0] =
            json!({"agent":"codex","path":target,"ready":false,"status":"kept"});
        let rows = check(&[], &report, &["codex"]);
        assert_eq!(rows[0]["ok"], false);
        assert_eq!(rows[1]["ok"], false);
        assert_eq!(rows[1]["value"], "1 missing path(s)");
        assert_eq!(fs::read_to_string(old).unwrap(), body);
        assert!(!json!(rows).to_string().contains("removed-checkout"));
    }
}

#[cfg(test)]
mod connector_tests {
    use super::*;

    // Linux omits desktop rows in mcp_rows. Test the same decision on both
    // platforms without consulting the desktop or a real credential store.
    #[test]
    fn mismatch_requires_two_known_values_and_never_prints_either() {
        let tmp = tempfile::tempdir().unwrap();
        let supported = "https://api.githubcopilot.com/mcp";
        for (url, desktop, cli, mismatch, lookup) in [
            (
                supported,
                Some("synthetic-old"),
                Some("synthetic-new"),
                true,
                true,
            ),
            (
                supported,
                Some("synthetic-same"),
                Some("synthetic-same"),
                false,
                true,
            ),
            (supported, Some("synthetic-old"), None, false, true),
            (
                "https://example.com/mcp",
                Some("synthetic-other"),
                None,
                false,
                false,
            ),
            (supported, None, None, false, false),
        ] {
            let server =
                serde_json::json!({"url":url,"headers":{"Authorization":"Bearer ${GITHUB_TOKEN}"}});
            let servers = Map::from_iter([("fixture".into(), server)]);
            let called = std::cell::Cell::new(false);
            let rows = check_servers(
                "claude",
                &servers,
                tmp.path(),
                |key| {
                    Ok(if key == "GITHUB_TOKEN" {
                        desktop.map(str::to_owned)
                    } else {
                        None
                    })
                },
                || {
                    called.set(true);
                    cli.map(str::to_owned)
                },
            )
            .unwrap()
            .unwrap();
            assert_eq!(called.get(), lookup);
            assert_eq!(
                rows.iter().any(|row| jt(row, "value").contains("mismatch")),
                mismatch
            );
            if mismatch {
                assert!(rows
                    .iter()
                    .any(|row| jt(row, "safe").contains("day start --fix --yes")));
            }
            if url != supported {
                assert!(rows
                    .iter()
                    .all(|row| matches!(jf(row, "ok"), Some(J::B(true)))));
            }
            let mut text = String::new();
            for row in &rows {
                dump(row, &mut text);
            }
            assert!(!text.contains("synthetic-"));
        }
    }

    fn lines(rows: Vec<J>) -> String {
        let mut text = String::new();
        for row in rows {
            dump(&row, &mut text);
            text.push('\n');
        }
        text
    }

    /// `check_servers` with a made-up launchd environment, as one text.
    fn said(host: &str, config: &str, toml: bool, env: &[(&str, &str)]) -> String {
        let home = tempfile::tempdir().unwrap();
        let servers = mcp_servers(config, toml).unwrap().unwrap();
        let rows = check_servers(
            host,
            &servers,
            home.path(),
            |key| {
                let found = env.iter().find(|(name, _)| *name == key);
                Ok(found.map(|(_, value)| (*value).to_owned()))
            },
            || None,
        );
        lines(rows.unwrap().unwrap())
    }

    /// One row, with its check, value, ok and safe text.
    fn row(check: &str, value: &str, ok: bool, safe: &str) -> String {
        lines(vec![mcp_row(check.into(), value.into(), ok, safe.into())])
    }

    fn resolved(host: &str) -> String {
        let safe = "every MCP server resolves in the desktop app's launchd env";
        row(&format!("mcp {host}"), "1 servers", true, safe)
    }

    fn unreadable(host: &str) -> String {
        let safe = format!("repair the {host} MCP config syntax/readability, then retry; config values are not shown");
        row(
            &format!("mcp {host} config"),
            "config unreadable or invalid",
            false,
            &safe,
        )
    }

    fn empty_var(check: &str, names: &str, first: &str) -> String {
        let safe = format!("the desktop app sees {names} empty: `launchctl setenv {first} <value>`, then restart the app");
        row(check, "empty launchd var", false, &safe)
    }

    fn not_found(check: &str, command: &str) -> String {
        let safe = format!("the desktop app cannot find `{command}`: use its full path in the config, or `launchctl setenv PATH ...`, then restart the app");
        row(check, "command not on launchd PATH", false, &safe)
    }

    #[test]
    fn each_server_is_checked_against_the_launchd_environment() {
        let header = r#"{"mcpServers": {"api": {"url": "https://api.example.com/mcp",
            "headers": {"Authorization": "Bearer ${SYNTH_TOKEN}"}}}}"#;
        assert_eq!(
            said("claude", header, false, &[("SYNTH_TOKEN", "")]),
            empty_var("mcp claude:api", "SYNTH_TOKEN", "SYNTH_TOKEN")
        );
        // A set variable passes without its value. No launchd answer is not
        // an empty variable.
        for env in [&[("SYNTH_TOKEN", "synthetic-secret")][..], &[]] {
            assert_eq!(said("claude", header, false, env), resolved("claude"));
        }
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let local =
            format!(r#"{{"mcpServers": {{"ide": {{"url": "http://127.0.0.1:{port}/mcp"}}}}}}"#);
        let safe = format!("nothing answers on localhost:{port}: start the app that serves it (an IDE), or remove the server");
        assert_eq!(
            said("claude", &local, false, &[]),
            row(
                "mcp claude:ide",
                &format!("port {port} closed"),
                false,
                &safe
            )
        );
        // Only the launchd PATH is searched, not the PATH of this process.
        let stdio = r#"{"mcpServers": {"tool": {"command": "sh"}}}"#;
        assert_eq!(
            said("claude", stdio, false, &[("PATH", "/nonexistent")]),
            not_found("mcp claude:tool", "sh")
        );
        assert_eq!(
            said("claude", stdio, false, &[("PATH", "/bin")]),
            resolved("claude")
        );
        let refs = r#"{"mcpServers": {"native": {"url": "https://api.example.com/mcp",
            "bearer_token_env_var": "FIXTURE_BEARER",
            "env_http_headers": {"X-Token": "FIXTURE_HEADER"}}}}"#;
        let both = [("FIXTURE_BEARER", ""), ("FIXTURE_HEADER", "")];
        let names = "FIXTURE_BEARER, FIXTURE_HEADER";
        assert_eq!(
            said("claude", refs, false, &both),
            empty_var("mcp claude:native", names, "FIXTURE_BEARER")
        );
        // Codex TOML: the header names are read and a disabled entry is not.
        let toml = "[mcp_servers.on]\ncommand=\"sh\"\n[mcp_servers.on.http_headers]\n\
                    X-Test=\"${SAFE_TEST_VAR}\"\n[mcp_servers.off]\nenabled=false\n\
                    command=\"synthetic-missing\"\n";
        let enabled = mcp_servers(toml, true).unwrap().unwrap();
        assert_eq!(enabled.len(), 1);
        assert_eq!(enabled["on"]["command"], "sh");
        assert_eq!(
            enabled["on"]["http_headers"],
            serde_json::json!({"X-Test":"${SAFE_TEST_VAR}"})
        );
        assert_eq!(
            said("codex", toml, true, &[("SAFE_TEST_VAR", "")]),
            empty_var("mcp codex:on", "SAFE_TEST_VAR", "SAFE_TEST_VAR")
        );
    }

    /// A JSON value as inline TOML.
    fn inline_toml(value: &Value) -> String {
        match value {
            Value::Object(map) => {
                let pairs: Vec<String> = map
                    .iter()
                    .map(|(k, v)| format!("{} = {}", Value::from(k.as_str()), inline_toml(v)))
                    .collect();
                format!("{{{}}}", pairs.join(", "))
            }
            Value::Array(items) => {
                let items: Vec<String> = items.iter().map(inline_toml).collect();
                format!("[{}]", items.join(", "))
            }
            other => other.to_string(),
        }
    }

    /// The config text of one host with these server entries.
    fn host_config(host: &str, entries: &Value) -> String {
        if host == "codex" {
            format!("mcp_servers = {}\n", inline_toml(entries))
        } else {
            serde_json::json!({ "mcpServers": entries }).to_string()
        }
    }

    #[test]
    fn both_host_configs_are_read_and_a_bad_one_is_one_row() {
        use serde_json::json;
        let home = tempfile::tempdir().unwrap();
        let claude = home.path().join("claude.json");
        let codex = home.path().join("config.toml");
        // Both paths are set, so no config of the developer is read.
        std::env::set_var("CAREERBREW_CLAUDE_CONFIG", &claude);
        std::env::set_var("CAREERBREW_CODEX_CONFIG", &codex);
        let rows = |one: &str, two: &str| {
            std::fs::write(&claude, one).unwrap();
            std::fs::write(&codex, two).unwrap();
            lines(config_rows(home.path()).unwrap())
        };
        let entry = json!({"a": {"command": "synthetic-missing"}});
        let fine = host_config("claude", &entry);
        let toml = host_config("codex", &entry);
        let claude_row = not_found("mcp claude:a", "synthetic-missing");
        let codex_row = not_found("mcp codex:a", "synthetic-missing");
        assert_eq!(rows(&fine, &toml), format!("{claude_row}{codex_row}"));
        // A broken Claude config leaves the Codex rows working.
        assert_eq!(
            rows("{\"secret\":\"CANARY\"", &toml),
            format!("{}{codex_row}", unreadable("claude"))
        );
        assert_eq!(
            rows("{}", "[mcp_servers.a\nsecret=\"CANARY\""),
            unreadable("codex")
        );

        let mut bad = vec![json!("CANARY")];
        for field in ["headers", "http_headers", "env_http_headers"] {
            bad.push(json!({"command": "sh", field: ["CANARY"]}));
            bad.push(json!({"command": "sh", field: {"X-Test": ["CANARY"]}}));
        }
        bad.push(json!({"url": "http://[CANARY"}));
        bad.push(json!({"url": "http://localhost:CANARY/mcp"}));
        bad.push(json!({"command": "sh", "enabled": "false"}));
        bad.push(json!({"command": "sh", "enabled": 0}));
        assert_eq!(bad.len(), 11);
        // The controls: one valid entry, and a disabled one that is bad.
        let valid = json!({"fixture": {"url": "https://api.example.com/mcp", "enabled": true,
            "headers": {"X-A": "literal"}, "http_headers": {"X-B": "${FIXTURE_TOKEN}"},
            "env_http_headers": {"X-C": "FIXTURE_HEADER"}}});
        let disabled = json!({"fixture": {"enabled": false, "headers": ["CANARY"],
            "url": "http://[CANARY"}});
        let env = [
            ("FIXTURE_TOKEN", "synthetic-secret"),
            ("FIXTURE_HEADER", "synthetic-secret"),
        ];
        for host in ["claude", "codex"] {
            let alone = |text: &str| {
                if host == "codex" {
                    rows("{}", text)
                } else {
                    rows(text, "")
                }
            };
            for server in &bad {
                let config = host_config(host, &json!({ "fixture": server }));
                assert_eq!(alone(&config), unreadable(host), "{config}");
            }
            assert_eq!(alone(&host_config(host, &disabled)), "", "{host}");
            let good = host_config(host, &valid);
            assert_eq!(said(host, &good, host == "codex", &env), resolved(host));
        }
        // A config that is present and cannot be read.
        for (path, other, host, empty) in [
            (&claude, &codex, "claude", ""),
            (&codex, &claude, "codex", "{}"),
        ] {
            std::fs::remove_file(path).unwrap();
            std::fs::create_dir(path).unwrap();
            std::fs::write(other, if host == "claude" { "" } else { "{}" }).unwrap();
            assert_eq!(lines(config_rows(home.path()).unwrap()), unreadable(host));
            std::fs::remove_dir(path).unwrap();
            std::fs::write(path, empty).unwrap();
        }
        std::env::remove_var("CAREERBREW_CLAUDE_CONFIG");
        std::env::remove_var("CAREERBREW_CODEX_CONFIG");
    }

    // Run the fixture through the shell without creating an executable file.
    fn fake(script: &str) -> Command {
        let mut cmd = Command::new("/bin/sh");
        cmd.env_clear()
            .env("GH_TOKEN", "synthetic")
            .env("GITHUB_TOKEN", "synthetic")
            .args(["-c", script, "gh"]);
        cmd
    }

    #[test]
    fn probe_scrubs_environment_and_input_and_accepts_only_one_clean_value() {
        let probe = |script| probe_token(fake(script), Duration::from_secs(3));
        let good = r#"
            [ "$#" = 4 ] && [ "$*" = "auth token --hostname github.com" ] || exit 1
            [ -z "${GH_TOKEN+x}${GITHUB_TOKEN+x}" ] || exit 2
            if read -r line; then exit 3; fi
            echo synthetic-current"#;
        assert!(
            probe(good).is_some_and(|value| careerbrew_day::sha256_hex(&value)
                == careerbrew_day::sha256_hex("synthetic-current"))
        );
        for script in [
            "exit 0",
            "printf 'synthetic one\nsynthetic two'",
            "echo synthetic-current; exit 1",
        ] {
            assert!(probe(script).is_none());
        }
        assert_eq!(probe("printf '%04096d' 0").map(|v| v.len()), Some(4096));
    }

    #[test]
    fn probe_reaps_a_silent_or_oversized_child() {
        for output in ["", "printf '%04097d' 0"] {
            let dir = tempfile::tempdir().unwrap();
            let mut cmd = fake(&format!("echo $$ > pid\n{output}\nexec /bin/sleep 30"));
            cmd.current_dir(dir.path());
            let started = Instant::now();
            assert!(probe_token(cmd, Duration::from_secs(3)).is_none());
            let elapsed = started.elapsed();
            let pid = std::fs::read_to_string(dir.path().join("pid")).unwrap();
            let alive = Command::new("/bin/kill")
                .args(["-0", pid.trim()])
                .output()
                .unwrap();
            assert!(!alive.status.success());
            assert!(elapsed < Duration::from_secs(15));
        }
    }
}
