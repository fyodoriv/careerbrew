//! Intentional Python difference #3364, shared by both rust-14 comparisons.
use serde_json::{json, Value};

/// Check the preserved plan and repair before restoring only the fields
/// Python overwrote. All other bytes still go through the recorded digest.
pub(crate) fn recorded(stdout: &str) -> Result<String, String> {
    let report: Value = serde_json::from_str(stdout).map_err(|_| "invalid rust-14 report")?;
    let goal = report["cases"]
        .as_array()
        .and_then(|cases| cases.iter().find(|case| case["id"] == "notify-suggestions"))
        .and_then(|case| case.pointer("/result/kinds/goal-existing"))
        .ok_or("missing goal with an unreadable calendar")?;
    let plan = &goal["plan"];
    if goal["accepted"]["next"] != "Goal accepted. Today's plan is unchanged because free time is unknown. Calendar ics could not be read. Run `careerbrew data edit day/calendars.yaml` in your terminal."
        || plan["free_minutes"] != json!({"int":"480"})
        || plan["focus_minutes"] != json!({"int":"384"})
        || plan["unplaced"] != json!([])
        || plan["schedule"] != json!([{
            "carry_over":true, "end":"2026-10-25T08:30+00:00", "goal":false,
            "reason":"stale work", "start":"2026-10-25T08:00+00:00",
            "task":"stale-task", "title":"Invalid old work"
        }])
    {
        return Err("goal acceptance must keep the saved plan and explain the failed read".into());
    }
    let mut old = goal.clone();
    old["accepted"]["next"] = json!("accept or dismiss it");
    old["plan"]["free_minutes"] = json!({"int":"90"});
    old["plan"]["focus_minutes"] = json!({"int":"72"});
    old["plan"]["unplaced"] = json!(["goal:lesson", "t001", "t002"]);
    old["plan"]["schedule"] = json!([
        {"carry_over":false,"goal":true,"reason":"your goal","task":"goal:exercise",
         "title":"Coding: 2 exercise(s) in arrays and hashing",
         "start":"2026-10-25T16:00+00:00","end":"2026-10-25T16:45+00:00"},
        {"carry_over":false,"goal":true,"reason":"your goal","task":"goal:cards",
         "title":"Flashcards: due reviews, then new cards",
         "start":"2026-10-25T16:50+00:00","end":"2026-10-25T17:10+00:00"}
    ]);
    let compact = |value| {
        careerbrew_vault::json_yaml::json_compact_python(&careerbrew_setup::value::to_canon(value))
    };
    let current = compact(goal)?;
    if !stdout.contains(&current) {
        return Err("unexpected goal encoding".into());
    }
    Ok(stdout.replacen(&current, &compact(&old)?, 1))
}
