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
        if field(row, "project_incarnation") != field(saved, "incarnation_id") {
            continue;
        }
        let quiet = text(field(saved, "quiet_until"));
        // Inactive as session opening reads it, an archived project included.
        let status = careerbrew_projects::projects::status_fields(saved);
        if today < quiet || status["status"] == "inactive" {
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

/// The handoff sections (#48), each filled from what the session already
/// saved. `target` is a session id, or a project for its newest session. An
/// empty section is left out. None: no such session. It saves nothing.
pub fn template(root: &Path, target: &str, today: NaiveDate) -> Result<Option<String>> {
    let store = sessions::load(root)?;
    let rows = store["sessions"].as_array().map_or(&[][..], Vec::as_slice);
    let newest = |key: &str| {
        rows.iter()
            .rev()
            .find(|row| text(field(row, key)) == target)
    };
    let Some(row) = newest("id").or_else(|| newest("project")) else {
        return Ok(None);
    };
    let (id, project) = (text(field(row, "id")), text(field(row, "project")));

    let projects = careerbrew_projects::projects::load(root)?;
    let title = field(&projects, &project).map_or_else(String::new, |p| text(field(p, "title")));
    let goal = if title == project {
        String::new()
    } else {
        title
    };

    // Live claims only: an expired one is no longer owned.
    let mut owned: Vec<String> = sessions::claims(root)?
        .iter()
        .filter(|claim| text(field(claim, "session")) == id)
        .map(|claim| text(field(claim, "resource")))
        .collect();
    owned.push(text(field(row, "handoff_link")));

    let done = careerbrew_sessions::read_jsonl(root, "work/agents/events.jsonl")?
        .iter()
        .filter(|e| text(field(e, "run")) == id && text(field(e, "status")) == "done")
        .map(|e| joined(&text(field(e, "title")), &text(field(e, "url"))))
        .collect();

    let step = format!("session:{id}");
    let asks = crate::questions::open_records(root, today)?
        .iter()
        .filter(|q| text(field(q, "step")) == step)
        .map(|q| joined(&text(field(q, "text")), &text(field(q, "recheck"))))
        .collect();

    let record = text(field(row, "record_id"));
    let loops = careerbrew_sessions::read_json(root, "day/loops.json", serde_json::json!({}))?;
    let watches = loops["loops"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|w| {
            !record.is_empty()
                && text(field(w, "session_record")) == record
                && text(field(w, "stopped")).is_empty()
        })
        .map(|w| text(field(w, "step")))
        .collect();

    let sections: [(&str, Vec<String>); 6] = [
        ("Goal and promise", vec![goal]),
        ("Owned work", owned),
        ("Done with links", done),
        ("First next step", vec![text(field(row, "handoff"))]),
        ("User asks with draft links", asks),
        ("Watches to re-arm", watches),
    ];
    let mut out = format!("# Handoff: {project} ({id})\n");
    for (heading, lines) in sections {
        let mut seen = BTreeSet::new();
        let lines: Vec<String> = lines
            .into_iter()
            .filter(|line| !line.is_empty() && seen.insert(line.clone()))
            .collect();
        if lines.is_empty() {
            continue;
        }
        out.push_str(&format!("\n## {heading}\n\n"));
        for line in lines {
            out.push_str(&format!("- {line}\n"));
        }
    }
    Ok(Some(out))
}

/// A saved title and its link; either may be empty.
fn joined(title: &str, link: &str) -> String {
    format!("{title} {link}").trim().to_owned()
}
