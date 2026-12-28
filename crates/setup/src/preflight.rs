//! MCP preflight, explicitly confirmed repair, self-update and workflow checks.

use crate::value;
use crate::{Result, SetupError};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Only compare in-memory digests. An unavailable CLI cannot prove staleness.
pub fn github_mismatch(launchd: &str, github: &str) -> bool {
    use sha2::{Digest, Sha256};
    !launchd.is_empty() && !github.is_empty() && Sha256::digest(launchd) != Sha256::digest(github)
}

fn value_error(message: impl Into<String>) -> SetupError {
    SetupError::new("ValueError", message)
}

pub fn vars_in(server: &Value) -> Vec<String> {
    let mut names = BTreeSet::new();
    let mut texts = vec![value::text(value::get(server, "url"))];
    for key in ["headers", "http_headers"] {
        if let Some(headers) = value::get(server, key).and_then(Value::as_object) {
            texts.extend(headers.values().map(|value| value::text(Some(value))));
        }
    }
    for text in texts {
        let mut rest = text.as_str();
        while let Some(start) = rest.find("${") {
            rest = &rest[start + 2..];
            let Some(end) = rest.find('}') else {
                break;
            };
            let token = &rest[..end];
            let name = token.split(":-").next().unwrap_or("");
            if name
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
                && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            {
                names.insert(name.to_owned());
            }
            rest = &rest[end + 1..];
        }
    }
    if let Some(references) = value::get(server, "env_http_headers").and_then(Value::as_object) {
        for reference in references.values().filter_map(Value::as_str) {
            if !reference.is_empty() {
                names.insert(reference.to_owned());
            }
        }
    }
    if let Some(reference) = value::get(server, "bearer_token_env_var").and_then(Value::as_str) {
        if !reference.is_empty() {
            names.insert(reference.to_owned());
        }
    }
    names.into_iter().collect()
}

struct Url<'a> {
    scheme: &'a str,
    host: &'a str,
    port: Option<u16>,
    userinfo: bool,
}

fn parse_url(text: &str) -> Option<Url<'_>> {
    let (scheme, rest) = text.split_once("://")?;
    let authority = rest.split('/').next().unwrap_or(rest);
    let userinfo = authority.contains('@');
    let hostport = authority.rsplit('@').next().unwrap_or(authority);
    let (host, port) = if hostport.starts_with('[') {
        let end = hostport.find(']')?;
        let host = &hostport[1..end];
        let port = hostport[end + 1..]
            .strip_prefix(':')
            .and_then(|value| value.parse().ok());
        (host, port)
    } else if let Some((host, port)) = hostport.rsplit_once(':') {
        (host, port.parse().ok())
    } else {
        (hostport, None)
    };
    if host.is_empty() {
        return None;
    }
    Some(Url {
        scheme,
        host,
        port,
        userinfo,
    })
}

pub fn github_auth_header(server: &Value) -> Option<String> {
    let url_text = value::text(value::get(server, "url"));
    let url = parse_url(&url_text)?;
    if url.scheme != "https"
        || !matches!(
            url.host,
            "github.com" | "api.github.com" | "api.githubcopilot.com"
        )
        || url.userinfo
        || !matches!(url.port, None | Some(443))
        || !matches!(
            value::get(server, "type")
                .and_then(Value::as_str)
                .unwrap_or("http"),
            "http" | "sse"
        )
        || value::get(server, "headersHelper").is_some()
    {
        return None;
    }
    let headers = value::get(server, "headers")?.as_object()?;
    let names = headers
        .keys()
        .filter(|key| key.to_lowercase() == "authorization")
        .collect::<Vec<_>>();
    if names.len() != 1 {
        return None;
    }
    let value = headers[names[0]].as_str()?;
    let mut parts = value.split_whitespace();
    if parts
        .next()
        .is_some_and(|part| part.eq_ignore_ascii_case("bearer"))
        && parts.next() == Some("${GITHUB_TOKEN}")
        && parts.next().is_none()
    {
        Some(names[0].clone())
    } else {
        None
    }
}

fn local_endpoint(text: &str) -> Option<(&str, u16)> {
    let url = parse_url(text)?;
    if !matches!(url.host, "localhost" | "127.0.0.1" | "::1") {
        return None;
    }
    let port = url
        .port
        .unwrap_or(if url.scheme == "https" { 443 } else { 80 });
    Some((url.host, port))
}

/// Collect facts for check_rows with no repair host. Keep only the variable
/// state (absent, empty or set). Credential comparison needs separate facts.
pub fn probe_facts(
    entries: &Value,
    mut getenv: impl FnMut(&str) -> Option<String>,
    mut port_open: impl FnMut(&str, u16) -> bool,
    mut command_found: impl FnMut(&str, &str) -> bool,
) -> Value {
    let path = getenv("PATH")
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "/usr/bin:/bin:/usr/sbin:/sbin".to_owned());
    let mut servers = Map::new();
    for (name, server) in entries.as_object().into_iter().flatten() {
        let mut vars = Map::new();
        for key in vars_in(server) {
            let state = match getenv(&key) {
                None => Value::Null,
                Some(text) if text.is_empty() => json!(""),
                Some(_) => json!("set"),
            };
            vars.insert(key, state);
        }
        let empty = vars.values().any(|v| v == "");
        let mut fact = json!({"vars": vars});
        if !empty {
            let url = value::text(value::get(server, "url"));
            if let Some((host, port)) = local_endpoint(&url) {
                fact["port_open"] = json!(port_open(host, port));
            } else if url.is_empty() {
                let command = value::text(value::get(server, "command"));
                if !command.is_empty() {
                    fact["command_found"] = json!(command_found(&command, &path));
                }
            }
        }
        servers.insert(name.clone(), fact);
    }
    json!({"servers": servers})
}

