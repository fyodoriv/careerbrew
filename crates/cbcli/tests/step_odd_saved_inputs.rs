//! Saved-input failures, checked against the Python CLI and HTTP handler.
mod common;

use careerbrew_vault::transfer::Context;
use careerbrew_web::http::Request;
use careerbrew_web::server::{Outcome, State};
use common::*;
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Command, Stdio};

const NOW: &str = "2026-12-03T09:00:00";
const TOKEN: &str = "synthetic-token";

fn plain_home(id: &'static str, files: &[(&str, &str)]) -> Home {
    let home = prepare_setup(&Setup {
        id,
        cli: &[],
        files: &[(".plaintext", "")],
    });
    for (name, body) in files {
        let path = home.data.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, body).unwrap();
    }
    keep(&home);
    home
}

fn rejects_without_writing(home: &Home, args: &[&str], code: i32, label: &str) {
    assert_eq!(
        observe(home, args, &Side::Python).code,
        Some(code),
        "{label}"
    );
    assert_refused_unwritten(home, args, label);
}

#[test]
fn feed_pull_rejects_an_unusable_plugin_lock() {
    strict(NOW);
    let home = plain_home("bad-feed-lock", &[]);
    let lock = home.data.join("plugins.lock.json");
    std::fs::create_dir_all(&lock).unwrap();
    keep(&home);
    let args = &["work", "feed", "pull"];
    rejects_without_writing(&home, args, 1, "folder");
    std::fs::remove_dir(&lock).unwrap();
    for body in [
        b"[]".as_slice(),
        b"{}",
        b"7",
        b"\"text\"",
        b"",
        b"{[",
        b"\xff",
        b"null",
    ] {
        std::fs::write(&lock, body).unwrap();
        keep(&home);
        rejects_without_writing(&home, args, 1, &format!("{body:?}"));
    }
    std::fs::remove_file(home.data.join(".plaintext")).unwrap();
    let key = careerbrew_vault::synthetic::key_for_data(
        &home.data,
        std::path::Path::new(&home.key),
        true,
    )
    .unwrap();
    for body in [b"".as_slice(), b"{[", b"\xff"] {
        let sealed = careerbrew_vault::seal(&key, body).unwrap();
        std::fs::write(&lock, sealed).unwrap();
        keep(&home);
        rejects_without_writing(&home, args, 1, &format!("sealed {body:?}"));
    }
}

#[test]
fn watch_status_rejects_a_version_python_cannot_convert() {
    strict(NOW);
    let args = &["day", "watch", "status"];
    for (version, code) in [("[]", 1), ("{}", 1), ("null", 1), ("\"text\"", 2)] {
        let record = format!(r#"{{"state":"off","version":{version}}}"#);
        let home = plain_home("bad-watch-version", &[("day/watch.json", &record)]);
        rejects_without_writing(&home, args, code, version);
    }
}

#[test]
fn indie_run_rejects_measurements_without_usable_bet_keys() {
    strict(NOW);
    let args = &["indie", "run"];
    for (row, code) in [
        ("{\"other\":1}\n", 2),
        ("{\"bet\":[]}\n", 1),
        ("{\"bet\":{}}\n", 1),
        ("{\"status\":\"KEEP\"}\n", 2),
        ("{}\n", 2),
    ] {
        let home = plain_home("bad-measure-bet", &[("indie/measures.jsonl", row)]);
        rejects_without_writing(&home, args, code, row);
    }
}

#[test]
fn web_checks_the_machine_record_before_serving_job_and_other_views() {
    strict(NOW);
    for (label, text) in [
        ("invalid YAML", "role: ["),
        ("list", "[personal]"),
        ("text", "personal"),
        ("number", "7"),
    ] {
        let home = plain_home("bad-web-machine", &[("machine.yaml", text)]);
        let mut cmd = Command::new(repo().join(".venv/bin/python"));
        base(&mut cmd, &home);
        let mut child = cmd
            .args(["-c", "import sys\nfrom careerbrew import server\ns = server.make_server(0, sys.argv[1])\nprint(s.server_address[1], flush=True)\ns.serve_forever()", TOKEN])
            .env("CAREERBREW_NATIVE", "off")
            .stdout(Stdio::piped()).spawn().unwrap();
        let mut line = String::new();
        BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        let port: u16 = line.trim().parse().unwrap();
        std::env::set_var("HOME", &home.home);
        std::env::set_var("CAREERBREW_HOME", &home.data);
        std::env::set_var("CAREERBREW_KEY_FILE", &home.key);
        let front = State::new(
            Context::from_env().unwrap(),
            port,
            Some(TOKEN.into()),
            "web/dist".into(),
        );
        let responses: Vec<_> = ["/api/jobs/search", "/api/tab-key"].into_iter().map(|path| {
            let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
            write!(stream, "GET {path} HTTP/1.0\r\nHost: 127.0.0.1:{port}\r\nX-Careerbrew-Token: {TOKEN}\r\n\r\n").unwrap();
            let mut answer = String::new();
            stream.read_to_string(&mut answer).unwrap();
            let python: u16 = answer.split_whitespace().nth(1).unwrap().parse().unwrap();
            let request = Request {
                method: "GET".into(),
                target: path.into(),
                headers: vec![("Host".into(), format!("127.0.0.1:{port}")), ("X-Careerbrew-Token".into(), TOKEN.into())],
                http09: false,
            };
            (path, python, front.handle(&request, b""))
        }).collect();
        child.kill().unwrap();
        child.wait().unwrap();
        for (path, python, outcome) in responses {
            let Outcome::Answer(response) = outcome else {
                panic!("{label}: {path}: forwarded")
            };
            assert_eq!(python, 500, "{label}: {path}: Python");
            assert_eq!(response.status, python, "{label}: {path}: native");
            assert!(String::from_utf8(response.body)
                .unwrap()
                .contains("machine.yaml"));
        }
    }
}
