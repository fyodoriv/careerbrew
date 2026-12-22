//! Parity cases for the `rust-30` native handler (`work growth`, US-133):
//! the same home gives the same output, events and data in Rust and Python.
mod common;
use common::{assert_same, prepare_setup, strict, Setup};

const NOW: &str = "2026-11-20T09:00:00";
const CORPORATE: (&str, &str) = ("machine.yaml", "role: corporate\n");
const GOAL: (&str, &str) = (
    "goals.yaml",
    "queue:\n- id: g1\n  kind: grow\n  title: Grow into AI engineering\n  topics: [ai engineering]\n  minutes_per_day: 30\n  set_at: '2026-10-01T09:00:00+00:00'\n",
);

#[test]
fn work_growth_without_a_goal_matches_python() {
    strict(NOW);
    // Route key: "work.growth".
    let home = prepare_setup(&Setup {
        id: "growth-none",
        cli: &[],
        files: &[CORPORATE],
    });
    assert_same(&home, &["work", "growth"], true, "work.growth text");
    assert_same(
        &home,
        &["work", "growth", "--json"],
        true,
        "work.growth json",
    );
}

#[test]
fn work_growth_with_a_goal_matches_python() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "growth-goal",
        cli: &[],
        files: &[CORPORATE, GOAL],
    });
    assert_same(&home, &["work", "growth"], true, "work.growth goal text");
    assert_same(
        &home,
        &["work", "growth", "--json"],
        true,
        "work.growth goal json",
    );
}
