//! `careerbrew start` in a home in daily use (#1835): planned tasks, goals
//! or results. The refresh is the watcher's work turn
//! (`rust29f_refresh::plan_work`), the log is `daylog.save()`, and the run
//! page is `runs.start` over that log and the open inbox items.
//!
//! None before the first write on every home the work turn or the day log
//! refuses.

use super::watch_loop::daily_record;
use super::{
    begin, crash, opening_steps, publish, refresh, served_extra, stamp, stdout_line,
    watch_loop::read_as_python, web_step, Ctx, Item, Outcome, Ready, Run,
};
use crate::args::Parsed;
use careerbrew_day::inbox;
use careerbrew_vault::canon::Canon;
use serde_json::Value;

/// `runs.MAX_NEXT`.
const MAX_NEXT: usize = 12;

/// What the page takes from the saved log.
struct Day {
    done: usize,
    planned: usize,
    tomorrow: String,
    blockers: usize,
    risks: usize,
    overdue: Vec<(String, String, String)>,
}

impl Day {
    fn read(day: &Value) -> Option<Day> {
        let text = |row: &Value, key: &str| row[key].as_str().map(str::to_owned);
        Some(Day {
            done: day["done"]
                .as_object()?
                .values()
                .filter_map(Value::as_array)
                .map(Vec::len)
                .sum(),
            planned: day["planned"].as_array()?.len(),
            tomorrow: text(day, "tomorrow")?,
            blockers: day["blockers"].as_array()?.len(),
            risks: day["risks"].as_array().map_or(0, Vec::len),
            overdue: day["details"]["blockers"]
                .as_array()
                .map_or(&[][..], Vec::as_slice)
                .iter()
                .map(|row| {
                    let title = text(row, "title").unwrap_or_default();
                    Some((text(row, "task")?, text(row, "due")?, title))
                })
                .collect::<Option<_>>()?,
        })
    }
}

fn calendar_problem(
    store: &careerbrew_vault::store::Store,
    root: &std::path::Path,
    class: &str,
) -> Outcome {
    use careerbrew_vault::{damaged, json_yaml, pyyaml_read};
    const FILE: &str = "day/calendars.yaml";
    let text = store
        .read_text(&root.join(FILE), None, false)
        .ok()
        .flatten()
        .unwrap_or_default();
    let mut line = damaged::line_of(&text, "yaml", &["calendars"]).unwrap_or(1);
    let wrong = match class {
        "TypeError" => "calendars must be a list",
        "AttributeError" => match pyyaml_read::read(&text) {
            Ok(saved @ Canon::Map(_)) => {
                if let Some(Canon::List(rows)) = crate::steps::rust14::get(&saved, "calendars") {
                    if let Some(index) = rows.iter().position(|row| !matches!(row, Canon::Map(_))) {
                        line = damaged::line_of(&text, "yaml", &["calendars", &index.to_string()])
                            .unwrap_or(line);
                    }
                    "each entry in calendars must be a mapping"
                } else {
                    "calendars must be a list"
                }
            }
            _ => "expected a mapping for calendars",
        },
        "UnicodeDecodeError" => "invalid text in the calendars record",
        _ if !text.is_empty() => {
            line = json_yaml::yaml_error_line(&text)
                .unwrap_or(line)
                .clamp(1, text.lines().count().max(1));
            "invalid YAML in the calendars record"
        }
        _ => "cannot read the calendars record",
    };
    crate::steps::rust28c::damaged_stop(damaged::message(
        FILE,
        &format!("line {line}"),
        wrong,
        "restore the file from a backup",
    ))
}

