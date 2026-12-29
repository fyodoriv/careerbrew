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
            let out = command(root, now, tty, &args).output().unwrap();
            let label = format!("{name}, run {nth}");
            let stdout = String::from_utf8(out.stdout).unwrap();
            assert_eq!(json!(out.status.code()), run["code"], "{label}: {stdout}");
            // Intentional difference from Python (#3273): the post may have succeeded.
            if name == "not-json" {
                assert_eq!(stdout, "error: Slack delivery is uncertain. Check the conversation before you send again.\n");
            } else {
                assert_eq!(json!(stdout), run["stdout"], "{label}");
            }
            let mut held = Map::new();
            files(&data, &data, &mut held);
            // Rust alone saves the exact Slack preview (#1766).
            if name.starts_with("preview") {
                let saved: Value = serde_json::from_str(
                    held.remove("day/slack-preview.json")
                        .unwrap()
                        .as_str()
                        .unwrap(),
                )
                .unwrap();
                assert!(saved["to"].is_string() && saved["text"].is_string());
            }
            // #816: the refactor earns quality.
            let expected = run["files"]
                .to_string()
                .replace("closes promotion gap ;", "closes promotion gap quality;");
            assert_eq!(
                Value::Object(held),
                serde_json::from_str::<Value>(&expected).unwrap(),
                "{label}"
            );
            assert_eq!(json!(events(&data)), run["events"], "{label}");
        }
    }
}

fn command(root: &Path, now: &str, tty: bool, args: &[&str]) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"));
    cmd.args(args)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", root.join("home"))
        .env(
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(root.join("data")),
        )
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
        .env("LC_ALL", "C.UTF-8");
    cmd
}

// Intentional difference from Python (#1766). Each command starts a new
// process. The Slack fixture always succeeds, so each post emits one send.
#[test]
fn confirm_only_the_previewed_slack_update() {
    let record: Value = serde_json::from_str(FIXTURE).unwrap();
    let now = record["now"].as_str().unwrap();
    let case = record["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "sent")
        .unwrap();
    for change in [
        "channel",
        "text",
        "subject",
        "edit",
        "damaged",
        "unchanged",
        "direct",
        "next day terminal",
        "next day restricted",
    ] {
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
        let run = |text: &str, yes: bool, tty: bool, code: i32, posts: usize| {
            let mut args = vec!["day", "send"];
            if matches!(change, "text" | "subject") {
                args.extend(["--text", text]);
            }
            if yes {
                args.push("--yes");
            }
            let at = if yes && change.starts_with("next day") {
                "2026-12-01T10:00:00"
            } else {
                now
            };
            let out = command(root, at, tty, &args).output().unwrap();
            let stdout = String::from_utf8(out.stdout).unwrap();
            let count = events(&data)
                .iter()
                .filter(|row| row["event"] == "day.pm.send")
                .count();
            assert_eq!(count, posts, "{change}: {stdout}");
            assert_eq!(out.status.code(), Some(code), "{change}: {stdout}");
            stdout
        };
        let mut text = if matches!(change, "text" | "subject") {
            "Shipped a synthetic change."
        } else {
            "Nothing recorded yet."
        };
        if change != "direct" {
            let preview = run(text, false, true, 2, 0);
            assert!(preview.contains("#synthetic") && preview.contains(text));
        }
        let saved = data.join("day/slack-preview.json");
        if change.starts_with("next day") {
            let answer = run(text, true, change == "next day terminal", 0, 1);
            // The answer names the day when the preview was of another one.
            assert!(
                answer.contains("update of 2026-12-01; your preview was of 2026-11-30"),
                "{answer}"
            );
            assert!(!saved.exists());
            continue;
        }
        match change {
            "channel" => write(&data.join("settings.yaml"), "pm_slack: '#other'\n"),
            "text" => text = "Shipped a different change.",
            "subject" => write(
                &data.join("settings.yaml"),
                "pm_slack: '#synthetic'\npm_report_title: Weekly\n",
            ),
            "edit" => {
                text = "Saved a synthetic edit.";
                write(&data.join("day/pm-2026-11-30.md"), text);
            }
            "damaged" => write(&data.join("day/slack-preview.json"), "{"),
            _ => {}
        }
        if !matches!(change, "unchanged" | "direct") {
            let refusal = run(text, true, true, 2, 0);
            assert!(refusal.contains("careerbrew day send"), "{refusal}");
            assert!(!refusal.contains(text));
            if change == "channel" {
                assert!(
                    refusal.contains("#synthetic") && refusal.contains("#other"),
                    "{refusal}"
                );
            }
            if change == "channel" {
                // A restricted run cannot replace a preview it did not show.
                run(text, false, false, 2, 0);
                let hidden = run(text, true, false, 2, 0);
                assert!(hidden.contains("careerbrew day send"));
                assert!(hidden.contains("owner's terminal"), "{hidden}");
                assert!(!hidden.contains("#synthetic") && !hidden.contains("#other"));
            }
            // A refused confirmation must not become the new preview.
            run(text, true, true, 2, 0);
            assert!(run(text, false, true, 2, 0).contains(text));
        }
        run(text, true, true, 0, 1);
        assert!(
            !saved.exists(),
            "{change}: preview survived a successful post"
        );
        if change == "unchanged" {
            let repeated = run(text, true, true, 2, 1);
            let twice = record["cases"]
                .as_array()
                .unwrap()
                .iter()
                .find(|case| case["name"] == "sent-twice")
                .unwrap();
            assert_eq!(repeated, twice["runs"][1]["stdout"].as_str().unwrap());
        }
    }
}
