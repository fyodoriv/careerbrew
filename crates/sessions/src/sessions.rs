//! Session ownership, expiring claims and graceful handoff lifecycle.

use crate::{
    error, field, micro_stamp, now, read_json, setting, stamp, stamp_at, text, today, write_json,
    Result,
};
use careerbrew_projects::projects;
use chrono::{DateTime, Duration, FixedOffset, NaiveDate};
use regex::Regex;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

pub const STORY: &str = "US-107";
pub const EFFORTS: &[&str] = &["low", "medium", "high", "xhigh", "max"];
pub const CONTRACT: &str = "Project sessions: the main /work session runs only the work process (stages, rows, the watch loop, the one batched ask). Read `careerbrew work project list --json` first. Skip quiet projects and their owner questions until the return date; report any PM promise as deferred. Resume from the saved handoff. Each pressing project gets one long-lived session, reused all day: `careerbrew work session open <project> --id <session id>` records it or returns the live one (at most `work_session_cap` live; record nothing else for it with `day loop add`). Give that session the project's work and this contract. Read each task's full scope in its ticket or issue, not only the brief. Deliver tasks one at a time, in order. Finish every scope item, shipped and verified, before the next task. A plan, dry run, or list of questions alone is not delivery. Pause an affected task when blocked by an operator-only decision, approval, or outside wait; continue independent work. Batch foreseeable approvals up front, record blockers with `careerbrew work session ask`, and continue work that does not depend on them. Report each task with each scope item marked done or not done and its verification or blocker. After each subtask, state the goal status in one line and start or name the next goal step. End an owner reply with ranked next steps they can approve or pick now. If no owner action is needed, say so and name the next autonomous step; do not invent an ask. Before ending a turn, watch each external wait with a real monitor, scheduled wakeup, or the existing work-day loop with a recheck that covers it. Record new loops with `careerbrew day loop add`; do not create a second work-day timer. If the host cannot register a watch, say the wait is unwatched and why. Stop watching when work is done, blocked on the owner, or the work day ends. At the start of each project-session pass, read `careerbrew work project rules <project>`; if business-data policy refuses, block that project's pass and continue independent work. A project session writes through careerbrew, never through notes: each step `careerbrew work agent event <agent> \"<one line>\" --session <id>`, each project change `careerbrew work project update <project> <kind> \"<one line>\"`, each question `careerbrew work session ask <id> \"<the ask>\" --option ... --pick ... --recheck ...` (it never asks the user). Before it writes a shared thread or draft it claims it: `careerbrew work claim take slack-draft:<target> --session <id>` (exit 1: another session holds it, so skip it) and saves the draft with `careerbrew draft replace <target> --file <file> --session <id>`. Read every session with `careerbrew work session list --json`; the batched ask (`careerbrew day question recheck`) holds every session's questions. End of day: each session writes its project's handoff (`careerbrew work session handoff <id> \"<where it stands; the next step>\"`), then `careerbrew work session end --all` archives them and releases their claims.";

const PATH: &str = "work/sessions.json";

/// The app's id prefix with nothing after it: an unset variable in
/// `--id local_$ID`. Saved rows with this id never block a project (#49).
pub const EMPTY_ID: &str = "local_";

pub fn root() -> Result<PathBuf> {
    crate::root()
}

pub fn path(root: &Path) -> PathBuf {
    root.join(PATH)
}

pub fn check_id(value: &str) -> Result<String> {
    let value = value.trim();
    if value == EMPTY_ID {
        return Err(error("SessionError", "session id \"local_\" is only the prefix, the id after it is empty: pass local_<id>, the agent tool's own session id"));
    }
    if !Regex::new(r"^[A-Za-z0-9][A-Za-z0-9._:-]{0,63}$")
        .expect("session id")
        .is_match(value)
    {
        return Err(error("SessionError", format!("session id {:?}: use the agent tool's own session id, 1 to 64 letters, digits, . _ : - (no spaces)", careerbrew_projects::chars(value, 40))));
    }
    Ok(value.to_owned())
}

pub fn load(root: &Path) -> Result<Value> {
    let state = read_json(root, PATH, json!({"sessions": [], "claims": []}))?;
    if !state.is_object()
        || !state.get("sessions").is_none_or(Value::is_array)
        || !state.get("claims").is_none_or(Value::is_array)
    {
        return Err(error(
            "SessionError",
            "saved session records are invalid; repair the session store before continuing",
        ));
    }
    let sessions = state
        .get("sessions")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    for session in sessions {
        if !session.is_object()
            || ["id", "project", "day", "started", "ended"]
                .iter()
                .any(|key| !field(session, key).is_some_and(Value::is_string))
            || text(field(session, "id")).is_empty()
            || text(field(session, "project")).is_empty()
            || claim_time(&text(field(session, "started")), *now().offset()).is_none()
            || !canonical_day(&text(field(session, "day")))
            || (!text(field(session, "ended")).is_empty()
                && claim_time(&text(field(session, "ended")), *now().offset()).is_none())
        {
            return Err(error(
                "SessionError",
                "saved session records are invalid; repair the session store before continuing",
            ));
        }
    }
    if let Some((index, key)) = identity_problem(sessions) {
        if sessions[index].get(key).is_none() {
            return Err(error(
                "SessionError",
                "saved session identity is incomplete; repair the session store before continuing",
            ));
        }
        return Err(error("SessionError", "saved session identities are invalid or duplicated; repair the session store before continuing"));
    }
    for claim in state["claims"].as_array().into_iter().flatten() {
        if ["resource", "session", "until"].iter().any(|key| {
            field(claim, key)
                .and_then(Value::as_str)
                .is_none_or(str::is_empty)
        }) || claim_time(&text(field(claim, "until")), *now().offset()).is_none()
        {
            return Err(error(
                "SessionError",
                "saved claims are invalid; repair the session store before continuing",
            ));
        }
    }
    Ok(state)
}

/// Return the zero-based session index and offending key. Legacy sessions
/// have neither field. Check all pairs before checking ID format and reuse.
pub fn identity_problem(sessions: &[Value]) -> Option<(usize, &'static str)> {
    for (i, session) in sessions.iter().enumerate() {
        match (session.get("record_id"), session.get("project_incarnation")) {
            (Some(_), None) => return Some((i, "project_incarnation")),
            (None, Some(_)) => return Some((i, "record_id")),
            _ => {}
        }
    }
    let mut seen = std::collections::BTreeSet::new();
    for (i, session) in sessions.iter().enumerate() {
        if let Some(record) = session.get("record_id") {
            if !valid_identity(record) || !seen.insert(record.as_str()) {
                return Some((i, "record_id"));
            }
        }
    }
    None
}

