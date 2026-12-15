//! Typed seam for sent-Tomorrow promise writes (Python `day/pm_promises.py`).
//!
//! The sent-day transaction calls `PromiseRecorder::record` while it holds
//! the canonical sent-day lock; a recorder takes the project-file lock next.
//! ProsePromises handles synthetic prose histories without parent projects.
//! Production dispatch stays with the existing CLI adapters.

use crate::{splitlines, strip, truthy, words, Result};
use careerbrew_projects::{projects, promises::name_for, ProjectError, Result as ProjectResult};
use careerbrew_vault::{canon::Canon, helpers::digest};
use chrono::{Datelike, Duration, NaiveDate};
use regex::Regex;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::LazyLock;

static BULLET: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\s*(?:[-*•–]|\d+[.)])\s+(.+)$").expect("bullet"));
static NAMED_TOMORROW: LazyLock<Regex> = LazyLock::new(|| {
    let weekday = r"(?:mon(?:day)?|tue(?:sday)?|wed(?:nesday)?|thu(?:rsday)?|fri(?:day)?|sat(?:urday)?|sun(?:day)?)";
    Regex::new(&format!(
        r"^(?:tomorrow[ \t]+(?:\({weekday}\)|-[ \t]+{weekday}))$"
    ))
    .expect("named tomorrow")
});

fn heading(line: &str) -> String {
    let trimmed = strip(line).trim_matches(|c| matches!(c, '#' | '*' | '_' | ' ' | ':'));
    crate::casefold(trimmed)
}

/// The Tomorrow bullets of a sent PM update (Python `pm_promises.bullets`).
pub fn bullets(value: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let (mut active, mut active_plain) = (false, false);
    for line in splitlines(value) {
        let head = heading(&line);
        let matched = BULLET.captures(&line);
        if head == "tomorrow" {
            if active && !active_plain {
                break;
            }
            active = true;
            active_plain = true;
            continue;
        }
        if matched.is_none() && (head == "next week" || NAMED_TOMORROW.is_match(&head)) {
            if active {
                break;
            }
            active = true;
            continue;
        }
        if !active || strip(&line).is_empty() {
            continue;
        }
        let Some(captures) = matched else {
            if line.chars().next().is_some_and(crate::is_py_space) && !found.is_empty() {
                let extra = words(&line).join(" ");
                let last = found.last_mut().expect("found");
                last.push(' ');
                last.push_str(&extra);
                continue;
            }
            break;
        };
        let title = words(&captures[1]).join(" ");
        if !found.contains(&title) {
            found.push(title);
        }
    }
    found
}

/// A sent-day promise writer. Callers hold the sent-day lock.
pub trait PromiseRecorder {
    fn record(&self, root: &Path, day: &str, text: &str, revision: &str) -> Result<()>;
}

/// Invocation-scoped component writer for promise-only project stores.
pub struct ProsePromises;

fn unsupported() -> ProjectError {
    ProjectError::new("PromiseSeamUnsupported", "unsupported PM promise input")
}

fn today_bullets(text: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let mut active = false;
    for line in splitlines(text) {
        if heading(&line) == "today" {
            active = true;
        } else if active && !strip(&line).is_empty() {
            if !BULLET.is_match(&line)
                && (lines.is_empty() || !line.starts_with(crate::is_py_space))
            {
                break;
            }
            lines.push(line);
        }
    }
    bullets(&format!("Tomorrow\n{}", lines.join("\n")))
}

fn workday(day: NaiveDate, settings: &Value, direction: i64) -> ProjectResult<String> {
    for offset in 1..=7 {
        let date = day
            .checked_add_signed(Duration::days(direction * offset))
            .ok_or_else(unsupported)?;
        let weekday = date.weekday().num_days_from_monday();
        let active = match settings.get("work_days") {
            Some(Value::Array(days)) => days.contains(&json!(weekday)),
            None => weekday < 5,
            _ => return Err(unsupported()),
        };
        if active {
            return Ok(date.to_string());
        }
    }
    Err(unsupported())
}

fn identity(title: &str) -> ProjectResult<String> {
    let key = title.to_ascii_lowercase();
    if !title.is_ascii() || key.contains("http://") || key.contains("https://") {
        return Err(unsupported());
    }
    Ok(digest(&[Canon::Bool(false), Canon::Str(key)])?)
}

