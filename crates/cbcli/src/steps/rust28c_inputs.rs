//! Saved inputs of `work focus`, `day pm-grade` and `day send` that Python
//! stops on, or reads another way (#2121). A command that meets one hands
//! over before its first write.
//!
//! Only the shape of a record is checked here. A file that cannot be read or
//! parsed stays with the code that reads it, which has its own answer.

use careerbrew_vault::canon::Canon;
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
