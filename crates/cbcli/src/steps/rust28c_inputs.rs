//! Saved inputs that stop Python in `work focus`, `day pm-grade`, `day send`
//! and the day commands. A command that meets one names the file and writes
//! nothing (#2121, #2073).

use careerbrew_day::loader::DayPlan;
use careerbrew_vault::canon::Canon;
use careerbrew_vault::json_yaml;
use careerbrew_vault::store::Store;
use chrono::{Datelike, NaiveDate};
use std::path::Path;

use crate::steps::rust14::{get, read_yaml};

/// The command that meets the saved files: Python reads other ones in each.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Page {
    Focus,
    FocusAfterHours,
    Grade,
    Send,
}

/// Validate only records read by this page, before calendar or sender I/O.
pub(super) fn damage(
    store: &Store<'_>,
    root: &Path,
    today: &str,
    page: Option<Page>,
) -> Option<String> {
    page_damage(store, root, today, page, false)
}

pub(super) fn watch_damage(store: &Store<'_>, root: &Path, today: &str) -> Option<String> {
    page_damage(store, root, today, Some(Page::Focus), true)
}

/// A bad history would make a completed check look like it never ran.
/// Plugin checks may inherit their interval and new checks have no runs.
pub(super) fn check_damage(store: &Store<'_>, root: &Path, day: &str) -> Option<String> {
    use careerbrew_projects::checks::{next_day, FILE};
    let path = root.join(FILE);
    if !path.exists() {
        return None;
    }
    let today = day.parse::<NaiveDate>().ok()?;
    // Match checks::stored. Empty and comment-only documents use the default.
    let empty = Canon::Map(vec![(Canon::Str("checks".into()), Canon::List(Vec::new()))]);
    let file = store.read_yaml(&path, empty, false).ok();
    let Some(Canon::List(rows)) = file.as_ref().and_then(|doc| get(doc, "checks")) else {
        return Some(input_problem(store, root, FILE, &["checks"], 1, "checks"));
    };
    for (i, row) in rows.iter().enumerate() {
        let bad = |key: &str| {
            Some(input_problem(
                store,
                root,
                FILE,
                &["checks", &i.to_string(), key],
                i + 1,
                key,
            ))
        };
        if !matches!(get(row, "name"), Some(Canon::Str(name)) if !name.trim().is_empty()) {
            return bad("name");
        }
        if let Some(runs) = get(row, "runs") {
            let Canon::List(history) = runs else {
                return bad("runs");
            };
            if history.iter().any(|run| !matches!(get(run, "at"), Some(Canon::Str(at) | Canon::Date(at)) if at.parse::<NaiveDate>().is_ok())) {
                return bad("runs");
            }
        }
        if let Some(every) = get(row, "every") {
            if !matches!(every, Canon::Str(interval) if next_day(today, interval).is_some()) {
                return bad("every");
            }
        }
    }
    None
}

/// Legacy task lists have no time blocks. A timed block needs its reason
/// when building a log. Replanning compares the carry flag as a boolean.
pub(super) fn saved_block_damage(
    store: &Store<'_>,
    root: &Path,
    day: &str,
    planning: bool,
) -> Option<String> {
    if planning {
        return plan_damage(store, root, day, PlanUse::Replace);
    }
    let record = format!("day/plan-{day}.json");
    let plan = store
        .read_json(&root.join(record), Canon::Null, false)
        .ok()?;
    let Canon::List(rows) = get(&plan, "schedule")? else {
        return None;
    };
    let index = rows
        .iter()
        .position(|row| get(row, "start").is_some() && get(row, "reason").is_none())?;
    Some(missing_reason(store, root, day, index))
}

pub(in crate::steps) fn start_damage(store: &Store<'_>, root: &Path, day: &str) -> Option<String> {
    let log = format!("day/log-{day}.md");
    if store.read_text(&root.join(&log), None, false).is_err() {
        return Some(input_problem(store, root, &log, &[], 1, "log"));
    }
    careerbrew_day::saved_inputs::goals(store, root)
        .or_else(|| watch_damage(store, root, day))
        .or_else(|| saved_block_damage(store, root, day, false))
}

