//! Native command contract for "work.measure" (US-3159).
mod common;

use careerbrew_cli::steps::{
    work_measure::guards,
    work_measure_chats::{current, freeze},
};
use common::{observe, prepare_setup, strict, Setup, Side};
use serde_json::{json, Value};

#[test]
fn runner_guard_is_red_above_twenty_five_percent() {
    for (minutes, red) in [(125, 0), (126, 1)] {
        let mut report = json!({"runner_minutes_per_merge":minutes});
        guards(&mut report, &json!({"runner_minutes_per_merge":100}));
        assert_eq!(
            report["runner_minutes_over_start_percent"].as_f64(),
            Some(f64::from(minutes - 100))
        );
        assert_eq!(report["runner_guard_red"], red);
    }
}

#[test]
fn lower_cost_fails_when_change_size_drops_twenty_one_percent() {
    let saved = json!({"cost_per_merge":10,"lines_per_merge":100});
    for (lines, red) in [(79, 1), (80, 0)] {
        let mut report = json!({"cost_per_merge":9,"lines_per_merge":lines});
        guards(&mut report, &saved);
        assert_eq!(report["cost_guard_red"], red);
    }
}

const FIRST: &str = "2026-01-05";
const LAST: &str = "2026-01-06";

fn quote(cost: u64, context: u64, ordinal: u64, timestamp: &str) -> Value {
    json!({"cost":{"microdollars":cost},"has_cost":true,
            "cache_creation_input_tokens":0,"cache_read_input_tokens":1000,
            "input_tokens":context - 1000,"message_ordinal":ordinal,"timestamp":timestamp})
}

fn batch() -> Value {
    json!({"results":[{"requested_id":"fixture","exit_code":0,"usage":{
        "has_cost":true, "cost_source":"computed", "breakdown_count":3,
        "breakdown":[
            quote(30, 150_000, 1, "2026-01-05T01:00:00Z"),
            quote(10, 150_001, 2, "2026-01-06T01:00:00Z"),
            quote(400, 200_000, 3, "2026-01-07T01:00:00Z")
        ]
    }}]})
}

#[test]
fn chats_present_in_only_one_window_do_not_change_the_share() {
    let first = FIRST.parse().unwrap();
    let last: chrono::NaiveDate = LAST.parse().unwrap();
    let read = |args: &[&str]| {
        Some(if args[1] == "list" {
            assert!(args
                .windows(2)
                .any(|pair| pair == ["--min-messages", "150"]));
            assert!(!args.contains(&"--include-children"));
            let extra = if args[5] == FIRST {
                "only-start"
            } else {
                "only-current"
            };
            json!({"sessions":[{"id":"fixture", "message_count":150},
                    {"id":extra,"message_count":151}]})
        } else {
            assert!(args.ends_with(&["--", "fixture"]));
            batch()
        })
    };
    let next = last.succ_opt().unwrap();
    let (start, cohort) = freeze((first, last), (next, next), read).unwrap();
    assert_eq!(start, 25.0);
    assert_eq!(current((next, next), &cohort, read), Some(100.0));
    assert_eq!(
        current((next, next), &cohort, |_| Some(json!({"sessions":[]}))),
        None
    );
}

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
    let save = |attempt: usize| {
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
        assert!(
            output.status.success(),
            "baseline save {attempt} returned {}",
            output.status
        );
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap()
    };
    std::fs::write(source.path().join("delivered-changes.json"), "{").unwrap();
    let initial = save(1);
    assert_eq!(initial["baseline_saved"], 1);
    assert_eq!(initial["baseline"]["metrics"]["study_days"], "no data");
    assert_eq!(initial["baseline"]["metrics"]["lines_per_merge"], "no data");
    let path = source.path().join("metrics-last-sent.jsonl");
    for (attempt, minutes) in [(2, 100), (3, 300)] {
        let event = serde_json::json!({"timestamp":"2026-12-27T08:00:00Z","properties":{
            "name":"ci_runner_min_per_merge_7d","value":minutes,"readable":true}});
        std::fs::write(&path, event.to_string()).unwrap();
        let next = save(attempt);
        assert_eq!(
            next["baseline"]["metrics"]["runner_minutes_per_merge"].as_f64(),
            Some(100.0)
        );
        assert_eq!(
            next["baseline_open"].as_u64().unwrap() + 1,
            initial["baseline_open"].as_u64().unwrap()
        );
    }
}

#[test]
fn chat_text_stays_private_and_partial_input_is_not_zero() {
    strict("2026-12-30T12:00:00");
    let home = prepare_setup(&Setup {
        id: "work-measure-chat",
        cli: &[],
        files: &[],
    });
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("projects/zebrafinch");
    std::fs::create_dir_all(&project).unwrap();
    let chat = project.join("main.jsonl");
    let complete = concat!(
        r#"{"type":"user","timestamp":"2026-12-29T14:00:00Z","message":{"role":"user","content":"<command-name>/work</command-name>"}}"#,
        "\n",
        r#"{"type":"assistant","timestamp":"2026-12-29T14:00:00Z","message":{"id":"a1","content":[{"type":"text","text":"zebrafinch"}],"usage":{"input_tokens":12,"cache_read_input_tokens":7,"output_tokens":1}}}"#,
        "\n"
    );
    let read = || {
        let output = common::native_command(&home, &["work", "measure", "--json"])
            .env("CLAUDE_CONFIG_DIR", dir.path())
            .output()
            .unwrap();
        assert!(output.status.success());
        for bytes in [&output.stdout, &output.stderr] {
            assert!(!String::from_utf8_lossy(bytes).contains("zebrafinch"));
        }
        serde_json::from_slice::<Value>(&output.stdout).unwrap()["start_tokens"].clone()
    };
    assert_eq!(read(), "no data");
    std::fs::write(&chat, complete).unwrap();
    assert_eq!(read(), 19);
    std::fs::write(chat, format!("{complete}{{\"type\":\"assistant\",")).unwrap();
    assert_eq!(read(), "no data");
}
