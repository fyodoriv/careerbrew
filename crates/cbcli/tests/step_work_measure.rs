//! Native command contract for "work.measure" (US-3159).
mod common;

use common::{observe, prepare_setup, strict, Setup, Side};

#[test]
fn missing_measurements_are_reported_as_no_data() {
    strict("2026-01-10T12:00:00");
    let home = prepare_setup(&Setup {
        id: "work-measure-empty",
        cli: &[],
        files: &[],
    });
    let got = observe(
        &home,
        &["work", "measure", "--step", "0", "--json"],
        &Side::Native,
    );
    assert_eq!(got.code, Some(0), "{}", got.stderr);
    let report: serde_json::Value = serde_json::from_str(&got.stdout).unwrap();
    for field in [
        "baseline_saved",
        "inside_percent",
        "long_chat_percent",
        "lines_per_merge",
        "runner_minutes_over_start_percent",
    ] {
        assert_eq!(report[field], "no data", "{field}");
    }
}
