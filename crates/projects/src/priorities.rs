//! Task estimates, ranking, impact records and completion.

use crate::{
    field, float, now, project_priority, projects, read_yaml, stamp, text, ProjectError, Result,
};
use careerbrew_vault::canon::Canon;
use chrono::NaiveDate;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

#[allow(dead_code)]
#[path = "../../cbcli/src/pyyaml.rs"]
pub(crate) mod pyyaml;

pub const MAX_HOURS: f64 = 200.0;
pub const MAX_RATIO: f64 = 10.0;

pub fn hours(value: &Value) -> Result<f64> {
    let hours = float(value).ok_or_else(|| ProjectError::value("hours must be a number"))?;
    if !hours.is_finite() || !(0.05..=MAX_HOURS).contains(&hours) {
        return Err(ProjectError::value(
            "hours must be a number from 0.05 to 200",
        ));
    }
    Ok(hours)
}

pub fn hours_text(value: &str) -> Result<f64> {
    hours(&json!(value))
}

pub fn estimate(task: &Value) -> f64 {
    let estimate = field(task, "estimate_h").and_then(float).unwrap_or(1.0);
    if estimate.is_finite() && estimate > 0.0 && estimate <= MAX_HOURS {
        estimate
    } else {
        1.0
    }
}

pub fn is_web(url: &str) -> bool {
    let url = url.trim();
    url.split_once("://").is_some_and(|(scheme, rest)| {
        ["http", "https"]
            .iter()
            .any(|known| scheme.eq_ignore_ascii_case(known))
            && rest.split('/').next().is_some_and(|host| !host.is_empty())
    })
}

pub fn parse_link(value: &str) -> Value {
    parse_link_with_terms(value, &[])
}

/// Keep the address whole, with the same privacy rule as legacy links.
pub fn parse_link_with_terms(value: &str, terms: &[String]) -> Value {
    use careerbrew_policy::outputs::{cut, uncut};
    let value = value.split_whitespace().collect::<Vec<_>>().join(" ");
    let (label, url) = link_parts(&value);
    json!({"label": cut(label, 80, terms), "url": uncut(url, 300, terms)})
}

fn link_parts(value: &str) -> (&str, &str) {
    if is_web(value) {
        return ("", value);
    }
    if let Some((label, rest)) = value.split_once('=') {
        if !label.trim().is_empty() && is_web(rest) {
            return (label.trim(), rest.trim());
        }
    }
    ("", value)
}

/// `priorities._short`: the host and the last path part, as `urlsplit` reads
/// them. The query, the fragment, a user name and a port are left out. A URL
/// with no host stays as written.
fn short(url: &str) -> String {
    if !is_web(url) {
        return url.into();
    }
    let rest = url.split_once("://").map(|(_, rest)| rest).unwrap_or(url);
    let rest = rest.split(['?', '#']).next().unwrap_or_default();
    let mut parts = rest.split('/');
    let netloc = parts.next().unwrap_or_default();
    let host = netloc.rsplit_once('@').map_or(netloc, |(_, host)| host);
    let host = match host.strip_prefix('[') {
        Some(address) => address.split(']').next(),
        None => host.split(':').next(),
    };
    let host = host.unwrap_or_default().to_lowercase();
    if host.is_empty() {
        return url.into();
    }
    let path = parts.filter(|part| !part.is_empty()).collect::<Vec<_>>();
    match path.as_slice() {
        [] => host,
        [one] => format!("{host}/{one}"),
        many => format!("{host}/…/{}", many[many.len() - 1]),
    }
}

pub fn links(task: &Value) -> Vec<Value> {
    read_links(task, None)
}

