//! Reader for encrypted tar.gz backups written before restic.

use crate::atomic::{is_tmp_name, stage_bytes, Staged};
use crate::{json_yaml, keyfile, VaultError};
use base64::{engine::general_purpose, Engine as _};
use flate2::read::GzDecoder;
use sha2::{Digest, Sha256};
use std::io::Read;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Only these personal folders allow agent reads. Offers have a further restriction.
pub(crate) const AGENT_READABLE_DIRS: &[&str] = &["jobs", "tutor", "prep", "linkedin"];

/// Corporate setup and both restore formats also refuse CVs and applications.
pub fn personal_dirs() -> impl Iterator<Item = &'static str> {
    AGENT_READABLE_DIRS.iter().copied().chain(["career-ops"])
}

pub const REPORTS_DIR: &str = "reports";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Personal,
    Corporate,
}

#[derive(Debug)]
pub enum BackupError {
    Io,
    RestoreDestination,
    Value,
    Verification,
    HashMismatch,
    NameMismatch,
    ReadArchive,
    InvalidNames,
    DestinationLink,
    /// The destination disk reads two names of the archive as one.
    NameCollision,
    Role,
    Interrupted,
    /// A rename failed after the first one could have happened.
    PartlyReplaced,
    Key(keyfile::KeyError),
}

impl BackupError {
    pub fn python_kind(&self) -> &'static str {
        match self {
            Self::Io | Self::RestoreDestination | Self::NameCollision | Self::PartlyReplaced => {
                "OSError"
            }
            Self::Value => "ValueError",
            Self::Verification | Self::HashMismatch | Self::NameMismatch => "RuntimeError",
            Self::ReadArchive => "ReadError",
            Self::InvalidNames | Self::DestinationLink => "RuntimeError",
            Self::Role => "RoleError",
            Self::Interrupted => "KeyboardInterrupt",
            Self::Key(error) => match error {
                keyfile::KeyError::InsideDataRoot => "ValueError",
                keyfile::KeyError::Missing(_) => "FileNotFoundError",
                keyfile::KeyError::MissingWithSealedData => "VaultError",
                keyfile::KeyError::Empty(_) | keyfile::KeyError::Io(_) => "OSError",
                keyfile::KeyError::UnknownUser => "RuntimeError",
            },
        }
    }

    pub fn message(&self, archive: &Path) -> String {
        let name = archive.file_name().unwrap_or_default().to_string_lossy();
        match self {
            Self::NameCollision => "Two archive names collide on this disk. Nothing restored. Restore on a disk that tells upper and lower case apart.".into(),
            Self::Verification => format!("backup {name} failed verification: wrong key or corrupted file"),
            Self::HashMismatch => format!("backup {name} hash mismatch"),
            Self::NameMismatch => format!("backup {name} content does not match its name"),
            Self::InvalidNames => format!("backup {name} holds file name(s) careerbrew never writes; nothing restored"),
            Self::DestinationLink => "restore destination holds a link on a restored path; remove the link or choose an empty folder; nothing restored".into(),
            Self::Role => "this backup holds job-hunt data; restore it on your personal machine, never on a corporate one".into(),
            Self::Key(error) => error.to_string(),
            Self::Value => "invalid backup key".into(),
            Self::Interrupted => "restore interrupted; nothing was replaced; run the restore again".into(),
            Self::PartlyReplaced => "restore failed; some files can be replaced already; fix the destination and run the restore again".into(),
            Self::ReadArchive => "backup archive cannot be read".into(),
            Self::Io | Self::RestoreDestination => "backup file operation failed".into(),
        }
    }
}

impl From<std::io::Error> for BackupError {
    fn from(_: std::io::Error) -> Self {
        Self::Io
    }
}

impl From<keyfile::KeyError> for BackupError {
    fn from(error: keyfile::KeyError) -> Self {
        Self::Key(error)
    }
}

