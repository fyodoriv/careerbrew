//! A synthetic home for the ported Python cases (#1812): the native binary and
//! the web front read it. No Python runs.
#![allow(dead_code)]
use careerbrew_vault::transfer::Context;
use careerbrew_web::http::Request;
use careerbrew_web::server::{Outcome, State};
use serde_json::Value;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};

pub const BIN: &str = env!("CARGO_BIN_EXE_careerbrew-native");
pub struct Home {
    _dir: tempfile::TempDir,
    scan_repo: Option<PathBuf>,
    pub base: PathBuf,
    pub data: PathBuf,
}

pub type Ran = (i32, String, String);

impl Home {
    pub fn new(files: &[(&str, &str)]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().canonicalize().unwrap();
        let home = Self {
            scan_repo: None,
            data: base.join("data"),
            base,
            _dir: dir,
        };
        home.write(".plaintext", "");
        for (name, text) in files {
            home.write(name, text);
        }
        home
    }

    /// Keep the real Git scan local to this home. Only the commands that
    /// scan use this checkout. Other commands still see the full project.
    pub fn with_scan_repo(files: &[(&str, &str)]) -> Self {
        let mut home = Self::new(files);
        let repo = home.base.join("scan-repo");
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        for name in [
            "Cargo.toml",
            "config/native-routes.txt",
            "knowledge/ladders/generic-swe.yaml",
        ] {
            let path = repo.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::copy(source.join(name), path).unwrap();
        }
        for args in [&["init", "-q"][..], &["add", "-f", "."]] {
            let status = Command::new("git")
                .current_dir(&repo)
                .env_clear()
                .env("HOME", &home.base)
                .env("PATH", "/usr/bin:/bin")
                .args(args)
                .status()
                .unwrap();
            assert!(status.success(), "git {args:?}");
        }
        // Preserve the independent web freshness check outside the index.
        std::os::unix::fs::symlink(source.join("web"), repo.join("web")).unwrap();
        // The new-user role change compares the profile with the shipped examples.
        std::fs::create_dir(repo.join("profile")).unwrap();
        std::os::unix::fs::symlink(
            source.join("profile/examples"),
            repo.join("profile/examples"),
        )
        .unwrap();
        home.scan_repo = Some(repo);
        home
    }
    pub fn write(&self, name: &str, text: &str) {
        let path = self.data.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    pub fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.data.join(name)).unwrap()
    }
    pub(super) fn command(&self, now: &str, envs: &[(&str, &str)], args: &[&str]) -> Command {
        // An empty `now` leaves the clock unset.
        // A checkup on a Mac asks `sysctl` for the hardware, which is in `/usr/sbin`.
        let path = if cfg!(target_os = "macos") && matches!(args, ["checkup", ..]) {
            "/usr/bin:/bin:/usr/sbin"
        } else {
            "/usr/bin:/bin"
        };
        let mut command = Command::new(BIN);
        command
            .args(args)
            .env_clear()
            .env("PATH", path)
            .env("HOME", &self.base)
            .env("TZ", "UTC")
            .env(
                "CAREERBREW_HOME",
                careerbrew_vault::test_home::marked(&self.data),
            )
            .env("CAREERBREW_KEY_FILE", self.base.join("backup.key"))
            .env("CAREERBREW_NOW", now)
            .env("CAREERBREW_MODEL_SERVERS", "")
            .env("DO_NOT_TRACK", "1")
            .env("CAREERBREW_NATIVE_PYTHON", "/nonexistent/python")
            .envs(envs.iter().copied());
        if matches!(
            args,
            ["checkup", ..] | ["machine", "ready" | "new-user", ..]
        ) {
            if let Some(repo) = &self.scan_repo {
                command.env("CAREERBREW_NATIVE_REPO", repo);
            }
        }
        if now.is_empty() {
            command.env_remove("CAREERBREW_NOW");
        }
        command
    }
    pub fn run_with(&self, now: &str, envs: &[(&str, &str)], args: &[&str]) -> Ran {
        let mut command = self.command(now, envs, args);
        let out = command.output().unwrap();
        (
            out.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    }
    /// `run_with` with all three streams on a terminal: the owner's view.
    pub fn tty(&self, now: &str, envs: &[(&str, &str)], args: &[&str]) -> (i32, String) {
        self.tty_typed(now, envs, args, "")
    }
    /// `tty` with `typed` waiting for the program to read.
    pub fn tty_typed(
        &self,
        now: &str,
        envs: &[(&str, &str)],
        args: &[&str],
        typed: &str,
    ) -> (i32, String) {
        self.tty_bytes(now, envs, args, typed.as_bytes())
    }
    /// `tty_typed` with input that need not be text.
    pub fn tty_bytes(
        &self,
        now: &str,
        envs: &[(&str, &str)],
        args: &[&str],
        typed: &[u8],
    ) -> (i32, String) {
        use std::io::{Read, Write};
        use std::os::fd::FromRawFd;
        let (mut master, mut slave) = (-1, -1);
        use std::ptr::null_mut;
        // SAFETY: both descriptors are writable, with default terminal settings.
        let opened =
            unsafe { libc::openpty(&mut master, &mut slave, null_mut(), null_mut(), null_mut()) };
        assert_eq!(opened, 0, "{}", std::io::Error::last_os_error());
        // SAFETY: openpty returned two fresh descriptors; each moves once.
        let (mut reader, end) = unsafe {
            (
                std::fs::File::from_raw_fd(master),
                std::fs::File::from_raw_fd(slave),
            )
        };
        reader.write_all(typed).unwrap();
        let mut command = self.command(now, envs, args);
        command
            .stdin(end.try_clone().unwrap())
            .stdout(end.try_clone().unwrap())
            .stderr(end);
        let mut child = command.spawn().unwrap();
        drop(command);
        let mut bytes = Vec::new();
        if let Err(error) = reader.read_to_end(&mut bytes) {
            // Linux reports EIO after the last terminal handle closes.
            assert_eq!(error.raw_os_error(), Some(libc::EIO));
        }
        let text = String::from_utf8_lossy(&bytes).replace("\r\n", "\n");
        (child.wait().unwrap().code().unwrap_or(-1), text)
    }
    pub fn run(&self, now: &str, args: &[&str]) -> Ran {
        self.run_with(now, &[], args)
    }
    pub fn review(&self, now: &str, action: &str, id: &str) -> String {
        let (code, out, err) = self.run(now, &["day", action, id]);
        assert_eq!(code, 2, "{out}{err}");
        let (_, rest) = out.split_once("--review ").unwrap();
        let review = rest.split_whitespace().next().unwrap();
        assert!(review.len() == 8 && review.bytes().all(|b| b.is_ascii_hexdigit()));
        format!("--review={review}")
    }
    pub fn ok(&self, now: &str, args: &[&str]) -> String {
        let (code, out, err) = self.run(now, args);
        assert_eq!(code, 0, "{args:?}: {out}{err}");
        out
    }
    pub fn json(&self, now: &str, args: &[&str]) -> Value {
        serde_json::from_str(&self.ok(now, args)).unwrap()
    }
    pub fn front(&self, now: &str) -> State {
        let key = self.base.join("backup.key");
        for (name, value) in [
            ("HOME", self.base.as_os_str()),
            (
                "CAREERBREW_HOME",
                careerbrew_vault::test_home::marked(self.data.as_os_str()),
            ),
            ("CAREERBREW_KEY_FILE", key.as_os_str()),
            ("CAREERBREW_NOW", now.as_ref()),
            ("TZ", "UTC".as_ref()),
            ("DO_NOT_TRACK", "1".as_ref()),
            ("CAREERBREW_NATIVE_PYTHON", "/nonexistent/python".as_ref()),
            ("CAREERBREW_NATIVE_BIN", BIN.as_ref()),
        ] {
            std::env::set_var(name, value);
        }
        State::new(
            Context::from_env().unwrap(),
            4173,
            Some("synthetic-token".into()),
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/dist"),
        )
    }
    pub fn get(&self, now: &str, path: &str) -> Option<(u16, Value)> {
        let request = Request {
            method: "GET".into(),
            target: path.into(),
            headers: vec![
                ("Host".into(), "127.0.0.1:4173".into()),
                ("X-Careerbrew-Token".into(), "synthetic-token".into()),
            ],
            http09: false,
        };
        match self.front(now).handle(&request, b"") {
            Outcome::Answer(response) => {
                let body = serde_json::from_slice(&response.body).unwrap_or_default();
                Some((response.status, body))
            }
            Outcome::Forward(_) => None,
        }
    }
}

