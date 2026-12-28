//! Part C of the unit test map (#2088): the deadline bounds of the saved
//! review cycle (`test_394_cycle_boundaries.py`). Synthetic data, no Python.

#[path = "port_home/deadline.rs"]
mod deadline;
mod port_home;

use careerbrew_workday::questions::{check_one, RecheckProvider};
use port_home::Home;
use serde_json::{json, Value};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Keeps the deadline that `check_one` hands on.
struct Provider(Mutex<Vec<Option<f64>>>);

impl RecheckProvider for Provider {
    fn signin(&self, _: &Path, _: &str) -> careerbrew_projects::Result<(bool, String)> {
        unreachable!("a review question asks for no sign-in")
    }
    fn may_run(&self, _: &Path, _: &str) -> careerbrew_projects::Result<bool> {
        Ok(true)
    }
    fn review_pr(
        &self,
        _: &Path,
        _: &str,
        deadline: Option<f64>,
    ) -> careerbrew_projects::Result<(String, String)> {
        self.0.lock().unwrap().push(deadline);
        Ok(("open".into(), "synthetic".into()))
    }
}

#[test]
fn a_review_recheck_receives_the_shared_deadline() {
    let provider = Provider(Mutex::new(Vec::new()));
    let row = json!({"recheck": "careerbrew:review-pr https://github.com/example/repo/pull/1",
        "source": "settings"});

    let got = check_one(Path::new("/nonexistent"), &row, &provider, Some(123.5)).unwrap();

    assert_eq!(got, ("open".to_owned(), "synthetic".to_owned()));
    assert_eq!(*provider.0.lock().unwrap(), [Some(123.5)]);
}

fn alive(pid: &str) -> bool {
    let out = Command::new("/bin/ps")
        .args(["-o", "stat=", "-p", pid])
        .output()
        .unwrap();
    let state = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    !state.is_empty() && !state.starts_with('Z')
}

/// Kills the descendant if a failed check left it running.
struct Descendant(PathBuf);

impl Drop for Descendant {
    fn drop(&mut self) {
        let pid = fs::read_to_string(&self.0).unwrap_or_default();
        if !pid.trim().is_empty() && alive(pid.trim()) {
            let _ = Command::new("/bin/kill").arg(pid.trim()).status();
        }
    }
}

/// The step's 1-minute budget ends a listing that does not answer, with all
/// that it started. The listing also gets the group owner mark, which keeps
/// the Rust adapter's `gh` in the same group (`review_github_inventory.rs`).
#[test]
fn a_timed_out_inventory_owns_its_descendants() {
    deadline::in_child(&["day", "loop", "pass", "--json"], |limit| {
        assert_eq!(limit, Duration::from_secs(60));
        limit / 30
    });
    let dir = tempfile::tempdir().unwrap();
    let at = dir.path().display();
    let script = dir.path().join("inventory.sh");
    let body = format!(
        "#!/bin/sh\necho \"$CAREERBREW_REVIEW_GROUP_OWNER\" > '{at}/owner'\n\
         ( i=0; while [ ! -e '{at}/release' ] && [ $i -lt 1500 ]; do sleep 0.1; i=$((i+1)); done\n\
         [ -e '{at}/release' ] && : > '{at}/marker' ) </dev/null >/dev/null 2>&1 &\n\
         echo $! > '{at}/ready'\nexec /bin/sleep 90\n"
    );
    fs::write(&script, body).unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    let settings = format!(
        "timezone: Etc/UTC\nnotify_events: false\nwork_steps:\n- step: /owner-review\n  review_ask_cycle: {}\n  timeout: 1\n",
        script.display()
    );
    let home = Home::new(&[("settings.yaml", &settings)]);
    let ready = dir.path().join("ready");
    let _descendant = Descendant(ready.clone());

    let started = Instant::now();
    let (_, out, err) = deadline::run(&home, "2026-11-04T15:00:00+00:00", &[]);
    let took = started.elapsed();

    let pid = fs::read_to_string(&ready).expect("the descendant started");
    assert!(
        took < Duration::from_secs(80) / 10,
        "a 60 s budget took {took:?}"
    );
    let result: Value = serde_json::from_str(&out).unwrap_or_else(|_| panic!("{out}{err}"));
    assert_eq!(result["steps"][0]["result"], "failed", "{out}");
    assert_eq!(fs::read_to_string(dir.path().join("owner")).unwrap(), "1\n");
    assert!(!dir.path().join("marker").exists());
    fs::write(dir.path().join("release"), "").unwrap();
    let until = Instant::now() + Duration::from_secs(2);
    while alive(pid.trim()) {
        assert!(Instant::now() < until, "the descendant survived");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!dir.path().join("marker").exists());
}
