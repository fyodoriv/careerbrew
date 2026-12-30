//! `web-component --all`: the native half of the rust-25 differential.
//!
//! It seeds the synthetic data root from `tests/fixtures/web/rust25-cases.json`
//! when the Python oracle has not already done so, starts the native server on
//! a free OS port with no Python handler behind it, sends every native-owned
//! case and prints one normalized JSON line per case. `tests/oracles/rust25.py
//! --all` prints the same lines for the Python server. Each line also holds
//! the content-free event rows the case wrote (`events_since`), so a native
//! view that drops or changes a logged event differs from Python too.

use crate::server::{self, State};
use careerbrew_vault::canon::Canon;
use careerbrew_vault::json_yaml::json_read;
use careerbrew_vault::transfer::Context;
use serde_json::{json, Map, Value};
use std::io::{Read, Write};
use std::net::{Shutdown, TcpStream};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

pub const FIXTURE: &str = include_str!("../../../tests/fixtures/web/rust25-cases.json");
pub const SEEDED: &str = ".rust25-seeded";
pub const DIST: &str = ".rust25-dist";
pub const BROWSER: &str = ".rust25-browser";

fn fixture() -> Result<Value, String> {
    serde_json::from_str(FIXTURE).map_err(|_| "the rust-25 case fixture is not JSON".into())
}

fn canon(value: &Value) -> Result<Canon, String> {
    json_read(&value.to_string()).map_err(|_| "a fixture value is not storable".into())
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or("")
}

/// Write the fixture's seed files: sealed ones through the store, plain ones as is.
pub fn seed(ctx: &Context) -> Result<(), String> {
    let root = &ctx.root;
    if root.join(SEEDED).exists() {
        return Ok(());
    }
    let fx = fixture()?;
    let store = ctx.store();
    let token = &fx["seed"]["token"];
    let path = crate::token::web_token_path(root);
    std::fs::create_dir_all(path.parent().unwrap()).map_err(|_| "cannot make day/")?;
    store
        .write_json(&path, &canon(token)?)
        .map_err(|_| "cannot write the token record")?;
    for file in fx["seed"]["files"].as_array().into_iter().flatten() {
        let target = root.join(text(file, "path"));
        std::fs::create_dir_all(target.parent().unwrap()).map_err(|_| "cannot make a seed dir")?;
        if file["sealed"] == true {
            store
                .write_text(&target, text(file, "text"))
                .map_err(|_| "cannot write a sealed seed file")?;
        } else {
            std::fs::write(&target, text(file, "text")).map_err(|_| "cannot write a seed file")?;
        }
    }
    for file in fx["seed"]["dist"].as_array().into_iter().flatten() {
        let target = root.join(DIST).join(text(file, "path"));
        std::fs::create_dir_all(target.parent().unwrap()).map_err(|_| "cannot make dist")?;
        std::fs::write(&target, text(file, "text")).map_err(|_| "cannot write dist")?;
    }
    let browser = root.join(BROWSER);
    std::fs::write(
        &browser,
        "#!/bin/sh\nprintf '%s\\n' \"$1\" >> \"$0.log\"\nexit 0\n",
    )
    .map_err(|_| "cannot write the browser stub")?;
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&browser, std::fs::Permissions::from_mode(0o755))
        .map_err(|_| "cannot mark the browser stub")?;
    std::fs::write(root.join(SEEDED), "").map_err(|_| "cannot mark the seed")?;
    Ok(())
}

/// Where a seeded work file waits while a case overwrites it. Moving it back keeps
/// the inode and mtime the change version hashes.
fn held(root: &Path, path: &str) -> std::path::PathBuf {
    root.join(format!("held-{}", path.replace('/', "-")))
}