pub const GITHUB_MISMATCH_REPAIR: &str = "the desktop app and GitHub CLI use different credentials. Keep the current setting if intentional. Only after the owner approves using the gh login, run careerbrew day start --fix --yes, reconnect and recheck";

pub fn check_rows(servers: &Value, facts: &Value, repair_host: &str) -> Vec<Value> {
    let Some(servers) = servers.as_object() else {
        return Vec::new();
    };
    if servers.is_empty() {
        return Vec::new();
    }
    let mut rows = Vec::new();
    for (name, server) in servers {
        let empty = json!({});
        let fact = value::get(facts, "servers")
            .and_then(Value::as_object)
            .and_then(|items| items.get(name))
            .unwrap_or(&empty);
        let vars = value::get(fact, "vars")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let empty_names = vars_in(server)
            .into_iter()
            .filter(|name| vars.get(name) == Some(&Value::String(String::new())))
            .collect::<Vec<_>>();
        if !empty_names.is_empty() {
            let names = empty_names.join(", ");
            let mut safe = format!(
                "the desktop app sees {names} empty: `launchctl setenv {} <value>`, then restart the app",
                empty_names[0]
            );
            if repair_host == "claude"
                && empty_names == ["GITHUB_TOKEN"]
                && github_auth_header(server).is_some()
            {
                safe = match value::get(fact, "ownership_error").and_then(Value::as_str) {
                    Some(error) => error.to_owned(),
                    None => "after the owner approves changing Claude connector settings, run careerbrew day start --fix --yes; reconnect with the host's supported tool and recheck; no token belongs in chat".into(),
                };
            }
            rows.push(json!({"check": format!("mcp {name}"), "value": "empty launchd var", "ok": false, "safe": safe}));
            continue;
        }
        let launchd = vars
            .get("GITHUB_TOKEN")
            .and_then(Value::as_str)
            .unwrap_or("");
        if repair_host == "claude" && !launchd.is_empty() && github_auth_header(server).is_some() {
            if let Some(github) = value::get(fact, "github_token").and_then(Value::as_str) {
                if github_mismatch(launchd, github) {
                    let safe = value::get(fact, "ownership_error")
                        .and_then(Value::as_str)
                        .unwrap_or(GITHUB_MISMATCH_REPAIR);
                    rows.push(json!({"check": format!("mcp {name}"), "value": "GitHub credential mismatch", "ok": false, "safe": safe}));
                    continue;
                }
            }
        }
        let url_text = value::text(value::get(server, "url"));
        if !url_text.is_empty() {
            if let Some((_, port)) = local_endpoint(&url_text) {
                if !value::bool_value(value::get(fact, "port_open")) {
                    rows.push(json!({"check": format!("mcp {name}"), "value": format!("port {port} closed"), "ok": false, "safe": format!("nothing answers on localhost:{port}: start the app that serves it (an IDE), or remove the server")}));
                }
            }
            continue;
        }
        let command = value::text(value::get(server, "command"));
        if !command.is_empty() && !value::bool_value(value::get(fact, "command_found")) {
            rows.push(json!({"check": format!("mcp {name}"), "value": "command not on launchd PATH", "ok": false, "safe": format!("the desktop app cannot find `{command}`: use its full path in the config, or `launchctl setenv PATH ...`, then restart the app")}));
        }
    }
    if rows.is_empty() {
        rows.push(json!({"check": "mcp", "value": format!("{} servers", servers.len()), "ok": true, "safe": "every MCP server resolves in the desktop app's launchd env"}));
    }
    rows
}

pub fn servers(contents: &str, strict: bool) -> std::result::Result<Value, String> {
    let data: Value = serde_json::from_str(contents).map_err(|_| "invalid JSON")?;
    let map = data.as_object().ok_or("MCP config is not an object")?;
    let found = map.get("mcpServers").cloned().unwrap_or_else(|| json!({}));
    let servers = found.as_object().ok_or("MCP server map is not an object")?;
    if strict {
        for entry in servers.values() {
            let entry = entry
                .as_object()
                .ok_or("MCP server entry is not an object")?;
            if entry.get("enabled") == Some(&Value::Bool(false)) {
                continue;
            }
            if entry.contains_key("enabled") && !entry["enabled"].is_boolean() {
                return Err("MCP enabled flag is not a boolean".into());
            }
            for field in ["headers", "http_headers", "env_http_headers"] {
                if let Some(value) = entry.get(field) {
                    if value
                        .as_object()
                        .is_none_or(|headers| headers.values().any(|value| !value.is_string()))
                    {
                        return Err("MCP header map must contain string keys and values".into());
                    }
                }
            }
        }
    }
    Ok(Value::Object(
        servers
            .iter()
            .filter(|(_, entry)| {
                entry.is_object() && value::get(entry, "enabled") != Some(&Value::Bool(false))
            })
            .map(|(name, entry)| (name.clone(), entry.clone()))
            .collect(),
    ))
}

