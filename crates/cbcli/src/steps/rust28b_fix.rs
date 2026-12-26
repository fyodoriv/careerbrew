//! `day start --fix [--yes] [--json]` (`mcp_check.fix_github_headers` and
//! `cmd_day_start`), owned by step rust28b. The repair keeps credentials
//! out of the configuration and asks the GitHub CLI only at connection time.
use crate::args::Parsed;
use crate::steps::{said, Ctx, Said};
use crate::Outcome;
use serde_json::Value;
use std::io::{Read, Write};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use wait_timeout::ChildExt;

const MALFORMED: &str =
    "Claude connector settings are unavailable or malformed; no repair was completed";
const NO_YES: &str =
    "--fix changes Claude connector settings; use --yes only after the owner approves this repair";
const VERIFICATION: &str = "configuration only; live authentication is not checked";
const NEXT: &str =
    "no automatic change; rerun careerbrew day start and keep any remaining recovery question";

fn fail(msg: &str) -> Outcome {
    Outcome {
        stdout: format!("error: {msg} (breaks US-102)\n"),
        stderr: String::new(),
        code: 2,
        emit_event: true,
    }
}

/// `mcp_check.config_path`: `CAREERBREW_CLAUDE_CONFIG` or `~/.claude.json`,
/// with `expanduser`. A `~user` form refuses.
fn config_path() -> Option<PathBuf> {
    let home = std::env::var("HOME").ok().filter(|h| !h.is_empty());
    let raw = std::env::var("CAREERBREW_CLAUDE_CONFIG").unwrap_or_default();
    if raw.is_empty() {
        return Some(PathBuf::from(home?).join(".claude.json"));
    }
    if raw == "~" {
        return home.map(PathBuf::from);
    }
    if let Some(rest) = raw.strip_prefix("~/") {
        return Some(PathBuf::from(home?).join(rest));
    }
    if raw.starts_with('~') {
        return None;
    }
    Some(PathBuf::from(raw))
}

/// `_launchctl("GITHUB_TOKEN")`: the stripped value, or None when the probe
/// fails or runs past 5 seconds.
fn launchctl_github_token() -> Option<String> {
    probe_launchctl(Path::new("launchctl"))
}

fn probe_launchctl(program: &Path) -> Option<String> {
    let mut child = Command::new(program)
        .args(["getenv", "GITHUB_TOKEN"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut pipe = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = pipe.read_to_end(&mut bytes);
        bytes
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(5));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    let bytes = reader.join().unwrap_or_default();
    let status = status?;
    if !status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&bytes).trim().to_owned())
}

/// `servers(strict=True)`'s first refusal, in file order; Ok holds the
/// enabled entries. serde_json's map is sorted, so when two entries refuse
/// with different messages the order is unknown and this refuses (None).
fn strict_entries(data: &Value) -> Option<Result<Vec<(String, Value)>, &'static str>> {
    let Value::Object(top) = data else {
        return Some(Err("MCP config is not an object"));
    };
    let found = match top.get("mcpServers") {
        None | Some(Value::Null) => return Some(Ok(Vec::new())),
        Some(Value::Object(map)) => map,
        Some(_) => return Some(Err("MCP server map is not an object")),
    };
    let mut errors: Vec<&'static str> = Vec::new();
    let mut out = Vec::new();
    for (name, entry) in found {
        let Value::Object(fields) = entry else {
            errors.push("MCP server entry is not an object");
            continue;
        };
        if fields.get("enabled") == Some(&Value::Bool(false)) {
            continue;
        }
        if let Some(flag) = fields.get("enabled") {
            if !flag.is_boolean() {
                errors.push("MCP enabled flag is not a boolean");
                continue;
            }
        }
        let mut bad = false;
        for field in ["headers", "http_headers", "env_http_headers"] {
            match fields.get(field) {
                None | Some(Value::Null) => {}
                Some(Value::Object(map)) if map.values().all(Value::is_string) => {}
                Some(_) => bad = true,
            }
        }
        if bad {
            errors.push("MCP header map must contain string keys and values");
            continue;
        }
        out.push((name.clone(), entry.clone()));
    }
    match errors.first() {
        None => Some(Ok(out)),
        Some(first) if errors.iter().all(|e| e == first) => Some(Err(*first)),
        Some(_) => None,
    }
}

/// The one Authorization entry the repair may replace.
fn github_header(server: &Value) -> Option<&str> {
    let url = careerbrew_sources::http::parse_url(server.get("url")?.as_str()?).ok()?;
    if url.scheme != "https"
        || url.port != 443
        || !matches!(
            url.host.as_str(),
            "github.com" | "api.github.com" | "api.githubcopilot.com"
        )
        || !matches!(
            server.get("type").map(Value::as_str),
            None | Some(Some("http" | "sse"))
        )
        || server.get("headersHelper").is_some()
    {
        return None;
    }
    let mut headers = server
        .get("headers")?
        .as_object()?
        .iter()
        .filter(|(name, _)| name.eq_ignore_ascii_case("authorization"));
    let (name, value) = headers.next()?;
    if headers.next().is_some() {
        return None;
    }
    let value = value.as_str()?;
    let split = value.find(char::is_whitespace)?;
    (value[..split].eq_ignore_ascii_case("Bearer")
        && value[split..].trim_start_matches(char::is_whitespace) == "${GITHUB_TOKEN}")
        .then_some(name)
}

