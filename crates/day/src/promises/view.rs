//! Read side of sent PM promises from `day/pm_promises.py` (#1073): `view`
//! and `report_lines`, with `_rows`, `_review_identities` and
//! `previous_workday`. No state: each call reads the data root and writes
//! nothing but the lock files. The caller passes the planner's workday test
//! and the live session projects.
use super::{candidate, unsupported};
use crate::promise_target::{identity, promise_name, Parents};
use crate::{field, iso_day, pm_learn, truthy, Result};
use careerbrew_career::py_str;
use careerbrew_projects::{ProjectError, Result as ProjectResult};
use careerbrew_vault::canon::Canon;
use chrono::{Duration, NaiveDate};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// The planner's `is_workday`.
pub type Workdays<'a> = &'a dyn Fn(NaiveDate) -> bool;

const RULE: &str = "If needs_recording is true, run day start then read the plan again. For decision-needs-review, ask the owner to review work promise outcomes; do not start a session for that item. Cover other open PM promises before ranked or stale projects and count these first against work_session_cap. For an unmatched promise, use its session_project as the project. If sent text is missing, read the sent update with an authorized chat tool and record it with day pm-sent first.";

/// The nearest workday in one direction, or the next calendar day when a
/// week has none.
fn workday(day: NaiveDate, is_workday: Workdays, step: i64) -> NaiveDate {
    crate::planner::workdays(|n| day + Duration::days(step * n), |date| is_workday(*date))
        .next()
        .unwrap_or(day + Duration::days(step))
}

/// `previous_workday(day)`.
pub fn previous_workday(day: NaiveDate, is_workday: Workdays) -> NaiveDate {
    workday(day, is_workday, -1)
}

/// How many calendar days back a sent PM update still counts.
const SENT_DAYS: i64 = 14;

/// The last workday, at most [`SENT_DAYS`] back, that has a sent PM update:
/// a day off or a day with no update does not drop the promises. Without one
/// it is the previous workday. It takes no lock and writes nothing. A day
/// that cannot be read counts, so that the locked read reports the fault.
pub fn sent_day(root: &Path, day: NaiveDate, is_workday: Workdays) -> NaiveDate {
    sent_lookup(root, day, is_workday, false).unwrap_or_else(|_| previous_workday(day, is_workday))
}

pub enum LinkedInput {
    Sent,
    Other,
}

/// Locate the first unsafe input using the promises reader's own stopping point.
pub fn sent_lookup(
    root: &Path,
    day: NaiveDate,
    is_workday: Workdays,
    check: bool,
) -> std::result::Result<NaiveDate, LinkedInput> {
    for date in (1..=SENT_DAYS)
        .map(|n| day - Duration::days(n))
        .filter(|date| is_workday(*date))
    {
        let d = date.to_string();
        let sent = root.join(pm_learn::sent_relative(&d));
        let receipt = root.join(pm_learn::receipt_relative(&d));
        let shown = root.join(pm_learn::shown_relative(&d));
        if check {
            if sent.is_symlink() || receipt.is_symlink() || shown.is_symlink() {
                return Err(LinkedInput::Sent);
            }
            if !sent.exists() && !shown.exists() {
                continue;
            }
            if pm_learn::damaged_input(root, &d).is_some_and(|rel| root.join(rel).is_symlink()) {
                return Err(LinkedInput::Other);
            }
            let outcome = pm_learn::outcome_relative(&d);
            if sent.is_file() && receipt.is_file() && root.join(&outcome).is_symlink() {
                return Err(LinkedInput::Other);
            }
        }
        if (sent.exists() || receipt.exists() || shown.exists())
            && !matches!(pm_learn::pm_sent_text_locked(root, &d), Ok(None))
        {
            return Ok(date);
        }
    }
    Ok(previous_workday(day, is_workday))
}

/// The project records and their names in file order.
fn records(root: &Path) -> Result<(Vec<String>, Value)> {
    let data = careerbrew_feed::context()?.store().read_yaml(
        &root.join("work/projects.yaml"),
        Canon::Map(Vec::new()),
        true,
    )?;
    let projects = match &data {
        Canon::Map(items) => items
            .iter()
            .find(|(key, _)| matches!(key, Canon::Str(key) if key == "projects")),
        _ => None,
    };
    let Some((_, projects @ Canon::Map(items))) = projects else {
        return Ok((Vec::new(), json!({})));
    };
    let every = careerbrew_setup::value::from_canon(projects);
    let names = items
        .iter()
        .map(|(key, _)| match key {
            Canon::Str(key) | Canon::Date(key) | Canon::DateTime(key) => key.clone(),
            other => careerbrew_setup::value::from_canon(other).to_string(),
        })
        .collect();
    Ok((names, every))
}