/// Check the full label and address before parsing can shorten a text link.
/// Only an over-limit field needs the request's redaction terms.
pub fn display_links<'a>(
    task: &Value,
    terms: impl FnOnce() -> Option<&'a [String]>,
) -> Option<Vec<Value>> {
    let needs_terms = |label: &str, url: &str| {
        !url.trim().is_empty()
            && (url.chars().nth(300).is_some()
                || label.chars().nth(80).is_some()
                || (label.is_empty() && short(url).chars().nth(80).is_some()))
    };
    for link in task["links"].as_array().into_iter().flatten() {
        let long = if let Some(value) = link.as_str() {
            let value = value.split_whitespace().collect::<Vec<_>>().join(" ");
            let (label, url) = link_parts(&value);
            needs_terms(label, url)
        } else {
            needs_terms(&text(field(link, "label")), &text(field(link, "url")))
        };
        if long {
            return Some(read_links(task, Some(terms()?)));
        }
    }
    Some(links(task))
}

fn read_links(task: &Value, display: Option<&[String]>) -> Vec<Value> {
    use careerbrew_policy::outputs::{cut, uncut};
    let mut out = Vec::new();
    for raw in task["links"].as_array().into_iter().flatten() {
        let link = if raw.is_string() {
            parse_link_with_terms(&text(Some(raw)), display.unwrap_or_default())
        } else {
            raw.clone()
        };
        let url = text(field(&link, "url"));
        if !url.trim().is_empty() {
            let label = text(field(&link, "label"));
            let label = if label.is_empty() { short(&url) } else { label };
            if let Some(terms) = display {
                out.push(json!({"label":cut(&label, 80, terms), "url":uncut(&url, 300, terms)}));
            } else {
                out.push(json!({"label":label, "url":url}));
            }
        }
    }
    out
}

/// All task writers share Python's sibling lock, including the native CLI and web routes.
pub fn lock_tasks(root: &Path) -> std::io::Result<std::fs::File> {
    let path = careerbrew_vault::lock::lock_path(&root.join("work/tasks.yaml"));
    careerbrew_vault::lock::acquire_exact(&path)
}

/// Ignore unrelated legacy IDs. Refuse overflow instead of recycling a number.
pub fn next_id<'a>(ids: impl Iterator<Item = &'a str>) -> Option<String> {
    // CPython reads and writes an `int` of at most this many digits.
    const MOST_DIGITS: usize = 4300;
    // The highest number as digits without leading zeros: "" is zero.
    let mut highest = "";
    for suffix in ids.filter_map(|id| id.strip_prefix('t')) {
        if !suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_digit()) {
            if suffix.len() > MOST_DIGITS {
                return None;
            }
            let number = suffix.trim_start_matches('0');
            if (number.len(), number) > (highest.len(), highest) {
                highest = number;
            }
        }
    }
    let kept = highest.trim_end_matches('9');
    let zeros = "0".repeat(highest.len() - kept.len());
    let next = match kept.chars().last() {
        Some(last) => format!(
            "{}{}{zeros}",
            &kept[..kept.len() - 1],
            (last as u8 + 1) as char
        ),
        None => format!("1{zeros}"),
    };
    (next.len() <= MOST_DIGITS).then(|| format!("t{next:0>3}"))
}

/// Normalize a legacy single link in memory. The next task write persists it.
pub fn migrate_link(task: &mut Value) {
    let Some(old) = task
        .as_object_mut()
        .and_then(|object| object.remove("link"))
    else {
        return;
    };
    if !crate::truthy(Some(&old)) {
        return;
    }
    let old = text(Some(&old));
    let old = old
        .split(careerbrew_setup::redaction::py_space)
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let mut links = task["links"].as_array().cloned().unwrap_or_default();
    if !old.is_empty()
        && !links.iter().any(|link| {
            text(field(link, "url")) == old || (link.is_string() && text(Some(link)) == old)
        })
    {
        links.insert(0, json!({"label": "", "url": old}));
        task["links"] = Value::Array(links);
    }
}