fn promise_name(every: &Value, day: &str, title: &str, id: &str) -> ProjectResult<String> {
    let key = title.to_ascii_lowercase();
    let legacy = name_for(&format!("pm-update:{day}:{key}"));
    let typed = name_for(&format!("pm-update:prose-v3:{day}:{key}"));
    let previous = name_for(&format!("pm-update:prose:{day}:{key}"));
    for name in [&typed, &previous, &legacy] {
        let row = &every[name];
        let p = &row["promise"];
        if p["source"] == "pm-update"
            && p["pm_day"] == day
            && (p["identity_digest"] == id
                || (p["identity_digest"].is_null()
                    && row["title"]
                        .as_str()
                        .is_some_and(|t| t.eq_ignore_ascii_case(title))))
        {
            return Ok(name.clone());
        }
    }
    if every.get(&legacy).is_none() {
        Ok(legacy)
    } else if every.get(&typed).is_none() {
        Ok(typed)
    } else {
        Err(ProjectError::project("a PM promise id belongs to another identity; preserve it and repair the promise identity"))
    }
}

struct SentDay<'a> {
    day: &'a str,
    revision: &'a str,
    prior: String,
    due: String,
    today: BTreeSet<String>,
    tomorrow: BTreeMap<String, String>,
}

impl SentDay<'_> {
    // A repeated commitment moves only when it identifies exactly one earlier promise.
    fn observe(&self, every: &mut Value) -> ProjectResult<BTreeSet<String>> {
        let mut suppressed = BTreeSet::new();
        if self.revision.is_empty() {
            return Ok(suppressed);
        }
        let mut same_day = BTreeSet::new();
        let mut eligible = BTreeMap::<String, Vec<String>>::new();
        for (name, row) in every.as_object().ok_or_else(unsupported)? {
            let p = &row["promise"];
            if p["source"] != "pm-update" || truthy(row.get("archived_at")) {
                continue;
            }
            let Some(id) = p["identity_digest"].as_str().filter(|s| !s.is_empty()) else {
                continue;
            };
            let source_day = p["pm_day"].as_str().ok_or_else(unsupported)?;
            if source_day == self.day {
                same_day.insert(id.to_owned());
            } else if source_day < self.day
                && (source_day == self.prior
                    || p["due"] == self.day
                    || self.today.contains(id)
                    || self.tomorrow.contains_key(id))
            {
                eligible.entry(id.into()).or_default().push(name.clone());
            }
        }
        for (id, names) in eligible {
            let today = self.today.contains(&id);
            let tomorrow = self.tomorrow.contains_key(&id);
            let state = if !today && !tomorrow {
                "not-mentioned"
            } else if today && tomorrow || names.len() != 1 || same_day.contains(&id) {
                "ambiguous"
            } else if today {
                "done"
            } else {
                suppressed.insert(id);
                "moved"
            };
            let due = if state == "moved" {
                self.due.as_str()
            } else {
                ""
            };
            for name in names {
                let p = &mut every[name]["promise"];
                if ["pm_observation", "pm_decision"]
                    .iter()
                    .any(|k| p[*k]["day"].as_str().unwrap_or_default() > self.day)
                {
                    continue;
                }
                p["pm_observation"] =
                    json!({"day":self.day,"revision":self.revision,"state":state,"due":due});
            }
        }
        Ok(suppressed)
    }

    fn sync(&self, every: &mut Value) -> ProjectResult<()> {
        let suppressed = self.observe(every)?;
        let records = every.as_object().ok_or_else(unsupported)?;
        let mut pending = BTreeSet::new();
        for row in records.values() {
            let p = &row["promise"];
            if p["source"] == "pm-update"
                && p["pm_decision"]["day"] == self.day
                && (self.revision.is_empty() || p["pm_decision"]["revision"] != self.revision)
            {
                if let Some(id) = p["identity_digest"].as_str() {
                    pending.insert(id);
                }
            }
        }
        let mut wanted = BTreeMap::new();
        for (id, title) in &self.tomorrow {
            let name = promise_name(every, self.day, title, id)?;
            if pending.contains(id.as_str()) && !records.contains_key(&name)
                || !pending.contains(id.as_str()) && suppressed.contains(id)
            {
                continue;
            }
            if wanted.insert(name, (id, title)).is_some() {
                return Err(unsupported());
            }
        }
        for (name, row) in every.as_object_mut().ok_or_else(unsupported)? {
            let p = &row["promise"];
            if p["source"] != "pm-update" || p["pm_day"] != self.day {
                continue;
            }
            if !wanted.contains_key(name) && !truthy(row.get("archived_at")) {
                row["promise"]["closed"] = json!("dropped");
                row["promise"]["pm_removed"] = json!(true);
                row["archived_at"] = json!(careerbrew_projects::stamp());
            } else if wanted.contains_key(name)
                && p["pm_removed"] == true
                && p["closed"] == "dropped"
            {
                let promise = row["promise"].as_object_mut().ok_or_else(unsupported)?;
                promise.remove("closed");
                promise.remove("pm_removed");
                row.as_object_mut()
                    .ok_or_else(unsupported)?
                    .remove("archived_at");
            }
        }
        for (name, (id, title)) in wanted {
            if every.get(&name).is_some() {
                continue;
            }
            let mut row = projects::new_record();
            row["kind"] = json!("promise");
            row["title"] = json!(strip(&careerbrew_projects::chars(title, 200)));
            row["promise"] = json!({"source":"pm-update","pm_day":self.day,"identity_digest":id,
                "event":format!("pm-update:{}:{name}",self.day),"due":self.due,"weight":100,
                "to":"","made_at":format!("{}T00:00:00",self.day),"steps":{}});
            every[name] = row;
        }
        Ok(())
    }
}

