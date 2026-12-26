//! The test process owns a disposable CLI double and captures the fixture's
//! readiness announcement. The hosted browser checks use the application.
#![cfg(unix)]
use std::{
    fs,
    io::{BufRead, BufReader},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};
use wait_timeout::ChildExt;

const BIN: &str = env!("CARGO_BIN_EXE_live-health-fixture");
const LIMIT: Duration = Duration::from_secs(15);
const APP: &str = r#"#!/bin/sh
set -eu
[ "$CAREERBREW_LLM" = off ] && [ "$CAREERBREW_EVENTS" = off ] && [ "$CAREERBREW_NOTIFY" = off ]
[ -z "${CAREERBREW_NOW:-}" ] && [ -z "${UNRELATED_PARENT_VARIABLE:-}" ]
[ -d "$HOME" ]
printf '%s\n' "$*" >>calls
case "$1" in
  init) exit 0 ;;
  config) [ "$2" = set ]; exit ;;
  serve)
    [ "$*" = 'serve --port 0' ]
    [ -s "$CAREERBREW_HOME/work/standup.json" ]
    [ -s "$CAREERBREW_KEY_FILE" ]
    [ -n "$CAREERBREW_SERVE_TOKEN" ]
    [ ! -f early ] || exit 9
    trap 'exit 0' INT TERM
    echo $$ >pid
    echo 'unrelated startup output'
    echo 'careerbrew web app: http://127.0.0.1:8765/ (local)'
    while :; do sleep 0.1; done ;;
  *) exit 7 ;;
esac
"#;

fn fixture(base: &Path) -> Command {
    let cli = base.join("target/release/careerbrew-native");
    fs::create_dir_all(cli.parent().unwrap()).unwrap();
    fs::create_dir(base.join("scratch")).unwrap();
    fs::write(&cli, APP).unwrap();
    fs::set_permissions(cli, fs::Permissions::from_mode(0o755)).unwrap();
    let mut cmd = Command::new(BIN);
    cmd.current_dir(base)
        .env_clear()
        .env("TMPDIR", base.join("scratch"))
        .env("CAREERBREW_NOW", "inherited")
        .env("UNRELATED_PARENT_VARIABLE", "unexpected")
        .stdin(Stdio::null())
        .stdout(Stdio::piped());
    cmd
}

fn finish(child: &mut std::process::Child) -> bool {
    if let Some(exit) = child.wait_timeout(LIMIT).unwrap() {
        return exit.success();
    }
    child.kill().unwrap();
    child.wait().unwrap();
    panic!("fixture did not exit");
}

fn shutdown(signal: i32) {
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().canonicalize().unwrap();
    let mut child = fixture(&base).spawn().unwrap();
    let output = child.stdout.take().unwrap();
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let _ = tx.send(BufReader::new(output).lines().next());
    });
    let announced = rx.recv_timeout(LIMIT);
    // SAFETY: only the direct fixture child is targeted before reaping.
    unsafe {
        libc::kill(child.id() as i32, signal);
    }
    let ok = finish(&mut child);
    let line = announced.unwrap().unwrap().unwrap();
    let root = PathBuf::from(
        line.strip_prefix("careerbrew live health fixture: http://127.0.0.1:8765/ root=")
            .unwrap(),
    );
    assert!(ok);
    assert!(root.starts_with(base.join("scratch")));
    assert!(!root.exists());
    let calls = fs::read_to_string(base.join("calls")).unwrap();
    let calls = calls.lines().collect::<Vec<_>>();
    assert_eq!(calls.len(), 6);
    assert_eq!(
        &calls[..4],
        [
            "init",
            "config set live_source_max_age_minutes 1",
            "config set feed_tool_sources mcp__pages__*=pagerduty",
            "config set work_start 14:00",
        ]
    );
    assert!(calls[4].starts_with("config set timezone Etc/GMT"));
    assert_eq!(calls[5], "serve --port 0");
    let pid = fs::read_to_string(base.join("pid"))
        .unwrap()
        .trim()
        .parse::<i32>()
        .unwrap();
    // SAFETY: signal zero checks process existence only.
    assert_eq!(unsafe { libc::kill(pid, 0) }, -1);
    assert_eq!(
        std::io::Error::last_os_error().raw_os_error(),
        Some(libc::ESRCH)
    );
}

#[test]
fn interrupt_reaps_server_and_closes_root() {
    shutdown(libc::SIGINT);
}
#[test]
fn terminate_reaps_server_and_closes_root() {
    shutdown(libc::SIGTERM);
}

#[test]
fn early_exit_never_publishes_readiness() {
    let tmp = tempfile::tempdir().unwrap();
    fs::write(tmp.path().join("early"), "").unwrap();
    let mut child = fixture(tmp.path()).spawn().unwrap();
    assert!(!finish(&mut child));
    assert!(BufReader::new(child.stdout.unwrap())
        .lines()
        .next()
        .is_none());
    assert!(fs::read_dir(tmp.path().join("scratch"))
        .unwrap()
        .next()
        .is_none());
}

#[test]
fn a_missing_or_old_program_names_its_path_and_the_build_script() {
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().canonicalize().unwrap();
    let refused = |mut cmd: Command| {
        let output = cmd.stderr(Stdio::piped()).output().unwrap();
        assert!(!output.status.success());
        let text = String::from_utf8(output.stderr).unwrap();
        assert!(text.contains("target/release/careerbrew-native"), "{text}");
        assert!(text.contains("run scripts/build-native.sh"), "{text}");
        text
    };
    let cmd = fixture(&base);
    fs::create_dir(base.join("scripts")).unwrap();
    fs::write(base.join("scripts/build-native.sh"), "exit 1\n").unwrap();
    assert!(refused(cmd).contains("is old or does not run"));
    fs::remove_file(base.join("target/release/careerbrew-native")).unwrap();
    let mut cmd = Command::new(BIN);
    cmd.current_dir(&base).env_clear().stdin(Stdio::null());
    assert!(refused(cmd).contains("no program at"));
}
