//! Native rust-05f component proofs on synthetic homes (`secret set`: step_rust04.rs).

use careerbrew_vault::{lock, receipts::Receipts, store::Store, synthetic, MAGIC};
use serde_json::Value;
use std::fs::{self, File};
use std::os::{fd::FromRawFd, unix::fs::MetadataExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};
use std::{collections::HashSet, io::Read, io::Write, ptr::null_mut as null};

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
            ("CAREERBREW_HOME", &self.1),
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
    let (mut master, mut slave) = (-1, -1);
    // SAFETY: both descriptors are writable; default terminal settings.
    let opened = unsafe { libc::openpty(&mut master, &mut slave, null(), null(), null()) };
    assert_eq!(opened, 0);
    // SAFETY: openpty returned two fresh descriptors, each owned once here.
    let (mut master, slave) = unsafe { (File::from_raw_fd(master), File::from_raw_fd(slave)) };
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