/// Why the next save would drop what a parsed tasks file holds: the message
/// names the line, never a value. An absent or empty file holds no tasks.
pub fn wrong_shape(value: &Canon, text: &str) -> Option<String> {
    let empty = |value: &Canon| match value {
        Canon::Null => true,
        Canon::Map(pairs) => pairs.is_empty(),
        Canon::List(items) => items.is_empty(),
        _ => false,
    };
    if empty(value) {
        return None;
    }
    let tasks = match value {
        Canon::Map(pairs) => pairs
            .iter()
            .find(|(key, _)| matches!(key, Canon::Str(key) if key == "tasks"))
            .map(|(_, tasks)| tasks),
        _ => None,
    };
    let (path, wrong): (&[&str], _) = match tasks {
        Some(Canon::List(_)) => return None,
        Some(tasks) if empty(tasks) => return None,
        Some(_) => (&["tasks"], "key tasks is not a list"),
        None => (&[], "has no tasks: key"),
    };
    let line = careerbrew_vault::damaged::line_of(text, "yaml", path).unwrap_or(1);
    let message = careerbrew_vault::damaged::message(
        "work/tasks.yaml",
        &format!("line {line}"),
        wrong,
        "correct it with careerbrew data edit work/tasks.yaml",
    );
    // Each caller adds its own "error: " when it prints.
    Some(message.trim_start_matches("error: ").to_owned())
}

pub fn load(root: &Path) -> Result<Vec<Value>> {
    let data = read_yaml(root, "work/tasks.yaml", json!({"tasks": []}))?;
    let mut tasks = data["tasks"].as_array().cloned().unwrap_or_default();
    for task in &mut tasks {
        migrate_link(task);
    }
    Ok(tasks)
}

/// The tasks for a change that saves them back. A reader takes a file of
/// another shape as "no tasks"; a save would drop what it holds, so it stops.
pub fn load_to_save(root: &Path) -> Result<Vec<Value>> {
    let context = crate::context()?;
    let store = context.store();
    let path = root.join("work/tasks.yaml");
    let saved = store.read_yaml(&path, Canon::Null, true)?;
    let text = store.read_text(&path, Some(""), true)?.unwrap_or_default();
    match wrong_shape(&saved, &text) {
        Some(message) => Err(ProjectError::value(message)),
        None => load(root),
    }
}

pub fn save(root: &Path, tasks: &[Value]) -> Result<()> {
    let context = crate::context()?;
    let store = context.store();
    let path = root.join("work/tasks.yaml");
    let current = store.read_yaml(&path, Canon::Null, false)?;
    let key = Canon::Str("tasks".into());
    let mut original = BTreeMap::new();
    if let Canon::Map(fields) = &current {
        if let Some((_, Canon::List(rows))) = fields.iter().find(|(name, _)| *name == key) {
            for row in rows {
                if let Canon::Map(fields) = row {
                    if let Some((_, Canon::Str(id))) = fields
                        .iter()
                        .find(|(name, _)| *name == Canon::Str("id".into()))
                    {
                        original.entry(id.as_str()).or_insert(row);
                    }
                }
            }
        }
    }
    let rows = tasks
        .iter()
        .map(|task| {
            let previous = task["id"].as_str().and_then(|id| original.get(id).copied());
            if previous.is_some() {
                return retain_yaml_order(previous, task);
            }
            const NEW_TASK_FIELDS: &[&str] = &[
                "id",
                "title",
                "impact",
                "urgency",
                "estimate_h",
                "competencies",
                "due",
                "status",
                "source",
                "added_at",
                "why",
                "links",
            ];
            let mut fields = Vec::new();
            if let Some(task) = task.as_object() {
                for name in NEW_TASK_FIELDS {
                    if let Some(value) = task.get(*name) {
                        fields.push((
                            Canon::Str((*name).into()),
                            careerbrew_setup::value::to_canon(value),
                        ));
                    }
                }
                for (name, value) in task {
                    if !NEW_TASK_FIELDS.contains(&name.as_str()) {
                        fields.push((
                            Canon::Str(name.clone()),
                            careerbrew_setup::value::to_canon(value),
                        ));
                    }
                }
            }
            Canon::Map(fields)
        })
        .collect();
    let text = pyyaml::safe_dump(&Canon::Map(vec![(key, Canon::List(rows))]))
        .ok_or_else(|| ProjectError::value("could not write the task record"))?;
    store.write_text(&path, &text)?;
    Ok(())
}

