//! Restic transport for local vault repositories. Child diagnostics can contain private paths.

use crate::snapshot_stage::{self, Stage};
use serde::Deserialize;
use std::fs::{self, File};
use std::io::{self, Read, Seek, Write};
use std::os::unix::{ffi::OsStrExt, fs::PermissionsExt, process::CommandExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const VERIFIED: &str = "careerbrew-verified";

pub struct Repository {
    pub path: PathBuf,
    binary: PathBuf,
    password: PathBuf,
}

#[derive(Deserialize)]
struct Message {
    message_type: String,
    snapshot_id: Option<String>,
}

#[derive(Deserialize)]
struct Snapshot {
    time: String,
    id: String,
    original: Option<String>,
    #[serde(default)]
    tags: Vec<String>,
}

pub struct VerifiedSnapshot {
    pub time: chrono::DateTime<chrono::FixedOffset>,
    pub id: String,
    pub vault: String,
}

pub fn executable() -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join("restic"))
        .find(|path| {
            fs::metadata(path)
                .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
        })
}

impl Repository {
    pub fn new(path: PathBuf, binary: &Path, password: &Path) -> Self {
        Self {
            path,
            binary: binary.into(),
            password: password.into(),
        }
    }

    fn command(&self) -> Command {
        let mut command = Command::new(&self.binary);
        command
            .env_clear()
            .env("RESTIC_PASSWORD_FILE", &self.password)
            .arg("--no-cache")
            .arg("--repo")
            .arg(&self.path)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0);
        command
    }

    pub fn init(&self) -> io::Result<()> {
        run(self.command().arg("init")).map(drop)
    }

    pub fn backup<'a>(
        &self,
        root: &Path,
        vault_tag: &str,
        paths: impl IntoIterator<Item = &'a PathBuf>,
    ) -> io::Result<String> {
        let mut files = tempfile::tempfile()?;
        for path in paths {
            files.write_all(path.as_os_str().as_bytes())?;
            files.write_all(&[0])?;
        }
        files.rewind()?;
        let output = run(self
            .command()
            .current_dir(root)
            .args([
                "--json",
                "backup",
                "--host",
                "vault",
                "--tag",
                vault_tag,
                "--files-from-raw",
                "-",
            ])
            .stdin(files))?;
        for line in output
            .split(|byte| *byte == b'\n')
            .filter(|line| !line.is_empty())
        {
            let message: Message = serde_json::from_slice(line)?;
            if let Some(id) = message
                .snapshot_id
                .filter(|id| message.message_type == "summary" && valid_id(id))
            {
                return Ok(id);
            }
        }
        Err(io::Error::other("restic returned no snapshot id"))
    }

    fn snapshots(&self, filter: &str) -> io::Result<Vec<Snapshot>> {
        let output =
            run(self
                .command()
                .args(["--json", "snapshots", "--host", "vault", "--tag", filter]))?;
        Ok(serde_json::from_slice(&output)?)
    }

    pub fn mark_verified(&self, id: &str, vault_tag: &str) -> io::Result<String> {
        run(self.command().args(["tag", "--add", VERIFIED, id]))?;
        self.snapshots(&verified_filter(vault_tag))?
            .into_iter()
            .find(|snapshot| snapshot.original.as_deref() == Some(id) && valid_id(&snapshot.id))
            .map(|snapshot| snapshot.id)
            .ok_or_else(|| io::Error::other("restic returned no verified snapshot id"))
    }

    pub fn is_verified(&self, id: &str, vault_tag: Option<&str>) -> io::Result<bool> {
        Ok(self
            .verified(vault_tag)?
            .iter()
            .any(|snapshot| snapshot.id == id))
    }

    pub fn verified(&self, vault_tag: Option<&str>) -> io::Result<Vec<VerifiedSnapshot>> {
        let filter = vault_tag.map_or_else(|| VERIFIED.to_owned(), verified_filter);
        self.snapshots(&filter)?
            .into_iter()
            .filter_map(|snapshot| {
                let vault = snapshot.tags.into_iter().find(|tag| {
                    vault_tag.is_none_or(|expected| tag == expected)
                        && tag
                            .strip_prefix("careerbrew-vault-")
                            .is_some_and(|id| uuid::Uuid::parse_str(id).is_ok())
                })?;
                valid_id(&snapshot.id).then_some((snapshot.time, snapshot.id, vault))
            })
            .map(|(time, id, vault)| {
                let time = time_of(&time)?;
                Ok(VerifiedSnapshot { time, id, vault })
            })
            .collect()
    }

    /// Keep the last ten. `false` when a snapshot is dated after `new`: restic
    /// keeps by date, so it could remove the backup just written.
    pub fn retain(&self, vault_tag: &str, new: &str) -> io::Result<bool> {
        let dated = self
            .snapshots(&verified_filter(vault_tag))?
            .into_iter()
            .map(|snapshot| Ok((time_of(&snapshot.time)?, snapshot.id)))
            .collect::<io::Result<Vec<_>>>()?;
        let written = dated
            .iter()
            .find(|(_, id)| id == new)
            .map(|(time, _)| *time)
            .ok_or_else(|| io::Error::other("restic lists no new snapshot"))?;
        if dated.iter().any(|(time, _)| *time > written) {
            return Ok(false);
        }
        run(self.command().args([
            "forget",
            "--host",
            "vault",
            "--tag",
            &verified_filter(vault_tag),
            "--group-by",
            "host,tags",
            "--keep-last",
            "10",
            "--prune",
        ]))?;
        Ok(true)
    }

    pub fn restore(&self, id: &str, stage: &Stage) -> io::Result<()> {
        if !valid_id(id) {
            return Err(io::Error::other("invalid restic snapshot id"));
        }
        let mut command = self.command();
        let fd = stage.lock_fd();
        // A child still restoring after an uncatchable stop owns the stage lock.
        unsafe {
            command.pre_exec(move || {
                if libc::fcntl(fd, libc::F_SETFD, 0) == -1 {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            });
        }
        run(command
            .args(["restore", id, "--verify", "--target"])
            .arg(stage.path()))
        .map(drop)
    }
}