fn sha(raw: &[u8]) -> String {
    Sha256::digest(raw)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

pub fn load_key(root: &Path, path: &Path, create: bool) -> Result<String, BackupError> {
    let has_sealed = || keyfile::has_sealed_data(root);
    let facts = keyfile::KeyFacts {
        env_key_file: None,
        home: Path::new("/synthetic-home"),
        data_root: root,
        has_sealed_data: &has_sealed,
    };
    let bytes = keyfile::load_key(create, Some(path), &facts)?;
    String::from_utf8(bytes).map_err(|_| BackupError::Value)
}

fn cipher(key: &str) -> Result<fernet::Fernet, BackupError> {
    fernet::Fernet::new(key).ok_or(BackupError::Value)
}

/// Strict URL-safe base64 is a separate archive boundary. Unlike vault reads,
/// extra padding and every trailing byte are refused before Fernet decrypts.
pub fn decrypt_archive(raw: &[u8], key: &str) -> Result<Vec<u8>, BackupError> {
    if raw.is_empty() || !raw.len().is_multiple_of(4) {
        return Err(BackupError::Verification);
    }
    general_purpose::URL_SAFE
        .decode(raw)
        .map_err(|_| BackupError::Verification)?;
    let token = std::str::from_utf8(raw).map_err(|_| BackupError::Verification)?;
    crate::decrypt_like_python(&cipher(key)?, token).map_err(|VaultError| BackupError::Verification)
}

fn read_archive(path: &Path, key_path: &Path, root: &Path) -> Result<Vec<u8>, BackupError> {
    let raw = std::fs::read(path)?;
    let key = load_key(root, key_path, false)?;
    decrypt_archive(&raw, &key)
}

pub fn verify(
    path: &Path,
    key_path: &Path,
    root: &Path,
    expect_sha: Option<&str>,
) -> Result<usize, BackupError> {
    let raw = read_archive(path, key_path, root)?;
    let digest = sha(&raw);
    if expect_sha.is_some_and(|expected| expected != digest) {
        return Err(BackupError::HashMismatch);
    }
    let name_matches = path
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.rsplit('-').next())
        .is_some_and(|suffix| suffix.starts_with(&digest[..12]));
    if !name_matches {
        return Err(BackupError::NameMismatch);
    }
    let decoder = GzDecoder::new(raw.as_slice());
    let mut tar = tar::Archive::new(decoder);
    let mut count = 0;
    for entry in tar.entries().map_err(|_| BackupError::ReadArchive)? {
        entry.map_err(|_| BackupError::ReadArchive)?;
        count += 1;
    }
    Ok(count)
}

pub fn latest(targets: &[PathBuf]) -> Result<Option<PathBuf>, BackupError> {
    let mut found = Vec::new();
    for target in targets {
        if !target.exists() {
            continue;
        }
        found.extend(
            std::fs::read_dir(target)?
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| {
                    path.file_name()
                        .and_then(|name| name.to_str())
                        .is_some_and(|name| {
                            name.starts_with("careerbrew-") && name.ends_with(".cbk")
                        })
                }),
        );
    }
    found.sort_by_key(|path| path.file_name().unwrap_or_default().to_owned());
    Ok(found.pop())
}

#[derive(Debug)]
struct Member {
    name: String,
    data: Vec<u8>,
    mode: u32,
    modified: SystemTime,
}

fn member_mtime<R: Read>(entry: &mut tar::Entry<'_, R>) -> Result<SystemTime, BackupError> {
    if let Some(pax) = entry.pax_extensions()? {
        for field in pax {
            let field = field?;
            if field.key_bytes() == b"mtime" {
                let seconds: f64 = field
                    .value()
                    .map_err(|_| BackupError::ReadArchive)?
                    .parse()
                    .map_err(|_| BackupError::ReadArchive)?;
                let duration = Duration::try_from_secs_f64(seconds.abs())
                    .map_err(|_| BackupError::ReadArchive)?;
                return if seconds.is_sign_negative() {
                    UNIX_EPOCH.checked_sub(duration)
                } else {
                    UNIX_EPOCH.checked_add(duration)
                }
                .ok_or(BackupError::ReadArchive);
            }
        }
    }
    let seconds = entry
        .header()
        .mtime()
        .map_err(|_| BackupError::ReadArchive)?;
    UNIX_EPOCH
        .checked_add(Duration::from_secs(seconds))
        .ok_or(BackupError::ReadArchive)
}

