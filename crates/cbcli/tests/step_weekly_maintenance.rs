//! The first work session of the week starts the weekly Mac pass of the
//! dotfiles (#1167). The pass is a stand-in script: no case starts the real
//! one. The seven-day record and the lock are the command's own.
mod port_home;

use port_home::Home;
use std::os::unix::fs::PermissionsExt;
use std::time::{Duration, Instant};

const NOW: &str = "2026-10-23T09:00:00+00:00";
const ON: &str = "work_checkouts: []\nwork_weekly_maintenance: true\n";
const OFF: &str = "work_checkouts: []\n";

fn home(settings: &str) -> Home {
    Home::new(&[("settings.yaml", settings)])
}

/// A `dotfiles` that notes its words and then runs `then`.
fn stand_in(h: &Home, then: &str) -> String {
    let bin = h.base.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let path = bin.join("dotfiles");
    let calls = h.base.join("calls");
    let script = format!(
        "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\n{then}\n",
        calls.display()
    );
    std::fs::write(&path, script).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    format!("{}:/usr/bin:/bin", bin.display())
}

fn start(h: &Home, path: &str) -> (i32, String, String) {
    h.run_with(NOW, &[("PATH", path)], &["day", "run", "--json"])
}

/// The calls so far, after waiting for at least `want` of them.
fn calls(h: &Home, want: usize) -> Vec<String> {
    let limit = Instant::now() + Duration::from_secs(if want == 0 { 1 } else { 20 });
    loop {
        let text = std::fs::read_to_string(h.base.join("calls")).unwrap_or_default();
        let rows: Vec<String> = text.lines().map(str::to_owned).collect();
        if (want > 0 && rows.len() >= want) || Instant::now() >= limit {
            return rows;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_work_session_starts_the_pass_once_and_does_not_wait_for_it() {
    let h = home(ON);
    let done = h.base.join("done");
    let path = stand_in(&h, &format!("sleep 30\n: > '{}'", done.display()));
    let (code, out, err) = start(&h, &path);
    assert_eq!(code, 0, "{out}{err}");
    assert_eq!(calls(&h, 1), ["maintenance work-session"]);
    assert!(!done.exists(), "day run waited for the pass");
}

#[test]
fn the_pass_is_off_until_the_setting_asks_for_it() {
    let h = home(OFF);
    let path = stand_in(&h, "");
    let (code, out, err) = start(&h, &path);
    assert_eq!(code, 0, "{out}{err}");
    assert!(calls(&h, 0).is_empty());
}

#[test]
fn a_company_machine_starts_no_pass() {
    let h = home(ON);
    h.write("machine.yaml", "role: corporate\n");
    let path = stand_in(&h, "");
    let (code, out, err) = start(&h, &path);
    assert_eq!(code, 0, "{out}{err}");
    assert!(calls(&h, 0).is_empty());
}

#[test]
fn a_missing_or_failed_command_leaves_the_session_as_it_is() {
    let h = home(OFF);
    let plain = start(&h, "/usr/bin:/bin");
    assert_eq!(plain.0, 0, "{}{}", plain.1, plain.2);

    h.write("settings.yaml", ON);
    assert_eq!(start(&h, "/usr/bin:/bin"), plain, "no command");

    let path = stand_in(&h, "echo SYNTHETIC-FAILURE >&2\nexit 1");
    assert_eq!(start(&h, &path), plain, "a failed pass");
    assert_eq!(calls(&h, 1).len(), 1);
    // One call for one start: careerbrew itself never tries again.
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(calls(&h, 1).len(), 1);
}

/// #1167, Success: the added start time is under 100 ms. The best of five
/// runs of each form, so a busy runner does not decide the answer.
#[test]
fn the_pass_adds_under_100_ms_to_a_start() {
    let best = |settings: &str| {
        let h = home(settings);
        let path = stand_in(&h, "sleep 5");
        (0..5)
            .map(|_| {
                let from = Instant::now();
                let (code, out, err) = start(&h, &path);
                assert_eq!(code, 0, "{out}{err}");
                from.elapsed()
            })
            .min()
            .unwrap()
    };
    let (without, with) = (best(OFF), best(ON));
    let added = with.saturating_sub(without);
    assert!(added < Duration::from_millis(100), "{added:?} added");
}
