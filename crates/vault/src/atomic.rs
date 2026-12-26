//! Native atomic write (rust-05d): the port of `store._tmp_for`,
//! `store.write_text` and `store.write_text_if_changed`.
//!
//! - Each write goes to a temp sibling `.<name>.<pid>.<8 hex>.tmp`, unique to
//!   the writer, created with `O_EXCL`, then renamed over the target.
//! - A failed write or rename removes the temp file (rust-05b contract).
//! - `write_text_if_changed` leaves the file and its mtime alone when the
//!   stored text already matches; an unreadable file is written again.
//!
//! The caller supplies the key and whether the path is sealed (Python:
//! `vault.enabled() and vault.sealable(path)`), so this module needs no
//! config or event code. No production dispatch uses it yet.

use std::collections::hash_map::RandomState;
use std::fs::OpenOptions;
use std::hash::{BuildHasher, Hasher};
use std::io::{ErrorKind, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// Eight lowercase hex digits, like Python's `uuid4().hex[:8]`.
fn tag() -> String {
    let mut hasher = RandomState::new().build_hasher();
    hasher.write_u64(COUNTER.fetch_add(1, Ordering::Relaxed));
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    hasher.write_u128(nanos);
    format!("{:08x}", hasher.finish() as u32)
}

/// `store._tmp_for`: a temp sibling name unique to this writer.
pub fn tmp_for(path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    path.with_file_name(format!(".{name}.{}.{}.tmp", std::process::id(), tag()))
}

/// True for a name `tmp_for` gives: a write still in progress, not data.
pub fn is_tmp_name(name: &str) -> bool {
    let Some(rest) = name.strip_prefix('.').and_then(|n| n.strip_suffix(".tmp")) else {
        return false;
    };
    let mut parts = rest.rsplitn(3, '.');
    let tag = parts.next().unwrap_or_default();
    let pid = parts.next().unwrap_or_default();
    tag.len() == 8
        && tag.bytes().all(|b| b.is_ascii_hexdigit())
        && !pid.is_empty()
        && pid.bytes().all(|b| b.is_ascii_digit())
        && parts.next().is_some_and(|file| !file.is_empty())
}

/// Observable boundaries in one atomic write. Only the synthetic crash
/// transport supplies a hook; production-shaped writes pass a no-op.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WritePoint {
    BeforeTempWrite,
    AfterTempWrite,
    BeforeRename,
    AfterRename,
}

/// Write `bytes` to `path` through a unique temp file and a rename.
pub fn write_bytes(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    write_bytes_with(path, bytes, |_| Ok(()))
}

pub fn write_bytes_with(
    path: &Path,
    bytes: &[u8],
    mut at: impl FnMut(WritePoint) -> std::io::Result<()>,
) -> std::io::Result<()> {
    let staged = stage_bytes(path, bytes, 0o666, &mut at)?;
    at(WritePoint::BeforeRename)?;
    std::fs::rename(&staged.0, path)?;
    at(WritePoint::AfterRename)
}

/// Replace a private file without exposing the replacement before it is complete.
pub(crate) fn write_private_bytes(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let staged = stage_bytes(path, bytes, 0o600, |_| Ok(()))?;
    std::fs::rename(&staged.0, path)
}

pub(crate) struct Staged(pub(crate) PathBuf);