fn valid_identity(value: &Value) -> bool {
    value.as_str().is_some_and(|value| {
        value.len() == 32
            && value
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    })
}

fn with_lock<T>(root: &Path, f: impl FnOnce() -> Result<T>) -> Result<T> {
    let path = path(root);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    careerbrew_vault::lock::with_lock(&path, f)?
}

fn parse_time(value: &str) -> Option<DateTime<FixedOffset>> {
    careerbrew_vault::clock::aware_at(value)
}

/// `max(at, floor)` as Python: `at` on a tie, so its offset is written.
fn later(at: DateTime<FixedOffset>, floor: DateTime<FixedOffset>) -> DateTime<FixedOffset> {
    if floor > at {
        floor
    } else {
        at
    }
}

/// Resolve a legacy claim timestamp in the same fixed offset as the current clock.
pub fn claim_time(value: &str, offset: FixedOffset) -> Option<DateTime<FixedOffset>> {
    let (naive, own) = careerbrew_vault::clock::parse(value).ok()?;
    naive.and_local_timezone(own.unwrap_or(offset)).single()
}

/// `HH:MM` of a saved time, as Python's `value[11:16]`: it counts characters
/// and never fails. The shared reader takes texts that are too short for a
/// byte slice, or that have a wider character as the separator.
pub fn clock_of(value: &str) -> String {
    value.chars().skip(11).take(5).collect()
}

fn valid_claim(claim: &Value, at: DateTime<FixedOffset>) -> bool {
    field(claim, "until")
        .and_then(Value::as_str)
        .and_then(|value| claim_time(value, *at.offset()))
        .is_some_and(|until| until > at)
}

fn prune(root: &Path, state: &mut Value) -> Result<()> {
    let at = now();
    let open = state["sessions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|session| text(field(session, "ended")).is_empty())
        .map(|session| text(field(session, "id")))
        .collect::<std::collections::BTreeSet<_>>();
    state["claims"] = Value::Array(
        state["claims"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|claim| valid_claim(claim, at) && open.contains(&text(field(claim, "session"))))
            .cloned()
            .collect(),
    );
    let keep = (at - Duration::days(setting(root, "agent_keep_days", 7)?)).date_naive();
    state["sessions"] = Value::Array(
        state["sessions"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|session| {
                text(field(session, "ended")).is_empty()
                    || chrono::NaiveDate::parse_from_str(&text(field(session, "day")), "%Y-%m-%d")
                        .is_ok_and(|day| day >= keep)
            })
            .cloned()
            .collect(),
    );
    Ok(())
}

/// Run a session-state edit under the data root's session-file lock.
/// A callback error discards the edit. Successful edits are pruned and
/// persisted only when the resulting state differs from the loaded state.
pub fn changing<T>(root: &Path, f: impl FnOnce(&mut Value) -> Result<T>) -> Result<T> {
    with_lock(root, || {
        let mut state = load(root)?;
        // Python adds a missing list on load, so that alone is no change.
        if let Some(map) = state.as_object_mut() {
            for key in ["sessions", "claims"] {
                map.entry(key).or_insert_with(|| json!([]));
            }
        }
        let before = state.clone();
        let out = f(&mut state)?;
        prune(root, &mut state)?;
        if state != before {
            write_json(root, PATH, &state)?;
        }
        Ok(out)
    })
}

pub fn session_state(session: &Value, day: chrono::NaiveDate) -> &'static str {
    if !text(field(session, "ended")).is_empty() {
        "ended"
    } else if text(field(session, "day")) == day.format("%Y-%m-%d").to_string() {
        "live"
    } else {
        "stale"
    }
}

pub fn find<'a>(state: &'a Value, target: &str, open_only: bool) -> Option<&'a Value> {
    let rows = state["sessions"]
        .as_array()
        .into_iter()
        .flatten()
        .rev()
        .filter(|session| !open_only || text(field(session, "ended")).is_empty());
    let mut project_match = None;
    for session in rows {
        if text(field(session, "id")) == target {
            return Some(session);
        }
        if project_match.is_none() && text(field(session, "project")) == target {
            project_match = Some(session);
        }
    }
    project_match
}

/// What to add to "no open session": the live session of the target's
/// project when an ended record names it, else the caller's own live session
/// (`own` holds its ids), else every live session. `names` adds the projects.
pub fn live_hint(state: &Value, target: &str, own: &[String], names: bool) -> String {
    let day = today();
    let rows: Vec<&Value> = state["sessions"].as_array().into_iter().flatten().collect();
    let live: Vec<&Value> = rows
        .iter()
        .copied()
        // Only well formed ids are printed; the empty id is not one.
        .filter(|row| {
            session_state(row, day) == "live" && check_id(&text(field(row, "id"))).is_ok()
        })
        .collect();
    let shown = |row: &Value| {
        let id = text(field(row, "id"));
        if names {
            format!("{id} ({})", text(field(row, "project")))
        } else {
            id
        }
    };
    let ended = rows
        .iter()
        .rev()
        .find(|row| text(field(row, "id")) == target);
    if let Some(row) = ended.and_then(|ended| {
        live.iter().rev().find(|row| {
            field(row, "project") == field(ended, "project")
                && field(row, "project_incarnation") == field(ended, "project_incarnation")
        })
    }) {
        return format!("; the live session of its project is {}", shown(row));
    }
    if let Some(row) = live
        .iter()
        .rev()
        .find(|row| own.contains(&text(field(row, "id"))))
    {
        return format!("; this session's open session is {}", shown(row));
    }
    if live.is_empty() {
        return String::new();
    }
    let all: Vec<String> = live.iter().map(|row| shown(row)).collect();
    format!("; live today: {}", all.join(", "))
}

fn must<'a>(state: &'a Value, target: &str) -> Result<&'a Value> {
    find(state, target, true).ok_or_else(|| {
        let hint = live_hint(state, target, &crate::app::calling(), false);
        error("SessionError", format!("no open session {target:?}: open one with `careerbrew work session open <project> --id <session id>` (careerbrew work session list shows them){hint}"))
    })
}

