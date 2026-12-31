//! Exercise the real installer with a disposable terminal and a recording CLI.
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::{fs::PermissionsExt, net::UnixStream},
    },
    path::Path,
    process::{Command, Stdio},
    ptr,
    time::{Duration, Instant},
};
use wait_timeout::ChildExt;

fn installer(root: &Path, current: &str) -> Command {
    fs::create_dir(root.join("scripts")).unwrap();
    for name in ["scripts/install.sh", "scripts/telemetry-install.sh"] {
        fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(name),
            root.join(name),
        )
        .unwrap();
    }
    for name in ["git", "uv", "careerbrew"] {
        let file = root.join(name);
        fs::write(
            &file,
            r#"#!/bin/sh
echo "$*" >> calls
if [ "$1 $2" = "machine show" ]; then echo "role: $CURRENT label: -"; fi
"#,
        )
        .unwrap();
        fs::set_permissions(file, fs::Permissions::from_mode(0o700)).unwrap();
    }
    // Only a saved role is kept. This text has no role line, so the program must read it.
    if current != "personal" {
        fs::create_dir(root.join("private")).unwrap();
        fs::write(root.join("private/machine.yaml"), "synthetic sealed file\n").unwrap();
    }
    let mut cmd = Command::new("/bin/bash");
    cmd.current_dir(root)
        .arg("scripts/install.sh")
        .env_clear()
        .env("HOME", root)
        .env("PATH", format!("{}:/usr/bin:/bin", root.display()))
        .env("CAREERBREW_BIN", root.join("careerbrew"))
        .env("CURRENT", current)
        .env("SETUP_SKIP_DEPS", "1")
        .env("HW_ARCH", "x86_64");
    cmd
}

fn terminal_pair() -> (File, File) {
    let (mut master, mut slave) = (-1, -1);
    // SAFETY: openpty writes two distinct descriptors on success. The optional
    // name, settings and window size pointers may all be null.
    let rc = unsafe {
        libc::openpty(
            &mut master,
            &mut slave,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
        )
    };
    assert_eq!(rc, 0, "{}", io::Error::last_os_error());
    // SAFETY: each descriptor has exactly one File owner from this point.
    let pair = unsafe { (File::from_raw_fd(master), File::from_raw_fd(slave)) };
    for fd in [&pair.0, &pair.1] {
        // SAFETY: the borrow keeps fd live throughout fcntl.
        assert_eq!(
            unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) },
            0
        );
    }
    pair
}

