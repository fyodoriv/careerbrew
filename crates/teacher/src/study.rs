//! The parts of `teacher.py` added for drills, on-time AI cards and the
//! wording a corporate machine sees, ported line by line.

use crate::seams;
use crate::teacher::{self, list_of, step, today_rows};
use crate::{err, field, now_local, text, truthy, Ctx, Result};
use careerbrew_tutor::engine;
use chrono::{Datelike, Duration, NaiveDate};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

const INTERVIEW_HEADING: &str = "## In the interview";
const TEAM_HEADING: &str = "## When you explain it to your team";
const AI_DRILL_TOPICS: [&str; 3] = ["llm system design", "ai debugging", "ai project deep-dive"];
/// Drills about a past project of your own. They prepare an interview, so work lessons skip them.
const DEEP_DIVE: &str = "ai project deep-dive";
const AREAS: &str = "knowledge/curricula/ai-engineering/areas.yaml";

/// `machine.role() == "corporate"`.
pub fn corporate(ctx: &Ctx) -> Result<bool> {
    let info = careerbrew_tutor::read_yaml(&ctx.root, "machine.yaml", json!({}))?;
    Ok(text(field(&info, "role")) == "corporate")
}

/// `for_machine`: every string worded for this machine.
pub fn for_machine(ctx: &Ctx, value: Value) -> Result<Value> {
    Ok(if corporate(ctx)? {
        at_work(value)
    } else {
        value
    })
}

fn at_work(value: Value) -> Value {
    match value {
        Value::String(text) => Value::String(text.replace(INTERVIEW_HEADING, TEAM_HEADING)),
        Value::Array(items) => Value::Array(items.into_iter().map(at_work).collect()),
        Value::Object(map) => {
            let mut out = Value::Object(map.into_iter().map(|(k, v)| (k, at_work(v))).collect());
            if let Some(guides) = out.get_mut("guides").and_then(Value::as_array_mut) {
                guides.retain(|guide| {
                    let title = text(field(guide, "title"));
                    let url = text(field(guide, "url"));
                    !format!("{title} {url}")
                        .to_lowercase()
                        .contains("interview")
                });
            }
            out
        }
        other => other,
    }
}

struct Area {
    pattern: Option<String>,
    card_tag: String,
    drills: Vec<String>,
}

fn areas(ctx: &Ctx) -> Result<Vec<Area>> {
    let data = careerbrew_tutor::read_yaml_abs(&ctx.repo.join(AREAS), json!({}))?;
    Ok(field(&data, "areas")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|area| Area {
            pattern: area
                .get("pattern")
                .and_then(Value::as_str)
                .map(str::to_owned),
            card_tag: text(field(area, "card_tag")),
            drills: careerbrew_tutor::strings(field(area, "drills")),
        })
        .collect())
}

/// The card tags a corporate machine may show: the ten AI areas. None elsewhere.
pub fn work_tags(ctx: &Ctx) -> Result<Option<BTreeSet<String>>> {
    Ok(if corporate(ctx)? {
        Some(areas(ctx)?.into_iter().map(|area| area.card_tag).collect())
    } else {
        None
    })
}

/// Project local progress onto the compiled public curriculum only.
pub fn local_scores(
    root: &std::path::Path,
    public: &std::path::Path,
) -> Result<Vec<careerbrew_vault::lesson_scores::Row>> {
    use careerbrew_vault::lesson_scores::{topics, Row};
    let state = crate::read_json(root, "teach/state.json", json!({}))?;
    let known = list_of(&state, "confirmed_patterns");
    let states = careerbrew_tutor::cards::states(root)?;
    let zone = careerbrew_tutor::local_zone(root);
    let mut due = BTreeMap::new();
    if !states.is_empty() {
        for (id, card) in careerbrew_tutor::cards::all_cards(root, public)? {
            if let Some(state) = states.get(&id) {
                let day = state.due.with_timezone(&zone).date_naive();
                for tag in list_of(&card, "tags") {
                    let earliest = due.entry(tag).or_insert(day);
                    *earliest = day.min(*earliest);
                }
            }
        }
    }
    Ok(topics()
        .map_err(|e| err("ValueError", e))?
        .into_iter()
        .map(|area| {
            let confirmed = area.pattern.is_some_and(|p| known.contains(&p));
            let next = area
                .card_tag
                .and_then(|tag| due.get(&tag).map(ToString::to_string));
            Row {
                topic: area.id,
                score: if confirmed { 100 } else { 0 },
                next,
            }
        })
        .collect())
}
/// One selection only. Imports never become local confirmations.
#[derive(Default)]
pub(crate) struct SharedLessons {
    pub(crate) damaged: bool,
    rows: Vec<careerbrew_vault::lesson_scores::Row>,
    patterns: BTreeSet<String>,
    deferred_patterns: BTreeSet<String>,
    new_tags: BTreeSet<String>,
    deferred: BTreeSet<String>,
}

