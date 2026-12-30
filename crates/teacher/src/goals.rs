//! `goals.py`: long-term goals and the queue of upcoming goals.
//!
//! The current goal is the nearest dated goal still ahead (by the pinned
//! clock's own date), else the first undated one.

use crate::seams::{self, PATTERNS};
use crate::{err, field, or, py_str, round_even, text, today, truthy, Ctx, Result};
use careerbrew_vault::canon::Canon;
use chrono::{Datelike, NaiveDate};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::Path;

pub const KINDS: &[&str] = &[
    "interview",
    "learn",
    "job-search",
    "promotion",
    "custom",
    "grow",
];
pub const JOB_HUNT_KINDS: &[&str] = &["interview", "job-search"];
pub const DEFAULT_MINUTES: i64 = 90;
const CODING_STEPS: &[&str] = &[
    "technical-phone-screen",
    "coding-onsite",
    "online-assessment",
    "pair-programming",
    "take-home",
];
const PATH: &str = "goals.yaml";
/// Stages of a job-switch week that send applications or follow them up.
const APPLICATION_STAGES: &[&str] = &[
    "warm-up",
    "applications",
    "top pick",
    "stretch",
    "interview loops",
    "negotiation",
];

fn goal_error(message: impl Into<String>) -> crate::TutorError {
    err("GoalError", message)
}

fn date_of(goal: &Value) -> Option<String> {
    or(field(goal, "date")).map(|value| text(Some(value)))
}

/// `_current(queue, today)`.
pub fn current(queue: &[Value], today: NaiveDate) -> Option<Value> {
    let t = today.format("%Y-%m-%d").to_string();
    let mut ahead = queue
        .iter()
        .filter(|goal| date_of(goal).is_some_and(|date| date >= t))
        .collect::<Vec<_>>();
    ahead.sort_by_key(|goal| date_of(goal));
    ahead
        .first()
        .map(|goal| (*goal).clone())
        .or_else(|| queue.iter().find(|goal| date_of(goal).is_none()).cloned())
}

fn list(value: Option<&Value>) -> Vec<Value> {
    value.and_then(Value::as_array).cloned().unwrap_or_default()
}

/// What to say when `queue` holds something that is not a list: `load` takes it
/// as no goals, so the person would be asked to set one they have.
pub fn wrong_queue(ctx: &Ctx) -> Result<Option<String>> {
    let data = careerbrew_tutor::read_yaml(&ctx.root, PATH, json!({}))?;
    let held = field(&data, "queue");
    if or(held).is_none_or(Value::is_array) {
        return Ok(None);
    }
    let message = careerbrew_vault::damaged::file_message(
        PATH,
        "key queue is not a list",
        &format!("correct it with careerbrew data edit {PATH}"),
    );
    Ok(Some(message.trim_start_matches("error: ").to_owned()))
}

/// `goals.study_goal`: on a corporate role a `grow` goal wins over a
/// promotion or custom goal (US-133).
pub fn study_goal(ctx: &Ctx, on: Option<NaiveDate>) -> Result<Option<Value>> {
    let queue = list(field(&load(ctx)?, "queue"));
    pick_study_goal(&queue, on.unwrap_or_else(|| today(&ctx.root)))
}

/// The goal that drives study: on a corporate machine a `grow` goal wins
/// over no goal, a promotion goal or a custom one.
fn pick_study_goal(queue: &[Value], on: NaiveDate) -> Result<Option<Value>> {
    // `not goal`: Python counts an empty goal as none.
    let goal = current(queue, on).filter(|g| g.as_object().is_none_or(|g| !g.is_empty()));
    let weak = goal
        .as_ref()
        .is_none_or(|g| ["promotion", "custom"].contains(&text(field(g, "kind")).as_str()));
    if weak && careerbrew_setup::machine::role()? == "corporate" {
        let grow = queue.iter().find(|g| text(field(g, "kind")) == "grow");
        return Ok(grow.cloned().or(goal));
    }
    Ok(goal)
}

