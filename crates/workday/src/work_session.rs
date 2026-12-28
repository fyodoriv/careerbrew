//! `work.session` component handler over the public rust-10 session API.

use crate::{emit, field, session_error, text, Result};
use careerbrew_sessions::{agents, sessions};
use chrono::Duration;
use serde_json::{json, Map, Value};
use std::path::Path;

pub const STORY: &str = "US-107";

pub fn check_send_question(root: &Path, question: &str) -> Result<()> {
    if careerbrew_sessions::drafts::send_only(question)
        && crate::read_yaml(root, "settings.yaml", json!({}))?["operator_sends_drafts"] == true
    {
        return Err(session_error("You send saved drafts. See Drafts waiting for you on the work-day page or run careerbrew work session list."));
    }
    Ok(())
}

pub fn waiting_drafts(
    ctx: &careerbrew_vault::transfer::Context,
    now: chrono::DateTime<chrono::FixedOffset>,
    terms: &[String],
) -> Result<Vec<Value>> {
    careerbrew_sessions::drafts::waiting(&ctx.store(), &ctx.root, now, |s| {
        careerbrew_policy::outputs::redact_union(s, terms)
    })
    .map_err(|e| session_error(e.message))
}

/// `waiting_drafts` for a page that only reads.
pub fn peek_drafts(
    ctx: &careerbrew_vault::transfer::Context,
    now: chrono::DateTime<chrono::FixedOffset>,
    terms: &[String],
) -> Result<Vec<Value>> {
    careerbrew_sessions::drafts::peek_waiting(&ctx.store(), &ctx.root, now, |s| {
        careerbrew_policy::outputs::redact_union(s, terms)
    })
    .map_err(|e| session_error(e.message))
}

fn invocation_text(exit: i32, stdout: String) -> Value {
    json!({"exit": exit, "stdout": stdout})
}

fn invocation_json(exit: i32, value: Value) -> Value {
    json!({"exit": exit, "value": value})
}

fn failure(error: &crate::ProjectError) -> Value {
    let exit = if error.class == "ClaimHeld" { 1 } else { 2 };
    invocation_text(exit, format!("error: {} (breaks {STORY})\n", error.message))
}

fn validate_state(root: &Path) -> Result<Value> {
    let state = sessions::load(root).map_err(|error| crate::error(error.class, error.message))?;
    for session in state
        .get("sessions")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let ended = text(field(session, "ended"));
        if !ended.is_empty() && careerbrew_vault::clock::parse(&ended).is_err() {
            return Err(session_error(
                "saved session records are invalid; repair the session store before continuing",
            ));
        }
    }
    for claim in state
        .get("claims")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        if !claim.is_object()
            || ["resource", "session", "until"].iter().any(|key| {
                field(claim, key)
                    .and_then(Value::as_str)
                    .is_none_or(|value| value.is_empty())
            })
            || careerbrew_vault::clock::parse(&text(field(claim, "until"))).is_err()
        {
            return Err(session_error(
                "saved claims are invalid; repair the session store before continuing",
            ));
        }
    }
    if state
        .get("quiet_receipts")
        .is_some_and(|value| !value.is_object())
    {
        return Err(session_error(
            "saved quiet receipts are invalid; repair the session record",
        ));
    }
    Ok(state)
}

pub fn open(root: &Path, project: &str, ident: &str) -> Result<Value> {
    validate_state(root)?;
    let result = sessions::open_session_with_loop(root, project, ident)
        .map_err(|error| crate::error(error.class, error.message));
    match result {
        Ok((session, loop_added)) => {
            if loop_added {
                emit(
                    root,
                    "workday.loop",
                    json!({"status": "added", "kind_owned": false}),
                )?;
            }
            let status = if field(&session, "reused")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                "reused"
            } else {
                "ok"
            };
            emit(
                root,
                "work.session",
                json!({"action": "open", "status": status}),
            )?;
            Ok(session)
        }
        Err(error) => {
            if error.message.contains("sessions are live") {
                let live = sessions::load(root)
                    .ok()
                    .and_then(|state| state.get("sessions").and_then(Value::as_array).cloned())
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|session| sessions::session_state(session, crate::today()) == "live")
                    .count();
                emit(
                    root,
                    "work.session",
                    json!({"action": "open", "status": "refused", "error": "cap", "live": live}),
                )?;
            } else if error.message.contains("already has a live session") {
                emit(
                    root,
                    "work.session",
                    json!({"action": "open", "status": "refused", "error": "one_per_project"}),
                )?;
            }
            Err(error)
        }
    }
}

