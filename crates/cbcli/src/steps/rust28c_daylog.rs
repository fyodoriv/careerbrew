//! `day log` over `careerbrew_day::log_build` (#1368): today's log for a home
//! with tasks, results, the work feed, evidence and local calendars.
//!
//! It refuses (None, Python then runs it) before the first write on every
//! home `rust28c` refuses for another file or setting, and on a row only
//! Python can read.
use super::{
    calendar_errors_on, focus_parts, focus_writes, hidden_view, home, output_terms_file, settings,
    week_gates_read, week_reads, Ctx, DayPlan, GOALS, PROJECTS,
};
use careerbrew_career::py::Re;
use careerbrew_day::{log_build, log_parts, log_view, meetings, results};
use careerbrew_projects::{priorities, projects};
use careerbrew_vault::canon::Canon;
use chrono::{DateTime, Datelike, FixedOffset, NaiveDate};
use serde_json::Value;
use std::collections::BTreeSet;

/// The saved log: the day dict, its text, and the settings the PM update
/// reads.
pub(in crate::steps) struct Saved {
    pub(in crate::steps) day: Value,
    pub(in crate::steps) text: String,
    pub(in crate::steps) work_days: [bool; 7],
    pub(in crate::steps) ranked: Vec<Value>,
    pub(in crate::steps) promotion: (String, String),
    pub(in crate::steps) title: String,
    pub(in crate::steps) via: &'static str,
    pub(in crate::steps) to: String,
}

/// `len()` of every done group.
pub(super) fn done_count(day: &Value) -> usize {
    day["done"].as_object().map_or(0, |groups| {
        groups
            .values()
            .filter_map(Value::as_array)
            .map(Vec::len)
            .sum()
    })
}

/// Guard the saved log and its evidence before rebuilding the plan.
pub(super) fn invalid_log_record(
    store: &careerbrew_vault::store::Store<'_>,
    root: &std::path::Path,
    day: &str,
) -> Option<&'static str> {
    use crate::steps::rust16::existing_record;
    if existing_record(store, &root.join(format!("day/log-{day}.md")), |_| true).is_err() {
        return Some("the saved day log");
    }
    if existing_record(store, &root.join("work/evidence.jsonl"), |text| {
        text.lines().all(|line| {
            line.trim().is_empty()
                || matches!(
                    careerbrew_vault::json_yaml::json_read(line),
                    Ok(Canon::Map(_))
                )
        })
    })
    .is_err()
    {
        return Some("the evidence log");
    }
    None
}

/// The data files the log reads besides the ones the planner checks.
fn data_file(rel: &str) -> bool {
    matches!(
        rel,
        "work/evidence.jsonl"
            | "work/feed/events.jsonl"
            | "work/feed/originals.jsonl"
            | "work/feed-rules.yaml"
            | "work/checks.yaml"
    ) || rel
        .strip_prefix("day/")
        .and_then(|name| name.strip_suffix(".jsonl"))
        .is_some_and(|day| day.len() == 10 && careerbrew_day::iso_day(day).is_ok())
}

/// `feed.personal_ids()`: personal events and their Slack aliases.
fn personal_ids(events: &[Value]) -> Option<BTreeSet<String>> {
    let slack = Re::new(r"^slack:[^:]+:(\d+\.\d+)$", false);
    let mut out = BTreeSet::new();
    for event in events {
        if careerbrew_day::truthy(event.as_object()?.get("personal")) {
            let id = event["id"].as_str()?;
            out.insert(id.to_owned());
            if let Some(ts) = slack
                .captures(id)
                .and_then(|g| g.into_iter().next().flatten())
            {
                out.insert(format!("slack:{ts}"));
            }
        }
    }
    Some(out)
}

struct StaleSource {
    project: String,
    kind: String,
    reference: String,
    age: Option<f64>,
    limit: u64,
}