fn quiet(record: &Value) -> bool {
    field(record, "quiet_until")
        .and_then(Value::as_str)
        .and_then(|value| chrono::NaiveDate::parse_from_str(value, "%Y-%m-%d").ok())
        .is_some_and(|until| today() < until)
}

pub fn live(root: &Path, target: &str) -> Result<Value> {
    let state = load(root)?;
    let session = must(&state, target)?.clone();
    if session_state(&session, today()) != "live" {
        return Err(error("SessionError", format!("session {} was opened on {}: end it (careerbrew work session end {}) and open today's", text(field(&session, "id")), text(field(&session, "day")), text(field(&session, "id")))));
    }
    let every = projects::load(root)?;
    let record = every
        .get(text(field(&session, "project")))
        .ok_or_else(|| error("SessionError", "unknown project"))?;
    if quiet(record) {
        return Err(error(
            "SessionError",
            "this project is quiet until its saved date; clear --quiet-until to resume it",
        ));
    }
    Ok(session)
}

/// `YYYY-MM-DD` with both zeros: chrono also reads `2026-10-7`.
fn canonical_day(day: &str) -> bool {
    // Python has no year 0000 and no signed year.
    day.len() == 10
        && !day.starts_with("0000")
        && chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d")
            .is_ok_and(|parsed| parsed.format("%Y-%m-%d").to_string() == day)
}

fn load_loops(root: &Path) -> Result<Value> {
    let invalid = || {
        error(
            "WatchError",
            "saved loop records are invalid; repair the loop store before continuing",
        )
    };
    let mut state = read_json(root, "day/loops.json", json!({}))?;
    let object = state.as_object_mut().ok_or_else(invalid)?;
    let passes = object.entry("passes").or_insert_with(|| json!([]));
    if !passes.is_array() {
        return Err(invalid());
    }
    let inputs = object.entry("inputs").or_insert_with(|| json!({}));
    if !inputs.is_object() {
        return Err(invalid());
    }
    let loops = object
        .entry("loops")
        .or_insert_with(|| json!([]))
        .as_array()
        .ok_or_else(invalid)?;
    let zone = *now().offset();
    for row in loops {
        let get = |key| field(row, key).and_then(Value::as_str).ok_or_else(invalid);
        let kind = get("kind")?;
        let stopped = get("stopped")?;
        get("step")?;
        if get("id")?.is_empty()
            || ![
                "watch",
                "live-feed",
                "day-watcher",
                "cron",
                "monitor",
                "agent",
                "session",
            ]
            .contains(&kind)
            || NaiveDate::parse_from_str(get("day")?, "%Y-%m-%d").is_err()
            || claim_time(get("started")?, zone).is_none()
            || (!stopped.is_empty() && claim_time(stopped, zone).is_none())
        {
            return Err(invalid());
        }
    }
    Ok(state)
}

fn validate_loop_state(state: &Value, id: &str, record: &str) -> Result<()> {
    let running = state["loops"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|row| text(field(row, "stopped")).is_empty() && text(field(row, "id")) == id)
        .cloned()
        .collect::<Vec<_>>();
    if running.iter().any(|row| {
        text(field(row, "kind")) != "session" || text(field(row, "session_record")) != record
    }) {
        return Err(error("WatchError", "session loop id conflicts with another running loop; resolve that loop before continuing"));
    }
    Ok(())
}

fn loop_stamp() -> String {
    now().format("%Y-%m-%dT%H:%M%:z").to_string()
}

fn commit_session_loop(
    root: &Path,
    id: &str,
    record: &str,
    before: &Value,
    state: &Value,
    loops: &mut Value,
) -> Result<bool> {
    if state != before {
        write_json(root, PATH, state)?;
    }
    let running = loops["loops"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|row| text(field(row, "stopped")).is_empty() && text(field(row, "id")) == id)
        .cloned()
        .collect::<Vec<_>>();
    if !running.is_empty() {
        return Ok(false);
    }
    loops["loops"].as_array_mut().expect("loops").push(json!({
        "kind": "session", "id": id, "step": "", "day": today().format("%Y-%m-%d").to_string(),
        "started": loop_stamp(), "stopped": "", "session_record": record,
    }));
    write_json(root, "day/loops.json", loops)?;
    Ok(true)
}

pub fn open_session_with_loop(root: &Path, project: &str, ident: &str) -> Result<(Value, bool)> {
    open_with(root, project, ident, projects::new_identity)
}