impl SharedLessons {
    pub(crate) fn read(ctx: &Ctx) -> Self {
        match careerbrew_vault::lesson_scores::read(&ctx.root) {
            Ok(record) => Self {
                rows: record.rows,
                ..Self::default()
            },
            Err(_) => Self {
                damaged: true,
                ..Self::default()
            },
        }
    }
    /// Approvals and setup do not need a readable local card schedule.
    pub(crate) fn merge_local(&mut self, ctx: &Ctx) -> Result<()> {
        if self.rows.is_empty() {
            return Ok(());
        }
        let local = local_scores(&ctx.root, &ctx.public)?;
        let today = crate::today(&ctx.root).to_string();
        for area in careerbrew_vault::lesson_scores::topics().map_err(|e| err("ValueError", e))? {
            let Some(remote) = self.rows.iter().find(|r| r.topic == area.id) else {
                continue;
            };
            let Some(own) = local.iter().find(|r| r.topic == area.id) else {
                continue;
            };
            let next = own.next.as_ref().max(remote.next.as_ref());
            let deferred = next.is_some_and(|d| d > &today);
            if let Some(tag) = area.card_tag {
                if deferred {
                    self.deferred.insert(tag.clone());
                }
                // Local confirmation opens practice cards. An imported zero
                // must leave that practice available.
                if remote.score == 100 {
                    self.new_tags.insert(tag);
                }
            }
            if remote.score == 100 {
                if let Some(pattern) = area.pattern {
                    if deferred {
                        self.deferred_patterns.insert(pattern.clone());
                    }
                    self.patterns.insert(pattern);
                }
            }
        }
        Ok(())
    }
    pub(crate) fn mastered(&self, pattern: &str) -> bool {
        self.patterns.contains(pattern)
    }
    pub(crate) fn review_allowed(&self, exercise: &Value) -> bool {
        !self
            .deferred_patterns
            .contains(&text(field(exercise, "pattern")))
    }
    /// Add the repair step only to the response, never to the saved pick.
    pub(crate) fn explain(&self, mut pick: Value) -> Value {
        if self.damaged {
            let why = text(field(&pick, "why"));
            pick["why"] = json!(format!("{why}\nUsing local lessons. Delete teach/lesson-scores.json and repeat careerbrew sync import --scores <file>."));
        }
        pick
    }
    pub(crate) fn skip(&self, ctx: &Ctx, history: &[Value]) -> Result<Vec<String>> {
        if self.patterns.is_empty() {
            return Ok(Vec::new());
        }
        Ok(seams::load(ctx)?
            .iter()
            .filter(|ex| self.mastered(&text(field(ex, "pattern"))))
            .map(|ex| text(field(ex, "id")))
            // A failed retry leaves the timer but still has hints to show.
            .filter(|id| teacher::last_try(history, id).is_none_or(|row| row["correct"] != false))
            .collect())
    }
    pub(crate) fn limit(&self) -> usize {
        if self.new_tags.is_empty() && self.deferred.is_empty() {
            1
        } else {
            usize::MAX
        }
    }
    pub(crate) fn allows(&self, card: &Value) -> bool {
        let blocked = if card["mode"] == "review" {
            &self.deferred
        } else {
            &self.new_tags
        };
        !list_of(card, "tags").iter().any(|t| blocked.contains(t))
    }
}
fn confirmed(ctx: &Ctx) -> Result<BTreeSet<String>> {
    Ok(list_of(&teacher::state(ctx)?, "confirmed_patterns")
        .into_iter()
        .collect())
}

