//! Advisory file lock shared with Python's `store.append_jsonl` and
//! `store.upsert_jsonl` (rust-05e, component only).
//!
//! Python locks the sibling `.{name}.lock` with `fcntl.flock(LOCK_EX)`.
//! `File::lock` uses `flock` on unix, so a Rust holder and a Python holder
//! exclude each other. The lock is released when the file handle drops.

use crate::atomic::{self, StoreError};
use std::cell::RefCell;
use std::fs::{File, OpenOptions};
use std::io::{ErrorKind, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// The sibling lock file Python uses: `.{name}.lock`.
pub fn lock_path(path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    path.with_file_name(format!(".{name}.lock"))
}

/// Keep coordination files outside Git metadata and replay worktrees.
pub(crate) fn checkout_root(path: &Path) -> Option<&Path> {
    // Use the path shape even while recovering a damaged Git checkout.
    path.ancestors()
        .filter(|dir| {
            if dir.ends_with(".git") {
                return true;
            }
            let mut parts = dir.components().rev().map(|part| part.as_os_str());
            let Some(number) = parts.next().and_then(|value| value.to_str()) else {
                return false;
            };
            number.bytes().all(|b| b.is_ascii_digit())
                && parts.next().is_some_and(|value| value == "replay")
                && parts.nth(1).is_some_and(|value| value == "learn")
        })
        .last()
}

/// Match the record's writer. Feed records and agent events are rewritten
/// under a folder lock. An Inbox decision uses the named Inbox lock.
pub fn writer_lock(path: &Path) -> PathBuf {
    if let Some(checkout) = checkout_root(path) {
        return lock_path(checkout);
    }
    if path.ends_with("day/inbox.json") {
        return path.with_file_name("inbox.lock");
    }
    if path.ends_with("work/team.yaml") {
        return path.with_file_name(".team.lock");
    }
    if path.ends_with("work/feed-rules.yaml") {
        return path.with_file_name("feed").join(".lock");
    }
    if path
        .parent()
        .is_some_and(|dir| dir.ends_with("work/feed") || dir.ends_with("work/agents"))
    {
        return path.with_file_name(".lock");
    }
    lock_path(path)
}

/// Take the writer lock first, then the sibling still used by older JSONL
/// writers. Bulk operations, appends and plugin purges share this order.
pub fn writer_locks(path: &Path) -> Vec<PathBuf> {
    let first = writer_lock(path);
    let sibling = lock_path(path);
    if first != sibling
        && checkout_root(path).is_none()
        && path.extension().is_some_and(|ext| ext == "jsonl")
    {
        vec![first, sibling]
    } else {
        vec![first]
    }
}

pub fn hold_writer(path: &Path) -> std::io::Result<Vec<Held>> {
    writer_locks(path).iter().map(|p| hold_exact(p)).collect()
}

/// The lock `day start --update-only` holds, at the data root (#1949).
pub const UPDATE_LOCK: &str = ".update.lock";

/// Web saves and bulk mode changes hold this empty file until the last write.
pub const MODE_LOCK: &str = ".encryption.lock";

/// These data-root locks hold no records.
pub fn is_root_lock(rel: &str) -> bool {
    matches!(rel, UPDATE_LOCK | MODE_LOCK)
}

/// Lock the parent directory across an atomic file replacement. The
/// directory keeps the same inode even when the file does not exist yet.
pub fn acquire_parent(path: &Path) -> std::io::Result<File> {
    let parent = path.parent().ok_or(ErrorKind::InvalidInput)?;
    std::fs::create_dir_all(parent)?;
    let directory = File::open(parent)?;
    directory.lock()?;
    Ok(directory)
}

/// [`acquire_parent`] that asks `stop` while it waits. A blocking wait
/// starts again after a handled signal, so it cannot be interrupted.
pub fn acquire_parent_unless(
    path: &Path,
    stop: impl Fn() -> std::io::Result<()>,
) -> std::io::Result<File> {
    let parent = path.parent().ok_or(ErrorKind::InvalidInput)?;
    std::fs::create_dir_all(parent)?;
    let directory = File::open(parent)?;
    loop {
        stop()?;
        match directory.try_lock() {
            Ok(()) => return Ok(directory),
            Err(std::fs::TryLockError::WouldBlock) => {
                std::thread::sleep(std::time::Duration::from_millis(25))
            }
            Err(std::fs::TryLockError::Error(error)) => return Err(error),
        }
    }
}

/// Hold an exclusive lock until the returned file drops.
pub fn acquire_exact(path: &Path) -> std::io::Result<File> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    // Append mode, created if missing, default mode: like Python's `open("a+")`.
    let lock: File = OpenOptions::new().append(true).create(true).open(path)?;
    lock.lock()?;
    Ok(lock)
}

struct Entry {
    path: PathBuf,
    identity: (u64, u64),
    file: Rc<File>,
}

thread_local! {
    // Only the owning thread can reuse a lock. Other writers must still wait.
    static HELD: RefCell<Vec<Entry>> = const { RefCell::new(Vec::new()) };
}

/// A thread-bound guard. Nested holds share one open file description,
/// including when two names refer to the same lock on a case-insensitive disk.
pub struct Held {
    path: PathBuf,
    file: Rc<File>,
}

impl Drop for Held {
    fn drop(&mut self) {
        HELD.with_borrow_mut(|held| {
            if let Some(at) = held
                .iter()
                .position(|entry| entry.path == self.path && Rc::ptr_eq(&entry.file, &self.file))
            {
                held.swap_remove(at);
            }
        });
    }
}

