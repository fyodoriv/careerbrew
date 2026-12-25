//! `web-component`, the front `CAREERBREW_WEB_BIN` names, hands a team home's
//! ported routes to the Python handler like the built server does (#1952).

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::process::{Child, Command, Stdio};

const LOCK: &str = r#"{"plugins":{"demo":{"name":"demo","version":"1","origin":"plugin:demo"}}}"#;

struct Front(Child);

impl Drop for Front {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn put(home: &Path, name: &str, text: &str) {
    let path = home.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// The front on a free port, with no Python handler to forward to.
fn front(home: &Path) -> (Front, u16) {
    let child = Command::new(env!("CARGO_BIN_EXE_web-component"))
        .args(["serve", "--port", "0"])
        .env_clear()
        .env("CAREERBREW_HOME", home)
        .env("HOME", home)
        .env("CAREERBREW_ENCRYPT", "off")
        .env("CAREERBREW_SERVE_TOKEN", "synthetic")
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut child = Front(child);
    let mut line = String::new();
    BufReader::new(child.0.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let port = line
        .split_once("127.0.0.1:")
        .and_then(|(_, rest)| rest.split_once('/'))
        .and_then(|(port, _)| port.parse().ok())
        .unwrap_or_else(|| panic!("no port in {line:?}"));
    (child, port)
}

fn ask(port: u16, method: &str, path: &str) -> String {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    write!(
        stream,
        "{method} {path} HTTP/1.0\r\nHost: 127.0.0.1:{port}\r\nX-Careerbrew-Token: synthetic\r\nContent-Length: 2\r\n\r\n{{}}"
    )
    .unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    answer
}

#[test]
fn a_named_front_forwards_a_team_home() {
    for team in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().canonicalize().unwrap();
        put(&home, ".plaintext", "");
        if team {
            put(&home, "plugins.lock.json", LOCK);
            put(
                &home,
                "plugins/demo/careerbrew-plugin.yaml",
                "name: demo\nversion: '1'\nteam_settings: teams.yaml\n",
            );
            put(&home, "plugins/demo/teams.yaml", "team-a: {}\n");
        }
        let (_front, port) = front(&home);
        let read = ask(port, "GET", "/api/feed/asks");
        let status = read.split_whitespace().nth(1).unwrap_or_default();
        // With no handler, a forwarded route answers 502.
        assert_eq!(status, if team { "502" } else { "200" }, "{read}");
        if team {
            let write = ask(port, "POST", "/api/inbox/accept");
            assert_eq!(write.split_whitespace().nth(1), Some("502"), "{write}");
            let ping = ask(port, "GET", "/api/ping");
            assert!(ping.contains(r#""warm": "off""#), "{ping}");
        }
    }
}