fn registry() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from)?;
    Some(home.join(".config/agentbrew/state.yaml"))
}

fn ownership(name: &str) -> Result<(), &'static str> {
    const INVALID: &str =
        "connector source ownership is unreadable; repair the agentbrew source registry and retry";
    let path = registry().ok_or(INVALID)?;
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound && !path.is_symlink() => {
            return Ok(())
        }
        Err(_) => return Err(INVALID),
    };
    let state = careerbrew_vault::json_yaml::yaml_read(&text).map_err(|_| INVALID)?;
    let state = careerbrew_setup::value::from_canon(&state);
    let state = state.as_object().ok_or(INVALID)?;
    let Some(servers) = state.get("mcpServers") else {
        return Ok(());
    };
    let mut owned = false;
    for item in servers.as_array().ok_or(INVALID)? {
        owned |= item.get("name").and_then(Value::as_str).ok_or(INVALID)? == name;
    }
    if owned {
        return Err("agentbrew owns this connector: change its registered source, then run agentbrew sync; do not edit the generated Claude settings");
    }
    Ok(())
}

fn quote(path: &Path) -> Option<String> {
    Some(format!("'{}'", path.to_str()?.replace('\'', "'\"'\"'")))
}

/// Emit the one header that the desktop client asked for. Failure emits no
/// token, and neither stdout nor stderr from GitHub CLI is copied directly.
pub fn github_headers(program: &Path) -> Option<String> {
    if !program.is_absolute() || program.file_name()?.to_str()? != "gh" {
        return None;
    }
    let limit = Duration::from_secs(8);
    let start = Instant::now();
    let mut child = Command::new(program)
        .args(["auth", "token", "--hostname", "github.com"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut pipe = child.stdout.take()?.take(4097);
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        if pipe.read_to_end(&mut bytes).is_ok() {
            let _ = send.send(bytes);
        }
    });
    let status = match child.wait_timeout(limit) {
        Ok(Some(status)) => status,
        _ => {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
    };
    let bytes = receive
        .recv_timeout(limit.saturating_sub(start.elapsed()))
        .ok()?;
    if !status.success() || bytes.len() > 4096 {
        return None;
    }
    let token = std::str::from_utf8(&bytes).ok()?.trim();
    if token.is_empty() || token.chars().any(|c| c.is_whitespace() || c < ' ') {
        return None;
    }
    let mut answer = String::from("{\"Authorization\": ");
    crate::render::py_string(&format!("Bearer {token}"), &mut answer);
    answer.push_str("}\n");
    Some(answer)
}

/// `day start --fix`, with or without `--yes` and `--json`.
pub fn fix(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let terms = ctx.say_terms()?;
    let out = repair(args)?;
    if out.code == 0 && args.flag("json") {
        return Some(out);
    }
    let how = if out.code == 0 {
        Said::Lines
    } else {
        Said::One
    };
    said(out, &terms, how)
}

fn repair(args: &Parsed) -> Option<Outcome> {
    if !args.flag("yes") {
        return Some(fail(NO_YES));
    }
    // Python reads a registry with a second byte-order mark.
    let saved = registry().and_then(|path| std::fs::read_to_string(path).ok());
    if saved.is_some_and(|text| careerbrew_vault::json_yaml::stray_mark(&text)) {
        return None;
    }
    let requested = config_path()?;
    let toml = requested.extension().and_then(|e| e.to_str()) == Some("toml");
    // This repairs Claude JSON only. A file named TOML that parses as JSON
    // can reach Python's second parser and produce a different error.
    if toml
        && std::fs::read(&requested)
            .is_ok_and(|bytes| serde_json::from_slice::<Value>(&bytes).is_ok())
    {
        return None;
    }
    let Ok(target) = std::fs::canonicalize(&requested) else {
        return Some(fail(MALFORMED));
    };
    let name = target.file_name()?.to_str()?.to_owned();
    let lock_path = target.with_file_name(format!(".{name}.careerbrew-mcp.lock"));
    let Ok(lock) = std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(&lock_path)
    else {
        return Some(fail(MALFORMED));
    };
    if lock.lock().is_err() {
        return Some(fail(MALFORMED));
    }
    match std::fs::canonicalize(&requested) {
        Ok(again) if again == target => {}
        Ok(_) => {
            return Some(fail(
                "connector settings changed during repair; retry after the other writer finishes",
            ))
        }
        Err(_) => return Some(fail(MALFORMED)),
    }
    let Ok(original) = std::fs::read(&target) else {
        return Some(fail(MALFORMED));
    };
    let Ok(before) = std::fs::metadata(&target) else {
        return Some(fail(MALFORMED));
    };
    // Python's `json.loads` reads NaN and Infinity; those files go to Python.
    let Ok(text) = std::str::from_utf8(&original) else {
        return Some(fail(MALFORMED));
    };
    if toml || text.starts_with('\u{feff}') {
        return Some(fail(MALFORMED));
    }
    let mut data: Value = match serde_json::from_str(text) {
        Ok(data) => data,
        // Python also reads NaN and Infinity: such a file may be valid there.
        Err(_) if text.contains("NaN") || text.contains("Infinity") => return None,
        Err(_) => return Some(fail(MALFORMED)),
    };
    let entries = match strict_entries(&data)? {
        Ok(entries) => entries,
        Err(msg) => return Some(fail(msg)),
    };
    let mut asked: Option<Option<String>> = None;
    let mut repaired = Vec::new();
    for (name, server) in &entries {
        let Some(header) = github_header(server) else {
            continue;
        };
        let token = asked.get_or_insert_with(launchctl_github_token);
        if token.as_deref() != Some("") {
            continue;
        }
        if let Err(message) = ownership(name) {
            return Some(fail(message));
        }
        let Some(gh) = super::start::which("gh").and_then(|p| std::path::absolute(p).ok()) else {
            return Some(fail(
                "install the GitHub CLI and sign in before approving a connector repair",
            ));
        };
        // The real file: a launcher link may be gone when the client asks.
        let binary = std::env::current_exe().and_then(|path| path.canonicalize());
        let Some(binary) = binary.ok().and_then(|path| quote(&path)) else {
            return Some(fail(MALFORMED));
        };
        let Some(gh) = quote(&gh) else {
            return Some(fail(MALFORMED));
        };
        let entry = &mut data["mcpServers"][name];
        let Some(headers) = entry["headers"].as_object_mut() else {
            return Some(fail(MALFORMED));
        };
        headers.remove(header);
        entry["headersHelper"] = Value::String(format!("{binary} __mcp-github-headers {gh}"));
        repaired.push(name.as_str());
    }
    let changed = repaired.len();
    if changed != 0 {
        let stage = || -> std::io::Result<tempfile::NamedTempFile> {
            let parent = target.parent().ok_or(std::io::ErrorKind::InvalidInput)?;
            let mut file = tempfile::Builder::new()
                .prefix(".careerbrew-mcp-")
                .suffix(".tmp")
                .tempfile_in(parent)?;
            serde_json::to_writer_pretty(&mut file, &data)?;
            file.write_all(b"\n")?;
            file.as_file().set_permissions(before.permissions())?;
            file.as_file().sync_all()?;
            Ok(file)
        };
        let Ok(file) = stage() else {
            return Some(fail(MALFORMED));
        };
        for name in repaired {
            if let Err(message) = ownership(name) {
                return Some(fail(message));
            }
        }
        // Reading the registry can take time. Check for owner edits after that read.
        let Ok(latest) = std::fs::metadata(&target) else {
            return Some(fail(MALFORMED));
        };
        let unchanged = std::fs::canonicalize(&requested).is_ok_and(|path| path == target)
            && std::fs::read(&target).is_ok_and(|bytes| bytes == original)
            && (
                latest.ino(),
                latest.mode(),
                latest.mtime(),
                latest.mtime_nsec(),
            ) == (
                before.ino(),
                before.mode(),
                before.mtime(),
                before.mtime_nsec(),
            );
        if !unchanged {
            return Some(fail(
                "connector settings changed during repair; retry after the other writer finishes",
            ));
        }
        if file.persist(&target).is_err() {
            return Some(fail(MALFORMED));
        }
    }
    drop(lock);
    let (status, next) = if changed == 0 {
        ("unchanged", NEXT)
    } else {
        ("configured", "reconnect the GitHub connector with the host's supported tool, then run careerbrew day start")
    };
    let stdout = if args.flag("json") {
        let mut out =
            format!("{{\"changed\": {changed}, \"status\": \"{status}\", \"verification\": ");
        crate::render::py_string(VERIFICATION, &mut out);
        out.push_str(", \"next\": ");
        crate::render::py_string(next, &mut out);
        out.push_str("}\n");
        out
    } else {
        format!("GitHub connector repair: {changed} configured; {VERIFICATION}.\n{next}\n")
    };
    Some(Outcome {
        stdout,
        stderr: String::new(),
        code: 0,
        emit_event: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn only_a_successful_probe_reports_a_value() {
        let dir = tempfile::tempdir().unwrap();
        for (name, script, expected) in [
            ("empty", "exit 0", Some("")),
            (
                "present",
                "echo synthetic-present",
                Some("synthetic-present"),
            ),
            ("failed", "echo synthetic-present; exit 7", None),
        ] {
            let program = dir.path().join(name);
            std::fs::write(&program, format!("#!/bin/sh\n{script}\n")).unwrap();
            std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
            assert_eq!(probe_launchctl(&program).as_deref(), expected, "{name}");
        }
    }
}
