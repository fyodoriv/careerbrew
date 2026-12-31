//! Local study dates and first repeat per subject per day (#3161).
use careerbrew_tutor as data;
use chrono::NaiveDate;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

fn self_grade(row: &Value) -> Option<(&str, bool)> {
    if row["owner_grade"] != true
        || row["graded_by"] != "self"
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

const DRILLS: &str = "could not read drill attempts";
const LESSONS: &str = "could not read lesson steps";
const DATE: &str = "could not read a study date";

pub(super) fn saved_problem(saved: &Value) -> Option<&str> {
    saved["study_days_reason"]
        .as_str()
        .filter(|s| matches!(*s, DRILLS | LESSONS | DATE))
}

pub(super) struct Reading {
    pub days: Option<usize>,
    pub problem: Option<&'static str>,
    pub repeat_right: Option<f64>,
    pub repeat_answers: Option<u32>,
}

pub(super) fn read(root: &Path, since: NaiveDate, through: NaiveDate) -> Reading {
    read_window(root, since, through, None)
}

pub(super) fn read_window(
    root: &Path,
    since: NaiveDate,
    today: NaiveDate,
    opened: Option<&BTreeSet<NaiveDate>>,
) -> Reading {
    // Repeats can fall between work days. Only study credit requires a start.
    let through = opened
        .and_then(|dates| dates.iter().nth(13))
        .copied()
        .unwrap_or(today);
    let path = "teach/steps.jsonl";
    let zone = data::local_zone(root);
    let mut days = BTreeSet::new();
    let mut answers = BTreeMap::new();
    let mut problem = None;
    let mut readable = false;
    for (drill, record) in [(false, path), (true, "tutor/attempts.jsonl")] {
        if matches!(root.join(record).try_exists(), Ok(false)) {
            continue;
        }
        let Ok(rows) = data::read_jsonl(root, record) else {
            problem = Some(if drill { DRILLS } else { LESSONS });
            continue;
        };
        readable = true;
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
            let Some(at) = row["at"]
                .as_str()
                .and_then(careerbrew_vault::clock::aware_at)
            else {
                problem = Some(DATE);
                continue;
            };
            let date = at.with_timezone(&zone).date_naive();
            if (since..=through).contains(&date) {
                if opened.is_none_or(|dates| dates.contains(&date)) {
                    days.insert(date);
                }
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
    Reading {
        problem,
        repeat_answers: (readable && problem.is_none()).then_some(repeats),
        days: (readable && (problem.is_none() || !days.is_empty())).then_some(days.len()),
        repeat_right: (repeats > 0).then(|| 100.0 * f64::from(correct) / f64::from(repeats)),
    }
}
