//! Validate only the saved fields read by a day command, before any effects.
use crate::loader::field;
use careerbrew_vault::{canon::Canon, damaged, json_yaml, store::Store};
use std::path::Path;

#[derive(Clone, Copy, PartialEq)]
pub enum Reader {
    Log,
    Planner,
    Inbox { show: bool },
    Web,
}

/// A record opened without creating a key or taking a write lock.
pub struct Record {
    file: &'static str,
    text: String,
    sealed: bool,
}

impl Record {
    pub fn read(store: &Store, root: &Path, file: &'static str) -> Option<Self> {
        let (bytes, sealed) = store.read_record(&root.join(file), false).ok()??;
        Some(Self {
            file,
            text: String::from_utf8(bytes).ok()?,
            sealed,
        })
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn problem(&self, list: &str, i: usize, key: &str, wrong: &str, fix: &str) -> String {
        let index = i.to_string();
        let segments = [list, index.as_str()];
        let row = if list == "upcoming" {
            &segments[..1]
        } else {
            &segments[..]
        };
        let mut path = row.to_vec();
        path.push(key);
        let format = if self.file.ends_with(".json") {
            "json"
        } else {
            "yaml"
        };
        let line = if self.sealed {
            None
        } else {
            damaged::line_of(&self.text, format, &path)
                .or_else(|| damaged::line_of(&self.text, format, row))
        };
        let place = line.map_or_else(
            || format!("item {}, key {key}", i + 1),
            |n| format!("line {n}"),
        );
        damaged::message(self.file, &place, wrong, fix)
    }
}

pub fn tasks(store: &Store, root: &Path, reader: Reader) -> Option<String> {
    let record = Record::read(store, root, "work/tasks.yaml")?;
    let Canon::Map(top) = json_yaml::diagnostic_yaml(record.text(), &[])? else {
        return None;
    };
    let Canon::List(rows) = field(&top, "tasks")? else {
        return None;
    };
    let mut seen = std::collections::BTreeSet::new();
    // Reserve the ids of existing tasks first, even if a proposal precedes
    // its namesake in file order. Only the proposal needs a new id.
    if matches!(reader, Reader::Inbox { .. }) {
        for row in rows {
            let Canon::Map(fields) = row else { continue };
            if !matches!(field(fields, "status"), Some(Canon::Str(s)) if s == "proposed") {
                if let Some(Canon::Str(id)) = field(fields, "id") {
                    seen.insert(id);
                }
            }
        }
    }
    for (i, row) in rows.iter().enumerate() {
        let Canon::Map(fields) = row else { continue };
        let get = |key| field(fields, key);
        let problem = |key, wrong, fix| Some(record.problem("tasks", i, key, wrong, fix));
        let proposed = matches!(get("status"), Some(Canon::Str(s)) if s == "proposed");
        if let Reader::Inbox { show } = reader {
            if !proposed {
                continue;
            }
            let Some(Canon::Str(id)) = get("id") else {
                return problem("id", "id must be text", "give the task a unique text id");
            };
            if !seen.insert(id) {
                return problem(
                    "id",
                    "id repeats another task id",
                    "give the task a unique text id",
                );
            }
            if show && id.contains(['\n', '\r']) {
                return problem("id", "id contains a line break", "write the id on one line");
            }
            continue;
        }
        if reader != Reader::Web {
            if !matches!(get("id"), Some(Canon::Str(s)) if !s.is_empty()) {
                return problem(
                    "id",
                    "id must be nonempty text",
                    "give the task a unique text id",
                );
            };
            if !matches!(get("title"), Some(Canon::Str(_))) {
                return problem(
                    "title",
                    "title must be text",
                    "write the task title in quotes",
                );
            }
        }
        if let Some(due) = get("due") {
            let invalid = match reader {
                Reader::Planner => !matches!(due, Canon::Null | Canon::Str(_) | Canon::Date(_)),
                Reader::Web => matches!(due, Canon::Map(_) | Canon::List(_)),
                _ => false,
            };
            if invalid && !crate::planner::api_due(due) {
                return problem("due", "due must be a date", "write the date as 2026-12-31");
            }
        }
    }
    None
}

pub fn goals(store: &Store, root: &Path) -> Option<String> {
    let record = Record::read(store, root, "goals.yaml")?;
    let Canon::Map(top) = json_yaml::diagnostic_yaml(record.text(), &["minutes_per_day"])? else {
        return None;
    };
    let (list, rows) = match field(&top, "queue") {
        Some(Canon::List(rows)) => ("queue", rows.as_slice()),
        None | Some(Canon::Null) => ("upcoming", std::slice::from_ref(field(&top, "upcoming")?)),
        _ => return None,
    };
    for (i, row) in rows.iter().enumerate() {
        let Canon::Map(fields) = row else { continue };
        if fields.is_empty() {
            continue;
        }
        let get = |key| field(fields, key);
        let problem = |key, wrong, fix| Some(record.problem(list, i, key, wrong, fix));
        if get("kind").is_none() {
            return problem("kind", "kind is missing", "add kind: custom to the goal");
        }
        if let Some(topics) = get("topics").filter(|v| !matches!(v, Canon::Null)) {
            if !matches!(topics, Canon::List(items) if items.iter().all(|item| matches!(item, Canon::Str(_))))
            {
                return problem(
                    "topics",
                    "topics must be a list of texts",
                    "write topics as a list of quoted texts",
                );
            }
        }
        let excess = match get("minutes_per_day") {
            Some(Canon::Int(n)) => n
                .to_string()
                .parse::<i64>()
                .map_or(true, |n| n.unsigned_abs() > 1_000_000),
            Some(Canon::Float(n)) => n.abs() > 1_000_000.0,
            Some(Canon::Str(s)) if s.contains('_') => {
                return problem(
                    "minutes_per_day",
                    "minutes_per_day contains an unsupported underscore",
                    "write minutes_per_day: 30",
                );
            }
            Some(Canon::Str(s)) => s.trim().parse::<f64>().is_ok_and(|n| n.abs() > 1_000_000.0),
            _ => false,
        };
        if excess {
            return problem(
                "minutes_per_day",
                "minutes_per_day must be a whole number from 10 to 600",
                "write minutes_per_day: 30",
            );
        }
        if let Some(date) = get("date").filter(|d| !matches!(d, Canon::Null)) {
            if let Canon::Str(text) = date {
                if text.as_bytes().first().is_some_and(u8::is_ascii_digit)
                    && crate::planner::iso_date(text).is_none()
                {
                    return problem(
                        "date",
                        "date is not a calendar date",
                        "write the date as '2026-12-31'",
                    );
                }
            }
            if get("title").is_some_and(|v| !matches!(v, Canon::Str(_) | Canon::Int(_))) {
                return problem(
                    "title",
                    "title must be text or a whole number",
                    "write the goal title in quotes",
                );
            }
        }
    }
    None
}
