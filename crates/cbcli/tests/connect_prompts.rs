//! The terminal prompts of `connect` and a relative memory folder, without
//! Python (#2099): synthetic homes, a fake `security`, no network.
mod port_home;
use port_home::{Home, BIN};
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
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
            "#!/bin/sh\nif [ \"$1\" = find-generic-password ]; then touch '{}'; exit 1; fi\nIFS= read -r line\nprintf '%s' \"$line\" > '{}'\n",
            kept.display(), kept.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
    format!("{}:/usr/bin:/bin", bin.display())
}

/// A command on its own controlling terminal.
struct Talk {
    child: Child,
    master: File,
    slave: File,
    seen: Arc<Mutex<Vec<u8>>>,
    reader: JoinHandle<()>,
}

impl Talk {
    fn start(home: &Home, program: &Path, args: &[&str]) -> Self {
        let path = fake_security(home);
        let (master, slave) = terminal();
        let mut command = Command::new(program);
        command
            .args(args)
            .env_clear()
            .env("PATH", path)
            .env("HOME", &home.base)
            .env("USER", "synth-user")
            .env("TZ", "UTC")
            .env(
                "CAREERBREW_HOME",
                careerbrew_vault::test_home::marked(&home.data),
            )
            .env("CAREERBREW_NOW", NOW)
            .env("CAREERBREW_NATIVE_BIN", BIN)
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
        let child = command.spawn().unwrap();
        drop(command);
        let seen = Arc::new(Mutex::new(Vec::new()));
        let (mut from, kept) = (master.try_clone().unwrap(), seen.clone());
        let reader = std::thread::spawn(move || {
            let mut part = [0; 1024];
            // Linux reports EIO once the child has closed the terminal.
            while let Ok(size @ 1..) = from.read(&mut part) {
                kept.lock().unwrap().extend_from_slice(&part[..size]);
            }
        });
        Self {
            child,
            master,
            slave,
            seen,
            reader,
        }
    }

    fn output(&self) -> String {
        String::from_utf8_lossy(&self.seen.lock().unwrap()).replace("\r\n", "\n")
    }

