//! The terminal prompts of `connect` and a relative memory folder, without
//! Python (#2099): synthetic homes, a fake `security`, no network.
mod port_home;
use port_home::{Home, BIN};
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const NOW: &str = "2026-10-20T09:00:00";
const TOKEN: &str = "synthetic-typed-token";

fn terminal() -> (File, File) {
    let (mut master, mut slave) = (-1, -1);
    // SAFETY: both descriptors are writable; default terminal settings.
    let opened = unsafe {
        libc::openpty(
            &mut master,
            &mut slave,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    assert_eq!(opened, 0, "{}", std::io::Error::last_os_error());
    // SAFETY: openpty returned two fresh descriptors.
    unsafe { (File::from_raw_fd(master), File::from_raw_fd(slave)) }
}

/// A `security` that keeps the one command line it is given.
fn fake_security(home: &Home) -> String {
    let bin = home.base.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let tool = bin.join("security");
    let kept = home.base.join("security.txt");
    std::fs::write(
        &tool,
        format!(
            "#!/bin/sh\nIFS= read -r line\nprintf '%s' \"$line\" > '{}'\n",
            kept.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
    format!("{}:/usr/bin:/bin", bin.display())
}

/// Run on a controlling terminal: type `lines`, then the token once the
/// prompt has turned the echo off.
fn connect(home: &Home, args: &[&str], lines: &str) -> (i32, String) {
    let path = fake_security(home);
    let (mut master, slave) = terminal();
    let mut command = Command::new(BIN);
    command
        .args(args)
        .env_clear()
        .env("PATH", path)
        .env("HOME", &home.base)
        .env("USER", "synth-user")
        .env("TZ", "UTC")
        .env("CAREERBREW_HOME", &home.data)
        .env("CAREERBREW_NOW", NOW)
        .env("CAREERBREW_HTTP_FIXTURES", home.base.join("http"))
        .env("DO_NOT_TRACK", "1")
        .stdin(slave.try_clone().unwrap())
        .stdout(slave.try_clone().unwrap())
        .stderr(Stdio::from(slave.try_clone().unwrap()));
    // SAFETY: only async-signal-safe calls, to give the child its terminal.
    unsafe {
        command.pre_exec(|| {
            if libc::setsid() < 0 || libc::ioctl(0, libc::TIOCSCTTY as _, 0) < 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let mut child = command.spawn().unwrap();
    drop(command);
    master.write_all(lines.as_bytes()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        // SAFETY: tcgetattr initializes the termios of the open terminal.
        let mut attrs = unsafe { std::mem::zeroed::<libc::termios>() };
        assert_eq!(unsafe { libc::tcgetattr(slave.as_raw_fd(), &mut attrs) }, 0);
        if attrs.c_lflag & libc::ECHO == 0 {
            master.write_all(format!("{TOKEN}\n").as_bytes()).unwrap();
            break;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            panic!("no hidden token prompt");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    drop(slave);
    let mut output = Vec::new();
    // Linux reports EIO once the child has closed the terminal.
    let _ = master.read_to_end(&mut output);
    let code = child.wait().unwrap().code().unwrap_or(-1);
    (code, String::from_utf8_lossy(&output).replace("\r\n", "\n"))
}

#[test]
fn a_terminal_asks_for_the_missing_fields_and_the_token() {
    let home = Home::new(&[]);
    let (code, out) = connect(
        &home,
        &["connect", "jira", "--no-verify"],
        "https://example.atlassian.net\nyou@example.com\n",
    );
    assert_eq!(code, 0, "{out}");
    for text in [
        "1. Create a jira token:",
        "2. base url: ",
        "2. email: ",
        "3. Paste the jira token (input hidden): ",
        "connector jira saved with secret reference keychain",
    ] {
        assert!(out.contains(text), "{text}: {out}");
    }
    assert!(!out.contains(TOKEN), "{out}");
    let saved = home.read("work/connectors.yaml");
    assert_eq!(
        saved,
        "connectors:\n- kind: jira\n  base_url: https://example.atlassian.net\n  email: you@example.com\n  token: keychain:careerbrew.jira\n"
    );
    let kept = std::fs::read_to_string(home.base.join("security.txt")).unwrap();
    assert_eq!(
        kept,
        format!("add-generic-password -U -s careerbrew.jira -a synth-user -w {TOKEN}")
    );
}

#[test]
fn a_typed_token_that_fails_the_check_is_not_saved() {
    let home = Home::new(&[]);
    let answers = home.base.join("http/api.github.com");
    std::fs::create_dir_all(&answers).unwrap();
    std::fs::write(answers.join("user.json"), r#"{"__status": 401}"#).unwrap();
    let (code, out) = connect(&home, &["connect", "github"], "synthetic-login\n");
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("2. user: "), "{out}");
    assert!(out.contains("FAIL  "), "{out}");
    assert!(!home.data.join("work/connectors.yaml").exists());
    assert!(!home.base.join("security.txt").exists());
}

#[test]
fn a_relative_memory_folder_is_saved_as_typed() {
    for (typed, saved) in [
        (
            "synthetic-notes/",
            "synthetic-notes/billing-research-log.md",
        ),
        (
            "./synthetic-notes",
            "synthetic-notes/billing-research-log.md",
        ),
    ] {
        let home = Home::new(&[]);
        home.ok(NOW, &["work", "project", "add", "billing"]);
        let folder = home.base.join("here/synthetic-notes");
        std::fs::create_dir_all(&folder).unwrap();
        let out = Command::new(BIN)
            .args(["work", "project", "memory", "billing", typed])
            .current_dir(home.base.join("here"))
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", &home.base)
            .env("CAREERBREW_HOME", &home.data)
            .env("CAREERBREW_NOW", NOW)
            .env("DO_NOT_TRACK", "1")
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(0), "{typed}: {out:?}");
        let ledger = home.read("work/projects.yaml");
        assert!(ledger.contains(&format!("memory: {saved}\n")), "{ledger}");
        assert!(folder.join("billing-research-log.md").is_file(), "{typed}");
    }
}
