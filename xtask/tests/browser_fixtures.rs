//! The browser suite must connect to its own server and preserve seed step boundaries.
#[path = "support/browser.rs"]
mod browser;
use browser::{command, root, run};
use regex::Regex;
use serde_json::json;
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
    let tmp = tempfile::tempdir().unwrap();
    let holder = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = holder.local_addr().unwrap().port();
    let (out, err) = run(&mut serve(tmp.path(), port, false), 60, 1);
    assert!(err.contains("Address already in use"), "{err}");
    assert!(!ready_line(port).is_match(&out));
}

// Instrument the current one-process seed at the CLI boundary. Return observations
// through stderr so the test can check the actual stdout independently.
fn observe(dir: &Path, body: &str) -> (String, String) {
    let probe = format!(
        r#"import sys, os, json, runpy
from pathlib import Path
from careerbrew import cli
seed = runpy.run_path(sys.argv[1])
cb = seed['cb']
{body}"#
    );
    run(
        python(dir)
            .env("CAREERBREW_NOW", "2026-10-19T09:00")
            .args(["-c", &probe])
            .arg(root().join("tests/e2e/web_seed.py"))
            .arg(dir),
        60,
        0,
    )
}

#[test]
fn seed_stops_on_failure_and_restores_environment_and_input() {
    let tmp = tempfile::tempdir().unwrap();
    let (out, err) = observe(
        tmp.path(),
        r#"seen = []
def record(argv):
    seen.append([argv, sys.stdin.read(), os.environ["CAREERBREW_NOW"]])
    print("seeded 3 tasks")
    return 2 if argv == ["jobs","strategy"] else 0
cli.main = record
cb("work","task","x")
cb("work","feed","add","-",stdin='{"id": "x"}\n', CAREERBREW_NOW="2026-10-18T17:00")
cb("day","log")
restored = sys.stdin is sys.__stdin__
try:
    cb("jobs","strategy")
except SystemExit as exc:
    print(json.dumps([seen,restored,str(exc)]),file=sys.stderr)"#,
    );
    assert!(out.is_empty());
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&err).unwrap(),
        json!([
            [
                [["work", "task", "x"], "", "2026-10-19T09:00"],
                [
                    ["work", "feed", "add", "-"],
                    "{\"id\": \"x\"}\n",
                    "2026-10-18T17:00"
                ],
                [["day", "log"], "", "2026-10-19T09:00"],
                [["jobs", "strategy"], "", "2026-10-19T09:00"]
            ],
            true,
            "web seed: `careerbrew jobs strategy` exited 2"
        ])
    );
}

#[test]
fn moving_asks_preserves_elapsed_workdays_and_local_time() {
    let tmp = tempfile::tempdir().unwrap();
    fs::write(
        tmp.path().join("asks.jsonl"),
        r#"{"id": "a", "at": "2026-10-15T16:30:00"}
{"id": "b", "at": "2026-10-19T08:15:00"}
"#,
    )
    .unwrap();
    let (out, _) = observe(
        tmp.path(),
        r#"print(seed["moved_asks"](Path(sys.argv[2]) / "asks.jsonl", seed["date"](2026,10,21)),end="")"#,
    );
    assert_eq!(
        out,
        r#"{"id": "a", "at": "2026-10-19T16:30:00"}
{"id": "b", "at": "2026-10-21T08:15:00"}
"#
    );
}

#[test]
fn native_readiness_requires_the_expected_front_and_handler() {
    for port in [8799, 8798] {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        fs::write(dir.join(".synthetic.careerbrew-test-owner"), "").unwrap();
        let front = dir.join("front.py");
        fs::write(
            &front,
            format!(
                r#"import sys, time
from pathlib import Path
print("careerbrew web app (native): http://127.0.0.1:{port}/", flush=True)
while not Path(sys.argv[1]).exists():
    time.sleep(0.05)
"#
            ),
        )
        .unwrap();
        let (out, err) = observe(
            dir,
            r#"from careerbrew import server
root=Path(sys.argv[2])
checked=root / "handler-checked"
serve=seed["serve_seeded_native"]
serve.__globals__["cb"]=lambda *_: None
os.environ["CAREERBREW_SERVE_TOKEN"]="probe"
server.serve_command=lambda _: ([sys.executable,str(root / "front.py"),str(checked)], {})
def ping(port,token):
    if (port,token)!=(8799,"probe"):
        raise AssertionError("wrong handler")
    checked.touch()
    return True
server._ping=ping
try:
    result=serve(8799)
except SystemExit as exc:
    result=str(exc)
print(json.dumps(result),file=sys.stderr)"#,
        );
        let result: serde_json::Value = serde_json::from_str(&err).unwrap();
        if port == 8799 {
            assert_eq!(result, json!(0));
            assert!(ready_line(8799).is_match(&out));
            assert!(dir.join("handler-checked").exists());
        } else {
            assert!(result
                .as_str()
                .unwrap()
                .contains("did not announce its own port"));
            assert!(out.is_empty());
            assert!(!dir.join("handler-checked").exists());
        }
    }
}

#[test]
fn web_seed_refuses_an_unmarked_home_before_any_write() {
    for entry in ["python", "native", "next-step", "shell"] {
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
            let mut seed = python(dir);
            seed.args(["-I", "-B"])
                .arg(root().join("tests/e2e/web_seed.py"));
            if entry == "native" {
                seed.args(["--serve-native", "8799"]);
            } else if entry == "next-step" {
                seed.env("CAREERBREW_NEXT_STEP_DAY", "2026-10-19")
                    .arg("--next-step");
            } else {
                seed.arg(root().join("tests/fixtures"));
            }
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
