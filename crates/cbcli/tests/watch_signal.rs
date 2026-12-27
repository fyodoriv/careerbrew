//! A control signals only the live loop, the pid in the file that the loop
//! keeps locked (#1498). The signals are real and go to children of the test.
use careerbrew_workexec::watch::{signal_loop, LOOP_LOCK};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdout, Command, Stdio};

/// A child that names SIGUSR1 when it gets one, and ends on a line of input.
struct Listener(Child, BufReader<ChildStdout>);

impl Listener {
    fn new() -> Self {
        let mut child = Command::new("/bin/sh")
            .args([
                "-c",
                "trap 'echo usr1' USR1 USR2 TERM; echo ready; read x; echo end",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut out = BufReader::new(child.stdout.take().unwrap());
        let mut line = String::new();
        out.read_line(&mut line).unwrap();
        assert_eq!(line, "ready\n");
        Listener(child, out)
    }

    /// A signal sent before this call reaches the child before the line.
    fn heard(&mut self) -> bool {
        // A shell whose `read` the signal ended is already gone, so this may fail.
        let _ = self.0.stdin.take().unwrap().write_all(b"\n");
        let mut said = String::new();
        self.1.read_to_string(&mut said).unwrap();
        assert!(said.ends_with("end\n"), "{said:?}");
        said.contains("usr1")
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn wake(home: &Path) {
    signal_loop(home, |pid| {
        let status = Command::new("/bin/kill")
            .args(["-s", "USR1", &pid.to_string()])
            .status()
            .unwrap();
        assert!(status.success());
    });
}

/// A home whose `watch.json` names `pid`, with the watcher lock held.
fn home(pid: u32) -> (tempfile::TempDir, std::fs::File) {
    let home = tempfile::tempdir().unwrap();
    let day = home.path().join("day");
    std::fs::create_dir(&day).unwrap();
    let state = format!("{{\"state\": \"on\", \"pid\": {pid}}}");
    std::fs::write(day.join("watch.json"), state).unwrap();
    let watcher = std::fs::File::create(day.join("watch.lock")).unwrap();
    watcher.lock().unwrap();
    (home, watcher)
}

#[test]
fn only_the_live_loop_gets_the_signal() {
    let (mut live, mut other) = (Listener::new(), Listener::new());
    let (home, _watcher) = home(other.0.id());
    let path = home.path().join(LOOP_LOCK);
    std::fs::write(&path, live.0.id().to_string()).unwrap();
    let held = std::fs::File::open(&path).unwrap();
    held.lock().unwrap();
    wake(home.path());
    assert!(live.heard());
    assert!(!other.heard(), "the pid in watch.json got a signal");
}

#[test]
fn without_a_held_loop_file_no_pid_gets_a_signal() {
    // An older watcher has no loop file, a killed loop leaves a free one, and
    // a folder in its place names nobody.
    for case in ["none", "left over", "folder"] {
        let mut other = Listener::new();
        let (home, _watcher) = home(other.0.id());
        let path = home.path().join(LOOP_LOCK);
        match case {
            "left over" => std::fs::write(&path, other.0.id().to_string()).unwrap(),
            "folder" => std::fs::create_dir(&path).unwrap(),
            _ => {}
        }
        if case == "folder" {
            wake(home.path());
        } else {
            std::fs::write(home.path().join(".plaintext"), "").unwrap();
            for action in ["pause", "resume", "reload"] {
                let output = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
                    .env_clear()
                    .env("HOME", home.path())
                    .env("CAREERBREW_HOME", home.path())
                    .env("CAREERBREW_NATIVE_PYTHON", "/nonexistent/python")
                    .env("DO_NOT_TRACK", "1")
                    .args(["day", "watch", action])
                    .output()
                    .unwrap();
                assert!(output.status.success(), "{action}: {output:?}");
                if action == "reload" {
                    assert!(
                        String::from_utf8_lossy(&output.stdout).contains("watcher asked"),
                        "{output:?}"
                    );
                }
            }
        }
        assert!(!other.heard(), "{case}");
    }
}
