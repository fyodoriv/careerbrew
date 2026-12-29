//! Normal daily inputs that once started Python (#2902): each one is compared
//! with Python's recorded answer. All homes are synthetic.
mod common;
#[allow(dead_code)]
#[path = "common/oracle.rs"]
mod oracle;

use common::*;
use oracle::{assert_same, prepare_setup};
use std::os::unix::fs::symlink;

const NOW: &str = "2026-11-20T09:00:00+00:00";
const PLAIN: (&str, &str) = (".plaintext", "");
const ZONE: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\n");
const PAGES_OFF: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n");
const PROJECTS: (&str, &str) = (
    "work/projects.yaml",
    "projects:\n  garden:\n    sources: [{kind: chat, ref: '#garden'}]\n",
);

fn home(
    id: &'static str,
    cli: &'static [&'static [&'static str]],
    files: &'static [(&'static str, &'static str)],
) -> Home {
    strict(NOW);
    prepare_setup(&Setup { id, cli, files })
}

#[test]
fn work_collect_runs_in_a_new_home_with_no_key() {
    let h = home("daily-collect-no-key", &[], &[PAGES_OFF]);
    assert!(!std::path::Path::new(&h.key).exists(), "the home has a key");
    assert_same(&h, &["work", "collect"], true, "work.collect no key");
    // An empty upsert used to ask for a write key even with nothing to save.
    assert!(
        !std::path::Path::new(&h.key).exists(),
        "empty collect created a key"
    );
}

#[test]
fn team_feed_answers_before_the_first_event() {
    for (id, files) in [
        ("daily-feed-project", &[ZONE, PLAIN, PROJECTS][..]),
        ("daily-feed-new", &[ZONE, PLAIN][..]),
    ] {
        let h = home(id, &[], files);
        assert_same(&h, &["work", "team", "feed"], true, "work.team.feed");
    }
}

#[test]
fn split_plugin_evidence_reads_a_linked_work_folder() {
    let h = home(
        "daily-split-linked",
        &[],
        &[
            PLAIN,
            (
                "kept-work/sources.yaml",
                "sources:\n- kind: gh\n  repo: example/synthetic\n",
            ),
        ],
    );
    symlink("kept-work", h._dir.path().join("snap/data/work")).unwrap();
    let args = ["machine", "split-plugin-evidence", "--dry-run"];
    assert_same(&h, &args, true, "machine.split-plugin-evidence linked");
}

#[test]
fn day_start_stops_on_a_copy_of_a_handoff_file() {
    let h = home(
        "daily-handoff-copy",
        &[],
        &[ZONE, PLAIN, ("day/handoff-2026-11-19 2.json", "{}\n")],
    );
    let got = observe(&h, &["day", "start"], &Side::Native);
    assert_eq!(got.code, Some(2), "{}", got.stdout);
    let names: Vec<_> = std::fs::read_dir(h.data.join("day"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(names, ["handoff-2026-11-19 2.json"]);
}

const COPY: (&str, &str) = ("day/handoff-2026-11-19 2.json", "{}\n");

/// Python never opens a copy of a handoff file in these commands.
fn same_beside_a_handoff_copy(id: &'static str, args: &[&str]) {
    let h = home(id, &[], &[ZONE, PLAIN, COPY]);
    assert_same(&h, args, true, id);
}

#[test]
fn work_focus_skips_a_handoff_copy() {
    same_beside_a_handoff_copy("daily-copy-focus", &["work", "focus"]);
}

#[test]
fn day_next_skips_a_handoff_copy() {
    same_beside_a_handoff_copy("daily-copy-next", &["day", "next"]);
}

#[test]
fn day_log_skips_a_handoff_copy() {
    let mut h = home("daily-copy-log", &[], &[ZONE, PLAIN, COPY]);
    // `day log` refuses unless the binary reads the checkout it was built in.
    native_checkout(&mut h);
    assert_same(&h, &["day", "log"], true, "daily-copy-log");
}

#[test]
fn day_send_skips_a_handoff_copy() {
    same_beside_a_handoff_copy("daily-copy-send", &["day", "send"]);
}

#[test]
fn watch_once_skips_a_handoff_copy() {
    same_beside_a_handoff_copy("daily-copy-watch", &["watch", "--once"]);
}

#[test]
fn handoff_show_and_start_stop_on_a_handoff_copy() {
    let h = home("daily-copy-stop", &[], &[ZONE, PLAIN, COPY]);
    for args in [&["day", "handoff", "show"][..], &["start"][..]] {
        let got = observe(&h, args, &Side::Native);
        assert_eq!(got.code, Some(2), "{args:?}: {}", got.stdout);
        assert!(
            got.stdout.contains("copy of a handoff file"),
            "{}",
            got.stdout
        );
    }
}

/// The native rows of `machine ready`. Not compared with a recorded answer:
/// Python adds a row about the native build, which a test binary never has.
fn native_rows(h: &mut Home) -> String {
    synthetic_index(h);
    with_env(h, "PYTHONUTF8", "1");
    let got = observe(h, &["machine", "ready"], &Side::Native);
    assert_eq!(got.code, Some(1), "{}", got.stdout);
    got.stdout
}

/// A company ladder whose level names hold an accent and an apostrophe.
#[test]
fn machine_ready_quotes_any_level_name_like_python() {
    let mut h = home(
        "daily-ready-levels",
        &[&["plugin", "new", "Zyxquo", "--no-prompt"]],
        &[
            PLAIN,
            (
                "settings.yaml",
                "timezone: Etc/UTC\nrun_pages: false\ntarget_level: principal\n",
            ),
        ],
    );
    let ladder = h
        ._dir
        .path()
        .join("snap/data/plugins/zyxquo/ladders/zyxquo-eng.yaml");
    assert!(ladder.is_file(), "no plugin ladder");
    std::fs::write(
        ladder,
        "id: zyxquo-eng\nname: Synthetic ladder\nwindow_months: 12\nlevels: [mid, \"sénior\", \"lead d'équipe\"]\ncompetencies:\n  - id: delivery\n    name: Delivery\n    weight: 1\n    signals: {tags: [delivery]}\n    expect: {mid: 1, \"sénior\": 1, \"lead d'équipe\": 1}\n    how_to_close: Ship.\n",
    )
    .unwrap();
    let rows = native_rows(&mut h);
    assert!(rows.contains("'sénior', \"lead d'équipe\""), "{rows}");
}

#[test]
fn machine_ready_takes_a_number_name_and_an_accented_level() {
    let mut h = home(
        "daily-ready-profile",
        &[],
        &[
            PLAIN,
            (
                "settings.yaml",
                "timezone: Etc/UTC\nrun_pages: false\ntarget_level: sénior\n",
            ),
            ("profile.yaml", "name: 42\nemployer: Synthetic Co\n"),
        ],
    );
    let rows = native_rows(&mut h);
    let name_row = "ok    profile.yaml has your real name and company";
    assert!(rows.contains(name_row), "{rows}");
    let level_row = "FAIL  target_level 'sénior' is a level of the active ladder";
    assert!(rows.contains(level_row), "{rows}");
}

#[test]
fn ops_coverage_names_a_missing_checkout_like_python() {
    let h = home("daily-coverage", &[], &[ZONE, PLAIN]);
    for dir in ["/nonexistent-synthetic", "/nonexistent-synthétique"] {
        let args = ["ops", "coverage", "--checkout", dir];
        assert_same(&h, &args, true, "ops.coverage missing");
    }
}

#[test]
fn machine_show_refuses_json_like_python() {
    let h = home("daily-show-json", &[], &[ZONE, PLAIN]);
    assert_same(
        &h,
        &["machine", "show", "--json"],
        true,
        "machine.show json",
    );
}

#[test]
fn question_add_keeps_a_non_english_recheck() {
    let h = home("daily-question", &[], &[ZONE, PLAIN]);
    let args = [
        "day",
        "question",
        "add",
        "/careerbrew",
        "synthetic question",
        "--recheck",
        // An absolute path: the replay has no tools on PATH.
        "/bin/test -n café",
    ];
    assert_same(&h, &args, true, "day.question.add");
}
