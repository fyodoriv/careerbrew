//! `teacher.py`: one step at a time toward the owner's upcoming goal.
//!
//! The order, the teaching rules, the local-day counting and the predicted
//! feedback follow the Python module line by line. Step timers use the wall
//! clock, as in Python; every other stamp uses the pinned clock.

use crate::seams;
use crate::study;
use crate::{err, field, goals, now_local, now_utc, or, stamp, text, truthy, Ctx, Result};
use careerbrew_policy::vectors::Out;
use careerbrew_vault::canon::Canon;
use chrono::{Duration, SecondsFormat, Utc};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};

pub const HINTS_BEFORE_SOLUTION: usize = 3;
pub const RETRY_DAYS: i64 = 3;
pub const LOW_RATING: i64 = 2;
pub const LOW_TIMES: usize = 2;
pub const LOW_DAYS: i64 = 30;

const LOG: &str = "teach/steps.jsonl";
const STATE: &str = "teach/state.json";
const DRAFTS: &str = "teach/drafts.json";
/// The save time of each draft, by exercise id. `drafts.json` keeps its shape.
pub const DRAFT_TIMES: &str = "teach/draft-times.json";
const FEEDBACK: &str = "teach/feedback.jsonl";
const APPROVALS: &str = "approvals.json";
const APPLICATIONS: &str = "jobs/applications.jsonl";

fn auto(signal: &str) -> &'static str {
    match signal {
        "repeat-mistake" => "applied: exercises now open with a 'watch out' tip for the mistake kinds you make most",
        "stuck-exercise" => "applied: a worked example after two failures, the reference solution after three, and the exercise comes back later",
        "low-confirm" => "applied: the lesson comes back with a worked example",
        "card-leech" => "applied: the card is suspended so it stops costing time",
        _ => "",
    }
}

/// `rules_version`: the first 8 characters of the teaching rules digest.
pub fn rules_version(ctx: &Ctx) -> Result<String> {
    let rules = std::fs::read_to_string(ctx.repo.join("knowledge/teaching.yaml"))?;
    Ok(careerbrew_tutor::digest(&rules)[..8].to_owned())
}

/// `save_draft`.
pub fn save_draft(ctx: &Ctx, exercise_id: &str, code: &str) -> Result<()> {
    if exercise_id.is_empty() || code.chars().count() > 100_000 {
        return Err(err(
            "ValueError",
            "send an exercise id and at most 100000 characters of code",
        ));
    }
    let mut all = drafts(ctx)?;
    all.insert(exercise_id.to_owned(), json!(code));
    careerbrew_tutor::write_json(&ctx.root, DRAFTS, &Value::Object(all))?;
    let mut times = crate::read_json(&ctx.root, DRAFT_TIMES, json!({}))?;
    times[exercise_id] = json!(crate::stamp(&ctx.root));
    careerbrew_tutor::write_json(&ctx.root, DRAFT_TIMES, &times)
}

