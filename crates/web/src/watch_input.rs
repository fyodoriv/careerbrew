//! Read-only checks shared by the API, startup and each watcher turn.
use careerbrew_vault::{
    canon::Canon,
    damaged::{line_of, message},
    json_yaml,
    store::Store,
    transfer::Context,
};
use std::path::Path;

fn get<'a>(value: &'a Canon, key: &str) -> Option<&'a Canon> {
    let Canon::Map(pairs) = value else {
        return None;
    };
    careerbrew_reports::review::get(pairs, key)
}

const RESTORE: &str = "restore it from a backup";

pub struct Record<'a> {
    file: &'a str,
    raw: Option<String>,
    sealed: bool,
}

impl<'a> Record<'a> {
    pub fn read(store: &Store, root: &Path, file: &'a str) -> Option<Self> {
        let path = root.join(file);
        if path
            .symlink_metadata()
            .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
        {
            return None;
        }
        let (raw, sealed) = match path.is_file().then(|| store.read_record(&path, false)) {
            Some(Ok(Some((bytes, sealed)))) => (String::from_utf8(bytes).ok(), sealed),
            Some(Err(careerbrew_vault::atomic::StoreError::Vault)) => (None, true),
            _ => (None, false),
        };
        Some(Self { file, raw, sealed })
    }