pub fn hold_exact(path: &Path) -> std::io::Result<Held> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let opened = OpenOptions::new()
        .append(true)
        .create(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    let meta = opened.metadata()?;
    if !meta.is_file() {
        return Err(ErrorKind::InvalidInput.into());
    }
    let identity = (meta.dev(), meta.ino());
    let existing = HELD.with_borrow(|held| {
        held.iter()
            .find(|entry| entry.identity == identity)
            .map(|entry| Rc::clone(&entry.file))
    });
    let file = match existing {
        Some(file) => file,
        None => {
            opened.lock()?;
            Rc::new(opened)
        }
    };
    HELD.with_borrow_mut(|held| {
        held.push(Entry {
            path: path.to_owned(),
            identity,
            file: Rc::clone(&file),
        })
    });
    Ok(Held {
        path: path.to_owned(),
        file,
    })
}

pub fn held_here(path: &Path) -> bool {
    HELD.with_borrow(|held| held.iter().any(|entry| entry.path == path))
}

/// [`with_exact_lock`] that does not wait: None when another holder has it.
pub fn try_with_exact_lock<T>(path: &Path, f: impl FnOnce() -> T) -> std::io::Result<Option<T>> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let lock = OpenOptions::new().append(true).create(true).open(path)?;
    match lock.try_lock() {
        Ok(()) => Ok(Some(f())),
        Err(std::fs::TryLockError::WouldBlock) => Ok(None),
        Err(std::fs::TryLockError::Error(error)) => Err(error),
    }
}

/// Runs `f` while holding an exclusive lock on the exact supplied path.
/// The caller owns lock-path identity; the handle releases it on drop.
pub fn with_exact_lock<T>(path: &Path, f: impl FnOnce() -> T) -> std::io::Result<T> {
    let lock = hold_exact(path)?;
    let out = f();
    drop(lock);
    Ok(out)
}

/// Runs `f` while holding the exclusive lock for `path`.
pub fn with_lock<T>(path: &Path, f: impl FnOnce() -> T) -> std::io::Result<T> {
    let _locks = hold_writer(path)?;
    Ok(f())
}

/// `store.append_jsonl` for rows already encoded as JSON lines.
///
/// A sealed file is one ciphertext: read, add, rewrite atomically, all under
/// the lock. A plain file just gets the text appended under the lock.
pub fn append_jsonl_text(
    path: &Path,
    key: Option<&str>,
    seal: bool,
    rows_text: &str,
) -> Result<(), StoreError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    with_lock(path, || -> Result<(), StoreError> {
        if !seal {
            crate::write_mark::mark();
            let mut fh = OpenOptions::new().append(true).create(true).open(path)?;
            fh.write_all(rows_text.as_bytes())?;
            return Ok(());
        }
        let old = match std::fs::read(path) {
            Ok(stored) => crate::open(key, &stored).map_err(|_| StoreError::Vault)?,
            Err(e) if e.kind() == ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(e.into()),
        };
        let mut text = String::from_utf8(old).map_err(|_| StoreError::Vault)?;
        text.push_str(rows_text);
        atomic::write_text(path, key, seal, &text)
    })?
}

#[cfg(test)]
mod tests {
    use super::*;
    const KEY: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "cb-lock-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn lock_path_is_the_python_sibling() {
        let p = Path::new("a/b/rows.jsonl");
        assert_eq!(lock_path(p), Path::new("a/b/.rows.jsonl.lock"));
    }

    #[test]
    fn exact_lock_preserves_the_callers_path_identity() {
        let dir = scratch("exact");
        let path = dir.join("work/feed/.lock");
        with_exact_lock(&path, || ()).unwrap();
        assert!(path.is_file());
        assert!(!dir.join("work/feed/.lock.lock").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_held_lock_is_known_to_its_thread_and_is_not_taken_twice() {
        let dir = scratch("held");
        let path = dir.join("feed/.lock");
        let held = hold_exact(&path).unwrap();
        assert!(held_here(&path));
        assert_eq!(try_with_exact_lock(&path, || ()).unwrap(), None);
        let other = path.clone();
        assert!(!std::thread::spawn(move || held_here(&other))
            .join()
            .unwrap());
        drop(held);
        assert!(!held_here(&path));
        assert_eq!(try_with_exact_lock(&path, || ()).unwrap(), Some(()));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_second_holder_waits_for_the_first() {
        let dir = scratch("wait");
        let path = dir.join("rows.jsonl");
        with_lock(&path, || {
            let other = OpenOptions::new()
                .append(true)
                .open(lock_path(&path))
                .unwrap();
            assert!(other.try_lock().is_err());
        })
        .unwrap();
        let other = OpenOptions::new()
            .append(true)
            .open(lock_path(&path))
            .unwrap();
        assert!(other.try_lock().is_ok());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn sealed_appends_from_threads_keep_every_row() {
        let dir = scratch("sealed");
        let path = dir.join("rows.jsonl");
        let handles: Vec<_> = (0..8)
            .map(|t| {
                let path = path.clone();
                std::thread::spawn(move || {
                    for i in 0..10 {
                        let row = format!("{{\"id\": \"t{t}-{i}\"}}\n");
                        append_jsonl_text(&path, Some(KEY), true, &row).unwrap();
                    }
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }
        let plain = crate::open(Some(KEY), &std::fs::read(&path).unwrap()).unwrap();
        let text = String::from_utf8(plain).unwrap();
        assert_eq!(text.lines().count(), 80);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn plain_append_adds_text() {
        let dir = scratch("plain");
        let path = dir.join("sub").join("rows.jsonl");
        append_jsonl_text(&path, None, false, "{\"id\": 1}\n").unwrap();
        append_jsonl_text(&path, None, false, "{\"id\": 2}\n").unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text, "{\"id\": 1}\n{\"id\": 2}\n");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
