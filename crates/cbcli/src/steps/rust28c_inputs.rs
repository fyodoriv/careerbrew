//! Saved inputs of `work focus`, `day pm-grade` and `day send` that Python
//! stops on, or reads another way (#2121). A command that meets one hands
//! over before its first write.
//!
//! Only the shape of a record is checked here. A file that cannot be read or
//! parsed stays with the code that reads it, which has its own answer.

use careerbrew_day::loader::DayPlan;
use careerbrew_vault::canon::Canon;
use careerbrew_vault::json_yaml;
use careerbrew_vault::store::Store;
use std::path::Path;

use crate::steps::rust14::{get, read_yaml};

/// Every saved input has a shape both sides read alike. Only `work.focus`
/// reads today's saved plan, so only its `today` is given.
pub(super) fn readable(store: &Store<'_>, root: &Path, today: Option<&str>) -> bool {
    plain_files(root)
        && goals(root)
        && calendars(root)
        && projects(root)
        && tasks(root)
        && evidence(store, root)
        && today.is_none_or(|today| todays_plan(store, root, today))
}

fn is_text(value: &Canon) -> bool {
    matches!(value, Canon::Str(_))
}

/// Python reads `value or default`, so an empty value is no value.
fn falsy(value: &Canon) -> bool {
    match value {
        Canon::Null | Canon::Bool(false) => true,
        Canon::Int(number) => number.to_string() == "0",
        Canon::Str(text) => text.is_empty(),
        Canon::List(items) => items.is_empty(),
        Canon::Map(pairs) => pairs.is_empty(),
        _ => false,
    }
}

/// `test` holds for the value under `key`, when the mapping has the key.
fn when_present(map: &Canon, key: &str, test: impl Fn(&Canon) -> bool) -> bool {
    get(map, key).is_none_or(test)
}

/// `test` holds for every item of a list; anything but a list fails.
fn each(value: &Canon, test: impl Fn(&Canon) -> bool) -> bool {
    matches!(value, Canon::List(items) if items.iter().all(test))
}

/// Python opens these as files and stops on a folder in their place.
fn plain_files(root: &Path) -> bool {
    let named = ["work/tasks.yaml", "metrics.jsonl"];
    if named.iter().any(|rel| root.join(rel).is_dir()) {
        return false;
    }
    let Ok(days) = std::fs::read_dir(root.join("day")) else {
        return true;
    };
    days.flatten().all(|entry| {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let record =
            name.ends_with(".json") && (name.starts_with("plan-") || name.starts_with("work-"));
        !(record && entry.path().is_dir())
    })
}

/// `long_term` is a list.
fn goals(root: &Path) -> bool {
    let Some(goals) = read_yaml(root, "goals.yaml") else {
        return true;
    };
    when_present(&goals, "long_term", |value| matches!(value, Canon::List(_)))
}

/// A calendar's owner is empty, one address or a list of them.
fn calendars(root: &Path) -> bool {
    let Some(file) = read_yaml(root, "day/calendars.yaml") else {
        return true;
    };
    when_present(&file, "calendars", |list| {
        !matches!(list, Canon::List(_))
            || each(list, |calendar| {
                when_present(calendar, "me", |me| {
                    falsy(me) || is_text(me) || each(me, is_text)
                })
            })
    })
}

/// Each open project has a list of sources, and a promise is empty or a
/// mapping. Python does not read the sources of an archived project.
fn projects(root: &Path) -> bool {
    let Some(file) = read_yaml(root, "work/projects.yaml") else {
        return true;
    };
    let Some(Canon::Map(projects)) = get(&file, "projects") else {
        return true;
    };
    projects.iter().all(|(_, project)| {
        let archived = get(project, "archived_at").is_some_and(|at| !falsy(at));
        get(project, "sources").map_or(archived, |sources| matches!(sources, Canon::List(_)))
            && when_present(project, "promise", |promise| {
                falsy(promise) || matches!(promise, Canon::Map(_))
            })
    })
}

/// A task's links are empty, or a list of texts and mappings.
fn tasks(root: &Path) -> bool {
    let Some(file) = read_yaml(root, "work/tasks.yaml") else {
        return true;
    };
    let Some(Canon::List(tasks)) = get(&file, "tasks") else {
        return true;
    };
    tasks.iter().all(|task| {
        when_present(task, "links", |links| {
            matches!(links, Canon::Null)
                || each(links, |link| matches!(link, Canon::Str(_) | Canon::Map(_)))
        })
    })
}

/// A note's time is text that is not a time without an offset, its title is
/// text and its tags are words. A note that counts for a competency stops
/// Python when its time is null or a date only.
fn evidence(store: &Store<'_>, root: &Path) -> bool {
    let Ok(rows) = store.read_jsonl(&root.join("work/evidence.jsonl"), false) else {
        return true;
    };
    rows.iter().all(|row| {
        when_present(
            row,
            "at",
            |at| matches!(at, Canon::Str(text) if !without_offset(text)),
        ) && when_present(row, "title", is_text)
            && when_present(row, "tags", |tags| each(tags, is_text))
    })
}