impl PromiseRecorder for ProsePromises {
    fn record(&self, root: &Path, day: &str, text: &str, revision: &str) -> Result<()> {
        let date = crate::iso_day(day)?;
        let settings = careerbrew_feed::read_yaml(root, "settings.yaml", json!({}))?;
        let mut tomorrow = BTreeMap::new();
        for title in bullets(text) {
            tomorrow.entry(identity(&title)?).or_insert(title);
        }
        let sent = SentDay {
            day,
            revision,
            prior: workday(date, &settings, -1)?,
            due: workday(date, &settings, 1)?,
            today: today_bullets(text)
                .iter()
                .map(|title| identity(title))
                .collect::<ProjectResult<_>>()?,
            tomorrow,
        };
        projects::with_lock(root, || {
            let original = projects::load(root)?;
            if original
                .as_object()
                .ok_or_else(unsupported)?
                .values()
                .any(|row| row["kind"] != "promise")
            {
                return Err(unsupported());
            }
            let mut every = original.clone();
            sent.sync(&mut every)?;
            if every != original {
                projects::save(root, &every)?;
            }
            Ok(())
        })?;
        Ok(())
    }
}

pub(crate) fn proposal_id(name: &str, promise: &Value) -> ProjectResult<String> {
    let hash = digest(&[
        Canon::Str(name.into()),
        careerbrew_setup::value::to_canon(promise),
    ])?;
    Ok(format!("pm-outcome-{hash}"))
}

fn stale() -> ProjectError {
    ProjectError::project("PM promise proposal is no longer current")
}

/// Component transaction for a confirmed done or moved proposal. Callers
/// own confirmation. A stale decision needs a separate resolution.
pub fn accept(root: &Path, proposal: &str) -> Result<()> {
    use crate::pm_learn;
    let records = projects::load(root)?;
    for (name, row) in records.as_object().ok_or_else(unsupported)? {
        let p = &row["promise"];
        let obs = &p["pm_observation"];
        if !obs.is_object() || proposal_id(name, p)? != proposal {
            continue;
        }
        let day = obs["day"].as_str().ok_or_else(stale)?;
        return pm_learn::with_sent_lock(root, day, || {
            let feed_lock = careerbrew_feed::feed::feed_dir(root).join(".lock");
            careerbrew_vault::lock::with_exact_lock(&feed_lock, || {
                let revision = pm_learn::outcome_revision_locked(root, day)?;
                if revision.is_empty() {
                    return Err(stale().into());
                }
                projects::with_lock(root, || {
                    let mut every = projects::load(root)?;
                    let row = every.get_mut(name).ok_or_else(stale)?;
                    let p = &row["promise"];
                    let observed = &p["pm_observation"];
                    if truthy(row.get("archived_at"))
                        || observed["revision"] != revision
                        || !matches!(observed["state"].as_str(), Some("done" | "moved"))
                        || proposal_id(name, p)? != proposal
                        || p["pm_decision"]["revision"] == revision
                    {
                        return Err(stale());
                    }
                    let mut decision = observed.clone();
                    let stamp = careerbrew_projects::stamp();
                    decision["accepted_at"] = json!(stamp);
                    if decision["state"] == "moved" {
                        let p = &mut row["promise"];
                        if p.get("original_due").is_none() {
                            p["original_due"] = p.get("due").ok_or_else(unsupported)?.clone();
                        }
                        p["due"] = decision["due"].clone();
                        p["pm_moved"] = json!(true);
                    } else {
                        row["promise"]["closed"] = json!("done");
                        row["archived_at"] = json!(stamp);
                    }
                    row["promise"]["pm_decision"] = decision;
                    projects::save(root, &every)
                })?;
                Ok(())
            })?
        });
    }
    Err(stale().into())
}
