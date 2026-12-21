//! Process identity for a synthetic gate command (#1115).
//!
//! The fixture starts each command with `setsid` in a pre-exec hook. A
//! successful spawn therefore proves the child leads its own session and group.
//! A fast command can still exit before the fixture asks the OS for that
//! identity, and macOS then answers `ESRCH` for the exited child. That answer is
//! accepted only when the child handle also shows a verified exit. No signal is
//! ever sent for it: an exited leader never authorizes one.
use std::io;

/// How the fixture verified one command's session and process group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Identity {
    /// The OS reported the child as its own group and session leader.
    Queried,
    /// The child exited before the lookup. The pre-exec `setsid` had succeeded.
    ExitedBeforeLookup,
    /// Any other result. The fixture refuses to trust or signal the group.
    Unverified,
}

impl Identity {
    pub fn owned(self) -> bool {
        self != Self::Unverified
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Queried => "queried",
            Self::ExitedBeforeLookup => "exited-before-lookup",
            Self::Unverified => "unverified",
        }
    }
}

/// Group and session of one process, or the `errno` of the failed lookup.
pub type Lookup = Result<(libc::pid_t, libc::pid_t), i32>;

/// Ask the OS for the group and session of `pid`.
pub fn os_lookup(pid: libc::pid_t) -> Lookup {
    // SAFETY: both calls only read process tables for a PID the handle owns.
    let pgid = unsafe { libc::getpgid(pid) };
    if pgid < 0 {
        return Err(io::Error::last_os_error().raw_os_error().unwrap_or(0));
    }
    // SAFETY: as above.
    let sid = unsafe { libc::getsid(pid) };
    if sid < 0 {
        return Err(io::Error::last_os_error().raw_os_error().unwrap_or(0));
    }
    Ok((pgid, sid))
}

/// Classify a command from its lookup. `exited` reports a verified exit of the
/// same child and runs only when the lookup says the process is gone.
pub fn classify(
    pid: libc::pid_t,
    lookup: Lookup,
    exited: impl FnOnce() -> bool,
) -> (Identity, Option<libc::pid_t>, Option<libc::pid_t>) {
    match lookup {
        Ok((pgid, sid)) if pgid == pid && sid == pid => (Identity::Queried, Some(pgid), Some(sid)),
        Ok((pgid, sid)) => (Identity::Unverified, Some(pgid), Some(sid)),
        Err(errno) if errno == libc::ESRCH && exited() => {
            (Identity::ExitedBeforeLookup, None, None)
        }
        Err(_) => (Identity::Unverified, None, None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        os::unix::process::CommandExt,
        process::{Command, Stdio},
        time::Duration,
    };

    #[test]
    fn a_leader_of_its_own_group_and_session_is_queried() {
        let (identity, pgid, sid) = classify(42, Ok((42, 42)), || unreachable!());
        assert_eq!(
            (identity, pgid, sid),
            (Identity::Queried, Some(42), Some(42))
        );
    }

    #[test]
    fn a_borrowed_group_or_session_is_never_trusted() {
        for lookup in [Ok((7, 42)), Ok((42, 7)), Ok((7, 7))] {
            let (identity, ..) = classify(42, lookup, || unreachable!());
            assert!(!identity.owned(), "{lookup:?}");
        }
    }

    #[test]
    fn a_verified_exit_before_the_lookup_keeps_ownership() {
        let (identity, pgid, sid) = classify(42, Err(libc::ESRCH), || true);
        assert_eq!(identity, Identity::ExitedBeforeLookup);
        assert_eq!((pgid, sid), (None, None));
        assert!(identity.owned());
    }

    #[test]
    fn a_missing_process_without_a_verified_exit_stays_unverified() {
        let (identity, ..) = classify(42, Err(libc::ESRCH), || false);
        assert!(!identity.owned());
    }

    #[test]
    fn any_other_lookup_error_stays_unverified() {
        for errno in [libc::EPERM, libc::EINVAL, 0] {
            let (identity, ..) = classify(42, Err(errno), || unreachable!());
            assert!(!identity.owned(), "errno {errno}");
        }
    }

    /// The issue's measurement: a fast `setsid` child, looked up 0.1 s late.
    #[test]
    fn a_fast_git_style_child_keeps_ownership_when_the_lookup_is_late() {
        for round in 0..10 {
            let mut cmd = Command::new("true");
            cmd.stdin(Stdio::null());
            // SAFETY: the only pre-exec operation is the async-signal-safe setsid call.
            unsafe {
                cmd.pre_exec(|| {
                    if libc::setsid() < 0 {
                        Err(io::Error::last_os_error())
                    } else {
                        Ok(())
                    }
                });
            }
            let mut child = cmd.spawn().unwrap();
            let pid = child.id() as libc::pid_t;
            std::thread::sleep(Duration::from_millis(100));
            let (identity, ..) = classify(pid, os_lookup(pid), || {
                matches!(child.try_wait(), Ok(Some(_)))
            });
            assert!(identity.owned(), "round {round}: {identity:?}");
            // The cached status still reaches the caller after the exit check.
            assert!(child.wait().unwrap().success());
        }
    }
}