pub fn open_cli(root: &Path, project: &str, ident: &str, as_json: bool, show: bool) -> Value {
    let started = std::time::Instant::now();
    let session = match open(root, project, ident) {
        Ok(session) => session,
        Err(error) => {
            let ms = started.elapsed().as_millis() as u64;
            if let Err(event_error) = emit(
                root,
                "cli.run",
                json!({"command": "work.session", "status": "fail", "via": "cli", "ms": ms}),
            ) {
                return failure(&event_error);
            }
            return failure(&error);
        }
    };
    if as_json {
        let mut result = json!({
            "id": session["id"],
            "day": session["day"],
            "started": session["started"],
            "reused": session["reused"],
        });
        if let Some(status) = field(&session, "brief_status") {
            result["brief_status"] = status.clone();
        }
        if show && !text(field(&session, "brief")).is_empty() {
            result["brief"] = session["brief"].clone();
        }
        let ms = started.elapsed().as_millis() as u64;
        if let Err(error) = emit(
            root,
            "cli.run",
            json!({"command": "work.session", "status": "ok", "via": "cli", "ms": ms}),
        ) {
            return failure(&error);
        }
        return invocation_json(0, result);
    }
    let reused = field(&session, "reused")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let how = if reused {
        "reused: the project's live session today"
    } else {
        "opened and recorded as a session loop"
    };
    let mut output = format!(
        "session {} {how}; it writes through careerbrew (careerbrew day run --json, `sessions`)\n",
        text(field(&session, "id"))
    );
    if text(field(&session, "brief_status")) == "legacy-unverified" {
        output.push_str("prior session history is unverified; check the session archive, subject to agent_keep_days\n");
    }
    if show && !text(field(&session, "brief")).is_empty() {
        output.push_str(&format!(
            "project handoff: {}\n",
            text(field(&session, "brief"))
        ));
    }
    let ms = started.elapsed().as_millis() as u64;
    if let Err(error) = emit(
        root,
        "cli.run",
        json!({"command": "work.session", "status": "ok", "via": "cli", "ms": ms}),
    ) {
        return failure(&error);
    }
    invocation_text(0, output)
}

pub fn step_of(ident: &str) -> String {
    format!("session:{ident}")
}

pub fn ask(
    root: &Path,
    session: &str,
    question: &str,
    options: &[String],
    pick: &str,
    recheck: &str,
) -> Result<Value> {
    check_send_question(root, question)?;
    let question = careerbrew_projects::projects::with_lock(root, || {
        let live = sessions::live(root, session)
            .map_err(|error| crate::error(error.class, error.message))?;
        crate::questions::add(
            root,
            &step_of(&text(field(&live, "id"))),
            question,
            Some(options),
            pick,
            recheck,
            "agent",
            crate::today(),
        )
    })?;
    emit(
        root,
        "work.session",
        json!({"action": "ask", "status": "ok"}),
    )?;
    Ok(question)
}

pub fn ask_cli(
    root: &Path,
    session: &str,
    question: &str,
    options: &[String],
    pick: &str,
    recheck: &str,
) -> Value {
    match ask(root, session, question, options, pick, recheck) {
        Ok(question) => invocation_text(0, format!(
            "question {} saved for {} ({} recheck); the main session asks it in the one batched ask (careerbrew day question recheck)\n",
            text(field(&question, "id")),
            text(field(&question, "step")),
            crate::questions::kind(&text(field(&question, "recheck")))
        )),
        Err(error) => failure(&error),
    }
}