fn time_of(text: &str) -> io::Result<chrono::DateTime<chrono::FixedOffset>> {
    crate::clock::aware_at(text).ok_or_else(|| io::Error::other("invalid snapshot time"))
}

fn verified_filter(vault_tag: &str) -> String {
    format!("{vault_tag},{VERIFIED}")
}

pub fn reference(path: &Path) -> Option<(&Path, &str)> {
    let id = path.file_name()?.to_str()?;
    let snapshots = path.parent()?;
    (valid_id(id) && snapshots.file_name()? == "snapshots").then_some((snapshots.parent()?, id))
}

fn valid_id(id: &str) -> bool {
    id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

fn run(command: &mut Command) -> io::Result<Vec<u8>> {
    snapshot_stage::check()?;
    let mut output: File = tempfile::tempfile()?;
    let mut child = command.stdout(output.try_clone()?).spawn()?;
    let status = loop {
        if let Err(error) = snapshot_stage::check() {
            interrupt_child(&mut child);
            return Err(error);
        }
        if let Some(status) = child.try_wait()? {
            break status;
        }
        std::thread::sleep(Duration::from_millis(25));
    };
    if status.code() == Some(11) {
        return Err(io::Error::new(
            io::ErrorKind::WouldBlock,
            "restic repository is locked",
        ));
    }
    if !status.success() {
        return Err(io::Error::other("restic command failed"));
    }
    output.rewind()?;
    let mut bytes = Vec::new();
    output.read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn interrupt_child(child: &mut std::process::Child) {
    let group = -(child.id() as libc::pid_t);
    // Restic releases repository locks when it handles SIGINT. Give it time
    // to do that before forcing the group to stop.
    unsafe { libc::kill(group, libc::SIGINT) };
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        match child.try_wait() {
            Ok(Some(_)) => return,
            Ok(None) => std::thread::sleep(Duration::from_millis(25)),
            Err(_) => break,
        }
    }
    unsafe { libc::kill(group, libc::SIGKILL) };
    let _ = child.wait();
}
