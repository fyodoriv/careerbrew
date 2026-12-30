//! Local study dates and first repeat per subject per day (#3161).
use careerbrew_tutor as data;
use chrono::NaiveDate;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

fn self_grade(row: &Value) -> Option<(&str, bool)> {
    if row["graded_by"] != "self"
        || !data::engine::AI_DRILL_TOPICS.contains(&row["topic"].as_str()?)
    {
        return None;
    }
    let right = match row["rating"].as_str()? {
        "good" | "easy" => true,
        "again" | "hard" => false,
        _ => return None,
    };
    Some((row["item"].as_str().filter(|s| !s.is_empty())?, right))
}

pub(super) fn graded_today(root: &Path) -> data::Result<bool> {
    let today = careerbrew_teacher::today(root);
    let zone = data::local_zone(root);
    Ok(data::engine::attempts(root)?.iter().any(|row| {
        self_grade(row).is_some()
            && row["at"]
                .as_str()
                .and_then(careerbrew_vault::clock::aware_at)
                .is_some_and(|at| at.with_timezone(&zone).date_naive() == today)
    }))
}

pub(super) struct Reading {
    pub days: usize,
    pub repeat_right: Option<f64>,
}

pub(super) fn read(root: &Path, since: NaiveDate, through: NaiveDate) -> Option<Reading> {
    let path = "teach/steps.jsonl";
    let zone = data::local_zone(root);
    let mut days = BTreeSet::new();
    let mut answers = BTreeMap::new();
    let attempts = data::engine::attempts(root).ok()?;
    if !root.join(path).is_file() && !attempts.iter().any(|row| self_grade(row).is_some()) {
        return None;
    }
    let steps = data::read_jsonl(root, path).ok()?;
    for (drill, rows) in [(false, steps), (true, attempts)] {
        for row in &rows {
            let (subject, right) = if drill {
                let Some(grade) = self_grade(row) else {
                    continue;
                };
                grade
            } else if row["kind"] == "lesson"
                && matches!(row["outcome"].as_str(), Some("confirmed" | "not-yet"))
            {
                (
                    row["ref"].as_str().unwrap_or_default(),
                    row["outcome"] == "confirmed",
                )
            } else {
                continue;
            };
            let at = careerbrew_vault::clock::aware_at(row["at"].as_str()?)?;
            let date = at.with_timezone(&zone).date_naive();
            if (since..=through).contains(&date) {
                days.insert(date);
                if !subject.is_empty() {
                    answers
                        .entry((date, drill, subject.to_owned()))
                        .or_insert(right);
                }
            }
        }
    }
    let mut seen = BTreeSet::new();
    let (mut correct, mut repeats) = (0_u32, 0_u32);
    for ((_, drill, subject), right) in answers {
        if !seen.insert((drill, subject)) {
            repeats += 1;
            correct += u32::from(right);
        }
    }
    Some(Reading {
        days: days.len(),
        repeat_right: (repeats > 0).then(|| 100.0 * f64::from(correct) / f64::from(repeats)),
    })
}
