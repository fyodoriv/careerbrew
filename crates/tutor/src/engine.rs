//! Registered tutor item, card, attempt, mastery, and readiness providers.

use crate::fsrs::{self, CardState};
use crate::{
    append_jsonl, chars, emit, field, read_json, read_jsonl, read_yaml, read_yaml_abs, stamp_at,
    strings, text, write_json, write_yaml, Result, TutorError,
};
use careerbrew_vault::canon::Canon;
use chrono::{DateTime, FixedOffset};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// Python `repr` of a list of str, as `f"{sorted(bad)}"` prints it.
fn python_list(items: &[String]) -> String {
    let items = items
        .iter()
        .map(|item| careerbrew_policy::approvals::py_repr(item))
        .collect::<Vec<_>>();
    format!("[{}]", items.join(", "))
}

pub fn now() -> DateTime<FixedOffset> {
    crate::now()
}

pub fn gap_items_path() -> &'static str {
    "tutor/gap-items.yaml"
}

fn cards_path() -> &'static str {
    "tutor/cards.json"
}

fn attempts_path() -> &'static str {
    "tutor/attempts.jsonl"
}

pub type Resources = [(String, PathBuf)];

/// Base files first, then each installed plugin's declared files, matching
/// `plugins.resources(kind)` without reading any owner-global plugin state.
pub fn resources(_root: &Path, repo_root: &Path, kind: &str) -> Result<Vec<(String, PathBuf)>> {
    if !careerbrew_setup::plugins::RESOURCE_KINDS.contains(&kind) {
        return Err(TutorError::new(
            "PluginError",
            format!("unknown resource kind {kind}"),
        ));
    }
    let mut out = Vec::new();
    let base = repo_root.join("knowledge").join(kind);
    if base.is_dir() {
        let mut files = std::fs::read_dir(base)?
            .map(|entry| entry.map(|entry| entry.path()))
            .collect::<std::io::Result<Vec<_>>>()?
            .into_iter()
            .filter(|path| path.is_file())
            .collect::<Vec<_>>();
        files.sort();
        out.extend(files.into_iter().map(|path| ("base".to_owned(), path)));
    }
    for plugin in careerbrew_setup::plugins::installed()? {
        let provides = field(&plugin.manifest, "provides");
        let declared = field(provides.unwrap_or(&Value::Null), kind);
        let specs = declared
            .map(|value| {
                if value.is_string() {
                    vec![text(Some(value))]
                } else {
                    strings(Some(value))
                }
            })
            .unwrap_or_default();
        let origin = text(field(&plugin.entry, "origin"));
        for spec in specs {
            let pattern = plugin.root.join(spec).to_string_lossy().into_owned();
            let matches = glob::glob(&pattern)
                .map_err(|_| TutorError::new("PluginError", "invalid plugin resource pattern"))?;
            for found in matches {
                let found = found
                    .map_err(|_| TutorError::new("PluginError", "cannot read plugin resource"))?;
                let files = if found.is_dir() {
                    let recursive = found.join("**/*").to_string_lossy().into_owned();
                    glob::glob(&recursive)
                        .map_err(|_| {
                            TutorError::new("PluginError", "invalid plugin resource pattern")
                        })?
                        .collect::<std::result::Result<Vec<_>, _>>()
                        .map_err(|_| {
                            TutorError::new("PluginError", "cannot read plugin resource")
                        })?
                } else {
                    vec![found]
                };
                let mut files = files
                    .into_iter()
                    .filter(|path| path.is_file())
                    .collect::<Vec<_>>();
                files.sort();
                out.extend(files.into_iter().map(|path| (origin.clone(), path)));
            }
        }
    }
    Ok(out)
}

pub struct Attempt<'a> {
    pub seconds: Option<i64>,
    pub at: DateTime<FixedOffset>,
    pub graded_by: &'a str,
}