fn page_damage(
    store: &Store<'_>,
    root: &Path,
    today: &str,
    page: Option<Page>,
    watching: bool,
) -> Option<String> {
    let problem = |rel: &str, path: &[&str], item: usize, key: &str| {
        input_problem(store, root, rel, path, item, key)
    };
    for (rel, key) in [
        ("goals.yaml", "long_term"),
        ("work/projects.yaml", "projects"),
        ("work/tasks.yaml", "tasks"),
        ("day/calendars.yaml", "calendars"),
    ] {
        // A watcher records a calendar failure per source. The planner then
        // skips its writes, while the other sources still run.
        if (watching && key == "calendars")
            || (page.is_none() && matches!(key, "tasks" | "calendars"))
        {
            continue;
        }
        let path = root.join(rel);
        if !path.exists() {
            continue;
        }
        let Ok(file) = store.read_yaml(&path, Canon::Null, false) else {
            return Some(problem(rel, &[key], 1, key));
        };
        // Python reads an empty file as a file with no entries.
        if falsy(&file) {
            continue;
        }
        if !matches!(file, Canon::Map(_)) {
            return Some(problem(rel, &[key], 1, key));
        }
        if key == "long_term" {
            if !when_present(&file, key, |v| items_are(v, |r| matches!(r, Canon::Map(_)))) {
                return Some(problem(rel, &[key], 1, key));
            }
            if page.is_some() && !goals_queue_reads(&file) {
                return Some(problem(rel, &["queue"], 1, "queue"));
            }
            continue;
        }
        let Some(value) = get(&file, key) else {
            continue;
        };
        if key == "projects" {
            let Canon::Map(rows) = value else {
                return Some(problem(rel, &[key], 1, key));
            };
            for (i, (name, row)) in rows.iter().enumerate() {
                let Canon::Str(name) = name else {
                    return Some(problem(rel, &[key], i + 1, key));
                };
                if get(row, "archived_at").is_none_or(falsy)
                    && !get(row, "sources").is_some_and(|sources| items_are(sources, |_| true))
                {
                    return Some(problem(rel, &[key, name, "sources"], i + 1, "sources"));
                }
                if matches!(page, Some(Page::Send | Page::Grade))
                    && get(row, "promise").is_some_and(|v| !falsy(v) && !matches!(v, Canon::Map(_)))
                {
                    return Some(problem(rel, &[key, name, "promise"], i + 1, "promise"));
                }
            }
            continue;
        }
        let Canon::List(rows) = value else {
            return Some(problem(rel, &[key], 1, key));
        };
        for (i, row) in rows.iter().enumerate() {
            let bad = |field: &str| Some(problem(rel, &[key, &i.to_string(), field], i + 1, field));
            if !matches!(row, Canon::Map(_)) {
                return Some(problem(rel, &[key, &i.to_string()], i + 1, key));
            }
            if key == "calendars" {
                if get(row, "me").is_some_and(is_number) {
                    return bad("me");
                }
                continue;
            }
            // Focus and both PM commands read links on closed tasks too.
            if !links_are_text(row) {
                return bad("links");
            }
            if !get(row, "id").is_some_and(is_text) {
                return bad("id");
            }
            for field in ["impact", "urgency"] {
                let Some(value) = get(row, field) else {
                    continue;
                };
                let invalid = match value {
                    // work task writes unrestricted integer scores. Planner
                    // limits on finite numbers are not evidence of damage.
                    Canon::Float(n) => !n.is_finite(),
                    Canon::List(_) | Canon::Map(_) if field == "impact" => {
                        !careerbrew_day::planner::printable_impact(value)
                    }
                    _ => false,
                };
                if invalid {
                    return bad(field);
                }
            }
        }
    }
    let rel = "work/evidence.jsonl";
    if root.join(rel).exists() {
        let Ok(Some(body)) = store.read_text(&root.join(rel), None, false) else {
            return Some(problem(rel, &[], 1, "evidence"));
        };
        let ladder = std::cell::OnceCell::new();
        for (i, text) in body.lines().filter(|l| !l.trim().is_empty()).enumerate() {
            let index = i.to_string();
            let Ok(row @ Canon::Map(_)) = json_yaml::json_read(text) else {
                return Some(problem(rel, &[&index], i + 1, "evidence"));
            };
            for key in ["title", "tags", "at"] {
                let Some(value) = get(&row, key) else {
                    continue;
                };
                let ok = match key {
                    "title" => is_text(value),
                    "tags" if page.is_some() => hashable_tags(value),
                    "tags" => matches!(value,Canon::List(tags) if tags.iter().all(is_text)),
                    // Local times are valid here. Each step handles promotion errors.
                    "at" if watching => {
                        matches!(value, Canon::Str(at) if careerbrew_web::watch_input::evidence_time(at))
                    }
                    _ if page.is_some() => evidence_time_reads(&row, || {
                        ladder.get_or_init(|| ladder_competencies(root))
                    }),
                    _ => {
                        // A plugin may write an empty time. All readers treat it as absent.
                        matches!(value,Canon::Str(text) if text.is_empty() || careerbrew_vault::clock::aware_at(text).is_some())
                    }
                };
                if !ok {
                    return Some(problem(rel, &[&index, key], i + 1, key));
                }
            }
        }
    }
    if page == Some(Page::FocusAfterHours) {
        return None;
    }
    if matches!(page, Some(Page::Grade | Page::Send)) {
        if let Some(message) = check_damage(store, root, today)
            .or_else(|| saved_block_damage(store, root, today, false))
            .or_else(|| signal_damage(store, root))
        {
            return Some(message);
        }
        // PM promises read session listings, including their claims and
        // open questions. Focus does not read this store.
        let sessions = "work/sessions.json";
        if root.join(sessions).exists() {
            let Ok(data @ Canon::Map(_)) =
                store.read_json(&root.join(sessions), Canon::Null, false)
            else {
                return Some(problem(sessions, &["sessions"], 1, "sessions"));
            };
            for (group, fields) in [
                (
                    "sessions",
                    &["id", "project", "day", "started", "ended"][..],
                ),
                ("claims", &["resource", "session", "until"][..]),
            ] {
                let Some(rows) = get(&data, group) else {
                    continue;
                };
                let Canon::List(rows) = rows else {
                    return Some(problem(sessions, &[group], 1, group));
                };
                for (i, row) in rows.iter().enumerate() {
                    for &field in fields {
                        let ok = match get(row, field) {
                            Some(Canon::Str(text)) => match field {
                                "day" => careerbrew_workexec::parse_date(text).is_some(),
                                "ended" if text.is_empty() => true,
                                "started" | "ended" | "until" => {
                                    careerbrew_workexec::parse_iso(text).is_some()
                                }
                                _ => !text.is_empty(),
                            },
                            _ => false,
                        };
                        if !ok {
                            return Some(problem(
                                sessions,
                                &[group, &i.to_string(), field],
                                i + 1,
                                field,
                            ));
                        }
                    }
                }
                if group == "sessions" {
                    let entries: Vec<_> = rows
                        .iter()
                        .map(careerbrew_setup::value::from_canon)
                        .collect();
                    if let Some((i, field)) =
                        careerbrew_sessions::sessions::identity_problem(&entries)
                    {
                        return Some(problem(
                            sessions,
                            &[group, &i.to_string(), field],
                            i + 1,
                            field,
                        ));
                    }
                }
            }
        }
        let log = format!("day/log-{today}.md");
        if store.read_text(&root.join(&log), None, false).is_err() {
            return Some(problem(&log, &[], 1, "log"));
        }
        let today = today.parse::<NaiveDate>().ok()?;
        for offset in (0..=careerbrew_workday::questions::CARRY_DAYS).rev() {
            let day = today.checked_sub_signed(chrono::Duration::days(offset))?;
            let record = format!("day/work-{day}.json");
            let path = root.join(&record);
            if !path.exists() {
                continue;
            }
            let Ok(plan) = store.read_json(&path, Canon::Null, false) else {
                // Python can skip closed questions whose text Rust cannot
                // represent (for example an escaped lone surrogate).
                if offset != 0
                    && store
                        .read_text(&path, None, false)
                        .ok()
                        .flatten()
                        .is_some_and(|text| json_yaml::is_python_json(&text))
                {
                    continue;
                }
                return Some(problem(&record, &["work"], 1, "work"));
            };
            // Python skips empty IDs, then indexes the questions by ID.
            if let Some(Canon::List(questions)) = get(&plan, "questions") {
                for (i, q) in questions.iter().enumerate() {
                    if get(q, "id").is_some_and(|id| {
                        !falsy(id) && matches!(id, Canon::List(_) | Canon::Map(_))
                    }) {
                        return Some(problem(
                            &record,
                            &["questions", &i.to_string(), "id"],
                            i + 1,
                            "id",
                        ));
                    }
                }
            }
            if offset != 0 {
                continue;
            }
            if !matches!(plan, Canon::Map(_)) {
                return Some(problem(&record, &["work"], 1, "work"));
            }
            if let Some(rows) = get(&plan, "rows") {
                let Canon::List(rows) = rows else {
                    return Some(problem(&record, &["rows"], 1, "rows"));
                };
                for (index, row) in rows.iter().enumerate() {
                    if !matches!(get(row,"step"), Some(Canon::Str(name)) if !name.is_empty()) {
                        return Some(problem(
                            &record,
                            &["rows", &index.to_string(), "step"],
                            index + 1,
                            "step",
                        ));
                    }
                }
            }
        }
        return None;
    }
    let usage = if page.is_some() {
        PlanUse::Focus
    } else {
        PlanUse::Replan
    };
    plan_damage(store, root, today, usage)
}

