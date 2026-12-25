//! A correction is valid only for the same sent receipt and set of projects.
use super::{effective_work_days, identity, promise_name, stale, unsupported, workday, Parents};
use crate::{iso_day, pm_learn, truthy, Result};
use careerbrew_projects::{projects, Result as ProjectResult};
use careerbrew_setup::value::to_canon;
use careerbrew_vault::{canon::Canon, helpers::digest};
use serde_json::{json, Value};
use std::path::Path;

fn valid_day(value: &Value) -> bool {
    value
        .as_str()
        .is_some_and(|s| iso_day(s).is_ok_and(|d| d.to_string() == s && !s.starts_with("0000")))
}

fn context(
    root: &Path,
    every: &Value,
    name: &str,
    revision: &str,
    body: &str,
) -> Result<Option<Value>> {
    let row = &every[name];
    let p = &row["promise"];
    let decision = &p["pm_decision"];
    let id = &p["identity_digest"];
    let day = &decision["day"];
    if revision.is_empty()
        || decision["revision"] == revision
        || !truthy(decision.get("revision"))
        || row["kind"] != "promise"
        || p["source"] != "pm-update"
        || !truthy(Some(id))
        || !matches!(decision["state"].as_str(), Some("done" | "moved"))
        || !(p["closed"].is_null() || matches!(p["closed"].as_str(), Some("" | "done" | "dropped")))
        || truthy(p.get("closed")) != truthy(row.get("archived_at"))
        || !valid_day(day)
        || !valid_day(&p["due"])
        || !valid_day(p.get("original_due").unwrap_or(&p["due"]))
        || decision["state"] == "moved" && !valid_day(&decision["due"])
        || decision["accepted_at"]
            .as_str()
            .and_then(crate::parse_iso)
            .is_none()
    {
        return Ok(None);
    }
    let mut matches = json!({});
    let mut same = None;
    for (key, item) in every.as_object().ok_or_else(unsupported)? {
        let other = &item["promise"];
        if other["source"] != "pm-update" || &other["identity_digest"] != id {
            continue;
        }
        if &other["pm_day"] == day {
            if same.replace(key).is_some()
                || key == name
                || truthy(item.get("archived_at"))
                || (&other["pm_decision"]["day"] == day
                    && other["pm_decision"]["revision"] != revision)
            {
                return Ok(None);
            }
        } else if key != name {
            return Ok(None);
        }
        matches[key] = item.clone();
    }
    let mut candidate = Value::Null;
    let day = day.as_str().unwrap();
    for title in super::bullets(body) {
        let key = identity(&title)?;
        if id != &key {
            continue;
        }
        let next = promise_name(every, day, &title, &key)?;
        if same.is_some_and(|s| s != &next) {
            return Ok(None);
        }
        let settings = careerbrew_feed::read_yaml(root, "settings.yaml", json!({}))?;
        let days = effective_work_days(root, &settings)?;
        let due = workday(iso_day(day)?, days.as_ref(), 1)?;
        if let Some(existing) = every.get(&next) {
            let prior = &existing["promise"];
            if matches.get(&next).is_none()
                || existing["kind"] != "promise"
                || truthy(prior.get("closed"))
                || truthy(prior.get("pm_removed"))
                || prior["due"] != due
            {
                return Ok(None);
            }
        }
        let parents = Parents::load(root)?;
        candidate = super::candidate(&parents, every, day, &next, &title, &key, &due);
        break;
    }
    if same.is_some() && candidate.is_null() {
        return Ok(None);
    }
    Ok(Some(json!({"candidate":candidate,"matches":matches})))
}

fn options(name: &str, row: &Value, revision: &str, ctx: &Value) -> ProjectResult<Vec<Value>> {
    let p = &row["promise"];
    let candidate = &ctx["candidate"];
    let mut choices = Vec::new();
    for choice in ["keep", "reopen", "drop"] {
        let hash = digest(&[
            Canon::Str(name.into()),
            to_canon(row),
            Canon::Str(revision.into()),
            Canon::Str(choice.into()),
            to_canon(ctx),
        ])?;
        let due = match choice {
            "keep" if p["pm_decision"]["state"] == "moved" => &p["pm_decision"]["due"],
            "reopen" => p.get("original_due").unwrap_or(&p["due"]),
            _ => &Value::Null,
        };
        choices.push(json!({
            "choice": choice,
            "id": format!("pm-resolution-{hash}"),
            "due": due.as_str().unwrap_or_default(),
            "separate_due": candidate["promise"]["due"].as_str().unwrap_or_default(),
            "separate_existing": candidate["name"].as_str().is_some_and(|s|ctx["matches"].get(s).is_some())
        }));
    }
    Ok(choices)
}

