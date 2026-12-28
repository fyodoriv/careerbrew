//! Native rust-05f component proofs on synthetic homes.

use careerbrew_vault::{lock, receipts::Receipts, store::Store, synthetic, MAGIC};
use serde_json::Value;
use std::fs::{self, File};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::{fs::MetadataExt, fs::PermissionsExt, process::CommandExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};
use std::{collections::HashSet, io::Read, io::Write, ptr::null_mut as null};

/// A new pseudo terminal: the test's end and the program's end.
fn terminal() -> (File, File) {
    let (mut master, mut slave) = (-1, -1);
    // SAFETY: both descriptors are writable; default terminal settings.
    let opened = unsafe { libc::openpty(&mut master, &mut slave, null(), null(), null()) };
    assert_eq!(opened, 0);
    // SAFETY: openpty returned two fresh descriptors, each owned once here.
    unsafe { (File::from_raw_fd(master), File::from_raw_fd(slave)) }
}

struct Case(tempfile::TempDir, PathBuf, PathBuf);

impl Case {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let (home, key) = (dir.path().join("data"), dir.path().join("keys/backup.key"));
        fs::create_dir(&home).unwrap();
        Self(dir, home, key)
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_vault-store"));
        command.args(args).env_clear();
        command.env("PATH", std::env::var_os("PATH").unwrap());
        command.envs([
            (
                "CAREERBREW_HOME",
                careerbrew_vault::test_home::marked(&self.1),
            ),
            ("CAREERBREW_KEY_FILE", &self.2),
        ]);
        command
    }

    fn op(&self, op: &str, rest: &[&str], input: &str) -> Child {
        let paths = [self.2.to_str().unwrap(), self.1.to_str().unwrap()];
        let mut command = self.command(&[&[op], &paths[..], rest].concat());
        command.stdin(Stdio::piped()).stdout(Stdio::piped());
        let mut child = command.stderr(Stdio::piped()).spawn().unwrap();
        let mut stdin = child.stdin.take().unwrap();
        stdin.write_all(input.as_bytes()).unwrap();
        child
    }

    fn run(&self, op: &str, rest: &[&str], input: &str) -> Output {
        self.op(op, rest, input).wait_with_output().unwrap()
    }

    fn file(&self, name: &str) -> String {
        self.1.join(name).to_str().unwrap().to_owned()
    }

    fn read(&self, name: &str) -> String {
        let done = self.run("read", &[&self.file(name)], "");
        assert!(done.status.success(), "{done:?}");
        String::from_utf8(done.stdout).unwrap()
    }

    fn assert_private(&self, folder: &Path, output: &[u8]) {
        for term in [synthetic::CANARY, synthetic::SECRET] {
            let leaks = |raw: &[u8]| raw.windows(term.len()).any(|w| w == term.as_bytes());
            assert!(!leaks(output));
            for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
                let (path, kind) = (entry.path(), entry.file_type().unwrap());
                if kind.is_dir() {
                    self.assert_private(&path, output);
                } else if kind.is_file() && entry.file_name() != "backup.key" {
                    let raw = fs::read(&path).unwrap();
                    assert!(raw.starts_with(MAGIC) || !leaks(&raw), "{path:?}");
                }
            }
        }
    }
}

#[test]
fn component_workload_keeps_identities_and_leaks_nothing() {
    let case = Case::new();
    let done = case.command(&["--all"]).output().unwrap();
    assert!(done.status.success(), "{done:?}");
    let report: Value = serde_json::from_slice(&done.stdout).unwrap();
    assert_eq!(report["schema"], "careerbrew-rust05-component-v1");
    let mut ids = HashSet::new();
    for row in report["cases"].as_array().unwrap() {
        let id = row["id"].as_str().unwrap();
        assert!(ids.insert(id), "{id} twice");
        if id.ends_with("identity") || id == "data-edit-rewrites" {
            assert_eq!(row["result"], true, "{id}");
        }
    }
    let want = "files text-noop-identity json-noop-identity jsonl-noop-identity data-edit-rewrites";
    assert!(want.split(' ').all(|id| ids.contains(id)), "{ids:?}");
    case.assert_private(case.0.path(), &[done.stdout, done.stderr].concat());
}

