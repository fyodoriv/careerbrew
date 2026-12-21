#[path = "support/cli_sessions.rs"]
mod cli_sessions;
#[path = "support/synthetic_home.rs"]
mod synthetic_home;
use serde_json::{json, Value};
use std::{
    fs,
    io::Write,
    os::unix::fs::symlink,
    process::{Command, Stdio},
};
use synthetic_home::{fixtures, Home};

fn recorded() -> Value {
    serde_json::from_str(include_str!("fixtures/oracle/synthetic-fixtures.json")).unwrap()
}

#[test]
fn child_shell_disables_downloads_and_drops_gate_settings() {
    let home = Home::new();
    let output = home
        .command("/bin/bash")
        .args([
            "-c",
            r#"printf "%s %s %s %s" "${UV_PYTHON_DOWNLOADS-unset}" "${CHECK_EVALS-unset}" "${BASH_ENV-unset}" "${ENV-unset}""#,
        ])
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(output.stdout, b"never unset unset unset");
}

#[test]
fn isolated_home_profiles_and_deployment() {
    let home = Home::new();
    let root = home.path();
    let output = home.command("env").output().unwrap();
    assert!(output.status.success());
    let env = String::from_utf8(output.stdout).unwrap();
    for key in ["CHECK_EVALS", "BASH_ENV", "ENV", "GH_TOKEN"] {
        assert!(!env.lines().any(|s| s.starts_with(&format!("{key}="))));
    }
    for key in [
        "HOME",
        "CAREERBREW_HOME",
        "CAREERBREW_KEY_FILE",
        "CAREERBREW_CODEX_CONFIG",
        "CAREERBREW_CLAUDE_CONFIG",
        "XDG_STATE_HOME",
    ] {
        assert!(env.contains(&format!("{key}={}/", root.display())));
    }
    let args = ["sync", "--only", "commands"];
    let deploy = |a: &[&str]| {
        home.command("agentbrew")
            .args(a)
            .status()
            .unwrap()
            .code()
            .unwrap()
    };
    assert_eq!(deploy(&["sync"]), 2);
    assert_eq!(deploy(&args), 3);
    fs::write(root.join("Agentfile.yaml"), "").unwrap();
    assert_eq!(deploy(&args), 0);
    let data = home.job_home();
    assert_eq!(
        fs::read_dir(data.join("career-ops/reports"))
            .unwrap()
            .count(),
        3
    );
    assert!(fs::read_to_string(data.join("profile.yaml"))
        .unwrap()
        .contains("CANARY-PERSON-7Q"));
    let plugin = home.plugin();
    let config = fs::read_to_string(plugin.join("evidence.yaml")).unwrap();
    let sources = careerbrew_setup::value::yaml_read(&config).unwrap();
    let command = &sources["sources"][0];
    assert_eq!(command["kind"], "command");
    let name = command["run"].as_str().unwrap();
    assert_eq!(name, "careerbrew-fixture-tickets");
    let out = home.command(name).current_dir(plugin).output().unwrap();
    let expected = &recorded()["tickets"];
    assert_eq!(json!(out.status.code()), expected["code"]);
    assert_eq!(out.stdout, expected["stdout"].as_str().unwrap().as_bytes());
    assert!(out.stderr.is_empty());
}

#[test]
fn transcripts_and_clicks() {
    let home = Home::new();
    fs::write(home.path().join("speech.txt"), "sample\n").unwrap();
    for audio in ["speech.wav", "uploaded.wav"] {
        let reference = home
            .command(fixtures().join("voice/fake-stt.sh"))
            .arg(audio)
            .output()
            .unwrap();
        assert!(reference.status.success());
        assert_eq!(
            home.command("fake-stt").arg(audio).output().unwrap(),
            reference
        );
    }
    for tool in ["alerter", "terminal-notifier"] {
        let oracle = home.path().join(tool);
        symlink(fixtures().join("notifier/fake-notifier.sh"), &oracle).unwrap();
        for click in ["", "Open", "execute"] {
            let run = |native| {
                let log = home.path().join("notify.log");
                fs::write(&log, "").unwrap();
                let out = home
                    .command(if native {
                        home.path().join("bin").join(tool)
                    } else {
                        oracle.clone()
                    })
                    .env("FAKE_NOTIFIER_CLICK", click)
                    .args(["-message", "hello world", "-execute", "echo clicked"])
                    .output()
                    .unwrap();
                assert!(out.status.success());
                (out, fs::read(log).unwrap())
            };
            assert_eq!(run(true), run(false));
        }
    }
}

#[test]
fn terminal_modes_requests_and_crash() {
    let home = Home::new();
    let cases = recorded();
    for (arg, mode) in [
        ("--login", ""),
        ("--status", ""),
        ("stdio", ""),
        ("stdio", "crash-on-call"),
    ] {
        let log = home.path().join("peer.log");
        fs::write(&log, "").unwrap();
        let mut child = home
            .command("fake-upstream")
            .arg(arg)
            .env("FAKE_LINKEDIN_MODE", mode)
            .env("IMPORT_FROM_BROWSER", "0")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        if arg == "stdio" {
            child
                .stdin
                .take()
                .unwrap()
                .write_all(
                    br#"{"id":1,"method":"initialize"}
{"method":"notifications/initialized"}
{"id":2,"method":"tools/list"}
{"id":3,"method":"unknown"}
{"id":4,"method":"tools/call","params":{"name":"example"}}
"#,
                )
                .unwrap();
        }
        let out = child.wait_with_output().unwrap();
        let expected = &cases[if mode.is_empty() { arg } else { mode }];
        assert_eq!(json!(out.status.code()), expected["code"], "{out:?}");
        assert!(out.stderr.is_empty());
        let stdout = String::from_utf8(out.stdout).unwrap();
        if arg == "stdio" {
            let replies = stdout
                .lines()
                .map(|line| serde_json::from_str::<Value>(line).unwrap())
                .collect::<Vec<_>>();
            let normal = cases["stdio"]["stdout"].as_array().unwrap();
            // A crash stops the peer before it can answer the final call.
            let count = normal.len() - usize::from(mode == "crash-on-call");
            assert_eq!(replies, normal[..count]);
        } else {
            assert_eq!(stdout, expected["stdout"]);
        }
        let events = fs::read_to_string(log)
            .unwrap()
            .lines()
            .map(|l| {
                if l.starts_with("pid ") {
                    "pid".to_owned()
                } else {
                    l.to_owned()
                }
            })
            .collect::<Vec<_>>();
        assert_eq!(json!(events), expected["events"]);
    }
}

#[test]
fn stuck_peer_ignores_term_until_reaped() {
    use std::time::{Duration, Instant};
    let home = Home::new();
    let mut child = home
        .command("fake-upstream")
        .env("FAKE_LINKEDIN_MODE", "ignore-term")
        .stdin(Stdio::null())
        .spawn()
        .unwrap();
    let log = home.path().join("peer.log");
    let start = Instant::now();
    let ready = loop {
        if fs::read_to_string(&log).is_ok_and(|s| s.contains("pid ")) {
            break true;
        }
        if start.elapsed() > Duration::from_secs(10) {
            break false;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    let term = if ready {
        Command::new("kill")
            .args(["-TERM", &child.id().to_string()])
            .status()
            .is_ok_and(|s| s.success())
    } else {
        false
    };
    std::thread::sleep(Duration::from_millis(50));
    let alive = child.try_wait().unwrap().is_none();
    let _ = child.kill();
    child.wait().unwrap();
    assert!(ready && term && alive);
}