pub fn rubrics(
    _root: &Path,
    _repo_root: &Path,
    plugin: &Resources,
) -> Result<BTreeMap<String, Value>> {
    let mut out = BTreeMap::new();
    for (_, path) in plugin {
        if !matches!(
            path.extension().and_then(|extension| extension.to_str()),
            Some("yaml" | "yml")
        ) {
            continue;
        }
        let data = read_yaml_abs(path, json!({}))?;
        let id = text(field(&data, "id"));
        let id = if id.is_empty() {
            path.file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        } else {
            id
        };
        out.insert(id, data);
    }
    Ok(out)
}

pub fn items(root: &Path, repo_root: &Path, plugin: &Resources) -> Result<BTreeMap<String, Value>> {
    Ok(ordered_items(root, repo_root, plugin)?.0)
}

/// The topics in the order their first item appears, as Python's dict of
/// topic scores keeps them.
pub fn topic_order(root: &Path, repo_root: &Path, plugin: &Resources) -> Result<Vec<String>> {
    let (items, ids) = ordered_items(root, repo_root, plugin)?;
    let mut topics = Vec::new();
    for id in ids {
        let topic = text(field(&items[&id], "topic"));
        if !topics.contains(&topic) {
            topics.push(topic);
        }
    }
    Ok(topics)
}

/// Item `id` as its file writes it. Python's dict keeps the order of its
/// keys and of a nested map's; `Value` does not.
pub fn item_row(
    root: &Path,
    repo_root: &Path,
    plugin: &Resources,
    id: &str,
) -> Result<Vec<(Canon, Canon)>> {
    let mut files = vec![repo_root.join("knowledge/topics.yaml")];
    files.extend(plugin.iter().map(|(_, path)| path.clone()).filter(|path| {
        matches!(
            path.extension().and_then(|extension| extension.to_str()),
            Some("yaml" | "yml")
        )
    }));
    files.push(root.join(gap_items_path()));
    let context = crate::context()?;
    let store = context.store();
    let mut item = Vec::new();
    for path in files {
        let data = store.read_yaml(&path, Canon::Map(Vec::new()), true)?;
        let Canon::Map(top) = &data else { continue };
        let rows = top
            .iter()
            .find(|(key, _)| *key == Canon::Str("items".into()));
        let Some((_, Canon::List(rows))) = rows else {
            continue;
        };
        // The last row with this id wins, as in `items`.
        for row in rows {
            let Canon::Map(pairs) = row else { continue };
            let found = pairs.iter().any(|(key, value)| {
                *key == Canon::Str("id".into())
                    && text(Some(&careerbrew_setup::value::from_canon(value))) == id
            });
            if found {
                item = pairs.clone();
            }
        }
    }
    Ok(item)
}

/// The items, and their ids in the order Python's dict keeps them.
fn ordered_items(
    root: &Path,
    repo_root: &Path,
    plugin: &Resources,
) -> Result<(BTreeMap<String, Value>, Vec<String>)> {
    let mut out = BTreeMap::new();
    let mut order = Vec::new();
    let mut add = |out: &mut BTreeMap<String, Value>, item: Value| {
        let id = text(field(&item, "id"));
        if out.insert(id.clone(), item).is_none() {
            order.push(id);
        }
    };
    let base = read_yaml_abs(&repo_root.join("knowledge/topics.yaml"), json!({}))?;
    for item in field(&base, "items")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
    {
        let mut item = item;
        item["origin"] = json!("base");
        add(&mut out, item);
    }
    for (origin, path) in plugin {
        if !matches!(
            path.extension().and_then(|extension| extension.to_str()),
            Some("yaml" | "yml")
        ) {
            continue;
        }
        let data = read_yaml_abs(path, json!({}))?;
        for item in field(&data, "items")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
        {
            let mut item = item;
            item["origin"] = json!(origin);
            add(&mut out, item);
        }
    }
    let generated = read_yaml(root, gap_items_path(), json!({}))?;
    for item in field(&generated, "items")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
    {
        let mut item = item;
        item["origin"] = json!("generated");
        add(&mut out, item);
    }
    Ok((out, order))
}