/// `goals.load`.
pub fn load(ctx: &Ctx) -> Result<Value> {
    let data = careerbrew_tutor::read_yaml(&ctx.root, PATH, json!({}))?;
    let queue = match field(&data, "queue") {
        Some(Value::Null) | None => match or(field(&data, "upcoming")) {
            Some(upcoming) => vec![upcoming.clone()],
            None => Vec::new(),
        },
        Some(queue) => list(Some(queue)),
    };
    let upcoming = current(&queue, today(&ctx.root)).unwrap_or(Value::Null);
    Ok(json!({
        "long_term": field(&data, "long_term").cloned().unwrap_or(json!([])),
        "queue": queue,
        "upcoming": upcoming,
        "history": field(&data, "history").cloned().unwrap_or(json!([])),
    }))
}

/// `goals.job_hunt_goals`: the rust-07 port.
pub fn job_hunt_goals(data: &Value) -> usize {
    careerbrew_setup::machine::job_hunt_goals(data)
}

fn save(ctx: &Ctx, data: &Value) -> Result<()> {
    let history = list(field(data, "history"));
    let keep = history.len().saturating_sub(20);
    careerbrew_tutor::write_yaml(
        &ctx.root,
        PATH,
        &json!({
            "long_term": data["long_term"],
            "queue": data["queue"],
            "history": history[keep..],
        }),
    )
}

/// `_slug`.
pub fn slug(value: &str) -> String {
    let folded = careerbrew_tutor::casefold(value);
    let mut out = String::new();
    let mut gap = false;
    for ch in folded.chars() {
        if ch.is_ascii_lowercase() || ch.is_ascii_digit() {
            if gap {
                out.push('-');
            }
            gap = false;
            out.push(ch);
        } else {
            gap = true;
        }
    }
    if gap {
        out.push('-');
    }
    let trimmed = out.trim_matches('-');
    let cut = trimmed.chars().take(40).collect::<String>();
    if cut.is_empty() {
        "goal".into()
    } else {
        cut
    }
}

/// `date.fromisoformat` for the date forms the owner writes.
fn parse_date(value: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(value, "%Y-%m-%d")
        .ok()
        .filter(|_| value.len() == 10)
        .or_else(|| {
            NaiveDate::parse_from_str(value, "%Y%m%d")
                .ok()
                .filter(|_| value.len() == 8)
        })
}

/// `_date`.
fn date(value: Option<&Value>, name: &str) -> Result<Value> {
    let Some(value) = value.filter(|value| !value.is_null() && value.as_str() != Some("")) else {
        return Ok(Value::Null);
    };
    parse_date(&py_str(Some(value)))
        .map(|date| json!(date.format("%Y-%m-%d").to_string()))
        .ok_or_else(|| goal_error(format!("{name} must be a date like 2026-11-05")))
}

fn one_space(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Python `int(value)` for the minute field.
fn int(value: &Value) -> Option<i64> {
    match value {
        Value::Bool(flag) => Some(i64::from(*flag)),
        Value::Number(number) => number.as_i64().or_else(|| {
            number
                .as_f64()
                .filter(|f| f.is_finite())
                .map(|f| f.trunc() as i64)
        }),
        Value::String(text) => careerbrew_projects::views::int_text(text),
        _ => None,
    }
}

/// `set_long_term`.
pub fn set_long_term(ctx: &Ctx, items: &[Value]) -> Result<Value> {
    let terms = careerbrew_setup::redaction::terms_for_print(&ctx.root)
        .map_err(crate::TutorError::value)?;
    let mut clean = Vec::new();
    for item in items {
        let line = match field(item, "text") {
            None => String::new(),
            Some(value) => one_space(&py_str(Some(value))),
        };
        if line.is_empty() {
            continue;
        }
        let id = or(field(item, "id"))
            .cloned()
            .unwrap_or_else(|| json!(slug(&line)));
        clean.push(json!({
            "id": id,
            "text": careerbrew_policy::outputs::cut(&line,300,&terms),
            "by": date(field(item, "by"), "by")?,
        }));
    }
    let mut data = load(ctx)?;
    data["long_term"] = json!(clean);
    save(ctx, &data)?;
    careerbrew_tutor::emit(
        &ctx.root,
        "goals.update",
        vec![
            ("status", Canon::Str("long_term".into())),
            ("items", Canon::Int((clean.len() as i64).into())),
        ],
    )?;
    Ok(data)
}

/// `_clean`.
pub fn clean(ctx: &Ctx, goal: &Value) -> Result<Value> {
    let kind = or(field(goal, "kind"))
        .map(|value| py_str(Some(value)))
        .unwrap_or_else(|| "custom".into());
    if !KINDS.contains(&kind.as_str()) {
        return Err(goal_error(format!(
            "kind must be one of {}",
            KINDS.join(", ")
        )));
    }
    let title = match field(goal, "title") {
        None => String::new(),
        Some(value) => one_space(&py_str(Some(value))),
    };
    if title.is_empty() {
        return Err(goal_error("give the goal a title"));
    }
    let minutes = match field(goal, "minutes_per_day") {
        None => Some(DEFAULT_MINUTES),
        Some(value) => int(value),
    }
    .ok_or_else(|| goal_error("minutes_per_day must be a whole number"))?;
    if !(10..=600).contains(&minutes) {
        return Err(goal_error("minutes_per_day must be between 10 and 600"));
    }
    let id = or(field(goal, "id"))
        .map(|value| py_str(Some(value)))
        .filter(|id| !id.is_empty())
        .unwrap_or_else(|| slug(&title));
    let company = or(field(goal, "company"))
        .map(|value| py_str(Some(value)).trim().to_owned())
        .filter(|company| !company.is_empty());
    let topics = field(goal, "topics")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|topic| py_str(Some(topic)))
        .filter(|topic| !topic.trim().is_empty())
        .map(|topic| careerbrew_tutor::casefold(&topic).trim().to_owned())
        .collect::<Vec<_>>();
    let set_at = or(field(goal, "set_at"))
        .cloned()
        .unwrap_or_else(|| json!(crate::stamp(&ctx.root)));
    Ok(json!({
        "id": id,
        "kind": kind,
        "title": title.chars().take(200).collect::<String>(),
        "date": date(field(goal, "date"), "date")?,
        "company": company,
        "topics": topics,
        "minutes_per_day": minutes,
        "set_at": set_at,
    }))
}