impl Drop for Staged {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

pub(crate) fn stage_bytes(
    path: &Path,
    bytes: &[u8],
    mode: u32,
    mut at: impl FnMut(WritePoint) -> std::io::Result<()>,
) -> std::io::Result<Staged> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let (tmp, mut file) = loop {
        let tmp = tmp_for(path);
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(mode)
            .open(&tmp)
        {
            Ok(file) => break (Staged(tmp), file),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    };
    if mode == 0o600 {
        file.set_permissions(std::fs::Permissions::from_mode(mode))?;
    }
    at(WritePoint::BeforeTempWrite)?;
    file.write_all(bytes)?;
    file.flush()?;
    at(WritePoint::AfterTempWrite)?;
    Ok(tmp)
}

/// Stage both writes before publishing either. The caller holds both writer
/// locks. If the second rename fails, recover the first file without writing
/// its old contents back onto a full disk.
pub(crate) fn write_pair(first: (&Path, &[u8]), second: (&Path, &[u8])) -> std::io::Result<()> {
    write_pair_with_link(first, second, |from, to| std::fs::hard_link(from, to))
}

fn write_pair_with_link(
    first: (&Path, &[u8]),
    second: (&Path, &[u8]),
    link: impl FnOnce(&Path, &Path) -> std::io::Result<()>,
) -> std::io::Result<()> {
    let stage = |(path, bytes): (&Path, &[u8])| {
        let temp = stage_bytes(path, bytes, 0o666, |_| Ok(()))?;
        OpenOptions::new().write(true).open(&temp.0)?.sync_all()?;
        Ok::<Staged, std::io::Error>(temp)
    };
    let staged_first = stage(first)?;
    let staged_second = stage(second)?;
    let backup = tmp_for(first.0);
    let backup = match link(first.0, &backup) {
        Ok(()) => Some(Staged(backup)),
        Err(e) if e.kind() == ErrorKind::NotFound => None,
        // Some FAT drivers report EPERM for an unsupported hard link.
        Err(e) if e.kind() == ErrorKind::Unsupported || e.raw_os_error() == Some(libc::EPERM) => {
            Some(copy_backup(first.0, backup)?)
        }
        Err(e) => return Err(e),
    };
    std::fs::rename(&staged_first.0, first.0)?;
    if let Err(error) = std::fs::rename(&staged_second.0, second.0) {
        if let Some(backup) = backup {
            if let Err(restore_error) = std::fs::rename(&backup.0, first.0) {
                // Keep the old inode for recovery if the filesystem refuses the rollback.
                std::mem::forget(backup);
                return Err(restore_error);
            }
        } else {
            std::fs::remove_file(first.0)?;
        }
        return Err(error);
    }
    Ok(())
}

fn copy_backup(from: &Path, to: PathBuf) -> std::io::Result<Staged> {
    let mut old = std::fs::File::open(from)?;
    let mut copy = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&to)?;
    let backup = Staged(to);
    std::io::copy(&mut old, &mut copy)?;
    copy.sync_all()?;
    Ok(backup)
}

