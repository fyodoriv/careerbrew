//! The order of the open tasks as `priorities.rank` gives it: the projects
//! crate scores, this crate adds the ladder's promotion bonus.
use crate::{ladder_grade, promo};
use chrono::{DateTime, FixedOffset};
use serde_json::Value;
use std::path::Path;

/// Study blocks and prep gates have no work task to mark done.
pub fn own_prep(task: &str) -> bool {
    task.starts_with("goal:") || task.starts_with("gate:")
}

/// Open task ids, best first. None when the ladder or the tasks cannot be read.
pub fn open_ids(root: &Path, now: DateTime<FixedOffset>) -> Option<Vec<String>> {
    Some(
        open_rows(root, now)?
            .iter()
            .filter_map(|r| r["id"].as_str().map(str::to_owned))
            .collect(),
    )
}

/// The open tasks, best first, with their `id` and `title`.
pub fn open_rows(root: &Path, now: DateTime<FixedOffset>) -> Option<Vec<Value>> {
    let (ladder, level) = ladder_grade::target().ok()?;
    let gaps = promo::assess(&ladder, &level, &now)
        .map(|a| promo::gaps(&a))
        .unwrap_or_default();
    let top = gaps.iter().map(|g| g.priority).fold(0.0_f64, f64::max);
    let top = if top == 0.0 { 1.0 } else { top };
    let bonus = |title: &str, tags: &[String]| {
        let dims = if tags.is_empty() {
            ladder_grade::dims_of(title, Some(&ladder))
                .unwrap_or_default()
                .iter()
                .filter_map(|v| {
                    let number = || v.as_i64().map(promo::number_key);
                    v.as_str().map(str::to_owned).or_else(number)
                })
                .collect()
        } else {
            tags.to_vec()
        };
        let best = dims
            .iter()
            .filter_map(|d| gaps.iter().find(|g| g.tag_key() == *d).map(|g| g.priority))
            .fold(0.0_f64, f64::max);
        3.0 * best / top
    };
    careerbrew_projects::priorities::rank_with(root, now.date_naive(), &bonus).ok()
}