fn apply_setup(ctx: &Context, setup: &Value) -> Result<(), String> {
    let store = ctx.store();
    if let Some(settings) = setup.get("settings") {
        careerbrew_vault::settings::write_settings(&store, &canon(settings)?)
            .map_err(|_| "cannot write settings")?;
    }
    if let Some(role) = setup.get("role") {
        store
            .write_yaml(
                &ctx.root.join("machine.yaml"),
                &canon(&json!({"role": role}))?,
            )
            .map_err(|_| "cannot write the machine record")?;
    }
    for file in setup["files"].as_array().into_iter().flatten() {
        let target = ctx.root.join(text(file, "path"));
        std::fs::create_dir_all(target.parent().unwrap()).map_err(|_| "cannot make a setup dir")?;
        if text(file, "path").starts_with("work/") && target.exists() {
            std::fs::rename(&target, held(&ctx.root, text(file, "path")))
                .map_err(|_| "cannot hold a seed file")?;
        }
        if file["sealed"] == true {
            store
                .write_text(&target, text(file, "text"))
                .map_err(|_| "cannot write a sealed setup file")?;
        } else {
            std::fs::write(&target, text(file, "text")).map_err(|_| "cannot write a setup file")?;
        }
    }
    Ok(())
}

fn clear_setup(root: &Path, setup: &Value) {
    for file in setup["files"].as_array().into_iter().flatten() {
        let path = text(file, "path");
        let _ = std::fs::remove_file(root.join(path));
        let _ = std::fs::rename(held(root, path), root.join(path));
    }
    if setup.get("settings").is_some() {
        let _ = std::fs::remove_file(root.join("settings.yaml"));
    }
    if setup.get("role").is_some() {
        let _ = std::fs::remove_file(root.join("machine.yaml"));
    }
}

/// The files a data-changing case names in `after`, read through the store
/// (null when absent) and then removed, so the next case and the other side
/// start from the same data root. None when the case names no files.
pub fn take_after(ctx: &Context, case: &Value) -> Option<Value> {
    let paths = case.get("after")?.as_array()?;
    let store = ctx.store();
    let mut files = Map::new();
    for rel in paths.iter().filter_map(Value::as_str) {
        let path = ctx.root.join(rel);
        let text = store.read_text(&path, None, true).ok().flatten();
        let _ = std::fs::remove_file(&path);
        files.insert(rel.to_owned(), text.map_or(Value::Null, Value::String));
    }
    Some(Value::Object(files))
}

/// The raw request bytes of one case for a server on `port`.
pub fn request_bytes(case: &Value, port: u16, token: &str) -> Vec<u8> {
    let fill = |s: &str| {
        s.replace("{port}", &port.to_string())
            .replace("{token}", token)
    };
    // `body_hex`: raw body bytes (not UTF-8); otherwise the `body` text.
    let body = case
        .get("body_hex")
        .and_then(Value::as_str)
        .map_or_else(|| text(case, "body").as_bytes().to_vec(), unhex);
    // `request_line`: a raw request line (latin-1), otherwise `method path HTTP/1.0`.
    let mut head = match case.get("request_line").and_then(Value::as_str) {
        Some(line) => format!("{line}\r\n"),
        None => format!(
            "{} {} HTTP/1.0\r\n",
            text(case, "method"),
            text(case, "path")
        ),
    };
    // `raw_headers`: raw header lines (latin-1, line ends included) sent
    // first, so a case can send a folded or malformed header.
    head.push_str(&fill(text(case, "raw_headers")));
    let mut has_length = false;
    for pair in case["headers"].as_array().into_iter().flatten() {
        let name = pair[0].as_str().unwrap_or("");
        has_length |= name.eq_ignore_ascii_case("content-length");
        head.push_str(&format!(
            "{name}: {}\r\n",
            fill(pair[1].as_str().unwrap_or(""))
        ));
    }
    if !body.is_empty() && !has_length {
        head.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    head.push_str("\r\n");
    let mut bytes = head
        .chars()
        .map(|c| u8::try_from(u32::from(c)).unwrap_or(b'?'))
        .collect::<Vec<_>>();
    bytes.extend_from_slice(&body);
    bytes
}

fn unhex(text: &str) -> Vec<u8> {
    (0..text.len() / 2)
        .filter_map(|i| u8::from_str_radix(&text[2 * i..2 * i + 2], 16).ok())
        .collect()
}

/// The sign-in cookie and its proof are digests of the token and the port
/// (#3064), and the port of a test server is random. Keep the text around a
/// digest of 64 hex characters. `web_sign_in.rs` proves the values.
fn without_port_digest(value: &str, before: &str) -> String {
    let digest = value.strip_prefix(before).and_then(|rest| rest.get(..64));
    match digest {
        Some(hex) if hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) => {
            value.replacen(hex, "<digest>", 1)
        }
        _ => value.to_owned(),
    }
}

