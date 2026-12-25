//! The two guards on a check's history (US-138): the trim to the last runs, and
//! the lock between sessions that write at once. One test: `CAREERBREW_HOME`
//! is process-wide.
use careerbrew_projects::{checks, read_yaml};
use chrono::NaiveDate;
use serde_json::{json, Value};
use std::path::Path;
use std::sync::Barrier;

fn day(number: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 11, number).unwrap()
}

fn runs(home: &Path, name: &str) -> Vec<Value> {
    let data = read_yaml(home, checks::FILE, json!({})).unwrap();
    let record = data["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|record| record["name"] == name)
        .unwrap();
    record["runs"].as_array().unwrap().clone()
}

#[test]
fn a_check_keeps_its_last_runs_and_every_writer_at_once() {
    let home = std::env::temp_dir().join(format!("careerbrew-checks-{}", std::process::id()));
    std::fs::create_dir_all(home.join("work")).unwrap();
    std::env::set_var("CAREERBREW_HOME", &home);
    std::fs::write(home.join(".plaintext"), "").unwrap();
    for name in ["trimmed", "shared"] {
        let given = checks::Definition {
            name,
            every: "1w",
            ..Default::default()
        };
        checks::add(&home, &given).unwrap();
    }
    let done = |name: &str, at: u32, result: &str| {
        checks::done(&home, name, day(at), result, &[], day(30))
    };

    for at in 2..=26 {
        done("trimmed", at, "ran").unwrap();
    }
    let kept = runs(&home, "trimmed");
    assert_eq!(kept.len(), checks::KEEP_RUNS);
    assert_eq!(kept[0]["at"], "2026-11-07");
    assert_eq!(kept[checks::KEEP_RUNS - 1]["at"], "2026-11-26");
    // A run that the trim would drop at once is refused, not called recorded.
    let error = done("trimmed", 1, "too old").unwrap_err();
    assert!(error.message.contains("not recorded"), "{}", error.message);
    assert_eq!(runs(&home, "trimmed"), kept);

    let start = Barrier::new(checks::KEEP_RUNS);
    std::thread::scope(|scope| {
        for writer in 0..checks::KEEP_RUNS {
            let (start, done) = (&start, &done);
            scope.spawn(move || {
                start.wait();
                done("shared", 26, &writer.to_string()).unwrap();
            });
        }
    });
    let mut written: Vec<usize> = runs(&home, "shared")
        .iter()
        .map(|run| run["result"].as_str().unwrap().parse().unwrap())
        .collect();
    written.sort_unstable();
    assert_eq!(written, (0..checks::KEEP_RUNS).collect::<Vec<_>>());
    std::fs::remove_dir_all(&home).unwrap();
}