/// `open_session_with_loop`, with the source of a new project identity.
fn open_with(
    root: &Path,
    project: &str,
    ident: &str,
    fresh: fn() -> String,
) -> Result<(Value, bool)> {
    let project = project.trim();
    let every = projects::load(root)?;
    if every.get(project).is_none() {
        return Err(error("SessionError", "unknown project: add it first with `careerbrew work project add <name>` (careerbrew work project list shows them)"));
    }
    let ident = if ident.is_empty() {
        String::new()
    } else {
        check_id(ident)?
    };
    let cap = setting(root, "work_session_cap", 3)?;
    projects::with_lock(root, || {
        with_lock(root, || {
            let loop_lock = careerbrew_vault::lock::lock_path(&root.join("day/loops.json"));
            let _loops = careerbrew_vault::lock::acquire_exact(&loop_lock)?;
            let mut loops = load_loops(root)?;
            let (record, every, migrated) = projects::prepare_session_record(root, project, fresh)?;
            if projects::status_fields(&record)["status"] == "inactive" {
                return Err(error("SessionError", "this project is inactive; resume it with careerbrew work project activate <name> (or careerbrew work project unarchive <name>)"));
            }
            let incarnation = text(field(&record, "incarnation_id"));
            if every
                .as_object()
                .into_iter()
                .flatten()
                .filter(|(_, row)| {
                    field(row, "incarnation_id") == Some(&json!(incarnation.clone()))
                })
                .count()
                != 1
            {
                return Err(error("SessionError", "saved project identity is ambiguous; repair the project record before opening a session"));
            }
            if quiet(&record) {
                return Err(error(
                    "SessionError",
                    "this project is quiet until its saved date; clear --quiet-until to resume it",
                ));
            }
            let mut state = load(root)?;
            let before = state.clone();
            state
                .as_object_mut()
                .expect("session state")
                .entry("quiet_receipts")
                .or_insert_with(|| json!({}));
            let day = today();
            if let Some(ambiguous) =
                state["sessions"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|session| {
                        text(field(session, "project")) == project
                            && text(field(session, "id")) != EMPTY_ID
                            && session_state(session, day) == "live"
                            && text(field(session, "project_incarnation")) != incarnation
                    })
            {
                return Err(error("SessionError", format!("an older or unverified session is still live; record its handoff and end it with careerbrew work session end {} before opening another", text(field(ambiguous, "id")))));
            }
            let mine = state["sessions"]
                .as_array()
                .into_iter()
                .flatten()
                .rev()
                .find(|session| {
                    text(field(session, "project")) == project
                        && text(field(session, "id")) != EMPTY_ID
                        && session_state(session, day) == "live"
                })
                .cloned();
            let mut got = if let Some(existing) = &mine {
                if !ident.is_empty() && ident != text(field(existing, "id")) {
                    let old = text(field(existing, "id"));
                    return Err(error("SessionError", format!("this project already has a live session today, {old}: send its work there (one session per project, reused all day). If that session cannot respond, record its status and next step with careerbrew work session handoff {old} \"<status and next step>\", then run careerbrew work session end {old} and open the new session")));
                }
                let mut got = existing.clone();
                got["reused"] = json!(true);
                got
            } else {
                if ident.is_empty() {
                    return Err(error("SessionError", "no live session for this project yet: pass --id <session id> (the agent tool's own id for the new session)"));
                }
                if state["sessions"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|session| {
                        text(field(session, "id")) == ident
                            && text(field(session, "ended")).is_empty()
                    })
                {
                    return Err(error("SessionError", format!("session id {ident} already belongs to another open session: each project gets its own session (careerbrew work session list shows it)")));
                }
                let live_count = state["sessions"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|session| {
                        session_state(session, day) == "live"
                            && text(field(session, "id")) != EMPTY_ID
                    })
                    .count() as i64;
                if live_count >= cap {
                    return Err(error("SessionError", format!("{live_count} of {cap} sessions are live (work_session_cap): end one first (careerbrew work session handoff <id> \"<text>\", then careerbrew work session end <id>), or raise the cap: careerbrew config set work_session_cap <n>")));
                }
                let record_id = uuid::Uuid::new_v4().simple().to_string();
                if state["sessions"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|session| text(field(session, "record_id")) == record_id)
                {
                    return Err(error(
                        "SessionError",
                        "new session identity is invalid or duplicated; try again",
                    ));
                }
                let row = json!({"id": ident, "record_id": record_id, "project": project, "project_incarnation": incarnation, "day": day.format("%Y-%m-%d").to_string(), "started": now().to_rfc3339_opts(chrono::SecondsFormat::Secs, false), "ended": "", "handoff": "", "handoff_link": "", "handoff_id": ""});
                state["sessions"]
                    .as_array_mut()
                    .expect("sessions")
                    .push(row.clone());
                let mut got = row;
                got["reused"] = json!(false);
                got
            };
            let current_id = text(field(&got, "id"));
            let current_record = text(field(&got, "record_id"));
            let latest = state["sessions"]
                .as_array()
                .into_iter()
                .flatten()
                .rev()
                .find(|session| {
                    text(field(session, "project")) == project
                        && text(field(session, "project_incarnation")) == incarnation
                        && text(field(session, "record_id")) != current_record
                })
                .cloned();
            let legacy_history =
                state["sessions"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|session| {
                        text(field(session, "project")) == project
                            && text(field(session, "record_id")) != current_record
                            && text(field(session, "project_incarnation")).is_empty()
                    });
            let generation = match field(&record, "quiet_generation") {
                Some(value) => {
                    let generation = text(Some(value));
                    if !Regex::new(r"^[0-9a-f]{32}$")
                        .expect("quiet identity")
                        .is_match(&generation)
                    {
                        return Err(error(
                            "SessionError",
                            "saved quiet identity is invalid; set the quiet period again",
                        ));
                    }
                    generation
                }
                None => String::new(),
            };
            let generations = every
                .as_object()
                .into_iter()
                .flatten()
                .map(|(_, row)| text(field(row, "quiet_generation")))
                .filter(|generation| !generation.is_empty())
                .collect::<Vec<_>>();
            if generations
                .iter()
                .collect::<std::collections::BTreeSet<_>>()
                .len()
                != generations.len()
            {
                return Err(error(
                    "SessionError",
                    "saved quiet identities are ambiguous; set the affected quiet periods again",
                ));
            }
            let mut receipts = state["quiet_receipts"]
                .as_object()
                .cloned()
                .ok_or_else(|| {
                    error(
                        "SessionError",
                        "saved quiet receipts are invalid; repair the session record",
                    )
                })?;
            receipts.retain(|key, _| generations.contains(key));
            let quiet_first = !generation.is_empty() && !receipts.contains_key(&generation);
            let current = state["sessions"]
                .as_array_mut()
                .expect("sessions")
                .iter_mut()
                .find(|session| text(field(session, "record_id")) == current_record)
                .expect("current session");
            let refresh_brief = current.get("opening_brief").is_none() || quiet_first;
            if current.get("opening_brief").is_none() {
                let brief = if quiet_first {
                    latest
                        .as_ref()
                        .filter(|row| text(field(row, "id")) != current_id)
                        .map(|row| text(field(row, "handoff")))
                        .unwrap_or_default()
                } else {
                    let yesterday = day - Duration::days(1);
                    latest
                        .as_ref()
                        .filter(|row| {
                            text(field(row, "day")) == yesterday.format("%Y-%m-%d").to_string()
                        })
                        .map(|row| text(field(row, "handoff")))
                        .unwrap_or_default()
                };
                current["opening_brief"] = json!(brief);
                if (legacy_history && latest.is_none())
                    || (generation.is_empty()
                        && (!text(field(&record, "quiet_until")).is_empty()
                            || !text(field(&record, "quiet_resumed")).is_empty()))
                {
                    current["opening_brief"] = json!("");
                    current["brief_status"] = json!("legacy-unverified");
                }
            } else if quiet_first {
                current["opening_brief"] = json!(latest
                    .as_ref()
                    .filter(|row| text(field(row, "id")) != current_id)
                    .map(|row| text(field(row, "handoff")))
                    .unwrap_or_default());
            }
            if quiet_first {
                receipts.insert(generation, json!(current_record));
            }
            // Snapshot the decision with this session's opening brief, also on quiet return.
            if refresh_brief {
                let goal = latest
                    .as_ref()
                    .filter(|row| row["handoff"] == current["opening_brief"])
                    .and_then(|row| row["handoff_goal"].as_bool());
                if let Some(goal) = goal {
                    current["opening_goal"] = json!(goal);
                } else if let Some(row) = current.as_object_mut() {
                    row.remove("opening_goal");
                }
            }
            if let Some(goal) = current.get("opening_goal") {
                got["opening_goal"] = goal.clone();
            } else if let Some(row) = got.as_object_mut() {
                row.remove("opening_goal");
            }
            got["brief"] = current["opening_brief"].clone();
            if let Some(status) = current.get("brief_status") {
                got["brief_status"] = status.clone();
            }
            state["quiet_receipts"] = Value::Object(receipts);
            prune(root, &mut state)?;
            validate_loop_state(&loops, &current_id, &current_record)?;
            if migrated {
                projects::save(root, &every)?;
            }
            let loop_added = commit_session_loop(
                root,
                &current_id,
                &current_record,
                &before,
                &state,
                &mut loops,
            )?;
            Ok((got, loop_added))
        })
    })
}

