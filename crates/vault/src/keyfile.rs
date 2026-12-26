//! Native key provider (rust-05c): the port of `src/careerbrew/keyfile.py`.
//!
//! Callers supply the facts Python reads from its process (the
//! `CAREERBREW_KEY_FILE` value, the home folder, the data root, whether sealed
//! data exists), so this module never depends on later backup, config or
//! event code. No production dispatch uses it yet.

use std::ffi::{CStr, CString, OsStr, OsString};
use std::fs::OpenOptions;
use std::io::{ErrorKind, Read, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

/// Why a key could not be read or made. Messages match Python's fix lines.
#[derive(Debug)]
pub enum KeyError {
    /// The key file is inside the data folder (Python: `ValueError`).
    InsideDataRoot,
    /// The key is missing and `create` is false (Python: `FileNotFoundError`).
    Missing(PathBuf),
    /// The key is missing but sealed data exists (Python: `VaultError`).
    MissingWithSealedData,
    /// Another writer left the key empty (Python: `OSError`).
    Empty(PathBuf),
    /// `Path.expanduser` cannot resolve a named account (Python: `RuntimeError`).
    UnknownUser,
    /// Any other file system error.
    Io(std::io::Error),
}

impl std::fmt::Display for KeyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            KeyError::InsideDataRoot => write!(f, "backup key must be outside the data folder"),
            KeyError::Missing(p) => write!(
                f,
                "backup key missing at {} (fix: restore it from your password manager)",
                p.display()
            ),
            KeyError::MissingWithSealedData => write!(
                f,
                "backup key missing but encrypted data exists \
                 (fix: restore the key from your password manager)"
            ),
            KeyError::Empty(p) => write!(
                f,
                "backup key at {} is empty (fix: restore it from your password manager)",
                p.display()
            ),
            KeyError::UnknownUser => write!(f, "could not determine home directory"),
            KeyError::Io(e) => write!(f, "{e}"),
        }
    }
}

impl From<std::io::Error> for KeyError {
    fn from(e: std::io::Error) -> Self {
        KeyError::Io(e)
    }
}

/// Follow links only to detect existing sealed data. A scan error must
/// never authorize a new key. Directory identity breaks cycles and also
/// prevents scanning the same linked tree under several names.
pub fn has_sealed_data(root: &Path) -> bool {
    scan(root).unwrap_or(true)
}

