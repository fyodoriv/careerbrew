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

/// Every saved input has a shape both sides read alike.
pub(super) fn readable(store: &Store<'_>, root: &Path) -> bool {
    plain_files(root)
        && goals(root)
        && calendars(root)
        && projects(root)
        && tasks(root)
        && evidence(store, root)
        && plans(store, root)
}

fn is_text(value: &Canon) -> bool {
    matches!(value, Canon::Str(_))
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
        let record = name.ends_with(".json")
            && (name.starts_with("plan-") || name.starts_with("work-"));
        !(record && entry.path().is_dir())
    })
}

/// `long_term` is a list, and no key is there twice.
fn goals(root: &Path) -> bool {
    let Some(goals) = read_yaml(root, "goals.yaml") else {
        return true;
    };
    let Canon::Map(pairs) = &goals else {
        return true;
    };
    let repeated = pairs
        .iter()
        .enumerate()
        .any(|(at, (key, _))| pairs[..at].iter().any(|(earlier, _)| earlier == key));
    !repeated && when_present(&goals, "long_term", |value| matches!(value, Canon::List(_)))
}

/// A calendar's owner is text.
fn calendars(root: &Path) -> bool {
    let Some(file) = read_yaml(root, "day/calendars.yaml") else {
        return true;
    };
    when_present(&file, "calendars", |list| {
        !matches!(list, Canon::List(_))
            || each(list, |calendar| when_present(calendar, "me", is_text))
    })
}

/// Each project has a list of sources, and a promise is a mapping.
fn projects(root: &Path) -> bool {
    let Some(file) = read_yaml(root, "work/projects.yaml") else {
        return true;
    };
    let Some(Canon::Map(projects)) = get(&file, "projects") else {
        return true;
    };
    projects.iter().all(|(_, project)| {
        get(project, "sources").is_some_and(|sources| matches!(sources, Canon::List(_)))
            && when_present(project, "promise", |promise| {
                matches!(promise, Canon::Map(_) | Canon::Null)
            })
    })
}

/// A task's links are a list of mappings.
fn tasks(root: &Path) -> bool {
    let Some(file) = read_yaml(root, "work/tasks.yaml") else {
        return true;
    };
    let Some(Canon::List(tasks)) = get(&file, "tasks") else {
        return true;
    };
    tasks.iter().all(|task| {
        when_present(task, "links", |links| {
            each(links, |link| matches!(link, Canon::Map(_)))
        })
    })
}

/// A note's time has an offset, its title is text and its tags are words.
fn evidence(store: &Store<'_>, root: &Path) -> bool {
    let Ok(rows) = store.read_jsonl(&root.join("work/evidence.jsonl"), false) else {
        return true;
    };
    rows.iter().all(|row| {
        when_present(row, "at", |at| {
            matches!(at, Canon::Str(text) if with_offset(text))
        }) && when_present(row, "title", is_text)
            && when_present(row, "tags", |tags| each(tags, is_text))
    })
}

fn with_offset(text: &str) -> bool {
    let text = text.replace('Z', "+00:00");
    matches!(careerbrew_career::when::parse(&text), Ok((_, Some(_))))
}

/// Every step of a saved plan has a title.
fn plans(store: &Store<'_>, root: &Path) -> bool {
    let Ok(days) = std::fs::read_dir(root.join("day")) else {
        return true;
    };
    days.flatten().all(|entry| {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !(name.starts_with("plan-") && name.ends_with(".json")) {
            return true;
        }
        let Ok(plan) = store.read_json(&entry.path(), Canon::Null, false) else {
            return true;
        };
        when_present(&plan, "schedule", |steps| {
            each(steps, |step| get(step, "title").is_some_and(is_text))
        })
    })
}
