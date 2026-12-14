//! Local restic transport for a caller-owned, stable scratch vault. The caller
//! applies machine and target policy before selecting a vault or promoting a restore.

use serde::Deserialize;
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{self, Seek, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub struct Repository {
    binary: PathBuf,
    repo: PathBuf,
    password_file: PathBuf,
}

#[derive(Deserialize)]
struct Message {
    message_type: String,
    snapshot_id: Option<String>,
}

impl Repository {
    /// All paths must already exist. An empty directory is valid for init.
    pub fn open(binary: &Path, repo: &Path, password_file: &Path) -> io::Result<Self> {
        let result = Self {
            binary: binary.canonicalize()?,
            repo: repo.canonicalize()?,
            password_file: password_file.canonicalize()?,
        };
        if !result.repo.is_dir()
            || !result.password_file.is_file()
            || result.password_file.starts_with(&result.repo)
        {
            return Err(io::Error::other(
                "invalid restic repository or password file",
            ));
        }
        Ok(result)
    }

    pub fn installed(repo: &Path, password_file: &Path) -> io::Result<Self> {
        let path = std::env::var_os("PATH").unwrap_or_default();
        let binary = std::env::split_paths(&path)
            .filter(|dir| dir.is_absolute())
            .map(|dir| dir.join("restic"))
            .find(|path| path.is_file())
            .ok_or_else(|| io::Error::other("restic executable missing"))?;
        Self::open(&binary, repo, password_file)
    }

    fn command(&self) -> Command {
        let mut command = Command::new(&self.binary);
        command
            .env_clear()
            .arg("--no-cache")
            .arg("--repo")
            .arg(&self.repo)
            .arg("--password-file")
            .arg(&self.password_file)
            .stdin(Stdio::null())
            .stderr(Stdio::null());
        command
    }

    pub fn init(&self) -> io::Result<()> {
        run(self.command().arg("init")).map(|_| ())
    }

    pub fn backup(&self, vault: &Path) -> io::Result<String> {
        let vault = vault.canonicalize()?;
        if self.repo.starts_with(&vault)
            || vault.starts_with(&self.repo)
            || self.password_file.starts_with(&vault)
        {
            return Err(io::Error::other("vault overlaps restic storage"));
        }
        let mut files = tempfile::tempfile()?;
        list_files(&vault, Path::new(""), &mut files)?;
        files.rewind()?;
        let mut command = self.command();
        command.args(["--json", "backup", "--host", "vault", "--tag", "careerbrew"]);
        let output = if files.metadata()?.len() == 0 {
            // Restic 0.20 refuses a snapshot with no nodes ("snapshot is empty").
            // Backing up the vault directory itself records its empty directories
            // while still omitting `cache` and `.staging` at every depth.
            let parent = vault
                .parent()
                .ok_or_else(|| io::Error::other("vault has no parent"))?;
            let name = vault
                .file_name()
                .ok_or_else(|| io::Error::other("vault has no name"))?;
            run(command
                .current_dir(parent)
                .args([
                    "--exclude",
                    "cache",
                    "--exclude",
                    ".staging",
                    "--files-from-raw",
                    "-",
                ])
                .arg(name)
                .stdin(files))?
        } else {
            run(command
                .current_dir(&vault)
                .args(["--files-from-raw", "-"])
                .stdin(files))?
        };
        for line in output
            .split(|byte| *byte == b'\n')
            .filter(|s| !s.is_empty())
        {
            let message: Message = serde_json::from_slice(line)?;
            if message.message_type == "summary" {
                if let Some(id) = message.snapshot_id.filter(|id| valid_id(id)) {
                    return Ok(id);
                }
            }
        }
        Err(io::Error::other("restic returned no snapshot id"))
    }

    pub fn latest(&self) -> io::Result<Option<(chrono::DateTime<chrono::FixedOffset>, String)>> {
        #[derive(Deserialize)]
        struct Snapshot {
            time: String,
            id: String,
        }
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
                if !valid_id(&snapshot.id) {
                    return Err(io::Error::other("invalid snapshot id"));
                }
                let time = chrono::DateTime::parse_from_rfc3339(&snapshot.time)
                    .map_err(|_| io::Error::other("invalid snapshot time"))?;
                Ok((time, snapshot.id))
            })
            .collect::<io::Result<Vec<_>>>()
            .map(|rows| rows.into_iter().max())
    }

    pub fn verify(&self, id: &str, scratch_parent: &Path) -> io::Result<usize> {
        fn count(folder: &Path) -> io::Result<usize> {
            let mut files = 0;
            for entry in fs::read_dir(folder)? {
                let entry = entry?;
                let kind = entry.file_type()?;
                if kind.is_dir() {
                    files += count(&entry.path())?;
                } else if kind.is_file() {
                    files += 1;
                } else {
                    return Err(io::Error::other("unexpected snapshot entry"));
                }
            }
            Ok(files)
        }

        let scratch = tempfile::tempdir_in(scratch_parent)?;
        let stage = scratch.path().join("verified");
        self.restore(id, &stage)?;
        count(&stage)
    }

    /// Verify this snapshot before applying retention in this dedicated vault repository.
    pub fn verify_and_retain(&self, id: &str, scratch_parent: &Path) -> io::Result<()> {
        self.verify(id, scratch_parent)?;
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
        .map(|_| ())
    }

    /// Restore only to a new staging directory under a caller-owned parent.
    /// The caller discards the stage on failure and validates it before use.
    pub fn restore(&self, id: &str, stage: &Path) -> io::Result<()> {
        if !valid_id(id) {
            return Err(io::Error::other("invalid restic snapshot id"));
        }
        let parent = stage
            .parent()
            .ok_or_else(|| io::Error::other("missing staging parent"))?;
        if parent.canonicalize()?.starts_with(&self.repo) {
            return Err(io::Error::other("restore stage overlaps repository"));
        }
        fs::DirBuilder::new().mode(0o700).create(stage)?;
        run(self
            .command()
            .args(["restore", id, "--verify", "--target"])
            .arg(stage))
        .map(|_| ())
    }
}

/// Recognize a full snapshot path inside a local restic repository.
pub fn snapshot_reference(path: &Path) -> Option<(&Path, &str)> {
    let id = path.file_name()?.to_str()?;
    let snapshots = path.parent()?;
    let repo = snapshots.parent()?;
    (valid_id(id) && snapshots.file_name()? == "snapshots" && repo.join("config").is_file())
        .then_some((repo, id))
}

fn valid_id(id: &str) -> bool {
    id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

fn run(command: &mut Command) -> io::Result<Vec<u8>> {
    let output = command.output()?;
    if !output.status.success() {
        // restic diagnostics can contain private paths.
        return Err(io::Error::other(format!(
            "restic exited with {}",
            output.status
        )));
    }
    Ok(output.stdout)
}

fn list_files(root: &Path, relative: &Path, files: &mut File) -> io::Result<()> {
    for entry in fs::read_dir(root.join(relative))? {
        let entry = entry?;
        let name = entry.file_name();
        if name == OsStr::new("cache") || name == OsStr::new(".staging") {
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
