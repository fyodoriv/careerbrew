//! Success lines for the current step report only (#3195).
use serde_json::{json, Value};

enum Limit {
    AtLeast(f64),
    AtMost(f64),
}
use Limit::{AtLeast, AtMost};

const LINES: &[(i64, &str, Limit)] = &[
    (3, "study_days", AtLeast(10.0)),
    (3, "repeat_answers", AtLeast(5.0)),
    (3, "repeat_right_percent", AtLeast(80.0)),
    (3, "days", AtLeast(14.0)),
    (5, "goal_percent_without_rebuild", AtLeast(40.0)),
    (5, "days", AtLeast(7.0)),
    (7, "cost_per_merge", AtMost(4.50)),
    (7, "bad_merge_percent", AtMost(18.2)),
    (7, "days", AtLeast(14.0)),
    (12, "taught_twice", AtMost(0.0)),
    (12, "score_files", AtLeast(2.0)),
    (12, "days", AtLeast(28.0)),
];

/// A known miss decides the result even when another reading is missing.
pub fn check(step: i64, report: &mut Value) {
    let mut misses = Vec::new();
    let mut missing = Vec::new();
    for &(number, field, ref limit) in LINES {
        if number != step {
            continue;
        }
        // A start log error does not invalidate elapsed calendar days.
        if field != "days" {
            if let Some(reason) = report[format!("{field}_reason")].as_str() {
                missing.push(format!("{field} ({reason})"));
                continue;
            }
        }
        let Some(value) = report[field]
            .as_f64()
            .filter(|v| v.is_finite() && *v >= 0.0)
        else {
            missing.push(field.to_owned());
            continue;
        };
        match limit {
            AtLeast(min) if value < *min => {
                misses.push(format!("{field} {value}, needs {min} or more"))
            }
            AtMost(max) if value > *max => {
                misses.push(format!("{field} {value}, needs {max} or less"))
            }
            _ => {}
        }
    }
    if !misses.is_empty() {
        report["success_red"] = json!(1);
        report["success_red_reason"] = json!(misses.join(". "));
    } else if !missing.is_empty() {
        report["success_red"] = json!("no data");
        report["success_red_reason"] =
            json!(format!("No complete reading for {}", missing.join(", ")));
    } else {
        report["success_red"] = json!(0);
        if let Some(fields) = report.as_object_mut() {
            fields.remove("success_red_reason");
        }
    }
}
