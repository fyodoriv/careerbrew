//! Backup policy and publication shared by the CLI and Actions view.

use crate::backup::{self, Role};
use crate::canon::Canon;
use crate::keyfile::{require_outside_data_root, resolve};
use crate::restic::{self, Repository};
use crate::snapshot_stage::{self, Stage};
pub use crate::snapshot_stage::{signal, Signals};
use crate::transfer::{expand_user, map_get, Context, TransferError};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::ffi::{CString, OsStr};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::{
    ffi::OsStrExt,
    fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
};
use std::path::{Path, PathBuf};

const PASSWORD: &str =
    "set RESTIC_PASSWORD_FILE to a readable, nonempty file outside the vault and repository";
const UNREADABLE_ARCHIVE: &str = "could not read the backup archive; choose a readable backup file";
const UNREADABLE_DESTINATION: &str =
    "could not restore into the destination; choose a writable local folder with no conflicting files";
const BACKEND_PREFIX: &str = "configure a local repository path without a restic backend prefix";
const UNVERIFIED: &str =
    "warning: a newer snapshot is not verified; run `careerbrew backup create`\n";
const INSTALL: &str = if cfg!(target_os = "macos") {
    "restic was not found on PATH; install it with `brew install restic`"
} else {
    "restic was not found on PATH; install it with `sudo apt install restic`"
};

fn error(message: impl Into<String>) -> TransferError {
    TransferError::new("RuntimeError", message)
}

fn restic_error(action: &str, failure: io::Error) -> TransferError {
    if failure.kind() == io::ErrorKind::WouldBlock {
        return error("restic repository is locked; wait for active jobs or run `restic unlock` on the repository to remove stale locks");
    }
    error(format!(
        "restic {action} failed; check repository access and the configured credential"
    ))
}

