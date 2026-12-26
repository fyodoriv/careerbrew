//! A running `careerbrew serve` for the web process tests: a plaintext home
//! with a stored token, one request at a time, and a fake browser (#2088).
//! No Python runs. Synthetic data only.

// Each test program uses some of these.
#![allow(dead_code)]

use super::common::{base, prepare_setup, with_env, Home, Setup, BIN};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

pub const TOKEN: &str = "synthetic-web-token-0123456789";
pub const CREATED: &str = "2026-10-01T09:00:00+00:00";
pub const NOW: &str = "2026-10-02T09:00:00+00:00";

pub struct Server(pub Child, pub u16, pub String);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A plaintext home with a stored token and a built web app.
pub fn home(extra: &str) -> Home {
    let settings = Box::leak(format!("timezone: Etc/UTC\n{extra}").into_boxed_str());
    let files: &'static [(&'static str, &'static str)] =
        Box::leak(vec![(".plaintext", ""), ("settings.yaml", &*settings)].into_boxed_slice());
    let mut home = prepare_setup(&Setup {
        id: "web-sign-in",
        cli: &[],
        files,
    });
    let checkout = home.home.join("checkout");
    std::fs::create_dir_all(checkout.join("web/dist")).unwrap();
    std::fs::write(checkout.join("web/dist/index.html"), "<!doctype html>").unwrap();
    with_env(
        &mut home,
        "CAREERBREW_NATIVE_REPO",
        checkout.to_str().unwrap(),
    );
    with_env(&mut home, "CAREERBREW_NATIVE_PYTHON", "/nonexistent/python");
    store(&home, TOKEN, CREATED);
    home
}

pub fn token_file(home: &Home) -> PathBuf {
    home.data.join("day/web-token.json")
}

pub fn store(home: &Home, token: &str, created: &str) {
    std::fs::create_dir_all(home.data.join("day")).unwrap();
    let record = json!({"token": token, "created": created});
    std::fs::write(token_file(home), record.to_string()).unwrap();
}

pub fn stored(home: &Home) -> String {
    let text = std::fs::read_to_string(token_file(home)).unwrap();
    let record: Value = serde_json::from_str(&text).unwrap();
    record["token"].as_str().unwrap().to_owned()
}

pub fn command(home: &Home, now: &str, args: &[&str]) -> Command {
    let mut command = Command::new(BIN);
    command.args(args);
    base(&mut command, home);
    command.env("CAREERBREW_NOW", now);
    command
}

/// `careerbrew serve --port 0` with `envs`; keeps the first line it prints.
pub fn serve_with(home: &Home, now: &str, envs: &[(&str, &str)]) -> Server {
    let mut command = command(home, now, &["serve", "--port", "0"]);
    command.envs(envs.iter().copied());
    start(command)
}

/// Starts a `serve` command and keeps the first line it prints.
pub fn start(mut command: Command) -> Server {
    command.stdin(Stdio::null()).stdout(Stdio::piped());
    let mut server = Server(command.spawn().unwrap(), 0, String::new());
    let stdout = server.0.stdout.take().unwrap();
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = send.send(BufReader::new(stdout).lines().next());
    });
    let line = receive
        .recv_timeout(Duration::from_secs(30))
        .expect("the server did not start in time")
        .expect("the server ended")
        .unwrap();
    server.1 = line
        .split_once("http://127.0.0.1:")
        .and_then(|(_, rest)| rest.split('/').next())
        .and_then(|port| port.parse().ok())
        .unwrap_or_else(|| panic!("no port in {line}"));
    server.2 = line;
    server
}

pub fn serve(home: &Home, now: &str) -> Server {
    serve_with(home, now, &[])
}

pub struct Reply {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl Reply {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    pub fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or_else(|_| panic!("not JSON: {}", self.body))
    }
}

/// One request. `headers` are `Name: value` lines; a `Host` line replaces the
/// server's own.
pub fn ask(server: &Server, method: &str, path: &str, headers: &[String], body: &str) -> Reply {
    ask_within(server, 60, method, path, headers, body)
}

/// `ask` for an answer that may take up to `seconds`.
pub fn ask_within(
    server: &Server,
    seconds: u64,
    method: &str,
    path: &str,
    headers: &[String],
    body: &str,
) -> Reply {
    let port = server.1;
    let mut lines: String = headers.iter().map(|line| format!("{line}\r\n")).collect();
    if !headers.iter().any(|line| line.starts_with("Host:")) {
        lines = format!("Host: 127.0.0.1:{port}\r\n{lines}");
    }
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(seconds)))
        .unwrap();
    let length = body.len();
    write!(
        stream,
        "{method} {path} HTTP/1.0\r\n{lines}Content-Type: application/json\r\nContent-Length: {length}\r\n\r\n{body}"
    )
    .unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    let (head, body) = answer.split_once("\r\n\r\n").unwrap();
    let mut head = head.lines();
    let status = head.next().unwrap().split_whitespace().nth(1).unwrap();
    Reply {
        status: status.parse().unwrap(),
        headers: head
            .filter_map(|line| line.split_once(": "))
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .collect(),
        body: body.to_owned(),
    }
}

pub fn token(value: &str) -> String {
    format!("X-Careerbrew-Token: {value}")
}

pub fn site(value: &str) -> String {
    format!("Sec-Fetch-Site: {value}")
}

pub fn cookie(server: &Server, value: &str) -> String {
    format!("Cookie: careerbrew-{}={value}", server.1)
}

/// `GET /api/overview` with `value` as the token header.
pub fn overview(server: &Server, value: &str) -> Reply {
    ask(server, "GET", "/api/overview", &[token(value)], "")
}

/// A browser that appends each link it gets to a file.
pub fn fake_browser(home: &Home) -> (String, PathBuf) {
    use std::os::unix::fs::PermissionsExt;
    let log = home.home.join("browser.log");
    let bin = home.home.join("fake-browser");
    let script = format!("#!/bin/sh\nprintf '%s\\n' \"$1\" >> '{}'\n", log.display());
    std::fs::write(&bin, script).unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    (bin.to_str().unwrap().to_owned(), log)
}

pub fn lines(path: &Path) -> Vec<String> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

pub fn events(home: &Home) -> Vec<Value> {
    lines(&home.data.join("logs/events.jsonl"))
        .iter()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}