fn check_source_ownership(home: &Path, name: &str) -> Result<()> {
    let path = home.join(".config/agentbrew/state.yaml");
    if !path.exists() && !path.is_symlink() {
        return Ok(());
    }
    let text = std::fs::read_to_string(path)
        .map_err(|_| value_error("connector source ownership is unreadable; repair the agentbrew source registry and retry"))?;
    let state = value::yaml_read(&text)
        .map_err(|_| value_error("connector source ownership is unreadable; repair the agentbrew source registry and retry"))?;
    let registered = value::get(&state, "mcpServers")
        .and_then(Value::as_array)
        .ok_or_else(|| value_error("connector source ownership is unreadable; repair the agentbrew source registry and retry"))?;
    if registered
        .iter()
        .any(|item| !item.is_object() || value::get(item, "name").and_then(Value::as_str).is_none())
    {
        return Err(value_error("connector source ownership is unreadable; repair the agentbrew source registry and retry"));
    }
    if registered
        .iter()
        .any(|item| value::get(item, "name").and_then(Value::as_str) == Some(name))
    {
        return Err(value_error("agentbrew owns this connector: change its registered source, then run agentbrew sync; do not edit the generated Claude settings"));
    }
    Ok(())
}

fn shell_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

fn helper_command(gh: &Path) -> Result<String> {
    let current = std::env::current_exe()?.canonicalize()?;
    Ok(format!(
        "{} github-header-helper {}",
        shell_quote(&current.to_string_lossy()),
        shell_quote(&gh.to_string_lossy())
    ))
}

/// Repair only an empty Claude GitHub token reference after explicit yes.
/// The symlink itself is never replaced; its target retains its mode.
pub fn fix_github_headers(
    yes: bool,
    requested: &Path,
    probe: Option<&str>,
    gh: &Path,
) -> Result<Value> {
    if !yes {
        return Err(value_error("--fix changes Claude connector settings; use --yes only after the owner approves this repair"));
    }
    let target = requested.canonicalize().map_err(|_| {
        value_error(
            "Claude connector settings are unavailable or malformed; no repair was completed",
        )
    })?;
    let lock_path = target.with_file_name(format!(
        ".{}.careerbrew-mcp.lock",
        target.file_name().unwrap().to_string_lossy()
    ));
    let lock = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(lock_path)?;
    // SAFETY: this invocation owns the lock descriptor; the OS releases the
    // advisory lock when the descriptor closes on every return path.
    if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX) } != 0 {
        return Err(SetupError::io());
    }
    if requested.canonicalize().ok().as_ref() != Some(&target) {
        return Err(value_error(
            "connector settings changed during repair; retry after the other writer finishes",
        ));
    }
    let original = std::fs::read(&target)?;
    let before = std::fs::metadata(&target)?;
    let text = String::from_utf8(original.clone()).map_err(|_| {
        value_error(
            "Claude connector settings are unavailable or malformed; no repair was completed",
        )
    })?;
    let mut data: Value = serde_json::from_str(&text).map_err(|_| {
        value_error(
            "Claude connector settings are unavailable or malformed; no repair was completed",
        )
    })?;
    let configured = servers(&text, true).map_err(|_| {
        value_error(
            "Claude connector settings are unavailable or malformed; no repair was completed",
        )
    })?;
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"));
    let mut repaired = Vec::new();
    for (name, server) in configured.as_object().unwrap() {
        let Some(auth) = github_auth_header(server) else {
            continue;
        };
        if !probe.is_some_and(str::is_empty) {
            continue;
        }
        check_source_ownership(&home, name)?;
        let entry = data
            .get_mut("mcpServers")
            .and_then(Value::as_object_mut)
            .and_then(|items| items.get_mut(name))
            .ok_or_else(|| value_error("connector settings changed during repair"))?;
        let headers = value::get(server, "headers")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let mut kept = Map::new();
        for (key, value) in headers {
            if key != auth {
                kept.insert(key, value);
            }
        }
        value::set(entry, "headers", Value::Object(kept));
        value::set(entry, "headersHelper", json!(helper_command(gh)?));
        repaired.push(name.clone());
    }
    let changed = repaired.len();
    if changed > 0 {
        let mut temporary = tempfile::Builder::new()
            .prefix(".careerbrew-mcp-")
            .suffix(".tmp")
            .tempfile_in(target.parent().unwrap())?;
        temporary.write_all((serde_json::to_string_pretty(&data).unwrap() + "\n").as_bytes())?;
        temporary.as_file().sync_all()?;
        std::fs::set_permissions(
            temporary.path(),
            std::fs::Permissions::from_mode(before.permissions().mode() & 0o7777),
        )?;
        let latest = std::fs::metadata(&target)?;
        if requested.canonicalize().ok().as_ref() != Some(&target)
            || std::fs::read(&target)? != original
            || (
                latest.ino(),
                latest.mode(),
                latest.mtime(),
                latest.mtime_nsec(),
            ) != (
                before.ino(),
                before.mode(),
                before.mtime(),
                before.mtime_nsec(),
            )
        {
            return Err(value_error(
                "connector settings changed during repair; retry after the other writer finishes",
            ));
        }
        for name in repaired {
            check_source_ownership(&home, &name)?;
        }
        temporary.persist(&target).map_err(|_| SetupError::io())?;
    }
    Ok(json!({
        "changed": changed,
        "status": if changed > 0 { "configured" } else { "unchanged" },
        "verification": "configuration only; live authentication is not checked",
        "next": if changed > 0 { "reconnect the GitHub connector with the host's supported tool, then run careerbrew day start" } else { "no automatic change; rerun careerbrew day start and keep any remaining recovery question" },
    }))
}

