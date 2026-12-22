//! `day start --fix [--yes] [--json]` (`mcp_check.fix_github_headers` and
//! `cmd_day_start`), owned by step rust28b: the GitHub connector repair.
//! It serves every run that changes nothing: the missing `--yes` refusal,
//! an unreadable or malformed Claude config, a config the strict reader
//! refuses, and a config with no GitHub connector whose launchd
//! `GITHUB_TOKEN` is empty. A run that would write the repair (its header
//! helper names Python's own interpreter) refuses, and so does a file whose
//! JSON only Python reads (NaN, a TOML path).
use crate::args::Parsed;
use crate::steps::{said, Ctx, Said};
use crate::Outcome;
use serde_json::Value;
use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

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
    let mut child = Command::new("launchctl")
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

/// A wide superset of `_github_auth_header`: a URL that names github and a
/// non-empty header map. Python asks launchd only for a real GitHub header,
/// and that probe changes nothing, so asking for more servers is safe.
fn maybe_github(server: &Value) -> bool {
    let url = server
        .get("url")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_ascii_lowercase();
    let headers = matches!(server.get("headers"), Some(Value::Object(m)) if !m.is_empty());
    url.contains("github") && headers
}

/// `day start --fix`, with or without `--yes` and `--json`.
pub fn fix(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    if ctx.plugins_present() {
        return None;
    }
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
    let requested = config_path()?;
    if requested.extension().and_then(|e| e.to_str()) == Some("toml") {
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
    if std::fs::metadata(&target).is_err() {
        return Some(fail(MALFORMED));
    }
    // Python's `json.loads` reads NaN and Infinity; those files go to Python.
    let Ok(text) = std::str::from_utf8(&original) else {
        return Some(fail(MALFORMED));
    };
    if text.starts_with('\u{feff}') {
        return Some(fail(MALFORMED));
    }
    let data: Value = match serde_json::from_str(text) {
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
    for (_, server) in &entries {
        if !maybe_github(server) {
            continue;
        }
        let token = asked.get_or_insert_with(launchctl_github_token);
        if token.as_deref() == Some("") {
            return None; // a repair may follow: Python writes it
        }
    }
    drop(lock);
    let stdout = if args.flag("json") {
        let mut out =
            String::from("{\"changed\": 0, \"status\": \"unchanged\", \"verification\": ");
        crate::render::py_string(VERIFICATION, &mut out);
        out.push_str(", \"next\": ");
        crate::render::py_string(NEXT, &mut out);
        out.push_str("}\n");
        out
    } else {
        format!("GitHub connector repair: 0 configured; {VERIFICATION}.\n{NEXT}\n")
    };
    Some(Outcome {
        stdout,
        stderr: String::new(),
        code: 0,
        emit_event: true,
    })
}
