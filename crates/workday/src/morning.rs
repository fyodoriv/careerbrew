//! The next morning starts where the evening ended (#32): the pending
//! sessions of the last work day. A handoff has two states, read from its
//! text: `nothing pending`, or `pending`. A missing or stale one is pending.

use careerbrew_projects::Result;
use careerbrew_sessions::{field, sessions, text};
use chrono::NaiveDate;
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::Path;

/// One project that still waits for the user.
pub struct Pending {
    pub project: String,
    pub id: String,
    pub day: String,
    /// The saved next step; empty when no usable handoff says one.
    pub next: String,
}

/// True only for a fresh handoff that says `nothing pending`, or
/// `done, nothing pending`, alone or before a colon.
pub fn nothing_pending(session: &Value) -> bool {
    let said = text(field(session, "handoff")).trim().to_lowercase();
    let said = said.trim_end_matches('.');
    sessions::fresh_handoff(session)
        && ["nothing pending", "done, nothing pending"]
            .iter()
            .any(|state| {
                said.strip_prefix(state)
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with(':'))
            })
}

/// The newest session of each project, when it ran on the last work day
/// before `today` and is pending. A quiet or archived project waits.
pub fn carried(root: &Path, today: NaiveDate) -> Result<Vec<Pending>> {
    let store = sessions::load(root)?;
    let rows = store["sessions"].as_array().map_or(&[][..], Vec::as_slice);
    let today = today.to_string();
    let Some(last) = rows
        .iter()
        .map(|row| text(field(row, "day")))
        .filter(|day| *day < today)
        .max()
    else {
        return Ok(Vec::new());
    };
    let projects = careerbrew_projects::projects::load(root)?;
    let mut newest = BTreeSet::new();
    let mut out = Vec::new();
    for row in rows.iter().rev() {
        let project = text(field(row, "project"));
        if !newest.insert(project.clone())
            || text(field(row, "day")) != last
            || nothing_pending(row)
        {
            continue;
        }
        let Some(saved) = field(&projects, &project) else {
            continue;
        };
        let quiet = text(field(saved, "quiet_until"));
        if today < quiet || !text(field(saved, "archived_at")).is_empty() {
            continue;
        }
        let next = if sessions::fresh_handoff(row) {
            text(field(row, "handoff"))
        } else {
            String::new()
        };
        out.push(Pending {
            project,
            id: text(field(row, "id")),
            day: last.clone(),
            next,
        });
    }
    out.reverse();
    Ok(out)
}
