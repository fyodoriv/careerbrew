//! Project levels (#20) in the session list, the day brief and the day plan.
//! A home where no project has a level gets the same output as before.

use crate::Outcome;
use careerbrew_projects::levels::Level;
use careerbrew_projects::projects;
use serde_json::{json, Value};
use std::path::Path;

/// The projects that are not inactive, by name.
fn open_projects(root: &Path) -> Vec<(String, Value)> {
    let every = projects::load(root).unwrap_or_default();
    let mut open: Vec<(String, Value)> = every
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(_, record)| projects::status_fields(record)["status"] != "inactive")
        .map(|(name, record)| (name.clone(), record.clone()))
        .collect();
    open.sort_by(|a, b| a.0.cmp(&b.0));
    open
}

fn level_of(open: &[(String, Value)], project: &str) -> Level {
    open.iter()
        .find(|(name, _)| name == project)
        .map_or(Level::Unset, |(_, record)| Level::of(record))
}

fn project_of(row: &Value) -> &str {
    row.get("project").and_then(Value::as_str).unwrap_or("")
}

/// Session rows with focus projects first and background ones last.
pub(crate) fn sort_sessions(root: &Path, rows: &mut [Value]) {
    let open = open_projects(root);
    rows.sort_by_key(|row| level_of(&open, project_of(row)));
}

/// `says` has one line for each row and then the totals. The lines of the
/// background sessions become one. `show` is false where names are hidden.
pub(crate) fn fold_sessions(root: &Path, rows: &[Value], show: bool, says: &mut Vec<String>) {
    let open = open_projects(root);
    let Some(first) = rows
        .iter()
        .position(|row| level_of(&open, project_of(row)) == Level::Background)
    else {
        return;
    };
    let end = rows.len().min(says.len());
    let line = if show {
        let names: Vec<String> = rows[first..]
            .iter()
            .map(|row| {
                let id = row.get("id").and_then(Value::as_str).unwrap_or("");
                format!("{} ({id})", project_of(row))
            })
            .collect();
        format!("background: {}", names.join(", "))
    } else {
        format!("background: {} session(s)", rows.len() - first)
    };
    says.splice(first..end, [line]);
}

/// The `projects` part of the day brief, or None when nothing is set.
pub(crate) fn brief(root: &Path) -> Option<Value> {
    let open = open_projects(root);
    let named = |level| -> Vec<&str> {
        open.iter()
            .filter(|(_, record)| Level::of(record) == level)
            .map(|(name, _)| name.as_str())
            .collect()
    };
    let (focus, background) = (named(Level::Focus), named(Level::Background));
    if focus.is_empty() && background.is_empty() {
        return None;
    }
    let mut out = serde_json::Map::new();
    out.insert("focus".into(), json!(focus));
    out.insert("background".into(), json!(background.join(", ")));
    out.insert(
        "rule".into(),
        json!("After promises, open sessions for focus projects first, then projects with no level. Open a background project only when work_session_cap still has room, and report background projects in one line."),
    );
    Some(Value::Object(out))
}

/// The same brief under the day plan text.
pub(crate) fn under_plan(root: &Path, mut outcome: Outcome) -> Outcome {
    let Some(brief) = brief(root).filter(|_| outcome.code == 0) else {
        return outcome;
    };
    let focus: Vec<&str> = brief["focus"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    if !focus.is_empty() {
        outcome
            .stdout
            .push_str(&format!("focus projects: {}\n", focus.join(", ")));
    }
    if let Some(names) = brief["background"].as_str().filter(|s| !s.is_empty()) {
        outcome
            .stdout
            .push_str(&format!("background projects: {names}\n"));
    }
    outcome
}
