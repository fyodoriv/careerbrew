//! Read-only checks shared by the API, startup and each watcher turn.
use careerbrew_vault::{
    canon::Canon,
    damaged::{line_of, message},
    json_yaml,
    store::Store,
};
use std::{io::Read, path::Path};

fn get<'a>(value: &'a Canon, key: &str) -> Option<&'a Canon> {
    let Canon::Map(pairs) = value else {
        return None;
    };
    careerbrew_reports::review::get(pairs, key)
}

const RESTORE: &str = "restore it from a backup";

pub struct Record<'a> {
    file: &'a str,
    pub raw: String,
    sealed: bool,
}

impl<'a> Record<'a> {
    pub fn read(store: &Store, root: &Path, file: &'a str) -> Option<Self> {
        let path = root.join(file);
        let meta = std::fs::symlink_metadata(&path).ok()?;
        if !meta.is_file() && !path.is_file() {
            return Some(Self {
                file,
                raw: "\0".into(),
                sealed: false,
            });
        }
        let mut header = [0; careerbrew_vault::MAGIC.len()];
        let sealed = std::fs::File::open(&path)
            .and_then(|mut f| f.read_exact(&mut header))
            .is_ok()
            && header == careerbrew_vault::MAGIC;
        let raw = store
            .read_text(&path, None, false)
            .ok()
            .flatten()
            .unwrap_or_else(|| "\0".into());
        Some(Self { file, raw, sealed })
    }

    pub fn invalid(
        &self,
        path: &[&str],
        index: usize,
        key: &str,
        wrong: &str,
        fix: &str,
    ) -> String {
        let format = self.file.rsplit('.').next().unwrap_or_default();
        let line = if self.sealed {
            None
        } else {
            line_of(&self.raw, format, path)
        };
        let place = line.map_or_else(
            || format!("item {}, key {key}", index + 1),
            |n| format!("line {n}"),
        );
        message(self.file, &place, wrong, fix)
    }
}

/// The values of one owner rule, as `feed._check_rule` takes them.
fn rule_values(rule: &Canon) -> bool {
    let word = |value: &Canon| matches!(value, Canon::Str(text) if !text.is_empty());
    let Canon::Map(pairs) = rule else {
        return false;
    };
    let triage = matches!(get(rule, "triage"), None | Some(Canon::Str(_)));
    // Python proposes no rule beside one with a flag of another type.
    let flags = ["personal", "evidence"]
        .iter()
        .all(|name| matches!(get(rule, name), None | Some(Canon::Bool(_))));
    triage
        && flags
        && pairs
            .iter()
            .filter(|(key, _)| matches!(key, Canon::Str(k) if k == "when"))
            .all(|(_, when)| match when {
                Canon::Null => true,
                Canon::Map(wanted) => wanted.iter().all(|(key, value)| {
                    let flag = matches!(key, Canon::Str(k) if k == "to_me" || k == "team");
                    match value {
                        Canon::Bool(_) => flag,
                        Canon::List(words) => !flag && !words.is_empty() && words.iter().all(word),
                        other => !flag && word(other),
                    }
                }),
                _ => false,
            })
}

/// The agent's review of an event, as `feed.store_analysis` writes it.
fn reviewed(event: &Canon) -> bool {
    let field = get;
    field(event, "agent_analysis").is_none_or(|review| {
        matches!(field(review, "needs_user"), Some(Canon::Bool(_)))
            && ["summary", "project"]
                .iter()
                .all(|name| matches!(field(review, name), Some(Canon::Str(_))))
    })
}

fn text(v: Option<&Canon>) -> bool {
    matches!(v, Some(Canon::Str(_)))
}

