//! `day/log.py` `build` and `_signals` (#1368): the day dict that `render`
//! and the PM report read. No state and no writes: the caller passes the
//! plan of the week (`Planner`), the tasks, the feed and the ranked projects.
//!
//! An error means Rust cannot answer, or Python raises: ask Python.
use crate::log_view::LogDay;
use crate::{field, log_detail, log_parts, parse_iso, py_str, strip, truthy, value_error};
use crate::{words, Result, Stamp};
use careerbrew_career::py::Re;
use careerbrew_projects::{priorities, project_priority};
use chrono::NaiveDate;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};

/// `GROUPS`, in Python's order: each group and the row kinds it takes.
const GROUPS: [(&str, &[&str]); 4] = [
    ("Shipped", &["commit", "pr", "github", "jira"]),
    ("Meetings", &["meeting"]),
    ("Notes", &["note"]),
    (
        "Other work",
        &[
            "gdocs",
            "slack",
            "zoom",
            "outlook",
            "pagerduty",
            "feed",
            "external",
        ],
    ),
];

/// One placed task of a plan: its id and title.
pub struct Placed {
    pub task: String,
    pub title: String,
}

/// What `build` reads.
pub struct Sources<'a> {
    pub day: NaiveDate,
    pub tomorrow: NaiveDate,
    /// `results.load(day)`.
    pub rows: &'a [Value],
    /// `feed.personal_ids()`.
    pub personal: &'a BTreeSet<String>,
    /// `_evidence_links()`.
    pub links: &'a BTreeMap<String, String>,
    /// `feed.load()` and `feed.originals()`.
    pub events: &'a [Value],
    pub originals: &'a BTreeMap<String, Value>,
    /// `project_priority.entries()`.
    pub ranked: &'a [Value],
    /// The blocks of the days before `tomorrow`, and of `tomorrow`.
    pub held: &'a [Placed],
    pub planned: &'a [Placed],
    /// `priorities.load()`.
    pub tasks: &'a [Value],
    /// Every task id a project links.
    pub linked: &'a BTreeSet<String>,
    /// `projects.task_projects()`.
    pub of: &'a Map<String, Value>,
    pub housekeeping: &'a [String],
    pub questions: &'a [String],
    pub advice: &'a [String],
    pub zone: chrono_tz::Tz,
    /// The private terms, hidden before a title or a note is cut.
    pub terms: &'a [String],
}

/// `normalize(title)`: a merged PR title and its commit subject are one line.
fn normalize(title: &str) -> String {
    let suffix = Re::new(r"\s*\(#\d+\)\s*$", false);
    words(&suffix.sub(strip(title), "").to_lowercase()).join(" ")
}

/// The pull request a row names: its number, from the title or the id, and its
/// `pr:repo#number` id.
fn names_pr<'a>(title: &str, id: Option<&'a str>) -> (Option<String>, Option<&'a str>) {
    let pr = id.filter(|id| id.starts_with("pr:"));
    let in_title = Re::new(r"\(#(\d+)\)\s*$", false)
        .captures(strip(title))
        .and_then(|found| found[0].clone());
    let in_id = pr.and_then(|id| id.rsplit_once('#'));
    (in_title.or_else(|| in_id.map(|(_, n)| n.to_owned())), pr)
}

/// Two rows with one title are one action unless both name a pull request
/// and the names differ.
fn one_action(a: &(Option<String>, Option<&str>), b: &(Option<String>, Option<&str>)) -> bool {
    let differ = matches!((&a.0, &b.0), (Some(a), Some(b)) if a != b)
        || matches!((a.1, b.1), (Some(a), Some(b)) if a != b);
    !differ
}

/// Prep gates and study blocks are the owner's own prep.
fn own_prep(task: &str) -> bool {
    task.starts_with("goal:") || task.starts_with("gate:")
}

/// The row's `key` as a set member; an unhashable value raises in Python.
fn member<'a>(row: &'a Value, key: &str) -> Result<Option<&'a str>> {
    match field(row, key) {
        Some(Value::Array(_) | Value::Object(_)) => Err(value_error("unhashable row value")),
        value => Ok(value.and_then(Value::as_str)),
    }
}

