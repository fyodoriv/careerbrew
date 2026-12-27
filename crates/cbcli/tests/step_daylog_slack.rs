//! `GET /api/daylog` says Slack is connected when the user's own source files
//! name it, as Python does (#2243).
mod common;
#[allow(dead_code)]
#[path = "common/oracle.rs"]
mod oracle;

use common::{base, native_checkout, repo, restore, strict, Home, Setup};
use oracle::prepare_setup;
use serde_json::Value;
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Command, Stdio};

const NOW: &str = "2026-11-20T09:00:00";
const TOKEN: &str = "synthetic-token";
const SERVE: &str = "import sys\nfrom careerbrew import server\ns = server.make_server(0, sys.argv[1])\nprint(s.server_address[1], flush=True)\ns.serve_forever()\n";

const PLAIN: (&str, &str) = (".plaintext", "");
const SETTINGS: (&str, &str) = (
    "settings.yaml",
    "timezone: Etc/UTC\npm_send_via: slack\npm_slack: '#synthetic'\n",
);

const HOMES: &[Setup] = &[
    Setup {
        id: "own-connector",
        cli: &[],
        files: &[
            PLAIN,
            SETTINGS,
            (
                "work/connectors.yaml",
                "connectors:\n- kind: slack\n  token: env:SYNTHETIC_SLACK_REF\n",
            ),
        ],
    },
    Setup {
        id: "own-source",
        cli: &[],
        files: &[
            PLAIN,
            SETTINGS,
            ("work/sources.yaml", "sources:\n- kind: slack\n"),
        ],
    },
    Setup {
        id: "other-connector",
        cli: &[],
        files: &[
            PLAIN,
            SETTINGS,
            ("work/connectors.yaml", "connectors:\n- kind: github\n"),
        ],
    },
    Setup {
        id: "empty-sources-map",
        cli: &[],
        files: &[
            PLAIN,
            SETTINGS,
            ("work/sources.yaml", "sources: {}\n"),
            (
                "work/connectors.yaml",
                "connectors:\n- kind: slack\n  token: env:SYNTHETIC_SLACK_REF\n",
            ),
        ],
    },
    Setup {
        id: "no-slack",
        cli: &[],
        files: &[PLAIN, SETTINGS],
    },
];

/// The body of the Python handler.
fn python_get(home: &Home) -> String {
    let mut cmd = Command::new(repo().join(".venv/bin/python"));
    cmd.args(["-c", SERVE, TOKEN]);
    base(&mut cmd, home);
    let mut child = cmd
        .env("CAREERBREW_NATIVE", "off")
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let port: u16 = line.trim().parse().expect("the handler's port");
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    write!(
        stream,
        "GET /api/daylog HTTP/1.0\r\nHost: 127.0.0.1:{port}\r\nX-Careerbrew-Token: {TOKEN}\r\n\r\n"
    )
    .unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    child.kill().unwrap();
    child.wait().unwrap();
    assert!(answer.starts_with("HTTP/1.0 200"), "{answer}");
    answer.split_once("\r\n\r\n").unwrap().1.to_owned()
}

fn native_get(home: &Home) -> String {
    let mut cmd = Command::new(common::BIN);
    cmd.arg("__web-daylog");
    base(&mut cmd, home);
    let out = cmd.output().unwrap();
    assert_eq!(out.status.code(), Some(0), "handed over");
    String::from_utf8(out.stdout).unwrap()
}

/// The fields of the PM update that name where it goes. The rest of the body
/// holds file times of the real clock.
fn destination(body: &str) -> Value {
    let body: Value = serde_json::from_str(body).unwrap();
    let pm = &body["pm"];
    serde_json::json!({"via": pm["via"], "to": pm["to"], "slack_configured": pm["slack_configured"]})
}

#[test]
fn the_day_log_counts_the_users_own_slack_source() {
    strict(NOW);
    for (setup, connected) in HOMES.iter().zip([true, true, false, true, false]) {
        let mut home = prepare_setup(setup);
        native_checkout(&mut home);
        let start = oracle::start(&home, &["__web-daylog"]);
        let want = oracle::answer(&oracle::next_case(), start, || {
            restore(&home);
            destination(&python_get(&home))
        });
        restore(&home);
        assert_eq!(want["slack_configured"], connected, "{}", setup.id);
        assert_eq!(destination(&native_get(&home)), want, "{}", setup.id);
    }
}