pub fn add_gap_items(root: &Path, skills: &[String]) -> Result<Vec<String>> {
    let mut data = read_yaml(root, gap_items_path(), json!({"items": []}))?;
    let mut rows = field(&data, "items")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let have = rows
        .iter()
        .map(|item| text(field(item, "id")))
        .collect::<BTreeSet<_>>();
    let mut added = Vec::new();
    for skill in skills {
        let slug = skill
            .to_lowercase()
            .chars()
            .map(|character| {
                if character.is_alphanumeric() {
                    character
                } else {
                    '-'
                }
            })
            .collect::<String>()
            .trim_matches('-')
            .to_owned();
        let id = format!("gap-{slug}-1");
        if have.contains(&id) {
            continue;
        }
        rows.push(json!({
            "id": id,
            "topic": skill,
            "round": "skill",
            "rubric": "skill",
            "teach": format!("Study {skill}: core concept, when to use it, one real example, one pitfall. Use the official docs first."),
            "prompt": format!("Explain {skill} as you would to an interviewer: the core idea, when you would and would not use it, a concrete example, and a common pitfall."),
        }));
        added.push(id);
    }
    data["items"] = Value::Array(rows);
    write_yaml(root, gap_items_path(), &data)?;
    Ok(added)
}

pub fn cards(root: &Path) -> Result<BTreeMap<String, CardState>> {
    cards_from_json(&read_json(root, cards_path(), json!({}))?)
}

/// Decode the snapshot that the caller will check for a lossless round trip.
pub fn cards_from_json(raw: &Value) -> Result<BTreeMap<String, CardState>> {
    let mut out = BTreeMap::new();
    for (id, value) in raw.as_object().into_iter().flatten() {
        out.insert(id.clone(), CardState::from_json(value)?);
    }
    Ok(out)
}

pub fn save_cards(root: &Path, cards: &BTreeMap<String, CardState>) -> Result<()> {
    write_json(root, cards_path(), &fsrs::states_json(cards))
}

pub fn attempts(root: &Path) -> Result<Vec<Value>> {
    read_jsonl(root, attempts_path())
}

/// `engine.AI_DRILL_TOPICS`.
pub const AI_DRILL_TOPICS: [&str; 3] =
    ["llm system design", "ai debugging", "ai project deep-dive"];

/// `engine.goal_topics`: whether the current goal (the nearest dated one still
/// ahead, else the first undated one) asks for AI engineering.
fn goal_teaches_ai(root: &Path, at: DateTime<FixedOffset>) -> Result<bool> {
    let data = read_yaml(root, "goals.yaml", json!({}))?;
    let queue = match data.get("queue") {
        Some(queue) if !queue.is_null() => queue.as_array().cloned().unwrap_or_default(),
        _ => data.get("upcoming").cloned().into_iter().collect(),
    };
    let today = at
        .with_timezone(&crate::local_zone(root))
        .format("%Y-%m-%d")
        .to_string();
    let date = |goal: &Value| {
        goal.get("date")
            .and_then(Value::as_str)
            .filter(|date| !date.is_empty())
            .map(str::to_owned)
    };
    let current = queue
        .iter()
        .filter(|goal| date(goal).is_some_and(|date| date >= today))
        .min_by_key(|goal| date(goal))
        .or_else(|| queue.iter().find(|goal| date(goal).is_none()));
    Ok(current.is_some_and(|goal| {
        goal["kind"] != "promotion"
            && goal["topics"]
                .as_array()
                .is_some_and(|topics| topics.iter().any(|topic| topic == "ai engineering"))
    }))
}