/// Python cannot subtract such a time from the clock. Text that is no time
/// at all counts as now.
fn without_offset(text: &str) -> bool {
    let text = text.replace('Z', "+00:00");
    matches!(careerbrew_career::when::parse(&text), Ok((_, None)))
}

/// Every study and gate step of today's saved plan has a title. A task's
/// title comes from the task list, and of an older plan Python reads only the
/// task ids.
fn todays_plan(store: &Store<'_>, root: &Path, today: &str) -> bool {
    let path = root.join(format!("day/plan-{today}.json"));
    let Ok(plan) = store.read_json(&path, Canon::Null, false) else {
        return true;
    };
    when_present(&plan, "schedule", |steps| {
        each(steps, |step| {
            let own_title = matches!(get(step, "task"), Some(Canon::Str(task))
                if task.starts_with("goal:") || task.starts_with("gate:"));
            !own_title || get(step, "title").is_some_and(is_text)
        })
    })
}

/// A day command and the saved files that Python stops on there (#1995).
#[derive(Clone, Copy, PartialEq)]
pub(in crate::steps) enum DayCommand {
    Next,
    /// `day next` outside work hours: Python reads only the projects then.
    NextAfterHours,
    Plan,
    Log,
    End,
}

/// Python reads `goals.yaml` queue with `.get` on every item. No queue means
/// the one `upcoming` goal of older files.
pub(in crate::steps) fn goals_queue_reads(goals: &Canon) -> bool {
    if falsy(goals) {
        return true;
    }
    if !matches!(goals, Canon::Map(_)) {
        return false;
    }
    let goal = |goal: &Canon| matches!(goal, Canon::Map(_));
    match get(goals, "queue") {
        None | Some(Canon::Null) => {
            get(goals, "upcoming").is_none_or(|upcoming| falsy(upcoming) || goal(upcoming))
        }
        Some(queue) => items_are(queue, goal),
    }
}

/// Python walks the value: a list of items `test` accepts, or an empty text or
/// mapping, which has no items.
fn items_are(value: &Canon, test: impl Fn(&Canon) -> bool) -> bool {
    match value {
        Canon::List(items) => items.iter().all(test),
        Canon::Str(_) | Canon::Map(_) => falsy(value),
        _ => false,
    }
}

/// A saved YAML or JSON file. None: no such file. Some(None): unreadable.
fn saved(store: &Store<'_>, root: &Path, rel: &str) -> Option<Option<Canon>> {
    let path = root.join(rel);
    std::fs::symlink_metadata(&path).ok()?;
    let parse = if rel.ends_with(".json") {
        json_yaml::json_read
    } else {
        json_yaml::yaml_read
    };
    Some(
        store
            .read_text(&path, None, false)
            .ok()
            .flatten()
            .and_then(|text| parse(&text).ok()),
    )
}

/// A file that is absent or empty, or a mapping that `test` accepts.
fn mapping(store: &Store<'_>, root: &Path, rel: &str, test: impl Fn(&Canon) -> bool) -> bool {
    saved(store, root, rel).is_none_or(|read| {
        read.is_some_and(|data| falsy(&data) || matches!(data, Canon::Map(_)) && test(&data))
    })
}

/// `priorities.links` on an open task: a text or a mapping for each link. It
/// is not called for a task of another status.
fn links_read(task: &Canon) -> bool {
    let open = get(task, "status")
        .is_none_or(|status| matches!(status, Canon::Str(text) if text == "open"));
    !open
        || get(task, "links").is_none_or(|links| match links {
            Canon::Str(_) | Canon::Map(_) => true,
            Canon::List(links) => links
                .iter()
                .all(|link| matches!(link, Canon::Str(_) | Canon::Map(_))),
            other => falsy(other),
        })
}

