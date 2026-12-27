//! The browser suite must connect to its own server and preserve seed step boundaries.
#[path = "support/browser.rs"]
mod browser;
use browser::{command, root, run};
use regex::Regex;
use std::{
    fs,
    io::{BufRead, BufReader},
    net::{SocketAddr, TcpListener, TcpStream},
    path::Path,
    process::{Command, Stdio},
    sync::{mpsc, OnceLock},
    thread,
    time::{Duration, Instant},
};

fn python(dir: &Path) -> Command {
    static PYTHON: OnceLock<String> = OnceLock::new();
    let path = PYTHON.get_or_init(|| {
        let out = Command::new("uv")
            .current_dir(root())
            .args([
                "run",
                "--offline",
                "--no-sync",
                "python",
                "-I",
                "-c",
                "import sys; print(sys.executable)",
            ])
            .output()
            .unwrap();
        assert!(out.status.success());
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    });
    command(dir, path)
}

fn ready_line(port: u16) -> Regex {
    let config = include_str!("../../web/playwright.config.ts");
    let server = Regex::new(r"(?s)webServer: \[?\{(.*?)\n  \},")
        .unwrap()
        .captures(config)
        .unwrap();
    let block = &server[1];
    assert!(block.contains("wait: { stdout:"));
    assert!(!block.contains("url:") && !block.contains("port:"));
    let pattern = block
        .split_once("wait: { stdout: new RegExp(`")
        .unwrap()
        .1
        .split_once("`) }")
        .unwrap()
        .0;
    Regex::new(
        &pattern
            .replace("${PORT}", &port.to_string())
            .replace("\\\\", "\\"),
    )
    .unwrap()
}

fn serve(dir: &Path, port: u16, built: bool) -> Command {
    let dist = dir.join("dist");
    fs::create_dir(&dist).unwrap();
    if built {
        fs::write(dist.join("index.html"), "<!doctype html>").unwrap();
    }
    let mut cmd = python(dir);
    let entry = r#"import sys
from pathlib import Path
from careerbrew import cli, server
server.DIST = Path(sys.argv[1])
sys.exit(cli.main(sys.argv[2:]))"#;
    cmd.env("CAREERBREW_SERVE_TOKEN", "synthetic-test-only")
        .args(["-c", entry])
        .arg(dist)
        .args(["serve", "--port", &port.to_string()]);
    cmd
}

#[test]
fn server_is_ready_only_when_listening_even_if_web_build_is_missing() {
    // Retired with Python (#304): it runs `careerbrew serve`.
    if careerbrew_xtask::project::retired_here() {
        return;
    }
    for built in [true, false] {
        let tmp = tempfile::tempdir().unwrap();
        let addr = TcpListener::bind(("127.0.0.1", 0))
            .unwrap()
            .local_addr()
            .unwrap();
        let pattern = ready_line(addr.port());
        let mut child = serve(tmp.path(), addr.port(), built)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        let (tx, rx) = mpsc::channel();
        let reader = thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        let result = connect_when_ready(addr, &pattern, &rx);
        let _ = child.kill();
        child.wait().unwrap();
        reader.join().unwrap();
        let first = result.unwrap();
        if !built {
            assert!(first.contains("not built yet"), "{first}");
        }
    }
}

fn connect_when_ready(
    addr: SocketAddr,
    pattern: &Regex,
    lines: &mpsc::Receiver<String>,
) -> Result<String, String> {
    let deadline = Instant::now() + Duration::from_secs(60);
    let mut first = None;
    loop {
        let line = lines
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .map_err(|e| format!("no ready line: {e}"))?;
        first.get_or_insert_with(|| line.clone());
        if pattern.is_match(&line) {
            TcpStream::connect_timeout(&addr, Duration::from_secs(10))
                .map_err(|e| e.to_string())?;
            return Ok(first.unwrap());
        }
    }
}

#[test]
fn occupied_port_never_announces_readiness() {
    // Retired with Python (#304): it runs `careerbrew serve`.
    if careerbrew_xtask::project::retired_here() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let holder = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = holder.local_addr().unwrap().port();
    let (out, err) = run(&mut serve(tmp.path(), port, false), 60, 1);
    assert!(err.contains("Address already in use"), "{err}");
    assert!(!ready_line(port).is_match(&out));
}

/// The launcher runs `careerbrew serve` or the native front, which names itself in its address line.
#[test]
fn the_ready_line_takes_both_servers_on_this_port_only() {
    let pattern = ready_line(8799);
    for line in [
        "careerbrew web app: http://127.0.0.1:8799/ (local)",
        "careerbrew web app (native): http://127.0.0.1:8799/ (sign in)",
    ] {
        assert!(pattern.is_match(line), "{line}");
    }
    assert!(!pattern.is_match("careerbrew web app (native): http://127.0.0.1:8798/"));
}

#[test]
fn web_seed_refuses_an_unmarked_home_before_any_write() {
    for entry in ["next-step", "shell", "web-seed"] {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let records = dir.join("synthetic");
        fs::create_dir(&records).unwrap();
        fs::write(records.join("sentinel"), "unchanged").unwrap();
        let mut cmd = if entry == "shell" {
            let mut shell = command(dir, "/bin/bash");
            shell.arg(root().join("tests/e2e/web-seed-and-serve.sh"));
            shell
        } else {
            let mut seed = command(dir, env!("CARGO_BIN_EXE_web-seed"));
            if entry == "next-step" {
                seed.arg("--next-step")
                    .env("CAREERBREW_NEXT_STEP_DAY", "2026-10-19");
            }
            seed.arg(root().join("tests/fixtures"))
                .env("CAREERBREW_NOW", "2026-10-19T09:00");
            seed
        };
        let (_, err) = run(
            cmd.env("CAREERBREW_CLIENT_HOME", dir.join("client"))
                .env("CAREERBREW_TEST_OWNER", "1"),
            15,
            2,
        );
        assert!(err.contains("web seed requires a test home"), "{entry}");
        assert!(!dir.join("client").exists());
        assert!(!dir.join(".synthetic.careerbrew-test-owner").exists());
        assert_eq!(fs::read_dir(&records).unwrap().count(), 1);
        assert_eq!(
            fs::read_to_string(records.join("sentinel")).unwrap(),
            "unchanged"
        );
    }
}

/// The pictures draw the pinned watcher measure; the functional tests keep the measured one.
#[test]
fn only_the_visual_config_asks_for_the_visual_seed() {
    let config = |name: &str| fs::read_to_string(root().join("web").join(name)).unwrap();
    assert!(config("playwright.visual.config.ts").contains(r#"CAREERBREW_VISUAL_SEED: "1""#));
    assert!(!config("playwright.config.ts").contains("CAREERBREW_VISUAL_SEED"));
}
