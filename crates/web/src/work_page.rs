//! `GET /api/work` (#1280): `server.work`, the Work page's promotion
//! assessment, gaps, ranked tasks, project tree, watched projects and recent
//! evidence, with keys in Python's order.
//!
//! The answer has plugin and data-folder private terms redacted. When a term
//! source cannot be read the answer is an error that names it: nothing is
//! sent unredacted.
//!
//! None forwards to the Python handler: a stored shape this view does not
//! read as Python does, or an input it cannot read (Python then gives its own
//! status and body). Before a forward it writes no file and no event.

use crate::json::{self, J};
use crate::views::Answer;
use crate::work_views::{clock_ok, make_dirs, read_stored};
use careerbrew_career::{promo, py, when};
use careerbrew_projects::{project_priority, views};
use careerbrew_setup::plugins;
use careerbrew_setup::value::{from_canon, to_canon};
use careerbrew_vault::canon::Canon;
use careerbrew_vault::transfer::Context;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// How many evidence rows the page shows.
const EVIDENCE_ROWS: usize = 50;

pub fn work(ctx: &Context) -> Option<Answer> {
    // The view first: a damaged file it reads is Python's answer to give.
    let body = view(ctx)?;
    match careerbrew_setup::redaction::terms_or_reason(&ctx.root) {
        Err(reason) => Some(Err((500, format!("server error: {reason}")))),
        Ok(terms) => {
            make_dirs(ctx, &["work"])?;
            Some(Ok(redacted(body, &terms)))
        }
    }
}

/// `value` with every private term replaced in every text it holds.
fn redacted(value: J, terms: &[String]) -> J {
    match value {
        J::Str(text) => J::Str(careerbrew_policy::redact(&text, terms)),
        J::List(items) => J::List(items.into_iter().map(|v| redacted(v, terms)).collect()),
        J::Obj(fields) => J::Obj(
            fields
                .into_iter()
                .map(|(k, v)| (careerbrew_policy::redact(&k, terms), redacted(v, terms)))
                .collect(),
        ),
        other => other,
    }
}

/// `json.dumps(_finite(value), default=str)` for a stored value: a date prints
/// as its text. None for a time, a non-finite number or a key that is not text.
fn to_j(value: &Canon) -> Option<J> {
    Some(match value {
        Canon::Null => J::Null,
        Canon::Bool(b) => J::Bool(*b),
        Canon::Int(n) => J::Num(n.to_string()),
        Canon::Float(f) if f.is_finite() => J::Num(py::float_repr(*f)),
        Canon::Str(t) | Canon::Date(t) => J::Str(t.clone()),
        Canon::List(items) => J::List(items.iter().map(to_j).collect::<Option<_>>()?),
        Canon::Map(_) => J::Obj(
            views::map(value)?
                .iter()
                .map(|(k, v)| match k {
                    Canon::Str(k) => Some((k.clone(), to_j(v)?)),
                    _ => None,
                })
                .collect::<Option<_>>()?,
        ),
        Canon::Float(_) | Canon::DateTime(_) => return None,
    })
}

fn list_j(items: &[Canon]) -> Option<J> {
    Some(J::List(items.iter().map(to_j).collect::<Option<_>>()?))
}

/// A stored YAML mapping: an absent, empty or falsy file has no keys.
fn mapping(value: &Canon) -> Option<&views::Pairs> {
    views::map_or_empty(Some(value))
}

fn is_text(value: Option<&Value>) -> bool {
    matches!(value, None | Some(Value::String(_)))
}

fn texts(value: &Value) -> Option<Vec<String>> {
    value
        .as_array()?
        .iter()
        .map(|item| item.as_str().map(str::to_owned))
        .collect()
}

/// Every ladder has the shape `validate_ladder` checks the same way in both.
fn plain_ladders(lads: &BTreeMap<String, Value>) -> bool {
    lads.values().all(|lad| {
        lad["id"].is_string()
            && texts(&lad["levels"]).is_some()
            && lad["competencies"].as_array().is_some_and(|comps| {
                comps
                    .iter()
                    .all(|c| c.is_object() && c["expect"].is_object())
            })
    })
}