fn title_key(goal: &Value) -> String {
    careerbrew_tutor::casefold(&text(field(goal, "title")))
}

fn free_id(goal: &Value, taken: &BTreeSet<String>) -> String {
    let base = slug(&text(field(goal, "title")));
    let mut id = base.clone();
    let mut suffix = 1;
    while taken.contains(&id) {
        suffix += 1;
        id = format!("{base}-{suffix}");
    }
    id
}

/// The refusal of a job-hunt goal on a work machine.
pub const CORPORATE_JOB_HUNT: &str = "interview and job-search goals are personal-only and this machine's role is corporate. Set them on your personal machine (job-hunt data never goes on employer hardware).";

/// `set_queue`: replace every upcoming goal at once and re-plan.
pub fn set_queue(ctx: &Ctx, queue: &[Value]) -> Result<Value> {
    let mut clean = queue
        .iter()
        .map(|goal| clean(ctx, goal))
        .collect::<Result<Vec<_>>>()?;
    let mut titles = BTreeSet::new();
    if clean.iter().any(|goal| !titles.insert(title_key(goal))) {
        return Err(goal_error(
            "two upcoming goals have the same title; make them different",
        ));
    }
    // A goal edited later in the list still owns its original ID.
    let mut taken = BTreeSet::new();
    let mut fresh = Vec::new();
    for (given, goal) in queue.iter().zip(&mut clean) {
        if !truthy(field(given, "id")) || !taken.insert(text(field(goal, "id"))) {
            fresh.push(goal);
        }
    }
    for goal in fresh {
        let id = free_id(goal, &taken);
        goal["id"] = json!(id);
        taken.insert(id);
    }
    if careerbrew_setup::machine::role()? == "corporate"
        && clean
            .iter()
            .any(|goal| JOB_HUNT_KINDS.contains(&text(field(goal, "kind")).as_str()))
    {
        return Err(goal_error(CORPORATE_JOB_HUNT));
    }
    let mut data = load(ctx)?;
    let before = data["upcoming"].clone();
    data["queue"] = json!(clean);
    let after = current(&clean, today(&ctx.root));
    if truthy(Some(&before))
        && after
            .as_ref()
            .is_none_or(|after| field(after, "id") != field(&before, "id"))
    {
        let mut replaced = before.clone();
        replaced["replaced_at"] = json!(crate::stamp(&ctx.root));
        let mut history = list(field(&data, "history"));
        history.push(replaced);
        data["history"] = json!(history);
    }
    save(ctx, &data)?;
    careerbrew_tutor::emit(
        &ctx.root,
        "goals.update",
        vec![
            ("status", Canon::Str("upcoming".into())),
            ("items", Canon::Int((clean.len() as i64).into())),
        ],
    )?;
    let mut out = load(ctx)?;
    out["plan"] = ctx.seams.planner.replan()?;
    Ok(out)
}