fn scan(root: &Path) -> std::io::Result<bool> {
    let mut pending = vec![root.to_path_buf()];
    let mut seen = std::collections::HashSet::new();
    while let Some(path) = pending.pop() {
        let meta = match std::fs::metadata(&path) {
            Ok(meta) => meta,
            Err(e) if e.kind() == ErrorKind::NotFound || e.raw_os_error() == Some(libc::ELOOP) => {
                continue
            }
            Err(e) => return Err(e),
        };
        if !seen.insert((meta.dev(), meta.ino())) {
            continue;
        }
        if meta.is_dir() {
            for child in std::fs::read_dir(path)? {
                pending.push(child?.path());
            }
        } else if meta.is_file() && meta.len() >= crate::MAGIC.len() as u64 {
            let mut prefix = [0; crate::MAGIC.len()];
            std::fs::File::open(path)?.read_exact(&mut prefix)?;
            if prefix.as_slice() == crate::MAGIC {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// Facts the Python provider reads from the process; supplied by the caller.
pub struct KeyFacts<'a> {
    /// The value of `CAREERBREW_KEY_FILE`, if set.
    pub env_key_file: Option<&'a str>,
    /// The home folder (`Path.home()`).
    pub home: &'a Path,
    /// The data root (`paths.data_root(create=False)`).
    pub data_root: &'a Path,
    /// `vault._has_sealed_data()`; asked only when a key must be created.
    pub has_sealed_data: &'a dyn Fn() -> bool,
}

/// `keyfile.key_path`: the env path with `~` expanded, else the default.
pub fn key_path(env_key_file: Option<&str>, home: &Path) -> Result<PathBuf, KeyError> {
    match env_key_file {
        Some(v) if !v.is_empty() => expand_user(v, home),
        _ => Ok(home.join(".config").join("careerbrew").join("backup.key")),
    }
}

/// Current account identity for the synthetic differential adapter. The
/// account database's static result is copied into owned values immediately.
pub fn current_user() -> Option<(String, PathBuf)> {
    // SAFETY: getpwuid returns a process-owned static entry or null. Both
    // pointers are checked and copied before another account-database call.
    unsafe {
        let entry = libc::getpwuid(libc::geteuid());
        if entry.is_null() || (*entry).pw_name.is_null() || (*entry).pw_dir.is_null() {
            return None;
        }
        let name = CStr::from_ptr((*entry).pw_name)
            .to_string_lossy()
            .into_owned();
        let home = PathBuf::from(OsStr::from_bytes(
            CStr::from_ptr((*entry).pw_dir).to_bytes(),
        ));
        Some((name, home))
    }
}

fn user_home(user: &str) -> Option<PathBuf> {
    let user = CString::new(user).ok()?;
    let suggested = unsafe { libc::sysconf(libc::_SC_GETPW_R_SIZE_MAX) };
    let mut size = if suggested > 0 {
        suggested as usize
    } else {
        16_384
    };
    loop {
        let mut buffer = vec![0_u8; size];
        // SAFETY: `entry` and `buffer` are writable for this invocation;
        // getpwnam_r writes `result` only for an entry owned by this call.
        let (code, result, entry) = unsafe {
            let mut entry: libc::passwd = std::mem::zeroed();
            let mut result = std::ptr::null_mut();
            let code = libc::getpwnam_r(
                user.as_ptr(),
                &mut entry,
                buffer.as_mut_ptr().cast(),
                buffer.len(),
                &mut result,
            );
            (code, result, entry)
        };
        if code == libc::ERANGE && size < 1_048_576 {
            size *= 2;
            continue;
        }
        if code != 0 || result.is_null() || entry.pw_dir.is_null() {
            return None;
        }
        // SAFETY: a successful result owns a NUL-terminated pw_dir pointer.
        let bytes = unsafe { CStr::from_ptr(entry.pw_dir) }.to_bytes();
        return Some(PathBuf::from(OsStr::from_bytes(bytes)));
    }
}

fn expanded_path(home: &Path, suffix: &str) -> PathBuf {
    let mut bytes = home.as_os_str().as_bytes().to_vec();
    while bytes.last() == Some(&b'/') {
        bytes.pop();
    }
    bytes.extend_from_slice(suffix.as_bytes());
    if bytes.is_empty() {
        bytes.push(b'/');
    }
    PathBuf::from(OsString::from_vec(bytes))
}

/// Expand a leading tilde with the supplied home or the named account's home.
pub fn expand_user(value: &str, home: &Path) -> Result<PathBuf, KeyError> {
    if !value.starts_with('~') {
        return Ok(PathBuf::from(value));
    }
    let end = value.find('/').unwrap_or(value.len());
    let selected = if end == 1 {
        home.to_path_buf()
    } else {
        let user = &value[1..end];
        user_home(user).ok_or(KeyError::UnknownUser)?
    };
    Ok(expanded_path(&selected, &value[end..]))
}

/// `Path.resolve()` (non-strict): canonicalize the longest existing
/// ancestor, then apply the remaining parts lexically. A relative path is
/// joined to the current folder first, as Python does.
pub(crate) fn resolve(path: &Path) -> PathBuf {
    let path = match std::env::current_dir() {
        Ok(cwd) if path.is_relative() => cwd.join(path),
        _ => path.to_path_buf(),
    };
    let path = path.as_path();
    let mut rest: Vec<OsString> = Vec::new();
    let mut base = path.to_path_buf();
    loop {
        if let Ok(mut out) = base.canonicalize() {
            for part in rest.iter().rev() {
                match Path::new(part).components().next() {
                    Some(Component::ParentDir) => {
                        out.pop();
                    }
                    Some(Component::CurDir) | None => {}
                    Some(_) => out.push(part),
                }
            }
            return out;
        }
        let last = base.components().next_back();
        match (last, base.parent()) {
            (Some(c), Some(parent)) => {
                rest.push(c.as_os_str().to_owned());
                base = parent.to_path_buf();
            }
            _ => return path.to_path_buf(),
        }
    }
}

/// Follow final file links, including a missing target in an existing folder.
pub fn file_destination(path: &Path) -> std::io::Result<PathBuf> {
    use std::io::{Error, ErrorKind};

    let mut target = path.to_path_buf();
    for _ in 0..40 {
        match std::fs::symlink_metadata(&target) {
            Ok(meta) if meta.is_symlink() => {
                let folder = target
                    .parent()
                    .ok_or(ErrorKind::InvalidInput)?
                    .canonicalize()?;
                target = folder.join(std::fs::read_link(&target)?);
            }
            Ok(_) => return Ok(target),
            Err(error) if error.kind() == ErrorKind::NotFound => {
                if target == path {
                    return Ok(target);
                }
                let folder = target
                    .parent()
                    .ok_or(ErrorKind::InvalidInput)?
                    .canonicalize()?;
                return Ok(folder.join(target.file_name().ok_or(ErrorKind::InvalidInput)?));
            }
            Err(error) => return Err(error),
        }
    }
    Err(Error::new(ErrorKind::InvalidInput, "too many file links"))
}

/// `paths.require_outside_data_root`.
pub fn require_outside_data_root(path: &Path, data_root: &Path) -> Result<(), KeyError> {
    if resolve(path).starts_with(resolve(data_root)) {
        return Err(KeyError::InsideDataRoot);
    }
    Ok(())
}

/// Python `bytes.strip()`: ASCII whitespace at both ends.
fn strip(bytes: &[u8]) -> Vec<u8> {
    let ws = |b: &u8| matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c);
    let start = bytes.iter().position(|b| !ws(b)).unwrap_or(bytes.len());
    let end = bytes.iter().rposition(|b| !ws(b)).map_or(start, |i| i + 1);
    bytes[start..end].to_vec()
}

fn create_key_file(path: &Path) -> std::io::Result<std::fs::File> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
}

/// `keyfile.load_key`: read the key at `path` (default `key_path`), or with
/// `create` make a new one at mode 0600 with `O_CREAT | O_EXCL`. A run that
/// loses the creation race reads the winner's key.
pub fn load_key(create: bool, path: Option<&Path>, facts: &KeyFacts) -> Result<Vec<u8>, KeyError> {
    let path = match path {
        Some(p) => p.to_path_buf(),
        None => key_path(facts.env_key_file, facts.home)?,
    };
    require_outside_data_root(&path, facts.data_root)?;
    if path.exists() {
        return Ok(strip(&std::fs::read(&path)?));
    }
    if !create {
        return Err(KeyError::Missing(path));
    }
    if (facts.has_sealed_data)() {
        return Err(KeyError::MissingWithSealedData);
    }
    crate::write_mark::mark();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let key = fernet::Fernet::generate_key().into_bytes();
    let mut file = match create_key_file(&path) {
        Ok(f) => f,
        Err(e) if e.kind() == ErrorKind::AlreadyExists => return read_existing_key(&path),
        Err(e) => return Err(e.into()),
    };
    file.write_all(&key)?;
    drop(file);
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    Ok(key)
}

/// Read a key another process just created; wait briefly while it finishes.
fn read_existing_key(path: &Path) -> Result<Vec<u8>, KeyError> {
    for _ in 0..50 {
        let key = strip(&std::fs::read(path)?);
        if !key.is_empty() {
            return Ok(key);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    Err(KeyError::Empty(path.to_path_buf()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cbv-keyfile-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn facts<'a>(home: &'a Path, root: &'a Path, sealed: &'a dyn Fn() -> bool) -> KeyFacts<'a> {
        KeyFacts {
            env_key_file: None,
            home,
            data_root: root,
            has_sealed_data: sealed,
        }
    }

    #[test]
    fn key_path_defaults_and_expands_the_env_value() {
        let home = Path::new("/synthetic-home");
        let default = home.join(".config/careerbrew/backup.key");
        assert_eq!(key_path(None, home).unwrap(), default);
        assert_eq!(key_path(Some(""), home).unwrap(), default);
        assert_eq!(key_path(Some("~/k.key"), home).unwrap(), home.join("k.key"));
        assert_eq!(
            key_path(Some("~//k.key"), home).unwrap(),
            home.join("k.key")
        );
        assert_eq!(
            key_path(Some("~//../k.key"), home).unwrap(),
            home.join("../k.key")
        );
        assert_eq!(
            key_path(Some("/abs/k.key"), home).unwrap(),
            PathBuf::from("/abs/k.key")
        );
        assert!(matches!(
            key_path(Some("~careerbrew-no-such-user-7q9/k.key"), home),
            Err(KeyError::UnknownUser)
        ));
    }

    #[test]
    fn key_is_private_at_creation_before_any_chmod() {
        // Set a permissive umask in an isolated child, never in the test runner.
        if std::env::var_os("CB_KEY_MODE_CHILD").is_none() {
            let output = std::process::Command::new("/bin/sh")
                .args(["-c", r#"umask 022 && exec "$1" --exact keyfile::tests::key_is_private_at_creation_before_any_chmod"#, "key-mode"])
                .arg(std::env::current_exe().unwrap())
                .env("CB_KEY_MODE_CHILD", "1")
                .output().unwrap();
            assert!(
                output.status.success()
                    && String::from_utf8_lossy(&output.stdout).contains("1 passed")
            );
            return;
        }
        let dir = scratch("creation-mode");
        let file = create_key_file(&dir.join("key")).unwrap();
        assert_eq!(file.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn creates_a_0600_fernet_key_once_and_reads_it_back() {
        let dir = scratch("create");
        let root = dir.join("data");
        let no = || false;
        let f = facts(&dir, &root, &no);
        let key = load_key(true, None, &f).unwrap();
        let path = dir.join(".config/careerbrew/backup.key");
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        assert!(fernet::Fernet::new(std::str::from_utf8(&key).unwrap()).is_some());
        assert_eq!(load_key(true, None, &f).unwrap(), key);
        std::fs::write(&path, [b"\n ".as_slice(), &key, b"\n"].concat()).unwrap();
        assert_eq!(load_key(false, None, &f).unwrap(), key);
    }

    #[test]
    fn missing_key_refuses_without_create_or_with_sealed_data() {
        let dir = scratch("missing");
        let root = dir.join("data");
        let yes = || true;
        let f = facts(&dir, &root, &yes);
        assert!(matches!(
            load_key(false, None, &f),
            Err(KeyError::Missing(_))
        ));
        assert!(matches!(
            load_key(true, None, &f),
            Err(KeyError::MissingWithSealedData)
        ));
        assert!(!dir.join(".config/careerbrew/backup.key").exists());
    }

    #[test]
    fn a_key_inside_the_data_root_is_refused() {
        let dir = scratch("inside");
        let root = dir.join("data");
        std::fs::create_dir_all(&root).unwrap();
        let no = || false;
        let f = facts(&dir, &root, &no);
        let inside = root.join("sub/../backup.key");
        assert!(matches!(
            load_key(true, Some(&inside), &f),
            Err(KeyError::InsideDataRoot)
        ));
        assert!(!root.join("backup.key").exists());
    }

    #[test]
    fn an_empty_existing_key_from_a_racing_writer_is_an_error() {
        let dir = scratch("empty");
        let path = dir.join("k.key");
        std::fs::write(&path, b"  \n").unwrap();
        assert!(matches!(read_existing_key(&path), Err(KeyError::Empty(_))));
    }

    #[test]
    fn a_relative_path_resolves_against_the_current_folder() {
        let cwd = std::env::current_dir().unwrap().canonicalize().unwrap();
        let out = resolve(Path::new("cbv-missing-part/k.key"));
        assert_eq!(out, cwd.join("cbv-missing-part/k.key"));
        assert!(out.is_absolute());
    }

    #[test]
    fn losing_the_creation_race_reads_the_winners_key() {
        let dir = scratch("race");
        let root = dir.join("data");
        let path = dir.join(".config/careerbrew/backup.key");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let winner = fernet::Fernet::generate_key().into_bytes();
        std::fs::write(&path, [winner.as_slice(), b"\n"].concat()).unwrap();
        assert_eq!(read_existing_key(&path).unwrap(), winner);
        let no = || false;
        let f = facts(&dir, &root, &no);
        assert_eq!(load_key(true, None, &f).unwrap(), winner);
    }
}
