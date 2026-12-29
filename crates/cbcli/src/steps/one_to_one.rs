//! Issue #10: a prediction before a one-to-one and a comparison after it,
//! through `work proofs save` and `work proofs list --one-to-one`. New in
//! Rust, so no recorded Python answer exists.
//!
//! Every record stays in `work/one-to-one/log.jsonl` in the data folder.
//! Nothing here writes a shared document.

use super::rust16::out;
use super::Ctx;
use crate::Outcome;
use careerbrew_vault::store::Store;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

pub(super) const PREDICT: &str = "one_to_one_predict";
const LEVELS: [&str; 3] = ["below", "meets", "exceeds"];
const POINTS: usize = 3;

fn fail(message: &str) -> Outcome {
    out(format!("error: {message} (breaks US-129)\n"), 2)
}

/// Whether the owner turned this step on. Both one-to-one steps are off by
/// default.
pub(super) fn on(root: &Path, setting: &str) -> bool {
    careerbrew_feed::read_yaml(root, "settings.yaml", json!({}))
        .is_ok_and(|settings| settings[setting] == json!(true))
}

fn off() -> Outcome {
    fail("this step is off; turn it on with `careerbrew config set one_to_one_predict true`")
}

fn log_path(root: &Path) -> PathBuf {
    root.join("work/one-to-one/log.jsonl")
}

/// The records, oldest first. `None` is a log that cannot be read.
pub(super) fn load(store: &Store, root: &Path) -> Option<Vec<Value>> {
    let text = store.read_text(&log_path(root), None, false).ok()?;
    text.unwrap_or_default()
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| serde_json::from_str(line).ok())
        .collect()
}

fn word<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or("").trim()
}

fn list<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value[key].as_array().map_or(&[], Vec::as_slice)
}

fn find<'a>(rows: &'a [Value], kind: &str, meeting: &str) -> Option<&'a Value> {
    rows.iter()
        .find(|row| row["kind"] == kind && row["meeting"] == meeting)
}

fn misses(rows: &[Value]) -> Vec<(&str, &Value)> {
    rows.iter()
        .rev()
        .filter(|row| row["kind"] == "outcome")
        .flat_map(|row| {
            list(row, "misses")
                .iter()
                .map(move |miss| (word(row, "meeting"), miss))
        })
        .collect()
}

fn prediction(value: &Value, rows: &[Value], meeting: &str) -> Result<(Value, String), String> {
    if find(rows, "outcome", meeting).is_some() {
        return Err("this meeting already has an outcome; a prediction comes before it".into());
    }
    let rating = word(value, "rating");
    if !LEVELS.contains(&rating) {
        return Err("a prediction needs a rating: below, meets or exceeds".into());
    }
    let Some(confidence) = value["confidence"].as_u64().filter(|n| *n <= 100) else {
        return Err("a prediction needs a confidence from 0 to 100".into());
    };
    let points = list(value, "points");
    let full = points.len() == POINTS
        && points.iter().all(|p| {
            ["point", "proof", "action"]
                .iter()
                .all(|key| !word(p, key).is_empty())
        });
    if !full {
        return Err("a prediction needs three points, each with point, proof and action".into());
    }
    // The next prediction reads the misses first.
    let kept = misses(rows).len() as u64;
    if kept > 0 && value["misses_read"].as_u64() != Some(kept) {
        return Err(format!(
            "read the {kept} earlier misses first (`careerbrew work proofs list --one-to-one`), then add `misses_read: {kept}`"
        ));
    }
    let said = format!("prediction for {meeting} saved in your private data\n");
    let points: Vec<Value> = points
        .iter()
        .map(|p| json!({"point":word(p,"point"),"proof":word(p,"proof"),"action":word(p,"action")}))
        .collect();
    let record = json!({"kind":"prediction","meeting":meeting,"rating":rating,
                        "confidence":confidence,"points":points});
    Ok((record, said))
}

