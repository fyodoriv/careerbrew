//! #704: reading a helper's outputs ends at the helper's time limit.

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn shell(script: &str) -> Command {
    let mut command = Command::new("/bin/sh");
    command
        .args(["-c", script, "sh"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command
}

#[test]
fn a_child_that_keeps_an_output_open_ends_at_the_limit() {
    let folder = std::env::temp_dir().join(format!("capture-704-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    for (name, script) in [
        (
            "out",
            "sleep 60 2>/dev/null & echo $! > \"$1\"; echo started",
        ),
        (
            "err",
            "sleep 60 >/dev/null & echo $! > \"$1\"; echo started",
        ),
    ] {
        let pid = folder.join(name);
        let start = Instant::now();
        let mut child = shell(script).arg(&pid).spawn().unwrap();
        let result =
            careerbrew_vault::capture::read_within(&mut child, start + Duration::from_secs(2));
        let elapsed = start.elapsed();
        let left = std::fs::read_to_string(&pid).unwrap();
        let killed = Command::new("/bin/kill").arg(left.trim()).status().unwrap();
        assert!(result.unwrap().is_none(), "{name}");
        assert!(elapsed < Duration::from_secs(10), "{name}: {elapsed:?}");
        assert!(killed.success(), "{name}: the sleeping process was gone");
    }
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn both_outputs_larger_than_a_pipe_and_the_exit_code_are_kept() {
    let script = "head -c 200000 /dev/zero; head -c 100000 /dev/zero >&2; exit 3";
    let mut child = shell(script).spawn().unwrap();
    let done = careerbrew_vault::capture::read_within(
        &mut child,
        Instant::now() + Duration::from_secs(30),
    )
    .unwrap()
    .unwrap();
    assert_eq!(done.status.code(), Some(3));
    assert_eq!(done.stdout.len(), 200_000);
    assert_eq!(done.stderr.len(), 100_000);
}

#[test]
fn endless_output_ends_at_the_byte_limit_before_the_time_limit() {
    use careerbrew_vault::capture::{read_capped, Capped};
    let start = Instant::now();
    let mut child = shell("exec cat /dev/zero").spawn().unwrap();
    let done = read_capped(&mut child, start + Duration::from_secs(30), 1 << 20).unwrap();
    assert!(matches!(done, Capped::TooMuch));
    assert!(start.elapsed() < Duration::from_secs(20));
    assert!(child.try_wait().unwrap().is_some(), "the child was left");

    let mut child = shell("echo short").spawn().unwrap();
    let done = read_capped(
        &mut child,
        Instant::now() + Duration::from_secs(30),
        1 << 20,
    );
    assert!(matches!(done.unwrap(), Capped::Ended(done) if done.stdout == b"short\n"));
}

#[test]
fn the_two_streams_share_one_byte_limit() {
    use careerbrew_vault::capture::{read_capped, Capped};
    let mut child = shell("head -c 700000 /dev/zero; head -c 700000 /dev/zero >&2")
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    let done = read_capped(&mut child, deadline, 1 << 20).unwrap();
    assert!(matches!(done, Capped::TooMuch));
}