/// `str(value or "")`.
fn shown(value: Option<&Value>) -> Result<String> {
    match value.filter(|value| truthy(Some(value))) {
        None => Ok(String::new()),
        Some(value) => py_str(value).ok_or_else(|| value_error("a value only Python can print")),
    }
}

/// The work rows of the day, oldest first, without personal ones.
fn work_rows(sources: &Sources) -> Result<Vec<Value>> {
    let mut rows = Vec::new();
    for row in sources.rows {
        if !row.is_object() {
            return Err(value_error("a result row that is not an object"));
        }
        let mut private = truthy(field(row, "personal"));
        for key in ["id", "ref"] {
            private |= member(row, key)?.is_some_and(|id| sources.personal.contains(id));
        }
        if !private {
            let at = match field(row, "at") {
                None => String::new(),
                Some(value) => {
                    py_str(value).ok_or_else(|| value_error("a time only Python can print"))?
                }
            };
            rows.push((at, row.clone()));
        }
    }
    rows.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(rows.into_iter().map(|(_, row)| row).collect())
}

type Done = (Map<String, Value>, Map<String, Value>);

#[test]
fn hidden_title_keeps_the_raw_ticket_reference() {
    let day = NaiveDate::from_ymd_opt(2026, 10, 20).unwrap();
    let row = json!({"kind":"pr","id":"p1","title":format!("{} PROJ-12345","q".repeat(152))});
    let (titles, details) = done(&Sources {
        day,
        tomorrow: day.succ_opt().unwrap(),
        rows: &[row],
        personal: &BTreeSet::new(),
        links: &BTreeMap::new(),
        events: &[],
        originals: &BTreeMap::new(),
        ranked: &[],
        held: &[],
        planned: &[],
        tasks: &[],
        linked: &BTreeSet::new(),
        of: &Map::new(),
        housekeeping: &[],
        questions: &[],
        advice: &[],
        zone: chrono_tz::UTC,
        terms: &["PROJ-12345".into()],
    })
    .unwrap();
    let detail = &details["Shipped"][0];
    assert_eq!(detail["related"], json!(["PROJ-12"]));
    assert_eq!(titles["Shipped"][0], detail["title"]);
    assert!(!detail["title"].as_str().unwrap().contains("PROJ"));
}

/// The `done` titles and their detail rows, one change one line.
fn done(sources: &Sources) -> Result<Done> {
    let mut rows = work_rows(sources)?;
    let notes = log_parts::meeting_notes(&rows, sources.events, sources.originals, sources.terms)?;
    let mut titles: [Vec<Value>; 4] = Default::default();
    let mut details: [Vec<Value>; 4] = Default::default();
    let mut seen = BTreeMap::<String, Vec<_>>::new();
    // PR rows first: they carry the link.
    rows.sort_by_key(|row| {
        !matches!(
            field(row, "kind").and_then(Value::as_str),
            Some("pr" | "github")
        )
    });
    for row in &rows {
        let title = strip(&shown(field(row, "title"))?).to_owned();
        let Some(group) = member(row, "kind")?
            .and_then(|kind| GROUPS.iter().position(|(_, kinds)| kinds.contains(&kind)))
        else {
            continue;
        };
        if title.is_empty() {
            continue;
        }
        let pr = names_pr(&title, field(row, "id").and_then(Value::as_str));
        let same = seen.entry(normalize(&title)).or_default();
        if same.iter().any(|kept| one_action(kept, &pr)) {
            continue;
        }
        same.push(pr);
        let raw = careerbrew_policy::outputs::cut(&title, 160, &[]);
        let mut detail = log_detail::done_detail(row, &raw, sources.links, sources.ranked);
        let title = careerbrew_policy::outputs::cut(&title, 160, sources.terms);
        detail["title"] = json!(title);
        let id = field(row, "ref")
            .filter(|value| truthy(Some(value)))
            .or_else(|| field(row, "id"));
        match id {
            Some(Value::String(id)) => {
                if let Some(summary) = notes.get(id) {
                    detail["meeting_summary"] = json!(summary);
                }
            }
            // Python reads `r["id"]` when the row has no truthy `ref`.
            _ => return Err(value_error("a row with no text id")),
        }
        titles[group].push(json!(title));
        details[group].push(detail);
    }
    let grouped = |lists: [Vec<Value>; 4]| {
        GROUPS
            .iter()
            .zip(lists)
            .map(|((name, _), list)| ((*name).to_owned(), Value::Array(list)))
            .collect::<Map<_, _>>()
    };
    Ok((grouped(titles), grouped(details)))
}