fn members(raw: &[u8]) -> Result<Vec<Member>, BackupError> {
    let decoder = GzDecoder::new(raw);
    let mut tar = tar::Archive::new(decoder);
    let mut result = Vec::new();
    for entry in tar.entries().map_err(|_| BackupError::ReadArchive)? {
        let mut entry = entry.map_err(|_| BackupError::ReadArchive)?;
        let name = entry
            .path()
            .map_err(|_| BackupError::ReadArchive)?
            .to_str()
            .ok_or(BackupError::InvalidNames)?
            .to_owned();
        let mut data = Vec::new();
        entry.read_to_end(&mut data)?;
        result.push(Member {
            name,
            data,
            mode: entry.header().mode().unwrap_or(0o600) & 0o777,
            modified: member_mtime(&mut entry)?,
        });
    }
    Ok(result)
}

fn normalized(name: &str) -> String {
    let absolute = name.starts_with('/');
    let mut parts = Vec::new();
    for part in name.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if parts.last().is_some_and(|last| *last != "..") {
                    parts.pop();
                } else if !absolute {
                    parts.push(part);
                }
            }
            _ => parts.push(part),
        }
    }
    let body = parts.join("/");
    if absolute {
        format!("/{body}")
    } else if body.is_empty() {
        ".".into()
    } else {
        body
    }
}

fn plain_name(member: &Member) -> bool {
    !member.name.starts_with('/')
        && !member.name.contains('\\')
        && !member.name.split('/').any(|part| part == "..")
        && member.name == normalized(&member.name)
}

/// Paths relative to the output folder.
pub fn personal_output(rest: &str) -> bool {
    (rest.starts_with("interview-") && rest.ends_with(".md"))
        || rest == "strategy.md"
        || rest == "progress.html"
        || rest
            .split_once('/')
            .is_some_and(|(dir, _)| dir == REPORTS_DIR)
}

fn profile_has_job_hunt(text: &str) -> bool {
    let Ok(value) = json_yaml::yaml_read(text) else {
        return true;
    };
    match value {
        crate::canon::Canon::Null => text.lines().any(|line| {
            let line = line.trim();
            !line.is_empty() && !line.starts_with('#')
        }),
        crate::canon::Canon::Map(items) => items.iter().any(|(key, _)| {
            matches!(key, crate::canon::Canon::Str(key) if matches!(key.trim(), "target_salary" | "remote_preference" | "want_to_learn"))
        }),
        _ => true,
    }
}

fn goal_rows<'a>(
    value: &'a crate::canon::Canon,
    key: &str,
) -> Option<Vec<&'a crate::canon::Canon>> {
    let crate::canon::Canon::Map(items) = value else {
        return None;
    };
    match items
        .iter()
        .find(|(name, _)| matches!(name, crate::canon::Canon::Str(name) if name == key))
        .map(|(_, value)| value)
    {
        None | Some(crate::canon::Canon::Null) => Some(Vec::new()),
        Some(crate::canon::Canon::List(rows)) => Some(rows.iter().collect()),
        _ => None,
    }
}

fn goals_have_job_hunt(text: &str) -> bool {
    let Ok(value) = json_yaml::yaml_read(text) else {
        return true;
    };
    match &value {
        crate::canon::Canon::Null => false,
        crate::canon::Canon::Map(items) if items.is_empty() => false,
        crate::canon::Canon::Map(_) => {
            let Some(queue) = goal_rows(&value, "queue") else {
                return true;
            };
            let Some(history) = goal_rows(&value, "history") else {
                return true;
            };
            let upcoming = match &value {
                crate::canon::Canon::Map(items) => items
                    .iter()
                    .find(|(name, _)| matches!(name, crate::canon::Canon::Str(name) if name == "upcoming"))
                    .map(|(_, value)| value),
                _ => None,
            };
            queue
                .into_iter()
                .chain(history)
                .chain(upcoming.filter(|value| !matches!(value, crate::canon::Canon::Null)))
                .any(|goal| match goal {
                crate::canon::Canon::Map(items) => items.iter().any(|(name, value)| {
                    matches!(name, crate::canon::Canon::Str(name) if name == "kind")
                        && matches!(value, crate::canon::Canon::Str(kind) if matches!(kind.as_str(), "interview" | "job-search"))
                }),
                _ => true,
            })
        }
        _ => true,
    }
}

fn open_member(data: &[u8], key: &str) -> Result<String, BackupError> {
    let raw = if data.starts_with(crate::MAGIC) {
        crate::open(Some(key), data).map_err(|_| BackupError::Verification)?
    } else {
        data.to_vec()
    };
    String::from_utf8(raw).map_err(|_| BackupError::Value)
}

