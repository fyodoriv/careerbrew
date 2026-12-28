//! The local file sink for company telemetry (#1823): allowlisted usage
//! records as JSON lines, and no network.
//!
//! The writer opens each parent folder by descriptor without following a
//! link, holds a lock on the folder, creates the file with mode 0600, never
//! renames over an existing file, and leaves no partial line.

use rustix::fs::{
    flock, mkdirat, open, openat, renameat_with, FlockOperation, Mode, OFlags, RenameFlags,
};
use rustix::io::Errno;
use serde_json::Value;
use std::ffi::OsStr;
use std::io::{self, Write};
use std::os::fd::OwnedFd;
use std::os::unix::fs::{FileExt, MetadataExt, PermissionsExt};
use std::path::{Component, Path};

/// The size at which the file moves to `<name>.1` before the next batch.
pub const MAX_BYTES: u64 = 4 * 1024 * 1024;

/// How every record starts. An existing file that starts otherwise is not ours,
/// so it is never cut, moved or appended to.
const MARK: &[u8] = b"{\"careerbrew\":1,";

const LINKED: &str = "a parent folder of the telemetry file is a link or is not a folder";
const NOT_OURS: &str = "the telemetry file holds something else";
const UNSAFE: &str = "the telemetry file is not a plain file of this user with one name";
const ROTATED: &str = "the rotated telemetry file is still there; move it away to continue";
const BUSY: &str = "another writer holds the telemetry folder";
const FAILED: &str = "the telemetry file could not be written";

/// The exact lines for a batch: the same allowlisted object every sink gets,
/// with its time in epoch seconds. No plugin or user text goes in.
pub fn body(events: &[Value], install_id: &str) -> String {
    events
        .iter()
        .map(|event| {
            let mut record = super::event_object(event, install_id, false);
            record.insert("time".into(), super::epoch_seconds(event).into());
            let rest = Value::Object(record).to_string();
            let mut line = String::from_utf8_lossy(MARK).into_owned();
            line.push_str(&rest[1..]);
            line.push('\n');
            line
        })
        .collect()
}

/// Appends whole lines to `path`, which must be absolute. A failure leaves the
/// file with whole lines only, so the caller keeps its cursor and sends again.
pub fn append(path: &Path, body: &str, max: u64) -> Result<(), &'static str> {
    append_through(path, body.as_bytes(), max, |file, bytes| {
        file.write_all(bytes)
    })
}

/// `append` with the write itself supplied, so a test can cut it short.
fn append_through(
    path: &Path,
    body: &[u8],
    max: u64,
    write: impl FnOnce(&mut std::fs::File, &[u8]) -> io::Result<()>,
) -> Result<(), &'static str> {
    let (folder, name) = open_folder(path)?;
    flock(&folder, FlockOperation::NonBlockingLockExclusive).map_err(|_| BUSY)?;
    let mut file = open_file(&folder, name)?;
    let mut length = drop_partial_line(&file)?;
    if length > 0 && length.saturating_add(body.len() as u64) > max {
        let mut rotated = name.to_os_string();
        rotated.push(".1");
        renameat_with(&folder, name, &folder, &rotated, RenameFlags::NOREPLACE).map_err(
            |error| {
                if error == Errno::EXIST {
                    ROTATED
                } else {
                    FAILED
                }
            },
        )?;
        file = open_file(&folder, name)?;
        length = drop_partial_line(&file)?;
    }
    let written = write(&mut file, body).and_then(|()| file.sync_all());
    if written.is_err() {
        // A crash before this cut is repaired by the next append.
        let _ = file.set_len(length).and_then(|()| file.sync_all());
        return Err(FAILED);
    }
    // The new name is durable only after its folder is.
    std::fs::File::from(folder).sync_all().map_err(|_| FAILED)
}

/// Walks from `/` one folder at a time; a missing folder is made with mode 0700.
fn open_folder(path: &Path) -> Result<(OwnedFd, &OsStr), &'static str> {
    let name = path.file_name().ok_or(FAILED)?;
    let parent = path.parent().ok_or(FAILED)?;
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let mut parts = parent.components();
    if parts.next() != Some(Component::RootDir) {
        return Err(FAILED);
    }
    let mut folder = open("/", flags, Mode::empty()).map_err(|_| FAILED)?;
    for part in parts {
        let Component::Normal(part) = part else {
            return Err(FAILED);
        };
        let next = match openat(&folder, part, flags, Mode::empty()) {
            Err(Errno::NOENT) => {
                match mkdirat(&folder, part, Mode::RWXU) {
                    Ok(()) | Err(Errno::EXIST) => {}
                    Err(_) => return Err(FAILED),
                }
                openat(&folder, part, flags, Mode::empty())
            }
            other => other,
        };
        folder = next.map_err(|error| match error {
            Errno::LOOP | Errno::NOTDIR => LINKED,
            _ => FAILED,
        })?;
    }
    Ok((folder, name))
}

fn open_file(folder: &OwnedFd, name: &OsStr) -> Result<std::fs::File, &'static str> {
    let flags = OFlags::RDWR
        | OFlags::APPEND
        | OFlags::CREATE
        | OFlags::NOFOLLOW
        | OFlags::NONBLOCK
        | OFlags::CLOEXEC;
    let file: std::fs::File = openat(folder, name, flags, Mode::RUSR | Mode::WUSR)
        .map_err(|error| match error {
            Errno::LOOP | Errno::ISDIR => UNSAFE,
            _ => FAILED,
        })?
        .into();
    let meta = file.metadata().map_err(|_| FAILED)?;
    if !meta.is_file() || meta.nlink() != 1 || meta.uid() != rustix::process::getuid().as_raw() {
        return Err(UNSAFE);
    }
    let mut start = vec![0; (meta.len() as usize).min(MARK.len())];
    file.read_exact_at(&mut start, 0).map_err(|_| FAILED)?;
    if !MARK.starts_with(&start) {
        return Err(NOT_OURS);
    }
    file.set_permissions(std::fs::Permissions::from_mode(0o600))
        .map_err(|_| FAILED)?;
    Ok(file)
}

/// Cuts the file back to its last newline and returns the new length.
fn drop_partial_line(file: &std::fs::File) -> Result<u64, &'static str> {
    let length = file.metadata().map_err(|_| FAILED)?.len();
    let mut end = length;
    let mut block = [0u8; 4096];
    while end > 0 {
        let take = end.min(block.len() as u64) as usize;
        let start = end - take as u64;
        file.read_exact_at(&mut block[..take], start)
            .map_err(|_| FAILED)?;
        if let Some(newline) = block[..take].iter().rposition(|byte| *byte == b'\n') {
            end = start + newline as u64 + 1;
            break;
        }
        end = start;
    }
    if end != length {
        file.set_len(end)
            .and_then(|()| file.sync_all())
            .map_err(|_| FAILED)?;
    }
    Ok(end)
}

#[cfg(test)]
mod tests;
