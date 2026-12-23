//! Backup policy and publication shared by the CLI and Actions view.

use crate::backup::{self, Role};
use crate::canon::Canon;
use crate::keyfile::{require_outside_data_root, resolve};
use crate::restic::{self, Repository};
use crate::transfer::{expand_user, Context, TransferError};
use std::ffi::CString;
use std::fs::{self, OpenOptions};
use std::os::unix::{
    ffi::OsStrExt,
    fs::{OpenOptionsExt, PermissionsExt},
};
use std::path::{Path, PathBuf};

const CONFIGURE: &str = "configure a local repository with RESTIC_REPOSITORY (or backup_targets)";
const PASSWORD: &str =
    "set RESTIC_PASSWORD_FILE to a readable, nonempty file outside the vault and repository";
const INSTALL: &str = "install restic and make it available on PATH";

fn error(message: impl Into<String>) -> TransferError {
    TransferError::new("RuntimeError", message)
}

fn restic_error(action: &str) -> TransferError {
    error(format!(
        "restic {action} failed; check repository access and the configured credential"
    ))
}

pub struct Backups<'a> {
    pub context: &'a Context,
    pub allowed: Option<&'a [String]>,
}

impl Backups<'_> {
    fn allowed_paths(&self, paths: Vec<PathBuf>) -> Result<Vec<PathBuf>, TransferError> {
        let mut result = Vec::new();
        for path in paths {
            let path = self.validate_location(&path)?;
            if self.is_allowed(&path) && !result.contains(&path) {
                result.push(path);
            }
        }
        Ok(result)
    }

    fn validate_location(&self, path: &Path) -> Result<PathBuf, TransferError> {
        let ctx = self.context;
        let path = resolve(path);
        if ctx.backup_role()? == Role::Corporate && !ctx.cloud_synced(&path).is_empty() {
            return Err(error("backup target is in a cloud-synced folder; configure a local repository on a corporate machine"));
        }
        if path.starts_with(resolve(&ctx.root)) || resolve(&ctx.root).starts_with(&path) {
            return Err(error(
                "configure a repository outside the vault that does not contain it",
            ));
        }
        Ok(path)
    }

    fn is_allowed(&self, path: &Path) -> bool {
        self.allowed.is_none_or(|allowed| {
            allowed
                .iter()
                .any(|item| resolve(&expand_user(Path::new(item), &self.context.home)) == path)
        })
    }

    fn approved_location(&self, path: &Path) -> Result<PathBuf, TransferError> {
        let path = self.validate_location(path)?;
        if !self.is_allowed(&path) {
            return Err(error("backup target is not allowed by plugin policy; configure a target the policy lists"));
        }
        Ok(path)
    }

    fn repository(&self, path: PathBuf) -> Result<Repository, TransferError> {
        let ctx = self.context;
        let binary = restic::executable().ok_or_else(|| error(INSTALL))?;
        let password = std::env::var_os("RESTIC_PASSWORD_FILE")
            .filter(|value| !value.is_empty())
            .map(|value| resolve(&expand_user(Path::new(&value), &ctx.home)))
            .ok_or_else(|| error(PASSWORD))?;
        if require_outside_data_root(&password, &ctx.root).is_err()
            || password.starts_with(&path)
            || !OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
                .open(&password)
                .and_then(|file| file.metadata())
                .is_ok_and(|meta| meta.is_file() && meta.len() > 0)
        {
            return Err(error(PASSWORD));
        }
        Ok(Repository::new(path, &binary, &password))
    }

    pub fn create(&self) -> Result<String, TransferError> {
        let configured = self.context.backup_locations(None)?;
        if configured.is_empty() {
            return Err(error(CONFIGURE));
        }
        let repositories = self
            .allowed_paths(configured)?
            .into_iter()
            .map(|path| self.repository(path))
            .collect::<Result<Vec<_>, _>>()?;
        if repositories.is_empty() {
            return Err(error(
                "no backup target is allowed by plugin policy; configure a target the policy lists",
            ));
        }
        let mut output = String::new();
        for repo in &repositories {
            let _lock = crate::lock::acquire_parent(&repo.path.join("config"))?;
            init(repo)?;
            let id = repo
                .backup(&self.context.root)
                .map_err(|_| restic_error("backup"))?;
            self.verify_snapshot(repo, &id)?;
            repo.retain().map_err(|_| restic_error("retention"))?;
            let path = repo.path.join("snapshots").join(id);
            output.push_str(&format!(
                "backup written and verified: {}\n",
                path.display()
            ));
        }
        self.emit("backup.create", "targets", repositories.len())?;
        Ok(output)
    }

    fn select_latest(&self) -> Result<Option<(Repository, String)>, TransferError> {
        let paths = self.allowed_paths(self.context.backup_locations(None)?)?;
        let mut latest = None;
        for path in paths
            .into_iter()
            .filter(|path| path.join("config").is_file())
        {
            let repo = self.repository(path)?;
            if let Some((time, id)) = repo.latest().map_err(|_| restic_error("snapshots"))? {
                if latest.as_ref().is_none_or(|(newest, _, _)| time > *newest) {
                    latest = Some((time, repo, id));
                }
            }
        }
        Ok(latest.map(|(_, repo, id)| (repo, id)))
    }

    pub fn verify(&self, file: Option<&Path>) -> Result<Option<String>, TransferError> {
        let file = file.map(|path| expand_user(path, &self.context.home));
        let selected = match file.as_deref() {
            Some(path) => match restic::reference(path) {
                Some((repo, id)) => Some((
                    self.repository(self.approved_location(repo)?)?,
                    id.to_owned(),
                )),
                None => None,
            },
            None => self.select_latest()?,
        };
        if let Some((repo, id)) = selected {
            let count = self.verify_snapshot(&repo, &id)?;
            return Ok(Some(format!(
                "ok: {id} restores and verifies, {count} file(s)\n"
            )));
        }

        let path = match file {
            Some(path) => path,
            None => {
                let paths = self.allowed_paths(self.context.configured_targets()?)?;
                let Some(path) = backup::latest(&paths)? else {
                    return Ok(None);
                };
                path
            }
        };
        let count = backup::verify(&path, &self.context.key_file, &self.context.root, None)
            .map_err(|failure| error(failure.message(&path)))?;
        Ok(Some(format!(
            "ok: {} decrypts, hash matches, {count} file(s)\n",
            path.file_name().unwrap_or_default().to_string_lossy()
        )))
    }

    fn verify_snapshot(&self, repo: &Repository, id: &str) -> Result<usize, TransferError> {
        let scratch = tempfile::tempdir_in("/tmp")?;
        let stage = scratch.path().join("vault");
        repo.restore(id, &stage)
            .map_err(|_| restic_error("verification"))?;
        self.check_tree(&stage, &stage, false)
    }

    pub fn restore(&self, file: &Path, destination: &Path) -> Result<String, TransferError> {
        let ctx = self.context;
        let corporate = ctx.backup_role()? == Role::Corporate;
        let destination = expand_user(destination, &ctx.home);
        if fs::symlink_metadata(&destination).is_ok() {
            return Err(error(
                "restore destination already exists; choose a new folder",
            ));
        }
        let name = destination
            .file_name()
            .ok_or_else(|| error("choose a new restore folder"))?;
        let parent = destination
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let parent = parent
            .canonicalize()
            .map_err(|_| error("create the parent of the restore folder first"))?;
        let dest = parent.join(name);
        let root = resolve(&ctx.root);
        if dest.starts_with(&root) || root.starts_with(&dest) {
            return Err(error(
                "choose a new restore folder outside the active vault",
            ));
        }
        if corporate && !ctx.cloud_synced(&dest).is_empty() {
            return Err(error("restore destination is in a cloud-synced folder; choose a local folder on a corporate machine"));
        }
        let file = expand_user(file, &ctx.home);
        let repo = restic::reference(&file)
            .map(|(path, id)| {
                let path = self.approved_location(path)?;
                if dest.starts_with(&path) || path.starts_with(&dest) {
                    return Err(error("choose a restore folder outside the repository"));
                }
                Ok((self.repository(path)?, id))
            })
            .transpose()?;
        let scratch = tempfile::tempdir_in(parent)?;
        let stage = scratch.path().join("vault");
        fs::DirBuilder::new().create(&stage)?;
        let count = if let Some((repo, id)) = repo {
            repo.restore(id, &stage)
                .map_err(|_| restic_error("restore"))?;
            self.check_tree(&stage, &stage, corporate)?
        } else {
            backup::restore_legacy(&file, &stage, &ctx.key_file, &ctx.root, ctx.backup_role()?)
                .map_err(|failure| error(failure.message(&file)))?
        };
        fs::set_permissions(&stage, fs::Permissions::from_mode(0o700))?;
        if corporate {
            let store = ctx.store();
            let info = store.read_yaml(&ctx.root.join("machine.yaml"), Canon::Null, true)?;
            store.write_yaml(&stage.join("machine.yaml"), &info)?;
        }
        publish(&stage, &dest)?;
        self.emit("backup.restore", "files", count)?;
        Ok(format!("restored {count} file(s) to {}\n", dest.display()))
    }

    fn check_tree(&self, root: &Path, dir: &Path, corporate: bool) -> Result<usize, TransferError> {
        let mut files = 0;
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let kind = entry.file_type()?;
            let path = entry.path();
            if dir == root && entry.file_name().eq_ignore_ascii_case("machine.yaml") {
                if !kind.is_file() {
                    return Err(error("snapshot holds an unsupported role marker"));
                }
                fs::remove_file(path)?;
                continue;
            }
            if kind.is_dir() {
                let count = self.check_tree(root, &path, corporate)?;
                if count == 0 {
                    fs::remove_dir(path)?;
                }
                files += count;
                continue;
            }
            let relative = path
                .strip_prefix(root)
                .map_err(|_| error("invalid restore stage entry"))?;
            if !kind.is_file() || relative.as_os_str().as_bytes().contains(&b'\\') {
                return Err(error(
                    "snapshot holds an unsupported entry; nothing restored",
                ));
            }
            if corporate
                && backup::job_hunt_path(&relative.to_string_lossy(), || {
                    self.context
                        .store()
                        .read_text(&path, None, false)
                        .ok()
                        .flatten()
                })
            {
                return Err(error(
                    "this backup holds job-hunt data; restore it on your personal machine",
                ));
            }
            files += 1;
        }
        Ok(files)
    }

    fn emit(&self, event: &str, field: &str, count: usize) -> Result<(), TransferError> {
        self.context.emit(
            event,
            Canon::Map(vec![
                (Canon::Str("status".into()), Canon::Str("ok".into())),
                (Canon::Str(field.into()), Canon::Int(count.into())),
            ]),
        )
    }
}