/// Close the open sessions that the owner archived in the app (#145): the
/// handoff first, then the end. `passed` are the ids the agent names too.
/// The rows hold ids and an action only, never the handoff text.
pub fn close_archived(root: &Path, passed: &[String]) -> Result<Vec<Value>> {
    let mut archived = careerbrew_sessions::app::archived();
    archived.extend(passed.iter().map(|id| id.trim().to_owned()));
    if archived.is_empty() {
        return Ok(Vec::new());
    }
    let state = sessions::load(root).map_err(|error| crate::error(error.class, error.message))?;
    let open = state["sessions"].as_array().into_iter().flatten();
    Ok(open
        .filter(|row| text(field(row, "ended")).is_empty())
        .filter(|row| {
            let id = text(field(row, "id"));
            id != sessions::EMPTY_ID && archived.contains(&id)
        })
        .map(|row| {
            let id = text(field(row, "id"));
            // One broken session does not stop the pass for the others.
            let action = close_one(root, row).unwrap_or("failed");
            json!({"id": id, "action": action})
        })
        .collect())
}

fn close_one(root: &Path, row: &Value) -> Result<&'static str> {
    let id = text(field(row, "id"));
    if !sessions::fresh_handoff(row) {
        // A saved handoff that is not fresh is older than the wrap-up
        // request: it is not written again as new.
        let report = last_report(root, row)?;
        if report.is_empty() {
            crate::questions::add(
                root,
                &step_of(&id),
                &format!("Session {id} was archived with no new report. Where does its work stand, and what is the next step? Record the answer: careerbrew work session handoff {id} \"<answer>\""),
                None,
                "",
                "",
                "careerbrew",
                crate::today(),
            )?;
            return Ok("asked");
        }
        let handoff = format!("Archived in the app; last report: {report}");
        sessions::write_handoff(root, &id, &handoff, "")
            .map_err(|error| crate::error(error.class, error.message))?;
    }
    let ended = sessions::end(root, &id, false)
        .map_err(|error| crate::error(error.class, error.message))?;
    let done = ended["ended"]
        .as_array()
        .is_some_and(|rows| !rows.is_empty());
    if !done {
        return Ok("failed");
    }
    // The handoff answers the question an earlier pass asked.
    for question in crate::questions::open_records(root, crate::today())? {
        if text(field(&question, "step")) == step_of(&id)
            && text(field(&question, "source")) == "careerbrew"
        {
            let ident = text(field(&question, "id"));
            crate::questions::close(root, &ident, "the handoff is saved", crate::today(), None)?;
        }
    }
    Ok("ended")
}

/// The rule in the brief of an always-on session (#144).
pub fn watch_rule(id: &str) -> String {
    format!(
        "always on: keep one background watch with a heartbeat of {} minutes (each beat: careerbrew work agent event <agent> \"heartbeat\" --session {id}); stop only at the operator's wrap-up",
        sessions::HEARTBEAT_MINUTES
    )
}

/// The open always-on sessions with no sign of life (an agent event, a
/// handoff, or the open) for more than two heartbeats. careerbrew names them
/// and does not restart them.
pub fn stuck_always_on(root: &Path) -> Result<Vec<Value>> {
    let state = sessions::load(root).map_err(|error| crate::error(error.class, error.message))?;
    let watched: Vec<&Value> = state["sessions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|row| {
            text(field(row, "ended")).is_empty()
                && field(row, "always_on") == Some(&Value::Bool(true))
                // A handoff that answers a wrap-up request ends the watch.
                && (text(field(row, "wrap_requested_at")).is_empty()
                    || !sessions::fresh_handoff(row))
        })
        .collect();
    if watched.is_empty() {
        return Ok(Vec::new());
    }
    let now = careerbrew_sessions::now();
    let limit = Duration::minutes(2 * sessions::HEARTBEAT_MINUTES);
    let events = agents::load(root).map_err(|error| crate::error(error.class, error.message))?;
    Ok(watched
        .into_iter()
        .filter(|row| {
            let id = text(field(row, "id"));
            let last = events
                .iter()
                .filter(|event| text(field(event, "run")) == id)
                .map(|event| text(field(event, "at")))
                .chain([text(field(row, "started")), text(field(row, "handoff_at"))])
                .filter_map(|stamp| sessions::claim_time(&stamp, *now.offset()))
                .max();
            last.is_none_or(|last| now - last > limit)
        })
        .map(|row| json!({"id": field(row, "id"), "action": "stuck"}))
        .collect())
}

