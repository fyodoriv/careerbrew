//! Restic transport for local vault repositories. Child diagnostics can contain private paths.

use serde::Deserialize;
use std::fs::{self, File};
use std::io::{self, Seek, Write};
use std::os::unix::{ffi::OsStrExt, fs::PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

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
pub struct Snapshot {
    pub time: String,
    pub id: String,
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
            .arg("--no-cache")
            .arg("--repo")
            .arg(&self.path)
            .arg("--password-file")
            .arg(&self.password)
            .stdin(Stdio::null())
            .stderr(Stdio::null());
        command
    }

    pub fn init(&self) -> io::Result<()> {
        fs::create_dir_all(&self.path)?;
        if self.path.join("config").exists() {
            return Ok(());
        }
        // Refuse an unknown directory. A previous careerbrew archive may
        // share this target and stays available for explicit recovery.
        for entry in fs::read_dir(&self.path)? {
            let entry = entry?;
            if !entry.file_type()?.is_file()
                || !entry
                    .file_name()
                    .to_str()
                    .is_some_and(|name| name.starts_with("careerbrew-") && name.ends_with(".cbk"))
            {
                return Err(io::Error::other("repository directory is not empty"));
            }
        }
        run(self.command().arg("init")).map(drop)
    }

    pub fn backup(&self, root: &Path) -> io::Result<String> {
        let mut files = tempfile::tempfile()?;
        if root.is_dir() {
            list_files(root, Path::new(""), &mut files)?;
        }
        let mut command = self.command();
        command.args(["--json", "backup", "--host", "vault", "--tag", "careerbrew"]);
        let empty;
        if files.metadata()?.len() == 0 {
            // Restic refuses an empty file list. Record a directory only.
            empty = tempfile::tempdir()?;
            command.arg(empty.path());
        } else {
            files.rewind()?;
            command
                .current_dir(root)
                .args(["--files-from-raw", "-"])
                .stdin(files);
        }
        for line in run(&mut command)?
            .split(|byte| *byte == b'\n')
            .filter(|s| !s.is_empty())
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

    pub fn latest(&self) -> io::Result<Option<(chrono::DateTime<chrono::FixedOffset>, String)>> {
        let output = run(self.command().args([
            "--json",
            "snapshots",
            "--host",
            "vault",
            "--tag",
            "careerbrew",
        ]))?;
        let snapshots: Vec<Snapshot> = serde_json::from_slice(&output)?;
        snapshots
            .into_iter()
            .map(|snapshot| {
                let time = chrono::DateTime::parse_from_rfc3339(&snapshot.time)
                    .map_err(|_| io::Error::other("invalid snapshot time"))?;
                Ok((time, snapshot.id))
            })
            .try_fold(None, |latest, snapshot: io::Result<_>| {
                Ok(latest.max(Some(snapshot?)))
            })
    }

    pub fn retain(&self) -> io::Result<()> {
        run(self.command().args([
            "forget",
            "--host",
            "vault",
            "--tag",
            "careerbrew",
            "--group-by",
            "host,tags",
            "--keep-last",
            "10",
            "--prune",
        ]))
        .map(drop)
    }

    pub fn restore(&self, id: &str, stage: &Path) -> io::Result<()> {
        if !valid_id(id) {
            return Err(io::Error::other("invalid restic snapshot id"));
        }
        run(self
            .command()
            .args(["restore", id, "--verify", "--target"])
            .arg(stage))
        .map(drop)
    }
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
    let output = command.output()?;
    if !output.status.success() {
        return Err(io::Error::other("restic command failed"));
    }
    Ok(output.stdout)
}

fn list_files(root: &Path, relative: &Path, files: &mut File) -> io::Result<()> {
    for entry in fs::read_dir(root.join(relative))? {
        let entry = entry?;
        let name = entry.file_name();
        if name == "cache"
            || name == ".staging"
            || (relative.as_os_str().is_empty() && name.eq_ignore_ascii_case("machine.yaml"))
        {
            continue;
        }
        let child = relative.join(name);
        let kind = entry.file_type()?;
        if kind.is_dir() {
            list_files(root, &child, files)?;
        } else if kind.is_file() {
            files.write_all(child.as_os_str().as_bytes())?;
            files.write_all(&[0])?;
        }
    }
    Ok(())
}