/// The code without blank lines and `#` comments, to find a passed answer again.
fn bare(code: &str) -> String {
    let mut out = String::new();
    for line in code.lines() {
        let (mut quote, mut escaped, mut end) = (None, false, line.len());
        for (at, c) in line.char_indices() {
            match quote {
                _ if escaped => escaped = false,
                Some(_) if c == '\\' => escaped = true,
                Some(open) if c == open => quote = None,
                None if c == '"' || c == '\'' => quote = Some(c),
                None if c == '#' => {
                    end = at;
                    break;
                }
                _ => {}
            }
        }
        let line = line[..end].trim_end();
        if !line.is_empty() {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

/// Whether the draft was saved after the last passed answer.
fn draft_since_pass(ctx: &Ctx, id: &str) -> Result<bool> {
    let times = crate::read_json(&ctx.root, DRAFT_TIMES, json!({}))?;
    let Some(saved) = row_instant(&text(field(&times, id))) else {
        return Ok(false);
    };
    Ok(seams::attempts(ctx, Some(id))?
        .iter()
        .filter(|row| truthy(field(row, "correct")))
        .filter_map(|row| row_instant(&text(field(row, "at"))))
        .all(|passed| saved > passed))
}

/// `drafts`.
pub fn drafts(ctx: &Ctx) -> Result<Map<String, Value>> {
    Ok(crate::read_json(&ctx.root, DRAFTS, json!({}))?
        .as_object()
        .cloned()
        .unwrap_or_default())
}

pub fn log(ctx: &Ctx) -> Result<Vec<Value>> {
    crate::read_jsonl(&ctx.root, LOG)
}

/// Count each public pattern's first non-skipped lesson once, even across
/// replacement imports. A local receipt breaks ties in the log's time stamps.
pub fn score_counts(
    root: &std::path::Path,
    today: chrono::NaiveDate,
) -> std::result::Result<(usize, usize), &'static str> {
    use careerbrew_vault::lesson_scores::{read, topics};
    const BAD: &str = "Cannot read the lesson record, check teach/steps.jsonl.";
    let record = read(root)?;
    if record.files.is_empty() {
        return Err("No lesson score file has been made or read yet.");
    }
    let since = today - Duration::days(27);
    let range = since.to_string()..=today.to_string();
    let files = record
        .files
        .values()
        .filter(|days| days.range(range.clone()).next().is_some())
        .count();
    let catalog = topics()?;
    let tz = careerbrew_tutor::local_zone(root);
    let mut seen = BTreeSet::new();
    let mut repeated = 0;
    let rows = crate::read_jsonl(root, LOG).map_err(|_| BAD)?;
    if record.mastered.values().any(|(_, pos)| *pos > rows.len()) {
        return Err(BAD);
    }
    for (i, row) in rows.iter().enumerate() {
        if row["kind"].as_str().ok_or(BAD)? != "lesson" {
            continue;
        }
        match row["outcome"].as_str() {
            Some("skipped") => continue,
            Some("confirmed" | "not-yet") => {}
            _ => return Err(BAD),
        }
        let pattern = row["ref"].as_str().ok_or(BAD)?;
        if !seen.insert(pattern) {
            continue;
        }
        let Some(topic) = catalog
            .iter()
            .find(|t| t.pattern.as_deref() == Some(pattern))
        else {
            continue;
        };
        let Some((at, pos)) = record.mastered.get(&topic.id) else {
            continue;
        };
        let when = row_instant(row["at"].as_str().ok_or(BAD)?).ok_or(BAD)?;
        let imported = row_instant(at).ok_or(BAD)?;
        if (when > imported || (when == imported && i >= *pos))
            && (since..=today).contains(&when.with_timezone(&tz).date_naive())
        {
            repeated += 1
        }
    }
    Ok((files, repeated))
}
pub(crate) fn zone(ctx: &Ctx) -> chrono_tz::Tz {
    // Planted defect for the negative control: count days in UTC. Only the
    // synthetic driver turns it on, through its seams (issue #349).
    if ctx.seams.plant_utc_day {
        return chrono_tz::UTC;
    }
    careerbrew_tutor::local_zone(&ctx.root)
}

/// `_today_rows`: rows stamped in UTC, counted by their day in the settings zone.
pub fn today_rows(ctx: &Ctx) -> Result<Vec<Value>> {
    let tz = zone(ctx);
    let today = now_local(&ctx.root).with_timezone(&tz).date_naive();
    Ok(log(ctx)?
        .into_iter()
        .filter(|row| {
            row_instant(&text(field(row, "at")))
                .is_some_and(|at| at.with_timezone(&tz).date_naive() == today)
        })
        .collect())
}

/// The instant of a log row. A stamp with no offset is a time of the
/// machine's zone, as Python's `astimezone` reads it.
fn row_instant(stamp: &str) -> Option<chrono::DateTime<chrono::FixedOffset>> {
    if let Ok(at) = careerbrew_tutor::parse_at(stamp) {
        return Some(at);
    }
    let local = chrono::NaiveDateTime::parse_from_str(stamp, "%Y-%m-%dT%H:%M:%S%.f").ok()?;
    chrono::TimeZone::from_local_datetime(&careerbrew_tutor::system_zone(), &local)
        .earliest()
        .map(|at| at.fixed_offset())
}

pub fn state(ctx: &Ctx) -> Result<Value> {
    let value = crate::read_json(&ctx.root, STATE, json!({}))?;
    Ok(if truthy(Some(&value)) {
        value
    } else {
        json!({})
    })
}

pub fn save_state(ctx: &Ctx, value: &Value) -> Result<()> {
    careerbrew_tutor::write_json(&ctx.root, STATE, value)
}

pub(crate) fn seconds_of(row: &Value) -> i64 {
    if row["outcome"] == "skipped" {
        return 0;
    }
    match field(row, "seconds") {
        Some(Value::Number(number)) => number
            .as_i64()
            .or_else(|| number.as_f64().map(|f| f.trunc() as i64))
            .unwrap_or(0),
        Some(Value::String(text)) => text.trim().parse().unwrap_or(0),
        _ => 0,
    }
}

pub(crate) fn today_minutes(ctx: &Ctx) -> Result<i64> {
    Ok(today_rows(ctx)?
        .iter()
        .map(seconds_of)
        .sum::<i64>()
        .div_euclid(60))
}

pub(crate) fn list_of(value: &Value, key: &str) -> Vec<String> {
    careerbrew_tutor::strings(field(value, key))
}

fn sent_jobs(ctx: &Ctx) -> Result<BTreeSet<String>> {
    let mut out = crate::read_jsonl(&ctx.root, APPLICATIONS)?
        .iter()
        .map(|row| match or(field(row, "posting_id")) {
            Some(id) => text(Some(id)),
            None => careerbrew_tutor::casefold(&text(field(row, "company"))),
        })
        .collect::<BTreeSet<_>>();
    out.extend(list_of(&state(ctx)?, "skipped_jobs"));
    Ok(out)
}

/// `teacher._lesson_name`: the course's own name for an AI engineering pattern; else the pattern.
pub fn lesson_name(repo: &std::path::Path, pattern: &str) -> Result<String> {
    course_text(repo, pattern, "title", pattern)
}

/// `teacher._lesson_check`: the question that ends a lesson. An AI lesson asks about its own trap.
pub fn lesson_check(repo: &std::path::Path, pattern: &str) -> Result<String> {
    course_text(repo, pattern, "check", &plain_check(pattern))
}

/// Each AI lesson names its trap, so a later lesson of an area can ask for it.
pub fn plain_check(pattern: &str) -> String {
    if seams::AI_PATTERNS.contains(&pattern) {
        return "In one sentence, what is the trap in this lesson, and how do you avoid it?".into();
    }
    format!("In one sentence, when would you use {pattern}?")
}

/// `teacher._course_text`: one text of an AI engineering area; else `plain`.
fn course_text(repo: &std::path::Path, pattern: &str, key: &str, plain: &str) -> Result<String> {
    if !seams::AI_PATTERNS.contains(&pattern) {
        return Ok(plain.to_string());
    }
    let path = repo.join("knowledge/curricula/ai-engineering/areas.yaml");
    if !path.is_file() {
        return Ok(plain.to_string());
    }
    let data = std::fs::read_to_string(path)?;
    let canon = careerbrew_vault::json_yaml::yaml_read(&data)
        .map_err(|_| err("ValueError", "invalid areas file"))?;
    let areas = careerbrew_setup::value::from_canon(&canon);
    Ok(areas["areas"]
        .as_array()
        .and_then(|rows| {
            rows.iter()
                .find(|row| row["pattern"].as_str() == Some(pattern))
        })
        .and_then(|row| row[key].as_str())
        .filter(|words| !words.trim().is_empty())
        .unwrap_or(plain)
        .to_string())
}

pub(crate) fn step(
    kind: &str,
    title: impl Into<String>,
    why: impl Into<String>,
    data: Value,
) -> Value {
    // The step timer runs on the wall clock: it measures real seconds.
    let mut out = json!({
        "kind": kind,
        "title": title.into(),
        "why": why.into(),
        "started": Utc::now().to_rfc3339_opts(SecondsFormat::Secs, false),
    });
    for (key, value) in data.as_object().into_iter().flatten() {
        out[key] = value.clone();
    }
    out
}

fn to_value(out: &Out) -> Result<Value> {
    Ok(serde_json::from_str(&out.dumps(false))?)
}

fn py_error(error: careerbrew_policy::allow::PyError) -> crate::TutorError {
    err(error.class, error.message)
}

/// `approvals.pending` over the rust-04 decision and rust-05 storage.
pub fn pending(ctx: &Ctx) -> Result<Vec<Value>> {
    let records = crate::read_json(&ctx.root, APPROVALS, json!([]))?;
    careerbrew_policy::approvals::pending(
        &careerbrew_policy::Rules::python(),
        &Out::from_value(&records),
    )
    .map_err(py_error)?
    .iter()
    .map(to_value)
    .collect()
}

/// `approvals.decide` under `.approvals.json.lock`.
pub fn decide(ctx: &Ctx, id: &str, decision: &str, note: &str) -> Result<Value> {
    careerbrew_policy::approvals::validate_decision(decision).map_err(py_error)?;
    let path = ctx.root.join(APPROVALS);
    let decided = careerbrew_vault::lock::with_lock(&path, || -> Result<Value> {
        let records = crate::read_json(&ctx.root, APPROVALS, json!([]))?;
        let (decided, items) = careerbrew_policy::approvals::decide_items_with(
            &careerbrew_policy::Rules::python(),
            &Out::from_value(&records),
            id,
            decision,
            note,
            || stamp(&ctx.root),
        )
        .map_err(py_error)?;
        let items = items.iter().map(to_value).collect::<Result<Vec<_>>>()?;
        careerbrew_tutor::write_json(&ctx.root, APPROVALS, &json!(items))?;
        to_value(&decided)
    })??;
    careerbrew_tutor::emit(
        &ctx.root,
        "approvals.decide",
        vec![("status", Canon::Str(decision.into()))],
    )?;
    Ok(decided)
}

/// Cards in Python's `all_cards()` order: deck files by name, cards in deck
/// order, first position kept; public cards after them.
pub fn ordered_cards(ctx: &Ctx) -> Result<Vec<Value>> {
    careerbrew_tutor::cards::ordered_cards(&ctx.root, &ctx.public)
}

fn public_exercise(ctx: &Ctx, ex: &Value) -> Result<Value> {
    let mut out = Map::new();
    for key in [
        "id",
        "order",
        "pattern",
        "difficulty",
        "title",
        "statement",
        "signature",
        "lesson",
    ] {
        let value = field(ex, key)
            .cloned()
            .ok_or_else(|| err("KeyError", format!("'{key}'")))?;
        out.insert(key.into(), value);
    }
    let id = text(field(ex, "id"));
    // A terminal attempt does not replace the editor draft. Never restore
    // a previous passing answer, even after a failed review unlocks hints.
    let mut draft = drafts(ctx)?.remove(&id).filter(|code| truthy(Some(code)));
    if let Some(code) = draft.as_ref().and_then(Value::as_str) {
        let attempts = seams::attempts(ctx, Some(&id))?;
        if attempts.iter().any(|row| {
            truthy(field(row, "correct"))
                && row["code"]
                    .as_str()
                    .is_some_and(|passed| bare(passed) == bare(code))
        }) {
            draft = None;
        }
    }
    let starter = draft
        .or_else(|| or(field(ex, "starter")).cloned())
        .unwrap_or_else(|| json!(format!("{}\n    pass\n", text(field(ex, "signature")))));
    out.insert("starter".into(), starter);
    Ok(Value::Object(out))
}

fn shown_tests(ex: &Value) -> Value {
    json!(field(ex, "tests")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .take(2)
        .map(|test| {
            let args = match test.get("args") {
                Some(args) => args.clone(),
                None => test.get("ops").cloned().unwrap_or(Value::Null),
            };
            json!({"args": args, "expected": test.get("expected").cloned().unwrap_or(Value::Null), "note": test.get("note").cloned().unwrap_or(json!(""))})
        })
        .collect::<Vec<_>>())
}

fn mini(ex: &Value) -> Value {
    json!({"title": field(ex, "title"), "statement": field(ex, "statement"), "solution": field(ex, "solution")})
}

/// Only the newest unacknowledged repeat among the last five attempts interrupts study.
pub fn recent_repeat<'a>(mistakes: &'a [Value], last_alarm: &str) -> Option<&'a Value> {
    mistakes
        .iter()
        .rev()
        .take(5)
        .find(|m| truthy(field(m, "repeat")) && text(field(m, "at")).as_str() > last_alarm)
}