pub fn launcher_ready() -> bool {
    let folder = std::env::var_os("CAREERBREW_BIN_DIR")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/bin")))
        .unwrap_or_else(|| PathBuf::from(".local/bin"));
    let launcher = folder.join("careerbrew");
    std::fs::read(&launcher).ok().is_some_and(|bytes| {
        let marker = b"# careerbrew launcher, written by scripts/install-launcher.sh";
        bytes.windows(marker.len()).any(|window| window == marker)
            && std::fs::metadata(launcher)
                .ok()
                .is_some_and(|metadata| metadata.permissions().mode() & 0o111 != 0)
    })
}

const TAIL_BYTES: u64 = 64 * 1024;
const TAIL_LINES: usize = 3;
const LINE_CHARS: usize = 200;

/// `self_update._ANSI` (`\x1b\[[0-?]*[ -/]*[@-~]|\x1b.?`): drop terminal escapes.
fn strip_escapes(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] != '\x1b' {
            out.push(chars[i]);
            i += 1;
            continue;
        }
        let mut j = i + 1;
        if chars.get(j) == Some(&'[') {
            j += 1;
            while chars.get(j).is_some_and(|c| ('\x30'..='\x3f').contains(c)) {
                j += 1;
            }
            while chars.get(j).is_some_and(|c| ('\x20'..='\x2f').contains(c)) {
                j += 1;
            }
            if chars.get(j).is_some_and(|c| ('\x40'..='\x7e').contains(c)) {
                i = j + 1;
                continue;
            }
        }
        // No full sequence: the escape and one following character (not a newline) go.
        i += 1;
        if chars.get(i).is_some_and(|c| *c != '\n') {
            i += 1;
        }
    }
    out
}

/// Keep complete lines within a byte budget. Callers that buffer only a tail
/// retain one extra byte to distinguish a line boundary from a split line.
pub fn complete_tail(output: &[u8], limit: usize) -> &[u8] {
    let start = output.len().saturating_sub(limit);
    let tail = &output[start..];
    if start == 0 || matches!(output[start - 1], b'\n' | b'\r') {
        return tail;
    }
    match tail.iter().position(|&byte| matches!(byte, b'\n' | b'\r')) {
        Some(end) => &tail[end + 1..],
        None => &[],
    }
}

/// `self_update.failure_detail`: the exit code plus the last 3 non-empty output
/// lines, scrubbed of escapes and control characters, cut to 200 characters,
/// with the home folder shown as `~`.
pub fn failure_detail(code: &str, output: &[u8], terms: &[String]) -> String {
    failure_output(code, output).render(terms)
}

/// Keep the last three scrubbed lines whole until all repairs have finished.
/// Only the status is visible before the caller supplies the final terms.
#[derive(Default)]
pub struct RepairDetail {
    pub status: String,
    lines: Vec<String>,
}

impl RepairDetail {
    pub fn render(self, terms: &[String]) -> String {
        self.render_with_paths(terms, str::to_owned)
    }

    /// Replace checkout paths while a term or the line limit can still fall inside one.
    pub fn render_with_paths(self, terms: &[String], label: impl Fn(&str) -> String) -> String {
        let mut detail = self.status;
        for line in self.lines {
            let line = careerbrew_policy::outputs::redact_union(&label(&line), terms);
            detail.push('\n');
            detail.push_str(&careerbrew_policy::outputs::cut(&line, LINE_CHARS, &[]));
        }
        detail
    }
}

impl From<&str> for RepairDetail {
    fn from(status: &str) -> Self {
        Self {
            status: status.to_owned(),
            lines: Vec::new(),
        }
    }
}

pub fn failure_output(code: &str, output: &[u8]) -> RepairDetail {
    let text = String::from_utf8_lossy(complete_tail(output, TAIL_BYTES as usize));
    let home = std::env::var("HOME").unwrap_or_default();
    let mut lines: Vec<String> = Vec::new();
    for raw in strip_escapes(&text).split(['\r', '\n']) {
        let cleaned: String = raw
            .replace('\t', " ")
            .chars()
            .filter(|c| !c.is_control())
            .collect();
        let mut line = cleaned.trim().to_owned();
        if !home.is_empty() && home != "/" {
            line = line.replace(&home, "~");
        }
        if !line.is_empty() {
            lines.push(line);
        }
    }
    let keep = lines.len().saturating_sub(TAIL_LINES);
    RepairDetail {
        status: format!("exit code {code}"),
        lines: lines.split_off(keep),
    }
}