fn outcome(value: &Value, rows: &[Value], meeting: &str) -> Result<(Value, String), String> {
    let Some(predicted) = find(rows, "prediction", meeting) else {
        return Err("no prediction is saved for this meeting".into());
    };
    let mut found = Vec::new();
    let mut raised = Vec::new();
    let rating = word(value, "rating");
    if !rating.is_empty() {
        if !LEVELS.contains(&rating) {
            return Err("a rating is below, meets or exceeds".into());
        }
        let expected = word(predicted, "rating");
        if rating != expected {
            let reason = word(value, "rating_reason");
            if reason.is_empty() {
                return Err(
                    "the rating differs from the prediction: add `rating_reason`".to_owned(),
                );
            }
            found.push(
                json!({"missed":format!("rating {rating}, predicted {expected}"),"reason":reason}),
            );
        }
    }
    let Some(feedback) = value["feedback"].as_array() else {
        return Err("an outcome needs `feedback`, a list (empty when there was none)".into());
    };
    for (index, row) in feedback.iter().enumerate() {
        let number = index + 1;
        let point = word(row, "point");
        if point.is_empty() {
            return Err(format!("feedback {number} needs a point"));
        }
        if row["predicted"].is_null() {
            let reason = word(row, "reason");
            if reason.is_empty() {
                return Err(format!("feedback {number} is a miss: add its reason"));
            }
            found.push(json!({"missed":point,"reason":reason}));
        } else {
            let at = row["predicted"]
                .as_u64()
                .filter(|n| (1..=POINTS as u64).contains(n));
            let Some(at) = at else {
                return Err(format!(
                    "feedback {number}: `predicted` is the number of a predicted point, 1 to 3"
                ));
            };
            raised.push(at);
        }
    }
    raised.sort_unstable();
    raised.dedup();
    let said = format!(
        "one-to-one of {meeting}: {} of {POINTS} predicted points raised, misses kept: {}\n",
        raised.len(),
        found.len()
    );
    let record = json!({"kind":"outcome","meeting":meeting,"rating":rating,
                        "raised":raised,"misses":found});
    Ok((record, said))
}

/// `work proofs save` with a `prediction` or an `outcome` mapping.
pub(super) fn save(ctx: &Ctx, store: &Store, kind: &str, value: &Value) -> Outcome {
    if !on(&ctx.root, PREDICT) {
        return off();
    }
    let meeting = word(value, "meeting");
    if meeting.len() != 10 || chrono::NaiveDate::parse_from_str(meeting, "%Y-%m-%d").is_err() {
        return fail("`meeting` is the day of the one-to-one, as a \"YYYY-MM-DD\" text");
    }
    let path = log_path(&ctx.root);
    if !path
        .parent()
        .is_some_and(|dir| std::fs::create_dir_all(dir).is_ok())
    {
        return fail("could not save the one-to-one record");
    }
    let saved = careerbrew_vault::lock::with_lock(&path, || {
        let Some(mut rows) = load(store, &ctx.root) else {
            return fail("work/one-to-one/log.jsonl cannot be read");
        };
        let built = if kind == "prediction" {
            prediction(value, &rows, meeting)
        } else {
            outcome(value, &rows, meeting)
        };
        let (record, said) = match built {
            Ok(built) => built,
            Err(why) => return fail(&why),
        };
        rows.retain(|row| !(row["kind"] == kind && row["meeting"] == meeting));
        rows.push(record);
        let text: String = rows.iter().map(|row| format!("{row}\n")).collect();
        if store.write_text(&path, &text).is_err() {
            return fail("could not save the one-to-one record");
        }
        out(said, 0)
    });
    saved.unwrap_or_else(|_| fail("could not lock the one-to-one record"))
}

/// `work proofs list --one-to-one`: the misses first, then each meeting.
pub(super) fn show(ctx: &Ctx, store: &Store, visible: bool, json: bool) -> Outcome {
    if !on(&ctx.root, PREDICT) {
        return off();
    }
    let Some(rows) = load(store, &ctx.root) else {
        return fail("work/one-to-one/log.jsonl cannot be read");
    };
    let kept = misses(&rows);
    let predictions = rows.iter().filter(|r| r["kind"] == "prediction").count();
    if json {
        let counts = json!({"misses": kept.len(), "predictions": predictions});
        return out(format!("{counts}\n"), 0);
    }
    if !visible {
        return out(
            format!(
                "misses: {}, predictions: {predictions}; the text is shown to the owner only\n",
                kept.len()
            ),
            0,
        );
    }
    let mut text = String::from("Misses, newest first:\n");
    for (meeting, miss) in &kept {
        text.push_str(&format!(
            "- {meeting}: {}. Why: {}\n",
            word(miss, "missed"),
            word(miss, "reason")
        ));
    }
    text.push_str("Meetings:\n");
    for row in rows.iter().filter(|r| r["kind"] == "prediction") {
        let meeting = word(row, "meeting");
        let real = match find(&rows, "outcome", meeting) {
            None => "no outcome yet".to_owned(),
            Some(done) if word(done, "rating").is_empty() => "no rating given".to_owned(),
            Some(done) => format!("real {}", word(done, "rating")),
        };
        text.push_str(&format!(
            "- {meeting}: predicted {} ({}%), {real}\n",
            word(row, "rating"),
            row["confidence"]
        ));
        for (index, point) in list(row, "points").iter().enumerate() {
            text.push_str(&format!(
                "  {}. {} (proof: {}; action: {})\n",
                index + 1,
                word(point, "point"),
                word(point, "proof"),
                word(point, "action")
            ));
        }
    }
    text.push_str(&format!("misses: {}\n", kept.len()));
    out(text, 0)
}