/// Ranking open questions reads the reset map even with no decisions.
pub(super) fn signal_damage(store: &Store<'_>, root: &Path) -> Option<String> {
    let rel = "day/signal-resets.json";
    (!mapping(store, root, rel, |_| true))
        .then(|| input_problem(store, root, rel, &["resets"], 1, "resets"))
}

fn input_problem(
    store: &Store<'_>,
    root: &Path,
    rel: &str,
    path: &[&str],
    item: usize,
    key: &str,
) -> String {
    use careerbrew_vault::damaged::{line_of, message};

    let format = rel.rsplit('.').next().unwrap_or("");
    let line = store
        .read_record(&root.join(rel), false)
        .ok()
        .flatten()
        .and_then(|(bytes, sealed)| {
            if sealed {
                None
            } else {
                line_of(std::str::from_utf8(&bytes).ok()?, format, path)
            }
        });
    let place = line.map_or_else(
        || format!("item {item}, key {key}"),
        |n| format!("line {n}"),
    );
    message(
        rel,
        &place,
        &format!("invalid {key}"),
        "restore it from a backup",
    )
}

pub(super) fn missing_reason(store: &Store<'_>, root: &Path, today: &str, index: usize) -> String {
    input_problem(
        store,
        root,
        &format!("day/plan-{today}.json"),
        &["schedule", &index.to_string(), "reason"],
        index + 1,
        "reason",
    )
}