fn init(repo: &Repository) -> Result<(), TransferError> {
    if repo.path.join("config").exists() {
        return Ok(());
    }
    // Refuse an unknown directory. A previous careerbrew archive may
    // share this target and stays available for explicit recovery.
    for entry in fs::read_dir(&repo.path)? {
        let entry = entry?;
        if !entry.file_type()?.is_file()
            || !entry
                .file_name()
                .to_str()
                .is_some_and(|name| name.starts_with("careerbrew-") && name.ends_with(".cbk"))
        {
            return Err(error(
                "choose an empty restic repository folder or a folder with careerbrew archives",
            ));
        }
    }
    repo.init().map_err(|_| restic_error("init"))
}

fn publish(stage: &Path, dest: &Path) -> Result<(), TransferError> {
    let stage =
        CString::new(stage.as_os_str().as_bytes()).map_err(|_| error("invalid restore stage"))?;
    let dest = CString::new(dest.as_os_str().as_bytes())
        .map_err(|_| error("invalid restore destination"))?;
    // Both strings remain alive and point to NUL-terminated paths.
    #[cfg(target_os = "macos")]
    let status = unsafe { libc::renamex_np(stage.as_ptr(), dest.as_ptr(), libc::RENAME_EXCL) };
    #[cfg(target_os = "linux")]
    let status = unsafe {
        libc::renameat2(
            libc::AT_FDCWD,
            stage.as_ptr(),
            libc::AT_FDCWD,
            dest.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };
    if status != 0 {
        return Err(error(
            "could not publish the restore; check that the destination is absent and writable",
        ));
    }
    Ok(())
}