fn job_hunt_member(member: &Member, key: &str) -> bool {
    job_hunt_path(&member.name, || open_member(&member.data, key).ok())
}

pub(crate) fn job_hunt_path(name: &str, read: impl FnOnce() -> Option<String>) -> bool {
    let name = name.to_lowercase();
    if name
        .split('/')
        .next()
        .is_some_and(|first| personal_dirs().any(|dir| dir == first))
        || name.strip_prefix("out/").is_some_and(personal_output)
    {
        return true;
    }
    if !matches!(name.as_str(), "profile.yaml" | "goals.yaml") {
        return false;
    }
    let Some(text) = read() else {
        return true;
    };
    if name == "goals.yaml" {
        goals_have_job_hunt(&text)
    } else {
        profile_has_job_hunt(&text)
    }
}

/// Validate every member and every existing destination link before the first
/// write. `machine.yaml` never crosses machines.
pub fn restore(
    path: &Path,
    destination: &Path,
    key_path: &Path,
    root: &Path,
    role: Role,
) -> Result<usize, BackupError> {
    restore_archive(path, destination, key_path, root, role, |mode| mode)
}

/// Restore an archive through the former CLI's tarfile data-mode filter.
pub(crate) fn restore_legacy(
    path: &Path,
    destination: &Path,
    key_path: &Path,
    root: &Path,
    role: Role,
) -> Result<usize, BackupError> {
    prepare_legacy(path, destination, key_path, root, role)?.publish()
}

/// `restore_legacy` up to the point where no target has changed yet.
pub(crate) fn prepare_legacy(
    path: &Path,
    destination: &Path,
    key_path: &Path,
    root: &Path,
    role: Role,
) -> Result<Prepared, BackupError> {
    prepare(path, destination, key_path, root, role, |mode| {
        let mut mode = mode & 0o755;
        if mode & 0o100 == 0 {
            mode &= !0o111;
        }
        mode | 0o600
    })
}

/// New files written beside their targets and not yet in place. Dropping it
/// removes them and the folders made for them.
pub(crate) struct Prepared {
    mode_root: Option<PathBuf>,
    files: Vec<(Staged, PathBuf)>,
    folders: Vec<PathBuf>,
    /// Temp files of a restore that was killed, relative to the destination.
    pub(crate) leftovers: Vec<PathBuf>,
}

impl Prepared {
    /// Rename every new file over its target.
    pub(crate) fn publish(mut self) -> Result<usize, BackupError> {
        let _mode = self
            .mode_root
            .as_deref()
            .map(|root| crate::lock::mode(root, true))
            .transpose()?;
        let count = self.files.len();
        self.folders.clear();
        for (staged, path) in self.files.drain(..) {
            std::fs::rename(&staged.0, path).map_err(|_| BackupError::PartlyReplaced)?;
        }
        Ok(count)
    }
}

impl Drop for Prepared {
    fn drop(&mut self) {
        self.files.clear();
        for folder in self.folders.iter().rev() {
            let _ = std::fs::remove_dir(folder);
        }
    }
}

fn restore_archive(
    path: &Path,
    destination: &Path,
    key_path: &Path,
    root: &Path,
    role: Role,
    filter_mode: impl Fn(u32) -> u32,
) -> Result<usize, BackupError> {
    prepare(path, destination, key_path, root, role, filter_mode)?.publish()
}

