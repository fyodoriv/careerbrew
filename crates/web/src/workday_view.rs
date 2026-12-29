//! `GET /api/workday` (#1, #2): the state of the work day that `day update`
//! writes. It reads only. The web view adds goals, promises, projects and
//! the day log from their own routes, in the order of `SECTIONS`. It adds the
//! drafts that wait to be sent, and which goal each project is under (#2).

use crate::json::{self, J};
use careerbrew_vault::transfer::Context;
use chrono::{DateTime, Duration, FixedOffset, NaiveDate, Offset};
use serde_json::{json as value, Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// The sections of the Work day view, in page order.
pub const SECTIONS: &[(&str, &str)] = &[
    ("needs_you", "Needs you"),
    ("goals", "Goals"),
    ("commitments", "Commitments"),
    ("projects", "Projects"),
    ("steps", "Steps"),
    ("updates", "Updates"),
];

/// A running step with no write for this long is stale, and so is the whole
/// page.
pub const STALE_AFTER_MINUTES: i64 = 30;

fn text(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

fn older_than_limit(at: &str, now: DateTime<FixedOffset>) -> bool {
    careerbrew_vault::clock::aware_at(at)
        .is_some_and(|at| (now - at).num_minutes() >= STALE_AFTER_MINUTES)
}

/// The step names of today's plan in plan order, as `day update` builds them,
/// and the names it leaves out for the selected team. None when the settings or
/// a plugin give no plan. Saved rows then have no verified team.
fn planned(root: &Path, day: NaiveDate) -> Option<(Vec<String>, Vec<String>)> {
    use careerbrew_workday::{gate, read_json, read_yaml, stages, steps};
    let settings = read_yaml(root, "settings.yaml", value!({})).ok()?;
    settings.as_object()?;
    let sets: Vec<(String, Value)> = careerbrew_setup::plugins::installed()
        .ok()?
        .iter()
        .map(|plugin| {
            let found = plugin.manifest.get("work_steps").cloned();
            (
                format!("plugin:{}", plugin.name),
                found.unwrap_or(Value::Null),
            )
        })
        .collect();
    let configured = settings
        .get("work_steps")
        .cloned()
        .unwrap_or_else(|| value!([]));
    let timeout = settings
        .get("work_step_timeout")
        .cloned()
        .unwrap_or_else(|| value!(30));
    let found = steps::declared(root, &configured, &sets, timeout).ok()?;
    // As `day update` does: a step of another team is not part of the day.
    let team = settings.get("selected_team").and_then(Value::as_str);
    let name = |step: &Value| text(step, "step");
    let mut left_out: Vec<String> = found.iter().map(name).collect();
    let found = gate::for_team(found, team.unwrap_or_default());
    let kept: Vec<String> = found.iter().map(name).collect();
    left_out.retain(|step| !kept.contains(step));
    // A failed sign-in probe moves the browser steps last.
    let data = read_json(root, &format!("day/work-{day}.json"), value!({})).ok()?;
    let mut late = BTreeSet::new();
    if data["start"]["signin"]["status"] == "failed" {
        for step in &found {
            let browser = step["uses"].as_array().is_some_and(|uses| {
                uses.iter()
                    .any(|u| u.as_str().is_some_and(|u| u.starts_with("browser:")))
            });
            if browser {
                late.insert(text(step, "step"));
            }
        }
    }
    let (plan, _) = stages::build(&found, &late).ok()?;
    Some((
        plan.iter().map(|step| text(step, "step")).collect(),
        left_out,
    ))
}

/// Seconds until the view changes with no write: a running step or the page
/// reaches the stale limit, or the day ends.
fn refresh_in<'a>(
    now: DateTime<FixedOffset>,
    zone: chrono_tz::Tz,
    stamps: impl Iterator<Item = &'a str>,
) -> Option<i64> {
    let next = now.date_naive().succ_opt()?.and_hms_opt(0, 0, 0)?;
    // The zone knows the clock change of the day. A pinned clock with an
    // offset that the zone does not have keeps its own offset.
    let zoned = now.with_timezone(&zone).offset().fix() == *now.offset();
    let midnight = match next.and_local_timezone(zone).earliest() {
        Some(at) if zoned => at.fixed_offset(),
        _ => next.and_local_timezone(*now.offset()).single()?,
    };
    stamps
        .filter_map(careerbrew_vault::clock::aware_at)
        .map(|at| at + Duration::minutes(STALE_AFTER_MINUTES))
        .chain([midnight])
        .filter(|at| *at > now)
        .map(|at| (at - now).num_seconds() + 1)
        .min()
}

fn need(step: &str, words: String, link: String, age: String) -> J {
    json::obj(vec![
        ("step", json::s(step)),
        ("text", json::s(words)),
        ("link", json::s(link)),
        ("age", json::s(age)),
    ])
}

fn draft(words: String, link: String, age: String) -> J {
    json::obj(vec![
        ("step", json::s("")),
        ("text", json::s(words)),
        ("link", json::s(link)),
        ("age", json::s(age)),
        ("draft", J::Bool(true)),
    ])
}

/// The drafts that wait for the owner to send them, with the private terms
/// hidden. One that cannot be read is a warning row. None is sent from here.
fn drafts(ctx: &Context, now: DateTime<FixedOffset>) -> Option<Vec<J>> {
    if !ctx.root.join("drafts/waiting").try_exists().ok()? {
        return Some(Vec::new());
    }
    let rows = careerbrew_setup::redaction::terms_for_print(&ctx.root)
        .ok()
        .and_then(|terms| careerbrew_workday::work_session::peek_drafts(ctx, now, &terms).ok())?;
    Some(
        rows.iter()
            .map(|row| {
                let warning = text(row, "warning");
                if !warning.is_empty() {
                    return draft(warning, String::new(), String::new());
                }
                if row["status"] == "not checked" {
                    let words = format!(
                        "Delivery not checked for {}. Check the thread before sending.",
                        text(row, "recipient")
                    );
                    return need("", words, text(row, "url"), String::new());
                }
                let words = format!(
                    "Send your draft to {}: {}",
                    text(row, "recipient"),
                    text(row, "topic")
                );
                draft(words, text(row, "url"), text(row, "age"))
            })
            .collect(),
    )
}

/// The goal of each project that is under one: its own, or the nearest
/// parent's, so a promise goes with its project.
fn goals_of(ctx: &Context) -> Option<BTreeMap<String, String>> {
    let stored = crate::work_views::read_stored(ctx, "work/projects.yaml", true)?;
    let data = careerbrew_setup::value::from_canon(&stored);
    let Some(projects) = data.get("projects").filter(|value| !value.is_null()) else {
        return Some(BTreeMap::new());
    };
    let every = projects.as_object()?;
    Some(
        every
            .keys()
            .filter_map(|name| Some((name.clone(), goal_of(every, name)?)))
            .collect(),
    )
}

fn goal_of(every: &Map<String, Value>, name: &str) -> Option<String> {
    let mut seen = BTreeSet::new();
    let mut name = name.to_owned();
    while seen.insert(name.clone()) {
        let project = every.get(&name)?;
        let goal = text(project, "goal");
        if !goal.is_empty() {
            return Some(goal);
        }
        name = text(project, "parent");
    }
    None
}

fn strings(rows: BTreeMap<String, String>) -> J {
    J::Obj(rows.into_iter().map(|(k, v)| (k, json::s(v))).collect())
}

/// The view of one day. An error is the text the reader needs: a damaged
/// file, or a schema version that is too new.
pub fn view(ctx: &Context, now: DateTime<FixedOffset>) -> Result<J, String> {
    use careerbrew_workday::{questions, status};
    let root = ctx.root.as_path();
    let day = now.date_naive();
    let (version, updated_at) = status::header(root, day).map_err(|error| error.message)?;
    let mut rows = status::stored(root, day).map_err(|error| error.message)?;
    // An older program moves a row and keeps the stamp of the file.
    let updated_at = rows
        .values()
        .map(|row| text(row, "at"))
        .fold(updated_at, |last, at| {
            let aware = careerbrew_vault::clock::aware_at;
            if aware(&at) > aware(&last) {
                at
            } else {
                last
            }
        });
    let records = questions::listed(root, day, true).map_err(|error| error.message)?;
    let (closed, mut open): (Vec<Value>, Vec<Value>) = records
        .into_iter()
        .partition(|q| !text(q, "closed").is_empty());
    let checked = planned(root, day);
    let plan_failed = checked.is_none();
    let (plan, left_out) = checked.unwrap_or_else(|| {
        rows.clear();
        open.clear();
        (Vec::new(), Vec::new())
    });
    // A row or an ask saved before a team switch is not part of this day.
    rows.retain(|name, _| !left_out.contains(name));
    open.retain(|q| !left_out.contains(&text(q, "step")));
    let shown: Vec<(String, Value)> = plan
        .iter()
        .map(|name| {
            let row = rows.get(name).cloned();
            (name.clone(), row.unwrap_or_else(|| status::blank(name)))
        })
        .chain(
            rows.iter()
                .filter(|(name, _)| !plan.contains(name))
                .map(|(name, row)| (name.clone(), row.clone())),
        )
        .collect();

    let mut needs: Vec<J> = open
        .iter()
        .map(|q| {
            let step = text(q, "step");
            let link = rows
                .get(&step)
                .map(|row| text(row, "link"))
                .unwrap_or_default();
            // A carried or previously interrupted row question can lag the row.
            let ask = rows
                .get(&step)
                .filter(|_| text(q, "id") == questions::row_id(&step))
                .map(|row| text(row, "needs_you"))
                .filter(|ask| !ask.is_empty())
                .unwrap_or_else(|| text(q, "text"));
            need(&step, ask, link, text(q, "age"))
        })
        .collect();
    let mut steps = Vec::new();
    for (name, row) in &shown {
        let mut state = text(row, "status");
        if state == "running" && older_than_limit(&text(row, "at"), now) {
            state = "stale".into();
        }
        let asked = open.iter().any(|q| text(q, "step") == *name);
        let words = [text(row, "needs_you"), text(row, "next")]
            .into_iter()
            .find(|words| !words.is_empty());
        let waits = !text(row, "needs_you").is_empty() || state == "blocked" || state == "failed";
        // An ask the owner closed stays closed while the row still holds it.
        let ident = questions::row_id(name);
        let answered = closed
            .iter()
            .any(|q| text(q, "id") == ident && text(q, "text") == text(row, "needs_you"));
        if waits && !asked && !answered {
            let words = words.unwrap_or_else(|| text(row, "summary"));
            needs.push(need(name, words, text(row, "link"), String::new()));
        }
        let mut item: Vec<(&str, J)> = vec![("step", json::s(name.as_str()))];
        item.push(("status", json::s(state)));
        for key in ["summary", "needs_you", "link", "started", "ended", "next"] {
            item.push((key, json::s(text(row, key))));
        }
        item.push((
            "seconds",
            row.get("seconds")
                .and_then(Value::as_i64)
                .map_or(J::Null, J::Int),
        ));
        steps.push(json::obj(item));
    }

    let waiting = drafts(ctx, now);
    let drafts_failed = waiting.is_none();
    needs.extend(waiting.into_iter().flatten());
    let goals = goals_of(ctx);
    let goal_lines = status::goal_lines(root, day).map_err(|error| error.message)?;

    let stamps: Vec<String> = shown
        .iter()
        .filter(|(_, row)| text(row, "status") == "running")
        .map(|(_, row)| text(row, "at"))
        .chain([updated_at.clone()])
        .collect();
    let zone = careerbrew_tutor::local_zone(root);
    let refresh = refresh_in(now, zone, stamps.iter().map(String::as_str));
    let sections = SECTIONS
        .iter()
        .map(|&(id, title)| {
            let mut section = vec![("id", json::s(id)), ("title", json::s(title))];
            let mut warnings = Vec::new();
            if plan_failed && matches!(id, "needs_you" | "steps") {
                warnings.push(
                    "Could not verify the team plan. Saved steps and questions are hidden. Check work settings and plugins, then retry.",
                );
            }
            if drafts_failed && id == "needs_you" {
                warnings.push("Saved drafts could not be read. Check access or repair the drafts. Run careerbrew work session list.");
            }
            if goals.is_none() && matches!(id, "commitments" | "projects") {
                warnings.push("Could not read project goals. Check saved projects, then retry.");
            }
            if !warnings.is_empty() {
                section.push(("warning", json::s(warnings.join(" "))));
            }
            json::obj(section)
        })
        .collect();
    Ok(json::obj(vec![
        ("day", json::s(day.format("%Y-%m-%d").to_string())),
        ("version", version.map_or(J::Null, J::Int)),
        ("updated_at", json::s(updated_at)),
        ("stale_after_minutes", J::Int(STALE_AFTER_MINUTES)),
        ("refresh_in_seconds", refresh.map_or(J::Null, J::Int)),
        ("sections", J::List(sections)),
        ("needs_you", J::List(needs)),
        ("goal_of", strings(goals.unwrap_or_default())),
        ("goal_lines", strings(goal_lines)),
        ("steps", J::List(steps)),
    ]))
}
