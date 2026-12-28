//! One short lesson for each local day (#279). Off until `daily_lesson` is true.
//!
//! The day's pick is kept in `teach/daily.json` and replaced on the next day,
//! so a missed day never piles up. A work machine gets general engineering
//! topics only.

use crate::{field, seams, study, text, Ctx, Result};
use serde_json::{json, Value};
use std::path::Path;

const STATE: &str = "teach/daily.json";
/// Older mistakes are left to the card and exercise review.
const RECENT_DAYS: i64 = 7;

pub fn enabled(root: &Path) -> Result<bool> {
    let settings = careerbrew_tutor::read_yaml(root, "settings.yaml", json!({}))?;
    Ok(field(&settings, "daily_lesson") == Some(&Value::Bool(true)))
}

/// Today's lesson, or None when the setting is off or nothing is due.
/// `job_talk` says whether a text gives away a job search; a work machine
/// drops such a lesson.
pub fn lesson(ctx: &Ctx, job_talk: &dyn Fn(&str) -> bool) -> Result<Option<Value>> {
    if !enabled(&ctx.root)? {
        return Ok(None);
    }
    let work = study::corporate(ctx)?;
    let today = crate::today(&ctx.root).to_string();
    let kept = crate::read_json(&ctx.root, STATE, json!({}))?;
    if text(field(&kept, "date")) == today && field(&kept, "work") == Some(&Value::Bool(work)) {
        return Ok(Some(kept));
    }
    let mut found = candidates(ctx, work)?;
    if work {
        found.retain(|row| {
            !["ref", "title", "why"]
                .iter()
                .any(|key| job_talk(&text(field(row, key))))
        });
    }
    // Not the same topic two days in a row, unless it is the only one.
    let last = text(field(&kept, "ref"));
    let at = found
        .iter()
        .position(|row| text(field(row, "ref")) != last)
        .unwrap_or(0);
    if found.is_empty() {
        return Ok(None);
    }
    let mut pick = found.swap_remove(at);
    pick["date"] = json!(today);
    pick["work"] = json!(work);
    save(&ctx.root, &pick)?;
    Ok(Some(pick))
}

/// Keep that today's reminder was shown, so it is shown once.
pub fn reminded(root: &Path, lesson: &Value) -> Result<()> {
    let mut kept = lesson.clone();
    kept["reminded"] = json!(true);
    save(root, &kept)
}

fn save(root: &Path, value: &Value) -> Result<()> {
    crate::sub(root, STATE)?;
    careerbrew_tutor::write_json(root, STATE, value)
}

fn row(kind: &str, id: String, title: String, why: &str) -> Value {
    json!({"kind": kind, "ref": id, "title": title, "why": why})
}

/// Every lesson that could be shown today, best first: a recent mistake, a
/// due review card, the next idea for the goal, a new card for the goal.
fn candidates(ctx: &Ctx, work: bool) -> Result<Vec<Value>> {
    let general = |pattern: &str| !work || seams::AI_PATTERNS.contains(&pattern);
    let mut out = Vec::new();

    let since = (crate::today(&ctx.root) - chrono::Duration::days(RECENT_DAYS)).to_string();
    let mut mistakes = crate::load_mistakes(&ctx.root)?
        .into_iter()
        .rev()
        .filter(|m| text(field(m, "at")) > since && general(&text(field(m, "pattern"))))
        .collect::<Vec<_>>();
    // A repeated mistake first; the sort keeps the newest first otherwise.
    mistakes.sort_by_key(|m| !crate::truthy(field(m, "repeat")));
    if let Some(mistake) = mistakes.first() {
        let kind = text(field(mistake, "kind"));
        let pattern = text(field(mistake, "pattern"));
        out.push(row(
            "mistake",
            format!("{pattern}/{kind}"),
            format!("Fix one mistake: {} in {pattern}", kind.replace('-', " ")),
            "You made this mistake in the last week.",
        ));
    }

    // A work machine never takes the job-hunt goal.
    let goal = crate::goals::study_goal(ctx, None)?.filter(|goal| {
        !work || !crate::goals::JOB_HUNT_KINDS.contains(&text(field(goal, "kind")).as_str())
    });
    let focus = crate::goals::focus(ctx, Some(&goal.unwrap_or(Value::Null)))?;
    let topics = careerbrew_tutor::strings(field(&focus, "card_topics"));
    let tags = study::work_tags(ctx)?;
    let cards = careerbrew_tutor::cards::queue_tagged(
        &ctx.root,
        &ctx.public,
        careerbrew_tutor::now(),
        None,
        usize::MAX,
        &topics,
        tags.as_ref(),
    )?;
    // A private deck can have any name, so a work machine takes a card only
    // when its text is a public card that passes the publish check.
    let published = if work {
        careerbrew_tutor::public::verified(&ctx.root, &ctx.public, &ctx.repo)?
    } else {
        Vec::new()
    };
    let same = |a: &Value, b: &Value| {
        ["id", "question", "answer"]
            .iter()
            .all(|key| text(field(a, key)) == text(field(b, key)))
    };
    let cards = cards
        .into_iter()
        .filter(|card| !work || published.iter().any(|public| same(card, public)))
        .collect::<Vec<_>>();
    let card = |mode: &str, why: &str| {
        cards
            .iter()
            .find(|card| text(field(card, "mode")) == mode)
            .map(|card| {
                row(
                    "card",
                    text(field(card, "id")),
                    text(field(card, "question")),
                    why,
                )
            })
    };
    out.extend(card("review", "This card is due for review."));

    let mut patterns = careerbrew_tutor::strings(field(&focus, "patterns"));
    patterns.retain(|pattern| general(pattern));
    if work && patterns.is_empty() {
        patterns = seams::AI_PATTERNS.iter().map(|p| (*p).to_owned()).collect();
    }
    if let Some(exercise) = seams::next_exercise(ctx, &patterns, &[])? {
        let pattern = text(field(&exercise, "pattern"));
        if general(&pattern) {
            out.push(row(
                "lesson",
                pattern.clone(),
                format!(
                    "Lesson: {}",
                    crate::teacher::lesson_name(&ctx.repo, &pattern)?
                ),
                "It is the next idea for your goal.",
            ));
        }
    }
    out.extend(card("new", "A new card for your goal."));
    Ok(out)
}