/// `_rows(day, text)`: one candidate per Tomorrow bullet.
fn rows(root: &Path, day: &str, text: &str, is_workday: Workdays) -> Result<Vec<Value>> {
    let due = workday(iso_day(day)?, is_workday, 1).to_string();
    let titles = super::bullets(text);
    if titles.is_empty() {
        return Ok(Vec::new());
    }
    let (_, every) = records(root)?;
    let parents = Parents::load(root)?;
    let mut seen = BTreeMap::new();
    let mut out = Vec::new();
    for title in titles {
        let id = identity(&title)?;
        let name = promise_name(&every, day, &title, &id)?;
        if let Some(kept) = seen.get(&name) {
            if *kept != id {
                return Err(ProjectError::project("distinct PM promises share an id; preserve both and repair the promise identity").into());
            }
            continue;
        }
        out.push(candidate(&parents, &every, day, &name, &title, &id, &due));
        seen.insert(name, id);
    }
    Ok(out)
}

/// `_review_identities(day, revision, every)`: names by identity, sorted.
fn review_identities(
    day: &str,
    revision: &str,
    every: &Value,
) -> BTreeMap<String, BTreeSet<String>> {
    let mut pending = BTreeMap::<String, BTreeSet<String>>::new();
    for (name, row) in every.as_object().into_iter().flatten() {
        let promise = &row["promise"];
        let decision = &promise["pm_decision"];
        let id = promise["identity_digest"].as_str().unwrap_or_default();
        if promise["source"] == "pm-update"
            && !id.is_empty()
            && decision["day"] == day
            && (revision.is_empty() || decision["revision"] != revision)
        {
            pending.entry(id.into()).or_default().insert(name.clone());
        }
    }
    pending
}

fn required<'a>(row: &'a Value, key: &str) -> ProjectResult<&'a Value> {
    field(row, key).ok_or_else(unsupported)
}

struct Snapshot {
    sent: Option<String>,
    revision: String,
    names: Vec<String>,
    every: Value,
}

fn snapshot(root: &Path, prior: &str) -> Result<Snapshot> {
    let feed_lock = careerbrew_feed::feed::feed_dir(root).join(".lock");
    let read = || -> Result<Snapshot> {
        let sent = pm_learn::pm_sent_text_locked(root, prior)?;
        let revision = match sent {
            Some(_) => pm_learn::outcome_revision_locked(root, prior)?,
            None => String::new(),
        };
        let (names, every) = records(root)?;
        Ok(Snapshot {
            sent,
            revision,
            names,
            every,
        })
    };
    // An Inbox decision can hold the feed or the projects lock while it checks
    // its result. A promise outcome takes the sent day, then the feed, then the
    // projects, so a holder of a later lock never waits for an earlier one.
    if careerbrew_vault::lock::held_here(&feed_lock) {
        return pm_learn::try_with_sent_lock(root, prior, read);
    }
    let projects = careerbrew_vault::lock::lock_path(&root.join("work/projects.yaml"));
    if careerbrew_vault::lock::held_here(&projects) {
        return pm_learn::try_with_sent_lock(root, prior, || {
            careerbrew_vault::lock::try_with_exact_lock(&feed_lock, read)?
                .unwrap_or_else(|| Err(std::io::Error::from(std::io::ErrorKind::WouldBlock).into()))
        });
    }
    pm_learn::with_sent_lock(root, prior, || {
        careerbrew_vault::lock::with_exact_lock(&feed_lock, read)?
    })
}

/// Read the inputs under both locks for a caller that does not render the PM view.
pub fn check_snapshot(root: &Path, prior: &str) -> Result<()> {
    snapshot(root, prior).map(drop)
}

/// `view(day)`: the promises of the last sent update and their state today.
pub fn view(
    root: &Path,
    day: NaiveDate,
    is_workday: Workdays,
    live: &BTreeSet<String>,
) -> Result<Value> {
    view_with_live(root, day, is_workday, || Ok(live.clone()))
}

