//! Wait for apt writers without holding a partial set of locks while asleep.
use std::{
    fs::File,
    io,
    os::fd::AsRawFd,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const LOCKS: [&str; 4] = [
    "/var/lib/dpkg/lock-frontend",
    "/var/lib/dpkg/lock",
    "/var/cache/apt/archives/lock",
    "/var/lib/apt/lists/lock",
];

// Downloads took ~150–198s (#3451). Five minutes leaves 5 of 30 after two 10-minute tries.
const LIMIT: Duration = Duration::from_secs(300);

fn main() {
    let mut paths: Vec<_> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    if paths.is_empty() {
        paths.extend(LOCKS.map(PathBuf::from));
    }
    if let Err(error) = wait(&paths, LIMIT) {
        eprintln!("{error}");
        std::process::exit(1);
    }
}

fn wait(paths: &[PathBuf], limit: Duration) -> io::Result<()> {
    let start = Instant::now();
    while let Some(path) = busy_lock(paths)? {
        if start.elapsed() >= limit {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                format!(
                    "Package lock {} is still held. Rerun the failed job after apt finishes.",
                    path.display()
                ),
            ));
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    Ok(())
}

fn busy_lock(paths: &[PathBuf]) -> io::Result<Option<&Path>> {
    // Keep each read lock until this pass ends. Drop them all before retrying.
    let mut held = Vec::with_capacity(paths.len());
    for path in paths {
        let file = match File::open(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Ok(file) => file,
            Err(error) => return Err(path_error("open", path, error)),
        };
        // apt uses POSIX record locks. File::lock_shared uses flock on Linux.
        // SAFETY: flock contains only integer fields. A zero length locks to EOF.
        let mut lock: libc::flock = unsafe { std::mem::zeroed() };
        lock.l_type = libc::F_RDLCK as _;
        lock.l_whence = libc::SEEK_SET as _;
        // SAFETY: file and lock remain live for this nonblocking call.
        if unsafe { libc::fcntl(file.as_raw_fd(), libc::F_SETLK, &lock) } == -1 {
            let error = io::Error::last_os_error();
            return match error.raw_os_error() {
                Some(libc::EAGAIN | libc::EACCES | libc::EINTR) => Ok(Some(path)),
                _ => Err(path_error("lock", path, error)),
            };
        }
        held.push(file);
    }
    Ok(None)
}

fn path_error(action: &str, path: &Path, error: io::Error) -> io::Error {
    io::Error::new(
        error.kind(),
        format!("Could not {action} {}: {error}", path.display()),
    )
}