/// `t[key]` where Python prints it: a text.
fn text_of<'a>(task: &'a Value, key: &str) -> Result<&'a str> {
    field(task, key)
        .and_then(Value::as_str)
        .ok_or_else(|| value_error("a task field that is not text"))
}

/// The task's `due` as `str()`; None when it is falsy.
fn due_of(task: &Value) -> Result<Option<String>> {
    match field(task, "due").filter(|value| truthy(Some(value))) {
        None => Ok(None),
        Some(Value::String(due)) => Ok(Some(due.clone())),
        // `20261208` is a due date that `POST /api/tasks` saves as a number.
        Some(due @ Value::Number(_)) => py_str(due).map(Some).ok_or_else(due_error),
        Some(_) => Err(due_error()),
    }
}

fn due_error() -> crate::DayError {
    value_error("a due date that is not text")
}

/// `build(day)`: the day dict.
pub fn build(sources: &Sources) -> Result<Value> {
    let (done, done_details) = done(sources)?;
    let (day, tomorrow) = (sources.day.to_string(), sources.tomorrow.to_string());
    let of = sources.of;

    // `by_id` and `open_tasks` are Python dicts: the last row of an id wins.
    let mut by_id = BTreeMap::new();
    let mut open_order = Vec::new();
    let mut open = BTreeMap::new();
    for task in sources.tasks {
        let id = text_of(task, "id")?;
        by_id.insert(id, task);
        if priorities::is_open(task) && open.insert(id, task).is_none() {
            open_order.push(id);
        }
    }
    let row = |placed: &Placed| {
        by_id.get(placed.task.as_str()).map_or_else(
            || json!({"id": placed.task, "title": placed.title}),
            |task| (*task).clone(),
        )
    };
    let detail =
        |task: &Value, reason: &str| log_detail::plan_detail(task, of, reason, sources.ranked);

    let held = sources
        .held
        .iter()
        .filter(|placed| !own_prep(&placed.task))
        .collect::<Vec<_>>();
    let mut planned = Vec::new();
    let mut planned_details = Vec::new();
    for placed in sources.planned.iter().filter(|p| !own_prep(&p.task)) {
        let task = by_id.get(placed.task.as_str());
        let who = match task.and_then(|task| field(task, "source")) {
            None => "user".to_owned(),
            Some(value) => {
                py_str(value).ok_or_else(|| value_error("a source only Python can print"))?
            }
        };
        let why = shown(task.and_then(|task| field(task, "why")))?;
        let mut label = format!("{} {}", placed.task, placed.title);
        if who != "user" && !why.is_empty() {
            label.push_str(&format!(" (added by {who}: {why})"));
        }
        planned.push(label);
        planned_details.push(detail(
            &row(placed),
            "Placed on the plan by score: impact, urgency, due date, promotion gaps, and project priority.",
        )?);
    }

    let held_ids = held
        .iter()
        .map(|p| p.task.as_str())
        .collect::<BTreeSet<_>>();
    let extra = sources
        .linked
        .iter()
        .map(String::as_str)
        .filter(|id| {
            let prefix = format!("{id} ");
            open.contains_key(id)
                && !held_ids.contains(id)
                && !planned.iter().any(|label| label.starts_with(&prefix))
        })
        .collect::<Vec<_>>();
    for id in extra {
        let task = open[id];
        planned.push(format!(
            "{id} {} (project next step)",
            text_of(task, "title")?
        ));
        let project = match of.get(id) {
            None => String::new(),
            Some(value) => {
                py_str(value).ok_or_else(|| value_error("a project only Python can print"))?
            }
        };
        planned_details.push(detail(
            task,
            &format!("The next step of project {project}."),
        )?);
    }
    let later = held
        .iter()
        .map(|placed| detail(&row(placed), "Planned for later today by score."))
        .collect::<Result<Vec<_>>>()?;

    let mut blockers = Vec::new();
    let mut blocker_details = Vec::new();
    let mut risks = Vec::new();
    for id in open_order {
        let task = open[id];
        let Some(due) = due_of(task)? else {
            continue;
        };
        if due < day {
            let title = text_of(task, "title")?;
            blockers.push(format!("{id} {title} is overdue (due {due})"));
            blocker_details.push(json!({
                "task": id,
                "title": title,
                "due": due,
                "url": log_detail::web_url(task),
                "project": of.get(id).cloned().unwrap_or_else(|| json!("")),
                "priority": log_detail::priority_of(task, of, sources.ranked),
            }));
        } else if due <= tomorrow {
            risks.push(format!("{id} {} is due {due}", text_of(task, "title")?));
        }
    }

    Ok(json!({
        "day": day,
        "tomorrow": tomorrow,
        "done": done,
        "planned": planned,
        "today_holds": held.len(),
        "blockers": blockers,
        "risks": risks,
        // Homes with a project source to check stay in Python.
        "housekeeping": sources.housekeeping,
        "questions": sources.questions,
        "advice": sources.advice,
        "details": {
            "done": done_details,
            "planned": planned_details,
            "blockers": blocker_details,
            "later_today": later,
            "signals": signals(sources.events, sources.day, sources.zone, sources.ranked)?,
        },
    }))
}