/// `set_upcoming`: replace the current goal (None removes it) and re-plan.
pub fn set_upcoming(ctx: &Ctx, goal: Option<&Value>) -> Result<Value> {
    let data = load(ctx)?;
    let current = &data["upcoming"];
    let mut queue = list(field(&data, "queue"))
        .into_iter()
        .filter(|row| !truthy(Some(current)) || field(row, "id") != field(current, "id"))
        .collect::<Vec<_>>();
    if let Some(goal) = goal {
        let mut goal = goal.clone();
        goal["id"] = Value::Null;
        queue.insert(0, goal);
    }
    set_queue(ctx, &queue)
}

/// The queue and the two possible notices for an owner edit, before saving.
pub struct QueueEdit {
    pub queue: Vec<Value>,
    pub kept: Value,
    pub replaced: Value,
}

/// Decide once for the component and the native planner.
pub fn queue_edit(
    ctx: &Ctx,
    goal: &Value,
    current: &Value,
    mut queue: Vec<Value>,
) -> Result<QueueEdit> {
    let mut input = goal.clone();
    input["id"] = Value::Null;
    let mut new = clean(ctx, &input)?;
    let title = title_key(&new);
    new["id"] = if let Some(same) = queue.iter().find(|row| title_key(row) == title) {
        // An edit never restarts a `grow` ramp.
        if let Some(since) = or(field(same, "set_at")) {
            new["set_at"] = since.clone();
        }
        same["id"].clone()
    } else {
        let taken = queue.iter().map(|row| text(field(row, "id"))).collect();
        json!(free_id(&new, &taken))
    };
    let different = !current.is_null() && current["id"] != new["id"];
    let keep = different
        && date_of(current).is_some_and(|date| date_of(&new).is_none_or(|next| date < next));
    queue.retain(|row| {
        row["id"] != new["id"] && (keep || current.is_null() || row["id"] != current["id"])
    });
    if keep {
        queue.push(new);
    } else {
        queue.insert(0, new);
    }
    Ok(QueueEdit {
        queue,
        kept: if keep { current.clone() } else { Value::Null },
        replaced: if different && !keep {
            current.clone()
        } else {
            Value::Null
        },
    })
}

/// `goals set` keeps a nearer dated goal, even for an undated new goal.
/// Match edits by title because a rename keeps the previous ID.
pub fn set_or_queue(ctx: &Ctx, goal: &Value) -> Result<Value> {
    let data = load(ctx)?;
    let current = &data["upcoming"];
    let edit = queue_edit(ctx, goal, current, list(field(&data, "queue")))?;
    let mut result = set_queue(ctx, &edit.queue)?;
    result["kept"] = edit.kept;
    result["replaced"] = edit.replaced;
    Ok(result)
}

/// `remove`.
pub fn remove(ctx: &Ctx, id: &str) -> Result<Value> {
    let queue = list(field(&load(ctx)?, "queue"))
        .into_iter()
        .filter(|goal| text(field(goal, "id")) != id)
        .collect::<Vec<_>>();
    set_queue(ctx, &queue)
}

/// `days_left`.
pub fn days_left(ctx: &Ctx, goal: Option<&Value>, on: Option<NaiveDate>) -> Result<Option<i64>> {
    let goal = match goal {
        Some(goal) => goal.clone(),
        None => load(ctx)?["upcoming"].clone(),
    };
    let Some(date) = (if truthy(Some(&goal)) {
        date_of(&goal)
    } else {
        None
    }) else {
        return Ok(None);
    };
    let date = parse_date(&date).ok_or_else(|| err("ValueError", "invalid goal date"))?;
    let on = on.unwrap_or_else(|| today(&ctx.root));
    Ok(Some((date - on).num_days().max(0)))
}

fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| (*value).to_owned()).collect()
}

/// `goals.teaches_ai`: the goal asks for AI engineering.
fn teaches_ai(goal: &Value) -> bool {
    text(field(goal, "kind")) != "promotion"
        && careerbrew_tutor::strings(field(goal, "topics"))
            .iter()
            .any(|topic| topic == seams::AI_TOPIC)
}