fn every_lesson(areas: &[Area], known: &BTreeSet<String>) -> bool {
    areas
        .iter()
        .filter_map(|area| area.pattern.as_ref())
        .all(|pattern| known.contains(pattern))
}

fn design_drill(row: &Value) -> bool {
    text(field(row, "kind")) == "drill"
        && text(field(row, "outcome")) != "skipped"
        && text(field(row, "ref")).starts_with("ai-sd-")
}

fn exercise_passed(row: &Value) -> bool {
    text(field(row, "kind")) == "exercise" && text(field(row, "outcome")) == "pass"
}

/// `_new_area_card`: the new AI engineering card due now.
pub(crate) fn new_area_card(
    ctx: &Ctx,
    patterns: &[String],
    shared: &SharedLessons,
) -> Result<Option<Value>> {
    if !patterns
        .iter()
        .any(|p| seams::AI_PATTERNS.contains(&p.as_str()))
    {
        return Ok(None);
    }
    let rows = teacher::log(ctx)?;
    let history = rows
        .iter()
        .filter(|row| {
            text(field(row, "kind")) == "exercise" || truthy(field(row, "new")) || design_drill(row)
        })
        .collect::<Vec<_>>();
    let Some(mut last) = history.last().copied() else {
        return Ok(None);
    };
    let second = truthy(field(last, "new"));
    if second {
        if history.len() < 2 {
            return Ok(None);
        }
        last = history[history.len() - 2];
    }
    let kind = text(field(last, "kind"));
    if (kind == "exercise" && !exercise_passed(last)) || (second && kind != "exercise") {
        return Ok(None);
    }
    let all = areas(ctx)?;
    let known = confirmed(ctx)?;
    let opened = every_lesson(&all, &known) || rows.iter().any(design_drill);
    let mut started = all
        .iter()
        .filter(|area| match &area.pattern {
            Some(pattern) => known.contains(pattern),
            None => opened,
        })
        .collect::<Vec<_>>();
    if kind == "drill" {
        started.retain(|area| area.pattern.is_none());
    }
    let reference = text(field(last, "ref"));
    let catalog = seams::load(ctx)?;
    let solved = catalog
        .iter()
        .find(|e| text(field(e, "id")) == reference)
        .map(|e| text(field(e, "pattern")));
    if second {
        let done = seams::status(ctx)?;
        let mut left = BTreeMap::<String, usize>::new();
        for exercise in &catalog {
            let id = text(field(exercise, "id"));
            let finished = done
                .get(&id)
                .is_some_and(|row| truthy(field(row, "solved")) || truthy(field(row, "synced")));
            if !finished {
                *left.entry(text(field(exercise, "pattern"))).or_default() += 1;
            }
        }
        let mut short = Vec::new();
        for area in started {
            let remaining = area
                .pattern
                .as_ref()
                .and_then(|p| left.get(p))
                .copied()
                .unwrap_or(0);
            if careerbrew_tutor::cards::unseen(&ctx.root, &ctx.public, &area.card_tag)? >= remaining
            {
                short.push(area);
            }
        }
        started = short;
    }
    // The area just practiced first.
    started.sort_by_key(|area| area.pattern != solved);
    let tags = started
        .iter()
        .filter(|area| !shared.new_tags.contains(&area.card_tag))
        .map(|area| area.card_tag.clone())
        .collect::<Vec<_>>();
    careerbrew_tutor::cards::next_new(&ctx.root, &ctx.public, &tags, careerbrew_tutor::now())
}

/// `_local_day`: a bad saved date counts for no week.
fn local_day(ctx: &Ctx, at: &Value) -> Result<NaiveDate> {
    Ok(
        careerbrew_tutor::parse_at(&text(Some(at))).map_or(NaiveDate::MIN, |at| {
            at.with_timezone(&teacher::zone(ctx)).date_naive()
        }),
    )
}