pub fn mistake_step(rep: &Value) -> Value {
    step(
        "mistake",
        format!(
            "This mistake repeated: {} in {}",
            text(field(rep, "kind")).replace('-', " "),
            text(field(rep, "pattern"))
        ),
        "Repeated mistakes get fixed first, so they stop.",
        json!({"mistake": rep}),
    )
}

/// `next_step`: the single most useful thing to do now, worded for this machine.
pub fn next_step(ctx: &Ctx) -> Result<Value> {
    let mut shared = study::SharedLessons::read(ctx);
    let pick = next_any(ctx, &mut shared)?;
    study::for_machine(ctx, shared.explain(pick))
}

fn next_any(ctx: &Ctx, shared: &mut study::SharedLessons) -> Result<Value> {
    let goal = goals::study_goal(ctx, None)?.unwrap_or(Value::Null);
    let has_goal = truthy(Some(&goal));
    let focus = goals::focus(ctx, if has_goal { Some(&goal) } else { None })?;
    let budget = or(field(&goal, "minutes_per_day"))
        .and_then(Value::as_i64)
        .unwrap_or(goals::DEFAULT_MINUTES);
    // At work approvals keep to their own view: one there never stops a lesson.
    let approval = if study::corporate(ctx)? {
        None
    } else {
        pending(ctx)?.into_iter().next()
    };
    if let Some(approval) = approval {
        return Ok(step(
            "approve",
            format!("Approve or reject: {}", text(field(&approval, "title"))),
            "An agent is waiting for your decision.",
            json!({"approval": approval}),
        ));
    }
    if !has_goal {
        if let Some(message) = goals::wrong_queue(ctx)? {
            return Ok(step(
                "goal",
                "Your goals file cannot be read",
                &message,
                json!({"setup": "careerbrew data edit goals.yaml"}),
            ));
        }
        return Ok(step(
            "goal",
            "Set a goal first",
            "Lessons and exercises follow your upcoming goal, and none is set yet.",
            json!({"setup": "careerbrew goals set \"<your goal>\""}),
        ));
    }
    let s = state(ctx)?;
    let all_mistakes = crate::load_mistakes(&ctx.root)?;
    if let Some(rep) = recent_repeat(&all_mistakes, &text(field(&s, "last_alarm"))) {
        return Ok(mistake_step(rep));
    }
    if today_minutes(ctx)? >= budget {
        // At work the goal's own words stay with the person.
        let what = if study::corporate(ctx)? {
            "today".to_owned()
        } else {
            text(field(&goal, "title"))
        };
        return Ok(step(
            "done",
            "That is today's study time. Well done.",
            format!("You used your {budget} minutes for {what}."),
            json!({"summary": summary(ctx)?}),
        ));
    }
    if let Some(waited) = study::drill_waited(ctx, &goal, budget)? {
        return study::drill_step(ctx, &waited);
    }
    let drill = study::week_drill(ctx, &goal, None)?;
    let tags = study::work_tags(ctx)?;
    let topics = list_of(&focus, "card_topics");
    shared.merge_local(ctx)?;
    let mut due = careerbrew_tutor::cards::queue_tagged(
        &ctx.root,
        &ctx.public,
        careerbrew_tutor::now(),
        None,
        shared.limit(),
        &topics,
        tags.as_ref(),
    )?;
    due.retain(|card| shared.allows(card));
    let low = low_rated_kinds(ctx)?;
    // At work an AI goal stays on AI: its drills and cards follow the last
    // exercise, never interview puzzles.
    let only_ai = study::corporate(ctx)? && study::teaches_ai(&goal);
    let allowed =
        |ex: &Value| !only_ai || seams::AI_PATTERNS.contains(&text(field(ex, "pattern")).as_str());
    let history = seams::attempts(ctx, None)?;
    let mut retry_later = pending_retries(&s, &history);
    if let Some(back) = retry_due(ctx, &retry_later, &history, |ex| {
        allowed(ex) && shared.review_allowed(ex)
    })? {
        return Ok(back);
    }
    let review_first = due
        .first()
        .is_some_and(|card| text(field(card, "mode")) == "review");
    if review_first && !(low.contains("card") && !low.contains("exercise")) {
        let card = &due[0];
        return Ok(step(
            "card",
            text(field(card, "question")),
            "Due cards come before new material, so you keep what you learned.",
            json!({"card": card}),
        ));
    }
    if !(low.contains("card") && !low.contains("exercise")) {
        if let Some(card) = study::new_area_card(ctx, &list_of(&focus, "patterns"), shared)? {
            return Ok(step(
                "card",
                text(field(&card, "question")),
                "One new card from an area you have started. It comes back later, so you keep it.",
                json!({"card": card}),
            ));
        }
    }
    let activities = list_of(&focus, "activities");
    // A skipped lesson waits a day.
    let later = today_rows(ctx)?
        .iter()
        .filter(|row| {
            text(field(row, "kind")) == "lesson" && text(field(row, "outcome")) == "skipped"
        })
        .map(|row| text(field(row, "ref")))
        .collect::<BTreeSet<_>>();
    retry_later.extend(
        seams::load(ctx)?
            .iter()
            .filter(|e| later.contains(&text(field(e, "pattern"))))
            .map(|e| text(field(e, "id"))),
    );
    let ex = if activities.iter().any(|a| a == "exercise") || !has_goal {
        let patterns = list_of(&focus, "patterns");
        if let Some(back) =
            seams::review_due(ctx, &history, &patterns, &retry_later, |ex, active| {
                allowed(ex) && (active || shared.review_allowed(ex))
            })?
        {
            let (tries, hints, review) = exercise_progress(&history, &back);
            let mut public = public_exercise(ctx, &back)?;
            // Unfinished work of this review survives a reload.
            if tries == 0 && !draft_since_pass(ctx, &text(field(&back, "id")))? {
                public["starter"] = back
                    .get("starter")
                    .cloned()
                    .unwrap_or_else(|| back["signature"].clone());
            }
            public["hints"] = json!(hints);
            public["tests"] = shown_tests(&back);
            public["watch_out"] = json!(watch_out(ctx, &back)?);
            return Ok(step(
                "exercise",
                text(field(&back, "title")),
                "You solved this before. Try it again from memory.",
                json!({"exercise":public, "attempts":tries, "retry":review}),
            ));
        }
        retry_later.extend(shared.skip(ctx, &history)?);
        seams::next_exercise(ctx, &patterns, &retry_later)?
    } else {
        None
    };
    let ex = ex.filter(allowed);
    let confirmed = list_of(&s, "confirmed_patterns");
    if let Some(drill) = drill.as_ref() {
        let rows = today_rows(ctx)?;
        let solved = rows.iter().any(|row| {
            text(field(row, "kind")) == "exercise" && text(field(row, "outcome")) == "pass"
        });
        // After the day's exercises, when it still fits; a day with no study yet always has room.
        if (ex.is_none() || solved)
            && (today_minutes(ctx)? + study::drill_minutes(&drill.item) <= budget
                || rows.is_empty())
        {
            return study::drill_step(ctx, drill);
        }
    }
    if let Some(ex) = ex.as_ref() {
        let pattern = text(field(ex, "pattern"));
        if !confirmed.contains(&pattern) && !shared.mastered(&pattern) {
            // The course question is about the area's first lesson.
            let opens = seams::load(ctx)?
                .iter()
                .find(|e| text(field(e, "pattern")) == pattern)
                .is_some_and(|first| field(first, "id") == field(ex, "id"));
            let mut data = json!({
                "pattern": pattern,
                "lesson": field(ex, "lesson"),
                "prompt": if opens { lesson_check(&ctx.repo, &pattern)? } else { plain_check(&pattern) },
            });
            let not_yet = log(ctx)?.iter().any(|row| {
                text(field(row, "kind")) == "lesson"
                    && text(field(row, "outcome")) == "not-yet"
                    && text(field(row, "ref")) == pattern
            });
            if not_yet {
                let first = seams::load(ctx)?
                    .into_iter()
                    .find(|e| text(field(e, "pattern")) == pattern)
                    .ok_or_else(|| err("StopIteration", ""))?;
                data["example"] = mini(&first);
            }
            if let Some(guides) = field(ex, "guides").filter(|g| truthy(Some(g))) {
                data["guides"] = guides.clone();
            }
            return Ok(step(
                "lesson",
                format!("Lesson: {}", lesson_name(&ctx.repo, &pattern)?),
                format!("You are about to start {pattern} exercises; learn the idea first."),
                data,
            ));
        }
        let (tries, hints, _) = exercise_progress(&history, ex);
        let mut public = public_exercise(ctx, ex)?;
        public["hints"] = json!(hints);
        if tries >= 2 {
            let done = seams::status(ctx)?;
            let order = field(ex, "order").and_then(Value::as_f64).unwrap_or(0.0);
            let prior = seams::load(ctx)?
                .into_iter()
                .filter(|e| {
                    text(field(e, "pattern")) == pattern
                        && field(e, "order").and_then(Value::as_f64).unwrap_or(0.0) < order
                        && seams::solved(&done, &text(field(e, "id")))
                })
                .collect::<Vec<_>>();
            if let Some(last) = prior.last() {
                public["worked_example"] = mini(last);
            }
        }
        public["watch_out"] = json!(watch_out(ctx, ex)?);
        public["tests"] = shown_tests(ex);
        return Ok(step(
            "exercise",
            text(field(ex, "title")),
            format!(
                "Next in the curriculum for {}: {pattern}, {}.",
                text(field(&focus, "why")),
                text(field(ex, "difficulty"))
            ),
            json!({"exercise": public, "attempts": tries}),
        ));
    }
    if let Some(card) = due.first() {
        let why = if text(field(card, "mode")) == "review" {
            "A due card."
        } else {
            "A new card for your goal."
        };
        return Ok(step(
            "card",
            text(field(card, "question")),
            why,
            json!({"card": card}),
        ));
    }
    let validated = list_of(&s, "validated_cards");
    let mine = ordered_cards(ctx)?.into_iter().find(|card| {
        matches!(text(field(card, "deck")).as_str(), "mine" | "notion")
            && !validated.contains(&text(field(card, "id")))
            && tags.as_ref().is_none_or(|tags| {
                careerbrew_tutor::strings(field(card, "tags"))
                    .iter()
                    .any(|t| tags.contains(t))
            })
    });
    if let Some(card) = mine {
        let card = careerbrew_tutor::cards::with_explanation(&ctx.root, &ctx.public, card)?;
        return Ok(step(
            "validate",
            format!("Check your card: {}", text(field(&card, "question"))),
            "Cards you wrote are checked once against the explanation, so you never memorise a wrong answer.",
            json!({"card": card}),
        ));
    }
    if study::corporate(ctx)? {
        return Ok(step(
            "done",
            "Nothing is waiting. You are ahead of your plan.",
            "Set a new upcoming goal or add cards.",
            json!({"summary": summary(ctx)?}),
        ));
    }
    let plan = crate::read_json(&ctx.root, "jobs/strategy.json", json!({}))?;
    let sent = sent_jobs(ctx)?;
    for tier in ["practice", "target", "dream"] {
        let rows = or(field(&plan, "tiers"))
            .and_then(|tiers| tiers.get(tier))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        for row in rows {
            let company = text(field(&row, "company"));
            if !sent.contains(&text(field(&row, "posting_id")))
                && !sent.contains(&careerbrew_tutor::casefold(&company))
            {
                let report = text(field(&row, "posting_id"));
                return Ok(step(
                    "resume",
                    format!("Send your resume to {company}"),
                    format!("You chose this {tier} job. careerbrew never sends anything: open the posting, send it yourself, then confirm."),
                    json!({
                        "job": row,
                        "tier": tier,
                        "checklist": [
                            "Open the posting and re-read the requirements.",
                            format!("Use careerbrew ops mode pdf to prepare your resume for report {report}."),
                            "Send it from your own email or the company's form.",
                            "Come back and press 'I sent it'.",
                        ],
                    }),
                ));
            }
        }
    }
    Ok(step(
        "done",
        "Nothing is waiting. You are ahead of your plan.",
        "Set a new upcoming goal, choose more jobs, or add cards.",
        json!({"summary": summary(ctx)?}),
    ))
}