/// Run one self-update repair with no input and a bounded process lifetime.
/// Returns `(ok, detail)`. The detail is empty when it passed. Output goes to an
/// unnamed temporary file, and only a scrubbed tail of a failed run is kept,
/// because it may contain private paths.
pub fn repair_detail(argv: &[String], cwd: &Path, terms: &[String]) -> (bool, String) {
    let (ok, detail) = repair_output(argv, cwd);
    (ok, detail.render(terms))
}

/// Use when a repair can install terms that apply to its own output.
pub fn repair_output(argv: &[String], cwd: &Path) -> (bool, RepairDetail) {
    if argv.is_empty() {
        return (false, "could not start".into());
    }
    let mut command = Command::new(&argv[0]);
    if argv[1..] == ["sync"]
        && Path::new(&argv[0])
            .file_name()
            .is_some_and(|name| name == "agentbrew")
    {
        // Agentbrew's LaunchAgent checks expect a shell outside the active venv.
        command.env_remove("VIRTUAL_ENV");
        let venv = std::env::var_os("VIRTUAL_ENV").filter(|value| !value.is_empty());
        if let (Some(venv), Some(path)) = (venv, std::env::var_os("PATH")) {
            let Ok(parent_dir) = std::env::current_dir() else {
                return (false, "could not start".into());
            };
            let venv_bin = crate::resolved(&parent_dir.join(venv).join("bin"));
            let paths = std::env::split_paths(&path)
                .filter(|entry| crate::resolved(&parent_dir.join(entry)) != venv_bin);
            let Ok(path) = std::env::join_paths(paths) else {
                return (false, "could not start".into());
            };
            command.env("PATH", path);
        }
    }
    let Ok(mut output) = tempfile::tempfile() else {
        return (false, "could not start".into());
    };
    let Ok(errors) = output.try_clone() else {
        return (false, "could not start".into());
    };
    let mut child = match command
        .args(&argv[1..])
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(output.try_clone().map_or(Stdio::null(), Stdio::from))
        .stderr(Stdio::from(errors))
        .spawn()
    {
        Ok(child) => child,
        Err(_) => return (false, "could not start".into()),
    };
    // A first release build takes minutes (`self_update.repair_detail`).
    let limit = if argv
        .last()
        .is_some_and(|arg| arg == "scripts/build-native.sh" || arg == "scripts/native-program.sh")
    {
        1800
    } else {
        300
    };
    let deadline = Instant::now() + Duration::from_secs(limit);
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return (true, RepairDetail::default()),
            Ok(Some(status)) => {
                use std::io::{Read, Seek, SeekFrom};
                let size = output.metadata().map_or(0, |m| m.len());
                let mut tail = Vec::new();
                if output
                    .seek(SeekFrom::Start(size.saturating_sub(TAIL_BYTES + 1)))
                    .is_ok()
                {
                    let _ = output.read_to_end(&mut tail);
                }
                // A signal death has no code; Python reports it as a negative number.
                let code = status
                    .code()
                    .map_or_else(|| format!("-{}", signal_of(&status)), |c| c.to_string());
                return (false, failure_output(&code, &tail));
            }
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return (
                    false,
                    RepairDetail {
                        status: format!("timed out after {limit} seconds"),
                        ..Default::default()
                    },
                );
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return (false, "could not start".into());
            }
        }
    }
}

fn signal_of(status: &std::process::ExitStatus) -> i32 {
    use std::os::unix::process::ExitStatusExt;
    status.signal().unwrap_or(0)
}

/// `self_update.repair`: whether the repair passed.
pub fn repair(argv: &[String], cwd: &Path) -> bool {
    repair_output(argv, cwd).0
}

fn command_report_ready(report: &Value, source: &Path, required: &BTreeSet<String>) -> bool {
    if report.get("version") != Some(&json!(1)) {
        return false;
    }
    let Some(commands) = report.get("commands").and_then(Value::as_array) else {
        return false;
    };
    let expected = source
        .canonicalize()
        .unwrap_or_else(|_| source.to_path_buf());
    let rows = crate::workflow::command_rows(commands, &expected.to_string_lossy());
    if rows.is_empty() {
        return false;
    }
    for agent in required {
        if !rows.iter().any(|row| {
            value::get(row, "targets")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .any(|target| {
                    value::get(target, "agent").and_then(Value::as_str) == Some(agent)
                        && value::get(target, "ready") == Some(&Value::Bool(true))
                        && value::get(target, "status").and_then(Value::as_str) == Some("ready")
                        && value::get(target, "path")
                            .and_then(Value::as_str)
                            .is_some_and(|path| Path::new(path).is_absolute())
                })
        }) {
            return false;
        }
    }
    true
}

