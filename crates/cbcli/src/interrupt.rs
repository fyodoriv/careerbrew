//! Ctrl-C at a prompt: the session prints its summary, as Python does.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

static HIT: AtomicBool = AtomicBool::new(false);

extern "C" fn on_interrupt(_: libc::c_int) {
    HIT.store(true, Ordering::SeqCst);
}

pub enum Reply {
    Line(String),
    End,
    Interrupted,
}

/// Holds the Ctrl-C handler while a session asks. A grade that is being
/// saved finishes; the next prompt reports the interrupt.
pub struct Prompts(libc::sighandler_t);

impl Prompts {
    pub fn start() -> Self {
        HIT.store(false, Ordering::SeqCst);
        let handler = on_interrupt as extern "C" fn(libc::c_int) as libc::sighandler_t;
        // SAFETY: the handler only stores to an atomic.
        Self(unsafe { libc::signal(libc::SIGINT, handler) })
    }

    /// One line from the input. The read runs aside: std retries an
    /// interrupted read, so only the flag can end the wait.
    pub fn read(&self) -> Reply {
        if HIT.swap(false, Ordering::SeqCst) {
            return Reply::Interrupted;
        }
        let (send, receive) = mpsc::channel();
        std::thread::spawn(move || {
            let mut line = String::new();
            let read = std::io::stdin().read_line(&mut line);
            let _ = send.send(match read {
                Ok(0) | Err(_) => None,
                Ok(_) => Some(line),
            });
        });
        loop {
            let got = receive.recv_timeout(Duration::from_millis(20));
            if HIT.swap(false, Ordering::SeqCst) {
                return Reply::Interrupted;
            }
            match got {
                Ok(Some(line)) => return Reply::Line(line),
                Ok(None) | Err(RecvTimeoutError::Disconnected) => return Reply::End,
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
    }
}

impl Drop for Prompts {
    fn drop(&mut self) {
        // SAFETY: puts back the handler `start` replaced.
        unsafe { libc::signal(libc::SIGINT, self.0) };
    }
}
