//! Study blocks and prep gates are the owner's own prep: the day log never
//! plans them (#2088). Synthetic data only.

use careerbrew_day::log_build::{build, Placed, Sources};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};

fn placed(task: &str, title: &str) -> Placed {
    Placed {
        task: task.to_owned(),
        title: title.to_owned(),
    }
}

#[test]
fn a_study_block_or_prep_gate_never_reaches_the_log() {
    let planned = [
        placed("goal:cards", "Flashcards"),
        placed("gate:mock", "Mock interview"),
        placed("t001", "Write the queue design doc"),
    ];
    let day = build(&Sources {
        day: "2026-10-16".parse().unwrap(),
        tomorrow: "2026-10-19".parse().unwrap(),
        rows: &[],
        personal: &BTreeSet::new(),
        links: &BTreeMap::new(),
        events: &[],
        originals: &BTreeMap::new(),
        ranked: &[],
        held: &[],
        planned: &planned,
        tasks: &[],
        linked: &BTreeSet::new(),
        of: &Map::<String, Value>::new(),
        housekeeping: &[],
        questions: &[],
        advice: &[],
        terms: &[],
        zone: chrono_tz::UTC,
    })
    .unwrap();
    // This is the only test in this process. The report also resolves its store from the environment.
    let home = tempfile::tempdir().unwrap();
    let root = home.path().join("data");
    std::fs::create_dir(&root).unwrap();
    std::env::set_var("HOME", home.path());
    std::env::set_var("CAREERBREW_HOME", &root);
    std::env::set_var("CAREERBREW_ENCRYPT", "off");
    std::env::set_var("CAREERBREW_EVENTS", "off");
    let pm = careerbrew_day::pm_report::lines(&root, &day, &[], &|_| true, false)
        .unwrap()
        .join("\n");
    assert!(
        !pm.contains("Flashcards") && !pm.contains("Mock interview"),
        "{pm}"
    );
    let text = day.to_string();
    assert!(text.contains("Write the queue design doc"), "{text}");
    for hidden in ["Flashcards", "goal:", "Mock interview", "gate:"] {
        assert!(!text.contains(hidden), "{hidden}: {text}");
    }
}