fn reported_bodies(report: &Value, source: &Path, required: &BTreeSet<String>) -> Vec<String> {
    let mut texts = Vec::new();
    let expected = source
        .canonicalize()
        .unwrap_or_else(|_| source.to_path_buf());
    let commands = report
        .get("commands")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    for row in crate::workflow::command_rows(commands, &expected.to_string_lossy()) {
        for target in value::get(row, "targets")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let agent = value::get(target, "agent")
                .and_then(Value::as_str)
                .unwrap_or("");
            if !required.contains(agent) {
                continue;
            }
            let Some(path) = value::get(target, "path").and_then(Value::as_str) else {
                continue;
            };
            let selected = Path::new(path);
            if !selected.is_absolute() || selected.is_symlink() {
                continue;
            }
            if selected.is_file() {
                if let Ok(text) = std::fs::read_to_string(selected) {
                    texts.push(text);
                }
            } else if selected.is_dir() {
                for entry in std::fs::read_dir(selected).into_iter().flatten().flatten() {
                    let path = entry.path();
                    if path.extension().is_some_and(|ext| ext == "md") && !path.is_symlink() {
                        if let Ok(text) = std::fs::read_to_string(path) {
                            texts.push(text);
                        }
                    }
                }
            }
        }
    }
    texts
}

/// `workflow_check._FALLBACK.search(line)`: the line names its path as
/// optional, so a miss only warns (#933).
pub fn fallback_line(line: &str) -> bool {
    let line = line.to_lowercase();
    let exists = ["exists", "is missing", "is absent", "is present"];
    [
        "fallback",
        "fall back",
        "optional",
        "no such ",
        "not installed",
        "if present",
        "if available",
    ]
    .iter()
    .any(|phrase| line.contains(phrase))
        || ["if ", "if it "].iter().any(|lead| {
            exists
                .iter()
                .any(|tail| line.contains(&format!("{lead}{tail}")))
        })
}

/// `re.finditer(r"~/[^\s`\"'<>),;]+", text)`: each `~/` path with its trailing
/// `.`, `:` and markdown emphasis (`*`, `_`) cut off, and whether its line
/// names it as a fallback (`fallback_line`). A placeholder path names a family
/// of paths, so it is left out (#933): one followed by `<` or `{`, one with `{`,
/// `}` or `*` inside, or one that ends in a glob (`/*`). A trailing `*` after a
/// name is emphasis, so `**~/x.md**` is still checked.
pub fn home_paths(text: &str) -> Vec<(String, bool)> {
    let chars: Vec<char> = text.chars().collect();
    let stop = |c: char| crate::redaction::py_space(c) || "`\"'<>),;".contains(c);
    let mut out = Vec::new();
    let mut i = 0;
    while i + 1 < chars.len() {
        if chars[i] == '~' && chars[i + 1] == '/' {
            let mut end = i + 2;
            while end < chars.len() && !stop(chars[end]) {
                end += 1;
            }
            if end > i + 2 {
                let raw: String = chars[i..end].iter().collect();
                let base = raw.trim_end_matches(['.', ':', '*', '_']);
                let tail = &raw[base.len()..];
                let placeholder = matches!(chars.get(end).copied(), Some('<' | '{'))
                    || base.contains(['{', '}', '*'])
                    || (tail.contains('*') && base.ends_with('/'));
                if !placeholder {
                    let from = chars[..i]
                        .iter()
                        .rposition(|&c| c == '\n')
                        .map_or(0, |n| n + 1);
                    let to = chars[end..]
                        .iter()
                        .position(|&c| c == '\n')
                        .map_or(chars.len(), |n| end + n);
                    let line: String = chars[from..to].iter().collect();
                    out.push((base.to_owned(), fallback_line(&line)));
                }
                i = end;
                continue;
            }
        }
        i += 1;
    }
    out
}

/// The `~/` paths in `text` that do not exist, split into required and
/// optional (named on a fallback line).
fn missing_paths(text: &str, home: &Path) -> (Vec<String>, Vec<String>) {
    let mut required = Vec::new();
    let mut optional = Vec::new();
    for (raw, fallback) in home_paths(text) {
        if !crate::expand_user(Path::new(&raw), home).exists() {
            if fallback {
                optional.push(raw);
            } else {
                required.push(raw);
            }
        }
    }
    (required, optional)
}

/// One diagnostic per distinct missing step. Only the count belongs in
/// the public plan. A malformed file must never supply diagnostic text.
pub fn unplanned_steps(declared: &[Value], agentfiles: &[PathBuf]) -> BTreeSet<String> {
    let planned = declared
        .iter()
        .filter_map(|step| value::get(step, "step").and_then(Value::as_str))
        .collect::<BTreeSet<_>>();
    let mut lost = BTreeSet::new();
    let mut report = |name: &str| {
        lost.insert(format!("unplanned Agentfile step: {name}"));
    };
    for path in agentfiles {
        let data = match crate::workflow::agentfile(path) {
            Ok(Some(data)) => data,
            Ok(None) => continue,
            Err(_) => {
                report("unreadable Agentfile");
                continue;
            }
        };
        let Some(steps) = data.get("workSteps") else {
            continue;
        };
        let Some(steps) = steps.as_array() else {
            report("invalid workSteps");
            continue;
        };
        for entry in steps {
            let raw = entry.get("step").unwrap_or(entry).as_str();
            match raw.and_then(|name| crate::plugins::step_name(name).ok()) {
                Some(name) if !planned.contains(name.as_str()) => report(&name),
                None => report("invalid step name"),
                _ => {}
            }
        }
    }
    lost
}