/// `focus`: what the goal means for study.
pub fn focus(ctx: &Ctx, goal: Option<&Value>) -> Result<Value> {
    let goal = match goal {
        Some(goal) => goal.clone(),
        None => load(ctx)?["upcoming"].clone(),
    };
    if text(field(&goal, "kind")) == "grow" {
        return Ok(grow_focus(&goal));
    }
    let mut out = focus_by_kind(ctx, &goal)?;
    if truthy(Some(&goal)) && teaches_ai(&goal) {
        let mut patterns = strings(seams::AI_PATTERNS);
        patterns.extend(careerbrew_tutor::strings(field(&out, "patterns")));
        out["patterns"] = json!(patterns);
        let mut activities = careerbrew_tutor::strings(field(&out, "activities"));
        if !activities.iter().any(|a| a == "exercise") {
            activities.insert(0, "exercise".into());
            out["activities"] = json!(activities);
        }
    }
    Ok(out)
}

fn grow_focus(goal: &Value) -> Value {
    let topics = careerbrew_tutor::strings(field(goal, "topics"));
    let patterns = if topics.iter().any(|topic| topic == seams::AI_TOPIC) {
        strings(seams::AI_PATTERNS)
    } else {
        let chosen = strings(PATTERNS)
            .into_iter()
            .filter(|pattern| topics.contains(pattern))
            .collect::<Vec<_>>();
        if chosen.is_empty() {
            strings(PATTERNS)
        } else {
            chosen
        }
    };
    json!({"patterns": patterns, "card_topics": topics, "activities": ["exercise", "lesson", "cards"], "why": "growing at your current job"})
}

fn focus_by_kind(ctx: &Ctx, goal: &Value) -> Result<Value> {
    let all = strings(PATTERNS);
    if !truthy(Some(goal)) {
        return Ok(
            json!({"patterns": all, "card_topics": [], "activities": ["exercise", "cards", "lesson"], "why": "the default order (no upcoming goal yet)"}),
        );
    }
    let topics = or(field(goal, "topics"))
        .map(|value| careerbrew_tutor::strings(Some(value)))
        .unwrap_or_default();
    let kind = text(field(goal, "kind"));
    let in_topics = all
        .iter()
        .filter(|pattern| topics.contains(pattern))
        .cloned()
        .collect::<Vec<_>>();
    match kind.as_str() {
        "interview" => {
            let company = match or(field(goal, "company")) {
                None => None,
                Some(Value::String(name)) if !name.trim().is_empty() => Some(name.clone()),
                Some(_) => return Err(err("ValueError", "the goal's company is not a name")),
            };
            let interview = match &company {
                Some(company) => ctx.seams.loops.loop_steps(company)?,
                None => seams::InterviewLoop::default(),
            };
            let steps = interview.steps;
            let has = |id: &str| {
                steps
                    .iter()
                    .chain(&interview.uncovered)
                    .any(|step| step == id)
            };
            let mut activities = Vec::new();
            if CODING_STEPS.iter().any(|step| has(step)) || steps.is_empty() {
                activities.push("exercise");
            }
            if has("system-design") {
                activities.push("system-design");
            }
            if ["behavioral", "hiring-manager", "bar-raiser"]
                .iter()
                .any(|step| has(step))
                || steps.is_empty()
            {
                activities.push("behavioural");
            }
            activities.extend(["cards", "mistakes"]);
            let mut card_topics = Vec::new();
            if has("system-design") {
                card_topics.push("system design".to_owned());
            }
            card_topics.extend(strings(&["behavioural", "leadership"]));
            card_topics.extend(topics);
            let patterns = if in_topics.is_empty() { all } else { in_topics };
            let why = match &company {
                Some(name) if !interview.known => format!(
                    "shared default loop for {name}. Ask the careerbrew-company-research skill to research this company."
                ),
                Some(name) => format!("{name} interview loop"),
                None => "the interview loop".to_owned(),
            };
            Ok(json!({
                "patterns": patterns,
                "card_topics": card_topics,
                "activities": activities,
                "loop": steps,
                "why": why,
            }))
        }
        "learn" => {
            let card_topics = topics
                .iter()
                .filter(|topic| !in_topics.contains(topic))
                .cloned()
                .collect::<Vec<_>>();
            let mut activities = if in_topics.is_empty() {
                Vec::new()
            } else {
                vec!["exercise"]
            };
            activities.extend(["lesson", "cards", "mistakes"]);
            let patterns = if in_topics.is_empty() { all } else { in_topics };
            Ok(
                json!({"patterns": patterns, "card_topics": card_topics, "activities": activities, "why": "your learning topics"}),
            )
        }
        "job-search" => Ok(
            json!({"patterns": all, "card_topics": topics, "activities": ["applications", "exercise", "cards"], "why": "the jobs you chose"}),
        ),
        "promotion" => Ok(
            json!({"patterns": [], "card_topics": topics, "activities": ["promotion", "cards"], "why": "your promotion case"}),
        ),
        _ => Ok(
            json!({"patterns": all, "card_topics": topics, "activities": ["exercise", "cards", "lesson"], "why": "your goal"}),
        ),
    }
}

