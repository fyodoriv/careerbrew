//! rust-23 native handlers: parity with the Python CLI in synthetic homes
//! for "day.watch" (the status action on a folder with no watcher state).
mod common;

use common::*;

const NOW: &str = "2026-11-20T09:00:00";
const ZONE: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\n");
/// The marker that keeps a data folder plaintext (`Store::encryption_enabled`).
const PLAIN: (&str, &str) = (".plaintext", "");

fn home(id: &'static str, files: &'static [(&'static str, &'static str)]) -> Home {
    prepare_setup(&Setup {
        id,
        cli: &[],
        files,
    })
}

#[test]
fn day_watch_status_on_a_fresh_folder() {
    strict(NOW);
    let h = home("rust23-watch-fresh", &[ZONE, PLAIN]);
    assert_same(&h, &["day", "watch", "status"], true, "day.watch fresh");
    assert_same(
        &h,
        &["day", "watch", "status", "--interval", "5"],
        true,
        "day.watch interval",
    );
}

#[test]
fn day_watch_status_with_an_old_lock_file() {
    strict(NOW);
    let h = home(
        "rust23-watch-lock",
        &[ZONE, PLAIN, ("day/watch.lock", ""), ("day/plan.txt", "x")],
    );
    assert_same(&h, &["day", "watch", "status"], true, "day.watch old lock");
}

#[test]
fn day_watch_refuses_saved_state_and_results() {
    strict(NOW);
    let h = home(
        "rust23-watch-state",
        &[ZONE, PLAIN, ("day/watch.json", "{\"state\": \"off\"}")],
    );
    assert!(!assert_same(
        &h,
        &["day", "watch", "status"],
        false,
        "day.watch state"
    ));
    let h = home(
        "rust23-watch-results",
        &[
            ZONE,
            PLAIN,
            (
                "day/2026-11-20.jsonl",
                "{\"kind\": \"pr\", \"title\": \"t\"}\n",
            ),
        ],
    );
    assert!(!assert_same(
        &h,
        &["day", "watch", "status"],
        false,
        "day.watch results"
    ));
    let h = home(
        "rust23-watch-cursors",
        &[ZONE, PLAIN, ("day/cursors.json", "{}")],
    );
    assert!(!assert_same(
        &h,
        &["day", "watch", "status"],
        false,
        "day.watch cursors"
    ));
}
