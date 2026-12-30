//! Intentional differences from Python (#3337) for the November 20 study
//! proposals accepted from the inbox or a notification. Keep the recordings.
use serde_json::{json, Value};

pub fn cap_study(case: &mut Value) {
    const PLAN: &str = "day/plan-2026-11-20.json";
    const LOG: &str = "day/log-2026-11-20.md";
    assert!(case["files"]["goals.yaml"]
        .as_str()
        .unwrap()
        .contains("minutes_per_day: 30"));
    let mut plan: Value = serde_json::from_str(case["files"][PLAN].as_str().unwrap()).unwrap();
    let blocks = plan["schedule"].as_array_mut().unwrap();
    let old_count = blocks.len();
    // November 20 starts at coding in both rotations. The three retained
    // study blocks already have the right times and durations.
    let omitted = match old_count {
        5 => 3..4,  // graphs: mistake review
        6 => 3..5,  // interview, with or without Outlook: cards and mistakes
        10 => 7..9, // interview after four prep gates: cards and mistakes
        _ => panic!("unexpected study plan: {blocks:?}"),
    };
    assert_eq!(
        blocks[omitted.start]["task"],
        if old_count == 5 {
            "goal:mistakes"
        } else {
            "goal:cards"
        }
    );
    let previous = blocks[omitted.start]["title"].as_str().unwrap().to_owned();
    blocks.drain(omitted);
    let count = blocks.len();
    let task = blocks.last_mut().unwrap();
    assert_eq!(task["task"], "t001");
    // After the prep gates, the hour-long task still needs the afternoon.
    // Otherwise it takes the first freed slot and becomes the weekly advice.
    if old_count != 10 {
        task["start"] = json!("2026-11-20T10:45+00:00");
        task["end"] = json!("2026-11-20T11:45+00:00");
        if case["files"].get(LOG).is_some() {
            let old = format!("This week: {previous}");
            let new = format!("This week: {}", task["title"].as_str().unwrap());
            case["answer"] = json!(case["answer"].as_str().unwrap().replace(&old, &new));
            case["files"][LOG] = json!(case["files"][LOG].as_str().unwrap().replace(&old, &new));
        }
    }
    case["files"][PLAN] = json!(serde_json::to_string_pretty(&plan).unwrap());
    for event in case["events"].as_array_mut().unwrap() {
        if event["event"] == "day.plan" {
            assert_eq!(event["tasks"], old_count);
            event["tasks"] = json!(count);
        }
    }
}