fn restore_destination_error() -> TransferError {
    TransferError::new("OSError", UNREADABLE_DESTINATION)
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

    fn password(&self, paths: &[PathBuf], create: bool) -> Result<PathBuf, TransferError> {
        let ctx = self.context;
        let explicit = std::env::var_os("RESTIC_PASSWORD_FILE").filter(|value| !value.is_empty());
        let password = explicit.as_ref().map_or_else(
            || resolve(&ctx.key_file),
            |value| resolve(&expand_user(Path::new(value), &ctx.home)),
        );
        if require_outside_data_root(&password, &ctx.root).is_err()
            || paths.iter().any(|path| password.starts_with(path))
        {
            return Err(error(PASSWORD));
        }
        if explicit.is_none() && !password.exists() {
            let new_repositories = create
                && paths.iter().all(|path| !path.join("config").exists())
                && backup::latest(paths)?.is_none();
            backup::load_key(&ctx.root, &password, new_repositories)
                .map_err(|_| error("restore the vault backup key from your password manager"))?;
        }
        if !open_regular(&password)
            .and_then(|file| file.metadata())
            .is_ok_and(|meta| meta.len() > 0)
        {
            return Err(error(PASSWORD));
        }
        Ok(password)
    }

    fn repository(&self, path: PathBuf) -> Result<Repository, TransferError> {
        let binary = binary()?;
        let password = self.password(std::slice::from_ref(&path), false)?;
        Ok(Repository::new(path, &binary, &password))
    }

    pub fn create(&self, output: &mut String) -> Result<(), TransferError> {
        let ctx = self.context;
        if require_outside_data_root(&ctx.key_file, &ctx.root).is_err()
            || require_outside_data_root(
                &ctx.home.join(".config/careerbrew/backup-state"),
                &ctx.root,
            )
            .is_err()
        {
            return Err(error(
                "keep the vault backup key and backup state outside the vault",
            ));
        }
        let configured = ctx.configured_targets()?;
        let paths = self.allowed_paths(configured)?;
        if paths.is_empty() {
            return Err(error(
                "no backup target is allowed by plugin policy; configure a target the policy lists",
            ));
        }
        let root = ctx.root.canonicalize().map_err(|_| {
            error("vault folder is missing; connect its disk or check CAREERBREW_HOME")
        })?;
        let source = manifest(&root, true)?;
        if source.is_empty() {
            return Err(error(
                "vault has no eligible files; check CAREERBREW_HOME before backing up",
            ));
        }
        // An event log and setup files alone are no records. Ten such backups
        // would prune every one that holds them.
        if !vault_has_files(&root)? {
            return Err(error(
                "No owner records found. Check CAREERBREW_HOME. Previous backups kept.",
            ));
        }
        let binary = match binary() {
            Ok(binary) => binary,
            Err(failure) => {
                let _ = ctx.emit(
                    "backup.create",
                    Canon::Map(vec![
                        (Canon::Str("status".into()), Canon::Str("fail".into())),
                        (
                            Canon::Str("error".into()),
                            Canon::Str("restic_missing".into()),
                        ),
                    ]),
                );
                return Err(failure);
            }
        };
        let password = self.password(&paths, true)?;
        let vault_tag = self
            .vault_tag(true)?
            .ok_or_else(|| error("cannot identify this vault"))?;
        let editing = fs::read_dir(root.join(EDITS)).is_ok_and(|mut left| left.next().is_some());
        for path in paths.iter().cloned() {
            snapshot_stage::check()?;
            let repo = Repository::new(path, &binary, &password);
            let config = repo.path.join("config");
            let _lock = crate::lock::acquire_parent_unless(&config, snapshot_stage::check)?;
            init(&repo)?;
            let pending = match self.save_and_compare(&repo, &root, &vault_tag, &source) {
                Ok(Some(id)) => id,
                first => {
                    // A file that changed or left during the read gets one more try.
                    snapshot_stage::check()?;
                    let current = manifest(&root, true)?;
                    if current == source || current.is_empty() {
                        return Err(first.err().unwrap_or_else(mismatch));
                    }
                    self.save_and_compare(&repo, &root, &vault_tag, &current)?
                        .ok_or_else(mismatch)?
                }
            };
            let id = repo
                .mark_verified(&pending, &vault_tag)
                .map_err(|failure| restic_error("mark verified", failure))?;
            let pruned = repo
                .retain(&vault_tag, &id)
                .map_err(|failure| restic_error("retention", failure))?;
            let path = repo.path.join("snapshots").join(id);
            output.push_str(&format!(
                "backup written and verified: {}\n",
                path.display()
            ));
            if !pruned {
                output.push_str("Clock moved backward. New backup kept. Pruning skipped. Check the date on this computer.\n");
            }
        }
        if editing {
            output.push_str("Backup complete. Temporary editing files excluded.\n");
        }
        self.emit("backup.create", "targets", paths.len())
    }

    fn save_and_compare(
        &self,
        repo: &Repository,
        root: &Path,
        vault_tag: &str,
        source: &Manifest,
    ) -> Result<Option<String>, TransferError> {
        let pending = repo
            .backup(root, vault_tag, source.keys())
            .map_err(|failure| restic_error("backup", failure))?;
        let scratch = Stage::new(&self.context.home, &Path::new("/tmp").canonicalize()?)?;
        repo.restore(&pending, &scratch)
            .map_err(|failure| restic_error("verification", failure))?;
        Ok((manifest(&scratch.path(), false)? == *source).then_some(pending))
    }

    fn vault_tag(&self, create: bool) -> Result<Option<String>, TransferError> {
        let ctx = self.context;
        let state = ctx.home.join(".config/careerbrew/backup-state/vaults");
        let location = format!(
            "{:x}",
            Sha256::digest(resolve(&ctx.root).as_os_str().as_bytes())
        );
        let file = state.join(location);
        if create {
            snapshot_stage::private_dir(&state)?;
            let _lock = crate::lock::acquire_parent(&file)?;
            if !file.try_exists()? {
                let mut tmp = tempfile::NamedTempFile::new_in(&state)?;
                write!(tmp, "{}", uuid::Uuid::new_v4().simple())?;
                tmp.as_file().sync_all()?;
                tmp.persist_noclobber(&file).map_err(|error| error.error)?;
            }
        }
        let mut id = String::new();
        match open_regular(&file) {
            Ok(mut file) => {
                file.read_to_string(&mut id)?;
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        }
        let id =
            uuid::Uuid::parse_str(&id).map_err(|_| error("vault backup identity is invalid"))?;
        Ok(Some(format!("careerbrew-vault-{}", id.simple())))
    }

    fn select_latest(
        &self,
        paths: &[PathBuf],
        vault_tag: Option<&str>,
    ) -> Result<Option<(Repository, String)>, TransferError> {
        let mut latest = None;
        let mut seen = None;
        // restic dates a snapshot by the real clock. One dated past it was
        // written while the clock ran ahead, and is not the newest (#3309).
        let limit = chrono::Utc::now() + chrono::Duration::hours(1);
        for path in paths {
            let repo = self.repository(path.clone())?;
            for snapshot in repo
                .verified(vault_tag)
                .map_err(|failure| restic_error("snapshots", failure))?
            {
                if vault_tag.is_none() && seen.as_ref().is_some_and(|tag| tag != &snapshot.vault) {
                    return Err(error("more than one vault has verified snapshots; run `restic snapshots --tag careerbrew-verified`, then `careerbrew backup verify <repository>/snapshots/<snapshot-id>`"));
                }
                seen = Some(snapshot.vault);
                // Any real date beats a future one, then the later date wins.
                let rank = (snapshot.time <= limit, snapshot.time);
                if latest.as_ref().is_none_or(|(best, _, _)| rank > *best) {
                    latest = Some((rank, repo.path.clone(), snapshot.id));
                }
            }
        }
        latest
            .map(|(_, path, id)| Ok((self.repository(path)?, id)))
            .transpose()
    }

    pub fn verify(&self, file: Option<&Path>) -> Result<Option<String>, TransferError> {
        let file = file.map(|path| expand_user(path, &self.context.home));
        if let Some(path) = file.as_deref() {
            let Some((repo, id)) = restic::reference(path) else {
                return self.verify_legacy(path).map(Some);
            };
            let tag = self.vault_tag(false)?;
            if tag.is_none() && vault_has_files(&self.context.root)? {
                return Err(no_vault_backup());
            }
            let repo = self.repository(self.approved_location(repo)?)?;
            return self.verify_snapshot(&repo, id, tag.as_deref()).map(Some);
        }

        let paths = self.allowed_paths(self.context.configured_targets()?)?;
        let mut repositories = Vec::new();
        let mut legacy = Vec::new();
        let mut unverified = false;
        for path in paths {
            let mut snapshots = path.join("config").is_file() && has_snapshot_files(&path)?;
            // An interrupted first backup leaves unverified snapshots beside old archives.
            if snapshots && backup::latest(std::slice::from_ref(&path))?.is_some() {
                snapshots = !self
                    .repository(path.clone())?
                    .verified(None)
                    .map_err(|failure| restic_error("snapshots", failure))?
                    .is_empty();
                unverified |= !snapshots;
            }
            if snapshots {
                repositories.push(path);
            } else {
                legacy.push(path);
            }
        }
        let tag = self.vault_tag(false)?;
        let unidentified = tag.is_none() && vault_has_files(&self.context.root)?;
        if !unidentified {
            if let Some((repo, id)) = self.select_latest(&repositories, tag.as_deref())? {
                return self.verify_snapshot(&repo, &id, tag.as_deref()).map(Some);
            }
        }
        // A legacy-only target is still useful after an upgrade. An
        // unidentified vault cannot choose an archive in a shared repository.
        if !unidentified && tag.is_none() {
            legacy.extend(repositories);
        }
        if let Some(path) = backup::latest(&legacy)? {
            let mut report = self.verify_legacy(&path)?;
            if unverified {
                report.push_str(UNVERIFIED);
            }
            return Ok(Some(report));
        }
        if unidentified || tag.is_some() {
            return Err(no_vault_backup());
        }
        Ok(None)
    }

    fn verify_legacy(&self, path: &Path) -> Result<String, TransferError> {
        if !path.try_exists()? {
            return Err(TransferError::new(
                "FileNotFoundError",
                format!("backup file not found: {}", path.display()),
            ));
        }
        let count = backup::verify(path, &self.context.key_file, &self.context.root, None)
            .map_err(|failure| error(failure.message(path)))?;
        Ok(format!(
            "ok: {} decrypts, hash matches, {count} file(s)\n",
            path.file_name().unwrap_or_default().to_string_lossy()
        ))
    }

    fn verify_snapshot(
        &self,
        repo: &Repository,
        id: &str,
        vault_tag: Option<&str>,
    ) -> Result<String, TransferError> {
        require_verified(repo, id, vault_tag)?;
        let scratch = Stage::new(&self.context.home, &Path::new("/tmp").canonicalize()?)?;
        repo.restore(id, &scratch)
            .map_err(|failure| restic_error("verification", failure))?;
        let count = manifest(&scratch.path(), false)?.len();
        Ok(format!("ok: {id} restores and verifies, {count} file(s)\n"))
    }

    pub fn restore(&self, file: &Path, destination: &Path) -> Result<String, TransferError> {
        let ctx = self.context;
        let role = ctx.backup_role()?;
        let corporate = role == Role::Corporate;
        let file = expand_user(file, &ctx.home);
        let reference = restic::reference(&file);
        if reference.is_none() {
            match fs::metadata(&file) {
                Ok(meta) if meta.is_file() => {}
                Err(failure) if failure.kind() == io::ErrorKind::NotFound => {
                    return Err(TransferError::new(
                        "FileNotFoundError",
                        format!("[Errno 2] No such file or directory: '{}'", file.display()),
                    ));
                }
                _ => return Err(TransferError::new("OSError", UNREADABLE_ARCHIVE)),
            }
        }
        // Python prints the folder as the person typed it.
        let typed = destination;
        let mut destination = expand_user(destination, &ctx.home);
        if destination
            .components()
            .any(|part| part == std::path::Component::ParentDir)
        {
            return Err(restore_destination_error());
        }
        // A link to a folder means that folder, as in Python. The checks below read the real one.
        if fs::symlink_metadata(&destination).is_ok_and(|meta| meta.is_symlink()) {
            if let Ok(real) = fs::canonicalize(&destination) {
                if real.is_dir() {
                    destination = real;
                }
            }
        }
        // A `.cbk` file restores into a folder that holds files, as in Python.
        // A restic snapshot needs an empty one: its tree replaces the folder.
        let (replace_empty, used) = match fs::symlink_metadata(&destination) {
            Ok(meta) if meta.is_dir() => match check_unused_destination(&destination) {
                Ok(_) => (true, false),
                Err(_) if reference.is_none() => (false, true),
                Err(refusal) => return Err(refusal),
            },
            Err(failure) if failure.kind() == io::ErrorKind::NotFound => (false, false),
            _ => return Err(restore_destination_error()),
        };
        let name = destination
            .file_name()
            .ok_or_else(|| error("choose a new restore folder"))?;
        let parent = destination
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let parent = resolve(parent);
        let dest = parent.join(name);
        let root = resolve(&ctx.root);
        // The text of a path can miss the same folder under another spelling.
        if dest.starts_with(&root)
            || root.starts_with(&dest)
            || within(&dest, &root)
            || within(&root, &dest)
        {
            return Err(error(
                "choose a new restore folder outside the active vault",
            ));
        }
        if corporate {
            let cloud = ctx.cloud_synced(&dest);
            if !cloud.is_empty() {
                return Err(error(format!("restore destination is in a cloud-synced folder ({cloud}); choose a local folder on a corporate machine")));
            }
        }
        if used {
            // Every refusal and every new file comes before a target changes.
            let prepared = backup::prepare_legacy(&file, &dest, &ctx.key_file, &ctx.root, role)
                .map_err(|failure| legacy_error(failure, &file))?;
            // The marker comes before the records, so a stop leaves none unmarked.
            // A link to a missing file is no marker.
            if corporate && fs::metadata(dest.join("machine.yaml")).is_err() {
                self.mark_corporate(&dest)?;
            }
            let left = prepared
                .leftovers
                .iter()
                .map(|path| typed.join(path))
                .collect::<Vec<_>>();
            let count = prepared
                .publish()
                .map_err(|failure| legacy_error(failure, &file))?;
            let mut answer = self.restored(count, typed)?;
            for path in left {
                answer.push_str(&format!(
                    "temp file of another restore, not touched: {} (delete it when no restore runs)\n",
                    path.display()
                ));
            }
            return Ok(answer);
        }
        let repo = reference
            .map(|(path, id)| {
                let path = self.approved_location(path)?;
                if dest.starts_with(&path) || path.starts_with(&dest) {
                    return Err(error("choose a restore folder outside the repository"));
                }
                Ok((self.repository(path)?, id))
            })
            .transpose()?;
        if let Some((repo, id)) = &repo {
            require_verified(repo, id, None)?;
        }
        let stage_parent = parent
            .ancestors()
            .find(|ancestor| ancestor.is_dir())
            .ok_or_else(restore_destination_error)?;
        let scratch =
            Stage::new(&ctx.home, stage_parent).map_err(|_| restore_destination_error())?;
        let stage = scratch.path();
        let publication = if corporate && repo.is_some() {
            scratch.publication_path()
        } else {
            stage.clone()
        };
        snapshot_stage::private_dir(&publication).map_err(|_| restore_destination_error())?;
        if corporate {
            self.mark_corporate(&publication)?;
        }
        let count = if let Some((repo, id)) = repo {
            repo.restore(id, &scratch)
                .map_err(|failure| restic_error("restore", failure))?;
            let count = self.check_tree(&stage, &stage, corporate)?;
            if corporate {
                // Only checked records enter the role-marked publication tree.
                for entry in fs::read_dir(&stage)? {
                    snapshot_stage::check()?;
                    let entry = entry?;
                    fs::rename(entry.path(), publication.join(entry.file_name()))
                        .map_err(|_| restore_destination_error())?;
                }
            }
            count
        } else {
            backup::restore_legacy(&file, &stage, &ctx.key_file, &ctx.root, role)
                .map_err(|failure| legacy_error(failure, &file))?
        };
        fs::set_permissions(&publication, fs::Permissions::from_mode(0o700))
            .map_err(|_| restore_destination_error())?;
        snapshot_stage::check()?;
        fs::create_dir_all(&parent).map_err(|_| restore_destination_error())?;
        if parent.canonicalize()? != parent {
            return Err(error("restore parent changed during the restore"));
        }
        publish(&publication, &dest, replace_empty)?;
        self.restored(count, typed)
    }

    fn restored(&self, count: usize, typed: &Path) -> Result<String, TransferError> {
        self.emit("backup.restore", "files", count)?;
        Ok(format!("restored {count} file(s) to {}\nthe machine role is not part of a backup: a folder restored on a corporate machine is marked corporate; check with `CAREERBREW_HOME=<folder> careerbrew machine show`\n", typed.display()))
    }

    fn mark_corporate(&self, folder: &Path) -> Result<(), TransferError> {
        let store = self.context.store();
        let marker = self.context.root.join("machine.yaml");
        let info = store.read_yaml(&marker, Canon::Null, true)?;
        if !matches!(map_get(&info, "role"), Some(Canon::Str(role)) if role == "corporate") {
            return Err(error("the machine role changed during the restore"));
        }
        store
            .write_yaml(&folder.join("machine.yaml"), &info)
            .map_err(|_| restore_destination_error())
    }

    fn check_tree(&self, root: &Path, dir: &Path, corporate: bool) -> Result<usize, TransferError> {
        let mut files = 0;
        for entry in fs::read_dir(dir)? {
            snapshot_stage::check()?;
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
                    "this backup holds job-hunt data; restore it on your personal machine, never on a corporate one",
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

fn legacy_error(failure: backup::BackupError, file: &Path) -> TransferError {
    use backup::BackupError;
    let message = match failure {
        BackupError::Io => UNREADABLE_ARCHIVE.into(),
        BackupError::ReadArchive | BackupError::InvalidNames => {
            "could not read the backup archive; verify it and choose a readable backup file".into()
        }
        BackupError::RestoreDestination => UNREADABLE_DESTINATION.into(),
        _ => failure.message(file),
    };
    TransferError::new(failure.python_kind(), message)
}

fn mismatch() -> TransferError {
    error("restored files differ from the source; backup remains unverified")
}

fn no_vault_backup() -> TransferError {
    error("this vault has no backup; run `careerbrew backup create`")
}

fn has_snapshot_files(repo: &Path) -> io::Result<bool> {
    match fs::read_dir(repo.join("snapshots")) {
        Ok(mut entries) => Ok(entries.next().transpose()?.is_some()),
        Err(failure) if failure.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(failure) => Err(failure),
    }
}

fn binary() -> Result<PathBuf, TransferError> {
    restic::executable().ok_or_else(|| TransferError::new("ResticMissing", INSTALL))
}

fn require_verified(
    repo: &Repository,
    id: &str,
    vault_tag: Option<&str>,
) -> Result<(), TransferError> {
    if !repo
        .is_verified(id, vault_tag)
        .map_err(|failure| restic_error("verification", failure))?
    {
        return Err(error(
            "snapshot is absent, unverified, or belongs to another vault; choose a verified snapshot",
        ));
    }
    Ok(())
}

/// Reject a named-user shorthand before resolving any configured location.
pub fn validate_path(path: &Path) -> Result<(), TransferError> {
    let bytes = path.as_os_str().as_bytes();
    if bytes.is_empty() {
        return Err(error("backup paths cannot be empty"));
    }
    if bytes.starts_with(b"~") && bytes != b"~" && !bytes.starts_with(b"~/") {
        return Err(error(
            "use an absolute path or ~/; paths starting with ~name/ are unsupported",
        ));
    }
    Ok(())
}

pub fn validate_repository(path: &Path) -> Result<(), TransferError> {
    validate_path(path)?;
    let prefix = path
        .as_os_str()
        .as_bytes()
        .split(|byte| *byte == b'/')
        .next()
        .unwrap_or_default();
    if prefix.contains(&b':') {
        return Err(error(BACKEND_PREFIX));
    }
    Ok(())
}

/// A list splits at `:`, which would cut `sftp:host:/path` into local folders.
pub(crate) fn validate_repository_list(list: &OsStr) -> Result<(), TransferError> {
    const BACKENDS: [&[u8]; 9] = [
        b"sftp", b"s3", b"rest", b"local", b"rclone", b"b2", b"gs", b"azure", b"swift",
    ];
    let mut words = list.as_bytes().split(|byte| *byte == b':').peekable();
    while let Some(word) = words.next() {
        if words.peek().is_some() && BACKENDS.contains(&word) {
            return Err(error(BACKEND_PREFIX));
        }
    }
    Ok(())
}

pub fn validate_repository_env() -> Result<(), TransferError> {
    if std::env::var_os("RESTIC_REPOSITORY_FILE").is_some() {
        return Err(error(
            "unset RESTIC_REPOSITORY_FILE and configure a local RESTIC_REPOSITORY path",
        ));
    }
    if std::env::var_os("RESTIC_PASSWORD").is_some_and(|value| !value.is_empty()) {
        return Err(error(
            "unset RESTIC_PASSWORD and use RESTIC_PASSWORD_FILE for a custom credential",
        ));
    }
    if std::env::var_os("RESTIC_PASSWORD_COMMAND").is_some_and(|value| !value.is_empty()) {
        return Err(error(
            "unset RESTIC_PASSWORD_COMMAND and use RESTIC_PASSWORD_FILE for a custom credential",
        ));
    }
    if let Some(path) = std::env::var_os("RESTIC_REPOSITORY").filter(|path| !path.is_empty()) {
        validate_repository(Path::new(&path))?;
    }
    Ok(())
}

pub fn sweep(home: &Path) -> Result<(), TransferError> {
    snapshot_stage::sweep(home).map_err(|_| error("could not clean old backup staging folders"))
}

fn open_regular(path: &Path) -> io::Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("backup input must be a regular file"));
    }
    Ok(file)
}

type Manifest = BTreeMap<PathBuf, (u64, [u8; 32])>;

/// Where `data edit` keeps the plaintext copy it edits.
const EDITS: &str = ".edit";

fn excluded_source(name: &OsStr, at_root: bool, is_dir: bool) -> bool {
    name == "cache"
        || name == ".staging"
        || (at_root
            && ((name == EDITS && is_dir)
                || name.eq_ignore_ascii_case("machine.yaml")
                || name == crate::lock::MODE_LOCK))
}

fn vault_has_files(root: &Path) -> io::Result<bool> {
    let entries = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(failure) if failure.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(failure) => return Err(failure),
    };
    fn has_file(entries: fs::ReadDir, at_root: bool, event_log: &Path) -> io::Result<bool> {
        for entry in entries {
            snapshot_stage::check()?;
            let entry = entry?;
            let name = entry.file_name();
            let kind = entry.file_type()?;
            // Finder files and unused locks come with a folder that holds no records.
            // Nor do written pages (`out/`) and a write that never finished.
            if name == ".DS_Store"
                || (at_root && name == "out" && kind.is_dir())
                || (kind.is_file() && crate::atomic::is_tmp_name(&name.to_string_lossy()))
                || (name.as_bytes().ends_with(b".lock")
                    && kind.is_file()
                    && entry.metadata()?.len() == 0)
            {
                continue;
            }
            // These setup files do not make a fresh vault a data source.
            if excluded_source(&name, at_root, kind.is_dir())
                || (at_root && (name == crate::store::TERMS_FILE || name == ".plaintext"))
                || (at_root && name == crate::lock::UPDATE_LOCK)
            {
                continue;
            }
            let path = entry.path();
            // Verification can create this log on a fresh machine.
            if (kind.is_file() && path != event_log)
                || (kind.is_dir() && has_file(fs::read_dir(path)?, false, event_log)?)
            {
                return Ok(true);
            }
        }
        Ok(false)
    }
    has_file(entries, true, &root.join("logs/events.jsonl"))
}