/// Projects keep their file order for tied ages. Reference sources are not stale.
fn stale_sources(
    file: &Canon,
    now: DateTime<FixedOffset>,
    memory_only: bool,
) -> Option<Vec<StaleSource>> {
    let Canon::Map(top) = file else { return None };
    let Canon::Map(projects) = careerbrew_day::loader::field(top, "projects")? else {
        return None;
    };
    let mut notes = Vec::new();
    for (name, project) in projects {
        let Canon::Str(name) = name else { return None };
        let project = careerbrew_setup::value::from_canon(project);
        if careerbrew_day::truthy(project.get("archived_at")) {
            continue;
        }
        let limit = match project.get("stale_after_days") {
            None => 7,
            Some(value) => value.as_u64()?,
        };
        for source in project["sources"].as_array()? {
            let explicit = match source.get("reference") {
                None | Some(Value::Null) => None,
                Some(value) => Some(value.as_bool()?),
            };
            if explicit == Some(true) {
                continue;
            }
            let reference = source["ref"].as_str()?;
            let kind = source["kind"].as_str()?;
            if [name.as_str(), kind, reference]
                .iter()
                .any(|text| text.contains(['\n', '\r']))
                || reference.is_empty()
                || (memory_only && (kind != "memory" || reference.contains("://")))
            {
                return None;
            }
            if explicit.is_none() && reference.contains("://") {
                if !projects::reference_reason(source).is_empty() {
                    continue;
                }
                // An unmarked URL can depend on the plugin's allowed hosts and readers.
                if kind == "url" {
                    return None;
                }
            }
            let age = if careerbrew_day::truthy(source.get("checked_at")) {
                let checked = DateTime::parse_from_rfc3339(source["checked_at"].as_str()?).ok()?;
                let elapsed = (now - checked).num_microseconds()? as f64 / 1_000_000.0 / 86_400.0;
                if elapsed <= limit as f64 {
                    continue;
                }
                Some(careerbrew_reports::py_round(elapsed, 1))
            } else {
                None
            };
            notes.push(StaleSource {
                project: name.clone(),
                kind: kind.to_owned(),
                reference: reference.to_owned(),
                age,
                limit,
            });
        }
    }
    notes.sort_by(|a, b| {
        let age = |source: &StaleSource| source.age.unwrap_or(f64::INFINITY);
        age(b).total_cmp(&age(a))
    });
    Some(notes)
}

/// The day log still uses its memory-source scope.
fn housekeeping(file: &Canon, now: DateTime<FixedOffset>) -> Option<Vec<String>> {
    Some(
        stale_sources(file, now, true)?
            .into_iter()
            .take(5)
            .map(|s| {
                let age = s
                    .age
                    .map_or_else(|| "ever".to_owned(), |days| format!("{days:.1} days"));
                format!(
                    "{}: {} {} not read for {age}",
                    s.project, s.kind, s.reference
                )
            })
            .collect(),
    )
}

pub(super) fn stale_warnings(file: Option<&Canon>, now: DateTime<FixedOffset>) -> Option<String> {
    let Some(file) = file else {
        return Some(String::new());
    };
    let notes = stale_sources(file, now, false)?;
    let mut output = String::new();
    for s in notes.iter().take(3) {
        let age = match s.age {
            None => "never checked".to_owned(),
            Some(days) => format!("{}d ago", super::super::rust18::py_g(days)?),
        };
        use std::fmt::Write;
        writeln!(output, "stale: {} {} {} ({age}, limit {}d) -> read it, then careerbrew work project check {} {}", s.project, s.kind, s.reference, s.limit, s.project, s.reference).ok()?;
    }
    if notes.len() > 3 {
        use std::fmt::Write;
        writeln!(
            output,
            "stale: {} more (careerbrew work project list)",
            notes.len() - 3
        )
        .ok()?;
    }
    Some(output)
}