/// The first saved file that Python stops on in `command`, as a path under
/// the data folder.
pub(in crate::steps) fn python_stops_on(
    store: &Store<'_>,
    root: &Path,
    day: &str,
    command: DayCommand,
) -> Option<String> {
    // `day plan` does not look for stale sources, so it reads none.
    let project = |project: &Canon| {
        matches!(project, Canon::Map(_))
            && (command == DayCommand::Plan
                || get(project, "archived_at").is_some_and(|at| !falsy(at))
                || get(project, "sources").is_some_and(|sources| {
                    items_are(sources, |source| matches!(source, Canon::Map(_)))
                }))
    };
    let projects = |file: &Canon| {
        when_present(file, "projects", |projects| match projects {
            Canon::Map(rows) => rows.iter().all(|(_, row)| project(row)),
            other => falsy(other),
        })
    };
    if !mapping(store, root, "work/projects.yaml", projects) {
        return Some("work/projects.yaml".into());
    }
    if command == DayCommand::NextAfterHours {
        return None;
    }
    if !evidence_reads(store, root) {
        return Some("work/evidence.jsonl".into());
    }
    let tasks = |file: &Canon| {
        when_present(file, "tasks", |tasks| {
            items_are(tasks, |task| {
                matches!(task, Canon::Map(_)) && links_read(task)
            })
        })
    };
    if !mapping(store, root, "work/tasks.yaml", tasks) {
        return Some("work/tasks.yaml".into());
    }
    let goals = |file: &Canon| {
        goals_queue_reads(file)
            && when_present(file, "long_term", |goals| {
                items_are(goals, |goal| matches!(goal, Canon::Map(_)))
            })
    };
    if !mapping(store, root, "goals.yaml", goals) {
        return Some("goals.yaml".into());
    }
    // The files of one command only, each with the list it walks and the key
    // Python takes from every row.
    let rows: Vec<(String, &str, &str)> = match command {
        DayCommand::Next => vec![(format!("day/plan-{day}.json"), "schedule", "task")],
        DayCommand::Log => vec![("day/inbox.json".into(), "items", "status")],
        DayCommand::End => vec![
            ("day/inbox.json".into(), "items", "status"),
            (format!("day/handoff-{day}.json"), "items", "id"),
        ],
        DayCommand::NextAfterHours | DayCommand::Plan => Vec::new(),
    };
    for (rel, list, key) in rows {
        let reads = |file: &Canon| {
            when_present(file, list, |items| {
                items_are(items, |item| get(item, key).is_some())
            })
        };
        if !mapping(store, root, &rel, reads) {
            return Some(rel);
        }
    }
    let calendars = "day/calendars.yaml";
    // Python's `day end` of an ended day reads no calendar.
    let ended = command == DayCommand::End && day_ended(store, root, day);
    if command != DayCommand::NextAfterHours
        && !ended
        && saved(store, root, calendars)
            .flatten()
            .is_some_and(|file| owner_stops(&file))
    {
        return Some(calendars.into());
    }
    let records = |file: Canon| {
        let list = |rows: &Canon| matches!(rows, Canon::List(_));
        matches!(file, Canon::Map(_))
            && when_present(&file, "sessions", list)
            && when_present(&file, "claims", list)
    };
    let sessions = "work/sessions.json";
    if command == DayCommand::End
        && saved(store, root, sessions).is_some_and(|read| !read.is_some_and(records))
    {
        return Some(sessions.into());
    }
    None
}

/// The day's work record holds its end.
fn day_ended(store: &Store<'_>, root: &Path, day: &str) -> bool {
    saved(store, root, &format!("day/work-{day}.json"))
        .flatten()
        .is_some_and(|record| get(&record, "end").is_some_and(|end| !falsy(end)))
}

/// Python walks an ics calendar's `me` and stops on a number (#2262). It parses
/// the calendar first, so only a local file that parses gets there.
fn owner_stops(file: &Canon) -> bool {
    let text = |row: &Canon, key: &str| match get(row, key) {
        Some(Canon::Str(text)) => Some(text.clone()),
        _ => None,
    };
    let number = |me: &Canon| match me {
        Canon::Int(_) | Canon::Bool(true) => !falsy(me),
        Canon::Float(number) => *number != 0.0,
        _ => false,
    };
    let readable = |path: String| {
        let path = match (path.strip_prefix("~/"), std::env::var("HOME")) {
            (Some(rest), Ok(home)) => Path::new(&home).join(rest),
            _ => path.into(),
        };
        std::fs::read_to_string(path)
            .is_ok_and(|text| careerbrew_sources::calendar::is_calendar(&text))
    };
    matches!(get(file, "calendars"), Some(Canon::List(rows)) if rows.iter().any(|row| {
        text(row, "kind").as_deref() == Some("ics")
            && get(row, "me").is_some_and(number)
            && text(row, "path").is_some_and(readable)
    }))
}

/// The saved record that stops Python in `day pm-grade` and `day send`, with
/// Python's exit code (#2217). The grade reads today's saved log, and the
/// update takes `.get` on every row of the edit history.
pub(super) fn update_stops_on(
    store: &Store<'_>,
    root: &Path,
    today: &str,
    grading: bool,
) -> Option<(String, i32)> {
    let edits = careerbrew_day::pm_learn::HISTORY;
    let rows = store.read_jsonl(&root.join(edits), false);
    if rows.is_ok_and(|rows| !rows.iter().all(|row| matches!(row, Canon::Map(_)))) {
        return Some((edits.into(), 1));
    }
    // `day send` names a log it cannot read in its own words.
    let log = format!("day/log-{today}.md");
    let unread = crate::steps::rust16::existing_record(store, &root.join(&log), |_| true).is_err();
    (grading && unread).then_some((log, 2))
}

