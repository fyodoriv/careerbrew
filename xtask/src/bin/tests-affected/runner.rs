//! One invocation owns at most four pytest sessions. Shutdown signals are
//! process-scoped and the selector exits immediately after reaping its children.
use super::Paths;
use careerbrew_xtask::python_source::regular;
use std::{
    env, io,
    os::unix::process::CommandExt,
    path::Path,
    process::{Child, Command},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::Duration,
};
use wait_timeout::ChildExt;

static CANCELLED: AtomicBool = AtomicBool::new(false);
extern "C" fn cancel(_: libc::c_int) {
    CANCELLED.store(true, Ordering::Relaxed);
}

fn preflight(root: &Path, modules: &Paths) -> io::Result<()> {
    for path in modules {
        regular(root, path)?;
        let module = root.join(path);
        for dir in module.ancestors().skip(1) {
            for name in [
                "conftest.py",
                "pytest.ini",
                ".pytest.ini",
                "pytest.toml",
                ".pytest.toml",
                "pyproject.toml",
                "tox.ini",
                "setup.cfg",
            ] {
                if dir.join(name).is_symlink() {
                    return Err(io::Error::other("linked pytest startup path"));
                }
            }
        }
    }
    Ok(())
}

fn spawn(root: &Path, module: &str) -> io::Result<Child> {
    let python = env::var_os("VIRTUAL_ENV")
        .map(|v| Path::new(&v).join("bin/python"))
        .unwrap_or_else(|| "python3".into());
    let mut cmd = Command::new(python);
    cmd.current_dir(root)
        .args(["-I", "-B", "-m", "pytest", "-q", "--confcutdir"])
        .arg(root)
        .arg(module);
    // SAFETY: setsid is async-signal-safe. A failed setsid prevents spawn
    // from returning a child, so each returned PID is its own group leader.
    unsafe {
        cmd.pre_exec(|| {
            if libc::setsid() < 0 {
                Err(io::Error::last_os_error())
            } else {
                Ok(())
            }
        });
    }
    cmd.spawn()
}

fn stop(active: &mut [Child]) -> io::Result<()> {
    if active.is_empty() {
        return Ok(());
    }
    let mut failed = false;
    // Keep every leader unreaped through both signals so its PID cannot
    // be recycled as the ID of an unrelated process group.
    for signal in [libc::SIGTERM, libc::SIGKILL] {
        for child in active.iter() {
            let pid = child.id() as libc::pid_t;
            // SAFETY: only target a session created by spawn above.
            if unsafe { libc::killpg(pid, signal) } < 0
                && io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH)
                && unsafe { libc::kill(pid, signal) } < 0
                && io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH)
            {
                failed = true;
            }
        }
        if signal == libc::SIGTERM {
            thread::sleep(Duration::from_millis(500));
        }
    }
    for child in active {
        failed |= !matches!(child.wait_timeout(Duration::from_secs(3)), Ok(Some(_)));
    }
    if failed {
        return Err(io::Error::other("child cleanup failed"));
    }
    Ok(())
}

pub fn run(root: &Path, modules: Paths) -> io::Result<u8> {
    preflight(root, &modules)?;
    for signal in [libc::SIGINT, libc::SIGTERM] {
        // SAFETY: the handler has C ABI and only sets an atomic flag.
        if unsafe { libc::signal(signal, cancel as *const () as libc::sighandler_t) }
            == libc::SIG_ERR
        {
            return Err(io::Error::last_os_error());
        }
    }
    let mut active = Vec::new();
    let result = drive(root, modules, &mut active);
    stop(&mut active)?;
    result
}

fn drive(root: &Path, modules: Paths, active: &mut Vec<Child>) -> io::Result<u8> {
    let mut failed = false;
    let mut pending = modules.into_iter();
    loop {
        while active.len() < 4 && !CANCELLED.load(Ordering::Relaxed) {
            let Some(module) = pending.next() else {
                break;
            };
            active.push(spawn(root, &module)?);
        }
        if CANCELLED.load(Ordering::Relaxed) {
            return Ok(130);
        }
        if active.is_empty() {
            return Ok(u8::from(failed));
        }
        for i in (0..active.len()).rev() {
            if active[i].try_wait()?.is_some() {
                failed |= !active.swap_remove(i).wait()?.success();
            }
        }
        if !active.is_empty() {
            thread::sleep(Duration::from_millis(20));
        }
    }
}
