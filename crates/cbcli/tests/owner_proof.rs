//! A pinned web token is not stored, so a server with one stores a token
//! before an owner action and proves the owner with it (#2069). Synthetic
//! data only.

mod common;

use common::{base, Home, Setup, BIN};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::os::unix::fs::PermissionsExt;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

const PINNED: &str = "synthetic-pinned-token-0123456789";
const STORED: &str = "synthetic-stored-token-0123456789";
const REFUSAL: &str = "only you add tasks directly";
const TASK: &str = r#"{"values":{"title":"Synthetic task"},"confirm":true}"#;
const SETTINGS: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\n");

struct Server(Child, u16);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The binary runs its own setup commands: no case here compares with Python.
fn prepare_setup(setup: &Setup) -> Home {
    common::prepare_step(setup, tempfile::tempdir().unwrap(), |home, scenario| {
        for args in scenario.cli {
            let mut command = Command::new(BIN);
            command.args(*args);
            base(&mut command, home);
            let done = command.output().unwrap();
            assert!(done.status.success(), "setup {args:?}: {done:?}");
        }
    })
}

fn plain() -> Home {
    prepare_setup(&Setup {
        id: "owner-proof",
        cli: &[],
        files: &[(".plaintext", ""), SETTINGS],
    })
}

fn token_file(home: &Home) -> std::path::PathBuf {
    home.data.join("day/web-token.json")
}

fn store_token(home: &Home, created: &str) {
    std::fs::create_dir_all(home.data.join("day")).unwrap();
    let record = json!({"token": STORED, "created": created});
    std::fs::write(token_file(home), record.to_string()).unwrap();
}

/// `careerbrew serve` with a pinned token and no Python to hand over to.
fn serve(home: &Home, now: Option<&str>) -> Server {
    serve_with(home, now, &[])
}

fn serve_with(home: &Home, now: Option<&str>, envs: &[(&str, &std::path::Path)]) -> Server {
    let checkout = home.home.join("checkout");
    std::fs::create_dir_all(checkout.join("web/dist")).unwrap();
    std::fs::write(checkout.join("web/dist/index.html"), "").unwrap();
    let mut command = Command::new(BIN);
    command.args(["serve", "--port", "0"]);
    base(&mut command, home);
    if let Some(now) = now {
        command.env("CAREERBREW_NOW", now);
    }
    command
        .env("CAREERBREW_SERVE_TOKEN", PINNED)
        .env("CAREERBREW_NATIVE_REPO", &checkout)
        .env("CAREERBREW_NATIVE_PYTHON", "/nonexistent")
        .envs(envs.iter().copied())
        .stdin(Stdio::null())
        .stdout(Stdio::piped());
    let mut server = Server(command.spawn().unwrap(), 0);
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
    server
}

/// The status and the body of one request with the pinned token.
fn request(server: &Server, method: &str, path: &str, body: &str) -> (String, Value) {
    request_with_token(server, method, path, body, PINNED)
}

fn request_with_token(
    server: &Server,
    method: &str,
    path: &str,
    body: &str,
    token: &str,
) -> (String, Value) {
    let port = server.1;
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(60)))
        .unwrap();
    let length = body.len();
    write!(
        stream,
        "{method} {path} HTTP/1.0\r\nHost: 127.0.0.1:{port}\r\nX-Careerbrew-Token: {token}\r\nSec-Fetch-Site: same-origin\r\nContent-Type: application/json\r\nContent-Length: {length}\r\n\r\n{body}"
    )
    .unwrap();
    let mut answer = Vec::new();
    stream.read_to_end(&mut answer).unwrap();
    let answer = String::from_utf8_lossy(&answer).into_owned();
    let (head, body) = answer.split_once("\r\n\r\n").unwrap();
    let status = head.split_whitespace().nth(1).unwrap().to_owned();
    (status, serde_json::from_str(body).unwrap_or(Value::Null))
}

fn add_task(server: &Server) {
    let (status, body) = request(server, "POST", "/api/actions/work.task", TASK);
    assert_eq!(status, "200", "{body}");
    assert_eq!(body["exit"], 0, "{body}");
}

#[test]
fn a_pinned_server_stores_a_sealed_token_for_an_owner_action() {
    let home = prepare_setup(&Setup {
        id: "owner-proof-sealed",
        cli: &[&["machine", "set", "personal"], &["data", "encrypt"]],
        files: &[SETTINGS],
    });
    let server = serve(&home, None);
    assert!(!token_file(&home).exists());
    add_task(&server);
    let stored = std::fs::read(token_file(&home)).unwrap();
    assert!(stored.starts_with(careerbrew_vault::MAGIC));
}