#[test]
fn component_workload_gives_the_report_python_gave() {
    use sha2::{Digest, Sha256};
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let recorded = repo.join("xtask/tests/fixtures/oracle/components.json");
    let recorded: Value = serde_json::from_str(&fs::read_to_string(recorded).unwrap()).unwrap();
    let case = Case::new();
    // The environment component-parity.json gave both engines when it recorded the report.
    let mut command = case.command(&["--all"]);
    command.current_dir(&repo).stdin(Stdio::null());
    command.env("HOME", case.0.path().join("home")).envs([
        ("TZ", "UTC"),
        ("CAREERBREW_EVENTS", "on"),
        ("USER", "synthetic"),
        ("LOGNAME", "synthetic"),
        ("CAREERBREW_ENCRYPT", "on"),
        ("CAREERBREW_NOW", "2026-03-01T09:30:00+00:00"),
    ]);
    let done = command.output().unwrap();
    assert!(done.status.success(), "{done:?}");
    assert_eq!(
        format!("{:x}", Sha256::digest(&done.stdout)),
        recorded["cases"]["rust05"]["stdout"].as_str().unwrap(),
        "{}",
        String::from_utf8_lossy(&done.stdout)
    );
}

#[test]
fn secret_set_hides_the_typed_value_and_restores_echo() {
    let case = Case::new();
    let bin = case.0.path().join("bin");
    fs::create_dir(&bin).unwrap();
    let security = bin.join("security");
    fs::write(&security, "#!/bin/sh\ncat >/dev/null\nexit 0\n").unwrap();
    fs::set_permissions(&security, fs::Permissions::from_mode(0o755)).unwrap();
    let mut command = case.command(&["secret", "set", "synthetic.service"]);
    command.env("PATH", format!("{}:/usr/bin:/bin", bin.display()));
    let (mut master, slave) = terminal();
    let echo = |master: &File| {
        // SAFETY: an all-zero termios is a valid value for tcgetattr to fill.
        let mut settings: libc::termios = unsafe { std::mem::zeroed() };
        // SAFETY: the descriptor is open and `settings` is writable.
        let read = unsafe { libc::tcgetattr(master.as_raw_fd(), &mut settings) };
        assert_eq!(read, 0);
        settings.c_lflag & libc::ECHO != 0
    };
    command.stdin(slave.try_clone().unwrap());
    command.stdout(slave.try_clone().unwrap()).stderr(slave);
    // SAFETY: only async-signal-safe calls run between fork and exec.
    unsafe {
        command.pre_exec(|| {
            // The prompt opens /dev/tty, so stdin is the controlling terminal.
            if libc::setsid() < 0 || libc::ioctl(0, libc::TIOCSCTTY as _, 0) < 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let mut child = command.spawn().unwrap();
    drop(command);
    let mut output = Vec::new();
    let mut chunk = [0; 512];
    let (mut typed, deadline) = (false, Instant::now() + Duration::from_secs(30));
    while Instant::now() < deadline {
        let mut ready = libc::pollfd {
            fd: master.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: one valid pollfd and a matching count.
        if unsafe { libc::poll(&mut ready, 1, 100) } > 0 {
            match master.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => output.extend_from_slice(&chunk[..n]),
            }
        }
        let asked = String::from_utf8_lossy(&output).contains("input hidden");
        if !typed && asked && !echo(&master) {
            writeln!(master, "{}", synthetic::SECRET).unwrap();
            typed = true;
        }
    }
    let _ = child.kill();
    assert!(typed && child.wait().unwrap().success(), "{output:?}");
    assert_eq!(
        String::from_utf8_lossy(&output),
        "value for synthetic.service (input hidden): \r\nstored as keychain:synthetic.service\r\n"
    );
    assert!(echo(&master), "echo stays off");
    case.assert_private(case.0.path(), &output);
}

#[test]
fn invalid_utf8_is_not_a_noop_rewrite_permission() {
    let case = Case::new();
    let path = case.1.join("invalid.txt");
    fs::write(&path, b"\xff").unwrap();
    let identity = || {
        let meta = fs::metadata(&path).unwrap();
        let times = (meta.ino(), meta.mtime(), meta.mtime_nsec());
        (fs::read(&path).unwrap(), times)
    };
    let (before, target) = (identity(), case.file("invalid.txt"));
    let done = case.run("write-if-changed", &[&target, "plain"], "replacement");
    assert_eq!(done.status.code(), Some(1));
    assert_eq!(identity(), before);
}

#[test]
fn hard_interruption_boundaries_and_retry() {
    for stage in ["before-temp", "after-temp", "before-rename", "after-rename"] {
        let case = Case::new();
        let target = case.file("crash.txt");
        let done = case.run("crash-write", &[&target, stage], "synthetic crash");
        assert_eq!(done.status.code(), Some(86), "{stage}: {done:?}");
        assert_eq!(Path::new(&target).exists(), stage == "after-rename");
        let retry = case.run("write", &[&target, "seal"], "retry");
        assert!(retry.status.success(), "{stage}: {retry:?}");
        assert_eq!(case.read("crash.txt"), "retry");
    }
}

#[test]
fn receipts_survive_a_killed_writer_concurrent_writers_and_lock_free_reads() {
    let case = Case::new();
    assert_eq!(case.run("crash-receipt", &[], "").status.code(), Some(86));
    let rows: Value = serde_json::from_str(&case.read("approvals.json")).unwrap();
    assert_eq!(rows.as_array().unwrap().len(), 1);
    assert_eq!(rows[0]["status"], "pending");
    let spawn = |i| case.op("receipt-request", &[&format!("rust{i:04}")], "");
    for writer in (0..8).map(spawn).collect::<Vec<Child>>() {
        let done = writer.wait_with_output().unwrap();
        assert!(done.status.success(), "{done:?}");
    }
    let keys = |create: bool| synthetic::key_for_data(&case.1, &case.2, create);
    let store = Store::new(&case.1, true, &keys);
    let runtime = synthetic::EventRuntime::new(&store, Vec::new());
    let receipts = Receipts::new(&store, &runtime);
    assert_eq!(receipts.pending().unwrap().len(), 9); // validates every record
    lock::with_lock(&case.1.join("approvals.json"), || {
        let mut reader = case.op("read", &[&case.file("approvals.json")], "");
        let deadline = Instant::now() + Duration::from_secs(5);
        while reader.try_wait().unwrap().is_none() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = reader.kill();
        let done = reader.wait_with_output().unwrap();
        assert!(done.status.success(), "{done:?}");
        let rows: Value = serde_json::from_slice(&done.stdout).unwrap();
        let rows = rows.as_array().unwrap();
        let ids: HashSet<_> = rows.iter().map(|r| r["id"].as_str()).collect();
        assert_eq!((rows.len(), ids.len()), (9, 9));
    })
    .unwrap();
}

#[test]
fn data_edit_real_pty_fake_editor_and_full_rewrite() {
    let case = Case::new();
    let target = case.file("record.yaml");
    let made = case.run("write", &[&target, "seal"], "count: 1\n");
    assert!(made.status.success(), "{made:?}");
    let before = fs::metadata(&target).unwrap().ino();
    let editor = case.0.path().join("editor.sh");
    fs::write(&editor, "printf 'count: 1\\n' > \"$1\"\n").unwrap();
    let mut command = case.command(&["data", "edit", "record.yaml"]);
    command.env("EDITOR", format!("sh {}", editor.display()));
    let (mut master, slave) = terminal();
    command.stdin(slave.try_clone().unwrap());
    command.stdout(slave.try_clone().unwrap()).stderr(slave);
    let mut child = command.spawn().unwrap();
    drop(command);
    let mut output = Vec::new();
    // Linux ends the read with EIO once the child closes the terminal.
    let _ = master.read_to_end(&mut output);
    assert!(child.wait().unwrap().success());
    assert!(String::from_utf8_lossy(&output).contains("saved record.yaml (encrypted)"));
    assert_eq!(case.read("record.yaml"), "count: 1\n");
    assert_ne!(fs::metadata(&target).unwrap().ino(), before);
    assert!(!case.1.join(".edit/record.yaml").exists());
    case.assert_private(case.0.path(), &output);
}
