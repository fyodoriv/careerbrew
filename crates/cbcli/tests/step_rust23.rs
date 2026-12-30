//! rust-23 native handlers: parity with the Python CLI in synthetic homes
//! for "day.watch" (status with and without saved watcher state).
mod common;
#[path = "common/oracle.rs"]
mod oracle;
use oracle::{assert_same, prepare_setup};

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
fn day_watch_reports_saved_state_and_results() {
    strict(NOW);
    let h = home(
        "rust23-watch-state",
        &[ZONE, PLAIN, ("day/watch.json", "{\"state\": \"off\"}")],
    );
    assert!(assert_same(
        &h,
        &["day", "watch", "status"],
        true,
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
    assert!(assert_same(
        &h,
        &["day", "watch", "status"],
        true,
        "day.watch results"
    ));
    let h = home(
        "rust23-watch-cursors",
        &[ZONE, PLAIN, ("day/cursors.json", "{}")],
    );
    assert!(assert_same(
        &h,
        &["day", "watch", "status"],
        true,
        "day.watch cursors"
    ));
}

#[test]
fn saved_cycle_and_counts_keep_result_order() {
    strict(NOW);
    let h = home(
        "cycle",
        &[
            ZONE,
            PLAIN,
            (
                "day/watch.json",
                r#"{"state":"paused","version":2,"pid":123,"reloads":2,"last_cycle":{"at":"2026-11-20T08:57:00","added":3,"cpu_ms":13,"rss_mb":11.5}}"#,
            ),
            (
                "day/2026-11-20.jsonl",
                "{\"kind\":\"pr\"}\n{\"kind\":\"mail\"}\n{\"kind\":\"pr\"}\n",
            ),
        ],
    );
    stopped_status(&h, "stored cycle");
}

/// Intentional difference (#3429). A saved pause with no lock owner now
/// reports a stop. Compare every other byte with the recorded answer.
fn stopped_status(h: &Home, label: &str) -> String {
    let args = ["day", "watch", "status"];
    let case = oracle::replay_case(h, &args, label);
    let mut direct = observe(h, &args, &Side::Native);
    let stdout = direct.stdout.clone();
    let reason = "No process holds the watcher lock. Run `careerbrew day watch on` to restart it. This also ends the pause.\n";
    assert!(stdout.contains(reason), "{stdout}");
    direct.stdout = stdout
        .replacen(": stopped  ", ": paused  ", 1)
        .replacen(reason, "", 1);
    oracle::compare(&case, &direct, true, label);
    stdout
}

const CYCLE: (&str, &str) = (
    "day/watch.json",
    r#"{"state":"paused","version":2,"pid":123,"reloads":2,"last_cycle":{"at":"2026-11-20T08:57:00","added":3,"cpu_ms":13,"rss_mb":11.5}}"#,
);
const RESULTS: (&str, &str) = (
    "day/2026-11-20.jsonl",
    "{\"kind\":\"pr\"}\n{\"kind\":\"mail\"}\n{\"kind\":\"pr\"}\n",
);

/// Each status line goes through `say`, including the restart advice.
#[test]
fn lines_are_redacted_as_say_does() {
    strict(NOW);
    let status = ["day", "watch", "status"];
    let h = home(
        "say-watch",
        &[
            ZONE,
            PLAIN,
            CYCLE,
            RESULTS,
            (
                "sensitive-terms.txt",
                "state\nrunning\ncycle\nmemory\ntoday\nreloads\n",
            ),
        ],
    );
    assert_eq!(
        stopped_status(&h, "say-watch"),
        concat!(
            "[REDACTED]: stopped  [REDACTED]: False  pid: 123  code [REDACTED]: 2\n",
            "No process holds the watcher lock. Run `careerbrew day watch on` to restart it. This also ends the pause.\n",
            "last [REDACTED]: 2026-11-20T08:57:00  added 3  cpu 13 ms  [REDACTED] 11.5 MB\n",
            "[REDACTED]: pr=2, mail=1\n",
        )
    );
    // A term that matches only across two lines redacts nothing: Python
    // redacts each text alone.
    let h = home(
        "say-watch-across",
        &[
            ZONE,
            PLAIN,
            CYCLE,
            RESULTS,
            ("sensitive-terms.txt", "mb today\nreloads 2 last\n"),
        ],
    );
    assert_eq!(
        stopped_status(&h, "say-watch across"),
        concat!(
            "state: stopped  running: False  pid: 123  code reloads: 2\n",
            "No process holds the watcher lock. Run `careerbrew day watch on` to restart it. This also ends the pause.\n",
            "last cycle: 2026-11-20T08:57:00  added 3  cpu 13 ms  memory 11.5 MB\n",
            "today: pr=2, mail=1\n",
        )
    );
    // A profile that is not a mapping stops Python's `say`.
    let h = home(
        "say-watch-odd",
        &[ZONE, PLAIN, ("profile.yaml", "- one\n- two\n")],
    );
    assert_same(&h, &status, false, "say-watch odd profile");
}

#[test]
fn day_watch_status_redacts_plugin_terms_in_the_summary() {
    strict(NOW);
    let h = prepare_setup(&Setup {
        id: "watch-plugin",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-acme"]],
        files: &[
            ZONE,
            PLAIN,
            ("day/2026-11-20.jsonl", "{\"kind\":\"PROJECTZEBRA\"}\n"),
        ],
    });
    let args = ["day", "watch", "status"];
    assert_same(&h, &args, true, "watcher reads plugin terms");
    assert!(observe(&h, &args, &Side::Native)
        .stdout
        .contains("[REDACTED]"));
}

/// The controls (#2345). `pause` writes the clock, so only its refusal is
/// compared here; `watch_loop.rs` holds its success.
const ON_STATE: (&str, &str) = (
    "day/watch.json",
    r#"{"state":"on","version":2,"pid":123,"reloads":2,"cpu_history":[]}"#,
);

#[test]
fn day_watch_controls_without_a_watcher() {
    strict(NOW);
    for (id, files) in [
        ("controls-fresh", &[ZONE, PLAIN] as &'static [_]),
        ("controls-on", &[ZONE, PLAIN, ON_STATE]),
        (
            "controls-old",
            &[ZONE, PLAIN, ("day/watch.json", "{\"state\": \"paused\"}")],
        ),
        (
            "controls-terms",
            &[ZONE, PLAIN, ON_STATE, ("sensitive-terms.txt", "watcher\n")],
        ),
    ] {
        let h = home(id, files);
        for action in ["off", "resume", "reload"] {
            let args = ["day", "watch", action];
            // Intentional difference from Python (#3212). Resume cannot
            // claim success or change the paused checkpoint after reboot.
            if action == "resume" && !oracle::recording() {
                let case = oracle::replay_case(&h, &args, &format!("{id} {action}"));
                assert_eq!(case["python"]["code"], 0);
                let got = observe(&h, &args, &Side::Native);
                assert_eq!(got.code, Some(1));
                assert!(
                    got.stdout.contains("careerbrew day watch on"),
                    "{}",
                    got.stdout
                );
                if id == "controls-old" {
                    assert_eq!(
                        std::fs::read_to_string(h.data.join("day/watch.json")).unwrap(),
                        r#"{"state": "paused"}"#
                    );
                }
                continue;
            }
            assert_same(&h, &args, true, &format!("{id} {action}"));
        }
        let args = ["day", "watch", "off", "--interval", "5"];
        assert_same(&h, &args, true, &format!("{id} off interval"));
    }
}

#[test]
fn a_folder_as_the_loop_file_refuses_every_control() {
    strict(NOW);
    let h = home(
        "controls-folder",
        &[ZONE, PLAIN, ON_STATE, ("day/watch.loop.lock/keep", "")],
    );
    for action in ["on", "off", "pause", "resume", "reload"] {
        let args = ["day", "watch", action];
        assert_same(&h, &args, true, &format!("folder {action}"));
    }
}