#[test]
fn an_expired_stored_token_is_replaced() {
    let home = plain();
    store_token(&home, "2020-01-01T00:00:00+00:00");
    add_task(&serve(&home, None));
    let stored = std::fs::read_to_string(token_file(&home)).unwrap();
    assert!(
        !stored.contains(STORED),
        "the expired token is still stored"
    );
}

/// The browser tests pin a clock that is older than a token's lifetime.
#[test]
fn an_old_pinned_clock_still_runs_owner_actions() {
    let home = plain();
    let server = serve(&home, Some("2020-01-01T09:00:00+00:00"));
    add_task(&server);
    add_task(&server);
}

/// The token stored just before the action is not a change of the action.
#[test]
fn a_handed_over_action_is_not_called_unfinished() {
    let home = plain();
    let program = home.home.join("program");
    std::fs::write(&program, "#!/bin/sh\nexit 64\n").unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let server = serve_with(&home, None, &[("CAREERBREW_NATIVE_BIN", &program)]);
    let (status, body) = request(&server, "POST", "/api/actions/work.task", TASK);
    assert!(token_file(&home).exists());
    // This server has no Python, so 502 shows that it tried to hand over.
    assert_eq!(status, "502", "{body}");
}

#[test]
fn reading_writes_no_token() {
    let home = plain();
    let server = serve(&home, None);
    for path in ["/api/config", "/api/actions"] {
        let (status, body) = request(&server, "GET", path, "");
        assert_eq!(status, "200", "{path}: {body}");
    }
    // An action that needs no owner, and a refused owner action.
    let (status, body) = request(&server, "POST", "/api/actions/config.show", "{}");
    assert_eq!(status, "200", "{body}");
    let (status, body) = request(&server, "POST", "/api/actions/work.task", "{}");
    assert_eq!(status, "400", "{body}");
    assert!(!token_file(&home).exists());
}

#[test]
fn the_variable_alone_or_a_wrong_line_is_refused() {
    let home = plain();
    store_token(&home, "2026-12-01T10:00:00+00:00");
    std::fs::write(
        home.data.join(SETTINGS.0),
        "timezone: Etc/UTC\nweb_token_max_days: 36500\n",
    )
    .unwrap();
    for line in ["", "not-the-token\n"] {
        let mut command = Command::new(BIN);
        command.args(["work", "task", "Synthetic task", "--source", "user"]);
        base(&mut command, &home);
        let mut child = command
            .env("CAREERBREW_NATIVE_VIA", "ui")
            .env("CAREERBREW_SERVE_TOKEN", PINNED)
            .env("CAREERBREW_OWNER_PROOF", "stdin")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(line.as_bytes())
            .unwrap();
        let done = child.wait_with_output().unwrap();
        let said = String::from_utf8_lossy(&done.stdout);
        assert_eq!(done.status.code(), Some(3), "{said}");
        assert!(said.contains(REFUSAL), "{said}");
    }
}

/// A made-up program that writes its environment to `$SEEN`.
fn recorder(home: &Home, name: &str, then: &str) -> std::path::PathBuf {
    let script = home.home.join(name);
    let text = format!(
        "#!/bin/sh\n/usr/bin/env > \"$SEEN.part\"\n/bin/mv \"$SEEN.part\" \"$SEEN\"\n{then}\n"
    );
    std::fs::write(&script, text).unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    script
}