fn minutes_of(goal: &Value) -> i64 {
    or(field(goal, "minutes_per_day"))
        .and_then(int)
        .unwrap_or(DEFAULT_MINUTES)
}

/// True before the first application week of the saved job-switch plan: the
/// newest `out/reports/job-switch-<date>.json`, its weeks taken from the newest
/// older file when it has none, as the Command center reads it. No plan, or no
/// week of an application stage, is false.
fn before_applications(root: &Path, on: NaiveDate) -> bool {
    let Ok(entries) = std::fs::read_dir(root.join("out/reports")) else {
        return false;
    };
    let mut files = entries
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let name = entry.file_name();
            let label = name
                .to_str()?
                .strip_prefix("job-switch-")?
                .strip_suffix(".json")?;
            (label.len() == 10 && parse_date(label).is_some())
                .then(|| (label.to_owned(), entry.path()))
        })
        .collect::<Vec<_>>();
    files.sort();
    for (age, (_, path)) in files.iter().rev().enumerate() {
        let plan = careerbrew_tutor::read_json_abs(path, Value::Null)
            .ok()
            .filter(|plan| field(plan, "version").and_then(Value::as_i64) == Some(1));
        let Some(plan) = plan else {
            if age == 0 {
                return false;
            }
            continue;
        };
        let weeks = list(field(&plan, "weeks"));
        if weeks.is_empty() {
            continue;
        }
        return weeks
            .iter()
            .filter(|week| {
                let stage = careerbrew_tutor::casefold(&text(field(week, "stage")));
                APPLICATION_STAGES.contains(&one_space(&stage).as_str())
            })
            .filter_map(|week| parse_date(&text(field(week, "date"))))
            .min()
            .is_some_and(|first| on < first);
    }
    false
}

/// `study_blocks`: today's study blocks for the upcoming goal.
pub fn study_blocks(ctx: &Ctx, on: Option<NaiveDate>) -> Result<Vec<Value>> {
    study_blocks_for(ctx, &list(field(&load(ctx)?, "queue")), on)
}