pub fn column<'a>(rows: &'a Value, key: &str) -> Vec<&'a str> {
    let rows = rows.as_array().expect("a list");
    rows.iter().map(|row| row[key].as_str().unwrap()).collect()
}

/// A child that names each signal it gets and ends when its flag file goes.
pub struct Listener(pub Child, BufReader<ChildStdout>, PathBuf);

impl Listener {
    pub fn new(flag: PathBuf) -> Self {
        std::fs::write(&flag, "").unwrap();
        let script =
            "trap 'echo term' TERM; trap 'echo usr1' USR1; trap 'echo usr2' USR2; echo ready; \
                      while [ -e \"$0\" ]; do sleep 0.05; done; echo end";
        let mut child = Command::new("/bin/sh")
            .args(["-c", script])
            .arg(&flag)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut out = BufReader::new(child.stdout.take().unwrap());
        let mut line = String::new();
        out.read_line(&mut line).unwrap();
        assert_eq!(line, "ready\n");
        Listener(child, out, flag)
    }

    /// What the child said from the start to its end.
    pub fn heard(&mut self) -> String {
        std::fs::remove_file(&self.2).unwrap();
        let mut said = String::new();
        self.1.read_to_string(&mut said).unwrap();
        assert!(said.ends_with("end\n"), "{said:?}");
        said
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

// One open and close pair is one recorded connector response read. Watching
// both events keeps two successive opens from being coalesced by the kernel.
#[cfg(target_os = "linux")]
pub fn watch_reads(path: &std::path::Path) -> std::fs::File {
    use std::os::{fd::FromRawFd, unix::ffi::OsStrExt};
    let path = std::ffi::CString::new(path.as_os_str().as_bytes()).unwrap();
    // SAFETY: the returned descriptor is new and the path is NUL-terminated.
    unsafe {
        let fd = libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC);
        assert!(fd >= 0, "{}", std::io::Error::last_os_error());
        let handle = std::fs::File::from_raw_fd(fd);
        let result =
            libc::inotify_add_watch(fd, path.as_ptr(), libc::IN_OPEN | libc::IN_CLOSE_NOWRITE);
        assert!(result >= 0, "{}", std::io::Error::last_os_error());
        handle
    }
}

#[cfg(target_os = "linux")]
pub fn assert_reads(watch: std::fs::File, expected: usize) {
    assert_eq!(read_count(watch), expected);
}

#[cfg(target_os = "linux")]
pub fn read_count(mut watch: std::fs::File) -> usize {
    use std::io::{ErrorKind, Read};
    // A watch on a single file emits events without trailing file names.
    let event = std::mem::size_of::<libc::inotify_event>();
    let mut bytes = [0; 1024];
    match watch.read(&mut bytes) {
        Ok(n) => {
            assert_eq!(n % (2 * event), 0);
            n / (2 * event)
        }
        Err(error) if error.kind() == ErrorKind::WouldBlock => 0,
        Err(error) => panic!("{error}"),
    }
}