fn read_until(master: &mut File, buf: &mut [u8], deadline: Instant) -> io::Result<usize> {
    let mut poll = libc::pollfd {
        fd: master.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    let ms = deadline
        .saturating_duration_since(Instant::now())
        .as_millis() as i32;
    // SAFETY: poll has one writable entry and master stays open during the call.
    match unsafe { libc::poll(&mut poll, 1, ms) } {
        -1 => Err(io::Error::last_os_error()),
        0 => Err(io::ErrorKind::TimedOut.into()),
        _ => master.read(buf),
    }
}

fn converse<T: Write>(
    mut master: T,
    answer: &str,
    mut read: impl FnMut(&mut T, &mut [u8]) -> io::Result<usize>,
    wait: impl FnOnce() -> i32,
) -> (String, i32) {
    let mut output = Vec::new();
    let mut sent = false;
    let mut buf = [0; 1024];
    loop {
        match read(&mut master, &mut buf) {
            Ok(0) => break,
            Err(e) if e.raw_os_error() == Some(libc::EIO) => break,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => {
                drop(master);
                wait();
                panic!("terminal read failed: {e}")
            }
            Ok(n) => output.extend_from_slice(&buf[..n]),
        }
        if !sent && String::from_utf8_lossy(&output).contains("Which machine is this?") {
            writeln!(master, "{answer}").unwrap();
            sent = true;
        }
    }
    drop(master);
    (String::from_utf8_lossy(&output).into_owned(), wait())
}

#[test]
fn terminal_sets_or_preserves_the_role_and_refuses_unknown_answers() {
    for (current, answer, expected, message) in [
        (
            "personal",
            "Corporate",
            0,
            "Which machine is this? personal",
        ),
        ("corporate", "", 0, "installed (corporate)"),
        (
            "personal",
            "work",
            2,
            "unknown role work: use personal or corporate (or pass --role)",
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let (master, slave) = terminal_pair();
        let mut child = installer(dir.path(), current)
            .stdin(slave.try_clone().unwrap())
            .stdout(slave.try_clone().unwrap())
            .stderr(slave)
            .spawn()
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(30);
        let (out, code) = converse(
            master,
            answer,
            |fd, buf| read_until(fd, buf, deadline),
            || {
                let Some(status) = child
                    .wait_timeout(deadline.saturating_duration_since(Instant::now()))
                    .unwrap()
                else {
                    child.kill().unwrap();
                    child.wait().unwrap();
                    panic!("installer timed out");
                };
                status.code().unwrap()
            },
        );
        assert_eq!(code, expected, "{out}");
        assert!(
            out.contains(message) && out.contains(&format!("[{current}]")),
            "{out}"
        );
        // No file: the installer stopped before it called a program.
        let calls = fs::read_to_string(dir.path().join("calls")).unwrap_or_default();
        if code == 0 {
            assert!(calls.lines().any(|s| s == "machine set corporate"));
        } else {
            assert!(!calls.contains("machine set"));
        }
    }
}

/// A socket pair whose second end stops a read after 60 seconds.
/// Set the limit now: macOS refuses it after the other end closes.
fn timed_pair() -> (UnixStream, UnixStream) {
    let (owned, peer) = UnixStream::pair().unwrap();
    peer.set_read_timeout(Some(Duration::from_secs(60)))
        .unwrap();
    (owned, peer)
}

/// Only a close of every copy of the other end gives end of stream.
/// A test on another thread that starts a program holds such a copy between
/// fork and exec, so wait for the end of the stream; do not look once.
/// The time limit only stops a test whose descriptor stays open.
fn assert_end_of_stream(peer: &mut UnixStream) {
    assert_eq!(peer.read(&mut [0]).unwrap(), 0);
}

#[test]
fn a_copy_of_the_terminal_that_closes_late_still_gives_end_of_stream() {
    let (owned, mut peer) = timed_pair();
    let copy = owned.try_clone().unwrap();
    drop(owned);
    // One look while the copy is open, as the old check did: no end yet.
    peer.set_nonblocking(true).unwrap();
    assert_eq!(
        peer.read(&mut [0]).unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
    peer.set_nonblocking(false).unwrap();
    let later = std::thread::spawn(move || drop(copy));
    assert_end_of_stream(&mut peer);
    later.join().unwrap();
}

#[test]
fn eof_and_eio_close_only_the_owned_terminal_before_wait() {
    for status in [0, 17] {
        let (owned, mut peer) = timed_pair();
        let (mut reader, mut writer) = UnixStream::pair().unwrap();
        peer.write_all(b"synthetic terminal output\n").unwrap();
        peer.shutdown(std::net::Shutdown::Write).unwrap();
        let mut reads = 0;
        let (out, code) = converse(
            owned,
            "unused",
            |fd, buf| {
                reads += 1;
                if reads == 2 && status == 17 {
                    return Err(io::Error::from_raw_os_error(libc::EIO));
                }
                fd.read(buf)
            },
            || {
                assert_end_of_stream(&mut peer);
                status
            },
        );
        assert_eq!(reads, 2);
        assert_eq!(out, "synthetic terminal output\n");
        assert_eq!(code, status);
        writer.write_all(b"sentinel").unwrap();
        let mut buf = [0; 8];
        reader.read_exact(&mut buf).unwrap();
        assert_eq!(&buf, b"sentinel");
    }
}

#[test]
fn unattended_install_and_playbook_include_feedback() {
    let repo = regex::Regex::new(r"github\.com/([\w-]+/careerbrew)")
        .unwrap()
        .captures(include_str!("../../README.md"))
        .unwrap();
    let report = format!("agentbrew report --repo {}", &repo[1]);
    let guide = include_str!("../../INSTALL.md");
    for part in [
        "## 2. Explain the plan",
        "## 3. Ask for preferences",
        "--role personal|corporate",
        &report,
        "agentbrew contribute",
    ] {
        assert!(guide.contains(part), "{part}");
    }
    for bad_option in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let mut cmd = installer(dir.path(), "personal");
        if bad_option {
            cmd.arg("--nope");
        }
        let mut child = cmd
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        if child
            .wait_timeout(Duration::from_secs(60))
            .unwrap()
            .is_none()
        {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("unattended installer timed out");
        }
        let result = child.wait_with_output().unwrap();
        if bad_option {
            assert_eq!(result.status.code(), Some(2));
            assert!(String::from_utf8_lossy(&result.stderr).contains("unknown option --nope"));
        } else {
            assert!(result.status.success(), "{result:?}");
            let out = String::from_utf8_lossy(&result.stdout);
            assert!(!out.contains("Which machine is this?"));
            assert!(!fs::read_to_string(dir.path().join("calls"))
                .unwrap()
                .contains("machine set"));
            assert!(
                out.contains(&report) && out.contains("agentbrew contribute"),
                "{out}"
            );
        }
    }
}