/// A different step limits credit without consuming the open item.
pub fn started(
    ctx: &Ctx,
    rows: &[Value],
    seconds: i64,
) -> (chrono::DateTime<chrono::FixedOffset>, i64) {
    let now = careerbrew_tutor::now();
    let zone = teacher::zone(ctx);
    let midnight = now
        .with_timezone(&zone)
        .date_naive()
        .and_hms_opt(0, 0, 0)
        .and_then(|at| {
            at.and_local_timezone(zone)
                .earliest()
                .or_else(|| chrono_tz::GapInfo::new(&at, &zone)?.end)
        })
        .map(|at| at.fixed_offset())
        .unwrap_or(now);
    let last = rows
        .iter()
        .rev()
        .find_map(|row| careerbrew_tutor::parse_at(row["at"].as_str()?).ok())
        .unwrap_or(now - Duration::days(1));
    let began = (now - Duration::seconds(seconds)).max(last).min(now);
    let paid = began.max(midnight).max(now - Duration::hours(2));
    (began, (now - paid).num_seconds())
}

fn today(ctx: &Ctx) -> NaiveDate {
    now_local(&ctx.root)
        .with_timezone(&teacher::zone(ctx))
        .date_naive()
}

fn iso_day(value: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(value.get(..10)?, "%Y-%m-%d").ok()
}

/// Whether `text` names `id` as a whole word of `[\w-]`, and where.
fn named_at(text: &str, id: &str) -> Option<usize> {
    let part = |c: char| c.is_alphanumeric() || c == '_' || c == '-';
    text.match_indices(id).map(|(i, _)| i).find(|&i| {
        !text[..i].chars().next_back().is_some_and(part)
            && !text[i + id.len()..].chars().next().is_some_and(part)
    })
}

/// `_plan_drills`: drill ids the saved job-switch plan names for this week.
fn plan_drills(ctx: &Ctx, today: NaiveDate, ids: &[String]) -> Result<Vec<String>> {
    let folder = ctx.root.join("out/reports");
    let mut pages = std::fs::read_dir(&folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let day = name.strip_prefix("job-switch-")?.strip_suffix(".json")?;
            (day.len() == 10 && iso_day(day).is_some()).then(|| (day.to_owned(), entry.path()))
        })
        .collect::<Vec<_>>();
    pages.sort();
    let mut weeks = Vec::new();
    for (_, page) in pages.iter().rev() {
        let Ok(data) = careerbrew_tutor::read_json_abs(page, Value::Null) else {
            break;
        };
        if data.get("version").and_then(Value::as_i64) != Some(1) {
            break;
        }
        if let Some(rows) = data.get("weeks").and_then(Value::as_array) {
            if !rows.is_empty() {
                weeks = rows.clone();
                break;
            }
        }
    }
    for row in &weeks {
        let Some(start) = row.get("date").and_then(Value::as_str).and_then(iso_day) else {
            continue;
        };
        if start <= today && today < start + Duration::days(7) {
            let words = ["main", "side", "check", "stage"]
                .iter()
                .map(|key| row.get(*key).and_then(Value::as_str).unwrap_or_default())
                .collect::<Vec<_>>()
                .join(" ");
            let mut found = ids
                .iter()
                .filter_map(|id| named_at(&words, id).map(|at| (at, id.clone())))
                .collect::<Vec<_>>();
            found.sort();
            return Ok(found.into_iter().map(|(_, id)| id).collect());
        }
    }
    Ok(Vec::new())
}

/// This week's drill and why the teacher offers it.
pub struct Drill {
    pub item: Value,
    why: &'static str,
}

fn plugin(ctx: &Ctx, kind: &str) -> Result<Vec<(String, std::path::PathBuf)>> {
    engine::resources(&ctx.root, &ctx.repo, kind)
}

/// `goals.teaches_ai`: the goal asks for AI engineering.
pub fn teaches_ai(goal: &Value) -> bool {
    goal.get("kind").and_then(Value::as_str) != Some("promotion")
        && careerbrew_tutor::strings(field(goal, "topics"))
            .iter()
            .any(|topic| topic == seams::AI_TOPIC)
}

