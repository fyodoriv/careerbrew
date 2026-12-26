//! US-107 checks the unlearned PM draft on the story's synthetic Monday.
use careerbrew_day::pm_report;
use chrono::{Datelike, NaiveDate};
use serde_json::json;
use std::path::PathBuf;

fn main() {
    let root = PathBuf::from(std::env::var_os("CAREERBREW_HOME").expect("story home"));
    assert!(root.ends_with("data") && root.with_file_name(".data.careerbrew-test-owner").is_file());
    let day = json!({"day": "2026-11-02", "done": {}, "details": {}});
    let weekday = |d: NaiveDate| d.weekday().num_days_from_monday() < 5;
    let lines = pm_report::lines(&root, &day, &[], &weekday, false).expect("render PM draft");
    println!("{}", lines.join("\n"));
}