fn row_error(file: &str, row: &Canon) -> Option<(&'static str, &'static str)> {
    match file {
        "work/evidence.jsonl" | "work/feed/events.jsonl" | "work/feed/originals.jsonl"
            if !text(get(row, "id")) =>
        {
            return Some(("id", "id must be text"))
        }
        "work/evidence.jsonl" => {
            if get(row, "title").is_some_and(|v| !text(Some(v))) {
                return Some(("title", "title must be text"));
            }
            if get(row, "at").is_some_and(|v| !matches!(v,Canon::Str(s) if !s.is_empty())) {
                return Some(("at", "at must be a nonempty timestamp"));
            }
            if get(row, "tags").is_some_and(
                |v| !matches!(v,Canon::List(tags) if tags.iter().all(|t|text(Some(t)))),
            ) {
                return Some(("tags", "tags must be a list of text"));
            }
        }
        "work/feed/events.jsonl" => {
            if !reviewed(row) {
                return Some((
                    "agent_analysis",
                    "agent_analysis needs needs_user, summary and project",
                ));
            }
            for key in ["personal", "evidence"] {
                if !matches!(get(row, key), None | Some(Canon::Null | Canon::Bool(_))) {
                    return Some((
                        key,
                        if key == "personal" {
                            "personal must be a boolean"
                        } else {
                            "evidence must be a boolean"
                        },
                    ));
                }
            }
        }
        "work/feed/originals.jsonl" => {}
        _ => {
            if matches!(get(row, "id"), None | Some(Canon::List(_) | Canon::Map(_))) {
                return Some(("id", "missing or invalid result id"));
            }
            if !matches!(get(row, "title"), None | Some(Canon::Null | Canon::Str(_))) {
                return Some(("title", "title must be text"));
            }
        }
    }
    None
}

fn rows(store: &Store, root: &Path, name: &str) -> Option<String> {
    let file = Record::read(store, root, name)?;
    for (i, line) in file
        .raw
        .lines()
        .filter(|s| !s.trim().is_empty())
        .enumerate()
    {
        let error = match json_yaml::json_read(line) {
            Ok(row) => row_error(name, &row),
            Err(_) => Some(("record", "cannot read the JSON record")),
        };
        if let Some((key, wrong)) = error {
            return Some(file.invalid(&[&i.to_string()], i, key, wrong, RESTORE));
        }
    }
    None
}

fn notice_error(item: &Canon) -> Option<&'static str> {
    for key in ["id", "key"] {
        if !text(get(item, key)) {
            return Some(key);
        }
    }
    let reference = |v: &Canon| matches!(v, Canon::Null | Canon::Str(_));
    if get(item, "ref").is_some_and(|v| !reference(v)) {
        return Some("ref");
    }
    match get(item, "refs") {
        Some(Canon::List(ids)) if !ids.iter().all(reference) => Some("refs"),
        Some(v) if !matches!(v, Canon::List(_)) && !reference(v) => Some("refs"),
        _ => None,
    }
}

fn list_error(field: &str, item: &Canon) -> Option<(&'static str, String)> {
    let (key, why) = match field {
        "tasks" if !text(get(item, "id")) => ("id", "id must be text"),
        "tasks"
            if !match get(item, "links") {
                None | Some(Canon::Null) => true,
                Some(Canon::List(links)) => links
                    .iter()
                    .all(|v| matches!(v, Canon::Str(_) | Canon::Map(_))),
                _ => false,
            } =>
        {
            ("links", "links must be a list of links")
        }
        "long_term" if !matches!(item, Canon::Map(_)) => {
            ("long_term", "long_term must be a list of mappings")
        }
        "items" => {
            let key = notice_error(item)?;
            return Some((key, format!("invalid notification {key}")));
        }
        "rules" if !rule_values(item) => {
            let key = ["personal", "evidence"]
                .into_iter()
                .find(|key| !matches!(get(item, key), None | Some(Canon::Bool(_))))
                .unwrap_or_else(|| {
                    if !matches!(get(item, "triage"), None | Some(Canon::Str(_))) {
                        "triage"
                    } else {
                        "when"
                    }
                });
            return Some((key, format!("invalid feed rule {key}")));
        }
        _ => return None,
    };
    Some((key, why.into()))
}

fn list(store: &Store, root: &Path, name: &str, field: &str) -> Option<String> {
    let file = Record::read(store, root, name)?;
    let parsed = if name.ends_with(".yaml") {
        json_yaml::yaml_read(&file.raw).ok()
    } else {
        json_yaml::json_read(&file.raw).ok()
    };
    let Some(data) = parsed else {
        return Some(file.invalid(&[field], 0, field, &format!("cannot read {field}"), RESTORE));
    };
    if field != "items"
        && (data == Canon::Null || (matches!(data, Canon::Map(_)) && get(&data, field).is_none()))
    {
        return None;
    }
    let Some(Canon::List(items)) = get(&data, field) else {
        return Some(file.invalid(
            &[field],
            0,
            field,
            &format!("{field} must be a list"),
            RESTORE,
        ));
    };
    for (i, item) in items.iter().enumerate() {
        if let Some((key, why)) = list_error(field, item) {
            let index = i.to_string();
            let path = [field, &index, key];
            let len = if field == key || get(item, key).is_none() {
                2
            } else {
                3
            };
            return Some(file.invalid(&path[..len], i, key, &why, RESTORE));
        }
    }
    None
}