fn prepare(
    path: &Path,
    destination: &Path,
    key_path: &Path,
    root: &Path,
    role: Role,
    filter_mode: impl Fn(u32) -> u32,
) -> Result<Prepared, BackupError> {
    verify(path, key_path, root, None)?;
    let raw = read_archive(path, key_path, root)?;
    let all = members(&raw)?;
    if all.iter().any(|member| !plain_name(member)) {
        return Err(BackupError::InvalidNames);
    }
    // Non-regular entries carry no bytes in the synthetic archives. Reject
    // them during a second typed pass, including links and directories.
    let decoder = GzDecoder::new(raw.as_slice());
    let mut tar = tar::Archive::new(decoder);
    for entry in tar.entries().map_err(|_| BackupError::ReadArchive)? {
        let entry = entry.map_err(|_| BackupError::ReadArchive)?;
        if !entry.header().entry_type().is_file() {
            return Err(BackupError::InvalidNames);
        }
    }
    let selected = all
        .iter()
        .filter(|member| {
            member.name.to_lowercase() != "machine.yaml"
                && !member.name.eq_ignore_ascii_case(crate::lock::MODE_LOCK)
        })
        .collect::<Vec<_>>();
    let key = load_key(root, key_path, false)?;
    if role == Role::Corporate && selected.iter().any(|member| job_hunt_member(member, &key)) {
        return Err(BackupError::Role);
    }
    let destination = keyfile::resolve(destination);
    let names = selected
        .iter()
        .map(|member| member.name.as_str())
        .collect::<std::collections::HashSet<_>>();
    // Every link and every file or folder conflict is found before a write.
    for member in &selected {
        let parts = member.name.split('/').collect::<Vec<_>>();
        for index in 1..=parts.len() {
            let path = parts[..index]
                .iter()
                .fold(destination.clone(), |path, part| path.join(part));
            let inner = index < parts.len();
            if inner && names.contains(parts[..index].join("/").as_str()) {
                return Err(BackupError::RestoreDestination);
            }
            match std::fs::symlink_metadata(&path) {
                Ok(metadata) if metadata.file_type().is_symlink() => {
                    return Err(BackupError::DestinationLink);
                }
                Ok(metadata) if metadata.is_dir() != inner => {
                    return Err(BackupError::RestoreDestination);
                }
                _ => {}
            }
        }
    }
    let denied = |_| BackupError::RestoreDestination;
    std::fs::create_dir_all(&destination).map_err(denied)?;
    let root = keyfile::resolve(root);
    let mut prepared = Prepared {
        mode_root: destination.starts_with(&root).then_some(root),
        files: Vec::new(),
        folders: Vec::new(),
        leftovers: stopped_restores(&destination, &selected),
    };
    let mut reservations = Reservations::default();
    let mut reserved = std::collections::HashSet::new();
    for member in selected {
        crate::snapshot_stage::check().map_err(|_| BackupError::Interrupted)?;
        let path = destination.join(&member.name);
        if let Some(parent) = path.parent() {
            let mut missing = parent
                .ancestors()
                .take_while(|folder| !folder.exists())
                .map(Path::to_path_buf)
                .collect::<Vec<_>>();
            missing.reverse();
            prepared.folders.extend(missing);
            std::fs::create_dir_all(parent).map_err(denied)?;
        }
        // The archive may hold one name twice. The later member then wins.
        if reserved.insert(member.name.as_str()) {
            reservations.take(&path)?;
        }
        // A temp name of its own length: the target's name may be 255 bytes.
        let short = path.with_file_name(RESTORE_TEMP);
        let staged = stage_bytes(&short, &member.data, 0o600, |_| Ok(())).map_err(denied)?;
        let file = std::fs::OpenOptions::new()
            .write(true)
            .open(&staged.0)
            .map_err(denied)?;
        file.set_modified(member.modified).map_err(denied)?;
        std::fs::set_permissions(
            &staged.0,
            std::fs::Permissions::from_mode(filter_mode(member.mode)),
        )
        .map_err(denied)?;
        prepared.files.push((staged, path));
    }
    // A later name made a folder where the disk reads an earlier file's name.
    if prepared.files.iter().any(|(_, path)| path.is_dir()) {
        return Err(BackupError::NameCollision);
    }
    Ok(prepared)
}

/// One new folder in each target folder, with an empty file for each name that
/// is restored there. The rules of that folder's disk then say which two names
/// are one, before any target changes. Dropping this removes them.
#[derive(Default)]
struct Reservations(std::collections::HashMap<(u64, u64), PathBuf>);

impl Reservations {
    fn take(&mut self, target: &Path) -> Result<(), BackupError> {
        let denied = |_| BackupError::RestoreDestination;
        let (Some(folder), Some(name)) = (target.parent(), target.file_name()) else {
            return Err(BackupError::RestoreDestination);
        };
        // Two spellings of one folder share one entry.
        let id = std::fs::metadata(folder).map_err(denied)?;
        let place = match self.0.entry((id.dev(), id.ino())) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                let place = crate::atomic::tmp_for(&folder.join(RESTORE_TEMP));
                std::fs::DirBuilder::new()
                    .mode(0o700)
                    .create(&place)
                    .map_err(denied)?;
                entry.insert(place)
            }
        };
        match std::fs::File::create_new(place.join(name)) {
            Ok(_) => Ok(()),
            Err(failure) if failure.kind() == std::io::ErrorKind::AlreadyExists => {
                Err(BackupError::NameCollision)
            }
            Err(failure) => Err(denied(failure)),
        }
    }
}