/// `study_blocks` for a queue that is not saved yet, so a caller can build
/// the day plan before its first write.
pub fn study_blocks_for(ctx: &Ctx, queue: &[Value], on: Option<NaiveDate>) -> Result<Vec<Value>> {
    let day = on.unwrap_or_else(|| today(&ctx.root));
    let Some(goal) = pick_study_goal(queue, day)? else {
        return Ok(Vec::new());
    };
    let kind = text(field(&goal, "kind"));
    if careerbrew_setup::machine::role()? == "corporate"
        && (kind == "interview" || kind == "job-search")
    {
        return Ok(Vec::new());
    }
    let f = focus(ctx, Some(&goal))?;
    let minutes = minutes_of(&goal);
    let left = days_left(ctx, Some(&goal), on)?;
    let why = text(field(&f, "why"));
    if left == Some(0) {
        return Ok(vec![
            json!({"id": "goal:review", "title": format!("Goal day: {}. Light review only, then rest.", text(field(&goal, "title"))), "minutes": minutes.min(30), "goal": true, "reason": "the goal is today"}),
        ]);
    }
    let mut acts = careerbrew_tutor::strings(field(&f, "activities"));
    if kind == "job-search" && before_applications(&ctx.root, day) {
        acts.retain(|act| act != "applications"); // study first, as the plan says
    }
    let patterns = careerbrew_tutor::strings(field(&f, "patterns"));
    let card_topics = careerbrew_tutor::strings(field(&f, "card_topics"));
    let mut blocks = Vec::new();
    for (act, m) in allocations(acts, minutes, day) {
        match act.as_str() {
            "exercise" => {
                let st = seams::status(ctx)?;
                let todo = seams::track_order(seams::load(ctx)?, &patterns)
                    .into_iter()
                    .filter(|exercise| {
                        patterns.contains(&text(field(exercise, "pattern")))
                            && !seams::solved(&st, &text(field(exercise, "id")))
                    })
                    .collect::<Vec<_>>();
                let per_day = match left {
                    Some(left) if left != 0 => 1.max((todo.len() as i64 + left - 1) / left),
                    _ => 2,
                };
                let title = match todo.first() {
                    Some(first) => format!(
                        "Coding: {} exercise(s) in {}",
                        per_day.min(1.max(m / 20)),
                        text(field(first, "pattern"))
                    ),
                    None => "Coding: review solved exercises".into(),
                };
                blocks.push(json!({"id": "goal:exercise", "title": title, "minutes": m, "goal": true, "reason": why}));
            }
            "cards" => {
                let suffix = if card_topics.is_empty() {
                    String::new()
                } else {
                    format!(
                        " ({})",
                        card_topics.iter().take(2).cloned().collect::<Vec<_>>().join(", ")
                    )
                };
                blocks.push(json!({"id": "goal:cards", "title": format!("Flashcards: due reviews, then new cards{suffix}"), "minutes": m, "goal": true, "reason": why}));
            }
            "mistakes" => blocks.push(json!({"id": "goal:mistakes", "title": "Mistake review: your prevention cards", "minutes": m, "goal": true, "reason": "so mistakes do not repeat"})),
            other => {
                let label = match other {
                    "system-design" => "System design: one practice design",
                    "behavioural" => "Behavioural: one STAR story out loud",
                    "lesson" => "Lesson: learn and confirm one topic",
                    "applications" => "Applications: prepare one chosen job",
                    "promotion" => "Promotion: close one gap",
                    other => other,
                };
                blocks.push(json!({"id": format!("goal:{other}"), "title": label, "minutes": m, "goal": true, "reason": why}));
            }
        }
    }
    Ok(blocks)
}

fn allocations(mut acts: Vec<String>, minutes: i64, day: NaiveDate) -> Vec<(String, i64)> {
    let share = |act: &str| if act == "exercise" { 2 } else { 1 };
    let total = acts.iter().map(|act| share(act)).sum::<i64>();
    // Preserve the fallback for damaged, negative budgets in old files.
    let mut left = if minutes < 0 {
        10 * acts.len() as i64
    } else {
        minutes
    };
    let slots = (left / 10) as usize;
    if slots < acts.len() {
        let start = day.num_days_from_ce().rem_euclid(acts.len() as i32) as usize;
        acts.rotate_left(start);
    }
    // Reserve ten minutes for every later block before rounding this one.
    let mut reserve = 10 * acts.len().min(slots) as i64;
    acts.into_iter()
        .take(slots)
        .map(|act| {
            reserve -= 10;
            let weighted = round_even(minutes as f64 * share(&act) as f64 / total as f64 / 5.0) * 5;
            let desired = if act == "mistakes" {
                weighted / 2
            } else {
                weighted
            };
            let size = desired.clamp(10, left - reserve);
            left -= size;
            (act, size)
        })
        .collect()
}

#[test]
fn short_days_rotate_every_activity_within_budget() {
    let names = ["exercise", "cards", "mistakes", "lesson", "behavioural"].map(String::from);
    let first = NaiveDate::from_ymd_opt(2026, 12, 30).unwrap();
    for count in 1..=names.len() {
        for budget in [10, 20, 30, 45, 60] {
            let mut seen = BTreeSet::new();
            for offset in 0..count {
                let day = first + chrono::Duration::days(offset as i64);
                let plan = || allocations(names[..count].to_vec(), budget, day);
                let blocks = plan();
                assert_eq!(blocks, plan());
                assert_eq!(blocks.len(), count.min(budget as usize / 10));
                assert!(blocks.iter().all(|(_, m)| *m >= 10));
                assert!(blocks.iter().map(|(_, m)| m).sum::<i64>() <= budget);
                seen.extend(blocks.into_iter().map(|(name, _)| name));
            }
            assert_eq!(seen.len(), count);
        }
    }
}
