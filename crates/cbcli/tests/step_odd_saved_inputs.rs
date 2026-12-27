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
    for version in ["2.0", "true", "\"2\"", "1.9", "\" -1 \""] {
        let record = format!(r#"{{"state":"off","version":{version}}}"#);
        let home = plain_home("valid-watch-version", &[("day/watch.json", &record)]);
        assert_same(&home, args, true, version);
    }
    let large = "9".repeat(350);
    for version in ["\"٢\"".to_owned(), format!("\"{large}\""), large] {
        let record = format!(r#"{{"state":"off","version":{version}}}"#);
        let home = plain_home(
            "watch-version-outside-native-range",
            &[("day/watch.json", &record)],
        );
        rejects_without_writing(&home, args, 0, "Python accepts the version");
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
    // Broken YAML returns a repair before the request reaches a view.
    for (label, text, status, repair_line) in [
        ("invalid YAML", "role: [", 500, Some(1)),
        ("list", "[personal]", 500, None),
        ("text", "personal", 500, None),
        ("number", "7", 500, None),
        ("tab-only line", "role: personal\n\t\n", 500, Some(2)),
        ("BEL in comment", "role: personal # \x07\n", 500, Some(1)),
        (
            "merge key",
            "base: &b {label: a}\n<<: *b\nrole: personal\n",
            200,
            None,
        ),
        ("integer tag", "role: personal\nn: !!int 1\n", 200, None),
        ("empty file", "", 200, None),
        ("empty list", "[]", 200, None),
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
            let before = data_tree(&home.data);
            let outcome = front.handle(&request, b"");
            if repair_line.is_some() {
                assert_eq!(data_tree(&home.data), before, "{label}: {path}");
            }
            (path, python, outcome)
        }).collect();
        child.kill().unwrap();
        child.wait().unwrap();
        for (path, python, outcome) in responses {
            assert_eq!(python, status, "{label}: {path}: Python");
            match outcome {
                Outcome::Answer(response) if status == 500 || path == "/api/tab-key" => {
                    assert_eq!(response.status, status, "{label}: {path}");
                    if let Some(n) = repair_line {
                        let body: serde_json::Value =
                            serde_json::from_slice(&response.body).unwrap();
                        assert_eq!(body["error"], format!("error: machine.yaml, line {n}: invalid YAML for role (fix: restore it from a backup). Nothing was changed."), "{label}: {path}");
                    }
                }
                Outcome::Answer(_) => {}
                // The guard passed; the search view itself may still hand over.
                Outcome::Forward(_) => {
                    assert!(
                        status == 200 && path == "/api/jobs/search",
                        "{label}: {path}"
                    );
                }
            }
        }
    }
}
