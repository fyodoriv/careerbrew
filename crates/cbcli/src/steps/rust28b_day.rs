//! The plain `day start` (`workday/start.run` and `cmd_day_start`), owned by
//! step rust28b (rust-28k): build the plan, fast-forward careerbrew's own
//! checkout, check the shell, the MCP servers, the work command and the goal
//! hook, settle sign-in, recheck the last handoff, save the day's start
//! record and print the same JSON or text.
//!
//! It serves the day start home `rust15::plan_with` accepts (plain or
//! sealed; settings, day files, locks, projects with no PM promise, the
//! machine record and dated handoffs; a saved start record whose sign-in did
//! not fail), where careerbrew's checkout is the only one the day reads. A
//! primary agent folder asks agentbrew for its commands report, as Python
//! does. It refuses (exit 64), before any write but the folders and locks
//! `plan.build` makes too:
//! - a step whose `uses` names a `checkout:`, or whose file lives in another
//!   checkout (a second checkout needs labels);
//! - a project whose promise came from a PM update (`pm_promises.view`);
//! - a handoff item whose recheck is a sign-in probe, a review link or a
//!   plugin's command;
//! - an MCP config this reader cannot read as Python does (a TOML form
//!   beyond plain tables, strings, numbers and one-line arrays; a URL with
//!   brackets, `@` or an odd port);
//! - a `~/.config/agentbrew/Agentfile.yaml` this reader cannot parse;
//! - a `SHELL` or `CAREERBREW_GOAL_ACTIVE` that is not UTF-8, a `SHELL`
//!   ending in `..`, a bash version that is not ASCII digits;
//! - a redaction input (`say` runs `privacy.redact`).
use super::start::{primary_agents, refresh_one, shown, toplevel, which, NOT_TOUCHED};
use crate::args::Parsed;
use crate::steps::rust14::{event_version_ok, get, inputs_ok};
use crate::steps::rust15::{plan_locks, plan_with, step_source, Opts};
use crate::steps::Ctx;
use crate::Outcome;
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
/// cannot start or runs past `seconds` (it is killed; its pipes are left).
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
    let reader = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_end(&mut bytes);
            }
            bytes
        })
    };
    let out = reader(
        child
            .stdout
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    );
    let err = reader(
        child
            .stderr
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    );
    let deadline = Instant::now() + Duration::from_secs(seconds);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(5));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    };
    let out = out.join().unwrap_or_default();
    let err = err.join().unwrap_or_default();
    let code = status
        .code()
        .unwrap_or_else(|| -status.signal().unwrap_or(0));
    Some((code, out, err))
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
fn launchctl(var: &str) -> Option<Option<String>> {
    let Some((code, out, err)) = capture(&["launchctl", "getenv", var], None, 5) else {
        return Some(None);
    };
    let (Ok(out), Ok(_)) = (String::from_utf8(out), String::from_utf8(err)) else {
        return None;
    };
    Some((code == 0).then(|| out.trim_matches(py_space).to_owned()))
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

/// `urlsplit(url)`'s lowercase scheme, `hostname` and `port`; Some(None)
/// when it has no host. None refuses a form this reader does not follow
/// (non-ASCII, a space or control, brackets, `@`, an odd port).
#[allow(clippy::type_complexity)]
fn url_parts(url: &str) -> Option<Option<(String, String, Option<u32>)>> {
    if !url.is_ascii() || url.chars().any(|c| c <= ' ' || c == '\u{7f}') {
        return None;
    }
    let Some((scheme, rest)) = url.split_once("://") else {
        return if url.contains("//") { None } else { Some(None) };
    };
    let first = scheme.chars().next()?;
    if !first.is_ascii_alphabetic()
        || !scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    {
        return None;
    }
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let netloc = &rest[..end];
    if netloc.contains(['[', ']', '@']) {
        return None;
    }
    let (host, port) = match netloc.split_once(':') {
        Some((host, port)) => (host, port),
        None => (netloc, ""),
    };
    let port = if port.is_empty() {
        None
    } else if port.len() <= 9 && port.bytes().all(|b| b.is_ascii_digit()) {
        let n: u32 = port.parse().ok()?;
        if n > 65535 {
            return None;
        }
        Some(n)
    } else {
        return None;
    };
    if host.is_empty() {
        return Some(None);
    }
    Some(Some((
        scheme.to_ascii_lowercase(),
        host.to_ascii_lowercase(),
        port,
    )))
}

/// `mcp_check._github_auth_header(server)` is not None. None refuses.
fn github_header(server: &Map<String, Value>) -> Option<bool> {
    let url = text_field(server, "url")?;
    let Some((scheme, host, port)) = url_parts(&url)? else {
        return Some(false);
    };
    if scheme != "https"
        || !matches!(
            host.as_str(),
            "github.com" | "api.github.com" | "api.githubcopilot.com"
        )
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
fn github_cli_token() -> Option<String> {
    let gh = which("gh")?;
    let mut child = Command::new(gh)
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
    let deadline = Instant::now() + Duration::from_secs(8);
    let data = match receive.recv_timeout(Duration::from_secs(8)) {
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

/// `mcp_check.check(entries, repair_host=host)` over a non-empty map.
fn host_rows(host: &str, servers: &Map<String, Value>, home: &Path) -> Option<Vec<J>> {
    let launchd_path = launchctl("PATH")?
        .filter(|p| !p.is_empty())
        .unwrap_or_else(|| DEFAULT_LAUNCHD_PATH.to_owned());
    let mut rows = Vec::new();
    for (name, server) in servers {
        let server = server.as_object()?;
        let check = format!("mcp {host}:{name}");
        let mut values: Vec<(String, Option<String>)> = Vec::new();
        for var in vars_in(server)? {
            let value = launchctl(&var)?;
            values.push((var, value));
        }
        let empty: Vec<&str> = values
            .iter()
            .filter(|(_, v)| v.as_deref() == Some(""))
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
                if github != token {
                    rows.push(mcp_row(
                        check,
                        "GitHub credential mismatch".into(),
                        false,
                        "the desktop app and GitHub CLI use different credentials; reconnect the GitHub connector and recheck".into(),
                    ));
                    continue;
                }
            }
        }
        let url = text_field(server, "url")?;
        if !url.is_empty() {
            if let Some((scheme, host_name, port)) = url_parts(&url)? {
                if matches!(host_name.as_str(), "localhost" | "127.0.0.1" | "::1") {
                    let port = match port {
                        Some(p) if p != 0 => p,
                        _ if scheme == "https" => 443,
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
    Some(rows)
}

/// `mcp_check.servers(path, strict=True)`: Ok holds the enabled entries,
/// Err is Python's `ValueError`. None refuses a file only Python reads.
fn mcp_servers(text: &str, toml: bool) -> Option<Result<Map<String, Value>, ()>> {
    let data = if toml {
        toml_subset(text)?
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
            out.extend(host_rows(host, &servers, home)?);
        }
    }
    Some(out)
}

// ---------- a small TOML reader for the Codex config ----------

fn toml_ws(text: &str) -> &str {
    text.trim_start_matches([' ', '\t'])
}

/// The rest of a line after a value or a header: blank, or a comment.
fn toml_tail(rest: &str) -> Option<()> {
    let rest = toml_ws(rest);
    (rest.is_empty() || rest.starts_with('#')).then_some(())
}

/// One key: bare, or quoted with no escape.
fn toml_key(text: &str) -> Option<(String, &str)> {
    let text = toml_ws(text);
    if let Some(rest) = text.strip_prefix('"') {
        let end = rest.find('"')?;
        let key = &rest[..end];
        if key.contains('\\') {
            return None;
        }
        return Some((key.to_owned(), &rest[end + 1..]));
    }
    if let Some(rest) = text.strip_prefix('\'') {
        let end = rest.find('\'')?;
        return Some((rest[..end].to_owned(), &rest[end + 1..]));
    }
    let end = text
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
        .unwrap_or(text.len());
    if end == 0 {
        return None;
    }
    Some((text[..end].to_owned(), &text[end..]))
}

/// A dotted key path and the text after it.
fn toml_keys(text: &str) -> Option<(Vec<String>, &str)> {
    let (first, mut rest) = toml_key(text)?;
    let mut keys = vec![first];
    loop {
        let after = toml_ws(rest);
        let Some(next) = after.strip_prefix('.') else {
            return Some((keys, after));
        };
        let (key, more) = toml_key(next)?;
        keys.push(key);
        rest = more;
    }
}

/// One scalar: a string with no escape, a boolean, a decimal integer or a
/// plain float.
fn toml_scalar(text: &str) -> Option<(Value, &str)> {
    if text.starts_with("\"\"\"") || text.starts_with("'''") {
        return None;
    }
    if let Some(rest) = text.strip_prefix('"') {
        let end = rest.find('"')?;
        let body = &rest[..end];
        if body.contains('\\') {
            return None;
        }
        return Some((Value::String(body.to_owned()), &rest[end + 1..]));
    }
    if let Some(rest) = text.strip_prefix('\'') {
        let end = rest.find('\'')?;
        return Some((Value::String(rest[..end].to_owned()), &rest[end + 1..]));
    }
    let end = text
        .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.' | '_')))
        .unwrap_or(text.len());
    let word = &text[..end];
    let rest = &text[end..];
    match word {
        "true" => return Some((Value::Bool(true), rest)),
        "false" => return Some((Value::Bool(false), rest)),
        _ => {}
    }
    let digits = word.strip_prefix(['+', '-']).unwrap_or(word);
    let (whole, fraction) = match digits.split_once('.') {
        Some((whole, fraction)) => (whole, Some(fraction)),
        None => (digits, None),
    };
    let plain = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    if !plain(whole) || (whole.len() > 1 && whole.starts_with('0')) {
        return None;
    }
    match fraction {
        None => Some((Value::from(word.parse::<i64>().ok()?), rest)),
        Some(fraction) if plain(fraction) => {
            let n = serde_json::Number::from_f64(word.parse::<f64>().ok()?)?;
            Some((Value::Number(n), rest))
        }
        Some(_) => None,
    }
}

/// One value: a scalar, or a one-line array of scalars.
fn toml_value(text: &str) -> Option<(Value, &str)> {
    let Some(mut rest) = text.strip_prefix('[') else {
        return toml_scalar(text);
    };
    let mut items = Vec::new();
    loop {
        rest = toml_ws(rest);
        if let Some(after) = rest.strip_prefix(']') {
            return Some((Value::Array(items), after));
        }
        let (item, after) = toml_scalar(rest)?;
        items.push(item);
        rest = toml_ws(after);
        if let Some(after) = rest.strip_prefix(',') {
            rest = after;
        } else if !rest.starts_with(']') {
            return None;
        }
    }
}

/// The table at `path`, made on the way; None when a value is in the way.
fn toml_table<'a>(
    root: &'a mut Map<String, Value>,
    path: &[String],
) -> Option<&'a mut Map<String, Value>> {
    let mut table = root;
    for key in path {
        table = table
            .entry(key.clone())
            .or_insert_with(|| Value::Object(Map::new()))
            .as_object_mut()?;
    }
    Some(table)
}

/// `tomllib.loads` for plain tables, dotted keys, strings with no escape,
/// booleans, decimal numbers and one-line arrays. None for anything else
/// (an array of tables, an inline table, a date, a repeated key), so
/// Python reads it.
fn toml_subset(text: &str) -> Option<Value> {
    if text
        .chars()
        .any(|c| (c < ' ' && c != '\t' && c != '\n') || c == '\u{7f}')
    {
        return None;
    }
    let mut root = Map::new();
    let mut declared: Vec<Vec<String>> = Vec::new();
    let mut dotted: Vec<Vec<String>> = Vec::new();
    let mut current: Vec<String> = Vec::new();
    for raw in text.split('\n') {
        let line = raw.trim_matches([' ', '\t']);
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(inner) = line.strip_prefix('[') {
            if inner.starts_with('[') {
                return None;
            }
            let (path, after) = toml_keys(inner)?;
            toml_tail(after.strip_prefix(']')?)?;
            if declared.contains(&path) || dotted.contains(&path) {
                return None;
            }
            toml_table(&mut root, &path)?;
            declared.push(path.clone());
            current = path;
            continue;
        }
        let (keys, after) = toml_keys(line)?;
        let after = toml_ws(after.strip_prefix('=')?);
        let (value, after) = toml_value(after)?;
        toml_tail(after)?;
        let mut full = current.clone();
        for (i, key) in keys.iter().enumerate() {
            full.push(key.clone());
            if i + 1 < keys.len() {
                if declared.contains(&full) {
                    return None;
                }
                if !dotted.contains(&full) {
                    dotted.push(full.clone());
                }
            }
        }
        let (leaf, parent) = full.split_last()?;
        let table = toml_table(&mut root, parent)?;
        if table.contains_key(leaf) {
            return None;
        }
        table.insert(leaf.clone(), value);
    }
    Some(Value::Object(root))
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

/// `re.findall(r"~/[^\s`\"'<>),;]+", text)`.
fn home_paths(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let stop = |c: char| py_space(c) || "`\"'<>),;".contains(c);
    let mut out = Vec::new();
    let mut i = 0;
    while i + 1 < chars.len() {
        if chars[i] == '~' && chars[i + 1] == '/' {
            let mut end = i + 2;
            while end < chars.len() && !stop(chars[end]) {
                end += 1;
            }
            if end > i + 2 {
                out.push(chars[i..end].iter().collect());
                i = end;
                continue;
            }
        }
        i += 1;
    }
    out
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

/// One Agentfile's legacy `workSteps` lost from the plan (`workflow_check`).
fn lost_steps(path: &Path, planned: &[String], lost: &mut usize) {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
        Err(_) => {
            *lost += 1;
            return;
        }
    };
    let Ok(text) = String::from_utf8(bytes) else {
        *lost += 1;
        return;
    };
    let Ok(data) = careerbrew_vault::json_yaml::yaml_read(&text) else {
        *lost += 1;
        return;
    };
    let items = match (&data, get(&data, "workSteps")) {
        (Canon::Map(_), None) => return,
        (Canon::Map(_), Some(Canon::List(items))) => items,
        (Canon::Map(_), Some(_)) => {
            *lost += 1;
            return;
        }
        _ => return,
    };
    for entry in items {
        let name = match entry {
            Canon::Map(_) => get(entry, "step"),
            other => Some(other),
        };
        match name {
            Some(Canon::Str(name)) => {
                let wanted = format!("/{}", name.trim_start_matches('/'));
                if !planned.contains(&wanted) {
                    *lost += 1;
                }
            }
            _ => *lost += 1,
        }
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
fn report_ready(report: &Value, source: &str, required: &[&str]) -> bool {
    let Some(map) = report.as_object() else {
        return false;
    };
    if !matches!(map.get("version"), Some(Value::Number(n)) if n.to_string() == "1") {
        return false;
    }
    let Some(commands) = map.get("commands").and_then(Value::as_array) else {
        return false;
    };
    let rows: Vec<&Value> = commands
        .iter()
        .filter(|row| row.get("sourcePath").and_then(Value::as_str) == Some(source))
        .collect();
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

/// Every `*.md` under `dir` (`Path.rglob`). None refuses a symbolic link
/// inside, or a folder it cannot list.
fn markdown_under(dir: &Path, out: &mut Vec<PathBuf>) -> Option<()> {
    for entry in std::fs::read_dir(dir).ok()? {
        let path = entry.ok()?.path();
        let meta = std::fs::symlink_metadata(&path).ok()?;
        if meta.file_type().is_symlink() {
            return None;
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
    for row in commands {
        if row.get("sourcePath").and_then(Value::as_str) != Some(source) {
            continue;
        }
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

/// `workflow_check.check(declared)` with no plugin; `required` names the
/// primary agents, whose installed `/work` copies agentbrew reports. None
/// refuses.
fn workflow_rows(repo: &Path, home: &Path, steps: &[Value], required: &[&str]) -> Option<Vec<J>> {
    use careerbrew_setup::workflow::Kind;
    let inventory = careerbrew_setup::workflow::repository(repo).ok()?;
    let selected: Vec<&PathBuf> = inventory
        .entries
        .iter()
        .filter(|e| {
            e.kind == Kind::Command
                && e.path.file_name().and_then(|n| n.to_str()) == Some("work.md")
        })
        .map(|e| &e.path)
        .collect();
    let mut unreadable = !inventory.problems.is_empty() || selected.len() != 1;
    let mut want = Vec::new();
    if !unreadable {
        match careerbrew_setup::workflow::read(selected[0], repo, None) {
            Ok(bytes) => want = bytes,
            Err(_) => unreadable = true,
        }
    }
    let report = if required.is_empty() {
        Value::Null
    } else {
        command_report(repo)?
    };
    let source = if unreadable {
        String::new()
    } else {
        std::fs::canonicalize(selected[0])
            .ok()?
            .to_str()?
            .to_owned()
    };
    let ready = !unreadable && (required.is_empty() || report_ready(&report, &source, required));
    let installed = if unreadable {
        Vec::new()
    } else {
        reported_bodies(&report, &source, required)?
    };
    let mut missing: std::collections::BTreeSet<String> = Default::default();
    let first = String::from_utf8_lossy(&want).into_owned();
    for text in std::iter::once(&first).chain(installed.iter()) {
        for p in home_paths(&strip_fences(text)) {
            if !home_path_exists(&p, home) {
                missing.insert(p);
            }
        }
    }
    let planned: Vec<String> = steps
        .iter()
        .filter_map(|s| s.get("step").and_then(Value::as_str).map(str::to_owned))
        .collect();
    let mut lost = 0;
    for agentfile in [
        repo.join("Agentfile.yaml"),
        home.join(".config/agentbrew/Agentfile.yaml"),
    ] {
        lost_steps(&agentfile, &planned, &mut lost);
    }
    let mut unresolved = 0;
    for step in steps {
        match step.get("path").and_then(Value::as_str) {
            Some(path) if !path.is_empty() => {
                if !expand(path, home)?.is_file() {
                    unresolved += 1;
                }
            }
            _ => unresolved += 1,
        }
    }
    Some(vec![
        J::M(vec![
            ("check", s("installed-command")),
            ("ok", J::B(ready)),
            (
                "value",
                s(if ready {
                    "ready"
                } else {
                    "missing, stale or readiness unavailable"
                }),
            ),
            ("safe", s("preserve and adopt edited /work copies into the source, then run agentbrew sync; never remove an unknown owner edit")),
        ]),
        J::M(vec![
            ("check", s("command-paths")),
            ("ok", J::B(missing.is_empty())),
            ("value", s(format!("{} missing path(s)", missing.len()))),
            ("safe", s("repair the missing ~/ paths in the installed /work source, then agentbrew sync")),
        ]),
        J::M(vec![
            ("check", s("plan-steps")),
            ("ok", J::B(lost == 0)),
            ("value", s(format!("{lost} missing legacy step(s)"))),
            ("safe", s("move Agentfile workSteps into the plugin manifest work_steps, then careerbrew plugin refresh")),
        ]),
        J::M(vec![
            ("check", s("step-files")),
            ("ok", J::B(unresolved == 0)),
            ("value", s(format!("{unresolved} unresolved step(s)"))),
            ("safe", s("repair each source_error in careerbrew day run --json; restore its declared file in its owning source")),
        ]),
    ])
}

/// `cron_check.check(env)` with no saved loop (the plan home has none).
fn cron_row(goal: &str) -> J {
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
    J::M(vec![
        ("check", s("goal and cron")),
        ("ok", J::B(true)),
        ("value", s(format!("goal hook {state}; 0 active session cron(s)"))),
        ("safe", s("session cron jobs fire only while idle: run careerbrew day loop catch-up at each turn start; the host supplies CAREERBREW_GOAL_ACTIVE=1 only while its goal hook is active")),
    ])
}

// ---------- the home beyond the plan ----------

/// `pm_promises.view` over `projects.records()` finds no PM promise and
/// raises nothing. None refuses.
fn projects_ok(root: &Path) -> Option<()> {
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
                if promise.get("source").and_then(Value::as_str) == Some("pm-update") {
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
fn machine_ok(root: &Path) -> Option<()> {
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

/// A recheck `questions.check_one` runs here: none, a link, or a command
/// from no plugin. None refuses the others (sign-in, review, a plugin).
fn recheck_ok(recheck: &str, source: &str) -> Option<()> {
    match careerbrew_workday::questions::kind(recheck).as_str() {
        "none" | "url" => Some(()),
        "command" if !source.starts_with("plugin:") => Some(()),
        _ => None,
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

/// `end.last_handoff_day(today)`, its items and the open questions. None
/// refuses.
fn morning_plan(root: &Path, today: NaiveDate) -> Option<Morning> {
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
            let source = opt_text(&item, "source")?;
            if !recheck.is_empty() {
                let source = if source.is_empty() {
                    "agent"
                } else {
                    source.as_str()
                };
                recheck_ok(&recheck, source)?;
            }
        }
        out.push(item);
    }
    for q in &live {
        let recheck = q.get("recheck").and_then(Value::as_str).unwrap_or("");
        let source = q.get("source").and_then(Value::as_str).unwrap_or("agent");
        recheck_ok(recheck, source)?;
    }
    Some(Morning {
        from,
        items: out,
        live,
    })
}

/// The text lines `cmd_day_start` prints for the morning recheck: a count
/// line, each item that did not close, and where to see the open items.
fn handoff_lines(handoff: &J) -> String {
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
        return String::new();
    }
    let count = |st: &str| items.iter().filter(|i| text(i, "state") == st).count();
    let mut out = format!(
        "  handoff from {from}: {} item(s) rechecked: {} still open, {} closed (dropped), {} for an agent to check, {} unknown\n",
        items.len(),
        count("open"),
        count("closed"),
        count("agent"),
        count("unknown")
    );
    for i in items {
        if text(i, "state") != "closed" {
            out.push_str(&format!(
                "    [{}] {} {}: {}\n",
                text(i, "id"),
                text(i, "section"),
                text(i, "state"),
                text(i, "why")
            ));
        }
    }
    out.push_str("  the open items: careerbrew day handoff show\n");
    out
}

/// `end.morning(today)`: each item of the last handoff, rechecked; a closed
/// one leaves the handoff. None stops (an unexpected error).
fn morning(root: &Path, plan: &Morning) -> Option<J> {
    use careerbrew_workday::questions::{check_one, close, LocalRechecks};
    let Some(from) = plan.from else {
        return Some(J::M(vec![("from", s("")), ("items", J::L(Vec::new()))]));
    };
    let mut out = Vec::new();
    let (mut closed, mut open) = (0, 0);
    for item in &plan.items {
        let id = item.get("id").and_then(Value::as_str)?;
        let section = item.get("section").and_then(Value::as_str)?;
        let (state, why) = if section == "questions" {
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
                    let (state, why) = check_one(root, q, &LocalRechecks, None).ok()?;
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
                check_one(root, &q, &LocalRechecks, None).ok()?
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

/// The plain `day start`, with or without `--json`.
pub fn day_start(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    if !inputs_ok(ctx) || !event_version_ok() {
        return None;
    }
    let json = args.flag("json");
    let root = ctx.root.as_path();
    let plan = plan_with(
        ctx,
        Opts {
            started: true,
            ..Opts::default()
        },
    )?;
    let repo = crate::steps::unowned::repo_root()?;
    let home = PathBuf::from(std::env::var("HOME").ok()?);
    if !home.is_absolute() {
        return None;
    }

    // Every refusal before the first write.
    let mut sources = Vec::new();
    let mut need_signin = Vec::new();
    for step in &plan.steps {
        let name = step.get("step").and_then(Value::as_str)?.to_owned();
        let from = step.get("from").and_then(Value::as_str)?;
        if !matches!(from, "careerbrew" | "settings") {
            return None;
        }
        let uses: Vec<&str> = match step.get("uses") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Array(items)) => items.iter().map(Value::as_str).collect::<Option<_>>()?,
            Some(_) => return None,
        };
        if uses.iter().any(|u| u.starts_with("checkout:")) {
            return None;
        }
        if uses.iter().any(|u| u.starts_with("browser:")) {
            need_signin.push(name.clone());
        }
        if let Some(path) = step.get("path").and_then(Value::as_str) {
            if !path.is_empty() {
                expand(path, &home)?;
            }
        }
        sources.push((name, step_source(root, step)?));
    }
    projects_ok(root)?;
    machine_ok(root)?;
    let day = careerbrew_workday::today();
    let handoff = morning_plan(root, day)?;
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

    // `start.checkouts(declared)`: careerbrew's own checkout, then each
    // step's source; only careerbrew's own is served.
    let self_top = toplevel(&repo);
    let mut found: Vec<(String, Vec<String>)> = Vec::new();
    let mut add = |top: Option<String>, why: String| {
        let Some(top) = top else { return };
        match found.iter_mut().find(|(t, _)| *t == top) {
            Some((_, reasons)) => {
                if !reasons.contains(&why) {
                    reasons.push(why);
                }
            }
            None => found.push((top, vec![why])),
        }
    };
    add(self_top.clone(), "careerbrew".to_owned());
    for (name, source) in &sources {
        add(source.clone(), format!("step:{name}"));
    }
    if found.iter().any(|(top, _)| Some(top) != self_top.as_ref()) {
        return None; // a second checkout needs labels
    }

    // Writes start here: `pm_promises.reconcile` and `plan.build` take the
    // sent-day lock and the feed lock.
    plan_locks(root, &plan)?;
    let mut refresh = Vec::new();
    for (top, why) in &found {
        refresh.push((refresh_one(top), why.clone()));
    }
    let mut checks = shell_rows(&shell_env)?;
    checks.extend(mcp_rows(&home)?);
    checks.extend(workflow_rows(&repo, &home, &plan.steps, &agents)?);
    checks.push(cron_row(&goal));
    let (status, why) = if need_signin.is_empty() {
        ("none needed", "")
    } else {
        (
            "no probe",
            "set work_signin_probe to check sign-in before stage 1",
        )
    };
    let handoff = morning(root, &handoff)?;
    let handoff_text = handoff_lines(&handoff);
    let refresh_rows: Vec<J> = refresh
        .iter()
        .map(|(r, why)| {
            J::M(vec![
                ("path", s(r.path.clone())),
                ("status", s(r.status)),
                ("before", s(r.before.clone())),
                ("after", s(r.after.clone())),
                ("behind", J::I(r.behind)),
                ("for", names(why)),
                ("duplicate_of", s("")),
            ])
        })
        .collect();
    let trap_lines: Vec<(&'static str, String)> = checks.iter().filter_map(attention).collect();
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
    if status == "none needed" {
        careerbrew_workday::questions::close(root, "signin", "no step needs sign-in", day, None)
            .ok()?;
    }
    record.push(("questions", J::L(Vec::new())));
    let moved = refresh
        .iter()
        .filter(|(r, _)| r.status == "fast-forwarded")
        .count();
    let left = refresh
        .iter()
        .filter(|(r, _)| NOT_TOUCHED.contains(&r.status))
        .count();
    careerbrew_workday::emit(
        root,
        "workday.start",
        serde_json::json!({
            "checkouts": refresh.len(),
            "fast_forwarded": moved,
            "not_touched": left,
            "traps": trap_lines.len(),
            "signin": status.replace(' ', "-"),
        }),
    )
    .ok()?;

    let mut stdout = String::new();
    if json {
        dump(&J::M(record), &mut stdout);
        stdout.push('\n');
    } else {
        for (r, _) in &refresh {
            let note = if r.status == "fast-forwarded" {
                format!(
                    "fast-forwarded {} commit(s) {} -> {}",
                    r.behind, r.before, r.after
                )
            } else if NOT_TOUCHED.contains(&r.status) {
                format!("not touched: {}", r.status)
            } else {
                format!("{} at {}", r.status, r.before)
            };
            stdout.push_str(&format!("  {}  {note}\n", r.path));
        }
        for (label, text) in &trap_lines {
            stdout.push_str(&format!("  {label}  {text}\n"));
        }
        let traps =
            careerbrew_setup::resolved(&repo).join("skills/careerbrew-work-day/shell-traps.md");
        stdout.push_str(&format!(
            "  every step reads the shell traps first: {}\n",
            shown(&traps.display().to_string())
        ));
        if status == "no probe" {
            stdout.push_str(&format!(
                "  sign-in: no probe set for {} (careerbrew config set work_signin_probe '<command>')\n",
                need_signin.join(", ")
            ));
        }
        stdout.push_str(&handoff_text);
        stdout.push_str(&format!(
            "work day start: {} checkout(s), {moved} fast-forwarded, {left} not touched; {} shell trap(s); sign-in {status}; 0 question(s)\n",
            refresh.len(),
            trap_lines.len()
        ));
    }
    Some(Outcome {
        stdout,
        stderr: String::new(),
        code: 0,
        emit_event: true,
    })
}
