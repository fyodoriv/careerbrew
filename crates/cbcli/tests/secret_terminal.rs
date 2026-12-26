//! `secret set` on a controlling terminal (rust-04). It is here and not in
//! `step_rust04.rs`: the recorder takes no platform branch.
#![cfg(target_os = "linux")]
mod common;

use common::*;

/// The typed value. No file of the home may hold it after a run.
const VALUE: &str = "fixture-only-value";

/// Reads the raw bytes of every file under `dir`.
fn assert_value_absent(dir: &std::path::Path) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            assert_value_absent(&path);
        } else {
            let bytes = std::fs::read(&path).unwrap();
            assert!(
                !bytes
                    .windows(VALUE.len())
                    .any(|part| part == VALUE.as_bytes()),
                "the typed value is in {}",
                path.display()
            );
        }
    }
}

/// The clock and the prepared home of `step_rust04.rs`.
const NOW: &str = "2026-11-20T09:00:00";

#[test]
fn secret_set_uses_the_controlling_terminal_without_echoing() {
    use std::io::{Read, Write};
    use std::os::fd::AsRawFd;
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};
    use std::time::Duration;
    use wait_timeout::ChildExt;

    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "interactive-secret",
        cli: &[],
        files: &[(".plaintext", "")],
    });
    fake_tools(
        &mut home,
        &[(
            "security",
            r#"
test "$#" = 1 && test "$1" = "-i" || exit 2
IFS= read -r line || exit 3
test "$line" = "add-generic-password -U -s synth-service -a synth-user -w fixture-only-value"
"#,
        )],
    );
    let args = ["secret", "set", "synth-service"];
    let read_terminal = |mut command: Command, code, answer| {
        common::restore(&home);
        let (mut master, slave) = terminal_pair();
        command
            .env("USER", "synth-user")
            .stdin(slave.try_clone().unwrap())
            .stdout(slave.try_clone().unwrap())
            .stderr(Stdio::from(slave.try_clone().unwrap()));
        // SAFETY: this closure calls only async-signal-safe libc operations on
        // the child's stdin to give it the synthetic terminal.
        unsafe {
            command.pre_exec(|| {
                if libc::setsid() < 0 || libc::ioctl(0, libc::TIOCSCTTY, 0) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let mut child = command.spawn().unwrap();
        drop(command);
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            // SAFETY: tcgetattr initializes the termios for the open PTY.
            let mut attrs = unsafe { std::mem::zeroed::<libc::termios>() };
            assert_eq!(unsafe { libc::tcgetattr(slave.as_raw_fd(), &mut attrs) }, 0);
            if attrs.c_lflag & libc::ECHO == 0 {
                break;
            }
            if std::time::Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                panic!("the secret prompt did not disable terminal echo");
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        master.write_all(b"fixture-only-value\n").unwrap();
        drop(slave);
        let status = child.wait_timeout(Duration::from_secs(5)).unwrap();
        if status.is_none() {
            let _ = child.kill();
            let _ = child.wait();
        }
        assert_eq!(status.and_then(|status| status.code()), Some(code));
        let mut output = String::new();
        if let Err(error) = master.read_to_string(&mut output) {
            assert_eq!(error.raw_os_error(), Some(libc::EIO));
        }
        assert!(output.contains("value for synth-service (input hidden): "));
        assert!(output.contains(answer), "{output:?}");
        assert!(!output.contains(VALUE));
        assert_value_absent(&home.data);
        assert_value_absent(&home.home);
        // The version is no part of this case.
        let events: Vec<_> = std::fs::read_to_string(home.data.join("logs/events.jsonl"))
            .unwrap()
            .lines()
            .map(|row| {
                common::normalize(row)
                    .split_inclusive(';')
                    .filter(|part| !part.starts_with("v\""))
                    .collect::<String>()
            })
            .collect();
        let mut files = Vec::new();
        common::walk(&home.data, &home.data, &mut files);
        files.sort();
        (events, files)
    };

    let check = |code, answer| {
        let mut native = Command::new(BIN);
        base(&mut native, &home);
        native.args(args);
        read_terminal(native, code, answer)
    };
    let (events, files) = check(0, "stored as keychain:synth-service");
    assert_eq!(
        events,
        [r#"command": "secret.set";event": "cli.run";status": "ok";via": "cli";"#]
    );
    assert_eq!(files, [file_line(".plaintext", b"")]);

    let saved = home._dir.path().join("snap/data");
    let plugin = saved.join("plugins/acme");
    std::fs::create_dir_all(&plugin).unwrap();
    let manifest = "name: acme\nversion: '1'\npolicy:\n  secret_backends: [op]\n";
    let lock = r#"{"plugins":{"acme":{}}}"#;
    std::fs::write(plugin.join("careerbrew-plugin.yaml"), manifest).unwrap();
    std::fs::write(saved.join("plugins.lock.json"), lock).unwrap();
    let (events, files) = check(
        2,
        "secret backend keychain is not allowed by plugin policy (allowed: ['op'])",
    );
    assert_eq!(
        events,
        [r#"command": "secret.set";error": "secreterror";event": "cli.error";via": "cli";"#]
    );
    assert_eq!(
        files,
        [
            file_line(".plaintext", b""),
            file_line("plugins.lock.json", lock.as_bytes()),
            file_line("plugins/acme/careerbrew-plugin.yaml", manifest.as_bytes()),
        ]
    );
}
