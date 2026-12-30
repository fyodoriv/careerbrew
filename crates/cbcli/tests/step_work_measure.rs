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
    assert_eq!(got.code, Some(0), "{got:?}");
    let report: serde_json::Value = serde_json::from_str(&got.stdout).unwrap();
    for field in [
        "inside_percent",
        "long_chat_percent",
        "lines_per_merge",
        "runner_minutes_over_start_percent",
    ] {
        assert_eq!(report[field], "no data", "{field}");
    }
    assert_eq!(report["baseline_saved"], 0);
}

#[test]
fn partial_baseline_fills_a_gap_once_without_the_plan_export() {
    strict("2026-12-30T12:00:00");
    let home = prepare_setup(&Setup {
        id: "work-measure-retry",
        cli: &[],
        files: &[],
    });
    let source = tempfile::tempdir().unwrap();
    let save = || {
        let output = common::native_command(
            &home,
            &[
                "work",
                "measure",
                "--save-baseline",
                source.path().to_str().unwrap(),
                "--json",
            ],
        )
        .output()
        .unwrap();
        assert!(output.status.success());
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap()
    };
    std::fs::write(source.path().join("delivered-changes.json"), "{").unwrap();
    let initial = save();
    assert_eq!(initial["baseline_saved"], 1);
    assert_eq!(initial["baseline"]["metrics"]["lines_per_merge"], "no data");
    let path = source.path().join("metrics-last-sent.jsonl");
    for minutes in [100, 300] {
        let event = serde_json::json!({"timestamp":"2026-12-27T08:00:00Z","properties":{
            "name":"ci_runner_min_per_merge_7d","value":minutes,"readable":true}});
        std::fs::write(&path, event.to_string()).unwrap();
        let next = save();
        assert_eq!(
            next["baseline"]["metrics"]["runner_minutes_per_merge"].as_f64(),
            Some(100.0)
        );
        assert_eq!(
            next["baseline_open"].as_u64().unwrap() + 1,
            initial["baseline_open"]
        );
    }
}
