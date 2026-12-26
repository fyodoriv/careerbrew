//! The Python handler behind the Rust server: at most one child at a time.
//!
//! A request that needs it starts `careerbrew serve` on a private free port
//! and waits. A request that waited too long answers without it, and the next
//! one waits for the same child. A child that never answers is stopped, and a
//! child that fails at once is not started again for a while.

use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

#[derive(Clone, Copy)]
pub struct Limits {
    /// How long one request waits (`server.START_WAIT_SECONDS`).
    pub wait: Duration,
    /// A child with no port after this long is stopped.
    pub give_up: Duration,
    /// The pause after a child that failed.
    pub retry_after: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            wait: Duration::from_secs(20),
            give_up: Duration::from_secs(60),
            retry_after: Duration::from_secs(10),
        }
    }
}

pub struct Backend {
    python: PathBuf,
    root: PathBuf,
    /// The child's port; 0 while none answers.
    port: Arc<AtomicU16>,
    limits: Limits,
    slot: Mutex<Slot>,
    server_header: OnceLock<Option<String>>,
    /// The server's pinned token; "" when it has none.
    pub(crate) pinned: String,
}

#[derive(Default)]
struct Slot {
    /// The running child and when it started.
    child: Option<(Child, Instant)>,
    retry_at: Option<Instant>,
}

// The slot owns the handler for the lifetime of this backend. Dropping a
// Child only closes its handles, so a handler can outlive the server.
impl Drop for Slot {
    fn drop(&mut self) {
        if let Some((mut child, _)) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Backend {
    pub(crate) fn python(&self) -> &std::path::Path {
        &self.python
    }

    pub fn new(python: PathBuf, root: PathBuf, port: Arc<AtomicU16>, limits: Limits) -> Self {
        Self {
            python,
            root,
            port,
            limits,
            slot: Mutex::default(),
            server_header: OnceLock::new(),
            pinned: String::new(),
        }
    }

    /// The Python HTTP header, without starting the handler. Most venvs record
    /// the full version. Use a one-time version probe when they omit the patch.
    pub(crate) fn server_header(&self) -> Option<&str> {
        self.server_header
            .get_or_init(|| {
                let config = self.python.parent()?.parent()?.join("pyvenv.cfg");
                let meta = std::fs::read_to_string(config).unwrap_or_default();
                let parse = |version: &str| {
                    let parts: Vec<_> = version.trim().split('.').take(3).collect();
                    (parts.len() == 3 && parts.iter().all(|part| part.parse::<u16>().is_ok()))
                        .then(|| format!("BaseHTTP/0.6 Python/{}", parts.join(".")))
                };
                if let Some(header) = meta.lines().find_map(|line| {
                    let (key, value) = line.split_once('=')?;
                    matches!(key.trim(), "version_info" | "version" | "python-version")
                        .then(|| parse(value))
                        .flatten()
                }) {
                    return Some(header);
                }
                if meta.is_empty() {
                    return None;
                }
                let output = Command::new(&self.python)
                    .args(["-I", "-S", "--version"])
                    .stderr(Stdio::null())
                    .output()
                    .ok()?;
                if !output.status.success() {
                    return None;
                }
                parse(
                    std::str::from_utf8(&output.stdout)
                        .ok()?
                        .strip_prefix("Python ")?,
                )
            })
            .as_deref()
    }

    /// The handler's port, after starting it when it is not up; 0 when none
    /// answers yet. The lock is held only to look at the child.
    pub fn port(&self) -> u16 {
        let deadline = Instant::now() + self.limits.wait;
        loop {
            let port = self.port.load(Ordering::SeqCst);
            if port != 0 {
                return port;
            }
            if !self.look() || Instant::now() >= deadline {
                return 0;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Start, keep or stop the child. False when a request should not wait.
    fn look(&self) -> bool {
        let Ok(mut slot) = self.slot.lock() else {
            return false;
        };
        let now = Instant::now();
        if let Some((child, since)) = slot.child.as_mut() {
            let age = since.elapsed();
            let exited = !matches!(child.try_wait(), Ok(None));
            let stuck = age >= self.limits.give_up && self.port.load(Ordering::SeqCst) == 0;
            if !exited && !stuck {
                return true;
            }
            let _ = child.kill();
            let _ = child.wait();
            slot.child = None;
            if stuck || age < self.limits.retry_after {
                slot.retry_at = Some(now + self.limits.retry_after);
                return false;
            }
        }
        if slot.retry_at.is_some_and(|at| now < at) {
            return false;
        }
        match self.spawn() {
            Some(child) => {
                slot.child = Some((child, now));
                true
            }
            None => {
                slot.retry_at = Some(now + self.limits.retry_after);
                false
            }
        }
    }

    fn spawn(&self) -> Option<Child> {
        let mut command = Command::new(&self.python);
        if !self.pinned.is_empty() {
            command.env("CAREERBREW_SERVE_TOKEN", &self.pinned);
        }
        let child = command
            .args(["-m", "careerbrew", "serve", "--port", "0"])
            // The front owns the sole writer for this child-instance pipe.
            // It never writes. The OS closes it even if the front receives SIGKILL.
            .env("CAREERBREW_WEB_PARENT_PIPE", "1")
            .env("CAREERBREW_HOME", &self.root)
            // The handler must not route back into the native server.
            .env("CAREERBREW_NATIVE", "off")
            .env_remove("CAREERBREW_NATIVE_HANDOFF")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn();
        let Ok(mut child) = child else {
            eprintln!(
                "careerbrew web: the Python handler did not start; forwarded views answer 502"
            );
            return None;
        };
        let stdout = child.stdout.take()?;
        let port = Arc::clone(&self.port);
        std::thread::spawn(move || {
            let marker = "careerbrew web app: http://127.0.0.1:";
            let mut own = 0;
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if let Some(rest) = line.find(marker).map(|i| &line[i + marker.len()..]) {
                    let digits = rest
                        .chars()
                        .take_while(char::is_ascii_digit)
                        .collect::<String>();
                    if let Ok(found) = digits.parse::<u16>() {
                        own = found;
                        port.store(found, Ordering::SeqCst);
                    }
                }
            }
            // Only this child's port: a later child may have stored its own.
            let _ = port.compare_exchange(own, 0, Ordering::SeqCst, Ordering::SeqCst);
            eprintln!("careerbrew web: the Python handler stopped; forwarded views answer 502");
        });
        Some(child)
    }
}