/// The values `assess` and `dims_of` read from the chosen ladder.
fn plain_ladder(lad: &Value, level: &str) -> Option<()> {
    if lad
        .get("window_months")
        .is_some_and(|v| !(v.is_i64() || v.is_u64()))
    {
        return None;
    }
    let known = texts(&lad["levels"])?.iter().any(|l| l == level);
    for comp in lad["competencies"].as_array()? {
        comp["id"].as_str()?;
        comp["name"].as_str()?;
        comp["weight"].as_f64()?;
        if comp
            .get("effort")
            .is_some_and(|v| v.as_f64().is_none_or(|effort| effort == 0.0))
        {
            return None;
        }
        if known {
            comp["expect"].get(level)?.as_f64()?;
        }
        if !is_text(comp.get("how_to_close"))
            || !is_text(comp.get("descriptions").and_then(|d| d.get(level)))
        {
            return None;
        }
        let signals = comp["signals"].as_object()?;
        for key in ["tags", "keywords"] {
            if let Some(value) = signals.get(key) {
                texts(value)?;
            }
        }
    }
    Some(())
}

/// Each competency's `examples[level]` of the winning ladder file, in the
/// order the file has them.
fn examples(ctx: &Context, ladder: &str, level: &str) -> Option<Vec<(String, Canon)>> {
    let mut out = Vec::new();
    for (_, path) in promo::ladder_files().ok()? {
        let data = ctx.store().read_yaml(&path, Canon::Null, true).ok()?;
        let pairs = views::map(&data)?;
        if !matches!(views::get(pairs, "id"), Some(Canon::Str(id)) if id == ladder) {
            continue;
        }
        let Some(Canon::List(comps)) = views::get(pairs, "competencies") else {
            return None;
        };
        out.clear();
        for comp in comps {
            let comp = views::map(comp)?;
            let Some(Canon::Str(id)) = views::get(comp, "id") else {
                return None;
            };
            let all = views::map_or_empty(views::get(comp, "examples"))?;
            let shown = views::get(all, level)
                .filter(|v| views::truthy(Some(v)))
                .cloned()
                .unwrap_or_else(|| Canon::Map(Vec::new()));
            out.push((id.clone(), shown));
        }
    }
    Some(out)
}

/// The stored evidence rows, each with the fields Python reads plainly.
fn evidence(ctx: &Context) -> Option<Vec<Canon>> {
    let path = ctx.root.join("work/evidence.jsonl");
    match std::fs::symlink_metadata(&path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Some(Vec::new()),
        Ok(meta) if meta.is_file() => {}
        _ => return None,
    }
    let rows = ctx.store().read_jsonl(&path, true).ok()?;
    for row in &rows {
        let pairs = views::map(row)?;
        match views::get(pairs, "at") {
            None => {}
            // A time with no offset raises in Python.
            Some(Canon::Str(at))
                if matches!(when::parse(&at.replace('Z', "+00:00")), Ok((_, Some(_)))) => {}
            _ => return None,
        }
        if !matches!(views::get(pairs, "title"), None | Some(Canon::Str(_))) {
            return None;
        }
        match views::get(pairs, "tags") {
            None => {}
            Some(Canon::List(tags)) if tags.iter().all(|t| matches!(t, Canon::Str(_))) => {}
            _ => return None,
        }
    }
    Some(rows)
}

