//! The caller bounds this wait with timeout, as in the browser install retry.
use std::{fs::File, io, os::fd::AsRawFd};

fn main() -> io::Result<()> {
    let path = std::env::args_os()
        .nth(1)
        .unwrap_or_else(|| "/var/lib/apt/lists/lock".into());
    let file = match File::open(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        other => other?,
    };
    // apt uses POSIX record locks. File::lock_shared uses flock on Linux.
    // SAFETY: flock contains only integer fields. A zero length locks to EOF.
    let mut lock: libc::flock = unsafe { std::mem::zeroed() };
    lock.l_type = libc::F_RDLCK as _;
    lock.l_whence = libc::SEEK_SET as _;
    loop {
        // SAFETY: file and lock remain live until the blocking call returns.
        if unsafe { libc::fcntl(file.as_raw_fd(), libc::F_SETLKW, &lock) } == 0 {
            return Ok(());
        }
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
}