    pub fn json(&self) -> Option<Canon> {
        json_yaml::json_read(self.raw.as_deref()?).ok()
    }
    pub fn yaml(&self) -> Option<Canon> {
        json_yaml::yaml_read(self.raw.as_deref()?).ok()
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
            self.raw.as_deref().and_then(|raw| {
                line_of(raw, format, path).or_else(|| {
                    if format == "yaml" {
                        json_yaml::yaml_error_line(raw)
                    } else {
                        None
                    }
                })
            })
        };
        let place = line.map_or_else(
            || format!("item {}, key {key}", index + 1),
            |n| format!("line {n}"),
        );
        if self.sealed && self.raw.is_none() {
            return message(
                self.file,
                &place,
                "cannot open the sealed record",
                "restore the matching backup key",
            );
        }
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

fn row_error(file: &str, row: &Canon, manual: bool) -> Option<(&'static str, &'static str)> {
    let unkeyed_event = manual
        && file == "work/feed/events.jsonl"
        && matches!(row, Canon::Map(_))
        && !get(row, "evidence").is_some_and(careerbrew_day::inbox::truthy)
        && get(row, "id").is_none();
    match file {
        "work/evidence.jsonl" | "work/feed/events.jsonl" | "work/feed/originals.jsonl"
            if !unkeyed_event && !text(get(row, "id")) =>
        {
            return Some(("id", "id must be text"))
        }
        "work/evidence.jsonl" => {
            if get(row, "title").is_some_and(|v| !text(Some(v))) {
                return Some(("title", "title must be text"));
            }
            if get(row, "at").is_some_and(|v| !matches!(v, Canon::Str(_))) {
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

fn rows(store: &Store, root: &Path, name: &str, manual: bool) -> Option<String> {
    let file = Record::read(store, root, name)?;
    let Some(raw) = file.raw.as_deref() else {
        return Some(file.invalid(&[], 0, "record", "cannot read the JSON record", RESTORE));
    };
    for (i, line) in raw.lines().filter(|s| !s.trim().is_empty()).enumerate() {
        let error = match json_yaml::json_read(line) {
            Ok(row) => row_error(name, &row, manual),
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
        "tasks" if !matches!(item, Canon::Map(_)) => ("tasks", "each task must be a map"),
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
        file.yaml()
    } else {
        file.json()
    };
    let parsed = parsed.or_else(|| {
        if field != "items" {
            return None;
        }
        let saved = json_yaml::notification_lists(file.raw.as_deref()?)?;
        Some(careerbrew_setup::value::to_canon(&saved))
    });
    let Some(data) = parsed else {
        // The notification step distinguishes broken JSON from valid JSON
        // beyond the native reader’s limits (#2693).
        if field == "items" && file.raw.is_some() {
            return None;
        }
        return Some(file.invalid(&[field], 0, field, &format!("cannot read {field}"), RESTORE));
    };
    if data == Canon::Null || (matches!(data, Canon::Map(_)) && get(&data, field).is_none()) {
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

fn mail(store: &Store, root: &Path) -> Option<String> {
    let file = Record::read(store, root, "day/cursors.json")?;
    let saved = file.json()?;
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

/// A plugin can omit the time or write empty text. Work notes use local time.
pub fn evidence_time(at: &str) -> bool {
    at.is_empty() || careerbrew_vault::clock::parse(&at.replace('Z', "+00:00")).is_ok()
}

/// A saved schedule can supply a suggestion even when the planner cannot
/// build a new plan. Check the local setting before starting collection.
pub fn saved_plan_start(store: &Store, root: &Path, today: &str) -> Option<String> {
    use careerbrew_day::watch::python_hour;
    if !root.join(format!("day/plan-{today}.json")).is_file() {
        return None;
    }
    let file = Record::read(store, root, "settings.yaml")?;
    let settings = file.yaml()?;
    // Python reads the two fields with int(), including Unicode digits.
    let usable = |value: &Canon| {
        let Canon::Str(time) = value else {
            return false;
        };
        python_hour(time).is_some()
    };
    if usable(get(&settings, "work_start")?) || !get(&settings, "work_end").is_none_or(usable) {
        return None;
    }
    Some(file.invalid(
        &["work_start"],
        0,
        "work_start",
        "work_start is not a time",
        "set work_start to a quoted time such as '09:00'",
    ))
}

/// Validate the installed team's file before reading terms or starting a watcher.
pub fn plugin_problem(ctx: &Context) -> Option<String> {
    let store = ctx.store();
    if let Some(problem) = plugin_lock(&store, &ctx.root) {
        return Some(problem);
    }
    if !ctx.root.join("plugins.lock.json").is_file() {
        return None;
    }
    let settings = store
        .read_yaml(&ctx.root.join("settings.yaml"), Canon::Null, false)
        .ok()?;
    let selected = match get(&settings, "selected_team") {
        Some(Canon::Str(team)) => Some(team.as_str()),
        _ => None,
    };
    careerbrew_setup::plugins::team_file_problem(ctx, selected)
}

pub fn turn(ctx: &Context, today: &str) -> Option<String> {
    check_turn(ctx, today, Turn::Start)
}

/// A manual refresh can read feed events saved before IDs were assigned.
pub fn manual_turn(ctx: &Context, today: &str) -> Option<String> {
    check_turn(ctx, today, Turn::Manual)
}

/// The running loop checkpoints damaged plain inputs at their source.
pub fn background_turn(ctx: &Context, today: &str) -> Option<String> {
    use careerbrew_vault::atomic::StoreError;
    for name in [
        "day/calendars.yaml",
        "mail.yaml",
        "work/feed-rules.yaml",
        "work/sources.yaml",
        "work/connectors.yaml",
    ] {
        if matches!(
            ctx.store().read_record(&ctx.root.join(name), false),
            Err(StoreError::Vault | StoreError::NoKey)
        ) {
            return Some(format!("error: {name} cannot be decrypted (fix: unlock or restore the store). Nothing was changed."));
        }
    }
    check_turn(ctx, today, Turn::Background)
}

pub fn invalid_rules(store: &Store, root: &Path) -> bool {
    watch_rules(store, root).is_none()
}

pub const LIVE_SOURCES: &str = "work/live-sources.yaml";

/// Validate the local feed declaration separately from plugin sources so a
/// damaged plugin cannot cause a warning about the user's file.
pub fn live_sources_problem(store: &Store, root: &Path) -> Option<String> {
    use careerbrew_live::live;
    let file = Record::read(store, root, LIVE_SOURCES)?;
    let valid = file.yaml().is_some_and(|mut config| {
        if !matches!(config, Canon::Null | Canon::Map(_)) {
            return false;
        }
        live::keep_non_finite_pulls(&mut config);
        live::read_sources(&careerbrew_setup::value::from_canon(&config), LIVE_SOURCES).is_ok()
    });
    (!valid).then(|| file.invalid(&["sources"], 0, "sources", "invalid live sources", RESTORE))
}

/// Reject malformed lists before the feed reader can treat them as empty.
pub fn watch_rules(store: &Store, root: &Path) -> Option<Vec<serde_json::Value>> {
    if list(store, root, "work/feed-rules.yaml", "rules").is_some() {
        return None;
    }
    careerbrew_feed::feed::rules(root).ok()
}

enum Turn {
    Start,
    Manual,
    Background,
}

fn check_turn(ctx: &Context, today: &str, turn: Turn) -> Option<String> {
    use careerbrew_day::saved_inputs::{self, Reader};
    let background = matches!(turn, Turn::Background);
    let store = &ctx.store();
    let root = ctx.root.as_path();
    if let Some(problem) = plugin_problem(ctx) {
        return Some(problem);
    }
    if let Some(problem) = saved_inputs::tasks(store, root, Reader::Day)
        .or_else(|| saved_inputs::tasks(store, root, Reader::Inbox { show: true }))
        .or_else(|| saved_inputs::goals(store, root))
    {
        return Some(problem);
    }
    for name in [
        &format!("day/{today}.jsonl"),
        "work/evidence.jsonl",
        "work/feed/events.jsonl",
        "work/feed/originals.jsonl",
    ] {
        if let Some(problem) = rows(store, root, name, matches!(turn, Turn::Manual)) {
            return Some(problem);
        }
    }
    for (name, field) in [
        ("work/tasks.yaml", "tasks"),
        ("goals.yaml", "long_term"),
        ("work/feed-rules.yaml", "rules"),
        ("day/notifications.json", "items"),
    ] {
        if background && field == "rules" {
            continue;
        }
        if let Some(problem) = list(store, root, name, field) {
            return Some(problem);
        }
    }
    if !background {
        if let Some((_, problem)) = source_problem(store, root, false) {
            return Some(problem);
        }
    }
    if let Some(problem) = mail(store, root) {
        return Some(problem);
    }
    let name = format!("day/plan-{today}.json");
    let file = Record::read(store, root, &name)?;
    let plan = file.json();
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

/// Check the lock before the watcher reads team hours or redaction terms.
pub fn plugin_lock(store: &Store, root: &Path) -> Option<String> {
    let file = Record::read(store, root, "plugins.lock.json")?;
    let Some(data) = file.json() else {
        return Some(file.invalid(&[], 0, "record", "cannot read the JSON file", RESTORE));
    };
    if let Some(Canon::Map(entries)) = get(&data, "plugins") {
        if entries
            .iter()
            .all(|(_, entry)| matches!(entry, Canon::Map(_)))
        {
            return None;
        }
    }
    Some(file.invalid(
        &["plugins"],
        0,
        "plugins",
        "plugins must map names to objects",
        RESTORE,
    ))
}

/// Only the user's source lists. Plugin configuration has its own loader.
pub fn invalid_sources(store: &Store, root: &Path) -> Option<(&'static str, String)> {
    source_problem(store, root, true)
}

/// Report only the list name. Connector values can contain credentials.
pub fn invalid_outlook(store: &Store, root: &Path) -> Option<&'static str> {
    for (name, key) in [
        ("work/sources.yaml", "sources"),
        ("work/connectors.yaml", "connectors"),
    ] {
        let Some(saved) = Record::read(store, root, name).and_then(|record| record.yaml()) else {
            continue;
        };
        let Some(Canon::List(rows)) = get(&saved, key) else {
            continue;
        };
        if rows.iter().any(|row| matches!(row, Canon::Map(fields) if careerbrew_day::loader::invalid_outlook(fields)))
        {
            return Some(name);
        }
    }
    None
}

fn source_problem(store: &Store, root: &Path, watching: bool) -> Option<(&'static str, String)> {
    for (name, field) in [
        ("work/sources.yaml", "sources"),
        ("work/connectors.yaml", "connectors"),
    ] {
        let Some(file) = Record::read(store, root, name) else {
            continue;
        };
        let Some(saved) = file.yaml() else {
            return Some((
                name,
                file.invalid(&[field], 0, field, &format!("cannot read {field}"), RESTORE),
            ));
        };
        match get(&saved, field) {
            None if matches!(saved, Canon::Null | Canon::Map(_)) => continue,
            Some(Canon::List(rows))
                if !watching || rows.iter().all(|row| matches!(row, Canon::Map(_))) =>
            {
                continue
            }
            // Python iterates an empty mapping as no rows (#2892).
            Some(Canon::Map(pairs)) if pairs.is_empty() => continue,
            _ => {
                return Some((
                    name,
                    file.invalid(
                        &[field],
                        0,
                        field,
                        &format!("{field} must be a list"),
                        RESTORE,
                    ),
                ))
            }
        };
    }
    None
}
