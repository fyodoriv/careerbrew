//! Loopback probes for the pinned recorder only. Replay uses common/oracle.rs.
#![allow(dead_code)]

use super::{common, oracle};
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Command, Stdio};

pub fn checkup() -> Command {
    assert!(oracle::recording());
    let mut cmd = Command::new(common::repo().join(".venv/bin/python"));
    cmd.args(["-m", "careerbrew"]);
    cmd
}

pub fn statuses(home: &common::Home, paths: &[&str], token: &str) -> serde_json::Value {
    assert!(oracle::recording());
    let mut cmd = common::setup_python(home);
    let mut child = cmd
            .args(["-c", "import sys\nfrom careerbrew import server\ns = server.make_server(0, sys.argv[1])\nprint(s.server_address[1], flush=True)\ns.serve_forever()", token])
            .env("CAREERBREW_NATIVE", "off")
            .stdout(Stdio::piped()).spawn().unwrap();
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let port: u16 = line.trim().parse().unwrap();

    let statuses: Vec<_> = paths.iter().map(|path| {
            let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
            write!(stream, "GET {path} HTTP/1.0\r\nHost: 127.0.0.1:{port}\r\nX-Careerbrew-Token: {token}\r\n\r\n").unwrap();
            let mut answer = String::new();
            stream.read_to_string(&mut answer).unwrap();
            answer.split_whitespace().nth(1).unwrap().parse::<u16>().unwrap()

    }).collect();
    child.kill().unwrap();
    child.wait().unwrap();
    serde_json::json!(statuses)
}