fn manifest(root: &Path, source: bool) -> Result<Manifest, TransferError> {
    fn collect(root: &Path, dir: &Path, source: bool, files: &mut Manifest) -> io::Result<()> {
        for entry in fs::read_dir(dir)? {
            snapshot_stage::check()?;
            let entry = entry?;
            let name = entry.file_name();
            let kind = entry.file_type()?;
            if source && excluded_source(&name, dir == root, kind.is_dir()) {
                continue;
            }
            let path = entry.path();
            if kind.is_dir() {
                collect(root, &path, source, files)?;
            } else if kind.is_file() {
                let relative = path.strip_prefix(root).map_err(io::Error::other)?;
                if relative.as_os_str().as_bytes().contains(&b'\\') {
                    return Err(io::Error::other("unsupported backup file name"));
                }
                let mut file = open_regular(&path)?;
                let mut bytes = 0;
                let mut hash = Sha256::new();
                let mut buffer = [0_u8; 16 * 1024];
                loop {
                    snapshot_stage::check()?;
                    let count = file.read(&mut buffer)?;
                    if count == 0 {
                        break;
                    }
                    bytes += count as u64;
                    hash.update(&buffer[..count]);
                }
                files.insert(relative.into(), (bytes, hash.finalize().into()));
            } else if !source {
                return Err(io::Error::other("unexpected snapshot entry"));
            }
        }
        Ok(())
    }
    let mut files = BTreeMap::new();
    collect(root, root, source, &mut files).map_err(|_| {
        if source {
            error("cannot read every eligible vault file; check vault access")
        } else {
            error("cannot read every staged file; snapshot remains unverified")
        }
    })?;
    Ok(files)
}

