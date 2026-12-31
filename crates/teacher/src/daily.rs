//! One short lesson for each local day (#279). Today and reminders are opt-in.
//!
//! The day's pick is kept in `teach/daily.json` and replaced on the next day,
//! so a missed day never piles up. A work machine gets general engineering
//! topics only.

use crate::{field, seams, study, text, Ctx, Result};
use serde_json::{json, Value};
use std::path::Path;

/// Additional general engineering subjects available on both machine roles.
pub const TOPICS: &[&str] = &[
    "Rust ownership",
    "Rust borrowing",
    "Rust lifetimes",
    "SQL indexes",
    "HTTP caching",
];

pub const STATE: &str = "teach/daily.json";
/// Older mistakes are left to the card and exercise review.
const RECENT_DAYS: i64 = 7;

pub fn enabled(root: &Path) -> Result<bool> {
    setting(root, false)
}

/// A growth goal already asks for a lesson. An explicit false stops it.
pub fn work_enabled(root: &Path) -> Result<bool> {
    setting(root, true)
}

fn setting(root: &Path, default: bool) -> Result<bool> {
    let settings = careerbrew_tutor::read_yaml(root, "settings.yaml", json!({}))?;
    Ok(field(&settings, "daily_lesson")
        .and_then(Value::as_bool)
        .unwrap_or(default))
}

/// Today's lesson, or None when the setting is off or nothing is due.
/// `job_talk` says whether a text gives away a job search; a work machine
/// drops such a lesson.
pub fn lesson(ctx: &Ctx, job_talk: &dyn Fn(&str) -> bool) -> Result<Option<Value>> {
    if !enabled(&ctx.root)? {
        return Ok(None);
    }
    pick(ctx, job_talk)
}

/// Shared by the opted-in reminder and an enabled growth lane.
pub fn pick(ctx: &Ctx, job_talk: &dyn Fn(&str) -> bool) -> Result<Option<Value>> {
    // Other readers (Today and the watcher) can also make the first pick.
    let _lock = careerbrew_vault::lock::acquire_parent(&ctx.root.join(STATE))?;
    let work = study::corporate(ctx)?;
    let today = crate::today(&ctx.root).to_string();
    let kept = crate::read_json(&ctx.root, STATE, json!({}))?;
    let mut shared = study::SharedLessons::read(ctx);
    shared.merge_local(ctx)?;
    if text(field(&kept, "date")) == today
        && field(&kept, "work") == Some(&Value::Bool(work))
        && !(kept["kind"] == "lesson"
            && shared.mastered(&text(field(&kept, "ref")))
            && kept["session"].is_null())
    {
        return Ok(Some(shared.explain(kept)));
    }
    let mut found = candidates(ctx, work, &shared)?;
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
        return Ok(shared.damaged.then(|| {
            shared.explain(json!({
                "kind":"notice", "title":"No lesson due today.", "work":work,
                "why":"No local lesson is due.", "unsaved":true
            }))
        }));
    }
    let mut pick = found.swap_remove(at);
    // The same public merge can appear in several delivery windows. Retain
    // only its object ID when Today or the reminder rolls the date forward.
    if kept["taught_changes"].is_array() {
        pick["taught_changes"] = kept["taught_changes"].clone();
    }
    pick["date"] = json!(today);
    pick["work"] = json!(work);
    // Use the vault's key-creation guard. All other save errors still propagate.
    if shared.damaged && careerbrew_tutor::context()?.missing_key_with_sealed_data() {
        pick["unsaved"] = json!(true);
    } else {
        save(&ctx.root, &pick)?;
    }
    Ok(Some(shared.explain(pick)))
}

/// Keep that today's reminder was shown, so it is shown once.
pub fn reminded(root: &Path, lesson: &Value) -> Result<()> {
    // A terminal may have claimed or finished the lesson since the notification.
    let _lock = careerbrew_vault::lock::acquire_parent(&root.join(STATE))?;
    let mut kept = crate::read_json(root, STATE, json!({}))?;
    if kept["date"] != lesson["date"] || kept["work"] != lesson["work"] {
        return Ok(());
    }
    kept["reminded"] = json!(true);
    save(root, &kept)
}

pub fn save(root: &Path, value: &Value) -> Result<()> {
    crate::sub(root, STATE)?;
    careerbrew_tutor::write_json(root, STATE, value)
}

/// Use the normal lesson log for a verified turn. A daily card gets its
/// existing review schedule instead of confirming a whole course area.
pub fn complete(ctx: &Ctx, lesson: &Value, confirmed: bool, seconds: i64) -> Result<()> {
    let key = text(field(lesson, "ref"));
    let card = lesson["kind"] == "card";
    let pattern = if card {
        &key
    } else {
        key.split('/').next().unwrap_or_default()
    };
    let step = json!({"kind":"lesson", "pattern": pattern, "daily_session": lesson["session"]});
    if card {
        careerbrew_tutor::cards::review(
            &ctx.root,
            &ctx.public,
            &key,
            if confirmed { "good" } else { "again" },
            careerbrew_tutor::now(),
            Some(0),
        )?;
        crate::teacher::record(
            ctx,
            "lesson",
            if confirmed { "confirmed" } else { "not-yet" },
            seconds,
            &step,
        )?;
    } else {
        crate::teacher::complete_with_credit(
            ctx,
            &step,
            &json!({"confirmed":confirmed}),
            Some(seconds),
            false,
        )?;
    }
    Ok(())
}

fn row(kind: &str, id: String, title: String, why: &str) -> Value {
    json!({"kind": kind, "ref": id, "title": title, "why": why})
}

/// Every lesson that could be shown today, best first: a recent mistake, a
/// due review card, the next idea for the goal, a new card for the goal.
fn candidates(ctx: &Ctx, work: bool, shared: &study::SharedLessons) -> Result<Vec<Value>> {
    let general =
        |pattern: &str| !work || seams::AI_PATTERNS.contains(&pattern) || TOPICS.contains(&pattern);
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
        // A private mistake label can contain company text even for a public area.
        let kind = if work {
            "concept".to_owned()
        } else {
            text(field(mistake, "kind"))
        };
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
        .filter(|card| shared.allows(card))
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
    // Daily picks offer first lessons. Only teach next can resume an open try.
    if let Some(exercise) = seams::next_exercise(ctx, &patterns, &shared.skip(ctx, &[])?)? {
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
