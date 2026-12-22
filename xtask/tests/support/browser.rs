//! Per-test homes and bounded output capture for browser harness subprocesses.
use std::{
    io::{Read, Seek},
    os::unix::process::CommandExt,
    path::Path,
    process::{Child, Command, Stdio},
    time::Duration,
};
use wait_timeout::ChildExt;

pub fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap()
}

pub fn command(home: &Path, program: &str) -> Command {
    let mut cmd = Command::new(program);
    cmd.current_dir(root())
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap())
        .env("TMPDIR", home)
        .env("HOME", home)
        .env("CAREERBREW_HOME", home.join("synthetic"))
        .env("CAREERBREW_KEY_FILE", home.join("key"))
        .env("CAREERBREW_EVENTS", "off")
        .env("CAREERBREW_LLM", "off")
        .env("CAREERBREW_EXTRA_KNOWLEDGE", "0")
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .stdin(Stdio::null());
    cmd
}

// Each command owns a fresh group. An early exit can leave servers behind
// even when the leader exits successfully. Clean up before reading output.
struct FixtureGroup(Child);

impl Drop for FixtureGroup {
    fn drop(&mut self) {
        // SAFETY: process_group(0) set the group ID to this child's PID.
        // The group may already be empty. Never signal the harness group.
        let group = self.0.id() as libc::pid_t;
        if group > 1 {
            unsafe { libc::killpg(group, libc::SIGKILL) };
        }
        let _ = self.0.wait();
    }
}

// Large story errors and process diagnostics can fill both pipes before wait.
pub fn run(cmd: &mut Command, seconds: u64, expected: i32) -> (String, String) {
    let mut stdout = tempfile::tempfile().unwrap();
    let mut stderr = tempfile::tempfile().unwrap();
    let mut group = FixtureGroup(
        cmd.process_group(0)
            .stdout(stdout.try_clone().unwrap())
            .stderr(stderr.try_clone().unwrap())
            .spawn()
            .unwrap(),
    );
    // The shared runner can suspend the entire process tree. Charge at
    // most one short wait for a suspension, preserving the active budget.
    let status =
        (0..seconds * 10).find_map(|_| group.0.wait_timeout(Duration::from_millis(100)).unwrap());
    drop(group);
    let Some(status) = status else {
        panic!("browser fixture timed out after {seconds}s");
    };
    let [out, err] = [&mut stdout, &mut stderr].map(|file| {
        file.rewind().unwrap();
        let mut text = String::new();
        file.read_to_string(&mut text).unwrap();
        text
    });
    let tail = err.lines().rev().take(6).collect::<Vec<_>>();
    assert_eq!(status.code(), Some(expected), "{tail:?}");
    (out, err)
}