/// A pass starts a review with fresh hints, even if a terminal submission
/// left the old retry in the saved list. Both views consume it on completion.
fn exercise_progress(history: &[Value], ex: &Value) -> (usize, Vec<Value>, bool) {
    let id = text(field(ex, "id"));
    let mut tries = 0;
    let mut review = false;
    for row in history.iter().rev().filter(|row| row["exercise"] == id) {
        if truthy(field(row, "correct")) {
            review = true;
            break;
        }
        tries += 1;
    }
    let mut hints = ex["hints"].as_array().cloned().unwrap_or_default();
    hints.truncate(tries);
    (tries, hints, review)
}

pub(crate) fn last_try<'a>(history: &'a [Value], id: &str) -> Option<&'a Value> {
    history.iter().rev().find(|row| row["exercise"] == id)
}

/// A passing terminal submission leaves the saved retry list unchanged.
/// Only a later failed attempt puts that exercise back on the retry clock.
fn pending_retries(saved: &Value, history: &[Value]) -> Vec<String> {
    let mut pending = list_of(saved, "retry_later");
    pending.retain(|id| last_try(history, id).is_none_or(|last| !truthy(field(last, "correct"))));
    pending
}

fn retry_ready(ctx: &Ctx, history: &[Value], id: &str) -> bool {
    let cut = careerbrew_tutor::stamp_state(now_utc(&ctx.root) - Duration::days(RETRY_DAYS));
    last_try(history, id).is_some_and(|last| {
        !truthy(field(last, "correct"))
            && crate::py_str(field(last, "at").or(Some(&json!("")))) <= cut
    })
}