/// The newest line this session sent with `work agent event`. An id can be
/// used again, so older lines and lines of another project do not count; nor
/// does a line from before the wrap-up request.
fn last_report(root: &Path, row: &Value) -> Result<String> {
    let id = text(field(row, "id"));
    let project = text(field(row, "project"));
    let zone = *careerbrew_sessions::now().offset();
    let time = |stamp: String| sessions::claim_time(&stamp, zone);
    let started = time(text(field(row, "started")));
    let requested = time(text(field(row, "wrap_requested_at")));
    let events = agents::load(root).map_err(|error| crate::error(error.class, error.message))?;
    Ok(events
        .iter()
        .filter(|event| text(field(event, "run")) == id)
        .filter(|event| ["", project.as_str()].contains(&text(field(event, "project")).as_str()))
        .filter(|event| {
            time(text(field(event, "at"))).is_some_and(|at| {
                started.is_none_or(|started| at >= started)
                    && requested.is_none_or(|requested| at > requested)
            })
        })
        .filter(|event| !["", "heartbeat"].contains(&text(field(event, "title")).as_str()))
        .max_by_key(|event| text(field(event, "at")))
        .map(|event| text(field(event, "title")))
        .unwrap_or_default())
}

pub fn handoff_cli(root: &Path, target: &str, handoff: &str, link: &str) -> Value {
    let result = sessions::write_handoff(root, target, handoff, link)
        .map_err(|error| crate::error(error.class, error.message));
    match result {
        Ok(session) => {
            if let Err(error) = emit(
                root,
                "work.session",
                json!({"action": "handoff", "status": "ok"}),
            ) {
                return failure(&error);
            }
            invocation_text(0, format!(
                "handoff written for session {} (Project sessions in careerbrew day handoff show); end it: careerbrew work session end {}\n",
                text(field(&session, "id")),
                text(field(&session, "id"))
            ))
        }
        Err(error) => failure(&error),
    }
}

/// `keep` names a project whose sessions `--all` leaves open.
pub fn end_cli(root: &Path, target: &str, every: bool, as_json: bool, keep: Option<&str>) -> Value {
    if target.is_empty() == !every {
        return failure(&session_error(
            "end needs a session id (or its project) or --all",
        ));
    }
    let result = sessions::end_except(root, target, every, keep)
        .map_err(|error| crate::error(error.class, error.message));
    let result = match result {
        Ok(result) => result,
        Err(error) => return failure(&error),
    };
    let ended = result
        .get("ended")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let missing = result
        .get("missing")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if let Err(error) = emit(
        root,
        "work.session",
        json!({
            "action": "end", "status": if missing.is_empty() { "ok" } else { "missing_handoff" },
            "ended": ended.len(), "missing": missing.len(),
        }),
    ) {
        return failure(&error);
    }
    if as_json {
        return invocation_json(
            if missing.is_empty() { 0 } else { 1 },
            json!({
                "ended": ended.iter().map(|row| text(field(row, "id"))).collect::<Vec<_>>(),
                "missing": missing.iter().map(|row| text(field(row, "id"))).collect::<Vec<_>>(),
                "unverified_loops": ended.iter().filter(|row| text(field(row, "record_id")).is_empty()).map(|row| text(field(row, "id"))).collect::<Vec<_>>(),
            }),
        );
    }
    let mut output = String::new();
    for session in &ended {
        output.push_str(&format!(
            "  ended {}: archived with its handoff, claims released\n",
            text(field(session, "id"))
        ));
        if text(field(session, "record_id")).is_empty() {
            output.push_str(&format!("  older loop ownership is unverified: check the host loop, then run careerbrew day loop stop --id {} if it is stopped\n", text(field(session, "id"))));
        }
    }
    for session in &missing {
        let remedy = if text(field(session, "handoff")).is_empty() {
            "write its handoff first"
        } else {
            "write a fresh handoff"
        };
        output.push_str(&format!("  still open {}: {remedy}: careerbrew work session handoff {} \"<where it stands; the next step>\"\n", text(field(session, "id")), text(field(session, "id"))));
    }
    output.push_str(&format!(
        "sessions: {} ended, {} still open without a current handoff\n",
        ended.len(),
        missing.len()
    ));
    invocation_text(if missing.is_empty() { 0 } else { 1 }, output)
}