#[test]
fn a_configured_command_does_not_get_the_pinned_token() {
    let home = plain();
    let browser = recorder(&home, "browser", "");
    let seen = home.home.join("seen");
    let server = serve_with(&home, None, &[("BROWSER", &browser), ("SEEN", &seen)]);
    let (status, body) = request(&server, "POST", "/api/session/open", r#"{"view":"today"}"#);
    assert_eq!(status, "200", "{body}");
    let env = std::fs::read_to_string(seen).unwrap();
    assert!(env.contains("CAREERBREW_HOME="), "{env}");
    assert!(!env.contains("CAREERBREW_SERVE_TOKEN"), "{env}");
    assert!(!env.contains(PINNED), "{env}");
}

/// The native handler checks the pin before parsing. No child gets it.
#[test]
fn the_request_handler_still_gets_the_pinned_token() {
    let mut home = plain();
    store_token(&home, "2026-12-01T10:00:00+00:00");
    let trap = "echo unexpected > \"$SEEN\"; exit 97";
    common::fake_tools(
        &mut home,
        &[("python", trap), ("python3", trap), ("uv", trap)],
    );
    let handler = home._dir.path().join("fake-bin/python");
    let seen = home.home.join("seen");
    let server = serve_with(
        &home,
        Some("2026-12-01T10:01:00+00:00"),
        &[("CAREERBREW_NATIVE_PYTHON", &handler), ("SEEN", &seen)],
    );
    let (status, body) = request(&server, "POST", "/api/config", "x");
    assert_eq!(status, "400");
    assert_eq!(
        body,
        serde_json::json!({"error": "bad request: Expecting value: line 1 column 1 (char 0)"})
    );
    assert!(!seen.exists());

    // Even a stored token must not bypass the pin.
    let (status, _) =
        request_with_token(&server, "POST", "/api/config", r#"{"value":NaN}"#, STORED);
    assert_eq!(status, "401");
    // NaN previously reached the fallback handler.
    let (status, _) = request(&server, "POST", "/api/config", r#"{"value":NaN}"#);
    assert_eq!(status, "502");
    assert!(!seen.exists(), "a malformed request started a child");
}

fn mode(path: &std::path::Path) -> u32 {
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

fn widen(path: &std::path::Path) {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o644)).unwrap();
}

#[test]
fn token_files_are_private_after_a_write_and_after_serve() {
    let home = plain();
    // First write.
    let server = serve(&home, None);
    add_task(&server);
    assert_eq!(mode(&token_file(&home)), 0o600);
    drop(server);
    // Replace.
    store_token(&home, "2020-01-01T00:00:00+00:00");
    widen(&token_file(&home));
    let server = serve(&home, None);
    add_task(&server);
    assert_eq!(mode(&token_file(&home)), 0o600);
    drop(server);
    // Rotate.
    widen(&token_file(&home));
    let mut rotate = Command::new(BIN);
    rotate.args(["web", "rotate-token", "--yes"]);
    base(&mut rotate, &home);
    let done = rotate.output().unwrap();
    assert!(done.status.success(), "{done:?}");
    assert_eq!(mode(&token_file(&home)), 0o600);
    // A start narrows what another writer left, through a link too.
    let kept = home.home.join("kept-token.json");
    std::fs::rename(token_file(&home), &kept).unwrap();
    std::os::unix::fs::symlink(&kept, token_file(&home)).unwrap();
    let state = home.data.join("day/web.json");
    std::fs::write(&state, "{}").unwrap();
    widen(&kept);
    widen(&state);
    let _server = serve(&home, None);
    assert_eq!(mode(&kept), 0o600);
    assert_eq!(mode(&state), 0o600);
    assert!(std::fs::symlink_metadata(token_file(&home))
        .unwrap()
        .is_symlink());
}

#[test]
fn open_narrows_the_token_files_even_when_no_server_starts() {
    let home = plain();
    store_token(&home, "2026-12-01T10:00:00+00:00");
    let state = home.data.join("day/web.json");
    std::fs::write(&state, "{}").unwrap();
    widen(&token_file(&home));
    widen(&state);
    let mut open = Command::new(BIN);
    open.arg("open");
    base(&mut open, &home);
    open.env("CAREERBREW_NATIVE_REPO", &home.home)
        .env("CAREERBREW_WEB_BIN", "/nonexistent")
        .env("BROWSER", "/usr/bin/true")
        .output()
        .unwrap();
    assert_eq!(mode(&token_file(&home)), 0o600);
    assert_eq!(mode(&state), 0o600);
}

#[test]
fn a_web_drill_action_marks_the_owners_grade() {
    let home = plain();
    let checkout = home.home.join("checkout");
    std::fs::create_dir_all(&checkout).unwrap();
    let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for folder in ["knowledge", "config"] {
        std::os::unix::fs::symlink(repo.join(folder), checkout.join(folder)).unwrap();
    }
    let server = serve(&home, None);
    let (status, body) = request(
        &server,
        "POST",
        "/api/actions/drill.answer",
        r#"{"values":{"item":"ai-debug-rag-1","seconds":300},"confirm":true}"#,
    );
    assert_eq!(status, "200", "{body}");
    assert_eq!(body["exit"], 0, "{body}");
    let row = std::fs::read_to_string(home.data.join("tutor/attempts.jsonl")).unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&row).unwrap()["owner_grade"],
        true
    );
}