/// One normalized line for a raw HTTP answer: status, reason, every header but
/// Server and Date in order, and the body (parsed JSON, or text). An answer
/// with no status line (HTTP/0.9, or none at all) is all body text.
pub fn normalize(id: &str, raw: &[u8], port: u16) -> Value {
    if !raw.starts_with(b"HTTP/") {
        let body = json!({"text": String::from_utf8_lossy(raw)});
        return json!({"case": id, "status": 0, "reason": "", "headers": [], "body": body});
    }
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .unwrap_or(raw.len());
    let head = String::from_utf8_lossy(&raw[..split]).into_owned();
    let body = raw.get(split + 4..).unwrap_or(&[]);
    let mut lines = head.split("\r\n");
    let status_line = lines.next().unwrap_or("");
    let mut parts = status_line.splitn(3, ' ');
    let _version = parts.next();
    let status = parts
        .next()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);
    let reason = parts.next().unwrap_or("").to_owned();
    let mut headers = Vec::new();
    let mut ctype = String::new();
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let name = name.trim().to_ascii_lowercase();
        let value = value
            .trim()
            .replace(&format!("careerbrew-{port}="), "careerbrew-<port>=")
            .replace(
                &format!("careerbrew-{port}-scoped="),
                "careerbrew-<port>-scoped=",
            );
        if name == "server" || name == "date" {
            continue;
        }
        let value = match name.as_str() {
            "set-cookie" => without_port_digest(&value, "careerbrew-<port>-scoped="),
            "x-careerbrew-proof" => without_port_digest(&value, ""),
            _ => value,
        };
        if name == "content-type" {
            ctype.clone_from(&value);
        }
        headers.push(json!([name, value]));
    }
    let mut body = if ctype.starts_with("application/json") {
        serde_json::from_slice(body)
            .unwrap_or_else(|_| json!({"text": String::from_utf8_lossy(body)}))
    } else {
        json!({"text": String::from_utf8_lossy(body)})
    };
    if let Some(started) = body.pointer_mut("/step/started") {
        *started = json!("<started>");
    }
    if let Some(key) = body.get_mut("key") {
        if key.as_str().is_some_and(|k| k.len() == 44) {
            *key = json!("<tab-key>");
        }
    }
    json!({"case": id, "status": status, "reason": reason, "headers": headers, "body": body})
}

/// `json.dumps(value, sort_keys=True, separators=(",", ":"), ensure_ascii=False)`.
pub fn line(value: &Value) -> String {
    fn sorted(value: &Value) -> Value {
        match value {
            Value::Object(items) => {
                let mut keys = items.keys().collect::<Vec<_>>();
                keys.sort();
                let mut out = Map::new();
                for key in keys {
                    out.insert(key.clone(), sorted(&items[key]));
                }
                Value::Object(out)
            }
            Value::Array(items) => Value::Array(items.iter().map(sorted).collect()),
            other => other.clone(),
        }
    }
    serde_json::to_string(&sorted(value)).expect("a JSON value serializes")
}

fn log_size(root: &Path) -> u64 {
    std::fs::metadata(careerbrew_vault::events::log_path(root)).map_or(0, |m| m.len())
}