pub fn open_session(root: &Path, project: &str, ident: &str) -> Result<Value> {
    open_session_with_loop(root, project, ident).map(|(session, _)| session)
}

/// Minutes between the heartbeats of an always-on session's watch (#144).
pub const HEARTBEAT_MINUTES: i64 = 30;

/// Save the `--always-on` flag on the open session `target`, or with `set`
/// false only read it. The flag stays until the session ends.
pub fn always_on(root: &Path, target: &str, set: bool) -> Result<bool> {
    let flag = |row: &Value| field(row, "always_on") == Some(&Value::Bool(true));
    if !set {
        return Ok(flag(must(&load(root)?, target)?));
    }
    changing(root, |state| {
        let session = must(state, target)?.clone();
        let current = state["sessions"]
            .as_array_mut()
            .expect("sessions")
            .iter_mut()
            .rev()
            .find(|row| **row == session)
            .expect("session");
        current["always_on"] = json!(true);
        Ok(true)
    })
}

pub fn resource(value: &str) -> Result<String> {
    let raw = value;
    let value = value.trim();
    if value.starts_with("pr:") {
        let pattern = Regex::new(r"^pr:([A-Za-z0-9_.-]+)/([A-Za-z0-9_.-]+)#([1-9][0-9]*)$")
            .expect("pr resource");
        let Some(parts) = pattern.captures(value) else {
            return Err(error(
                "SessionError",
                "a PR claim is pr:owner/repo#number, with no whitespace or leading zeroes",
            ));
        };
        if raw != value
            || value.len() > 200
            || [".".into(), "..".into()].contains(&parts[1].to_owned())
            || [".".into(), "..".into()].contains(&parts[2].to_owned())
        {
            return Err(error(
                "SessionError",
                "a PR claim is pr:owner/repo#number, with no whitespace or leading zeroes",
            ));
        }
        return Ok(format!(
            "pr:{}/{}#{}",
            parts[1].to_lowercase(),
            parts[2].to_lowercase(),
            &parts[3]
        ));
    }
    if !Regex::new(r"^(browser|slack-draft|file|checkout):\S+$")
        .expect("resource")
        .is_match(value)
        || value.len() > 200
    {
        return Err(error("SessionError", format!("claim {:?}: name it like a step's `uses:` entry, <kind>:<name> with kind browser, slack-draft, file, checkout (a thread's reply draft is slack-draft:<channel>/<ts>)", careerbrew_projects::chars(value, 40))));
    }
    Ok(value.to_owned())
}