/// The fields of the day dict that `log_view::render` reads.
pub fn log_day(d: &Value) -> LogDay {
    let strings = |value: &Value| {
        value
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    let text = |key: &str| d[key].as_str().unwrap_or_default().to_owned();
    LogDay {
        day: text("day"),
        tomorrow: text("tomorrow"),
        done: GROUPS
            .iter()
            .map(|(name, _)| ((*name).to_owned(), strings(&d["done"][*name])))
            .collect(),
        planned: strings(&d["planned"]),
        today_holds: truthy(field(d, "today_holds")),
        blockers: strings(&d["blockers"]),
        risks: strings(&d["risks"]),
        questions: strings(&d["questions"]),
        advice: strings(&d["advice"]),
        housekeeping: strings(&d["housekeeping"]),
    }
}

/// `_signals(day, ranked)`: the owner's launch posts and initiative
/// check-ins of the day. A reply to an ask is no check-in.
pub fn signals(
    events: &[Value],
    day: NaiveDate,
    zone: chrono_tz::Tz,
    ranked: &[Value],
) -> Result<Vec<Value>> {
    let mut asks = BTreeSet::new();
    for event in events {
        if truthy(field(event, "to_me"))
            || field(event, "triage").and_then(Value::as_str) == Some("act")
        {
            asks.insert(member(event, "id")?.ok_or_else(|| value_error("an ask with no id"))?);
        }
    }
    let mut out = Vec::new();
    for event in events {
        if !truthy(field(event, "signal"))
            || truthy(field(event, "personal"))
            || field(event, "actor").and_then(Value::as_str) != Some("me")
        {
            continue;
        }
        let signal = &event["signal"];
        if signal == "check-in"
            && member(event, "thread")?.is_some_and(|thread| asks.contains(thread))
        {
            continue;
        }
        let at = match field(event, "at") {
            None => String::new(),
            Some(value) => {
                py_str(value).ok_or_else(|| value_error("a time only Python can print"))?
            }
        };
        let local = match parse_iso(&at) {
            Some(Stamp::Aware(when)) => when.with_timezone(&zone).date_naive(),
            Some(Stamp::Naive(when)) => when.date(),
            None => continue,
        };
        if local != day {
            continue;
        }
        let (channel, url) = (shown(field(event, "channel"))?, shown(field(event, "url"))?);
        let project = shown(field(event, "project"))?;
        let keys = project_priority::keys(&channel, "", &url, &project, ranked);
        let hit = project_priority::matching(&keys, ranked);
        let project = hit.map_or(json!(project), |entry| entry["name"].clone());
        out.push(
            json!({"signal": signal, "channel": channel, "url": url, "project": project, "at": at}),
        );
    }
    Ok(out)
}