pub fn next_item(
    root: &Path,
    repo_root: &Path,
    plugin: &Resources,
    focus_topics: &[String],
    at: DateTime<FixedOffset>,
) -> Result<Option<Value>> {
    let (items, order) = ordered_items(root, repo_root, plugin)?;
    let cards = cards(root)?;
    select_next(
        &items,
        &order,
        &cards,
        focus_topics,
        at,
        || goal_teaches_ai(root, at),
        || attempts(root),
    )
}

/// Choose from one snapshot. The CLI supplies validated records without
/// opening the vault again. Due reviews need neither goals nor mastery.
pub fn select_next(
    items: &BTreeMap<String, Value>,
    order: &[String],
    cards: &BTreeMap<String, CardState>,
    focus_topics: &[String],
    at: DateTime<FixedOffset>,
    teaches_ai: impl FnOnce() -> Result<bool>,
    attempts: impl FnOnce() -> Result<Vec<Value>>,
) -> Result<Option<Value>> {
    let mut due = cards
        .iter()
        .filter(|(id, card)| items.contains_key(*id) && card.due <= at)
        .map(|(id, card)| (card.due, id.clone()))
        .collect::<Vec<_>>();
    due.sort();
    if let Some((_, id)) = due.first() {
        let mut item = items[id].clone();
        item["mode"] = json!("review");
        return Ok(Some(item));
    }
    let mut new = items
        .values()
        .filter(|item| !cards.contains_key(&text(field(item, "id"))))
        .cloned()
        .collect::<Vec<_>>();
    let teaches_ai = teaches_ai()?;
    // The AI drills are a separate track: only its goal, or an explicit focus, gets them.
    if !teaches_ai {
        new.retain(|item| {
            let topic = text(field(item, "topic"));
            !AI_DRILL_TOPICS.contains(&topic.as_str()) || focus_topics.contains(&topic)
        });
    }
    let ai = if teaches_ai {
        new.iter()
            .filter(|item| AI_DRILL_TOPICS.contains(&text(field(item, "topic")).as_str()))
            .cloned()
            .collect::<Vec<_>>()
    } else {
        Vec::new()
    };
    if !ai.is_empty() {
        new = ai;
    } else if !focus_topics.is_empty() {
        let focus = new
            .iter()
            .filter(|item| focus_topics.contains(&text(field(item, "topic"))))
            .cloned()
            .collect::<Vec<_>>();
        if !focus.is_empty() {
            new = focus;
        }
    }
    if new.is_empty() {
        return Ok(None);
    }
    let mastery = mastery_for(items, cards, attempts()?, at);
    new.sort_by(|left, right| {
        let left_topic = text(field(left, "topic"));
        let right_topic = text(field(right, "topic"));
        let left_score = mastery
            .get(&left_topic)
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        let right_score = mastery
            .get(&right_topic)
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        // An AI goal learns in file order (the worked example first); others by id.
        let place = |item: &Value| {
            teaches_ai
                .then(|| order.iter().position(|id| *id == text(field(item, "id"))))
                .flatten()
        };
        left_score
            .total_cmp(&right_score)
            .then(place(left).cmp(&place(right)))
            .then(text(field(left, "id")).cmp(&text(field(right, "id"))))
    });
    let mut item = new.remove(0);
    item["mode"] = json!("learn");
    Ok(Some(item))
}

/// The stable directory inode protects the schedule even across replacement.
/// A first-grade caller must check eligibility while holding this same lock.
pub struct LockedSchedule<'a> {
    root: &'a Path,
    _directory: std::fs::File,
    owner_grade: bool,
}

impl LockedSchedule<'_> {
    /// Applies only to the one attempt that consumes this lock.
    pub fn mark_owner_grade(&mut self) {
        self.owner_grade = true;
    }
}

pub fn lock_schedule(root: &Path) -> Result<LockedSchedule<'_>> {
    Ok(LockedSchedule {
        owner_grade: false,
        root,
        _directory: careerbrew_vault::lock::acquire_parent(&root.join(cards_path()))?,
    })
}