/// `_retry_due`: the first retry exercise whose last try is RETRY_DAYS old.
fn retry_due(
    ctx: &Ctx,
    keep: &[String],
    history: &[Value],
    allowed: impl Fn(&Value) -> bool,
) -> Result<Option<Value>> {
    for id in keep {
        if retry_ready(ctx, history, id) {
            let ex = seams::get(ctx, id)?;
            if !allowed(&ex) {
                continue;
            }
            let mut public = public_exercise(ctx, &ex)?;
            public["hints"] = json!([]);
            public["watch_out"] = json!(watch_out(ctx, &ex)?);
            public["tests"] = shown_tests(&ex);
            return Ok(Some(step(
                "exercise",
                text(field(&ex, "title")),
                format!("Back after {RETRY_DAYS} days, as promised: try it again from memory."),
                json!({"exercise": public, "attempts": 0, "retry": true}),
            )));
        }
    }
    Ok(None)
}

/// `_low_rated_kinds`.
pub fn low_rated_kinds(ctx: &Ctx) -> Result<BTreeSet<String>> {
    let cut = stamp_from(now_utc(&ctx.root) - Duration::days(LOW_DAYS));
    let mut counts = BTreeMap::<String, usize>::new();
    for row in crate::read_jsonl(&ctx.root, FEEDBACK)? {
        let rating = field(&row, "rating").filter(|value| value.is_i64() || value.is_u64());
        let at = match field(&row, "at") {
            None => String::new(),
            other => crate::py_str(other),
        };
        if truthy(field(&row, "step"))
            && rating
                .and_then(Value::as_i64)
                .is_some_and(|rating| rating <= LOW_RATING)
            && at >= cut
        {
            *counts.entry(text(field(&row, "step"))).or_default() += 1;
        }
    }
    Ok(counts
        .into_iter()
        .filter(|(_, n)| *n >= LOW_TIMES)
        .map(|(kind, _)| kind)
        .collect())
}

fn stamp_from(at: chrono::DateTime<chrono::FixedOffset>) -> String {
    careerbrew_tutor::stamp_at(at)
}

/// `watch_out`: this exercise's pitfall tips for the mistake kinds you make most.
pub fn watch_out(ctx: &Ctx, ex: &Value) -> Result<Vec<Value>> {
    let mut order = Vec::<String>::new();
    let mut counts = BTreeMap::<String, usize>::new();
    for m in crate::load_mistakes(&ctx.root)? {
        if text(field(&m, "source")).starts_with("lesson:") {
            continue;
        }
        let kind = text(field(&m, "kind"));
        let kind = if kind == "complexity" {
            "timeout".to_owned()
        } else {
            kind
        };
        if !counts.contains_key(&kind) {
            order.push(kind.clone());
        }
        *counts.entry(kind).or_default() += 1;
    }
    // Counter.most_common: count descending, ties in first-seen order.
    order.sort_by(|left, right| counts[right].cmp(&counts[left]));
    let pitfalls = or(field(ex, "pitfalls")).cloned().unwrap_or(json!({}));
    Ok(order
        .iter()
        .filter_map(|kind| or(pitfalls.get(kind)).cloned())
        .take(2)
        .collect())
}

pub fn started_seconds(step: &Value) -> i64 {
    let started = or(field(step, "started"))
        .and_then(|value| careerbrew_tutor::parse_at(&text(Some(value))).ok())
        .map(|at| at.with_timezone(&Utc))
        .unwrap_or_else(Utc::now);
    (Utc::now() - started).num_seconds().max(0)
}

fn set_union(value: &mut Value, key: &str, item: String) {
    let mut set = list_of(value, key).into_iter().collect::<BTreeSet<_>>();
    set.insert(item);
    value[key] = json!(set.into_iter().collect::<Vec<_>>());
}

/// `complete`: record a finished step and return the message and the next step.
pub fn complete(ctx: &Ctx, step: &Value, result: &Value) -> Result<Value> {
    complete_with_credit(ctx, step, result, None, false)
}

/// Python's optional seconds argument carries the CLI credit. The web timer
/// measures elapsed time only when no credit was supplied.
pub fn complete_with_credit(
    ctx: &Ctx,
    step: &Value,
    result: &Value,
    credit: Option<i64>,
    owner_grade: bool,
) -> Result<Value> {
    let kind = text(field(step, "kind"));
    // A skipped step earns no time.
    let seconds = if truthy(field(result, "skip")) {
        0
    } else {
        credit.unwrap_or_else(|| started_seconds(step))
    };
    let mut s = state(ctx)?;
    let (mut message, mut outcome) = (String::new(), "done".to_owned());
    let action = if truthy(field(result, "skip")) {
        "skip"
    } else {
        kind.as_str()
    };
    match action {
        "skip" => {
            if kind == "approve"
                && step["approval"]["status"]
                    .as_str()
                    .is_some_and(|s| s != "pending")
            {
                return Err(err(
                    "ValueError",
                    "This approval has already been decided. Refresh Teach me.",
                ));
            }
            if kind == "resume" {
                set_union(
                    &mut s,
                    "skipped_jobs",
                    text(field(&step["job"], "posting_id")),
                );
            }
            message = "Skipped for now.".into();
            outcome = "skipped".into();
        }
        "drill" => {
            (message, outcome) = study::record_drill(ctx, step, result, seconds, owner_grade)?;
        }
        "approve" => {
            let id = text(field(&step["approval"], "id"));
            let note = text(field(result, "note"));
            let decision = field(result, "decision")
                .map(|v| text(Some(v)))
                .ok_or_else(|| err("KeyError", "'decision'"))?;
            let a = decide(ctx, &id, &decision, &note)?;
            let status = text(field(&a, "status"));
            message = format!("Recorded: {status}. The agent will see it.");
            outcome = status;
        }
        "mistake" => {
            s["last_alarm"] = step["mistake"]["at"].clone();
            message = format!("Good. Remember: {}", text(field(&step["mistake"], "tip")));
        }
        "card" => {
            let rating = text(field(result, "rating"));
            let r = careerbrew_tutor::cards::review(
                &ctx.root,
                &ctx.public,
                &text(field(&step["card"], "id")),
                &rating,
                careerbrew_tutor::now(),
                Some(seconds),
            )?;
            message = if truthy(field(&r, "leech")) {
                "Leech: rewrite this card smaller.".into()
            } else if rating == "good" || rating == "easy" {
                "Keep going.".into()
            } else {
                "It will come back soon. Read the explanation once more.".into()
            };
            outcome = rating;
        }
        "lesson" => {
            let pattern = text(field(step, "pattern"));
            if truthy(field(result, "confirmed")) {
                set_union(&mut s, "confirmed_patterns", pattern.clone());
                let explanation = or(field(result, "explanation"))
                    .map(|v| text(Some(v)))
                    .unwrap_or_default();
                // `str.split()` also splits on the four separator controls.
                let words = explanation
                    .split(|c: char| c.is_whitespace() || ('\x1c'..='\x1f').contains(&c))
                    .filter(|word| !word.is_empty())
                    .collect::<Vec<_>>()
                    .join(" ");
                let terms = careerbrew_setup::redaction::terms_for_print(&ctx.root)
                    .map_err(crate::TutorError::value)?;
                let words = careerbrew_policy::outputs::uncut(&words, 4000, &terms);
                let saved = if words.is_empty() {
                    ""
                } else {
                    let row = json!({"at": stamp(&ctx.root), "pattern": pattern, "text": words});
                    careerbrew_tutor::append_jsonl(&ctx.root, "teach/explanations.jsonl", &[row])?;
                    " Your explanation is saved."
                };
                message = format!("Confirmed.{saved} Now try it on a real problem.");
                outcome = "confirmed".into();
            } else {
                careerbrew_tutor::mistakes::record(
                    &ctx.root,
                    &ctx.public,
                    &format!("lesson:{pattern}"),
                    &pattern,
                    "concept",
                    "not yet confident after the lesson",
                    None,
                )?;
                message = "That is fine. Read it once more, then explain it in your own words; it will come back tomorrow.".into();
                outcome = "not-yet".into();
            }
        }
        "exercise" => return complete_exercise(ctx, step, result, s, seconds),
        "validate" => {
            let decision = or(field(result, "decision"))
                .map(|v| text(Some(v)))
                .unwrap_or_else(|| "keep".into());
            let card = &step["card"];
            let id = text(field(card, "id"));
            if decision == "fix" && truthy(field(result, "answer")) {
                careerbrew_tutor::cards::update(&ctx.root, &id, &text(field(result, "answer")))?;
            }
            set_union(&mut s, "validated_cards", id.clone());
            message = match decision.as_str() {
                "fix" => "Fixed and validated.",
                "drop" => "Dropped from your review.",
                _ => "Validated.",
            }
            .into();
            outcome = decision.clone();
            if decision == "drop" {
                let mut dropped = field(&s, "dropped_cards")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                dropped.push(json!(id));
                s["dropped_cards"] = json!(dropped);
                match careerbrew_tutor::cards::suspend(&ctx.root, &ctx.public, &id) {
                    Err(error) if error.class == "KeyError" => {}
                    other => other?,
                }
            }
        }
        "resume" => {
            let job = &step["job"];
            let company = text(field(job, "company"));
            if truthy(field(result, "sent")) {
                log_application(ctx, &company, &text(field(step, "tier")), "applied")?;
                message = format!("Logged: applied to {company}. Good luck.");
                outcome = "sent".into();
            } else {
                set_union(&mut s, "skipped_jobs", text(field(job, "posting_id")));
                message = "Skipped for now.".into();
                outcome = "skipped".into();
            }
        }
        _ => {}
    }
    save_state(ctx, &s)?;
    let seconds = if outcome == "skipped" { 0 } else { seconds };
    record(ctx, &kind, &outcome, seconds, step)?;
    // The daily chat stops after one question. Do not plan another step.
    if step["daily_session"].is_string() {
        return Ok(json!({"message": message}));
    }
    study::for_machine(ctx, json!({"message": message, "next": next_step(ctx)?}))
}