/// `goals.load()` reads this file without an error.
fn plain_goals(ctx: &Context) -> Option<()> {
    let data = read_stored(ctx, "goals.yaml", true)?;
    let data = mapping(&data)?;
    let dated = |goal: &Canon| {
        views::map(goal).is_some_and(|goal| {
            matches!(
                views::get(goal, "date"),
                None | Some(Canon::Null | Canon::Str(_))
            )
        })
    };
    match views::get(data, "long_term") {
        None => {}
        Some(Canon::List(goals)) => {
            for goal in goals {
                let goal = views::map(goal)?;
                if !matches!(views::get(goal, "text"), None | Some(Canon::Str(_))) {
                    return None;
                }
            }
        }
        _ => return None,
    }
    match views::get(data, "queue") {
        Some(Canon::List(queue)) => queue.iter().all(dated).then_some(()),
        None | Some(Canon::Null) => views::get(data, "upcoming")
            .filter(|goal| views::truthy(Some(goal)))
            .is_none_or(dated)
            .then_some(()),
        _ => None,
    }
}

/// One competency row without its evidence, which `work()` pops.
fn competency(row: &promo::Row, examples: &[(String, Canon)]) -> Option<J> {
    let shown = examples.iter().rev().find(|(id, _)| *id == row.id)?;
    let float = |value: f64| to_j(&Canon::Float(value));
    Some(json::obj(vec![
        ("id", json::s(&row.id)),
        ("name", json::s(&row.name)),
        ("weight", to_j(&to_canon(&row.weight))?),
        ("need", float(row.need)?),
        ("credit", float(row.credit)?),
        ("coverage", float(row.coverage)?),
        ("priority", float(row.priority)?),
        ("goal", J::Bool(row.goal)),
        ("how_to_close", json::s(&row.how_to_close)),
        ("description", json::s(&row.description)),
        ("examples", to_j(&shown.1)?),
    ]))
}

