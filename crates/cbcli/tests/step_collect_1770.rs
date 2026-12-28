//! #1770: the leftovers of native `work collect`.
mod common;

use common::*;

const ZONE: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\n");
const PLAIN: (&str, &str) = (".plaintext", "");

/// The run-page list is read, written and pruned under one lock. Without it,
/// two collects at the same moment keep 21 pages.
#[test]
fn work_collect_waits_for_the_run_page_lock() {
    strict("2026-11-20T09:00:00");
    let h = prepare_setup(&Setup {
        id: "collect-1770-lock",
        cli: &[],
        files: &[ZONE, PLAIN],
    });
    let reports = h.data.join("out/reports");
    let held = careerbrew_vault::lock::acquire_parent(&reports.join("latest.json")).unwrap();
    let mut command = std::process::Command::new(BIN);
    command.args(["work", "collect"]);
    base(&mut command, &h);
    let mut child = command
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    #[cfg(target_os = "linux")]
    assert!(waiting_on_lock(&child, &reports), "no wait for the lock");
    #[cfg(not(target_os = "linux"))]
    std::thread::sleep(std::time::Duration::from_secs(2));
    assert!(child.try_wait().unwrap().is_none(), "ended under the lock");
    assert!(
        !reports.join("latest.json").exists(),
        "wrote under the lock"
    );
    drop(held);
    assert!(child.wait().unwrap().success());
    assert!(reports.join("latest.json").exists());
}

/// A source that stops the run after a GitHub source does not ask GitHub
/// again: no second collector runs.
#[test]
fn work_collect_asks_github_once_when_a_later_source_stops_the_run() {
    strict("2026-11-20T09:00:00");
    let mut h = prepare_setup(&Setup {
        id: "collect-1770-once",
        cli: &[],
        files: &[
            ZONE,
            PLAIN,
            (
                "work/sources.yaml",
                "sources:\n- kind: gh\n- kind: git\n  path: ~/synth-repo\n",
            ),
        ],
    });
    std::fs::create_dir_all(h.home.join("synth-repo")).unwrap();
    let calls = h._dir.path().join("gh-calls");
    let gh = format!("echo call >> '{}'\nprintf '[]'", calls.display());
    // A commit log that is not UTF-8 stops a standalone collect.
    let git = "case \"$*\" in *rev-parse*) echo 2222222222222222222222222222222222222222 ;; *) printf '\\377' ;; esac";
    fake_tools(&mut h, &[("gh", &gh), ("git", git)]);
    let got = observe_current(&h, &["work", "collect"], &Side::Native);
    // Exit 64 would hand over to Python, which asks GitHub again.
    assert_eq!(got.code, Some(2), "{got:?}");
    assert_eq!(std::fs::read_to_string(&calls).unwrap(), "call\n");
}