/// A task edit uses JSON values. Keep unchanged YAML fields in their
/// original order and keep the type of values such as calendar dates.
fn retain_yaml_order(previous: Option<&Canon>, value: &Value) -> Canon {
    if let Some(previous) = previous {
        if careerbrew_setup::value::from_canon(previous) == *value {
            return previous.clone();
        }
        if let (Canon::Map(old), Value::Object(new)) = (previous, value) {
            let fields = old.iter().filter_map(|(name, before)| {
                let Canon::Str(name) = name else { return None };
                Some((
                    Canon::Str(name.clone()),
                    retain_yaml_order(Some(before), new.get(name)?),
                ))
            });
            let additions = new.iter().filter_map(|(name, after)| {
                let key = Canon::Str(name.clone());
                (!old.iter().any(|(existing, _)| *existing == key))
                    .then(|| (key, careerbrew_setup::value::to_canon(after)))
            });
            return Canon::Map(fields.chain(additions).collect());
        }
    }
    careerbrew_setup::value::to_canon(value)
}

pub fn is_open(task: &Value) -> bool {
    field(task, "status").is_none_or(|status| text(Some(status)) == "open")
}

pub fn add(
    root: &Path,
    title: &str,
    impact: i64,
    urgency: i64,
    estimate_h: Value,
    due: Option<&str>,
    links_in: &[String],
) -> Result<Value> {
    let estimate_h = hours(&estimate_h)?;
    if let Some(due) = due {
        crate::date(due)?;
    }
    let terms = careerbrew_setup::redaction::terms_for_print(root).map_err(ProjectError::value)?;
    let links = links_in
        .iter()
        .map(|value| parse_link_with_terms(value, &terms))
        .filter(|link| !text(field(link, "url")).is_empty())
        .take(8)
        .collect::<Vec<_>>();
    insert_task(
        root,
        json!({
            "title": title,
            "impact": impact,
            "urgency": urgency,
            "estimate_h": estimate_h,
            "competencies": [],
            "due": due,
            "status": "open",
            "source": "user",
            "added_at": now().to_rfc3339_opts(chrono::SecondsFormat::Secs, false),
            "why": "",
            "links": links,
        }),
    )
}

/// Assign the ID and save in one transaction for direct and inbox additions.
pub fn insert_task(root: &Path, mut task: Value) -> Result<Value> {
    let _lock = lock_tasks(root)?;
    let mut tasks = load_to_save(root)?;
    let id = next_id(tasks.iter().filter_map(|task| task["id"].as_str()))
        .ok_or_else(|| ProjectError::value("task ID too large"))?;
    task["id"] = json!(id);
    tasks.push(task.clone());
    save(root, &tasks)?;
    Ok(task)
}

pub fn rank(root: &Path, day: NaiveDate) -> Result<Vec<Value>> {
    rank_with(root, day, &|_, _| 0.0)
}