fn held(state: &Value, resource: &str) -> Option<Value> {
    let at = now();
    let open = state["sessions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|session| text(field(session, "ended")).is_empty())
        .map(|session| text(field(session, "id")))
        .collect::<std::collections::BTreeSet<_>>();
    state["claims"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|claim| {
            text(field(claim, "resource")) == resource
                && valid_claim(claim, at)
                && open.contains(&text(field(claim, "session")))
        })
        .cloned()
}

pub fn holder(root: &Path, resource: &str) -> Result<Option<Value>> {
    let resource = crate::sessions::resource(resource)?;
    Ok(held(&load(root)?, &resource))
}

pub fn shown(resource: &str) -> String {
    if std::env::var("CAREERBREW_TEST_BUSINESS").as_deref() == Ok("1") {
        resource.to_owned()
    } else {
        format!("{}:(hidden)", resource.split(':').next().unwrap_or(""))
    }
}

pub fn take(root: &Path, resource: &str, session: &str, minutes: Option<i64>) -> Result<Value> {
    let resource = crate::sessions::resource(resource)?;
    let minutes = minutes.unwrap_or(setting(root, "work_claim_minutes", 30)?);
    if !(1..=480).contains(&minutes) {
        return Err(error(
            "SessionError",
            "--minutes: a claim lasts 1 to 480 minutes",
        ));
    }
    let live_session = live(root, session)?;
    changing(root, |state| {
        let existing = held(state, &resource);
        if let Some(claim) = &existing {
            if text(field(claim, "session")) != text(field(&live_session, "id")) {
                return Err(error("ClaimHeld", format!("{} is claimed by session {} until {}: skip it (the claim ends when that session releases it, ends, or at that time)", shown(&resource), text(field(claim, "session")), clock_of(&text(field(claim, "until"))))));
            }
        }
        state["claims"] = Value::Array(
            state["claims"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|claim| text(field(claim, "resource")) != resource)
                .cloned()
                .collect(),
        );
        let at = now();
        let row = json!({"resource": resource, "session": text(field(&live_session, "id")), "at": stamp_at(at), "until": stamp_at(at + Duration::minutes(minutes))});
        state["claims"]
            .as_array_mut()
            .expect("claims")
            .push(row.clone());
        let mut got = row;
        got["renewed"] = json!(existing.is_some());
        Ok(got)
    })
}

pub fn release(root: &Path, resource: &str, session: &str) -> Result<bool> {
    let resource = crate::sessions::resource(resource)?;
    let session = check_id(session)?;
    changing(root, |state| {
        let before = state["claims"].as_array().map_or(0, Vec::len);
        state["claims"] = Value::Array(
            state["claims"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|claim| {
                    !(text(field(claim, "resource")) == resource
                        && text(field(claim, "session")) == session)
                })
                .cloned()
                .collect(),
        );
        Ok(state["claims"].as_array().map_or(0, Vec::len) < before)
    })
}

pub fn claims(root: &Path) -> Result<Vec<Value>> {
    let mut state = load(root)?;
    prune(root, &mut state)?;
    Ok(state["claims"].as_array().cloned().unwrap_or_default())
}

/// The lines a handoff carries (#50); a brief takes the first four.
pub const HANDOFF_LINES: [&str; 6] = [
    "Theory",
    "Metric",
    "Pivot",
    "Ambition",
    "Now",
    "Pivot reached",
];

/// The goal contract that `work session open` prints (#40): line 1 of a
/// brief and the four lines under it.
pub const GOAL_CONTRACT: &str = "goal contract (start each brief with these lines, filled in):\n\
/goal <end state>, each item as a link and how to check it\n\
Theory: <the hypothesis this work proves>\n\
Metric: start <value>, goal <value>, command <what prints the value>\n\
Pivot: <the number that changes the approach, not one more retry>\n\
Ambition: <the goal beyond this goal>\n";

/// Check raw handoff lines before storage. Older briefs have only sentence boundaries.
pub fn has_goal_line(brief: &str) -> bool {
    brief.split(['\n', '.', '!', '?', ';']).any(|sentence| {
        let mut words = sentence.split_whitespace();
        words.next() == Some("/goal")
            && words.next().is_some_and(|word| {
                !HANDOFF_LINES.iter().any(|label| {
                    word.strip_suffix(':')
                        .is_some_and(|s| s.eq_ignore_ascii_case(label))
                })
            })
    })
}

/// The most characters of one handoff, contract lines included.
pub const HANDOFF_MAX: usize = 1000;

/// Where each contract line starts, and whether it says something. A value
/// ends at the next label. No value, or its `<placeholder>`, says nothing.
fn contract_starts(text: &str) -> Vec<(usize, &'static str, bool)> {
    let pattern = format!(r"(?i)(?:^|\s)({}):", HANDOFF_LINES.join("|"));
    let regex = Regex::new(&pattern).expect("contract labels");
    let found: Vec<_> = regex.captures_iter(text).collect();
    let mut starts = Vec::new();
    for (index, capture) in found.iter().enumerate() {
        let label = capture.get(1).expect("label");
        let name = HANDOFF_LINES
            .iter()
            .find(|name| name.eq_ignore_ascii_case(label.as_str()))
            .expect("known label");
        let end = found
            .get(index + 1)
            .and_then(|next| next.get(0))
            .map_or(text.len(), |next| next.start());
        let value = text[label.end() + 1..end].trim();
        let filled = !value.is_empty() && !value.starts_with('<');
        starts.push((label.start(), *name, filled));
    }
    starts
}

/// The contract lines that `text` does not fill in.
pub fn contract_missing(text: &str) -> Vec<&'static str> {
    let found = contract_starts(text);
    HANDOFF_LINES
        .into_iter()
        .filter(|name| {
            !found
                .iter()
                .any(|(_, label, filled)| label == name && *filled)
        })
        .collect()
}

/// Where the contract begins in the one-line form of `raw`. A contract has two
/// different labels, or a label at the start of a line. One label word inside
/// a sentence is not a contract.
pub fn contract_start(raw: &str) -> Option<usize> {
    let line = crate::one_line(raw);
    let starts = contract_starts(&line);
    let (first, name, _) = *starts.first()?;
    // Where the first line that opens with a label starts in `line`.
    let lines: Vec<&str> = raw.lines().collect();
    let own_line = lines.iter().position(|text| {
        contract_starts(text.trim_start())
            .first()
            .is_some_and(|(at, _, _)| *at == 0)
    });
    let own_line = own_line.map(|at| {
        let before = crate::one_line(&lines[..at].join("\n")).len();
        // A space joins the label to the text before it.
        if before == 0 {
            0
        } else {
            before + 1
        }
    });
    if starts.iter().any(|(_, other, _)| *other != name) {
        // A label word in a sentence comes before the contract: it opens no
        // line, follows no sentence end, and the labels from it on are out of
        // their order.
        let order = |name: &str| HANDOFF_LINES.iter().position(|label| *label == name);
        let begins = |index: usize| {
            let before = line[..starts[index].0].trim_end();
            before.is_empty()
                || own_line == Some(starts[index].0)
                || before.ends_with(['.', '!', '?', ';'])
                || starts[index..]
                    .windows(2)
                    .all(|pair| order(pair[0].1) < order(pair[1].1))
        };
        let at = (0..starts.len()).find(|index| begins(*index));
        return Some(at.map_or(first, |index| starts[index].0));
    }
    own_line
}

/// The part of a handoff before its contract, on one line: what the day's
/// handoff item holds. A text that starts with its contract stays whole.
pub fn status_part(raw: &str) -> String {
    let line = crate::one_line(raw);
    let end = contract_start(raw).unwrap_or(line.len());
    let status = line[..end].trim_end();
    if status.is_empty() {
        line
    } else {
        status.to_owned()
    }
}

pub fn write_handoff(root: &Path, target: &str, handoff_text: &str, link: &str) -> Result<Value> {
    write_handoff_with_start(root, target, handoff_text, link, None, false)
}