pub(super) fn start(
    args: &Parsed,
    ctx: &Ctx,
    vault: &careerbrew_vault::transfer::Context,
    ready: &mut Ready,
    examples: &[(String, String)],
    no_refresh: bool,
) -> Option<Outcome> {
    let home = ready.root.clone();
    let root = home.as_path();
    let store = vault.store();
    // Startup needs a calendar to build the day log. Stop before opening a run or polling sources.
    if let Some(class) = ready.calendar_error {
        return Some(calendar_problem(&store, root, class));
    }
    // The watcher can collect without a log. Start needs a next workday
    // for its log, so hand over before opening the run or polling sources.
    let cfg = careerbrew_day::loader::web_log_settings(&store, root)?;
    if !cfg.inputs.days.contains(&true) {
        return None;
    }
    // As the watcher's work turn: its own files and today's results.
    let extra = |rel: &str| {
        (!no_refresh && refresh::WORK_RECORDS.contains(&rel))
            || rel == "work/feed/originals.jsonl"
            || crate::steps::rust28c::output_terms_file(rel)
            || served_extra(root, examples, rel)
            || results_file(rel)
            || daily_record(root, rel)
    };
    // Python also counts the promises a project of that kind holds.
    stale(ctx, &store)?;
    let terms = super::super::open_terms(ctx).ok()?;
    let cycle = if no_refresh {
        None
    } else {
        // As the watcher's turn: a saved record Python reads another way
        // hands over before any write.
        // Unlike a turn, start needs a day log to build its own page.
        if read_as_python(ctx, &store)? {
            return None;
        }
        // The start page reads the notices too.
        (!crate::steps::rust13::watch::broken_notices(&store, root)).then_some(())?;
        // A start that turns the watcher on ends a stored pause first.
        let watch_on = ready.watch_plan.is_some();
        Some(refresh::plan_work(
            ctx, &store, vault, watch_on, &extra, None,
        )?)
    };
    let wall = crate::steps::rust28c::wall_now(ctx)?;
    if !crate::steps::rust28c::daylog::save_for_watch(ctx, wall, &extra, false)? {
        return None;
    }
    // The read leaves the clock as the cycle's steps find it: a pin it sets
    // has a form the research step refuses.
    let now = crate::steps::rust16::keeping_clock(|| {
        let (_, now) = crate::steps::rust16::inbox_now(root)?;
        inbox::open_items(&store, root, now).ok()?;
        Some(now)
    })?;
    let stamp = stamp(ready)?;
    if let Err(ended) = web_step(args, ctx, vault, ready) {
        return ended;
    }

    let (mut done, watch_at) = opening_steps(ready);
    if cycle.is_some() {
        // The count is known after the cycle's writes.
        done.push(Item::new(
            "refresh",
            "Refreshed your sources",
            "careerbrew day watch once",
        ));
    }
    let mut run = Run {
        at: stamp.at.clone(),
        id: stamp.id.clone(),
        headline: String::new(),
        headline_words: String::new(),
        counts: Vec::new(),
        done,
        blockers: Vec::new(),
        next: Vec::new(),
        terms,
        today: (String::new(), 0),
    };
    let link = match begin(ctx, vault, &store, ready, &mut run, watch_at) {
        Ok(link) => link,
        Err(ended) => return ended,
    };
    if let Some(plan) = &cycle {
        let stats = match plan.run(ctx, &store, &extra) {
            Ok(stats) => stats,
            Err(step) => return crash(ctx, step),
        };
        for item in run.done.iter_mut().filter(|item| item.id == "refresh") {
            item.evidence = format!("{} new item(s)", stats.added);
        }
    }
    // The research step is over: the log and the lists read the start's clock,
    // not the machine's.
    if crate::steps::rust16::inbox_now(root).is_none() {
        return crash(ctx, "inbox");
    }
    let snapshot = match cycle
        .as_ref()
        .map(|plan| plan.calendar_snapshot(ctx, &store))
        .transpose()
    {
        Ok(value) => value.flatten(),
        Err(step) => return crash(ctx, step),
    };
    let Some(day) = crate::steps::rust28c::wall_now(ctx)
        .and_then(|wall| crate::steps::rust28c::daylog::save_for_start(ctx, wall, &extra, snapshot))
        .and_then(|day| Day::read(&day))
    else {
        return crash(ctx, "day-log");
    };
    let Ok(items) = inbox::open_items(&store, root, now) else {
        return crash(ctx, "inbox");
    };
    let Some(stale) = stale(ctx, &store) else {
        return crash(ctx, "report");
    };
    let Some(promises) = promises_step(root) else {
        return crash(ctx, "report");
    };
    run.done.extend(promises);
    if fill(&mut run, &day, &items, &stale).is_none() {
        return crash(ctx, "report");
    }
    let Some(stdout) = stdout_line(&run, &stamp.page_path) else {
        return crash(ctx, "report");
    };
    publish(ctx, ready, &run, &stamp, link, stdout)
}

/// `day/<YYYY-MM-DD>.jsonl`: one day's results. A turn reads only today's.
fn results_file(rel: &str) -> bool {
    rel.strip_prefix("day/")
        .and_then(|name| name.strip_suffix(".jsonl"))
        .is_some_and(|day| day.len() == 10 && careerbrew_day::iso_day(day).is_ok())
}

fn field(item: &Canon, name: &str) -> String {
    inbox::cstr(item, name).unwrap_or_default().to_owned()
}

/// The stale sources the page lists and counts, as (project, kind, ref).
/// None for a promise record Python reads another way.
fn stale(
    ctx: &Ctx,
    store: &careerbrew_vault::store::Store,
) -> Option<Vec<(String, String, String)>> {
    let root = &ctx.root;
    let every = careerbrew_projects::projects::load(root).ok()?;
    let mut records = every.as_object().into_iter().flat_map(|rows| rows.values());
    if !records.all(promise_read) {
        return None;
    }
    if ctx.plugins_present() && every.as_object().is_some_and(|rows| !rows.is_empty()) {
        let file = careerbrew_projects::projects::read_document(store, root, false).ok()?;
        return crate::steps::rust28c::daylog::stale_for_start(ctx, &file);
    }
    let text = |row: &serde_json::Value, key: &str| Some(row[key].as_str()?.to_owned());
    careerbrew_projects::projects::stale_sources(root)
        .ok()?
        .iter()
        .map(|row| Some((text(row, "project")?, text(row, "kind")?, text(row, "ref")?)))
        .collect()
}