/// Read-only command and plan completeness check over the current files.
pub fn workflow_check(
    declared: &[Value],
    repo: &Path,
    agentfiles: &[PathBuf],
    report: &Value,
    required: &BTreeSet<String>,
) -> Result<Vec<Value>> {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"));
    workflow_check_at(declared, repo, agentfiles, report, required, &home)
}

fn workflow_check_at(
    declared: &[Value],
    repo: &Path,
    agentfiles: &[PathBuf],
    report: &Value,
    required: &BTreeSet<String>,
    home: &Path,
) -> Result<Vec<Value>> {
    let command = crate::workflow::work_command(repo)?;
    let (ready, want, installed) = match command {
        Some((source, text)) => (
            required.is_empty() || command_report_ready(report, &source, required),
            text,
            reported_bodies(report, &source, required),
        ),
        None => (false, String::new(), Vec::new()),
    };
    let mut missing = Vec::new();
    let mut optional = Vec::new();
    for text in std::iter::once(&want).chain(installed.iter()) {
        let (required, soft) = missing_paths(text, home);
        missing.extend(required);
        optional.extend(soft);
    }
    let lost = unplanned_steps(declared, agentfiles).len();
    let unresolved = declared
        .iter()
        .filter(|step| {
            value::get(step, "path")
                .and_then(Value::as_str)
                .is_none_or(|path| !Path::new(path).is_file())
        })
        .count();
    let unique_missing = missing.into_iter().collect::<BTreeSet<_>>().len();
    let unique_optional = optional.into_iter().collect::<BTreeSet<_>>().len();
    let optional_note = if unique_optional == 0 {
        String::new()
    } else {
        format!(", {unique_optional} optional path(s) not found")
    };
    Ok(vec![
        json!({"check": "installed-command", "ok": ready, "value": if ready { "ready" } else { "missing, stale or readiness unavailable" }, "safe": "preserve and adopt edited /work copies into the source, then run agentbrew sync; never remove an unknown owner edit"}),
        json!({"check": "command-paths", "ok": unique_missing == 0, "value": format!("{unique_missing} missing path(s){optional_note}"), "safe": "repair the missing ~/ paths in the installed /work source, then agentbrew sync"}),
        json!({"check": "plan-steps", "ok": lost == 0, "value": format!("{lost} missing legacy step(s)"), "safe": "move Agentfile workSteps into the plugin manifest work_steps, then careerbrew plugin refresh"}),
        json!({"check": "step-files", "ok": unresolved == 0, "value": format!("{unresolved} unresolved step(s)"), "safe": "repair each source_error in careerbrew day run --json; restore its declared file in its owning source"}),
    ])
}

/// Build a content-free preflight fact map. Credential comparison stays in
/// `check_rows`; this helper never prints either credential value.
pub fn facts(entries: &BTreeMap<String, Value>) -> Value {
    let mut servers = Map::new();
    for (name, server) in entries {
        let vars = vars_in(server)
            .into_iter()
            .map(|name| (name, Value::Null))
            .collect::<Map<String, Value>>();
        servers.insert(name.clone(), json!({"vars": vars}));
    }
    json!({"servers": servers})
}

#[cfg(test)]
mod tests {
    use super::{fallback_line, missing_paths};
    use std::path::Path;

