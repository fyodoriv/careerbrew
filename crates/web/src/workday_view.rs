//! `GET /api/workday` (#1, #2): the state of the work day that `day update`
//! writes. It reads only. The web view adds goals, promises, projects and
//! the day log from their own routes, in the order of `SECTIONS`.

use crate::json::{self, J};
use chrono::{DateTime, Duration, FixedOffset, NaiveDate, Offset};
use serde_json::{json as value, Value};
use std::collections::BTreeSet;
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

/// The step names of today's plan in plan order, as `day update` builds them.
/// None when the settings or a plugin give no plan: the saved rows then stand
/// alone.
fn planned(root: &Path, day: NaiveDate) -> Option<Vec<String>> {
    use careerbrew_workday::{read_json, read_yaml, stages, steps};
    let settings = read_yaml(root, "settings.yaml", value!({})).ok()?;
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
    Some(plan.iter().map(|step| text(step, "step")).collect())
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

/// The view of one day. An error is the text the reader needs: a damaged
/// file, or a schema version that is too new.
pub fn view(root: &Path, now: DateTime<FixedOffset>) -> Result<J, String> {
    use careerbrew_workday::{questions, status};
    let day = now.date_naive();
    let (version, updated_at) = status::header(root, day).map_err(|error| error.message)?;
    let rows = status::stored(root, day).map_err(|error| error.message)?;
    let records = questions::listed(root, day, true).map_err(|error| error.message)?;
    let (closed, open): (Vec<Value>, Vec<Value>) = records
        .into_iter()
        .partition(|q| !text(q, "closed").is_empty());
    let plan = planned(root, day).unwrap_or_default();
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
            need(&step, text(q, "text"), link, text(q, "age"))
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
        .map(|(id, title)| json::obj(vec![("id", json::s(*id)), ("title", json::s(*title))]))
        .collect();
    Ok(json::obj(vec![
        ("day", json::s(day.format("%Y-%m-%d").to_string())),
        ("version", version.map_or(J::Null, J::Int)),
        ("updated_at", json::s(updated_at)),
        ("stale_after_minutes", J::Int(STALE_AFTER_MINUTES)),
        ("refresh_in_seconds", refresh.map_or(J::Null, J::Int)),
        ("sections", J::List(sections)),
        ("needs_you", J::List(needs)),
        ("steps", J::List(steps)),
    ]))
}