fn apply(every: &mut Value, name: &str, ctx: &Value, choice: &str) -> ProjectResult<()> {
    let candidate = &ctx["candidate"];
    if let Some(next) = candidate["name"].as_str() {
        if every.get(next).is_none() {
            every[next] = super::record_from(candidate);
        }
    }
    let row = &mut every[name];
    let p = &mut row["promise"];
    let mut decision = p["pm_decision"].take();
    let stamp = careerbrew_projects::stamp();
    decision["resolution"] = json!(choice);
    decision["resolved_at"] = json!(stamp);
    let fields = p.as_object_mut().ok_or_else(stale)?;
    fields.remove("pm_decision");
    fields.remove("pm_observation");
    fields
        .entry("pm_decision_history")
        .or_insert_with(|| json!([]))
        .as_array_mut()
        .ok_or_else(stale)?
        .push(decision.clone());
    match choice {
        "keep" if decision["state"] == "done" => {
            p["manual_kept_day"] = decision["day"].clone();
            p["closed"] = json!("done");
            row["archived_at"] = decision["accepted_at"].clone();
        }
        "keep" | "reopen" => {
            fields.remove("closed");
            fields.remove("manual_kept_day");
            if choice == "keep" {
                p["due"] = decision["due"].clone();
                p["pm_moved"] = json!(true);
            } else {
                fields.remove("pm_removed");
                fields.remove("pm_moved");
                p["due"] = p.get("original_due").unwrap_or(&p["due"]).clone();
            }
            row.as_object_mut().ok_or_else(stale)?.remove("archived_at");
        }
        "drop" => {
            fields.remove("pm_moved");
            fields.remove("manual_kept_day");
            p["closed"] = json!("dropped");
            row["archived_at"] = json!(stamp);
        }
        _ => return Err(stale()),
    }
    Ok(())
}

/// Read the choices for one corrected receipt. A caller that supplies a
/// confirmed proposal applies it under the sent-day, feed and project locks.
pub fn review(root: &Path, name: &str, day: &str, proposal: Option<&str>) -> Result<Vec<Value>> {
    review_with(root, name, day, proposal, projects::save_added)
}

pub(super) fn review_with(
    root: &Path,
    name: &str,
    day: &str,
    proposal: Option<&str>,
    save: super::SaveProjects,
) -> Result<Vec<Value>> {
    iso_day(day)?;
    pm_learn::with_sent_lock(root, day, || {
        let feed_lock = careerbrew_feed::feed::feed_dir(root).join(".lock");
        careerbrew_vault::lock::with_exact_lock(&feed_lock, || {
            let revision = pm_learn::outcome_revision_locked(root, day)?;
            if revision.is_empty() {
                return Ok(Vec::new());
            }
            let body =
                crate::store_read_text(root, &pm_learn::sent_relative(day))?.unwrap_or_default();
            let mut every = projects::load(root)?;
            if every[name]["promise"]["pm_decision"]["day"] != day {
                return Ok(Vec::new());
            }
            let Some(ctx) = context(root, &every, name, &revision, &body)? else {
                return Ok(Vec::new());
            };
            let choices = options(name, &every[name], &revision, &ctx)?;
            if let Some(choice) = choices.iter().find(|c| c["id"].as_str() == proposal) {
                projects::with_lock(root, || {
                    if projects::load(root)? != every {
                        return Err(stale());
                    }
                    apply(
                        &mut every,
                        name,
                        &ctx,
                        choice["choice"].as_str().ok_or_else(stale)?,
                    )?;
                    save(root, &every, &[])
                })?;
            }
            Ok(choices)
        })?
    })
}