    fn until(&mut self, what: &str, ready: impl Fn(&Self) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(30);
        while !ready(self) {
            if Instant::now() >= deadline {
                let _ = self.child.kill();
                panic!("no {what}: {}", self.output());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn echo(&self) -> bool {
        self.echo_of(&self.slave)
    }

    fn echo_of(&self, side: &File) -> bool {
        // SAFETY: tcgetattr initializes the termios of the open terminal.
        let mut attrs = unsafe { std::mem::zeroed::<libc::termios>() };
        assert_eq!(unsafe { libc::tcgetattr(side.as_raw_fd(), &mut attrs) }, 0);
        attrs.c_lflag & libc::ECHO != 0
    }

    fn type_in(&mut self, text: &str) {
        self.master.write_all(text.as_bytes()).unwrap();
    }

    /// Type once the token prompt has turned the echo off.
    fn hidden(&mut self, text: &str) {
        self.until("hidden token prompt", |talk| !talk.echo());
        self.type_in(text);
    }

    /// The exit status, all output, and whether the echo is on again.
    fn end(mut self) -> (ExitStatus, String, bool) {
        self.until("end", |talk| talk.reader.is_finished() || talk.exited());
        let status = self.child.wait().unwrap();
        // A Mac takes the slave handle away when the session leader ends; the
        // master still shows what the command left.
        let echo = self.echo_of(if cfg!(target_os = "macos") {
            &self.master
        } else {
            &self.slave
        });
        let out_of = self.seen.clone();
        drop(self.slave);
        self.reader.join().unwrap();
        let out = String::from_utf8_lossy(&out_of.lock().unwrap()).replace("\r\n", "\n");
        (status, out, echo)
    }

    /// True once the child has ended; `wait` still collects it.
    fn exited(&self) -> bool {
        // SAFETY: WNOWAIT leaves the child for `wait`; `info` is writable.
        let mut info = unsafe { std::mem::zeroed::<libc::siginfo_t>() };
        let flags = libc::WEXITED | libc::WNOHANG | libc::WNOWAIT;
        let found = unsafe { libc::waitid(libc::P_PID, self.child.id(), &mut info, flags) };
        // SAFETY: the pid field is zero while the child runs.
        found == 0 && unsafe { info.si_pid() } != 0
    }
}

/// Run the binary: type `lines`, then `token` at the hidden prompt.
fn typed(home: &Home, args: &[&str], lines: &str, token: &str) -> (i32, String) {
    let mut talk = Talk::start(home, Path::new(BIN), args);
    talk.type_in(lines);
    talk.hidden(&format!("{token}\n"));
    let (status, out, _) = talk.end();
    (status.code().unwrap_or(-1), out)
}

fn connect(home: &Home, args: &[&str], lines: &str) -> (i32, String) {
    typed(home, args, lines, TOKEN)
}

fn fixture(home: &Home, path: &str, body: &str) {
    let file = home.base.join("http").join(path);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, body).unwrap();
}

fn nothing_saved(home: &Home) {
    assert!(!home.data.join("work/connectors.yaml").exists());
    assert!(!home.base.join("security.txt").exists());
}

/// Every file under `folder` that holds the token.
fn holding_token(folder: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        let kind = std::fs::symlink_metadata(&path).unwrap().file_type();
        if kind.is_dir() {
            holding_token(&path, found);
        } else if kind.is_file()
            && std::fs::read(&path)
                .unwrap()
                .windows(TOKEN.len())
                .any(|part| part == TOKEN.as_bytes())
        {
            found.push(path);
        }
    }
}

#[test]
fn a_terminal_asks_for_the_missing_fields_and_the_token() {
    for args in [
        &["connect", "jira"][..],
        &["connect", "jira", "--no-verify"],
    ] {
        let home = Home::new(&[]);
        if args.len() == 2 {
            fixture(
                &home,
                "example.atlassian.net/rest_api_3_myself.json",
                r#"{"active":true,"accountId":"synthetic"}"#,
            );
        }
        let mut talk = Talk::start(&home, Path::new(BIN), args);
        talk.until("base url prompt", |talk| {
            talk.output().contains("2. base url: ")
        });
        talk.type_in("https://example.atlassian.net\n");
        talk.until("email prompt", |talk| talk.output().contains("2. email: "));
        talk.type_in("you@example.com\n");
        talk.hidden(&format!("{TOKEN}\n"));
        let (status, out, _) = talk.end();
        assert_eq!(status.code(), Some(0), "{out}");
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
}

#[cfg(target_os = "linux")]
#[test]
fn denied_connect_never_opens_the_secret_or_device_code() {
    use std::os::unix::ffi::OsStrExt;
    let home = Home::new(&[
        (
            "plugins.lock.json",
            r#"{"plugins":{"demo":{"name":"demo","version":"1","origin":"plugin:demo"}}}"#,
        ),
        (
            "plugins/demo/careerbrew-plugin.yaml",
            "name: demo\nversion: '1'\npolicy: {allowed_connectors: [github]}\n",
        ),
    ]);
    let code = "login.microsoftonline.com/organizations_oauth2_v2.0_devicecode.json";
    fixture(&home, code, "{}");
    // SAFETY: File owns the new descriptor. Each path stays valid through the call.
    let mut watch = unsafe {
        let fd = libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC);
        assert!(fd >= 0);
        let file = File::from_raw_fd(fd);
        {
            let path = home.base.join("http").join(code);
            let name = std::ffi::CString::new(path.as_os_str().as_bytes()).unwrap();
            assert!(libc::inotify_add_watch(fd, name.as_ptr(), libc::IN_OPEN) >= 0);
        }
        file
    };

    for args in [
        &[
            "connect",
            "jira",
            "--ref",
            "keychain:synthetic",
            "--base-url",
            "https://jira.example.com",
            "--email",
            "me@example.com",
        ][..],
        &["connect", "outlook", "--client-id", "synthetic-client"],
    ] {
        let (status, out, _) = Talk::start(&home, Path::new(BIN), args).end();
        assert_eq!(status.code(), Some(3), "{out}");
        assert!(
            out.contains(&format!(
                "connector {} is not allowed by plugin policy",
                args[1]
            )),
            "{out}"
        );
        nothing_saved(&home);
        assert_eq!(
            watch.read(&mut [0; 256]).unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
    }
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
    assert!(!out.contains(TOKEN), "{out}");
    nothing_saved(&home);
}

#[test]
fn an_empty_token_is_not_saved() {
    let home = Home::new(&[]);
    for token in ["", "   "] {
        let (code, out) = typed(&home, &["connect", "pagerduty"], "", token);
        assert_eq!(code, 1, "{out}");
        assert!(out.contains("no token typed, nothing was saved"), "{out}");
        nothing_saved(&home);
    }
}

#[test]
fn a_typed_token_that_passes_the_check_is_saved_and_kept_nowhere_else() {
    let home = Home::new(&[]);
    fixture(
        &home,
        "api.pagerduty.com/users_me.json",
        r#"{"user": {"name": "Zoë Synthetic"}}"#,
    );
    let (code, out) = connect(&home, &["connect", "pagerduty"], "");
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("token works for Zoë Synthetic"), "{out}");
    assert!(!out.contains(TOKEN), "{out}");
    let mut found = Vec::new();
    holding_token(&home.base, &mut found);
    assert_eq!(found, [home.base.join("security.txt")]);
}

#[test]
fn a_failed_settings_write_says_where_the_token_is() {
    let home = Home::new(&[]);
    let work = home.data.join("work");
    std::fs::create_dir_all(&work).unwrap();
    std::fs::set_permissions(&work, std::fs::Permissions::from_mode(0o500)).unwrap();
    let (code, out) = connect(&home, &["connect", "pagerduty", "--no-verify"], "");
    std::fs::set_permissions(&work, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(code, 2, "{out}");
    assert!(
        out.contains(
            "the token is in the Keychain (keychain:careerbrew.pagerduty), but the settings were not saved: "
        ),
        "{out}"
    );
    assert!(!out.contains("nothing was saved"), "{out}");
    assert!(!out.contains(TOKEN), "{out}");
    assert!(home.base.join("security.txt").exists());
}

#[test]
fn a_new_plain_http_address_is_refused_before_the_token() {
    // The last three do not parse as an address: the prefix alone refuses them.
    for address in [
        "http://jira.example.com",
        "http://you@jira.example.com",
        "http://jira.example.com?x",
        "http://jira example.com",
    ] {
        for args in [
            &["connect", "jira"][..],
            &["connect", "jira", "--no-verify"],
        ] {
            let home = Home::new(&[]);
            let mut talk = Talk::start(&home, Path::new(BIN), args);
            talk.type_in(&format!("{address}\nyou@example.com\n"));
            let (status, out, _) = talk.end();
            assert_eq!(status.code(), Some(1), "{address}: {out}");
            assert!(
                out.contains("connect needs an https:// address"),
                "{address}: {out}"
            );
            assert!(out.contains("--base-url or --api"), "{address}: {out}");
            assert!(!out.contains("Paste the jira token"), "{address}: {out}");
            nothing_saved(&home);
        }
    }
}

/// The end state shows an echo that a command left off, so the tests that
/// expect it back can fail.
#[test]
fn an_echo_left_off_is_seen_at_the_end() {
    let home = Home::new(&[]);
    let off = ["-c", "stty -echo"];
    let (status, out, echo) = Talk::start(&home, Path::new("/bin/sh"), &off).end();
    assert_eq!(status.code(), Some(0), "{out}");
    assert!(!echo, "{out}");
}

#[test]
fn ctrl_c_and_ctrl_d_at_the_token_prompt_give_the_echo_back() {
    for (key, signal) in [("\u{3}", Some(libc::SIGINT)), ("\u{4}", None)] {
        let home = Home::new(&[]);
        let mut talk = Talk::start(&home, Path::new(BIN), &["connect", "pagerduty"]);
        talk.hidden(key);
        let (status, out, echo) = talk.end();
        assert_eq!(status.signal(), signal, "{out}");
        assert!(signal.is_some() || status.code() == Some(1), "{out}");
        assert!(echo, "{out}");
        nothing_saved(&home);
    }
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
            .env(
                "CAREERBREW_HOME",
                careerbrew_vault::test_home::marked(&home.data),
            )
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