fn view(ctx: &Context) -> Option<J> {
    if !clock_ok(ctx) {
        return None;
    }
    let now = crate::token::local_now(ctx);
    let settings = read_stored(ctx, "settings.yaml", true)?;
    let settings = mapping(&settings)?;
    let setting = |key: &str, default: &str| match views::get(settings, key) {
        None => Some(default.to_owned()),
        Some(Canon::Str(value)) => Some(value.clone()),
        _ => None,
    };
    let ladder = setting("ladder", "generic-swe")?;
    let level = setting("target_level", "senior")?;
    if !matches!(
        views::get(settings, "selected_team"),
        None | Some(Canon::Null | Canon::Str(_))
    ) {
        return None;
    }
    let ranking = match views::get(settings, "project_priority") {
        Some(Canon::List(items)) if items.iter().all(|i| matches!(i, Canon::Str(_))) => true,
        other if !views::truthy(other) => false,
        _ => return None,
    };

    let installed = plugins::installed().ok()?;
    let mut agent_reads = Vec::new();
    for plugin in &installed {
        // Team defaults can change the workflow settings; Python merges them.
        if plugin.manifest.get("team_settings").is_some() {
            return None;
        }
        match plugin.manifest.get("agent_reads") {
            None | Some(Value::Null) => {}
            Some(value) => agent_reads.extend(texts(value)?),
        }
    }
    let allowed_hosts = match &plugins::effective_policy().ok()?["allowed_hosts"] {
        Value::Null => None,
        value => Some(texts(value)?),
    };

    let lads = promo::ladders().ok()?;
    if !plain_ladders(&lads) {
        return None;
    }
    let chosen = lads.get(&ladder);
    if let Some(lad) = chosen {
        plain_ladder(lad, &level)?;
    }
    let evidence = evidence(ctx)?;

    let (promo, gaps, priorities) = match chosen {
        None => {
            let have = lads.keys().cloned().collect::<Vec<_>>();
            let error = format!("unknown ladder {ladder}; have {}", py::list_repr(&have));
            (failed(error), Vec::new(), Vec::new())
        }
        Some(lad) => {
            let levels = texts(&lad["levels"])?;
            if !levels.contains(&level) {
                let error = format!("level {level} not in {}", py::list_repr(&levels));
                (failed(error), Vec::new(), Vec::new())
            } else {
                plain_goals(ctx)?;
                let items = evidence.iter().map(from_canon).collect::<Vec<_>>();
                let words = promo::long_term_words().ok()?;
                let assessment = promo::assess_inputs(&ladder, &level, &now, lad, &items, &words);
                let shown = examples(ctx, &ladder, &level)?;
                let rows = |rows: &[promo::Row]| {
                    rows.iter()
                        .map(|row| competency(row, &shown))
                        .collect::<Option<Vec<_>>>()
                };
                let gaps = promo::gaps(&assessment);
                let promo = json::obj(vec![
                    ("ladder", json::s(&assessment.ladder)),
                    ("ladder_origin", json::s(&assessment.origin)),
                    ("level", json::s(&assessment.level)),
                    ("overall", to_j(&Canon::Float(assessment.overall))?),
                    ("competencies", J::List(rows(&assessment.rows)?)),
                    (
                        "warnings",
                        J::List(assessment.warnings.iter().map(json::s).collect()),
                    ),
                    ("at", json::s(&assessment.at)),
                ]);
                let priorities = gaps.iter().map(|g| (g.id.clone(), g.priority)).collect();
                (promo, rows(&gaps)?, priorities)
            }
        }
    };

    let stored = read_stored(ctx, "work/projects.yaml", true)?;
    let records = views::map_or_empty(views::get(mapping(&stored)?, "projects"))?;
    let reading = views::Reading {
        data_root: ctx.root.clone(),
        home: PathBuf::from(std::env::var_os("HOME")?),
        now,
        agent_reads,
        allowed_hosts,
    };
    let projects = views::Projects::read(records, &reading)?;
    let linked = projects.task_projects()?;

    let entries = if ranking {
        project_priority::entries(&ctx.root).ok()?
    } else {
        Vec::new()
    };
    let names = entries
        .iter()
        .map(|entry| entry["name"].as_str().map(str::to_owned))
        .collect::<Option<Vec<_>>>()?;

    let stored = read_stored(ctx, "work/tasks.yaml", true)?;
    let tasks = match views::get(mapping(&stored)?, "tasks") {
        None => &[][..],
        Some(Canon::List(tasks)) => tasks,
        _ => return None,
    };
    let dims = |title: &str| {
        let titled = json!({ "title": title });
        chosen.map_or_else(
            || Some(Vec::new()),
            |lad| {
                lad["competencies"]
                    .as_array()?
                    .iter()
                    .filter(|comp| promo::matches(&titled, comp))
                    .map(|comp| comp["id"].as_str().map(str::to_owned))
                    .collect()
            },
        )
    };
    let tasks = views::rank(
        tasks,
        &priorities,
        now.date_naive(),
        &entries,
        &linked,
        &dims,
    )?;

    let at = |row: &Canon| match views::map(row).and_then(|row| views::get(row, "at")) {
        Some(Canon::Str(at)) => at.clone(),
        _ => String::new(),
    };
    let mut recent = evidence;
    recent.sort_by_key(|row| std::cmp::Reverse(at(row)));
    recent.truncate(EVIDENCE_ROWS);
    let recent = recent
        .iter()
        .map(|row| {
            let pairs = views::map(row)?;
            Some(J::Obj(
                ["id", "kind", "title", "at", "tags", "origin"]
                    .into_iter()
                    .map(|key| {
                        let value = views::get(pairs, key).unwrap_or(&Canon::Null);
                        Some((key.to_owned(), to_j(value)?))
                    })
                    .collect::<Option<_>>()?,
            ))
        })
        .collect::<Option<Vec<_>>>()?;

    Some(json::obj(vec![
        ("promo", promo),
        ("gaps", J::List(gaps)),
        ("tasks", list_j(&tasks)?),
        ("projects", list_j(&projects.tree(&reading, &names)?)?),
        ("watched", list_j(&projects.watched(&reading)?)?),
        ("evidence", J::List(recent)),
    ]))
}

/// The assessment Python builds from a `LadderError`.
fn failed(error: String) -> J {
    json::obj(vec![
        ("error", json::s(error)),
        ("competencies", J::List(Vec::new())),
    ])
}