/// `strategy.log_application` (rust-19 owns it; this is its record side).
fn log_application(ctx: &Ctx, company: &str, tier: &str, stage: &str) -> Result<()> {
    if !matches!(tier, "dream" | "target" | "practice") {
        return Err(err(
            "ValueError",
            "tier must be one of dream, target, practice",
        ));
    }
    let row = json!({"company": company, "tier": tier, "stage": stage, "at": stamp(&ctx.root), "origin": "user"});
    careerbrew_tutor::append_jsonl(&ctx.root, APPLICATIONS, &[row])?;
    careerbrew_tutor::emit(
        &ctx.root,
        "jobs.application",
        vec![
            ("tier", Canon::Str(tier.into())),
            ("status", Canon::Str(stage.into())),
        ],
    )
}

fn complete_exercise(
    ctx: &Ctx,
    step: &Value,
    result: &Value,
    mut s: Value,
    seconds: i64,
) -> Result<Value> {
    let exercise = &step["exercise"];
    let id = text(field(exercise, "id"));
    let retry_later = list_of(&s, "retry_later");
    let reset =
        (truthy(field(step, "retry")) && retry_later.contains(&id)).then(|| stamp(&ctx.root));
    let hints = field(exercise, "hints")
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    let code = text(field(result, "code"));
    let mut r = seams::submit(ctx, &id, &code, Some(seconds), hints)?;
    let g = r["grade"].clone();
    let correct = truthy(field(&g, "correct"));
    let outcome = if correct { "pass" } else { "fail" };
    let attempts = seams::attempts(ctx, Some(&id))?;
    // Only the attempt immediately after a pass begins a new review.
    let starts_review = attempts
        .iter()
        .rev()
        .nth(1)
        .is_some_and(|a| truthy(field(a, "correct")));
    let mut since = match s.get("retry_since").and_then(|v| v.get(&id)) {
        None => String::new(),
        other => crate::py_str(other),
    };
    if let Some(reset) = reset {
        if starts_review {
            // The pass bounds later counts. Saving this second as an exclusive
            // cutoff would drop the first review failure on the next try.
            since = reset;
        } else {
            if !s.get("retry_since").is_some_and(Value::is_object) {
                s["retry_since"] = json!({});
            }
            s["retry_since"][&id] = json!(reset);
        }
        s["retry_later"] = json!(retry_later.iter().filter(|i| **i != id).collect::<Vec<_>>());
    }
    let fails = attempts
        .iter()
        .rev()
        .take_while(|a| {
            let at = crate::py_str(field(a, "at").or(Some(&json!(""))));
            !truthy(field(a, "correct")) && (at > since || (starts_review && at == since))
        })
        .count();
    let message = if correct {
        let cx = field(&g, "complexity").filter(|v| truthy(Some(v)));
        let expected = cx.map(|cx| text(field(cx, "expected"))).unwrap_or_default();
        let complexity = match cx {
            Some(cx) if truthy(field(cx, "ok")) => format!(" Complexity {expected}: ok."),
            Some(_) => format!(" It works but grows too fast: aim for {expected}."),
            None => String::new(),
        };
        let style = careerbrew_tutor::strings(field(&g, "style"));
        let tidy = if g["style_checked"] == false {
            let reason = g["readability_warning"]
                .as_str()
                .unwrap_or("Ruff could not run.");
            format!(" Style: Not checked. {reason}")
        } else if style.is_empty() {
            " Clean code.".to_owned()
        } else {
            format!(" Tidy: {}.", style.join(", "))
        };
        format!("All tests pass. Now say in one sentence why it is correct and what its complexity is.{complexity}{tidy}")
    } else if fails >= HINTS_BEFORE_SOLUTION {
        r["solution"] = field(&seams::get(ctx, &id)?, "solution")
            .cloned()
            .unwrap_or(Value::Null);
        let mut later = field(&s, "retry_later")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if !later.contains(&json!(id)) {
            later.push(json!(id));
        }
        s["retry_later"] = json!(later);
        "Three tries: here is the reference solution. Read it line by line; this exercise comes back in a few days.".into()
    } else {
        let first = r["mistakes"].as_array().and_then(|m| m.first()).cloned();
        let lead = match first {
            Some(m) => format!(
                "{}{}",
                if truthy(field(&m, "repeat")) {
                    "Again: "
                } else {
                    ""
                },
                text(field(&m, "tip"))
            ),
            None => "Not yet.".into(),
        };
        format!("{lead} A new hint is unlocked.")
    };
    save_state(ctx, &s)?;
    record(ctx, "exercise", outcome, seconds, step)?;
    study::for_machine(
        ctx,
        json!({"message": message, "result": r, "next": next_step(ctx)?}),
    )
}

/// `_ref`: the item a log row is about.
fn step_ref(step: &Value) -> String {
    [
        or(field(step, "exercise")).and_then(|e| or(e.get("id"))),
        or(field(step, "card")).and_then(|c| or(c.get("id"))),
        or(field(step, "drill")).and_then(|d| or(d.get("id"))),
        or(field(step, "pattern")),
    ]
    .into_iter()
    .flatten()
    .next()
    .map(|value| text(Some(value)))
    .unwrap_or_default()
}

/// Whether `id` names a drill item the engine can score.
pub fn item_exists(ctx: &Ctx, id: &str) -> Result<bool> {
    let knowledge = careerbrew_tutor::engine::resources(&ctx.root, &ctx.repo, "knowledge")?;
    Ok(careerbrew_tutor::engine::items(&ctx.root, &ctx.repo, &knowledge)?.contains_key(id))
}