/// A cache record made by `store.cached`. The readers still decide which
/// cache records they need, and unrelated entries do not stop the rebuild.
fn cache_record(relative: &str) -> bool {
    relative
        .strip_prefix("cache/")
        .and_then(|name| name.strip_suffix(".json"))
        .is_some_and(|key| key.len() == 24 && key.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// `daylog.save()`: the outer None refuses before any write, the inner one
/// is a failed save. `check` runs on the built day before the first write of
/// the log: None from it refuses, so a caller makes every later check there.
/// `wall` is the one clock read of the run (`wall_now`).
pub(in crate::steps) fn save_today<T>(
    ctx: &Ctx,
    wall: i64,
    standalone: bool,
    web: bool,
    // Files the caller reads or writes itself, which the log reads nothing of.
    also: &dyn Fn(&str) -> bool,
    check: impl FnOnce(&Saved) -> Option<T>,
) -> Option<Option<(Saved, T)>> {
    save(ctx, DayPlan::new(wall), standalone, web, None, also, check)
}

#[derive(Default)]
pub(super) struct Preview {
    pub tasks: Option<Vec<Value>>,
    pub feed: Option<Vec<Value>>,
    pub goals: Option<Vec<Value>>,
    pub projects: Option<Canon>,
    pub calendar: Option<meetings::Calendar>,
    pub wall: Option<i64>,
}

/// A standalone day-log read can fetch the same Graph sources as Week.
pub(super) fn save_web<T>(
    ctx: &Ctx,
    wall: i64,
    remote_calendars: bool,
    preview: &Preview,
    check: impl FnOnce(&Saved) -> Option<T>,
) -> Option<Option<(Saved, T)>> {
    let mut today = DayPlan::new(wall);
    today.remote_calendars = remote_calendars;
    today.task_rows = preview.tasks.clone();
    today.feed_rows = preview.feed.clone();
    today.goal_queue = preview.goals.clone();
    today.projects = preview.projects.clone();
    today.calendar_snapshot = preview.calendar.clone();
    save(ctx, today, false, true, None, &|_| false, check)
}

/// PM grading has already checked the effective schedule and ladder.
pub(in crate::steps) fn save_for_grading<T>(
    ctx: &Ctx,
    wall: i64,
    cfg: careerbrew_day::loader::Cfg,
    also: &dyn Fn(&str) -> bool,
    check: impl FnOnce(&Saved) -> Option<T>,
) -> Option<Option<(Saved, T)>> {
    save(
        ctx,
        DayPlan::new(wall),
        false,
        false,
        Some(cfg),
        also,
        check,
    )
}

/// A first day end can read an Outlook calendar with a saved bearer token.
pub(in crate::steps) fn save_for_end<T>(
    ctx: &Ctx,
    wall: i64,
    cfg: Option<careerbrew_day::loader::Cfg>,
    refresh_started: std::sync::Arc<std::sync::atomic::AtomicBool>,
    also: &dyn Fn(&str) -> bool,
    check: impl FnOnce(&Saved) -> Option<T>,
) -> Option<Option<(Saved, T)>> {
    let mut today = DayPlan::new(wall);
    today.remote_calendars = true;
    today.outlook_refresh_started = Some(refresh_started);
    save(ctx, today, false, false, cfg, also, check)
}

fn save<T>(
    ctx: &Ctx,
    today: DayPlan,
    standalone: bool,
    web: bool,
    grade_settings: Option<careerbrew_day::loader::Cfg>,
    also: &dyn Fn(&str) -> bool,
    check: impl FnOnce(&Saved) -> Option<T>,
) -> Option<Option<(Saved, T)>> {
    // The standalone command selects what to print after building the same log.
    let served = if standalone {
        !super::plugin_folder_missing(ctx)
            && std::env::var_os("CAREERBREW_EXTRA_KNOWLEDGE").is_none()
            && !ctx.team_defaults_present()
    } else if ctx.terminal() {
        std::env::var_os("CAREERBREW_EXTRA_KNOWLEDGE").is_none()
    } else if web {
        super::planner_policy(ctx)?
    } else if grade_settings.is_some() {
        super::planner_hidden(ctx)?
    } else {
        hidden_view(ctx)?
    };
    if !served {
        return None;
    }
    let context = careerbrew_vault::transfer::Context::from_env().ok()?;
    let store = context.store();
    let root = &ctx.root;
    let cfg = match grade_settings {
        Some(cfg) => cfg,
        None if web => careerbrew_day::loader::web_log_settings(&store, root)?,
        None => settings(&store, root, true)?,
    };
    let cfg_days = cfg.inputs.days;
    let day = today.day.0;
    let home = home(root, today.day, true, true, &|rel| {
        matches!(rel, ".plaintext" | PROJECTS | GOALS | meetings::FILE)
            || output_terms_file(rel)
            || data_file(rel)
            || (web
                && (cache_record(rel)
                    || matches!(
                        rel,
                        "approvals.json"
                            | "indie/bets.yaml"
                            | "indie/days.jsonl"
                            | "indie/facts.jsonl"
                            | "indie/goal.yaml"
                            | "indie/income.jsonl"
                            | "indie/measures.jsonl"
                            | "jobs/applications.jsonl"
                            | "jobs/chosen.json"
                            | "jobs/strategy.json"
                            | "out/strategy.md"
                    )))
            || (today.remote_calendars && matches!(rel, "work/sources.yaml" | "work/connectors.yaml" | "work/outlook-auth.json"))
            || also(rel)
            // The empty lists `careerbrew init` writes.
            || crate::steps::rust15::initial_list_ok(root, rel)
    })?;
    let now = careerbrew_teacher::now_local(root);
    let repo = crate::steps::rust21::repo();
    let mut today = today;
    if web {
        today.interview_loops = repo
            .as_deref()
            .map(|repo| careerbrew_web::jobs_views::planning_loops(&context, repo));
    }
    let (planner, sources) = careerbrew_day::loader::planner_with_sources(
        root,
        repo.as_deref(),
        &store,
        &today,
        home.files,
        cfg.inputs,
        &now,
    )?;
    let mut notes = match sources {
        Some(file) if web => {
            careerbrew_web::focus_views::day_housekeeping_in(&context, &now, &file)?
        }
        Some(file) => housekeeping(&file, now)?,
        None => Vec::new(),
    };
    notes.extend(careerbrew_projects::checks::due_lines(
        root,
        careerbrew_teacher::now_local(root).date_naive(),
    ));
    if root.join(PROJECTS).exists() && !week_gates_read(&ctx.root, &today, &planner) {
        return None;
    }
    let parts = focus_parts(root, &planner, &today, &home)?;

    let date = NaiveDate::parse_from_str(&today.day.to_string(), "%Y-%m-%d").ok()?;
    let ahead = (1..=7).find(|n| planner.inputs.workday(day + n))?;
    let tomorrow = date.checked_add_signed(chrono::Duration::days(ahead))?;
    let week = planner.week(day, today.now, ahead + 1);
    let placed = |ri: &usize| {
        let task = &planner.tasks[planner.ranked[*ri].task];
        log_build::Placed {
            task: task.id.clone(),
            title: task.title.clone(),
        }
    };
    let (last, before) = week.split_last()?;
    let held = before.iter().flatten().map(placed).collect::<Vec<_>>();
    let planned = last.iter().map(placed).collect::<Vec<_>>();

    let ranked = &planner.inputs.project_priority;
    let saved_events;
    let events = if let Some(rows) = today.feed_rows.as_deref() {
        rows
    } else {
        saved_events = careerbrew_feed::feed::load(root).ok()?;
        &saved_events
    };
    let originals = careerbrew_feed::feed::originals(root).ok()?;
    let rows = results::load(root, date).ok()?;
    let stored_tasks;
    let tasks = if let Some(rows) = today.task_rows.as_deref() {
        rows
    } else {
        stored_tasks = priorities::load(root).ok()?;
        &stored_tasks
    };
    let projects_file = match today.projects.as_ref() {
        Some(file) => careerbrew_setup::value::from_canon(file)["projects"].clone(),
        None => projects::load(root).ok()?,
    };
    let linked = projects_file
        .as_object()
        .into_iter()
        .flat_map(|every| every.values())
        .flat_map(|project| project["tasks"].as_array().into_iter().flatten())
        .map(|task| task.as_str().map(str::to_owned))
        .collect::<Option<BTreeSet<_>>>()?;
    let of = projects::task_projects(root).ok()?;
    let advice = parts.advice();
    let built = log_build::build(&log_build::Sources {
        day: date,
        tomorrow,
        rows: &rows,
        personal: &personal_ids(events)?,
        links: &log_parts::evidence_links(),
        events,
        originals: &originals,
        ranked,
        held: &held,
        planned: &planned,
        tasks,
        linked: &linked,
        of: &of,
        housekeeping: &notes,
        questions: &home.questions,
        advice: &advice,
        zone: careerbrew_tutor::local_zone(root),
    })
    .ok()?;
    let text = log_view::render(&log_build::log_day(&built));
    let work_days = cfg_days;
    let (ladder, level) = planner.inputs.promotion_target();
    let saved = Saved {
        day: built,
        text,
        work_days,
        ranked: ranked.clone(),
        promotion: (ladder.to_owned(), level.to_owned()),
        title: cfg.title,
        via: cfg.via,
        to: if cfg.via == "slack" {
            cfg.slack
        } else {
            cfg.email
        },
    };
    // Every refusal of this function comes before `check`, which may write.
    let reads = week_reads(&planner, &today)?;
    let items = i64::try_from(done_count(&saved.day)).ok()?;
    let checked = check(&saved)?;

    // The writes and event rows, in Python's order: the week plan reads the
    // calendar each day, then the focus build, then the log.
    let calendar = &planner.inputs.calendar;
    calendar_errors_on(ctx, calendar, day..=day + ahead);
    let written = focus_writes(ctx, &store, &today, calendar, &parts).and_then(|()| {
        store
            .write_text_if_changed(&root.join(format!("day/log-{}.md", today.day)), &saved.text)
            .ok()
    });
    if written.is_none() {
        return Some(None);
    }
    calendar_errors_on(ctx, calendar, reads);
    super::emit(
        ctx,
        "day.log",
        &[("items", super::F::I(items)), ("status", super::F::S("ok"))],
    );
    Some(Some((saved, checked)))
}

/// `calendar.is_workday` of the settings' days, Monday first.
pub(in crate::steps) fn is_workday(days: &[bool; 7], date: NaiveDate) -> bool {
    days[date.weekday().num_days_from_monday() as usize]
}
