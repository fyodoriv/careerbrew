//! Read a child's output inside the same time limit as the child itself.
//!
//! A reader thread that is joined after the child ended has no limit: it
//! waits for end of file, and whatever the child started in the background
//! can hold the pipe open for ever. So both pipes are polled here, on the
//! caller's thread, until one deadline.

use std::io::{self, Read};
use std::os::fd::{AsRawFd, RawFd};
use std::process::{Child, ExitStatus};
use std::time::Instant;

/// A child that ended, with everything it wrote to its piped outputs.
pub struct Captured {
    pub status: ExitStatus,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

/// Wait for `child` and read the outputs that are piped, until `deadline`.
///
/// None: the child ran past the deadline, or a process it started still held
/// an output open there. The child is then killed and reaped, and the partial
/// output is dropped, like `subprocess.run(timeout=...)`. A process that the
/// child started is left running.
pub fn read_within(child: &mut Child, deadline: Instant) -> io::Result<Option<Captured>> {
    Ok(match read_capped(child, deadline, usize::MAX)? {
        Capped::Ended(done) => Some(done),
        Capped::Late | Capped::TooMuch => None,
    })
}

/// How a child with an output limit ended.
pub enum Capped {
    Ended(Captured),
    /// The deadline passed first.
    Late,
    /// The two outputs together went over the limit.
    TooMuch,
}

/// [`read_within`] for a child whose output nothing bounds: it is also killed
/// when its two outputs together pass `most` bytes, so endless printing
/// cannot fill the memory.
pub fn read_capped(child: &mut Child, deadline: Instant, most: usize) -> io::Result<Capped> {
    let result = drain(child, deadline, most);
    if !matches!(result, Ok(Capped::Ended(_))) {
        // Both do nothing for a child that is already reaped.
        let _ = child.kill();
        let _ = child.wait();
    }
    result
}

fn drain(child: &mut Child, deadline: Instant, most: usize) -> io::Result<Capped> {
    let mut stdout = child.stdout.take();
    let mut stderr = child.stderr.take();
    let fds: [Option<RawFd>; 2] = [
        stdout.as_ref().map(AsRawFd::as_raw_fd),
        stderr.as_ref().map(AsRawFd::as_raw_fd),
    ];
    // `poll` skips a negative descriptor: no pipe, or a finished one.
    let mut polls = fds.map(|fd| libc::pollfd {
        fd: fd.unwrap_or(-1),
        events: libc::POLLIN,
        revents: 0,
    });
    let mut readers: [Option<&mut dyn Read>; 2] = [
        stdout.as_mut().map(|pipe| pipe as &mut dyn Read),
        stderr.as_mut().map(|pipe| pipe as &mut dyn Read),
    ];
    let mut output = [Vec::new(), Vec::new()];
    let mut buffer = [0u8; 16384];
    loop {
        let status = child.try_wait()?;
        if let Some(status) = status {
            if polls.iter().all(|p| p.fd < 0) {
                let [stdout, stderr] = output;
                return Ok(Capped::Ended(Captured {
                    status,
                    stdout,
                    stderr,
                }));
            }
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Ok(Capped::Late);
        }
        if output[0].len() + output[1].len() > most {
            return Ok(Capped::TooMuch);
        }
        let wait = remaining.as_millis().clamp(1, 5) as libc::c_int;
        // SAFETY: both entries are writable, and the pipes they name stay
        // open for the whole call.
        let ready = unsafe { libc::poll(polls.as_mut_ptr(), polls.len() as _, wait) };
        if ready < 0 {
            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(error);
        }
        for (i, poll) in polls.iter_mut().enumerate() {
            if poll.fd < 0 || poll.revents == 0 {
                continue;
            }
            let Some(reader) = readers[i].as_mut() else {
                continue;
            };
            // A hang-up can come with unread bytes. One read for each ready
            // pipe, so endless output cannot delay the deadline check.
            match reader.read(&mut buffer) {
                Ok(0) => poll.fd = -1,
                Ok(n) => output[i].extend_from_slice(&buffer[..n]),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
    }
}