/// Older web clients send the item without an occurrence number.
pub fn first_id(step: &Value) -> String {
    let kind = text(field(step, "kind"));
    let logged = step_ref(step);
    let item = [
        Some(logged.clone()),
        or(field(step, "approval")).map(|a| text(field(a, "id"))),
        or(field(step, "mistake")).map(|m| text(field(m, "at"))),
        or(field(step, "job")).map(|j| text(field(j, "posting_id"))),
    ]
    .into_iter()
    .flatten()
    .find(|item| !item.is_empty())
    .unwrap_or_default()
    .replace(' ', "-");
    format!("{kind}:{item}")
}

/// The item and its occurrence number in this log snapshot.
pub fn occurrence(rows: &[Value], step: &Value) -> String {
    let kind = text(field(step, "kind"));
    let logged = step_ref(step);
    let seen = rows
        .iter()
        .filter(|row| text(field(row, "kind")) == kind && text(field(row, "ref")) == logged)
        .count();
    let id = first_id(step);
    if seen == 0 {
        id
    } else {
        format!("{id}#{seen}")
    }
}

/// Resolve the item that was opened using the catalog and the occurrence
/// in the log. An unrelated completion may change what is offered next.
pub fn opened_item(ctx: &Ctx, sid: &str, rows: &[Value]) -> Result<Option<Value>> {
    let Some((kind, _)) = sid.split_once(':') else {
        return Ok(None);
    };
    if kind == "approve" && !study::corporate(ctx)? {
        // Route a second decision to the normal approval check, which
        // rechecks the saved status under the approval lock.
        let approvals = crate::read_json(&ctx.root, APPROVALS, json!([]))?;
        for row in approvals.as_array().into_iter().flatten() {
            let step = json!({"kind":"approve","approval":row});
            if row["status"] != "pending" && occurrence(rows, &step) == sid {
                return Ok(Some(step));
            }
        }
        return Ok(None);
    }
    if !matches!(kind, "lesson" | "exercise") {
        return Ok(None);
    }
    let only_ai = study::corporate(ctx)?
        && goals::study_goal(ctx, None)?
            .as_ref()
            .is_some_and(study::teaches_ai);
    for ex in seams::load(ctx)? {
        if only_ai && !seams::AI_PATTERNS.contains(&text(field(&ex, "pattern")).as_str()) {
            continue;
        }
        let mut step = if kind == "lesson" {
            json!({"kind":"lesson", "pattern":ex["pattern"]})
        } else {
            json!({"kind":"exercise", "exercise":{"id":ex["id"]}})
        };
        if !sid.starts_with(&first_id(&step)) || occurrence(rows, &step) != sid {
            continue;
        }
        if kind == "exercise" {
            let id = text(field(&ex, "id"));
            let history = seams::attempts(ctx, None)?;
            let pending = pending_retries(&state(ctx)?, &history).contains(&id);
            let (_, hints, retry) = if pending {
                if !retry_ready(ctx, &history, &id) {
                    return Ok(None);
                }
                (0, vec![], true)
            } else {
                exercise_progress(&history, &ex)
            };
            step["exercise"]["hints"] = json!(hints);
            step["retry"] = json!(retry);
        }
        return Ok(Some(step));
    }
    Ok(None)
}

/// The values a `teach complete` command gave. None means the flag was not set.
#[derive(Clone, Default)]
pub struct Given {
    pub confirm: Option<String>,
    pub rating: Option<String>,
    pub code: Option<String>,
    pub answer: Option<String>,
    pub met: Option<Vec<String>>,
    pub explain: Option<String>,
}

impl Given {
    /// The flags that were set, as `(key, flag)`.
    fn set(&self) -> Vec<(&'static str, &'static str)> {
        [
            ("confirm", "--confirm", self.confirm.is_some()),
            ("rating", "--rating", self.rating.is_some()),
            ("code", "--code-file", self.code.is_some()),
            ("answer", "--answer-file", self.answer.is_some()),
            ("met", "--met", self.met.is_some()),
            ("explain", "--explain-file", self.explain.is_some()),
        ]
        .into_iter()
        .filter(|(_, _, set)| *set)
        .map(|(key, flag, _)| (key, flag))
        .collect()
    }
}

fn flag_name(key: &str) -> &'static str {
    match key {
        "confirm" => "--confirm",
        "rating" => "--rating",
        "code" => "--code-file",
        "answer" => "--answer-file",
        "met" => "--met",
        _ => "--explain-file",
    }
}

fn takes(kind: &str) -> Option<&'static [&'static str]> {
    Some(match kind {
        "lesson" => &["confirm", "explain"],
        "card" => &["rating"],
        "exercise" => &["code"],
        "drill" => &["answer", "met"],
        "validate" => &["confirm", "answer"],
        "resume" => &["confirm"],
        "mistake" | "approve" => &[],
        _ => return None,
    })
}

fn refusal(message: String) -> crate::TutorError {
    err("ValueError", message)
}

/// `_result_for`: the web app's `result`, refusing a flag this step does not take.
pub fn result_for(step: &Value, given: &Given, skip: bool) -> Result<Value> {
    let kind = text(field(step, "kind"));
    let Some(allowed) = takes(&kind) else {
        let title = text(field(step, "title"));
        return Err(refusal(format!("this step has nothing to finish: {title}")));
    };
    let allowed: &[&str] = if skip { &[] } else { allowed };
    let wrong = given
        .set()
        .into_iter()
        .filter(|(key, _)| !allowed.contains(key))
        .map(|(_, flag)| flag)
        .collect::<Vec<_>>();
    if !wrong.is_empty() {
        let names = allowed.iter().map(|key| flag_name(key)).collect::<Vec<_>>();
        let right = if skip {
            "--skip alone".to_owned()
        } else if names.is_empty() {
            "no answer flag".to_owned()
        } else {
            names.join(" and ")
        };
        let wrong = wrong.join(", ");
        return Err(refusal(format!("a {kind} step takes {right}, not {wrong}")));
    }
    if skip {
        return Ok(json!({"skip": true}));
    }
    if kind == "approve" {
        let id = text(field(&step["approval"], "id"));
        return Err(refusal(format!(
            "only you approve: run `careerbrew approvals decide {id} approved|rejected` in a terminal"
        )));
    }
    let need: &[&str] = match kind.as_str() {
        "lesson" | "resume" => &["confirm"],
        "card" => &["rating"],
        "exercise" => &["code"],
        "drill" => &["answer", "met"],
        _ => &[],
    };
    let set = given.set();
    let missing = need
        .iter()
        .filter(|key| !set.iter().any(|(k, _)| k == *key))
        .map(|key| flag_name(key))
        .collect::<Vec<_>>();
    if !missing.is_empty() {
        let missing = missing.join(" and ");
        return Err(refusal(format!("a {kind} step needs {missing}")));
    }
    let yes = given.confirm.as_deref() == Some("yes");
    Ok(match kind.as_str() {
        "lesson" => {
            json!({"confirmed": yes, "explanation": given.explain.clone().unwrap_or_default()})
        }
        "card" => json!({"rating": given.rating}),
        "exercise" => json!({"code": given.code}),
        "drill" => json!({"answer": given.answer, "met": given.met}),
        "resume" => json!({"sent": yes}),
        "validate" => {
            if given.answer.as_deref().is_some_and(|a| !a.is_empty()) {
                json!({"decision": "fix", "answer": given.answer})
            } else if yes {
                json!({"decision": "keep"})
            } else {
                return Err(refusal(
                    "a validate step needs --confirm yes, or the fix in --answer-file, or --skip"
                        .into(),
                ));
            }
        }
        _ => json!({}),
    })
}