pub fn write_handoff_with_start(
    root: &Path,
    target: &str,
    handoff_text: &str,
    link: &str,
    actual: Option<(&str, &str)>,
    page_stale: bool,
) -> Result<Value> {
    let goal = has_goal_line(handoff_text);
    let status = status_part(handoff_text);
    let handoff_text = crate::one_line(handoff_text);
    if handoff_text.is_empty() {
        return Err(error(
            "SessionError",
            "the handoff is empty: say in one line where the project stands and the next step",
        ));
    }
    if !link.is_empty() && !(link.starts_with("https://") || link.starts_with("http://")) {
        return Err(error("SessionError", "--link must be a full http(s) URL"));
    }
    if handoff_text.chars().count() > HANDOFF_MAX {
        return Err(error(
            "SessionError",
            "keep the handoff short: at most 1000 characters",
        ));
    }
    changing(root, |state| {
        let session = must(state, target)?.clone();
        let project = text(field(&session, "project"));
        let item_text = format!("{project}: {status}");
        let item_id = format!(
            "h-{}",
            &crate::digest(&format!("projects\n{item_text}"))[..8]
        );
        let day = today();
        let relative = format!("day/handoff-{}.json", day.format("%Y-%m-%d"));
        let handoff_path = root.join(&relative);
        if let Some(parent) = handoff_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        careerbrew_vault::lock::with_lock(&handoff_path, || -> Result<()> {
            let mut day_state = read_json(
                root,
                &relative,
                json!({"day": day.format("%Y-%m-%d").to_string(), "items": []}),
            )?;
            let old_id = text(field(&session, "handoff_id"));
            let mut items = day_state["items"].as_array().cloned().unwrap_or_default();
            items.retain(|item| {
                text(field(item, "id")) != item_id && text(field(item, "id")) != old_id
            });
            let mut item = json!({"id": item_id, "section": "projects", "text": item_text});
            if !link.is_empty() {
                item["link"] = json!(link);
            }
            items.push(item);
            day_state["items"] = json!(items);
            write_json(root, &relative, &day_state)
        })??;
        let current = state["sessions"]
            .as_array_mut()
            .expect("sessions")
            .iter_mut()
            .rev()
            .find(|row| **row == session)
            .expect("session");
        if let Some((model, effort)) = actual {
            current["session_start_actual"] = json!({"model": model, "effort": effort});
        }
        // Keep the one-line handoff format. Only record a boundary lost in flattening.
        if goal != has_goal_line(&handoff_text) {
            current["handoff_goal"] = json!(goal);
        } else if let Some(row) = current.as_object_mut() {
            row.remove("handoff_goal");
        }
        current["handoff"] = json!(handoff_text);
        current["handoff_link"] = json!(link);
        current["handoff_id"] = json!(item_id);
        let mut at = now();
        if let Some(requested) = field(current, "wrap_requested_at")
            .and_then(Value::as_str)
            .and_then(|stamp| claim_time(stamp, *at.offset()))
        {
            at = later(at, requested + Duration::microseconds(1));
        }
        current["handoff_at"] = json!(micro_stamp(at));
        if page_stale {
            current["page_stale"] = json!(true);
        } else if let Some(row) = current.as_object_mut() {
            row.remove("page_stale");
        }
        Ok(current.clone())
    })
}

/// A handoff saved over a stale coach page (#199) keeps its text but never
/// counts as current, so neither `end` nor the sweep archives the session.
pub fn fresh_handoff(session: &Value) -> bool {
    if text(field(session, "handoff")).is_empty() || session["page_stale"] == true {
        return false;
    }
    let Some(requested) = field(session, "wrap_requested_at").and_then(Value::as_str) else {
        return true;
    };
    let Some(written) = field(session, "handoff_at")
        .and_then(Value::as_str)
        .and_then(parse_time)
    else {
        return false;
    };
    let Some(requested) = parse_time(requested) else {
        return false;
    };
    written > requested
}

pub fn request_wrap(root: &Path, request_id: &str) -> Result<Vec<String>> {
    if !path(root).exists() {
        return Ok(Vec::new());
    }
    changing(root, |state| {
        let mut requested_ids = Vec::new();
        let sessions = state.get_mut("sessions").and_then(Value::as_array_mut);
        for session in sessions.into_iter().flatten() {
            if !text(field(session, "ended")).is_empty()
                || (!text(field(session, "wrap_requested_at")).is_empty()
                    && (request_id.is_empty()
                        || text(field(session, "wrap_request_id")) == request_id))
            {
                continue;
            }
            let mut at = now();
            if let Some(prior) = field(session, "handoff_at")
                .and_then(Value::as_str)
                .and_then(parse_time)
            {
                at = later(at, prior + Duration::microseconds(1));
            }
            session["wrap_requested_at"] = json!(micro_stamp(at));
            session["wrap_request_id"] = json!(request_id);
            requested_ids.push(text(field(session, "id")));
        }
        Ok(requested_ids)
    })
}

/// An open session with no handoff that the owner archived in the app (#60).
pub fn handoff_missing(session: &Value, archived: &std::collections::BTreeSet<String>) -> bool {
    text(field(session, "ended")).is_empty()
        && text(field(session, "handoff")).is_empty()
        && archived.contains(&text(field(session, "id")))
}

