//! `day send` on a terminal and with `--yes` (#1589). The runs replay what
//! `tests/oracles/record_day_send.py` saw Python do. Slack is a recorded
//! reply under `CAREERBREW_HTTP_FIXTURES`: no test reaches the network.
//! Synthetic data only.

use serde_json::{json, Map, Value};
use std::path::Path;
use std::process::Command;

const FIXTURE: &str = include_str!("fixtures/day_send.json");

/// Every data file but the event log and the lock files.
fn files(root: &Path, folder: &Path, found: &mut Map<String, Value>) {
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        let name = path.strip_prefix(root).unwrap().to_str().unwrap();
        if path.is_dir() {
            if name != "logs" {
                files(root, &path, found);
            }
        } else if !name.ends_with(".lock") {
            let text = std::fs::read_to_string(&path).unwrap();
            found.insert(name.to_owned(), still(&text).into());
        }
    }
}

/// The random outcome revision, as the recorder hides it.
fn still(text: &str) -> String {
    match text.split_once("\"revision\"") {
        Some((head, tail)) => {
            let open = tail.find('"').unwrap() + 1;
            let close = open + tail[open..].find('"').unwrap();
            format!(
                "{head}\"revision\"{}<random>{}",
                &tail[..open],
                &tail[close..]
            )
        }
        None => text.to_owned(),
    }
}

fn events(root: &Path) -> Vec<Value> {
    let log = std::fs::read_to_string(root.join("logs/events.jsonl")).unwrap_or_default();
    log.lines()
        .map(|line| {
            let mut row: Value = serde_json::from_str(line).unwrap();
            let held = row.as_object_mut().unwrap();
            for name in ["ts", "ms", "v"] {
                held.remove(name);
            }
            row
        })
        .collect()
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

#[test]
fn the_recorded_runs_print_write_and_log_as_python_does() {
    let record: Value = serde_json::from_str(FIXTURE).unwrap();
    let now = record["now"].as_str().unwrap();
    let cases = record["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 14);
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for folder in ["home", "keys", "tmp", "data"] {
            std::fs::create_dir_all(root.join(folder)).unwrap();
        }
        write(
            &root.join("replies/slack.com/api_chat.postMessage.json"),
            case["reply"].as_str().unwrap(),
        );
        let data = root.join("data");
        for (path, text) in case["home"].as_object().unwrap() {
            write(&data.join(path), text.as_str().unwrap());
        }
        let tty = case["tty"].as_bool().unwrap();
        for (nth, run) in case["runs"].as_array().unwrap().iter().enumerate() {
            let args: Vec<&str> = run["args"]
                .as_array()
                .unwrap()
                .iter()
                .map(|arg| arg.as_str().unwrap())
                .collect();
            let out = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
                .args(&args)
                .env_clear()
                .env("PATH", "/usr/bin:/bin")
                .env("HOME", root.join("home"))
                .env("CAREERBREW_HOME", &data)
                .env("TMPDIR", root.join("tmp"))
                .env("CAREERBREW_KEY_FILE", root.join("keys/backup.key"))
                .env("CAREERBREW_HTTP_FIXTURES", root.join("replies"))
                .env("CAREERBREW_EVENTS", "on")
                .env("CAREERBREW_LLM", "off")
                .env("CAREERBREW_NOTIFY", "off")
                .env("CAREERBREW_NOW", now)
                .env("CAREERBREW_NATIVE_STDOUT_TTY", if tty { "1" } else { "0" })
                .env("CB_SYNTH_SLACK", "synthetic")
                .env("DO_NOT_TRACK", "1")
                .env("COLUMNS", "80")
                .env("TZ", "UTC")
                .env("LC_ALL", "C.UTF-8")
                .output()
                .unwrap();
            let label = format!("{name}, run {nth}");
            let stdout = String::from_utf8(out.stdout).unwrap();
            // A second send and a send with no connector are Python's to
            // word: it hands over and writes nothing. In `marked` only the
            // check for an earlier send can stop the post: `marked-again`
            // runs the same home with `--again` and sends.
            if name == "not-connected" || name == "marked" || (name == "sent-twice" && nth == 1) {
                assert_eq!(out.status.code(), Some(64), "{label}: {stdout}");
                assert!(stdout.is_empty(), "{label}: {stdout}");
                let mut held = Map::new();
                files(&data, &data, &mut held);
                if nth == 0 {
                    assert_eq!(
                        json!(held.len()),
                        json!(case["home"].as_object().unwrap().len())
                    );
                    assert!(events(&data).is_empty(), "{label}");
                } else {
                    assert_eq!(Value::Object(held), case["runs"][0]["files"], "{label}");
                }
                continue;
            }
            assert_eq!(json!(out.status.code()), run["code"], "{label}: {stdout}");
            assert_eq!(json!(stdout), run["stdout"], "{label}");
            let mut held = Map::new();
            files(&data, &data, &mut held);
            assert_eq!(Value::Object(held), run["files"], "{label}");
            assert_eq!(json!(events(&data)), run["events"], "{label}");
        }
    }
}