/// Read the live sessions after taking and releasing the PM snapshot locks.
pub fn view_with_live(
    root: &Path,
    day: NaiveDate,
    is_workday: Workdays,
    live_projects: impl FnOnce() -> Result<BTreeSet<String>>,
) -> Result<Value> {
    let prior = sent_day(root, day, is_workday).to_string();
    let Snapshot {
        sent,
        revision,
        names,
        every,
    } = snapshot(root, &prior)?;
    let pending = review_identities(&prior, &revision, &every);
    let live = live_projects()?;
    let candidates = match &sent {
        Some(sent) => rows(root, &prior, sent, is_workday)?,
        None => names
            .iter()
            .filter(|name| {
                let promise = &every[name.as_str()]["promise"];
                promise["source"] == "pm-update"
                    && promise["pm_day"] == prior.as_str()
                    && !truthy(promise.get("pm_removed"))
            })
            .map(|name| {
                let mut row = every[name.as_str()].clone();
                if row.get("name").is_none() {
                    row["name"] = json!(name);
                }
                row
            })
            .collect(),
    };
    let mut items = Vec::new();
    for candidate in &candidates {
        let mut name = py_str(Some(required(candidate, "name")?));
        let id = &required(candidate, "promise")?["identity_digest"];
        if let Some(review) = id.as_str().and_then(|id| pending.get(id)) {
            let promise = &candidate["promise"];
            items.push(
                json!({"promise": name, "title": required(candidate, "title")?,
                "project": "", "session_project": "", "covered": false,
                "due": required(promise, "due")?, "weight": required(promise, "weight")?,
                "status": "decision-needs-review", "recorded": false, "review_ids": review}),
            );
            continue;
        }
        if !revision.is_empty() && every.get(&name).is_none() {
            let moved = names
                .iter()
                .filter(|other| {
                    let row = &every[other.as_str()];
                    let promise = &row["promise"];
                    let observed = &promise["pm_observation"];
                    promise["identity_digest"] == *id
                        && observed["day"] == prior.as_str()
                        && observed["revision"] == revision.as_str()
                        && observed["state"] == "moved"
                        && !truthy(row.get("archived_at"))
                })
                .collect::<Vec<_>>();
            if let [only] = moved[..] {
                name = only.clone();
            }
        }
        let stored = every
            .get(&name)
            .filter(|row| !truthy(row["promise"].get("pm_removed")));
        let recorded = stored.is_some();
        let row = stored.unwrap_or(candidate);
        let promise = required(row, "promise")?;
        // Python keeps the stored parent: a number stays a number, and no
        // live session name equals it.
        let parent = field(row, "parent").filter(|parent| truthy(Some(parent)));
        if parent.is_some_and(|parent| parent.is_array() || parent.is_object()) {
            return Err(unsupported().into());
        }
        let project = parent.cloned().unwrap_or_else(|| json!(""));
        let session = parent.cloned().unwrap_or_else(|| json!(name));
        let covered = recorded && session.as_str().is_some_and(|name| live.contains(name));
        let state = if !recorded {
            "not recorded".to_owned()
        } else if truthy(promise.get("closed")) {
            py_str(promise.get("closed"))
        } else {
            "still open".to_owned()
        };
        items.push(
            json!({"promise": name, "title": required(row, "title")?, "project": project,
            "session_project": session, "covered": covered,
            "due": required(promise, "due")?, "weight": required(promise, "weight")?,
            "status": state, "recorded": recorded}),
        );
    }
    let needs_recording = items
        .iter()
        .any(|row| row["recorded"] == false && row["status"] != "decision-needs-review");
    Ok(
        json!({"missing": sent.is_none(), "needs_recording": needs_recording,
        "from": prior, "items": items, "rule": RULE}),
    )
}

/// `public(value)`: the view for a reader who may not see business text.
/// A route must pass `view` through this for such a reader.
pub fn public(mut seen: Value) -> Value {
    let rows = seen.get_mut("items").and_then(Value::as_array_mut);
    for row in rows.into_iter().flatten().filter_map(Value::as_object_mut) {
        for key in ["title", "project", "session_project"] {
            row.remove(key);
        }
    }
    seen
}

/// `report_lines(day)`: one PM line per promise.
pub fn report_lines(root: &Path, day: NaiveDate, is_workday: Workdays) -> Result<Vec<String>> {
    let seen = view(root, day, is_workday, &BTreeSet::new())?;
    Ok(seen["items"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|row| {
            format!(
                "Yesterday's promise: {} — {}.",
                py_str(row.get("title")),
                py_str(row.get("status"))
            )
        })
        .collect())
}