/// Python makes a set of a note's tags, so a list or a mapping inside a list
/// stops it.
fn hashable_tags(tags: &Canon) -> bool {
    match tags {
        Canon::List(tags) => tags
            .iter()
            .all(|tag| !matches!(tag, Canon::List(_) | Canon::Map(_))),
        other => matches!(other, Canon::Str(_) | Canon::Map(_)),
    }
}

/// A saved YAML file with a byte-order mark after the first one. The native
/// reader refuses it and PyYAML may read it, so it is not a damaged file
/// (#2175).
pub(in crate::steps) fn stray_mark(store: &Store<'_>, root: &Path, rel: &str) -> bool {
    rel.ends_with(".yaml")
        && store
            .read_text(&root.join(rel), None, false)
            .ok()
            .flatten()
            .is_some_and(|text| json_yaml::stray_mark(&text))
}

/// True when Python may answer without reading the damaged `rel`, or may read
/// it. The command then goes to Python.
pub(in crate::steps) fn python_may_skip(
    store: &Store<'_>,
    root: &Path,
    day: &str,
    rel: &str,
    command: DayCommand,
) -> bool {
    if stray_mark(store, root, rel) {
        return true;
    }
    // In or just before a meeting, `day next` reads only the projects.
    if command == DayCommand::Next && rel != "work/projects.yaml" && meets_on(store, root, day) {
        return true;
    }
    // Python reads notes and `long_term` to rate the ladder, and drops the
    // error of a ladder or level that is unknown before it reads them.
    let rated_only = match rel {
        "work/evidence.jsonl" => true,
        "goals.yaml" => saved(store, root, rel)
            .flatten()
            .is_some_and(|goals| goals_queue_reads(&goals)),
        _ => false,
    };
    rated_only && !ladder_known(root)
}

/// The day has a meeting, or a calendar that only Python reads.
fn meets_on(store: &Store<'_>, root: &Path, day: &str) -> bool {
    let Ok(date) = day.parse::<chrono::NaiveDate>() else {
        return true;
    };
    let midnight = date.and_time(chrono::NaiveTime::MIN).and_utc();
    let plan = DayPlan::new(midnight.timestamp_micros());
    careerbrew_day::loader::calendar(root, store, &plan)
        .is_none_or(|calendar| !calendar.day(plan.day.0).is_empty())
}

/// `promo.assess` accepts the ladder and the level of the settings.
fn ladder_known(root: &Path) -> bool {
    let settings = read_yaml(root, "settings.yaml");
    let text = |key: &str, default: &str| match settings.as_ref().and_then(|file| get(file, key)) {
        None => Some(default.to_owned()),
        Some(Canon::Str(value)) => Some(value.clone()),
        Some(_) => None,
    };
    let (Some(ladder), Some(level)) = (
        text("ladder", "generic-swe"),
        text("target_level", "senior"),
    ) else {
        return false;
    };
    careerbrew_career::ladder_grade::levels(&ladder, &level).is_ok()
}

/// Python takes a note's title as text and looks in its tags, and for a note
/// that counts for a competency it subtracts its time from the clock.
fn evidence_reads(store: &Store<'_>, root: &Path) -> bool {
    let path = root.join("work/evidence.jsonl");
    if std::fs::symlink_metadata(&path).is_err() {
        return true;
    }
    let Ok(rows) = store.read_jsonl(&path, false) else {
        return false;
    };
    let ladder = ladder_competencies(root);
    rows.iter().all(|row| {
        if !matches!(row, Canon::Map(_))
            || !when_present(row, "title", is_text)
            || !when_present(row, "tags", hashable_tags)
        {
            return false;
        }
        let odd_time = get(row, "at").is_some_and(|at| match at {
            Canon::Str(text) => without_offset(text),
            _ => true,
        });
        !odd_time || {
            let row = careerbrew_setup::value::from_canon(row);
            !ladder
                .iter()
                .any(|competency| careerbrew_career::promo::matches(&row, competency))
        }
    })
}

/// The competencies of the saved ladder; none for a ladder that is unknown.
fn ladder_competencies(root: &Path) -> Vec<serde_json::Value> {
    let name = read_yaml(root, "settings.yaml")
        .and_then(|settings| match get(&settings, "ladder") {
            Some(Canon::Str(name)) => Some(name.clone()),
            _ => None,
        })
        .unwrap_or_else(|| "generic-swe".into());
    careerbrew_career::promo::ladders()
        .ok()
        .and_then(|mut ladders| ladders.remove(&name))
        .and_then(|ladder| ladder["competencies"].as_array().cloned())
        .unwrap_or_default()
}