#[derive(Clone, Copy, PartialEq)]
enum PlanUse {
    Focus,
    Replan,
    Replace,
}

fn plan_damage(store: &Store<'_>, root: &Path, today: &str, usage: PlanUse) -> Option<String> {
    let focus = usage == PlanUse::Focus;
    let problem = |rel: &str, path: &[&str], item: usize, key: &str| {
        input_problem(store, root, rel, path, item, key)
    };
    let record = format!("day/plan-{today}.json");
    let key = "schedule";
    if root.join(&record).exists() {
        let plan = match store.read_json(&root.join(&record), Canon::Null, false) {
            Ok(plan) if focus && !careerbrew_day::inbox::truthy(&plan) => return None,
            // A replacement can start from a blank file or an empty plan.
            Ok(Canon::Null) if usage == PlanUse::Replace => return None,
            Ok(Canon::List(rows)) if usage == PlanUse::Replace && rows.is_empty() => return None,
            Err(careerbrew_vault::atomic::StoreError::Codec(_))
                if usage == PlanUse::Replace
                    && store
                        .read_text(&root.join(&record), None, false)
                        .is_ok_and(|text| text.is_some_and(|s| s.trim().is_empty())) =>
            {
                return None
            }
            Ok(plan @ Canon::Map(_)) => plan,
            _ => return Some(problem(&record, &[key], 1, key)),
        };
        if let Some(rows) = get(&plan, key) {
            if usage == PlanUse::Replace && matches!(rows, Canon::Null) {
                return None;
            }
            if focus && items_are(rows, |_| false) {
                return None;
            }
            let Canon::List(rows) = rows else {
                return Some(problem(&record, &[key], 1, key));
            };
            for (i, row) in rows.iter().enumerate() {
                let field = if !matches!(row, Canon::Map(_)) {
                    key
                } else if focus
                    && matches!(
                        get(row, "task"),
                        None | Some(Canon::Map(_) | Canon::List(_))
                    )
                {
                    "task"
                } else if !focus
                    && get(row, "carry_over").is_some_and(|v| !matches!(v, Canon::Bool(_)))
                {
                    "carry_over"
                } else if (!focus && !when_present(row, "title", is_text))
                    || (matches!(get(row,"task"),Some(Canon::Str(id)) if id.starts_with("gate:")||id.starts_with("goal:"))
                        && get(row, "title").is_none())
                {
                    "title"
                } else {
                    continue;
                };
                return Some(problem(
                    &record,
                    &[key, &i.to_string(), field],
                    i + 1,
                    field,
                ));
            }
        }
    }
    None
}