/// The ids of those sessions.
pub fn unsaved(root: &Path) -> Result<Vec<String>> {
    let archived = crate::app::archived();
    Ok(load(root)?["sessions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|session| handoff_missing(session, &archived))
        .map(|session| text(field(session, "id")))
        .collect())
}

/// What the wrap-up says about one of them. It names the id only.
pub fn rebuild_line(id: &str) -> String {
    format!("handoff missing: session {id} was archived in the app without one; rebuild its plan from the session transcript, then careerbrew work session handoff {id} \"<where it stands; the next step>\"")
}

/// `work.sessions.sweep`, the start of a day (issue #47): archive each
/// earlier-day session that wrote its handoff and may not still run, and name
/// the other earlier-day ones. Returns the ended ids, then the stale ids.
pub fn sweep(root: &Path) -> Result<(Vec<String>, Vec<String>)> {
    let (mut ended, mut stale) = (Vec::new(), Vec::new());
    if !path(root).exists() {
        return Ok((ended, stale));
    }
    changing(root, |state| {
        let day = today();
        let running = crate::agents::runs(root)?
            .iter()
            .filter(|run| matches!(text(field(run, "status")).as_str(), "running" | "quiet"))
            .map(|run| text(field(run, "run")))
            .collect::<std::collections::BTreeSet<_>>();
        let claimed = state["claims"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|claim| text(field(claim, "session")))
            .collect::<std::collections::BTreeSet<_>>();
        let rows = state["sessions"].as_array().cloned().unwrap_or_default();
        for session in rows {
            if session_state(&session, day) != "stale" {
                continue;
            }
            let id = text(field(&session, "id"));
            if !fresh_handoff(&session) || running.contains(&id) || claimed.contains(&id) {
                stale.push(id);
                continue;
            }
            let record = text(field(&session, "record_id"));
            // With no loop store there is no loop to stop, and Python writes none.
            if !record.is_empty()
                && root.join("day/loops.json").exists()
                && stop_loop(root, &id, &record).is_err()
            {
                stale.push(id);
                continue;
            }
            for row in state["sessions"].as_array_mut().into_iter().flatten() {
                if text(field(row, "id")) == id && text(field(row, "ended")).is_empty() {
                    row["ended"] = json!(stamp());
                }
            }
            ended.push(id);
        }
        Ok(())
    })?;
    Ok((ended, stale))
}

fn stop_loop(root: &Path, id: &str, record: &str) -> Result<()> {
    let path = root.join("day/loops.json");
    careerbrew_vault::lock::with_lock(&path, || -> Result<()> {
        let mut state = load_loops(root)?;
        let rows = state["loops"].as_array_mut().ok_or_else(|| error(
            "SessionError", "session loop records cannot be verified; repair the loop store before ending the session",
        ))?;
        for row in rows {
            if text(field(row, "id")) == id
                && text(field(row, "stopped")).is_empty()
                && text(field(row, "kind")) == "session"
                && text(field(row, "session_record")) == record
            {
                row["stopped"] = json!(loop_stamp());
            }
        }
        write_json(root, "day/loops.json", &state)
    })??;
    Ok(())
}

pub fn end(root: &Path, target: &str, every: bool) -> Result<Value> {
    end_except(root, target, every, None)
}

/// `end`, where `--all` leaves the sessions of the project `keep` open.
pub fn end_except(root: &Path, target: &str, every: bool, keep: Option<&str>) -> Result<Value> {
    changing(root, |state| {
        let rows = if every {
            state["sessions"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|row| text(field(row, "ended")).is_empty())
                // #49: a saved empty id never holds up `--all`; `end local_` still works.
                .filter(|row| text(field(row, "id")) != EMPTY_ID || fresh_handoff(row))
                .filter(|row| Some(text(field(row, "project")).as_str()) != keep)
                .cloned()
                .collect::<Vec<_>>()
        } else {
            vec![must(state, target)?.clone()]
        };
        let mut ended = Vec::new();
        let mut missing = Vec::new();
        for session in rows {
            if !fresh_handoff(&session) {
                missing.push(session);
                continue;
            }
            if !text(field(&session, "record_id")).is_empty() {
                stop_loop(
                    root,
                    &text(field(&session, "id")),
                    &text(field(&session, "record_id")),
                ).map_err(|_| error(
                    "SessionError",
                    "session loop records cannot be verified; repair the loop store before ending the session",
                ))?;
            }
            let current = {
                let current = state["sessions"]
                    .as_array_mut()
                    .expect("sessions")
                    .iter_mut()
                    .rev()
                    .find(|row| **row == session)
                    .expect("session");
                current["ended"] = json!(now().to_rfc3339_opts(chrono::SecondsFormat::Secs, false));
                current.clone()
            };
            state["claims"] = Value::Array(
                state["claims"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|claim| text(field(claim, "session")) != text(field(&session, "id")))
                    .cloned()
                    .collect(),
            );
            ended.push(current);
        }
        Ok(json!({"ended": ended, "missing": missing}))
    })
}

pub fn session_states(root: &Path, include_ended: bool) -> Result<Vec<Value>> {
    let mut state = load(root)?;
    prune(root, &mut state)?;
    let day = today();
    Ok(state["sessions"].as_array().into_iter().flatten().rev().filter(|row| include_ended || text(field(row, "ended")).is_empty()).map(|row| {
        json!({"id": text(field(row, "id")), "state": session_state(row, day), "handoff": text(field(row, "handoff"))})
    }).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unchanged_session_edit_keeps_the_saved_bytes() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path();
        // The store reads its root from the environment; a clean runner has none.
        let home = root.join("home");
        let _environment = crate::tests::pinned(
            "2026-11-03T09:00:00+00:00",
            &[
                ("CAREERBREW_HOME", root.as_os_str()),
                ("HOME", home.as_os_str()),
                ("CAREERBREW_ENCRYPT", "off".as_ref()),
                ("CAREERBREW_EVENTS", "off".as_ref()),
            ],
        );
        changing(root, |state| {
            state["test_edit"] = json!(true);
            Ok(())
        })
        .unwrap();
        assert_eq!(load(root).unwrap()["test_edit"], true);
        let unchanged = std::fs::read(root.join(PATH)).unwrap();
        changing(root, |_| Ok(())).unwrap();
        assert_eq!(std::fs::read(root.join(PATH)).unwrap(), unchanged);
    }

    /// A new identity that another project holds is refused, and not saved.
    #[test]
    fn a_new_identity_that_another_project_holds_is_not_saved() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path();
        let home = root.join("home");
        let _environment = crate::tests::pinned(
            "2026-10-27T09:00:00+00:00",
            &[
                ("CAREERBREW_HOME", root.as_os_str()),
                ("HOME", home.as_os_str()),
                ("CAREERBREW_ENCRYPT", "off".as_ref()),
                ("CAREERBREW_EVENTS", "off".as_ref()),
            ],
        );
        let held = "a".repeat(32);
        let saved = format!(
            "projects:\n  billing: {{title: Billing}}\n  ledger: {{incarnation_id: {held}}}\n"
        );
        let path = root.join("work/projects.yaml");
        std::fs::create_dir_all(root.join("work")).unwrap();
        std::fs::write(&path, &saved).unwrap();
        let refused = open_with(root, "billing", "first", || "a".repeat(32)).unwrap_err();
        let refused = format!("{refused:?}");
        assert!(
            refused.contains("saved project identity is ambiguous"),
            "{refused}"
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), saved);
        // A bad quiet identity and a bad loop store refuse the same way.
        let quiet = saved.replace("title: Billing", "quiet_generation: invalid");
        std::fs::write(&path, &quiet).unwrap();
        open_with(root, "billing", "first", || "b".repeat(32)).unwrap_err();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), quiet);
        std::fs::write(&path, &saved).unwrap();
        let loops = root.join("day/loops.json");
        std::fs::create_dir_all(root.join("day")).unwrap();
        std::fs::write(&loops, "[\"synthetic\"]").unwrap();
        open_with(root, "billing", "first", || "b".repeat(32)).unwrap_err();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), saved);
        std::fs::remove_file(&loops).unwrap();
        // An identity of its own is saved with the session.
        open_with(root, "billing", "first", || "b".repeat(32)).unwrap();
        assert!(std::fs::read_to_string(&path)
            .unwrap()
            .contains(&"b".repeat(32)));
    }
}