/// Why a store write failed.
#[derive(Debug)]
pub enum StoreError {
    /// A sealed write had no key.
    NoKey,
    /// The codec refused.
    Vault,
    /// Decoded bytes were not UTF-8; Python does not rewrite on this error.
    Utf8,
    /// A JSON, YAML or JSONL contract was malformed.
    Codec(&'static str),
    /// A file system error.
    Io(std::io::Error),
}

impl From<std::io::Error> for StoreError {
    fn from(e: std::io::Error) -> Self {
        StoreError::Io(e)
    }
}

/// `vault.encode`: seal with the key, or keep the text as is.
pub(crate) fn encode(key: Option<&str>, seal: bool, text: &str) -> Result<Vec<u8>, StoreError> {
    if !seal {
        return Ok(text.as_bytes().to_vec());
    }
    crate::seal(key.ok_or(StoreError::NoKey)?, text.as_bytes()).map_err(|_| StoreError::Vault)
}

/// `store.write_text`.
pub fn write_text(
    path: &Path,
    key: Option<&str>,
    seal: bool,
    text: &str,
) -> Result<(), StoreError> {
    write_text_with(path, key, seal, text, |_| Ok(()))
}

pub fn write_text_with(
    path: &Path,
    key: Option<&str>,
    seal: bool,
    text: &str,
    at: impl FnMut(WritePoint) -> std::io::Result<()>,
) -> Result<(), StoreError> {
    let bytes = encode(key, seal, text)?;
    crate::write_mark::mark();
    write_bytes_with(path, &bytes, at)?;
    Ok(())
}

/// `write_text` for a record that only the owner's account may read.
pub(crate) fn write_private_text(
    path: &Path,
    key: Option<&str>,
    seal: bool,
    text: &str,
) -> Result<(), StoreError> {
    let bytes = encode(key, seal, text)?;
    crate::write_mark::mark();
    write_private_bytes(path, &bytes)?;
    Ok(())
}

/// `store.write_text_if_changed`: true when it wrote.
pub fn write_text_if_changed(
    path: &Path,
    key: Option<&str>,
    seal: bool,
    text: &str,
) -> Result<bool, StoreError> {
    match std::fs::read(path) {
        Ok(stored) => {
            if let Ok(plain) = crate::open(key, &stored) {
                // Python's `vault.decode` validates UTF-8. Only VaultError is
                // caught; a UnicodeDecodeError propagates without a rewrite.
                let decoded = String::from_utf8(plain).map_err(|_| StoreError::Utf8)?;
                if decoded == text {
                    return Ok(false);
                }
            }
        }
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    write_text(path, key, seal, text)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    const KEY: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cbv-atomic-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn leftovers(dir: &Path) -> usize {
        std::fs::read_dir(dir)
            .unwrap()
            .filter(|e| {
                e.as_ref()
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .ends_with(".tmp")
            })
            .count()
    }

    #[test]
    fn temp_names_are_hidden_siblings_and_unique() {
        let path = Path::new("/synthetic-home/data/x.json");
        let a = tmp_for(path);
        let b = tmp_for(path);
        assert_ne!(a, b);
        assert_eq!(a.parent(), path.parent());
        let name = a.file_name().unwrap().to_string_lossy().into_owned();
        let parts: Vec<&str> = name.split('.').collect();
        assert_eq!(parts[..3], ["", "x", "json"]);
        assert_eq!(parts[3], std::process::id().to_string());
        assert!(parts[4].len() == 8 && parts[4].bytes().all(|c| c.is_ascii_hexdigit()));
        assert_eq!(parts[5], "tmp");
    }

    #[test]
    fn sealed_write_round_trips_and_leaves_no_temp() {
        let dir = scratch("seal");
        let path = dir.join("sub/a.yaml");
        write_text(&path, Some(KEY), true, "synthetic: 1\n").unwrap();
        let stored = std::fs::read(&path).unwrap();
        assert!(stored.starts_with(crate::MAGIC));
        assert_eq!(crate::open(Some(KEY), &stored).unwrap(), b"synthetic: 1\n");
        assert_eq!(leftovers(&dir.join("sub")), 0);
        assert!(matches!(
            write_text(&path, None, true, "x"),
            Err(StoreError::NoKey)
        ));
    }

    #[test]
    fn write_if_changed_skips_equal_text_and_keeps_the_mtime() {
        let dir = scratch("changed");
        let path = dir.join("b.md");
        assert!(write_text_if_changed(&path, Some(KEY), true, "one").unwrap());
        let before = std::fs::metadata(&path).unwrap().modified().unwrap();
        let bytes = std::fs::read(&path).unwrap();
        assert!(!write_text_if_changed(&path, Some(KEY), true, "one").unwrap());
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        assert_eq!(
            std::fs::metadata(&path).unwrap().modified().unwrap(),
            before
        );
        assert!(write_text_if_changed(&path, Some(KEY), true, "two").unwrap());
        assert_eq!(
            crate::open(Some(KEY), &std::fs::read(&path).unwrap()).unwrap(),
            b"two"
        );
    }

    #[test]
    fn an_unreadable_file_is_written_again() {
        let dir = scratch("unreadable");
        let path = dir.join("c.json");
        std::fs::write(&path, b"CBV1\n!").unwrap();
        assert!(write_text_if_changed(&path, Some(KEY), true, "{}").unwrap());
        assert_eq!(
            crate::open(Some(KEY), &std::fs::read(&path).unwrap()).unwrap(),
            b"{}"
        );
    }

    #[test]
    fn a_failed_rename_removes_the_temp_file() {
        let dir = scratch("fail");
        let target = dir.join("d");
        std::fs::create_dir_all(target.join("child")).unwrap();
        assert!(write_bytes(&target, b"x").is_err());
        assert_eq!(leftovers(&dir), 0);
    }

    #[test]
    fn a_failed_second_rename_restores_the_first_file() {
        let dir = scratch("pair");
        let report = dir.join("report.json");
        let inputs = dir.join("settings.yaml");
        std::fs::create_dir(&inputs).unwrap();
        for old in [None, Some(b"old report".as_slice())] {
            if let Some(old) = old {
                std::fs::write(&report, old).unwrap();
            }
            assert!(write_pair((&report, b"new report"), (&inputs, b"new settings")).is_err());
            assert_eq!(std::fs::read(&report).ok().as_deref(), old);
            assert!(inputs.is_dir());
            assert_eq!(leftovers(&dir), 0);
        }
    }

    #[test]
    fn a_copy_backup_saves_and_restores_when_hard_links_are_unavailable() {
        let dir = scratch("pair-copy");
        let report = dir.join("report.json");
        let inputs = dir.join("settings.yaml");
        std::fs::write(&report, b"old report").unwrap();
        write_pair_with_link(
            (&report, b"new report"),
            (&inputs, b"new settings"),
            |_, _| Err(std::io::Error::from(ErrorKind::Unsupported)),
        )
        .unwrap();
        assert_eq!(std::fs::read(&report).unwrap(), b"new report");
        assert_eq!(std::fs::read(&inputs).unwrap(), b"new settings");
        assert_eq!(leftovers(&dir), 0);

        let directory = dir.join("invalid-settings-target");
        std::fs::create_dir(&directory).unwrap();
        assert!(write_pair_with_link(
            (&report, b"another report"),
            (&directory, b"another setting"),
            |_, _| Err(std::io::Error::from_raw_os_error(libc::EPERM)),
        )
        .is_err());
        assert_eq!(std::fs::read(&report).unwrap(), b"new report");
        assert_eq!(leftovers(&dir), 0);
    }

    #[test]
    fn plaintext_paths_stay_plain() {
        let dir = scratch("plain");
        let path = dir.join("e.txt");
        write_text(&path, None, false, "plain").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"plain");
    }

    #[test]
    fn invalid_utf8_propagates_without_rewriting() {
        let dir = scratch("utf8");
        let path = dir.join("f.txt");
        std::fs::write(&path, [0xff]).unwrap();
        assert!(matches!(
            write_text_if_changed(&path, None, false, "replacement"),
            Err(StoreError::Utf8)
        ));
        assert_eq!(std::fs::read(&path).unwrap(), [0xff]);
    }

    #[test]
    fn catchable_faults_clean_temp_and_retry_after_rename_is_readable() {
        let dir = scratch("faults");
        let path = dir.join("g.txt");
        for point in [
            WritePoint::BeforeTempWrite,
            WritePoint::AfterTempWrite,
            WritePoint::BeforeRename,
        ] {
            assert!(write_bytes_with(&path, b"synthetic", |at| {
                if at == point {
                    Err(std::io::Error::other("synthetic"))
                } else {
                    Ok(())
                }
            })
            .is_err());
            assert!(!path.exists());
            assert_eq!(leftovers(&dir), 0);
        }
        assert!(write_bytes_with(&path, b"synthetic", |at| {
            if at == WritePoint::AfterRename {
                Err(std::io::Error::other("synthetic"))
            } else {
                Ok(())
            }
        })
        .is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"synthetic");
        write_bytes(&path, b"retry").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"retry");
        assert_eq!(leftovers(&dir), 0);
    }
}