/// A saved record that these commands do not serve.
pub(super) enum Unread {
    /// Python stops on it: the path under the data folder and Python's code.
    Stop(String, i32),
    /// Python may or may not read it: it runs the command.
    Python,
}

/// The first saved record that `work focus`, `day pm-grade` or `day send` do
/// not serve. A named stop is only for a record that Python stops on each time.
/// A file that cannot be read or parsed stays with the code that reads it,
/// which has its own answer.
pub(super) fn stops_on(store: &Store<'_>, root: &Path, today: &str, page: Page) -> Option<Unread> {
    let stop = |rel: &str| Some(Unread::Stop(rel.to_owned(), 1));
    // Python opens these as files and stops on a folder in their place.
    let record = match page {
        Page::FocusAfterHours => None,
        Page::Focus => Some(format!("day/plan-{today}.json")),
        Page::Grade | Page::Send => Some(format!("day/work-{today}.json")),
    };
    for rel in ["work/tasks.yaml", "metrics.jsonl"]
        .into_iter()
        .chain(record.as_deref())
    {
        if root.join(rel).is_dir() {
            // Focus reads today's plan only at some times of the day.
            if page == Page::Focus && Some(rel) == record.as_deref() {
                return Some(Unread::Python);
            }
            return stop(rel);
        }
    }
    // Focus reads the projects first, so their code wins.
    if let Some(code) =
        read_yaml(root, "work/projects.yaml").and_then(|file| projects_stop(&file, page))
    {
        return Some(Unread::Stop("work/projects.yaml".into(), code));
    }
    // Python reads the notes and `long_term` only to rate a ladder it has.
    let rated = ladder_known(root);
    let goal = |goal: &Canon| matches!(goal, Canon::Map(_));
    if rated
        && read_yaml(root, "goals.yaml")
            .is_some_and(|goals| !when_present(&goals, "long_term", |value| items_are(value, goal)))
    {
        return stop("goals.yaml");
    }
    if let Some(file) = read_yaml(root, "day/calendars.yaml") {
        if owner_stops(&file) {
            return stop("day/calendars.yaml");
        }
        // Python fetches a calendar address before it reads the owner.
        if remote_owner(&file) {
            return Some(Unread::Python);
        }
    }
    if let Some(file) = read_yaml(root, "work/tasks.yaml") {
        if let Some(Canon::List(tasks)) = get(&file, "tasks") {
            if !tasks.iter().all(links_are_text) {
                return stop("work/tasks.yaml");
            }
        }
    }
    let notes = "work/evidence.jsonl";
    if rated && store.read_jsonl(&root.join(notes), false).is_ok() && !evidence_reads(store, root) {
        return stop(notes);
    }
    if page == Page::FocusAfterHours {
        return None;
    }
    if page == Page::Focus {
        let rel = format!("day/plan-{today}.json");
        return store
            .read_json(&root.join(rel), Canon::Null, false)
            .is_ok_and(|plan| !plan_reads(&plan))
            .then_some(Unread::Python);
    }
    // The update takes `.get` on every row of the edit history (#2217).
    let edits = careerbrew_day::pm_learn::HISTORY;
    let rows = store.read_jsonl(&root.join(edits), false);
    if rows.is_ok_and(|rows| !rows.iter().all(goal)) {
        return stop(edits);
    }
    None
}