/// `_week_drill`: the drill of `day`'s week. A corporate machine never reads a
/// plan and gets AI drills only.
pub fn week_drill(ctx: &Ctx, goal: &Value, day: Option<NaiveDate>) -> Result<Option<Drill>> {
    let today = day.unwrap_or_else(|| today(ctx));
    let corporate = corporate(ctx)?;
    let daily = corporate && teaches_ai(goal) && ai_exercises_done(ctx)?;
    let since = if daily {
        today
    } else {
        today - Duration::days(i64::from(today.weekday().num_days_from_monday()))
    };
    let attempts = engine::attempts(&ctx.root)?;
    let mut tried = BTreeSet::new();
    for a in &attempts {
        if local_day(ctx, &a["at"])? >= since {
            tried.insert(text(field(a, "item")));
        }
    }
    for row in teacher::log(ctx)? {
        if text(field(&row, "kind")) == "drill" && local_day(ctx, &row["at"])? >= since {
            tried.insert(text(field(&row, "ref")));
        }
    }
    let knowledge = plugin(ctx, "knowledge")?;
    let items = engine::items(&ctx.root, &ctx.repo, &knowledge)?;
    if !corporate {
        let ids = items.keys().cloned().collect::<Vec<_>>();
        let named = plan_drills(ctx, today, &ids)?;
        if !named.is_empty() {
            return Ok(named
                .iter()
                .find(|id| !tried.contains(*id))
                .map(|id| Drill {
                    item: items[id].clone(),
                    why: "Your plan names this drill for this week.",
                }));
        }
    }
    let ai = |item: &Value| AI_DRILL_TOPICS.contains(&text(field(item, "topic")).as_str());
    if !teaches_ai(goal) || tried.iter().any(|id| items.get(id).is_some_and(ai)) {
        return Ok(None);
    }
    let states = engine::cards(&ctx.root)?;
    let all = areas(ctx)?;
    let known = confirmed(ctx)?;
    let mut ladder = all
        .iter()
        .filter(|area| area.pattern.as_ref().is_some_and(|p| known.contains(p)))
        .flat_map(|area| area.drills.clone())
        .collect::<Vec<_>>();
    if every_lesson(&all, &known) {
        ladder.extend(
            all.iter()
                .filter(|area| area.pattern.is_none())
                .flat_map(|area| area.drills.clone()),
        );
    }
    ladder.retain(|id| {
        items
            .get(id)
            .is_some_and(|item| ai(item) && !(corporate && text(field(item, "topic")) == DEEP_DIVE))
    });
    let done = attempts
        .iter()
        .map(|a| text(field(a, "item")))
        .filter(|id| ladder.contains(id))
        .collect::<Vec<_>>();
    let new = ladder.iter().find(|id| !done.contains(id));
    let due = ladder
        .iter()
        .filter(|id| done.contains(id))
        .filter_map(|id| states.get(id).map(|card| (card.due, id)))
        .filter(|(at, _)| *at <= engine::now())
        .min_by_key(|(at, _)| *at)
        .map(|(_, id)| id);
    // A repeat and a new drill take turns, so one hard drill never holds back
    // the rest.
    let repeated = done
        .last()
        .is_some_and(|last| done.iter().filter(|id| *id == last).count() > 1);
    let pick = if repeated { new.or(due) } else { due.or(new) };
    Ok(pick.map(|id| Drill {
        item: items[id].clone(),
        why: if daily {
            "One AI drill a day, now that the exercises are done. Answer from memory, then mark what you covered."
        } else {
            "One AI drill a week. Answer from memory, then mark what you covered."
        },
    }))
}

fn ai_exercises_done(ctx: &Ctx) -> Result<bool> {
    let status = seams::status(ctx)?;
    Ok(seams::load(ctx)?
        .iter()
        .filter(|e| seams::AI_PATTERNS.contains(&text(field(e, "pattern")).as_str()))
        .all(|e| {
            status
                .get(&text(field(e, "id")))
                .is_some_and(|row| truthy(field(row, "solved")) || truthy(field(row, "synced")))
        }))
}

pub fn drill_minutes(item: &Value) -> i64 {
    if let Some(minutes) = item
        .get("minutes")
        .and_then(Value::as_i64)
        .filter(|m| *m != 0)
    {
        return minutes;
    }
    match text(field(item, "topic")).as_str() {
        "llm system design" => 30,
        "ai debugging" | "ai project deep-dive" => 15,
        _ => 20,
    }
}