impl Drop for Reservations {
    fn drop(&mut self) {
        for (_, place) in self.0.drain() {
            let _ = std::fs::remove_dir_all(place);
        }
    }
}

const RESTORE_TEMP: &str = "restore";

/// The temp files a killed restore left in the folders this restore writes to.
/// They are only named: removing a file is the person's choice.
fn stopped_restores(destination: &Path, selected: &[&Member]) -> Vec<PathBuf> {
    let folders = selected
        .iter()
        .filter_map(|member| {
            destination
                .join(&member.name)
                .parent()
                .map(Path::to_path_buf)
        })
        .collect::<std::collections::BTreeSet<_>>();
    let prefix = format!(".{RESTORE_TEMP}.");
    let mut found = folders
        .iter()
        .filter_map(|folder| std::fs::read_dir(folder).ok())
        .flatten()
        .filter_map(Result::ok)
        .filter(|entry| {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            name.starts_with(&prefix) && is_tmp_name(&name)
        })
        // Relative here: the caller's spelling of the folder may differ.
        .filter_map(|entry| {
            entry
                .path()
                .strip_prefix(destination)
                .ok()
                .map(Path::to_path_buf)
        })
        .collect::<Vec<_>>();
    found.sort();
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_interrupted_restore_says_nothing_was_replaced() {
        let message = BackupError::Interrupted.message(Path::new("made-up.cbk"));
        assert_eq!(
            message,
            "restore interrupted; nothing was replaced; run the restore again"
        );
    }

    // A restore could publish a record in the middle of a conversion.
    #[test]
    fn restore_into_the_vault_waits_at_publication() {
        use std::sync::mpsc;
        use std::time::Duration;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("data");
        let target = root.join("record");
        let prepared = prepare_raw(dir.path(), &root, &one_file("record")).unwrap();
        let held = crate::lock::mode(&root, false).unwrap();
        let (tx, rx) = mpsc::channel();
        let job = std::thread::spawn(move || {
            tx.send(()).unwrap();
            prepared.publish().unwrap();
            tx.send(()).unwrap();
        });
        rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(
            rx.recv_timeout(Duration::from_millis(100)),
            Err(mpsc::RecvTimeoutError::Timeout)
        );
        assert!(!target.exists());
        drop(held);
        rx.recv_timeout(Duration::from_secs(5)).unwrap();
        job.join().unwrap();
        assert_eq!(std::fs::read(target).unwrap(), b"x\n");
    }

    #[test]
    fn a_failed_rename_says_files_can_be_replaced() {
        let folder = std::env::temp_dir().join(format!("cbk-rename-{}", std::process::id()));
        let target = folder.join("target");
        std::fs::create_dir_all(target.join("inside")).unwrap();
        let staged = stage_bytes(&folder.join("restore"), b"made up", 0o600, |_| Ok(())).unwrap();
        let prepared = Prepared {
            mode_root: None,
            files: vec![(staged, target)],
            folders: Vec::new(),
            leftovers: Vec::new(),
        };
        let failure = prepared.publish().unwrap_err();
        let message = failure.message(Path::new("made-up.cbk"));
        assert!(
            message.contains("some files can be replaced already"),
            "{message}"
        );
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn strict_base64_rejects_trailing_data_and_padding() {
        let key = general_purpose::URL_SAFE.encode((0_u8..32).collect::<Vec<_>>());
        let token = cipher(&key).unwrap().encrypt(b"synthetic");
        assert!(decrypt_archive(token.as_bytes(), &key).is_ok());
        assert!(decrypt_archive(format!("{token}x").as_bytes(), &key).is_err());
        assert!(decrypt_archive(format!("{token}=").as_bytes(), &key).is_err());
        assert!(decrypt_archive(&token.as_bytes()[..token.len() - 1], &key).is_err());
    }

    #[test]
    fn plain_names_keep_two_dot_prefixes_but_reject_traversal() {
        let member = |name: &str| Member {
            name: name.into(),
            data: Vec::new(),
            mode: 0o600,
            modified: UNIX_EPOCH,
        };
        assert!(plain_name(&member("..notes.md")));
        for name in [
            "./jobs/x",
            "work/../machine.yaml",
            "/profile.yaml",
            "work\\x",
        ] {
            assert!(!plain_name(&member(name)), "{name}");
        }
    }

    /// `alias -> .` then `alias/profile.yaml` would pass every name check.
    #[test]
    fn a_link_member_is_refused_before_anything_is_written() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("data");
        let key_path = dir.path().join("backup.key");
        let key = general_purpose::URL_SAFE.encode((0_u8..32).collect::<Vec<_>>());
        std::fs::write(&key_path, &key).unwrap();
        let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(
            Vec::new(),
            flate2::Compression::default(),
        ));
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(tar::EntryType::Symlink);
        header.set_size(0);
        header.set_mode(0o600);
        tar.append_link(&mut header, "alias", ".").unwrap();
        let mut header = tar::Header::new_gnu();
        header.set_size(2);
        header.set_mode(0o600);
        tar.append_data(&mut header, "alias/profile.yaml", &b"x\n"[..])
            .unwrap();
        let raw = tar.into_inner().unwrap().finish().unwrap();
        let archive = dir.path().join(format!(
            "careerbrew-20261202T100000Z-{}.cbk",
            &sha(&raw)[..12]
        ));
        std::fs::write(&archive, cipher(&key).unwrap().encrypt(&raw)).unwrap();
        let destination = dir.path().join("dest");
        let restored = restore_archive(
            &archive,
            &destination,
            &key_path,
            &root,
            Role::Personal,
            |mode| mode,
        );
        assert!(matches!(restored, Err(BackupError::InvalidNames)));
        assert!(!destination.exists());
    }

    /// Seals `raw` as an archive and restores it into `dir/dest` on a personal machine.
    fn restore_raw(dir: &Path, raw: &[u8]) -> Result<usize, BackupError> {
        prepare_raw(dir, &dir.join("dest"), raw)?.publish()
    }

    fn prepare_raw(dir: &Path, dest: &Path, raw: &[u8]) -> Result<Prepared, BackupError> {
        let key = general_purpose::URL_SAFE.encode((0_u8..32).collect::<Vec<_>>());
        let key_path = dir.join("backup.key");
        std::fs::write(&key_path, &key).unwrap();
        let archive = dir.join(format!(
            "careerbrew-20261202T100000Z-{}.cbk",
            &sha(raw)[..12]
        ));
        std::fs::write(&archive, cipher(&key).unwrap().encrypt(raw)).unwrap();
        let root = dir.join("data");
        prepare(&archive, dest, &key_path, &root, Role::Personal, |mode| {
            mode
        })
    }

    /// One file with exactly this name: `set_path` would clean `./` away.
    fn one_file(name: &str) -> Vec<u8> {
        let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(
            Vec::new(),
            flate2::Compression::default(),
        ));
        let mut header = tar::Header::new_gnu();
        header.as_gnu_mut().unwrap().name[..name.len()].copy_from_slice(name.as_bytes());
        header.set_size(2);
        header.set_mode(0o600);
        header.set_cksum();
        tar.append(&header, &b"x\n"[..]).unwrap();
        tar.into_inner().unwrap().finish().unwrap()
    }

    #[test]
    fn a_restore_refuses_a_file_name_careerbrew_never_writes() {
        for name in [
            "./jobs/tracker.yaml",
            "./machine.yaml",
            "work/../machine.yaml",
            "./profile.yaml",
            "/profile.yaml",
        ] {
            let dir = tempfile::tempdir().unwrap();
            let restored = restore_raw(dir.path(), &one_file(name));
            assert!(matches!(restored, Err(BackupError::InvalidNames)), "{name}");
            assert!(!dir.path().join("dest").exists(), "{name}");
        }
        let dir = tempfile::tempdir().unwrap();
        assert!(matches!(
            restore_raw(dir.path(), &one_file("..notes.md")),
            Ok(1)
        ));
    }

    #[test]
    fn a_link_on_a_restored_path_gets_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("dest");
        std::fs::create_dir(&dest).unwrap();
        std::os::unix::fs::symlink(".", dest.join("work")).unwrap();
        let restored = restore_raw(dir.path(), &one_file("work/note.md"));
        assert!(matches!(restored, Err(BackupError::DestinationLink)));
        assert_eq!(std::fs::read_dir(&dest).unwrap().count(), 1);
    }
}