/// An open project has sources Python can walk: a list, or an empty text or
/// mapping. The update also takes `.get` on a promise.
fn projects_stop(file: &Canon, page: Page) -> Option<i32> {
    let Some(Canon::Map(projects)) = get(file, "projects") else {
        return None;
    };
    projects.iter().find_map(|(_, project)| {
        if !matches!(project, Canon::Map(_)) {
            return Some(1);
        }
        if matches!(page, Page::Grade | Page::Send)
            && get(project, "promise")
                .is_some_and(|promise| !falsy(promise) && !matches!(promise, Canon::Map(_)))
        {
            return Some(1);
        }
        if get(project, "archived_at").is_some_and(|at| !falsy(at)) {
            return None;
        }
        match get(project, "sources") {
            // Python takes `sources` by its key.
            None => Some(2),
            Some(Canon::List(_)) => None,
            Some(other) => (!items_are(other, |_| false)).then_some(1),
        }
    })
}

/// The focus page can read today's saved plan: no steps, or a title on each
/// study and gate step.
fn plan_reads(plan: &Canon) -> bool {
    get(plan, "schedule").is_none_or(|schedule| {
        items_are(schedule, |step| {
            !matches!(get(step, "task"), Some(Canon::Str(task))
                if task.starts_with("goal:") || task.starts_with("gate:"))
                || get(step, "title").is_some()
        })
    })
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

/// Python cannot subtract such a time from the clock. Text that is no time
/// at all counts as now.
fn without_offset(text: &str) -> bool {
    let text = text.replace('Z', "+00:00");
    matches!(careerbrew_career::when::parse(&text), Ok((_, None)))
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
    !open || links_are_text(task)
}

fn links_are_text(task: &Canon) -> bool {
    get(task, "links").is_none_or(|links| match links {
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
    workdays: Option<[bool; 7]>,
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
    // Python's `day end` of an ended day reads less.
    let ended = command == DayCommand::End && day_ended(store, root, day);
    // It sorts every open task by its score and its id. After work hours it
    // builds no plan.
    let unplanned = ended || command == DayCommand::NextAfterHours;
    let tasks = |file: &Canon| {
        when_present(file, "tasks", |tasks| {
            items_are(tasks, |task| {
                matches!(task, Canon::Map(_))
                    && links_read(task)
                    && (unplanned || !is_open(task) || get(task, "id").is_some())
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
    if !mapping(store, root, "goals.yaml", goals)
        || !unplanned && goal_stops(store, root, day, command, workdays)
    {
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
        let listed = rel == "day/inbox.json" && !ended;
        let reads = |file: &Canon| {
            when_present(file, list, |items| {
                items_are(items, |item| {
                    get(item, key).is_some() && (!listed || inbox_item_reads(item))
                })
            })
        };
        if !mapping(store, root, &rel, reads) {
            return Some(rel);
        }
    }
    let calendars = "day/calendars.yaml";
    // Python's `day end` of an ended day reads no calendar.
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
    if command == DayCommand::End {
        // A work record that is no mapping reads as empty; its `end` must be one.
        let record = |file: Canon| {
            !matches!(file, Canon::Map(_))
                || get(&file, "end").is_none_or(|end| falsy(end) || matches!(end, Canon::Map(_)))
        };
        let work = format!("day/work-{day}.json");
        if saved(store, root, &work).is_some_and(|read| !read.is_some_and(record)) {
            return Some(work);
        }
        let loops = |file: Canon| {
            matches!(file, Canon::Map(_))
                && when_present(&file, "loops", |rows| matches!(rows, Canon::List(_)))
        };
        let rel = "day/loops.json";
        if !ended && saved(store, root, rel).is_some_and(|read| !read.is_some_and(loops)) {
            return Some(rel.into());
        }
    }
    None
}

fn is_open(task: &Canon) -> bool {
    get(task, "status").is_none_or(|status| matches!(status, Canon::Str(text) if text == "open"))
}

/// The day log reads the type of each open item, and a question's text.
fn inbox_item_reads(item: &Canon) -> bool {
    if !matches!(get(item, "status"), Some(Canon::Str(status)) if status == "open") {
        return true;
    }
    match get(item, "type") {
        None => false,
        Some(Canon::Str(kind)) if kind == "question" => get(item, "text").is_some(),
        Some(_) => true,
    }
}

/// `int()` fails on this value for certain.
fn no_number(value: &Canon) -> bool {
    match value {
        Canon::Float(number) => !number.is_finite(),
        Canon::List(_) | Canon::Map(_) => !falsy(value),
        Canon::Str(text) if !text.is_empty() && text.is_ascii() => {
            let text = text.trim();
            let digits = text.strip_prefix(['+', '-']).unwrap_or(text);
            !digits
                .split('_')
                .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
        }
        _ => false,
    }
}

/// The days whose study blocks Python builds. `day log` and `day end` plan
/// today, when it is a workday, and the next workday. The others build today.
fn planned_days(day: &str, command: DayCommand, workdays: Option<[bool; 7]>) -> Vec<NaiveDate> {
    let Ok(today) = day.parse::<NaiveDate>() else {
        return Vec::new();
    };
    if !matches!(command, DayCommand::Log | DayCommand::End) {
        return vec![today];
    }
    let Some(days) = workdays else {
        return Vec::new();
    };
    let workday = |date: &NaiveDate| days[date.weekday().num_days_from_monday() as usize];
    let next = today.iter_days().skip(1).take(7).find(workday);
    [Some(today).filter(workday), next]
        .into_iter()
        .flatten()
        .collect()
}

/// The goal queue stops Python's study blocks: a date it cannot compare, or
/// the goal of a planned day with no kind, no number of minutes, no date, or
/// no title on its day.
fn goal_stops(
    store: &Store<'_>,
    root: &Path,
    day: &str,
    command: DayCommand,
    workdays: Option<[bool; 7]>,
) -> bool {
    let planned = planned_days(day, command, workdays);
    let Some(file) = saved(store, root, "goals.yaml").flatten() else {
        return false;
    };
    let queue: Vec<&Canon> = match get(&file, "queue") {
        None | Some(Canon::Null) => get(&file, "upcoming")
            .filter(|goal| !falsy(goal))
            .into_iter()
            .collect(),
        Some(Canon::List(rows)) => rows.iter().collect(),
        Some(_) => Vec::new(),
    };
    // `_current` compares every date with a planned day's text.
    if !planned.is_empty()
        && queue.iter().any(|goal| {
            get(goal, "date").is_some_and(|date| !falsy(date) && !matches!(date, Canon::Str(_)))
        })
    {
        return true;
    }
    let Ok(role) = careerbrew_setup::machine::role() else {
        return false;
    };
    let rows: Vec<_> = queue
        .iter()
        .map(|goal| careerbrew_setup::value::from_canon(goal))
        .collect();
    planned
        .into_iter()
        .any(|date| picked_goal_stops(&queue, &rows, date, role == "corporate"))
}

/// The goal `study_goal` picks for `today` stops its study blocks.
fn picked_goal_stops(
    queue: &[&Canon],
    rows: &[serde_json::Value],
    today: NaiveDate,
    corporate: bool,
) -> bool {
    let kind = |goal: &serde_json::Value| goal["kind"].as_str().unwrap_or_default().to_owned();
    let mut picked = careerbrew_teacher::goals::current(rows, today);
    if corporate
        && picked
            .as_ref()
            .is_none_or(|goal| ["promotion", "custom"].contains(&kind(goal).as_str()))
    {
        picked = rows
            .iter()
            .find(|goal| kind(goal) == "grow")
            .cloned()
            .or(picked);
    }
    let Some(at) = picked.and_then(|goal| rows.iter().position(|row| *row == goal)) else {
        return false;
    };
    let goal = queue[at];
    if falsy(goal) {
        return false;
    }
    if get(goal, "kind").is_none() {
        return true;
    }
    if corporate && ["interview", "job-search"].contains(&kind(&rows[at]).as_str()) {
        return false;
    }
    let minutes = get(goal, "minutes_per_day").is_some_and(no_number);
    let date = match get(goal, "date") {
        Some(Canon::Str(date)) if !date.is_empty() => {
            // Every ISO form starts with the four digits of the year.
            !date.bytes().take(4).all(|b| b.is_ascii_digit())
                || *date == today.to_string() && get(goal, "title").is_none()
        }
        _ => false,
    };
    minutes || date
}

/// The day's work record holds its end.
pub(super) fn day_ended(store: &Store<'_>, root: &Path, day: &str) -> bool {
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
    let readable = |path: String| {
        let path = match (path.strip_prefix("~/"), std::env::var("HOME")) {
            (Some(rest), Ok(home)) => Path::new(&home).join(rest),
            _ => path.into(),
        };
        std::fs::read_to_string(path).is_ok_and(|text| {
            use careerbrew_sources::calendar::{is_calendar, universal_newlines};
            is_calendar(&universal_newlines(&text))
        })
    };
    matches!(get(file, "calendars"), Some(Canon::List(rows)) if rows.iter().any(|row| {
        text(row, "kind").as_deref() == Some("ics")
            && get(row, "me").is_some_and(is_number)
            && text(row, "path").is_some_and(readable)
    }))
}

/// An `me` that Python cannot walk.
fn is_number(me: &Canon) -> bool {
    match me {
        Canon::Int(_) | Canon::Bool(true) => !falsy(me),
        Canon::Float(number) => *number != 0.0,
        _ => false,
    }
}

/// A calendar with an address and such an `me`.
fn remote_owner(file: &Canon) -> bool {
    matches!(get(file, "calendars"), Some(Canon::List(rows)) if rows.iter().any(|row| {
        get(row, "url").is_some_and(|url| !falsy(url)) && get(row, "me").is_some_and(is_number)
    }))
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
    workdays: Option<[bool; 7]>,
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
        "goals.yaml" => {
            !goal_stops(store, root, day, command, workdays)
                && saved(store, root, rel)
                    .flatten()
                    .is_some_and(|goals| goals_queue_reads(&goals))
        }
        _ => false,
    };
    rated_only && !ladder_known(root)
}

/// The day has a meeting, or a calendar that only Python reads.
fn meets_on(store: &Store<'_>, root: &Path, day: &str) -> bool {
    let Ok(date) = day.parse::<NaiveDate>() else {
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
        evidence_time_reads(row, || &ladder)
    })
}

pub(in crate::steps) fn watch_promo_fails(store: &Store<'_>, root: &Path) -> bool {
    store
        .read_jsonl(&root.join("work/evidence.jsonl"), false)
        .is_ok_and(|rows| promo_time_error(&rows, root))
}

/// A matching local time fails only when the ladder and level are valid.
pub(in crate::steps) fn promo_time_error(rows: &[Canon], root: &Path) -> bool {
    let ladder = std::cell::OnceCell::new();
    rows.iter().any(|row| {
        matches!(get(row, "at"), Some(Canon::Str(_)))
            && !evidence_time_reads(row, || ladder.get_or_init(|| ladder_competencies(root)))
    }) && ladder_known(root)
}

// promo.assess only subtracts a time for matching notes. An unparseable
// string falls back to now, but a parsed naive time cannot be subtracted.
fn evidence_time_reads<'a>(row: &Canon, ladder: impl FnOnce() -> &'a [serde_json::Value]) -> bool {
    match get(row, "at") {
        None => return true,
        Some(Canon::Str(text)) if !without_offset(text) => return true,
        _ => {}
    }
    let item = careerbrew_setup::value::from_canon(row);
    !ladder()
        .iter()
        .any(|comp| careerbrew_career::promo::matches(&item, comp))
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