/// `priorities.rank`, with the caller's promotion bonus for a task's title and
/// ladder tags (the career crate has the ladder).
pub fn rank_with(
    root: &Path,
    day: NaiveDate,
    promo: &dyn Fn(&str, &[String]) -> f64,
) -> Result<Vec<Value>> {
    let push = crate::growth::push(root, day)?;
    let entries = project_priority::entries(root)?;
    let linked = projects::task_projects(root)?;
    let mut out = Vec::new();
    // Each score with the goal off, for `growth::capped`.
    let mut references = Vec::new();
    for task in load(root)? {
        if !is_open(&task) {
            continue;
        }
        let mut urgency = field(&task, "urgency").and_then(float).unwrap_or(3.0);
        if !urgency.is_finite() {
            urgency = 3.0;
        }
        let mut due_days = Value::Null;
        if let Some(due) = field(&task, "due")
            .and_then(Value::as_str)
            .and_then(|value| NaiveDate::parse_from_str(value, "%Y-%m-%d").ok())
        {
            let days = (due - day).num_days();
            due_days = json!(days);
            if days <= 2 {
                urgency += 3.0;
            }
        }
        let mut impact = field(&task, "impact").and_then(float).unwrap_or(3.0);
        if !impact.is_finite() {
            impact = 3.0;
        }
        let size = estimate(&task).max(0.25);
        let project = project_priority::of_task(&task, &linked, &entries);
        let project_bonus = project
            .as_ref()
            .map(|entry| {
                project_priority::bonus(
                    field(entry, "rank").and_then(Value::as_u64).unwrap_or(0) as usize,
                    entries.len(),
                )
            })
            .unwrap_or(0.0);
        let own = field(&task, "competencies")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|tag| text(Some(tag)))
            .collect::<Vec<_>>();
        let tags = crate::growth::ladder_tags(own.iter().cloned(), push.is_some());
        let title = text(field(&task, "title"));
        let promo_bonus = promo(&title, &tags);
        let goal_off_bonus = if tags == own {
            promo_bonus
        } else {
            promo(&title, &own)
        };
        let area = push.as_ref().and_then(|p| p.area_of(&task));
        let growth_bonus = match (&push, &area) {
            (Some(push), Some(_)) => push.bonus,
            _ => 0.0,
        };
        let score = crate::python_round(
            (impact + urgency + promo_bonus + project_bonus + growth_bonus) / size.sqrt(),
            2,
        );
        let mut row = task.clone();
        row["score"] = json!(score);
        row["promo_bonus"] = json!(crate::python_round(promo_bonus, 2));
        row["parts"] = json!({
            "impact": impact,
            "urgency": urgency,
            "due_days": due_days,
            "bonus": crate::python_round(promo_bonus, 2),
            "size_h": size,
            "project": project.as_ref().map(|entry| text(field(entry, "name"))),
            "project_rank": project.as_ref().and_then(|entry| field(entry, "rank")).cloned().unwrap_or(Value::Null),
            "projects": entries.len(),
            "project_bonus": project_bonus,
        });
        references.push(crate::python_round(
            (impact + urgency + goal_off_bonus + project_bonus) / size.sqrt(),
            2,
        ));
        if let Some(area) = area {
            row["parts"]["growth_bonus"] = json!(growth_bonus);
            row["parts"]["growth_area"] = json!(area);
        }
        out.push(row);
    }
    cap(&mut out, &references);
    out.sort_by(|a, b| {
        b["score"]
            .as_f64()
            .unwrap_or(0.0)
            .total_cmp(&a["score"].as_f64().unwrap_or(0.0))
            .then_with(|| text(field(a, "id")).cmp(&text(field(b, "id"))))
    });
    Ok(out)
}

/// `growth::capped` over ranked rows; a lowered bonus is shown as lowered.
fn cap(rows: &mut [Value], references: &[f64]) {
    let ids = rows
        .iter()
        .map(|row| text(field(row, "id")))
        .collect::<Vec<_>>();
    let score = |row: &Value| row["score"].as_f64().unwrap_or(0.0);
    let seen = rows
        .iter()
        .enumerate()
        .map(|(i, row)| {
            let due = row["parts"]["due_days"].as_i64().is_some_and(|d| d <= 2);
            (ids[i].as_str(), references[i], score(row), due)
        })
        .collect::<Vec<_>>();
    for (i, new) in crate::growth::capped(&seen).into_iter().enumerate() {
        if new != score(&rows[i]) {
            let size = rows[i]["parts"]["size_h"].as_f64().unwrap_or(1.0);
            let had = rows[i]["parts"]["growth_bonus"].as_f64().unwrap_or(0.0);
            let bonus = crate::python_round(had + (new - score(&rows[i])) * size.sqrt(), 2);
            rows[i]["score"] = json!(new);
            rows[i]["parts"]["growth_bonus"] = json!(bonus);
        }
    }
}

pub fn regrade(
    root: &Path,
    id: &str,
    impact: Option<i64>,
    urgency: Option<i64>,
    estimate_h: Option<Value>,
) -> Result<Value> {
    if impact.is_some_and(|value| !(1..=5).contains(&value))
        || urgency.is_some_and(|value| !(1..=5).contains(&value))
    {
        return Err(ProjectError::value("impact and urgency are 1 to 5"));
    }
    let checked = estimate_h.as_ref().map(hours).transpose()?;
    let _lock = lock_tasks(root)?;
    let mut tasks = load_to_save(root)?;
    for task in &mut tasks {
        if text(field(task, "id")) != id {
            continue;
        }
        if let Some(value) = impact {
            task["impact"] = json!(value);
        }
        if let Some(value) = urgency {
            task["urgency"] = json!(value);
        }
        if let Some(value) = checked {
            task["estimate_h"] = json!(value);
        }
        let answer = task.clone();
        save(root, &tasks)?;
        return Ok(answer);
    }
    Err(ProjectError::new("KeyError", "unknown task"))
}

