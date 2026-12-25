//! The `rust-32` native handler (`work check`, US-138). The checks live only
//! in Rust, so these cases check the native output, not a Python twin.
//! Route keys: "work.check.add", "work.check.done", "work.check.list".
mod common;
use common::{observe, prepare_setup, strict, Home, Observed, Setup, Side};

const NOW: &str = "2026-11-20T09:00:00";
const CHECKS: (&str, &str) = (
    "work/checks.yaml",
    "checks:\n- name: metrics read\n  every: 1w\n  runs:\n  - {at: '2026-11-01', result: CANARY-RESULT}\n",
);

fn home(id: &'static str, files: &'static [(&'static str, &'static str)]) -> Home {
    strict(NOW);
    prepare_setup(&Setup {
        id,
        cli: &[],
        files,
    })
}

fn native(home: &Home, args: &[&str], code: i32) -> Observed {
    let got = observe(home, args, &Side::Native);
    assert_eq!(got.code, Some(code), "{args:?}: {}", got.stdout);
    got
}

#[test]
fn add_writes_the_check_and_a_bad_interval_writes_nothing() {
    let home = home("check-add", &[]);
    let added = native(
        &home,
        &["work", "check", "add", "metrics read", "--every", "1w"],
        0,
    );
    assert!(added.stdout.contains("added the check metrics read"));
    assert!(added
        .files
        .iter()
        .any(|f| f.starts_with("work/checks.yaml")));
    let refused = native(
        &home,
        &["work", "check", "add", "metrics read", "--every", "soon"],
        2,
    );
    assert!(!refused
        .files
        .iter()
        .any(|f| f.starts_with("work/checks.yaml")));
}

#[test]
fn done_records_a_run_and_refuses_an_unknown_name() {
    let home = home("check-done", &[CHECKS]);
    let done = native(
        &home,
        &[
            "work",
            "check",
            "done",
            "metrics read",
            "--at",
            "2026-11-20",
        ],
        0,
    );
    assert!(
        done.stdout.contains("next due 2026-11-27"),
        "{}",
        done.stdout
    );
    native(&home, &["work", "check", "done", "no such check"], 2);
}

#[test]
fn an_agent_list_names_the_overdue_check_without_its_result() {
    let home = home("check-list", &[CHECKS]);
    let list = native(&home, &["work", "check", "list", "--json"], 0);
    assert!(list.stdout.contains("\"overdue\""), "{}", list.stdout);
    assert!(!list.stdout.contains("CANARY"), "{}", list.stdout);
}