pub fn public(row: &Value) -> Value {
    let mut out = Map::new();
    out.insert("id".into(), row["id"].clone());
    out.insert(
        "project".into(),
        json!(&crate::digest(&text(field(row, "project")))[..8]),
    );
    for key in [
        "day",
        "started",
        "ended",
        "state",
        "questions",
        "has_handoff",
        "wrap_requested_at",
        "handoff_at",
        "attention",
    ] {
        out.insert(
            key.into(),
            row.get(key).cloned().unwrap_or_else(|| json!("")),
        );
    }
    out.insert(
        "activity".into(),
        row.get("activity")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
            .filter(|(key, _)| key.as_str() != "title")
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect::<Map<_, _>>()
            .into(),
    );
    out.insert(
        "claims".into(),
        json!(row
            .get("claims")
            .and_then(Value::as_array)
            .map_or(0, Vec::len)),
    );
    if row.get("handoff_missing").is_some() {
        out.insert("handoff_missing".into(), json!(true));
    }
    Value::Object(out)
}

/// `sessions.attention`: how much a listing row needs the owner. An open ask, then work in flight,
/// then done (a handoff with nothing newer), else idle.
pub fn attention(row: &Value) -> &'static str {
    if field(row, "questions").and_then(Value::as_u64).unwrap_or(0) > 0 {
        return "now";
    }
    let activity = field(row, "activity").cloned().unwrap_or_else(|| json!({}));
    let at = text(field(&activity, "at"));
    let handoff_at = text(field(row, "handoff_at"));
    let newer = !handoff_at.is_empty() && !at.is_empty() && at > handoff_at;
    let ended = !text(field(row, "ended")).is_empty();
    let claims = field(row, "claims")
        .and_then(Value::as_array)
        .is_some_and(|c| !c.is_empty());
    if !ended && (text(field(&activity, "status")) == "running" || claims || newer) {
        return "working";
    }
    if text(field(row, "pr_state")) == "ready" {
        return "soon";
    }
    if ended
        || field(row, "has_handoff")
            .and_then(Value::as_bool)
            .unwrap_or(false)
    {
        return "done";
    }
    "soon"
}