fn evidence_tags(title: &str, tags: &[String]) -> Vec<String> {
    let low = title.to_lowercase();
    let head = low.split_once(':').map(|(head, _)| head).unwrap_or(&low);
    let head = head
        .split_once('(')
        .map(|(head, _)| head)
        .unwrap_or(head)
        .trim();
    let mut out = BTreeSet::new();
    let kind = match head {
        "fix" => &["quality"][..],
        "feat" => &["delivery"][..],
        "perf" => &["quality", "impact"][..],
        "refactor" => &["quality"][..],
        "docs" => &["communication"][..],
        "test" => &["quality"][..],
        "ci" => &["tooling"][..],
        _ => &[][..],
    };
    out.extend(kind.iter().map(|tag| (*tag).to_owned()));
    for (word, tag) in [
        ("incident", "ownership"),
        ("mentor", "leadership"),
        ("design", "design"),
        ("rfc", "design"),
        ("migrat", "impact"),
        ("latency", "impact"),
        ("review", "collaboration"),
    ] {
        if low.contains(word) {
            out.insert(tag.to_owned());
        }
    }
    out.extend(tags.iter().cloned());
    out.into_iter().collect()
}

fn evidence_note(root: &Path, task: &Value, impact: &str, links: &[String]) -> Result<Value> {
    let when = stamp();
    let title = text(field(task, "title"));
    let id = "note:".to_owned()
        + &careerbrew_vault::helpers::digest(&[
            careerbrew_setup::value::to_canon(&json!(title)),
            careerbrew_setup::value::to_canon(&json!(when)),
        ])?;
    let mut item = json!({
        "id": id,
        "kind": "note",
        "title": title,
        "impact": impact,
        "at": when,
        "tags": evidence_tags(&title, &crate::strings(field(task, "competencies"))),
        "origin": "user",
    });
    if !links.is_empty() {
        item["links"] = json!(links);
    }
    let context = crate::context()?;
    let store = context.store();
    store.append_jsonl(
        &root.join("work/evidence.jsonl"),
        &[careerbrew_setup::value::to_canon(&item)],
    )?;
    Ok(item)
}

#[derive(Default)]
pub struct ImpactInput<'a> {
    pub expected: &'a str,
    pub who: &'a str,
    pub metric: &'a str,
    pub result: &'a str,
    pub evidence: &'a [String],
    pub unsure: bool,
}

