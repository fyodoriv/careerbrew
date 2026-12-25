//! With a pinned web token no token file is stored, so the web server proves
//! an owner action by being the parent of the program that runs it (#2069).
//! Synthetic data only; no Python.

mod common;

use common::{base, prepare_setup, Home, Setup, BIN};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

const TOKEN: &str = "synthetic-pinned-token-0123456789";
const REFUSAL: &str = "only you add tasks directly";

struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn home() -> Home {
    prepare_setup(&Setup {
        id: "owner-proof",
        cli: &[],
        files: &[(".plaintext", ""), ("settings.yaml", "timezone: Etc/UTC\n")],
    })
}

/// `careerbrew serve` with a pinned token and no Python to hand over to.
fn serve(home: &Home) -> (Server, u16) {
    let checkout = home.home.join("checkout");
    std::fs::create_dir_all(checkout.join("web/dist")).unwrap();
    std::fs::write(checkout.join("web/dist/index.html"), "").unwrap();
    let mut command = Command::new(BIN);
    command.args(["serve", "--port", "0"]);
    base(&mut command, home);
    command
        .env("CAREERBREW_SERVE_TOKEN", TOKEN)
        .env("CAREERBREW_NATIVE_REPO", &checkout)
        .env("CAREERBREW_NATIVE_PYTHON", "/nonexistent")
        .stdin(Stdio::null())
        .stdout(Stdio::piped());
    let mut server = Server(command.spawn().unwrap());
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
    let port = line
        .split_once("http://127.0.0.1:")
        .and_then(|(_, rest)| rest.split('/').next())
        .and_then(|port| port.parse().ok())
        .unwrap_or_else(|| panic!("no port in {line}"));
    (server, port)
}

fn post(port: u16, path: &str, body: &str) -> String {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(60)))
        .unwrap();
    let length = body.len();
    write!(
        stream,
        "POST {path} HTTP/1.0\r\nHost: 127.0.0.1:{port}\r\nX-Careerbrew-Token: {TOKEN}\r\nContent-Type: application/json\r\nContent-Length: {length}\r\n\r\n{body}"
    )
    .unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    answer
}

#[test]
fn a_server_with_a_pinned_token_runs_owner_actions_natively() {
    let home = home();
    let (_server, port) = serve(&home);
    let answer = post(
        port,
        "/api/actions/work.task",
        r#"{"values":{"title":"Synthetic task"},"confirm":true}"#,
    );
    let (head, body) = answer.split_once("\r\n\r\n").unwrap();
    assert!(head.split_whitespace().nth(1) == Some("200"), "{answer}");
    let body: serde_json::Value = serde_json::from_str(body).unwrap();
    assert_eq!(body["exit"], 0, "{body}");
    assert!(!body.to_string().contains(REFUSAL), "{body}");
    assert!(!home.data.join("day/web-token.json").exists());
}

#[test]
fn the_variables_alone_prove_nothing() {
    let home = home();
    // This test process is the parent, and it is not a web server.
    let mut command = Command::new(BIN);
    command.args(["work", "task", "Synthetic task", "--source", "user"]);
    base(&mut command, &home);
    let done = command
        .env("CAREERBREW_NATIVE_VIA", "ui")
        .env("CAREERBREW_SERVE_TOKEN", TOKEN)
        .env("CAREERBREW_OWNER_PROOF", "parent")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&done.stdout);
    assert_eq!(done.status.code(), Some(3), "{said}");
    assert!(said.contains(REFUSAL), "{said}");
}
