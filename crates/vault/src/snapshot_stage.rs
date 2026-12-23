//! Own a private staging directory until publication or cleanup.

use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::{
    ffi::{OsStrExt, OsStringExt},
    fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt},
};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI32, Ordering};
use uuid::Uuid;

static SIGNAL: AtomicI32 = AtomicI32::new(0);

extern "C" fn interrupt(signal: libc::c_int) {
    SIGNAL.store(signal, Ordering::Relaxed);
}

pub struct Signals([(libc::c_int, libc::sigaction); 2]);

impl Signals {
    pub fn install() -> io::Result<Self> {
        SIGNAL.store(0, Ordering::Relaxed);
        let mut guard = Self(unsafe { std::mem::zeroed() });
        for (index, signal) in [libc::SIGINT, libc::SIGTERM].into_iter().enumerate() {
            // Only the handler pointer, signal mask and flags are passed to the OS.
            let mut action: libc::sigaction = unsafe { std::mem::zeroed() };
            action.sa_sigaction = interrupt as *const () as libc::sighandler_t;
            action.sa_flags = libc::SA_RESTART;
            if unsafe { libc::sigaction(signal, &action, &mut guard.0[index].1) } != 0 {
                return Err(io::Error::last_os_error());
            }
            guard.0[index].0 = signal;
        }
        Ok(guard)
    }
}

impl Drop for Signals {
    fn drop(&mut self) {
        for (signal, action) in &self.0 {
            if *signal != 0 {
                unsafe { libc::sigaction(*signal, action, std::ptr::null_mut()) };
            }
        }
    }
}

pub fn signal() -> i32 {
    SIGNAL.load(Ordering::Relaxed)
}

pub fn check() -> io::Result<()> {
    if signal() != 0 {
        return Err(io::ErrorKind::Interrupted.into());
    }
    Ok(())
}

pub fn private_dir(path: &Path) -> io::Result<()> {
    DirBuilder::new().recursive(true).mode(0o700).create(path)?;
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_dir()
        || metadata.uid() != unsafe { libc::geteuid() }
        || metadata.mode() & 0o077 != 0
    {
        return Err(io::Error::other("backup state folder must be owner-only"));
    }
    Ok(())
}

fn journal(home: &Path) -> PathBuf {
    home.join(".config/careerbrew/backup-state/stages")
}

fn container(parent: &Path, id: &str) -> PathBuf {
    parent.join(format!(".careerbrew-backup-stage-{id}"))
}

pub struct Stage {
    container: PathBuf,
    record: PathBuf,
    lock: File,
    owns_container: bool,
}

impl Stage {
    pub fn new(home: &Path, parent: &Path) -> io::Result<Self> {
        check()?;
        let directory = journal(home);
        private_dir(&directory)?;
        let gate = File::open(&directory)?;
        gate.lock()?;
        let id = Uuid::new_v4().simple().to_string();
        let record = directory.join(&id);
        let container = container(parent, &id);
        let lock = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&record)?;
        lock.lock()?;
        let mut stage = Self {
            container,
            record,
            lock,
            owns_container: false,
        };
        // Record the parent before creating any path that can hold plaintext.
        (&stage.lock).write_all(parent.as_os_str().as_bytes())?;
        stage.lock.sync_all()?;
        DirBuilder::new().mode(0o700).create(&stage.container)?;
        stage.owns_container = true;
        Ok(stage)
    }

    pub fn path(&self) -> PathBuf {
        self.container.join("vault")
    }

    pub fn publication_path(&self) -> PathBuf {
        self.container.join("publish")
    }

    pub fn lock_fd(&self) -> RawFd {
        self.lock.as_raw_fd()
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        if !self.owns_container || remove(&self.container).is_ok() {
            let _ = fs::remove_file(&self.record);
        }
    }
}

pub fn sweep(home: &Path) -> io::Result<()> {
    let directory = journal(home);
    if !directory.try_exists()? {
        return Ok(());
    }
    private_dir(&directory)?;
    let gate = File::open(&directory)?;
    gate.lock()?;
    for entry in fs::read_dir(&directory)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(id) = name
            .to_str()
            .filter(|id| id.len() == 32 && id.bytes().all(|byte| byte.is_ascii_hexdigit()))
        else {
            continue;
        };
        let mut record = match OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(entry.path())
        {
            Ok(record) => record,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        };
        if !record.metadata()?.is_file() || record.try_lock().is_err() {
            continue;
        }
        let mut bytes = Vec::new();
        record.read_to_end(&mut bytes)?;
        let parent = PathBuf::from(std::ffi::OsString::from_vec(bytes));
        if parent.is_absolute() {
            if !parent.try_exists()? {
                // A volume may be offline. Keep its cleanup record until it returns.
                continue;
            }
            remove(&container(&parent, id))?;
        }
        match fs::remove_file(entry.path()) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

fn remove(path: &Path) -> io::Result<()> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    if !metadata.is_dir() {
        return fs::remove_file(path);
    }
    // A backup can contain directories without owner write permission.
    fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    for entry in fs::read_dir(path)? {
        remove(&entry?.path())?;
    }
    fs::remove_dir(path)
}