/// `_drill_step` with `engine.criteria`.
pub fn drill_step(ctx: &Ctx, drill: &Drill) -> Result<Value> {
    let item = &drill.item;
    let rubrics = engine::rubrics(&ctx.root, &ctx.repo, &plugin(ctx, "rubrics")?)?;
    let name = text(field(item, "rubric"));
    let rubric = rubrics
        .get(&name)
        .ok_or_else(|| err("KeyError", format!("'{name}'")))?;
    let criteria = field(rubric, "criteria")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|c| json!({"id": field(c, "id"), "text": field(c, "text")}))
        .collect::<Vec<_>>();
    let topic = text(field(item, "topic"));
    Ok(step(
        "drill",
        format!("Drill: {topic}"),
        drill.why,
        json!({"drill": {
            "id": field(item, "id"),
            "topic": topic,
            "teach": item.get("teach").cloned().unwrap_or_else(|| json!("")),
            "prompt": field(item, "prompt"),
            "minutes": drill_minutes(item),
            "criteria": criteria,
        }}),
    ))
}

/// `_drill_waited`: that day's drill, when nothing is studied today and the
/// last study day solved an exercise but had no room for it.
pub fn drill_waited(ctx: &Ctx, goal: &Value, budget: i64) -> Result<Option<Drill>> {
    let studied = |row: &Value| {
        matches!(
            text(field(row, "kind")).as_str(),
            "card" | "lesson" | "exercise" | "drill"
        )
    };
    if today_rows(ctx)?.iter().any(studied) {
        return Ok(None);
    }
    let today = today(ctx);
    let mut days = BTreeMap::<NaiveDate, Vec<Value>>::new();
    for row in teacher::log(ctx)? {
        let day = local_day(ctx, &row["at"])?;
        if day != NaiveDate::MIN && day < today {
            days.entry(day).or_default().push(row);
        }
    }
    let Some((last, rows)) = days.into_iter().next_back() else {
        return Ok(None);
    };
    let spent = rows
        .iter()
        .map(teacher::seconds_of)
        .sum::<i64>()
        .div_euclid(60);
    if !rows.iter().any(exercise_passed)
        || rows.iter().any(|row| text(field(row, "kind")) == "drill")
    {
        return Ok(None);
    }
    let drill = week_drill(ctx, goal, Some(last))?;
    Ok(drill.filter(|drill| spent + drill_minutes(&drill.item) > budget))
}

/// The drill part of `complete`: save the score and the typed answer.
/// Returns the message and the outcome.
pub fn record_drill(
    ctx: &Ctx,
    step: &Value,
    result: &Value,
    seconds: i64,
    owner_grade: bool,
) -> Result<(String, String)> {
    let terms = careerbrew_setup::redaction::terms_for_print(&ctx.root)
        .map_err(crate::TutorError::value)?;
    let answer = careerbrew_policy::outputs::cut(
        careerbrew_policy::text::strip(&text(field(result, "answer"))),
        20_000,
        &terms,
    );
    if answer.is_empty() {
        return Err(err("ValueError", "type your answer first"));
    }
    let met = careerbrew_tutor::strings(field(result, "met"));
    let knowledge = plugin(ctx, "knowledge")?;
    let rubrics = plugin(ctx, "rubrics")?;
    let mut schedule = engine::lock_schedule(&ctx.root)?;
    if owner_grade {
        schedule.mark_owner_grade();
    }
    let row = engine::record_locked(
        schedule,
        &ctx.repo,
        &knowledge,
        &rubrics,
        &text(field(&step["drill"], "id")),
        &met,
        engine::Attempt {
            seconds: Some(seconds),
            at: careerbrew_tutor::now(),
            graded_by: "self",
        },
    )?;
    careerbrew_tutor::append_jsonl(
        &ctx.root,
        "teach/explanations.jsonl",
        &[json!({"at": row["at"], "pattern": row["topic"], "drill": row["item"], "text": answer})],
    )?;
    let lines = engine::feedback(&ctx.root, &ctx.repo, &knowledge, &rubrics, &row)?;
    Ok((lines.join(" "), text(field(&row, "rating"))))
}

#[cfg(test)]
mod tests {
    use super::named_at;

    #[test]
    fn a_drill_id_inside_a_longer_word_is_not_named() {
        assert_eq!(named_at("draft_ai-sd-evals-1", "ai-sd-evals-1"), None);
        assert_eq!(named_at("Drill (ai-sd-evals-1)", "ai-sd-evals-1"), Some(7));
    }
}
