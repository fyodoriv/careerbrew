//! Stops what a census command left running. Only the census loads this file:
//! the step tests that share `home.rs` never restore a home this way.
use crate::common::{self, Home};
use std::path::Path;
#[cfg(target_os = "linux")]
use std::{fs, time::Duration};

/// Stops every process still running for the home at `data`, then returns. A
/// command can leave a detached child behind (#1946). `stop_web` knows only the
/// server in `web.json`; any other writer makes the next `restore` fail with
/// "Directory not empty". A child is found by the `CAREERBREW_HOME` it
/// inherited. Linux only, as the hosted gate is.
pub fn stop_writers(data: &Path) {
    #[cfg(target_os = "linux")]
    {
        let mark = format!("CAREERBREW_HOME={}", data.display()).into_bytes();
        for _ in 0..100 {
            let mut found = false;
            for entry in fs::read_dir("/proc").unwrap().flatten() {
                let name = entry.file_name();
                let Some(pid) = name.to_str().and_then(|n| n.parse::<libc::pid_t>().ok()) else {
                    continue;
                };
                // Unreadable: another user's process, or one that just ended.
                let Ok(env) = fs::read(entry.path().join("environ")) else {
                    continue;
                };
                if env.split(|byte| *byte == 0).any(|var| var == mark) {
                    let line = fs::read(entry.path().join("cmdline")).unwrap_or_default();
                    // Shown when the census fails: it names the writer.
                    println!(
                        "stopped a leftover process: {}",
                        String::from_utf8_lossy(&line).replace('\0', " ")
                    );
                    // SAFETY: kill takes no pointer; the process carries the
                    // mark of this test's own temporary home.
                    unsafe { libc::kill(pid, libc::SIGKILL) };
                    found = true;
                }
            }
            if !found {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("a process of the census home did not stop");
    }
    #[cfg(not(target_os = "linux"))]
    let _ = data;
}

/// Copy outside the live path. A detached child can create records/work
/// while cp is still populating its parent (#2767).
pub fn restore(h: &Home) {
    let live = h.home.parent().unwrap();
    let stage = tempfile::tempdir_in(live.parent().unwrap()).unwrap();
    let ready = stage.path().join("ready");
    common::copy_tree(&live.with_file_name("snap"), &ready);
    // Check for children after the copy, just before replacing this case.
    stop_writers(&h.data);
    if careerbrew_vault::test_home::is_marked(&h.data) {
        careerbrew_vault::test_home::marked(ready.join(h.data.file_name().unwrap()));
    }
    std::fs::rename(live, stage.path().join("previous")).unwrap();
    std::fs::rename(ready, live).unwrap();
    stage.close().unwrap();
}