pub fn record(
    root: &Path,
    repo_root: &Path,
    plugin_knowledge: &Resources,
    plugin_rubrics: &Resources,
    item_id: &str,
    met: &[String],
    attempt: Attempt<'_>,
) -> Result<Value> {
    record_locked(
        lock_schedule(root)?,
        repo_root,
        plugin_knowledge,
        plugin_rubrics,
        item_id,
        met,
        attempt,
    )
}

pub const PENDING_DRILL: &str = "_careerbrew_pending_drill_v1";

pub fn record_locked(
    schedule: LockedSchedule<'_>,
    repo_root: &Path,
    plugin_knowledge: &Resources,
    plugin_rubrics: &Resources,
    item_id: &str,
    met: &[String],
    attempt: Attempt<'_>,
) -> Result<Value> {
    let root = schedule.root;
    let Attempt {
        seconds,
        at,
        graded_by,
    } = attempt;
    let items = items(root, repo_root, plugin_knowledge)?;
    let item = items.get(item_id).ok_or_else(|| {
        TutorError::new(
            "KeyError",
            format!("unknown item {item_id} (see `careerbrew drill list`)"),
        )
    })?;
    let rubrics = rubrics(root, repo_root, plugin_rubrics)?;
    let rubric_id = text(field(item, "rubric"));
    let rubric = rubrics
        .get(&rubric_id)
        .ok_or_else(|| TutorError::new("KeyError", format!("rubric {rubric_id} missing")))?;
    let ids = field(rubric, "criteria")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(|criterion| text(field(criterion, "id")))
        .collect::<Vec<_>>();
    let met_set = met.iter().cloned().collect::<BTreeSet<_>>();
    let bad = met_set
        .difference(&ids.iter().cloned().collect())
        .cloned()
        .collect::<Vec<_>>();
    if !bad.is_empty() {
        return Err(TutorError::value(format!(
            "unknown criteria {}; this rubric has {}",
            python_list(&bad),
            python_list(&ids)
        )));
    }
    let score = careerbrew_projects::python_round(met_set.len() as f64 / ids.len() as f64, 3);
    let rating = fsrs::score_to_rating(score);
    crate::check_entries(root, cards_path())?;
    let raw = read_json(root, cards_path(), json!({}))?;
    let mut cards = cards_from_json(&raw)?;
    let initial;
    let old = match cards.get(item_id) {
        Some(card) => Some(card),
        None => {
            initial = CardState::generated(at);
            Some(&initial)
        }
    };
    let next = fsrs::fuzz(fsrs::next_drill_state(old, rating, at)?, at)?;
    cards.insert(item_id.to_owned(), next);
    // Read before the first write: a broken team file must not leave half an attempt.
    let mut settings = read_yaml(root, "settings.yaml", json!({}))?;
    careerbrew_setup::team_settings::under_saved(root, &mut settings)
        .map_err(|_| TutorError::value("cannot read the team settings"))?;
    let mut row = json!({
        "item": item_id,
        "topic": text(field(item, "topic")),
        "round": text(field(item, "round")),
        "met": met_set.iter().cloned().collect::<Vec<_>>(),
        "missed": ids
            .iter()
            .filter(|id| !met_set.contains(*id))
            .cloned()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>(),
        "score": score,
        "rating": fsrs::rating_name(rating),
        "seconds": seconds,
        "graded_by": graded_by,
        "at": stamp_at(at),
        "due": stamp_at(cards[item_id].due),
        "origin": field(item, "origin").cloned().unwrap_or_else(|| json!("base")),
    });
    if schedule.owner_grade
        && graded_by == "self"
        && AI_DRILL_TOPICS.contains(&row["topic"].as_str().unwrap_or_default())
    {
        row["owner_grade"] = json!(true);
    }
    // Keep both log positions with the schedule under the tutor lock.
    // Clear them only after both appends have reached disk.
    const READY: &str = "tutor/readiness.jsonl";
    let history = attempts(root)?;
    let scores = read_jsonl(root, READY)?;
    let mut snapshot = fsrs::states_json(&cards);
    let mut at = at;
    let mut offsets = [history.len(), scores.len()];
    if let Some((id, card)) = raw
        .as_object()
        .into_iter()
        .flatten()
        .find(|(_, v)| v.get(PENDING_DRILL).is_some())
    {
        let invalid = || TutorError::value("check tutor/cards.json for an unfinished grade");
        let pending = &card[PENDING_DRILL];
        let saved = &pending["row"];
        if id != item_id
            || ["item", "met", "seconds", "graded_by"]
                .iter()
                .any(|&key| saved[key] != row[key])
        {
            return Err(invalid());
        }
        offsets = serde_json::from_value(pending["offsets"].clone()).map_err(|_| invalid())?;
        at = saved["at"]
            .as_str()
            .and_then(careerbrew_vault::clock::aware_at)
            .ok_or_else(invalid)?;
        row = saved.clone();
        snapshot = raw;
        snapshot[item_id]
            .as_object_mut()
            .ok_or_else(invalid)?
            .remove(PENDING_DRILL);
    } else {
        let mut staged = snapshot.clone();
        staged[item_id][PENDING_DRILL] = json!({"row":row,"offsets":offsets});
        write_json(root, cards_path(), &staged)
            .map_err(|_| TutorError::value("check tutor/cards.json"))?;
    }
    if history.len() == offsets[0] {
        append_jsonl(root, attempts_path(), std::slice::from_ref(&row))
            .map_err(|_| TutorError::value("check tutor/attempts.jsonl"))?;
    } else if history.get(offsets[0]) != Some(&row) {
        return Err(TutorError::value("check tutor/attempts.jsonl"));
    }
    let topics = target_topics(&text(field(&settings, "target_level")));
    let readiness = readiness(
        root,
        repo_root,
        plugin_knowledge,
        plugin_rubrics,
        &topics,
        at,
    )?;
    if scores.len() == offsets[1] {
        append_jsonl(
            root,
            READY,
            &[json!({"at": stamp_at(at), "readiness": readiness})],
        )
        .map_err(|_| TutorError::value("check tutor/readiness.jsonl"))?;
    } else if scores.get(offsets[1]).is_none_or(|s| s["at"] != row["at"]) {
        return Err(TutorError::value("check tutor/readiness.jsonl"));
    }
    write_json(root, cards_path(), &snapshot)
        .map_err(|_| TutorError::value("check tutor/cards.json"))?;
    drop(schedule);
    emit(
        root,
        "tutor.attempt",
        vec![
            ("status", Canon::Str(fsrs::rating_name(rating).into())),
            ("score", Canon::Float(score)),
        ],
    )?;
    Ok(row)
}