pub fn listing(root: &Path, include_ended: bool) -> Result<Vec<Value>> {
    let state = validate_state(root)?;
    let claims =
        sessions::claims(root).map_err(|error| crate::error(error.class, error.message))?;
    let runs = agents::runs(root).map_err(|error| crate::error(error.class, error.message))?;
    let open_questions = crate::questions::open_records(root, crate::today())?;
    let keep =
        (crate::now() - Duration::days(crate::setting(root, "agent_keep_days", 7)?)).date_naive();
    listing_rows(
        state["sessions"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default(),
        &claims,
        &runs,
        &open_questions,
        crate::today(),
        keep,
        include_ended,
    )
}

/// Build listing rows from records already read by the caller.
pub fn listing_rows(
    sessions: &[Value],
    claims: &[Value],
    runs: &[Value],
    open_questions: &[Value],
    today: chrono::NaiveDate,
    keep: chrono::NaiveDate,
    include_ended: bool,
) -> Result<Vec<Value>> {
    let archived = careerbrew_sessions::app::archived();
    let mut out = Vec::new();
    for session in sessions.iter().rev() {
        let ended = !text(field(session, "ended")).is_empty();
        if ended && (!include_ended || crate::day(&text(field(session, "day")))? < keep) {
            continue;
        }
        let ident = text(field(session, "id"));
        let run = runs
            .iter()
            .rev()
            .find(|run| text(field(run, "run")) == ident);
        let activity = run.map(|run| json!({"status": run["status"], "at": run["at"], "events": run["events"], "title": run["title"]})).unwrap_or_else(|| json!({"status": "none", "at": "", "events": 0, "title": ""}));
        let mine = claims
            .iter()
            .filter(|claim| text(field(claim, "session")) == ident)
            .map(|claim| json!({"resource": claim["resource"], "until": claim["until"]}))
            .collect::<Vec<_>>();
        let question_count = open_questions
            .iter()
            .filter(|question| text(field(question, "step")) == step_of(&ident))
            .count();
        let mut row = json!({
            "state": sessions::session_state(session, today),
            "activity": activity,
            "claims": mine,
            "questions": question_count,
            "has_handoff": sessions::fresh_handoff(session),
        });
        for key in [
            "id",
            "project",
            "day",
            "started",
            "ended",
            "handoff",
            "handoff_link",
            "wrap_requested_at",
            "handoff_at",
        ] {
            row[key] = session.get(key).cloned().unwrap_or_else(|| json!(""));
        }
        if let Some(actual) = session.get("session_start_actual") {
            row["session_start_actual"] = actual.clone();
        }
        if let Some(state @ ("ready" | "merged")) = session.get("pr_state").and_then(Value::as_str)
        {
            row["pr_state"] = json!(state);
        }
        if sessions::handoff_missing(session, &archived) {
            row["handoff_missing"] = json!(true);
        }
        if session.get("always_on") == Some(&Value::Bool(true)) {
            row["always_on"] = json!(true);
        }
        row["attention"] = json!(attention(&row));
        out.push(row);
    }
    Ok(out)
}

fn session_line(row: &Value, show: bool) -> String {
    let activity = field(row, "activity").cloned().unwrap_or_else(|| json!({}));
    let events = field(&activity, "events")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let last = if events > 0 {
        format!(
            "last event {} at {}",
            text(field(&activity, "status")),
            text(field(&activity, "at"))
                .get(11..16)
                .unwrap_or("")
                .to_owned()
        )
    } else {
        "no event yet".into()
    };
    let handoff = if field(row, "handoff_missing").is_some() {
        "MISSING (archived in the app): rebuild the plan from its transcript"
    } else if field(row, "has_handoff")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        "written"
    } else if !text(field(row, "handoff")).is_empty() {
        "stale or unverified: write a fresh handoff"
    } else {
        "not yet"
    };
    let mut head = format!(
        "  {:<6} {}{}  {last}, {} claim(s), {} open question(s), handoff {handoff}",
        text(field(row, "state")),
        text(field(row, "id")),
        if show {
            format!("  {}", text(field(row, "project")))
        } else {
            String::new()
        },
        row.get("claims")
            .and_then(Value::as_array)
            .map_or(0, Vec::len),
        field(row, "questions").and_then(Value::as_i64).unwrap_or(0),
    );
    if field(row, "always_on").is_some() {
        head.push_str(", always-on");
    }
    if show && !text(field(row, "handoff")).is_empty() {
        head.push_str(&format!("  handoff: {}", text(field(row, "handoff"))));
    }
    head
}

pub fn list_cli(root: &Path, include_ended: bool, as_json: bool, show: bool) -> Value {
    let rows = match listing(root, include_ended) {
        Ok(rows) => rows,
        Err(error) => return failure(&error),
    };
    let cap = match crate::setting(root, "work_session_cap", 3) {
        Ok(cap) => cap,
        Err(error) => return failure(&error),
    };
    if as_json {
        let sessions = if show {
            rows.clone()
        } else {
            rows.iter().map(public).collect::<Vec<_>>()
        };
        return invocation_json(0, json!({"cap": cap, "sessions": sessions}));
    }
    invocation_text(0, listing_text(&rows, cap, show))
}

pub fn listing_text(rows: &[Value], cap: impl std::fmt::Display, show: bool) -> String {
    listing_says(rows, &cap.to_string(), show)
        .iter()
        .map(|say| format!("{say}\n"))
        .collect()
}

/// The texts `session list` says, one per row. A row can hold line breaks, so
/// private terms are hidden in each complete text. `cap` is the saved value.
pub fn listing_says(rows: &[Value], cap: &str, show: bool) -> Vec<String> {
    if rows.is_empty() {
        return vec!["no project sessions: the /work agent opens one per pressing project with careerbrew work session open <project> --id <session id>".into()];
    }
    let mut says: Vec<String> = rows.iter().map(|row| session_line(row, show)).collect();
    let live = rows
        .iter()
        .filter(|row| text(field(row, "state")) == "live")
        .count();
    let stale = rows
        .iter()
        .filter(|row| text(field(row, "state")) == "stale")
        .count();
    let left = if stale > 0 {
        format!(", {stale} left from an earlier day")
    } else {
        String::new()
    };
    says.push(format!("sessions: {live} of {cap} live{left}"));
    if !show {
        says.push("projects and handoffs hidden: stdout is not a terminal and no plugin policy allows agents to read business data".into());
    }
    says
}
