//! Component-only whole-vault enumeration, status and bulk encryption.
//!
//! The invocation-scoped `Store` supplies the root and key provider. No
//! production route selects this module.

use crate::atomic::{self, StoreError};
use crate::store::Store;
use base64::{engine::general_purpose, Engine as _};
use std::fs::OpenOptions;
use std::io::{ErrorKind, Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

pub const MARKER: &str = ".plaintext";
pub const MARKER_TEXT: &str =
    "encryption at rest is off for this data root; `careerbrew data encrypt` turns it on\n";

#[derive(Clone, Debug)]
pub enum BulkError {
    Changed(PathBuf),
    Io,
    Vault,
    Value,
    Bundle,
}

impl BulkError {
    pub fn python_kind(&self) -> &'static str {
        match self {
            Self::Io => "OSError",
            Self::Vault | Self::Bundle | Self::Changed(_) => "VaultError",
            Self::Value => "ValueError",
        }
    }
}

impl From<std::io::Error> for BulkError {
    fn from(_: std::io::Error) -> Self {
        Self::Io
    }
}

impl From<StoreError> for BulkError {
    fn from(error: StoreError) -> Self {
        match error {
            StoreError::NoKey | StoreError::Vault => Self::Vault,
            _ => Self::Io,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    pub enabled: bool,
    pub files: usize,
    pub sealed: usize,
    /// Plain text temporary files that a stopped conversion left (#3296).
    pub copies: Vec<String>,
}

fn ensure_root(store: &Store) -> Result<(), BulkError> {
    std::fs::create_dir_all(&store.root)?;
    // Python makes a best-effort 0700 adjustment to its synthetic data root.
    let _ = std::fs::set_permissions(&store.root, std::fs::Permissions::from_mode(0o700));
    Ok(())
}

pub fn enabled(store: &Store) -> bool {
    store.encryption_enabled()
}

fn walk_files(
    store: &Store,
    resolved_root: &Path,
    folder: &Path,
    include_replay: bool,
    result: &mut Vec<PathBuf>,
    mut copies: Option<&mut Vec<String>>,
) -> Result<(), BulkError> {
    for entry in std::fs::read_dir(folder)? {
        let path = entry?.path();
        let metadata = match std::fs::symlink_metadata(&path) {
            Ok(metadata) => metadata,
            // A temporary file can go while the walk runs.
            Err(e)
                if e.kind() == ErrorKind::NotFound
                    && path.extension().is_some_and(|ext| ext == "tmp") =>
            {
                continue
            }
            Err(e) => return Err(e.into()),
        };
        if metadata.file_type().is_symlink() {
            continue;
        }
        if metadata.is_dir() {
            let copies = copies.as_deref_mut();
            walk_files(store, resolved_root, &path, include_replay, result, copies)?;
            continue;
        }
        // A stopped conversion can leave its temporary file, in plain text,
        // beside the record (#3296).
        if let Some(copies) = copies.as_deref_mut() {
            if metadata.is_file()
                && path
                    .file_name()
                    .is_some_and(|name| name.as_encoded_bytes().ends_with(b".vault.tmp"))
                && store.sealable(&path)
                && plaintext_copy(&path)?
            {
                let relative = path.strip_prefix(&store.root).unwrap_or(&path);
                copies.push(relative.display().to_string());
            }
        }
        if !metadata.is_file()
            || path.file_name().is_some_and(|name| {
                let name = name.to_string_lossy();
                name.ends_with(".lock") || name.ends_with(".tmp")
            })
        {
            continue;
        }
        let resolved = path.canonicalize()?;
        let Ok(relative) = resolved.strip_prefix(resolved_root) else {
            continue;
        };
        if store.sealable(&path) || (include_replay && store.replay_checkout(relative)) {
            result.push(path);
        }
    }
    Ok(())
}

/// Sealed text, or the first bytes of it, holds no record. A file that is
/// gone holds none either.
fn plaintext_copy(path: &Path) -> std::io::Result<bool> {
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    };
    let mut head = Vec::new();
    file.take(crate::MAGIC.len() as u64)
        .read_to_end(&mut head)?;
    Ok(!crate::MAGIC.starts_with(&head))
}

pub(crate) fn files_with(store: &Store, include_replay: bool) -> Result<Vec<PathBuf>, BulkError> {
    ensure_root(store)?;
    let resolved_root = store.root.canonicalize()?;
    let mut result = Vec::new();
    walk_files(
        store,
        &resolved_root,
        &store.root,
        include_replay,
        &mut result,
        None,
    )?;
    Ok(result)
}

pub fn files(store: &Store) -> Result<Vec<PathBuf>, BulkError> {
    files_with(store, false)
}

/// [`files`], and the plain text copies that the same walk meets.
pub fn files_and_copies(store: &Store) -> Result<(Vec<PathBuf>, Vec<String>), BulkError> {
    ensure_root(store)?;
    let resolved_root = store.root.canonicalize()?;
    let mut result = Vec::new();
    let mut copies = Vec::new();
    walk_files(
        store,
        &resolved_root,
        &store.root,
        false,
        &mut result,
        Some(&mut copies),
    )?;
    copies.sort();
    Ok((result, copies))
}

/// What to say about those copies. Nothing is deleted for the user.
pub fn interrupted_notice(copies: &[String]) -> String {
    if copies.is_empty() {
        return String::new();
    }
    let mut out =
        String::from("Interrupted conversion left a plaintext copy. Encryption is incomplete.\n");
    for copy in copies {
        out.push_str(&format!("  {copy}\n"));
    }
    out.push_str(
        "Check that the record opens (`careerbrew data show <file> --keys`), then delete the copy.\n",
    );
    out
}

pub fn status(store: &Store) -> Result<Status, BulkError> {
    let (files, copies) = files_and_copies(store)?;
    let mut sealed = 0;
    for path in &files {
        if std::fs::read(path)?.starts_with(crate::MAGIC) {
            sealed += 1;
        }
    }
    Ok(Status {
        enabled: enabled(store),
        files: files.len(),
        sealed,
        copies,
    })
}

fn key(store: &Store, create: bool) -> Result<String, BulkError> {
    let key = store.key(create).map_err(BulkError::from)?;
    if fernet::Fernet::new(&key).is_none() {
        return Err(BulkError::Value);
    }
    Ok(key)
}

pub(crate) fn seal_bytes(store: &Store, raw: &[u8]) -> Result<Vec<u8>, BulkError> {
    let key = key(store, true)?;
    crate::seal(&key, raw).map_err(|_| BulkError::Value)
}

pub(crate) fn open_bytes(
    store: &Store,
    raw: &[u8],
    create_key: bool,
) -> Result<Vec<u8>, BulkError> {
    if !raw.starts_with(crate::MAGIC) {
        return Ok(raw.to_vec());
    }
    let key = key(store, create_key)?;
    crate::open(Some(&key), raw).map_err(|_| BulkError::Vault)
}

fn temporary(path: &Path) -> PathBuf {
    let temporary = atomic::tmp_for(path);
    let name = temporary
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    temporary.with_file_name(format!(
        "{}.vault.tmp",
        name.strip_suffix(".tmp").unwrap_or(&name)
    ))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RewritePoint {
    Temp,
    Write,
    Flush,
    Chmod,
    Rename,
}

fn version(meta: &std::fs::Metadata) -> (u64, u64, u64, i64, i64) {
    (
        meta.dev(),
        meta.ino(),
        meta.len(),
        meta.ctime(),
        meta.ctime_nsec(),
    )
}

fn rewrite_with(
    path: &Path,
    original: &std::fs::Metadata,
    raw: &[u8],
    fault: &mut impl FnMut(&Path, RewritePoint) -> Result<(), BulkError>,
) -> Result<bool, BulkError> {
    fault(path, RewritePoint::Temp)?;
    let (tmp, mut file) = loop {
        let tmp = temporary(path);
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp)
        {
            Ok(file) => break (tmp, file),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error.into()),
        }
    };
    let result = (|| -> Result<bool, BulkError> {
        fault(path, RewritePoint::Write)?;
        file.write_all(raw)?;
        fault(path, RewritePoint::Flush)?;
        file.flush()?;
        fault(path, RewritePoint::Chmod)?;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
        drop(file);
        fault(path, RewritePoint::Rename)?;
        // Older writers can still publish without taking the mode lock.
        if version(original) != version(&std::fs::symlink_metadata(path)?) {
            return Ok(false);
        }
        std::fs::rename(&tmp, path)?;
        Ok(true)
    })();
    if !matches!(result, Ok(true)) {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

pub(crate) fn is_fernet_token(path: &Path) -> Result<bool, BulkError> {
    let raw = std::fs::read(path)?;
    if raw.first() != Some(&b'g') {
        return Ok(false);
    }
    let Ok(decoded) = general_purpose::URL_SAFE.decode(raw) else {
        return Ok(false);
    };
    Ok(decoded.len() >= 73 && decoded.first() == Some(&0x80))
}

fn rewrite_target(
    store: &Store,
    path: &Path,
    decrypt: bool,
    key: Result<&str, &BulkError>,
    fault: &mut impl FnMut(&Path, RewritePoint) -> Result<(), BulkError>,
) -> Result<usize, BulkError> {
    for _ in 0..=3 {
        let mut file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)?;
        let original = file.metadata()?;
        let mut raw = Vec::new();
        file.read_to_end(&mut raw)?;
        if raw.starts_with(crate::MAGIC) != decrypt {
            return Ok(0);
        }
        let key = key.map_err(Clone::clone)?;
        let changed = if decrypt {
            store.open_sealed_bytes(path, key, &raw)?
        } else {
            crate::seal(key, &raw).map_err(|_| BulkError::Value)?
        };
        if rewrite_with(path, &original, &changed, fault)? {
            return Ok(1);
        }
    }
    Err(BulkError::Changed(
        path.strip_prefix(&store.root).unwrap_or(path).to_owned(),
    ))
}

pub fn seal_files(store: &Store, targets: &[PathBuf]) -> Result<usize, BulkError> {
    seal_files_with(store, targets, |_, _| Ok(()))
}

pub(crate) fn seal_files_with(
    store: &Store,
    targets: &[PathBuf],
    mut fault: impl FnMut(&Path, RewritePoint) -> Result<(), BulkError>,
) -> Result<usize, BulkError> {
    ensure_root(store)?;
    let mut count = 0;
    for path in targets {
        // A replacement would split a lock across two inodes. Leave links
        // alone too, even when the target was sealed earlier in this batch.
        if path
            .file_name()
            .is_some_and(|name| name.as_encoded_bytes().ends_with(b".lock"))
            || !std::fs::symlink_metadata(path).is_ok_and(|m| m.is_file())
        {
            continue;
        }
        let (_mode, key) = store.publication(|| Ok(enabled(store) && store.sealable(path)))?;
        if let Some(key) = key {
            count += rewrite_target(store, path, false, Ok(&key), &mut fault)?;
        }
    }
    Ok(count)
}

pub fn encrypt_all(store: &Store) -> Result<usize, BulkError> {
    convert(store, || files(store), false, |_, _| Ok(()))
}

/// Check every input before changing the mode marker or writing a record.
pub fn check_encrypt_targets(targets: &[PathBuf]) -> Result<(), BulkError> {
    for path in targets {
        let bundle_suffix = path
            .extension()
            .map(|suffix| suffix.to_string_lossy().to_lowercase())
            .is_some_and(|suffix| matches!(suffix.as_str(), "cbk" | "cbsync"));
        if bundle_suffix || is_fernet_token(path)? {
            return Err(BulkError::Bundle);
        }
    }
    Ok(())
}

/// Decryption includes replay copies that bulk encryption leaves out.
pub fn decrypt_files(store: &Store) -> Result<Vec<PathBuf>, BulkError> {
    files_with(store, true)
}

pub fn decrypt_all(store: &Store) -> Result<usize, BulkError> {
    decrypt_with(store, |_, _| Ok(()))
}

pub(crate) fn decrypt_with(
    store: &Store,
    fault: impl FnMut(&Path, RewritePoint) -> Result<(), BulkError>,
) -> Result<usize, BulkError> {
    convert(store, || decrypt_files(store), true, fault)
}

pub(crate) fn convert(
    store: &Store,
    scan: impl Fn() -> Result<Vec<PathBuf>, BulkError>,
    decrypt: bool,
    mut fault: impl FnMut(&Path, RewritePoint) -> Result<(), BulkError>,
) -> Result<usize, BulkError> {
    ensure_root(store)?;
    // Never wait for Keychain under the mode lock. A refused bundle or
    // empty vault must not create a key. Only require a key for changed files.
    let mut loaded = key(store, false);
    if !decrypt && matches!(loaded, Err(BulkError::Vault)) {
        let candidates = scan()?;
        check_encrypt_targets(&candidates)?;
        if !candidates.is_empty() {
            loaded = key(store, true);
        }
    }
    let _mode = crate::lock::mode(&store.root, false)?;
    let targets = scan()?;
    let marker = store.root.join(MARKER);
    if !decrypt {
        check_encrypt_targets(&targets)?;
        match std::fs::remove_file(&marker) {
            Ok(()) => {}
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    let mut count = 0;
    for path in &targets {
        count += rewrite_target(store, path, decrypt, loaded.as_deref(), &mut fault)?;
    }
    if decrypt {
        std::fs::write(marker, MARKER_TEXT)?;
    }
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    // The walk lists a file and another program removes it before the read
    // (#3309).
    #[test]
    fn a_file_that_goes_during_the_walk_is_not_a_plaintext_copy() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("record.vault.tmp");
        std::fs::write(&path, "plain").unwrap();
        assert!(plaintext_copy(&path).unwrap());
        std::fs::remove_file(&path).unwrap();
        assert!(!plaintext_copy(&path).unwrap());
    }
}