/// `engine.target_topics`: the core topics, plus the staff ones at staff level.
pub fn target_topics(level: &str) -> Vec<String> {
    let mut topics: Vec<String> = ["data structures", "system design", "behavioral"]
        .map(str::to_owned)
        .into();
    let level = level.to_lowercase();
    // `str.split()` also splits on the four information separators.
    let gap = |c: char| c.is_whitespace() || matches!(c, '-' | '_' | '\u{1c}'..='\u{1f}');
    if level.split(gap).any(|part| {
        matches!(
            part,
            "staff" | "staff+" | "principal" | "distinguished" | "fellow"
        )
    }) {
        topics.extend(
            [
                "staff system design",
                "staff behavioral",
                "project deep-dive",
            ]
            .map(str::to_owned),
        );
    }
    topics
}

pub fn mastery(
    root: &Path,
    repo_root: &Path,
    plugin_knowledge: &Resources,
    plugin_rubrics: &Resources,
    at: DateTime<FixedOffset>,
) -> Result<BTreeMap<String, Value>> {
    let items = items(root, repo_root, plugin_knowledge)?;
    let cards = cards(root)?;
    let _ = plugin_rubrics;
    Ok(mastery_for(&items, &cards, attempts(root)?, at))
}

/// Compute topic scores from a single snapshot, without opening the vault.
pub fn mastery_for(
    items: &BTreeMap<String, Value>,
    cards: &BTreeMap<String, CardState>,
    attempts: Vec<Value>,
    at: DateTime<FixedOffset>,
) -> BTreeMap<String, Value> {
    let mut last_score = BTreeMap::new();
    for attempt in attempts {
        last_score.insert(
            text(field(&attempt, "item")),
            field(&attempt, "score")
                .and_then(Value::as_f64)
                .unwrap_or(0.0),
        );
    }
    let mut per_topic = BTreeMap::<String, Vec<f64>>::new();
    for (id, item) in items {
        let value = match (cards.get(id), last_score.get(id)) {
            (Some(card), Some(score)) => fsrs::retrievability(card, at) * score,
            _ => 0.0,
        };
        per_topic
            .entry(text(field(item, "topic")))
            .or_default()
            .push(value);
    }
    per_topic
        .into_iter()
        .map(|(topic, values)| {
            let score = careerbrew_projects::python_round(
                values.iter().sum::<f64>() / values.len() as f64,
                3,
            );
            (topic, json!(score))
        })
        .collect()
}