/// `promises.view` sorts the open promises by these fields, so each one is
/// text or absent.
fn promise_read(record: &Value) -> bool {
    if record["kind"] != "promise" {
        return true;
    }
    let text = |value: Option<&Value>| matches!(value, None | Some(Value::String(_)));
    let or_null =
        |value: Option<&Value>| matches!(value, None | Some(Value::Null | Value::String(_)));
    let map = |value: Option<&Value>| matches!(value, None | Some(Value::Null | Value::Object(_)));
    let promise = record.get("promise");
    let field = |name: &str| promise.and_then(|promise| promise.get(name));
    map(promise)
        && map(field("steps"))
        && text(field("made_at"))
        && text(field("closed"))
        && or_null(field("due"))
        && or_null(record.get("archived_at"))
}

/// The step `cmd_start` adds for the promises still open.
fn promises_step(root: &std::path::Path) -> Option<Option<Item>> {
    let owed = careerbrew_projects::promises::open_list(root, false, false).ok()?;
    if owed.is_empty() {
        return Some(None);
    }
    let late = owed.iter().filter(|row| row["overdue"] == true).count();
    let mut item = Item::new(
        "promises",
        "Promises you made",
        "careerbrew work promise list --json",
    );
    item.evidence = format!("{} open, {late} overdue", owed.len());
    Some(Some(item))
}

/// `runs.start` after the first steps.
fn fill(
    run: &mut Run,
    day: &Day,
    items: &[Canon],
    stale: &[(String, String, String)],
) -> Option<()> {
    let Day {
        done,
        planned,
        tomorrow,
        ..
    } = day;
    let mut log_item = Item::new("day-log", "Rebuilt today's log", "careerbrew day log");
    log_item.evidence = format!(
        "{done} done today, {planned} planned for {tomorrow}, {} blocker(s), {} due soon",
        day.blockers, day.risks
    );
    run.done.push(log_item);
    run.today = (tomorrow.clone(), day.blockers);
    run.blockers = day
        .overdue
        .iter()
        .map(|(task, due, title)| Item {
            id: format!("overdue-{task}"),
            label: format!("Task {task} is overdue"),
            detail: title.clone(),
            evidence: String::new(),
            why: format!("it was due {due} and is still open"),
            command: format!("careerbrew work done {task} <hours>"),
        })
        .collect();
    let of = |kind: &str| -> Vec<&Canon> {
        items
            .iter()
            .filter(|item| inbox::cstr(item, "type") == Some(kind))
            .collect()
    };
    let (questions, proposals) = (of("question"), of("proposal"));
    for item in &questions {
        let (id, kind) = (field(item, "id"), field(item, "kind"));
        let mut next = Item::new(
            &id,
            &format!("Answer question {id} ({kind})"),
            &format!("careerbrew day answer {id} \"<answer>\""),
        );
        next.detail = field(item, "text");
        run.next.push(next);
    }
    for item in &proposals {
        let (id, kind) = (field(item, "id"), field(item, "kind"));
        let mut next = if kind == "goal" {
            Item::new(
                &id,
                &format!("Approve or dismiss goal proposal {id} (web app only)"),
                "careerbrew open --view today",
            )
        } else {
            Item::new(
                &id,
                &format!("Accept or dismiss proposal {id} ({kind})"),
                &format!("careerbrew day accept {id}"),
            )
        };
        let what = Some(field(item, "what")).filter(|w| !w.is_empty());
        next.detail = [
            what.unwrap_or_else(|| field(item, "text")),
            field(item, "why"),
        ]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
        run.next.push(next);
    }
    for (project, kind, reference) in stale.iter().take(3) {
        run.next.push(Item::new(
            &format!("stale-{project}"),
            &format!("Re-read project {project}'s {kind} source"),
            &format!("careerbrew work project check {project} {reference}"),
        ));
    }
    run.next.push(Item::new(
        "day-next",
        "See what to work on right now, and why",
        "careerbrew day next",
    ));
    if run.next.len() > MAX_NEXT {
        let extra = run.next.len() - MAX_NEXT + 1;
        run.next.truncate(MAX_NEXT - 1);
        run.next.push(Item::new(
            "inbox",
            &format!("{extra} more in the inbox"),
            "careerbrew day inbox",
        ));
    }
    run.counts = vec![
        ("done_today", day.done),
        ("planned", day.planned),
        ("overdue", run.blockers.len()),
        ("proposals", proposals.len()),
        ("questions", questions.len()),
        ("stale_sources", stale.len()),
    ];
    let head = format!(
        "for you: {} proposal(s), {} question(s); {done} task(s) done today, {planned} planned for ",
        proposals.len(),
        questions.len()
    );
    run.headline = format!("{head}{tomorrow}");
    run.headline_words = format!("{head}{}", super::words(tomorrow)?);
    Some(())
}