pub fn record_impact(root: &Path, id: &str, input: ImpactInput<'_>) -> Result<Value> {
    let terms = careerbrew_setup::redaction::terms_for_print(root).map_err(ProjectError::value)?;
    let ImpactInput {
        expected,
        who,
        metric,
        result,
        evidence,
        unsure,
    } = input;
    let links_in = evidence
        .iter()
        .map(|link| link.trim().to_owned())
        .filter(|link| !link.is_empty())
        .collect::<Vec<_>>();
    if [expected, who, metric, result]
        .iter()
        .all(|value| value.is_empty())
        && links_in.is_empty()
    {
        return Err(ProjectError::value(
            "nothing to record: pass --expect, --who, --metric, --result, or --evidence",
        ));
    }
    let _lock = lock_tasks(root)?;
    let mut tasks = load_to_save(root)?;
    for task in &mut tasks {
        if text(field(task, "id")) != id {
            continue;
        }
        if !expected.is_empty() || !who.is_empty() || !metric.is_empty() {
            let mut plan = task["expected_impact"]
                .as_object()
                .cloned()
                .unwrap_or_default();
            for (key, value) in [("hypothesis", expected), ("who", who), ("metric", metric)] {
                if !value.is_empty() {
                    plan.insert(
                        key.into(),
                        json!(careerbrew_policy::outputs::cut(
                            &value.split_whitespace().collect::<Vec<_>>().join(" "),
                            300,
                            &terms
                        )),
                    );
                }
            }
            task["expected_impact"] = Value::Object(plan);
        }
        if !result.is_empty() || !links_in.is_empty() {
            let mut measured = task["measured_impact"]
                .as_object()
                .cloned()
                .unwrap_or_default();
            if !result.is_empty() {
                let normalized = result.split_whitespace().collect::<Vec<_>>().join(" ");
                let normalized = careerbrew_policy::outputs::cut(&normalized, 300, &terms);
                let normalized = if unsure && !result.starts_with("Not sure:") {
                    format!("Not sure: {normalized}")
                } else {
                    normalized
                };
                measured.insert("result".into(), json!(normalized));
            }
            let existing = measured
                .get("evidence")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let mut merged = Vec::new();
            for link in existing.iter().map(|link| text(Some(link))).chain(links_in) {
                if !merged.contains(&link) {
                    merged.push(link);
                }
            }
            merged.truncate(8);
            measured.insert("evidence".into(), json!(merged));
            measured.insert("at".into(), json!(stamp()));
            task["measured_impact"] = Value::Object(measured);
        }
        let answer = task.clone();
        save(root, &tasks)?;
        if !result.is_empty() {
            let measured = &answer["measured_impact"];
            evidence_note(
                root,
                &answer,
                &text(field(measured, "result")),
                &crate::strings(field(measured, "evidence")),
            )?;
        }
        return Ok(answer);
    }
    Err(ProjectError::new("KeyError", "unknown task"))
}

pub fn done(root: &Path, id: &str, actual_h: Value) -> Result<Value> {
    finish(root, id, Some(hours(&actual_h)?))
}

/// Close a task whose actual hours are unknown.
pub fn done_without_hours(root: &Path, id: &str) -> Result<Value> {
    finish(root, id, None)
}

fn finish(root: &Path, id: &str, actual_h: Option<f64>) -> Result<Value> {
    let _lock = lock_tasks(root)?;
    let mut tasks = load_to_save(root)?;
    for task in &mut tasks {
        if text(field(task, "id")) != id {
            continue;
        }
        if text(field(task, "status")) == "done" {
            return Err(ProjectError::value(format!("task {id} is already done")));
        }
        task["status"] = json!("done");
        if let Some(hours) = actual_h {
            task["actual_h"] = json!(hours);
        } else if let Some(fields) = task.as_object_mut() {
            fields.remove("actual_h");
        }
        task["done_at"] = json!(stamp());
        let answer = task.clone();
        save(root, &tasks)?;
        let Some(actual_h) = actual_h else {
            return Ok(answer);
        };
        let ratio = crate::python_round(MAX_RATIO.min(actual_h / estimate(&answer).max(0.25)), 3);
        let row = json!({"metric": "estimate_ratio", "value": ratio, "at": answer["done_at"], "task": id, "source": text(field(&answer, "source"))});
        let context = crate::context()?;
        let store = context.store();
        store.append_jsonl(
            &root.join("metrics.jsonl"),
            &[careerbrew_setup::value::to_canon(&row)],
        )?;
        return Ok(answer);
    }
    Err(ProjectError::new("KeyError", "unknown task"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn next_id_skips_gaps_and_ignores_unrelated_ids() {
        assert_eq!(next_id([].into_iter()).as_deref(), Some("t001"));
        assert_eq!(
            next_id(["t1000", "t003", "legacy", "t+5000"].into_iter()).as_deref(),
            Some("t1001")
        );
        assert_eq!(
            next_id(["t18446744073709551615"].into_iter()).as_deref(),
            Some("t18446744073709551616")
        );
        assert_eq!(next_id(["t0099"].into_iter()).as_deref(), Some("t100"));
        let long = format!("t{}", "1".repeat(4301));
        assert_eq!(next_id([long.as_str()].into_iter()), None);
    }
}