pub fn readiness(
    root: &Path,
    repo_root: &Path,
    plugin_knowledge: &Resources,
    plugin_rubrics: &Resources,
    topics: &[String],
    at: DateTime<FixedOffset>,
) -> Result<f64> {
    let mastery = mastery(root, repo_root, plugin_knowledge, plugin_rubrics, at)?;
    Ok(readiness_for(&mastery, topics))
}

/// Use the same rounded topic scores for a chart and its readiness total.
pub fn readiness_for(mastery: &BTreeMap<String, Value>, topics: &[String]) -> f64 {
    let keys = if topics.is_empty() {
        mastery.keys().cloned().collect::<Vec<_>>()
    } else {
        topics
            .iter()
            .filter(|topic| mastery.contains_key(*topic))
            .cloned()
            .collect::<Vec<_>>()
    };
    if keys.is_empty() {
        return 0.0;
    }
    let sum = keys
        .iter()
        .filter_map(|topic| mastery.get(topic).and_then(Value::as_f64))
        .sum::<f64>();
    careerbrew_projects::python_round(sum / keys.len() as f64, 3)
}

pub fn feedback(
    root: &Path,
    repo_root: &Path,
    plugin_knowledge: &Resources,
    plugin_rubrics: &Resources,
    row: &Value,
) -> Result<Vec<String>> {
    let items = items(root, repo_root, plugin_knowledge)?;
    let item = &items[&text(field(row, "item"))];
    let rubrics = rubrics(root, repo_root, plugin_rubrics)?;
    let criteria = field(&rubrics[&text(field(item, "rubric"))], "criteria")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let score = field(row, "score").and_then(Value::as_f64).unwrap_or(0.0);
    let mut lines = vec![format!(
        "Score {:.0}% -> {}; next review {}.",
        score * 100.0,
        text(field(row, "rating")),
        careerbrew_vault::clock::aware_at(&text(field(row, "due")))
            .map(|due| due
                .with_timezone(&crate::local_zone(root))
                .date_naive()
                .to_string())
            .unwrap_or_else(|| chars(&text(field(row, "due")), 10))
    )];
    for id in crate::strings(field(row, "missed")) {
        let criterion = criteria
            .iter()
            .find(|criterion| text(field(criterion, "id")) == id);
        if let Some(criterion) = criterion {
            lines.push(format!("Practice: {}", text(field(criterion, "text"))));
        }
    }
    Ok(lines)
}