fn init(repo: &Repository) -> Result<(), TransferError> {
    if repo.path.join("config").exists() {
        return Ok(());
    }
    // Refuse an unknown directory. A previous careerbrew archive may
    // share this target and stays available for explicit recovery.
    for entry in fs::read_dir(&repo.path)? {
        let entry = entry?;
        if entry.file_name() == ".DS_Store" && entry.file_type()?.is_file() {
            continue;
        }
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
    repo.init().map_err(|failure| restic_error("init", failure))
}

/// Whether `path` or a folder above it is `folder` itself, by device and inode.
fn within(path: &Path, folder: &Path) -> bool {
    let id = |path: &Path| fs::metadata(path).ok().map(|meta| (meta.dev(), meta.ino()));
    id(folder).is_some_and(|want| path.ancestors().any(|above| id(above) == Some(want)))
}

fn check_unused_destination(dest: &Path) -> Result<bool, TransferError> {
    let mut finder_metadata = false;
    for entry in fs::read_dir(dest).map_err(|_| restore_destination_error())? {
        let entry = entry.map_err(|_| restore_destination_error())?;
        if entry.file_name() == ".DS_Store"
            && entry
                .file_type()
                .map_err(|_| restore_destination_error())?
                .is_file()
        {
            finder_metadata = true;
        } else {
            return Err(error(
                "restore destination already exists and contains files; choose an empty folder",
            ));
        }
    }
    Ok(finder_metadata)
}

fn publish(stage: &Path, dest: &Path, replace_empty: bool) -> Result<(), TransferError> {
    if replace_empty {
        if check_unused_destination(dest)? {
            let finder = dest.join(".DS_Store");
            let saved = stage.with_file_name("finder-metadata");
            fs::rename(&finder, &saved).map_err(|_| restore_destination_error())?;
            if !fs::symlink_metadata(&saved).is_ok_and(|meta| meta.is_file()) {
                let _ = rename_exclusive(&saved, &finder);
                return Err(restore_destination_error());
            }
            let restored_finder = stage.join(".DS_Store");
            if (!restored_finder.exists() && fs::copy(&saved, restored_finder).is_err())
                || fs::rename(stage, dest).is_err()
            {
                let _ = rename_exclusive(&saved, &finder);
                return Err(restore_destination_error());
            }
            return Ok(());
        }
        // Renaming a directory over an existing directory fails if it has
        // gained any entries or was replaced by a file or link.
        return fs::rename(stage, dest).map_err(|_| restore_destination_error());
    }
    rename_exclusive(stage, dest).map_err(|_| restore_destination_error())
}

fn rename_exclusive(stage: &Path, dest: &Path) -> io::Result<()> {
    let stage = CString::new(stage.as_os_str().as_bytes())?;
    let dest = CString::new(dest.as_os_str().as_bytes())?;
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
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mode_lock_is_not_a_vault_record() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(".encryption.lock"), "").unwrap();
        assert!(!vault_has_files(dir.path()).unwrap());
        assert!(manifest(dir.path(), true).unwrap().is_empty());
    }

    #[test]
    fn a_folder_is_found_under_another_spelling() {
        let base = std::env::temp_dir().join(format!("cb-within-{}", std::process::id()));
        fs::create_dir_all(base.join("data/work")).unwrap();
        std::os::unix::fs::symlink(base.join("data"), base.join("alias")).unwrap();
        assert!(within(&base.join("alias/new"), &base.join("data")));
        assert!(within(&base.join("data/work"), &base.join("alias")));
        assert!(!within(&base.join("other"), &base.join("data")));
        fs::remove_dir_all(base).unwrap();
    }
}