pub(crate) fn record(
    ctx: &Ctx,
    kind: &str,
    outcome: &str,
    seconds: i64,
    step: &Value,
) -> Result<()> {
    let reference = step_ref(step);
    let mut row = json!({"at": stamp(&ctx.root), "kind": kind, "outcome": outcome, "seconds": seconds, "ref": reference, "rules": rules_version(ctx)?});
    if let Some(id) = step["daily_session"].as_str() {
        row["daily_session"] = json!(id);
    }
    if step["card"]["mode"] == "new" {
        row["new"] = json!(true);
    }
    careerbrew_tutor::append_jsonl(&ctx.root, LOG, &[row])?;
    careerbrew_tutor::emit(
        &ctx.root,
        "teach.step",
        vec![
            ("status", Canon::Str(outcome.into())),
            ("seconds", Canon::Int(seconds.into())),
        ],
    )
}

/// `summary`: today's steps by the settings zone's local day.
pub fn summary(ctx: &Ctx) -> Result<Value> {
    let rows = today_rows(ctx)?;
    let mut by_kind = Map::new();
    for row in &rows {
        let kind = text(field(row, "kind"));
        let count = by_kind.get(&kind).and_then(Value::as_i64).unwrap_or(0);
        by_kind.insert(kind, json!(count + 1));
    }
    Ok(json!({
        "steps": rows.len(),
        "minutes": rows.iter().map(seconds_of).sum::<i64>().div_euclid(60),
        "by_kind": by_kind,
        "mistake_repeat_rate": careerbrew_tutor::mistakes::repeat_rate(&ctx.root)?,
    }))
}

/// `feedback`.
pub fn feedback(ctx: &Ctx, words: &str, step_kind: &str, rating: Option<i64>) -> Result<Value> {
    let terms = careerbrew_setup::redaction::terms_for_print(&ctx.root)
        .map_err(crate::TutorError::value)?;
    let line = words.split_whitespace().collect::<Vec<_>>().join(" ");
    let row = json!({
        "at": stamp(&ctx.root),
        "text": careerbrew_policy::outputs::uncut(&line,2000,&terms),
        "step": step_kind.chars().take(30).collect::<String>(),
        "rating": rating,
    });
    careerbrew_tutor::append_jsonl(&ctx.root, FEEDBACK, std::slice::from_ref(&row))?;
    careerbrew_tutor::emit(
        &ctx.root,
        "teach.feedback",
        vec![("status", Canon::Str("written".into()))],
    )?;
    Ok(row)
}

fn median(values: &[i64]) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_unstable();
    let n = sorted.len();
    if n % 2 == 1 {
        sorted[n / 2] as f64
    } else {
        (sorted[n / 2 - 1] + sorted[n / 2]) as f64 / 2.0
    }
}

fn push(out: &mut Vec<Value>, signal: &str, reference: String, proposal: String) {
    out.push(json!({"signal": signal, "ref": reference, "proposal": proposal}));
}

/// `improvements`: predicted feedback with a proposed fix.
pub fn improvements(ctx: &Ctx) -> Result<Vec<Value>> {
    let rows = log(ctx)?;
    let attempts = seams::attempts(ctx, None)?;
    let mistakes = crate::load_mistakes(&ctx.root)?;
    let stats = careerbrew_tutor::cards::stats(&ctx.root, &ctx.public, careerbrew_tutor::now())?;
    let suspended = careerbrew_tutor::strings(field(&stats, "suspended"));
    let written = crate::read_jsonl(&ctx.root, FEEDBACK)?;
    Ok(proposals(&rows, &attempts, &mistakes, &suspended, &written))
}

/// Apply the same rules to the CLI's validated records and the component workload.
pub fn proposals(
    rows: &[Value],
    attempts: &[Value],
    mistakes: &[Value],
    suspended: &[String],
    written: &[Value],
) -> Vec<Value> {
    let mut out = Vec::new();
    let mut by_kind = BTreeMap::<String, Vec<i64>>::new();
    for row in rows {
        by_kind
            .entry(text(field(row, "kind")))
            .or_default()
            .push(seconds_of(row));
    }
    for row in &rows[rows.len().saturating_sub(50)..] {
        let kind = text(field(row, "kind"));
        let values = &by_kind[&kind];
        let med = (values.len() >= 5).then(|| median(values));
        let seconds = seconds_of(row);
        if let Some(med) = med.filter(|med| *med != 0.0) {
            if seconds as f64 > 3.0 * med && seconds > 120 {
                let reference = text(field(row, "ref"));
                let item = if reference.is_empty() {
                    "this item".to_owned()
                } else {
                    reference.clone()
                };
                push(
                    &mut out,
                    "slow-step",
                    reference,
                    format!(
                        "{kind} step on {item} took {} min (median {} min): split it or add a lesson before it.",
                        seconds.div_euclid(60),
                        (med.trunc() as i64).div_euclid(60)
                    ),
                );
            }
        }
    }
    let mut stuck_order = Vec::<String>::new();
    let mut stuck = BTreeMap::<String, i64>::new();
    for a in attempts {
        let id = text(field(a, "exercise"));
        if !stuck.contains_key(&id) {
            stuck_order.push(id.clone());
        }
        let n = if truthy(field(a, "correct")) {
            0
        } else {
            stuck.get(&id).copied().unwrap_or(0) + 1
        };
        stuck.insert(id, n);
    }
    for id in stuck_order {
        let n = stuck[&id];
        if n >= 3 {
            push(&mut out, "stuck-exercise", id.clone(), format!("{id}: {n} failed attempts. Add an easier warm-up exercise in its pattern, or a worked example in its lesson."));
        }
    }
    let mut rep_order = Vec::<String>::new();
    let mut reps = BTreeMap::<String, i64>::new();
    for m in mistakes {
        if truthy(field(m, "repeat")) {
            let key = format!("{}: {}", text(field(m, "pattern")), text(field(m, "kind")));
            if !reps.contains_key(&key) {
                rep_order.push(key.clone());
            }
            *reps.entry(key).or_default() += 1;
        }
    }
    for key in rep_order {
        let n = reps[&key];
        if n >= 2 {
            push(&mut out, "repeat-mistake", key.clone(), format!("{key} repeated {n} times. Add a pitfall tip for this kind to the pattern's exercises and a focused card."));
        }
    }
    let kinds = rows[rows.len().saturating_sub(6)..]
        .iter()
        .filter(|row| text(field(row, "outcome")) == "skipped")
        .map(|row| text(field(row, "kind")))
        .collect::<Vec<_>>();
    if kinds.len() >= 2 && kinds.iter().all(|kind| *kind == kinds[0]) {
        push(
            &mut out,
            "skipped",
            kinds[0].clone(),
            format!(
                "{} steps were skipped twice in a row: move them later in the order, or ask why.",
                kinds[0]
            ),
        );
    }
    let nots = rows
        .iter()
        .filter(|row| {
            text(field(row, "kind")) == "lesson" && text(field(row, "outcome")) == "not-yet"
        })
        .collect::<Vec<_>>();
    for row in &nots[nots.len().saturating_sub(3)..] {
        let reference = text(field(row, "ref"));
        push(&mut out, "low-confirm", reference.clone(), format!("The lesson for {reference} did not land: rewrite it with an analogy and a tiny example."));
    }
    for card in suspended {
        push(&mut out, "card-leech", card.clone(), format!("Card {card} is a leech: rewrite it smaller, or report it for a better explanation."));
    }
    for row in &written[written.len().saturating_sub(10)..] {
        let reference = or(field(row, "step"))
            .map(|v| text(Some(v)))
            .unwrap_or_default();
        push(
            &mut out,
            "written",
            reference,
            format!("You wrote: {}", text(field(row, "text"))),
        );
    }
    for row in &mut out {
        let signal = text(field(row, "signal"));
        row["auto"] = json!(auto(&signal));
    }
    out
}