/// The event rows written after `offset`, without the time-dependent fields
/// (`ts`, `v`, `ms`). Both servers write a row before they answer.
pub fn events_since(root: &Path, offset: u64) -> Vec<Value> {
    let bytes = std::fs::read(careerbrew_vault::events::log_path(root)).unwrap_or_default();
    let start = usize::try_from(offset)
        .unwrap_or(usize::MAX)
        .min(bytes.len());
    String::from_utf8_lossy(&bytes[start..])
        .lines()
        .filter_map(|row| serde_json::from_str::<Value>(row).ok())
        .map(|mut row| {
            if let Some(fields) = row.as_object_mut() {
                for key in ["ts", "v", "ms"] {
                    fields.remove(key);
                }
            }
            row
        })
        .collect()
}

/// The sign-in links the browser stub logged after `offset`, with the port
/// and the token replaced, so a native view choice differs from Python too.
pub fn opened_since(root: &Path, offset: u64, port: u16, token: &str) -> Vec<Value> {
    let bytes = std::fs::read(root.join(format!("{BROWSER}.log"))).unwrap_or_default();
    let start = usize::try_from(offset)
        .unwrap_or(usize::MAX)
        .min(bytes.len());
    String::from_utf8_lossy(&bytes[start..])
        .lines()
        .map(|link| {
            Value::String(
                link.replace(&format!("127.0.0.1:{port}"), "127.0.0.1:<port>")
                    .replace(token, "<token>"),
            )
        })
        .collect()
}

fn browser_log_size(root: &Path) -> u64 {
    std::fs::metadata(root.join(format!("{BROWSER}.log"))).map_or(0, |m| m.len())
}

pub fn send_raw(port: u16, bytes: &[u8]) -> std::io::Result<Vec<u8>> {
    send_request(port, bytes, false)
}

fn send_request(port: u16, bytes: &[u8], eof: bool) -> std::io::Result<Vec<u8>> {
    let mut stream = TcpStream::connect(("127.0.0.1", port))?;
    stream.set_read_timeout(Some(Duration::from_secs(30)))?;
    stream.write_all(bytes)?;
    if eof {
        stream.shutdown(Shutdown::Write)?;
    }
    let mut out = Vec::new();
    stream.read_to_end(&mut out)?;
    Ok(out)
}

pub fn run_all() -> Result<String, String> {
    let ctx = Context::from_env().map_err(|_| "CAREERBREW_HOME is required")?;
    seed(&ctx)?;
    let root = ctx.root.clone();
    // Python's webbrowser reads BROWSER; the stub logs the one-time link.
    std::env::set_var("BROWSER", root.join(BROWSER));
    let fx = fixture()?;
    let token = text(&fx["seed"]["token"], "token").to_owned();
    let listener = server::bind(0).map_err(|_| "cannot bind a free port")?;
    let port = listener
        .local_addr()
        .map_err(|_| "no local address")?
        .port();
    let state = Arc::new(State::new(
        Context::from_env().map_err(|_| "CAREERBREW_HOME is required")?,
        port,
        std::env::var("CAREERBREW_SERVE_TOKEN")
            .ok()
            .filter(|t| !t.is_empty()),
        root.join(DIST),
    ));
    std::thread::spawn(move || server::run(listener, state));
    let mut out = String::new();
    for case in fx["cases"].as_array().into_iter().flatten() {
        if case.get("owner").and_then(Value::as_str) != Some("native") {
            continue;
        }
        let setup = case.get("setup").cloned().unwrap_or(Value::Null);
        apply_setup(&ctx, &setup)?;
        let offset = log_size(&root);
        let opened_at = browser_log_size(&root);
        let eof = case["eof"].as_bool().unwrap_or(false);
        let raw = send_request(port, &request_bytes(case, port, &token), eof);
        let files = take_after(&ctx, case);
        clear_setup(&root, &setup);
        let raw = raw.map_err(|_| "a case request failed")?;
        let mut answer = normalize(text(case, "id"), &raw, port);
        if let Some(files) = files {
            answer["files"] = files;
        }
        answer["events"] = Value::Array(events_since(&root, offset));
        let opened = opened_since(&root, opened_at, port, &token);
        if !opened.is_empty() {
            answer["opened"] = Value::Array(opened);
        }
        out.push_str(&line(&answer));
        out.push('\n');
    }
    Ok(out)
}