pub fn mail(store: &Store, root: &Path) -> Option<String> {
    let file = Record::read(store, root, "day/cursors.json")?;
    let saved = json_yaml::json_read(&file.raw).ok()?;
    let entry = get(&saved, "mail")?;
    let key = if get(entry, "last_good").is_some_and(crate::work_views::truthy) {
        "last_good"
    } else if get(entry, "ok").is_none_or(crate::work_views::truthy) {
        "at"
    } else {
        return None;
    };
    let Canon::Str(time) = get(entry, key)? else {
        return None;
    };
    // A fraction of a second is valid. A dotted calendar date is not.
    let parts: Vec<_> = time.split('.').collect();
    (parts.len() == 3
        && parts
            .iter()
            .all(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())))
    .then(|| {
        file.invalid(
            &["mail", key],
            0,
            key,
            &format!("{key} must be an ISO timestamp"),
            RESTORE,
        )
    })
}

pub fn turn(store: &Store, root: &Path, today: &str) -> Option<String> {
    for name in [
        "work/evidence.jsonl",
        "work/feed/events.jsonl",
        "work/feed/originals.jsonl",
        &format!("day/{today}.jsonl"),
    ] {
        if let Some(problem) = rows(store, root, name) {
            return Some(problem);
        }
    }
    for (name, field) in [
        ("work/tasks.yaml", "tasks"),
        ("goals.yaml", "long_term"),
        ("work/feed-rules.yaml", "rules"),
        ("day/notifications.json", "items"),
    ] {
        if let Some(problem) = list(store, root, name, field) {
            return Some(problem);
        }
    }
    if let Some(problem) = sources(store, root).or_else(|| mail(store, root)) {
        return Some(problem);
    }
    let name = format!("day/plan-{today}.json");
    let file = Record::read(store, root, &name)?;
    let plan = json_yaml::json_read(&file.raw).ok();
    for key in ["schedule", "meetings"] {
        if !matches!(
            plan.as_ref().and_then(|v| get(v, key)),
            Some(Canon::List(_))
        ) {
            return Some(file.invalid(&[key], 0, key, &format!("{key} must be a list"), RESTORE));
        }
    }
    None
}

fn valid_authors(value: &Canon) -> bool {
    match value {
        Canon::Null | Canon::Bool(false) | Canon::Str(_) | Canon::List(_) => true,
        Canon::Int(n) => n.to_string() == "0",
        Canon::Float(n) => *n == 0.0,
        Canon::Map(pairs) => pairs.iter().all(|(key, _)| matches!(key, Canon::Str(_))),
        _ => false,
    }
}

/// Only the user's source lists. Plugin configuration has its own loader.
fn sources(store: &Store, root: &Path) -> Option<String> {
    for (name, field) in [
        ("work/sources.yaml", "sources"),
        ("work/connectors.yaml", "connectors"),
    ] {
        let Some(file) = Record::read(store, root, name) else {
            continue;
        };
        let Ok(saved) = json_yaml::yaml_read(&file.raw) else {
            continue;
        };
        let Some(Canon::List(items)) = get(&saved, field) else {
            continue;
        };
        for (i, item) in items.iter().enumerate() {
            let Some(Canon::Str(kind)) = get(item, "kind") else {
                continue;
            };
            if kind == "git" && get(item, "authors").is_some_and(|v| !valid_authors(v)) {
                return Some(file.invalid(
                    &[field, &i.to_string(), "authors"],
                    i,
                    "authors",
                    "authors must be text, a list or a mapping with text keys",
                    RESTORE,
                ));
            }
            if kind == "github" {
                for key in ["api", "user", "token"] {
                    if get(item, key).is_some_and(|v| !text(Some(v))) {
                        return Some(file.invalid(
                            &[field, &i.to_string(), key],
                            i,
                            key,
                            &format!("{key} must be text"),
                            RESTORE,
                        ));
                    }
                }
            }
        }
    }
    None
}