    #[test]
    fn command_paths_in_the_default_work_source() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path();
        let commands = repo.join("commands");
        std::fs::create_dir(&commands).unwrap();
        std::fs::write(repo.join("there.md"), "x").unwrap();
        let check = |text: &str, ok: bool, value: &str| {
            std::fs::write(commands.join("work.md"), format!("{text}\n")).unwrap();
            let rows = super::workflow_check_at(
                &[],
                repo,
                &[],
                &serde_json::json!({"version": 1, "commands": []}),
                &Default::default(),
                repo,
            )
            .unwrap();
            let row = rows.iter().find(|r| r["check"] == "command-paths").unwrap();
            assert_eq!(row["ok"], ok, "{text}");
            assert_eq!(row["value"], value, "{text}");
        };
        for text in [
            "Write `~/.cache/<plugin>/fixes-<day>.json` first.",
            "Read ~/.cache/{plugin}/fixes.json first.",
            "Read ~/.cache/plugin-*/fixes.json first.",
            "Read ~/.cache/<plugin>/ first.",
            "Read everything in ~/.cache/plugin/* first.",
            "Follow **~/there.md** now.",
        ] {
            check(text, true, "0 missing path(s)");
        }
        for text in [
            "When no such skill is installed, read ~/.never-installed/skill.md instead.",
            "Fallback: read `~/.never-installed/skill.md`.",
            "Optional: also read ~/.never-installed/skill.md.",
        ] {
            check(
                text,
                true,
                "0 missing path(s), 1 optional path(s) not found",
            );
        }
        for text in [
            "Follow ~/missing-work-checkout/file.md",
            "See <~/missing-work-checkout/file.md>",
            "Optional extras are listed below.\nFollow ~/missing-work-checkout/file.md",
            "Follow **~/missing-work-checkout/file.md** now.",
            "Follow __~/missing-work-checkout/file.md__ now.",
            "Follow *~/missing-work-checkout/file.md*.",
        ] {
            check(text, false, "1 missing path(s)");
        }
    }

    #[test]
    fn agentfile_under_a_linked_parent_must_stay_in_its_folder() {
        use serde_json::json;
        use std::{fs, os::unix::fs::symlink};

        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("repo");
        let real = tmp.path().join("real/.config/agentbrew");
        let home = tmp.path().join("home");
        fs::create_dir(&repo).unwrap();
        fs::write(repo.join("Agentfile.yaml"), "commands: []").unwrap();
        fs::create_dir_all(&real).unwrap();
        symlink(tmp.path().join("real"), &home).unwrap();
        let path = home.join(".config/agentbrew/Agentfile.yaml");
        let check = |expected: &[&str]| {
            let declared = [json!({"step":"/careerbrew", "path":null})];
            let details = super::unplanned_steps(&declared, std::slice::from_ref(&path));
            assert_eq!(
                details.iter().map(String::as_str).collect::<Vec<_>>(),
                expected
            );
            let rows = super::workflow_check(
                &declared,
                &repo,
                std::slice::from_ref(&path),
                &json!({"version":1,"commands":[]}),
                &Default::default(),
            )
            .unwrap();
            let row = rows
                .iter()
                .find(|row| row["check"] == "plan-steps")
                .unwrap();
            assert_eq!(row["ok"], expected.is_empty());
            let count = expected.len();
            assert_eq!(row["value"], format!("{count} missing legacy step(s)"));
        };
        check(&[]);
        for (body, issue) in [
            ("workSteps: {}", "invalid workSteps"),
            ("workSteps: ['bad name']", "invalid step name"),
            ("workSteps: [", "unreadable Agentfile"),
        ] {
            fs::write(&path, body).unwrap();
            check(&[&format!("unplanned Agentfile step: {issue}")]);
        }
        fs::write(&path, "workSteps: [/careerbrew, /lost]").unwrap();
        check(&["unplanned Agentfile step: /lost"]);
        fs::remove_file(&path).unwrap();
        let outside = tmp.path().join("outside.yaml");
        fs::write(&outside, "workSteps: [/careerbrew]").unwrap();
        symlink(&outside, &path).unwrap();
        check(&["unplanned Agentfile step: unreadable Agentfile"]);
        fs::remove_file(&outside).unwrap();
        check(&["unplanned Agentfile step: unreadable Agentfile"]);
        fs::remove_file(&path).unwrap();
        fs::write(real.join("local.yaml"), "workSteps: [/lost, {step: lost}]").unwrap();
        symlink("local.yaml", &path).unwrap();
        check(&["unplanned Agentfile step: /lost"]);
        fs::remove_file(real.join("local.yaml")).unwrap();
        check(&[]);
    }

    #[test]
    fn placeholder_paths_are_not_missing() {
        let home = Path::new("/nonexistent-home-933");
        for line in [
            "Write ~/.cache/<plugin>/fixes-<day>.json first.",
            "Read ~/.cache/{plugin}/fixes.json first.",
            "Read ~/.cache/plugin-*/fixes.json first.",
            "Read everything in ~/.cache/plugin/* first.",
        ] {
            assert_eq!(missing_paths(line, home), (vec![], vec![]), "{line}");
        }
    }

    #[test]
    fn emphasis_around_a_path_does_not_hide_a_missing_path() {
        let home = Path::new("/nonexistent-home-933");
        for line in [
            "Follow **~/missing/file.md** now.",
            "Follow __~/missing/file.md__ now.",
            "Follow *~/missing/file.md*.",
            "See <~/missing/file.md>",
        ] {
            let (required, optional) = missing_paths(line, home);
            assert_eq!(required, vec!["~/missing/file.md".to_owned()], "{line}");
            assert!(optional.is_empty(), "{line}");
        }
    }

    #[test]
    fn fallback_paths_only_warn() {
        let home = Path::new("/nonexistent-home-933");
        let (required, optional) = missing_paths(
            "When no such skill is installed, read ~/.old/skill.md",
            home,
        );
        assert!(required.is_empty());
        assert_eq!(optional, vec!["~/.old/skill.md".to_owned()]);
    }

    #[test]
    fn a_plain_missing_path_blocks_and_a_fallback_word_elsewhere_does_not_excuse_it() {
        let home = Path::new("/nonexistent-home-933");
        let (required, optional) =
            missing_paths("Optional extras follow.\nFollow ~/missing/file.md\n", home);
        assert_eq!(required, vec!["~/missing/file.md".to_owned()]);
        assert!(optional.is_empty());
        assert!(fallback_line("Fallback: read it"));
        assert!(!fallback_line("Follow the plan"));
    }
}
