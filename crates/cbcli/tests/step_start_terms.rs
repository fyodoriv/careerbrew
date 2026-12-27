//! `careerbrew start` and `day watch once` with an edited term list or the two
//! daily settings a start serves: the text equals Python's.
mod common;
#[allow(dead_code)]
#[path = "common/oracle.rs"]
mod oracle;
#[allow(dead_code)]
#[path = "common/refresh.rs"]
mod refresh;

use common::*;
use refresh::*;

type Files = &'static [(&'static str, &'static str)];

const NOW: &str = "2026-11-30T09:00:00";
const START: &[&str] = &["start", "--no-watch", "--no-web"];
const ONCE: &[&str] = &["day", "watch", "once"];
const PLAIN: (&str, &str) = (".plaintext", "");

/// Each term is in a text the run writes: the page title, the refresh count
/// and the line `day watch once` says.
const TITLE_TERM: Files = &[PLAIN, ("sensitive-terms.txt", "matters\n")];
const COUNT_TERM: Files = &[PLAIN, ("sensitive-terms.txt", "item\n")];
const CYCLE_TERM: Files = &[PLAIN, ("sensitive-terms.txt", "result\n")];

/// Two equal tasks, so only the saved project order ranks them.
const TASKS: (&str, &str) = (
    "work/tasks.yaml",
    "tasks:\n- id: t1\n  title: Ship the sample export\n  project: sample\n  status: open\n  estimate_h: 2\n  source: user\n- id: t2\n  title: Ship the parser cleanup\n  project: parsers\n  status: open\n  estimate_h: 2\n  source: user\n",
);
const ORDER: (&str, &str) = (
    "settings.yaml",
    "ladder: generic-swe\ntarget_level: senior\nbackup_targets: [~/Backups/careerbrew]\nproject_priority:\n- parsers=parsers\n- sample=sample\nnotify_min_priority: 3\n",
);

/// The pinned Python runs from another checkout than the built program.
fn used(id: &'static str, files: Files) -> Home {
    let mut h = home(
        Setup {
            id,
            cli: &[&["init"]],
            files,
        },
        false,
    );
    native_checkout(&mut h);
    h
}

#[test]
fn a_start_with_an_edited_term_list_writes_python_s_text() {
    strict(NOW);
    for (id, files) in [("terms-title", TITLE_TERM), ("terms-count", COUNT_TERM)] {
        let h = used(id, files);
        same(&h, START, false, id);
    }
}

#[test]
fn start_redacts_the_next_command_in_both_public_outputs() {
    strict(NOW);
    let h = used("terms-next", &[PLAIN, ("sensitive-terms.txt", "next\n")]);
    let result = run(
        &h,
        &["start", "--no-watch", "--no-web", "--no-refresh"],
        &Side::Native,
        false,
    );
    assert_eq!(result.code, Some(0));
    assert!(
        result.stdout.contains("careerbrew day [REDACTED]"),
        "{}",
        result.stdout
    );
    assert!(!result.stdout.contains("careerbrew day next"));
    let reports = h.data.join("out/reports");
    let summary: serde_json::Value =
        serde_json::from_slice(&std::fs::read(reports.join("latest.json")).unwrap()).unwrap();
    assert_eq!(summary["next"][0]["command"], "careerbrew day [REDACTED]");
    let page = reports.join(format!("{}.html", summary["id"].as_str().unwrap()));
    assert!(std::fs::read_to_string(page)
        .unwrap()
        .contains("careerbrew day next"));
}

#[test]
fn a_watch_cycle_with_an_edited_term_list_says_python_s_text() {
    strict(NOW);
    let h = used("terms-cycle", CYCLE_TERM);
    same(&h, ONCE, false, "terms-cycle");
}

#[test]
fn a_start_with_a_saved_project_order_ranks_as_python() {
    strict(NOW);
    let h = used("terms-order", &[PLAIN, TASKS, ORDER]);
    same(&h, START, false, "terms-order");
}

/// The file the install writes on a personal machine (#2488).
const MACHINE: (&str, &str) = ("machine.yaml", "role: personal\nlabel: synthetic\n");

#[test]
fn a_start_in_a_home_with_a_machine_file_equals_python() {
    strict(NOW);
    let h = used("machine-file-start", &[PLAIN, MACHINE]);
    same(&h, START, false, "machine-file-start");
}

#[test]
fn a_watch_cycle_in_a_home_with_a_machine_file_equals_python() {
    strict(NOW);
    let h = used("machine-file-cycle", &[PLAIN, MACHINE]);
    same(&h, ONCE, false, "machine-file-cycle");
}
