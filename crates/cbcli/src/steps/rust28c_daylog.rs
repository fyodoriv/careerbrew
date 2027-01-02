//! `day log` over `careerbrew_day::log_build` (#1368): today's log for a home
//! with tasks, results, the work feed, evidence and local calendars.
//!
//! It refuses (None, Python then runs it) before the first write on every
//! home `rust28c` refuses for another file or setting, and on a row only
//! Python can read.
use super::{
    calendar_errors_on, focus_parts, focus_writes, hidden_view, home, output_terms_file, settings,
    week_gates_read, week_reads, Ctx, DayPlan, SavedPlan, GOALS, PROJECTS,
};
use careerbrew_career::py::Re;
use careerbrew_day::loader::Plan;
use careerbrew_day::planner as plan;
use careerbrew_day::{log_build, log_parts, log_view, meetings, results};
use careerbrew_projects::{priorities, projects, views::Reading};
use careerbrew_vault::canon::Canon;
use chrono::{DateTime, FixedOffset, NaiveDate};
use serde_json::Value;
use std::collections::BTreeSet;

/// The saved log: the day dict, its text, and the settings the PM update
/// reads.
pub(in crate::steps) struct Saved {
    pub(in crate::steps) day: Value,
    pub(in crate::steps) text: String,
    pub(super) kept: bool,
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

/// The data files a feed cycle writes and the data files the log reads
/// besides the ones the planner checks.
fn data_file(rel: &str) -> bool {
    matches!(
        rel,
        "work/evidence.jsonl"
            | "work/feed/events.jsonl"
            | "work/feed/originals.jsonl"
            | "work/feed-rules.yaml"
            | "work/checks.yaml"
            | "work/ai-budget.json"
            | "work/live/state.json"
            | "work/live/cycles.jsonl"
            | "work/feed/direct-cycle.json"
            | "work/feed/feed-cycle.json"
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
    limit: i64,
}

/// Projects keep their file order for tied ages. Reference sources are not stale.
/// The caller decides which unmarked URLs have a reader under the plugin policy.
fn stale_sources(
    file: &Canon,
    now: DateTime<FixedOffset>,
    tracks_url: impl Fn(&str) -> Option<bool>,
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
        // Python iterates an empty mapping or string without visiting a source.
        let sources = match &project["sources"] {
            Value::Object(rows) if rows.is_empty() => continue,
            Value::String(text) if text.is_empty() => continue,
            value => value.as_array()?,
        };
        let limit = match project.get("stale_after_days") {
            None => 7,
            Some(Value::String(days)) => careerbrew_projects::views::int_text(days)?,
            Some(value) => value.as_i64()?,
        };
        for source in sources {
            let explicit = match source.get("reference") {
                None | Some(Value::Null) => None,
                Some(value) => Some(value.as_bool()?),
            };
            if explicit == Some(true) {
                continue;
            }
            let reference = source["ref"].as_str()?;
            let kind = source["kind"].as_str()?;
            if reference.is_empty() {
                return None;
            }
            if explicit.is_none() && reference.contains("://") {
                if !projects::reference_reason(source).is_empty() {
                    continue;
                }
                if kind == "url" && !tracks_url(reference)? {
                    continue;
                }
            }
            let age = if careerbrew_day::truthy(source.get("checked_at")) {
                let checked = careerbrew_vault::clock::aware_at(source["checked_at"].as_str()?)?;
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

/// Use the same reference policy for the startup page, text and day log.
pub(in crate::steps) fn stale_for_start(
    ctx: &Ctx,
    file: &Canon,
) -> Option<Vec<(String, String, String)>> {
    let now = careerbrew_teacher::now_local(&ctx.root);
    Some(
        stale_sources(file, now, tracked_urls(ctx))?
            .into_iter()
            .map(|s| (s.project, s.kind, s.reference))
            .collect(),
    )
}

/// Which unmarked URLs the project view's host policy and delegated readers
/// track. The plugin policy is resolved once, and only if a URL needs it.
fn tracked_urls<'a>(ctx: &'a Ctx<'a>) -> impl Fn(&str) -> Option<bool> + 'a {
    let reading = std::cell::OnceCell::<Option<Reading>>::new();
    move |reference| {
        if !ctx.plugins_present() {
            return Some(true);
        }
        let reader = reading
            .get_or_init(|| {
                let policy = careerbrew_setup::plugins::effective_policy().ok()?;
                crate::steps::rust24::project_reading(ctx, &policy)
            })
            .as_ref()?;
        let host = crate::steps::rust28absorb::refs::python_host(reference)?.to_lowercase();
        Some(reader.host_reason(&host, "url").is_empty())
    }
}

/// The five stalest sources, one housekeeping line each.
fn housekeeping(
    file: &Canon,
    now: DateTime<FixedOffset>,
    tracks_url: impl Fn(&str) -> Option<bool>,
) -> Option<Vec<String>> {
    Some(
        stale_sources(file, now, tracks_url)?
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

pub(in crate::steps) fn stale_warnings(
    ctx: &Ctx,
    file: Option<&Canon>,
    now: DateTime<FixedOffset>,
    terms: &[String],
) -> Option<String> {
    let Some(file) = file else {
        return Some(String::new());
    };
    let notes = stale_sources(file, now, tracked_urls(ctx))?;
    let mut output = String::new();
    for s in notes.iter().take(3) {
        let age = match s.age {
            None => "never checked".to_owned(),
            Some(days) => format!("{}d ago", super::super::rust18::py_g(days)?),
        };
        // One `say` text: a ref's line break must not split a term.
        let note = format!("stale: {} {} {} ({age}, limit {}d) -> read it, then careerbrew work project check {} {}", s.project, s.kind, s.reference, s.limit, s.project, s.reference);
        output.push_str(&crate::steps::say_text(&note, terms));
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

/// Records that no part of the day log reads. They must not make the web day
/// log hand the request over.
fn unread_by_web_log(relative: &str) -> bool {
    // Only the sender reads its duplicate-send marks. A day log can
    // still read the sent update and receipt through pm_plan_file.
    if super::send_marks_file(relative) {
        return true;
    }
    matches!(
        relative,
        "jobs/notion-board.json"
            | "out/standup.html"
            | "review.jsonl"
            | "work/live-sources.yaml"
            | "work/standup-notes.json"
            | "work/standup.json"
    ) || ["career-ops/", "library/", "prep/", "tutor/decks/"]
        .iter()
        .any(|folder| relative.starts_with(folder))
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
    today.calendar_read = meetings::CalendarRead::Web;
    today.task_rows = preview.tasks.clone();
    today.feed_rows = preview.feed.clone();
    today.goal_queue = preview.goals.clone();
    today.projects = preview.projects.clone();
    today.calendar_snapshot = preview.calendar.clone();
    let view = View::Web(Some(Box::new(today)));
    // The day's own records, checked as `day log` in the terminal checks them.
    // The PM draft of this view reads the edit history and its resets
    // and the sent update of the workday before, for its promises (`pm_report`).
    let used = |rel: &str| {
        crate::steps::rust15::used_day_file(rel)
            || crate::steps::rust15::pm_plan_file(rel)
            || rel == careerbrew_day::pm_learn::HISTORY
            || rel == careerbrew_day::pm_learn::RESETS
    };
    save(ctx, wall, view, &used, check, &mut "")
}

/// `daylog.save()`: the outer None refuses before any write, the inner one
/// is a failed save. `check` runs on the built day before the first write of
/// the log: None from it refuses, so a caller makes every later check there.
/// `wall` is the one clock read of the run (`wall_now`).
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
        wall,
        View::Grading(Box::new(cfg)),
        also,
        check,
        &mut "",
    )
}

/// A first day end can read an Outlook calendar with a saved bearer token.
pub(in crate::steps) fn save_for_end<T>(
    ctx: &Ctx,
    wall: i64,
    cfg: Option<careerbrew_day::loader::Cfg>,
    checks_only: bool,
    links: careerbrew_day::meetings::Links,
    also: &dyn Fn(&str) -> bool,
    check: impl FnOnce(&Saved) -> Option<T>,
) -> Option<Option<(Saved, T)>> {
    let view = View::End {
        cfg: cfg.map(Box::new),
        checks_only,
        links,
    };
    save(ctx, wall, view, also, check, &mut "")
}

pub(super) fn save_for_sending<T>(
    ctx: &Ctx,
    wall: i64,
    cfg: careerbrew_day::loader::Cfg,
    also: &dyn Fn(&str) -> bool,
    check: impl FnOnce(&Saved) -> Option<T>,
) -> Option<Option<(Saved, T)>> {
    save(
        ctx,
        wall,
        View::Sending(Box::new(cfg)),
        also,
        check,
        &mut "",
    )
}

/// The caller owns the knowledge setting for both phases of one refresh.
#[derive(Clone, Copy)]
pub(in crate::steps) enum Caller {
    Start,
    Watch,
}

pub(in crate::steps) fn save_for_watch(
    caller: Caller,
    ctx: &Ctx,
    wall: i64,
    also: &dyn Fn(&str) -> bool,
    write: bool,
    why: &mut &'static str,
    snapshot: Option<&meetings::Calendar>,
) -> Option<bool> {
    let view = if write {
        View::Watch(snapshot, caller)
    } else {
        match caller {
            Caller::Start => View::CheckStart,
            Caller::Watch => View::CheckWatch,
        }
    };
    save_turn(ctx, wall, also, view, why)
}

fn save_turn(
    ctx: &Ctx,
    wall: i64,
    also: &dyn Fn(&str) -> bool,
    view: View<'_>,
    why: &mut &'static str,
) -> Option<bool> {
    // The log needs a next workday. An empty week still allows collection
    // and inbox updates, so skip only this step in both preflight and save.
    let context = careerbrew_vault::transfer::Context::from_env().ok()?;
    if super::work_days(ctx, &context.store()) == Some([false; 7]) {
        return Some(true);
    }
    let write = matches!(view, View::Watch(..));
    let mut checked = false;
    let check = |_: &Saved| {
        checked = true;
        write.then_some(())
    };
    let saved = save(ctx, wall, view, also, check, why);
    match saved {
        Some(saved) => Some(saved.is_some()),
        None => (checked && !write).then_some(true),
    }
}

/// Start checks the log without writing it. Only a watcher turn refuses
/// the explicit default knowledge setting.
pub(in crate::steps) fn check_start(
    ctx: &Ctx,
    wall: i64,
    also: &dyn Fn(&str) -> bool,
) -> Option<()> {
    save_turn(ctx, wall, also, View::CheckStart, &mut "")?.then_some(())
}

/// `daylog.save()` for a start in a home in daily use: the saved day.
pub(in crate::steps) fn save_for_start(
    ctx: &Ctx,
    wall: i64,
    also: &dyn Fn(&str) -> bool,
    snapshot: Option<&meetings::Calendar>,
) -> Option<serde_json::Value> {
    let (saved, ()) = save(
        ctx,
        wall,
        View::Start(snapshot),
        also,
        |_| Some(()),
        &mut "",
    )??;
    Some(saved.day)
}

pub(super) fn save_log(
    ctx: &Ctx,
    wall: i64,
    day: Option<NaiveDate>,
    also: &dyn Fn(&str) -> bool,
) -> Option<Option<(Saved, ())>> {
    save(ctx, wall, View::Log(day), also, |_| Some(()), &mut "")
}

enum View<'a> {
    /// The web app's read, with the records it previews.
    Web(Option<Box<DayPlan>>),
    Grading(Box<careerbrew_day::loader::Cfg>),
    Sending(Box<careerbrew_day::loader::Cfg>),
    Log(Option<NaiveDate>),
    Watch(Option<&'a meetings::Calendar>, Caller),
    CheckWatch,
    CheckStart,
    Start(Option<&'a meetings::Calendar>),
    End {
        cfg: Option<Box<careerbrew_day::loader::Cfg>>,
        checks_only: bool,
        links: careerbrew_day::meetings::Links,
    },
}

fn log_home_inputs(
    root: &std::path::Path,
    day: super::Day,
    calendars: bool,
    web: bool,
    reader: Option<super::DayReader>,
    also: &dyn Fn(&str) -> bool,
) -> Option<super::Home> {
    home(
        root,
        day,
        true,
        true,
        reader,
        &|rel| {
            matches!(rel, ".plaintext" | PROJECTS | GOALS | meetings::FILE)
        || (calendars && matches!(rel, "work/sources.yaml" | "work/connectors.yaml" | "work/outlook-auth.json"))
        || output_terms_file(rel)
        || data_file(rel)
        // Python never opens a sync copy of a handoff file for a log.
        || crate::steps::rust15::handoff_copy(rel)
        // A goal can use both exercise records. home() has already
        // checked them in python_reads before it asks about extra files.
        || matches!(rel, "tutor/exercise-attempts.jsonl" | "tutor/synced-solved.json")
        // The PM draft reads the learned edits and their resets.
        || matches!(rel, careerbrew_day::pm_learn::HISTORY | careerbrew_day::pm_learn::RESETS)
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
                )
                || unread_by_web_log(rel)))
        || also(rel)
        // The empty lists `careerbrew init` writes.
        || crate::steps::rust15::initial_list_ok(root, rel)
        },
        SavedPlan::Rebuilt,
        false,
        web,
    )
}

#[cfg(test)]
pub(in crate::steps) fn accepts_watch_inputs(
    root: &std::path::Path,
    also: &dyn Fn(&str) -> bool,
) -> bool {
    let day = super::Day(plan::due_days("2026-12-03", 0).unwrap());
    log_home_inputs(root, day, true, false, None, also).is_some()
}

fn save<T>(
    ctx: &Ctx,
    wall: i64,
    view: View<'_>,
    also: &dyn Fn(&str) -> bool,
    check: impl FnOnce(&Saved) -> Option<T>,
    why: &mut &'static str,
) -> Option<Option<(Saved, T)>> {
    let served = match &view {
        View::CheckWatch if crate::steps::unowned::knowledge_changed() => {
            return crate::handover::watch_blame("Unset CAREERBREW_EXTRA_KNOWLEDGE");
        }
        View::CheckWatch => true,
        View::Watch(_, Caller::Watch) => !crate::steps::unowned::knowledge_changed(),
        View::Watch(_, Caller::Start)
        | View::CheckStart
        | View::Start(_)
        | View::Log(_)
        | View::Sending(_) => !super::unsupported_knowledge_setting(),
        // The web app is the owner's own screen. Python builds its day log with
        // no look at `agent_may_read_business`.
        View::Web(_) => !crate::steps::unowned::knowledge_changed(),
        View::Grading(_) => !super::unsupported_knowledge_setting(),
        View::End { .. } if ctx.terminal() => !super::unsupported_knowledge_setting(),
        View::End { cfg: Some(_), .. } => super::planner_hidden(ctx)?,
        View::End { cfg: None, .. } => hidden_view(ctx)?,
    };
    if !served {
        return None;
    }
    let context = careerbrew_vault::transfer::Context::from_env().ok()?;
    let store = context.store();
    let root = &ctx.root;
    let mut view = view;
    let given = match &mut view {
        View::Web(day) => day.take(),
        _ => None,
    };
    let web = matches!(view, View::Web(_));
    let checking = matches!(view, View::CheckWatch | View::CheckStart);
    let watch = checking || matches!(view, View::Watch(..));
    let startup = matches!(view, View::Start(_));
    let log = watch || startup || matches!(view, View::Log(_));
    let calendars = log || matches!(view, View::Sending(_) | View::Grading(_));
    let read_cfg = || {
        // The log uses the effective ladder, hours and priorities, even
        // when the saved team no longer matches an installed plugin.
        if log || web {
            careerbrew_day::loader::web_log_settings(&store, root)
        } else {
            settings(&store, root, true)
        }
    };
    // An end reads an Outlook calendar with a saved sign-in.
    let refresh_started = matches!(view, View::End { .. })
        .then(std::sync::Arc::<std::sync::atomic::AtomicBool>::default);
    let remote = calendars || refresh_started.is_some();
    let checks_only = matches!(
        view,
        View::End {
            checks_only: true,
            ..
        }
    );
    let snapshot = match &view {
        View::Watch(snapshot, _) | View::Start(snapshot) => *snapshot,
        _ => None,
    };
    let links = match &view {
        View::End { links, .. } => links.clone(),
        _ => Default::default(),
    };
    let requested = match &view {
        View::Log(day) => *day,
        _ => None,
    };
    let reader = match &view {
        View::Grading(_) => Some(super::DayReader::Grade),
        View::Log(_) | View::Watch(..) | View::CheckWatch => Some(super::DayReader::Log),
        View::Sending(_) => Some(super::DayReader::Send),
        View::End { .. } => Some(super::DayReader::End),
        View::Start(_) | View::CheckStart => Some(super::DayReader::Start),
        _ => None,
    };
    let cfg = match view {
        View::Grading(cfg) | View::Sending(cfg) | View::End { cfg: Some(cfg), .. } => *cfg,
        _ => read_cfg()?,
    };
    let cfg_days = cfg.inputs.days;
    // Unread terms hand over here, before any write. Never an empty list.
    let (terms, _) = ctx.scan_terms()?;
    let repo = crate::steps::rust21::repo();
    let mut today = given.map_or_else(|| DayPlan::new(wall), |day| *day);
    // Every view reads the due dates accepted by the day plan.
    today.python_due = true;
    today.remote_calendars |= remote;
    if checking {
        today.calendar_read = meetings::CalendarRead::Check;
    } else if watch || startup {
        today.calendar_snapshot = snapshot.cloned();
        today.calendar_read = meetings::CalendarRead::WatchPlan;
    }
    today.refresh_outlook = calendars;
    today.outlook_refresh_started = refresh_started.clone();
    today.calendar_checks_only = checks_only;
    today.calendar_links = links;
    if web {
        today.interview_loops = repo
            .as_deref()
            .map(|repo| careerbrew_web::jobs_views::planning_loops(&context, repo));
    }
    let historical = requested.filter(|day| day.to_string() != today.day.to_string());
    let other_clock = match historical {
        Some(day) => {
            let at = day.and_hms_micro_opt(23, 59, 59, 999_999)?;
            let mut clock = DayPlan::new(at.and_utc().timestamp_micros());
            clock.python_due = true;
            clock.remote_calendars = remote;
            clock.refresh_outlook = calendars;
            clock.outlook_refresh_started = refresh_started;
            Some(clock)
        }
        None => None,
    };
    let report_clock = other_clock.as_ref().unwrap_or(&today);
    let day = report_clock.day.0;
    let load_home = |day| {
        log_home_inputs(
            root,
            day,
            calendars || today.remote_calendars,
            web,
            reader,
            also,
        )
    };
    let log_home = load_home(report_clock.day)?;
    // Both hand-overs come before the plan, which may fetch a calendar.
    let questions = log_home.questions.as_deref()?;
    let today_home = if historical.is_some() {
        Some(load_home(today.day)?)
    } else {
        None
    };
    let now = careerbrew_teacher::now_local(root);
    let load_plan = |clock: &DayPlan, files, inputs| {
        careerbrew_day::loader::planner_with_sources(
            root,
            repo.as_deref(),
            &store,
            clock,
            files,
            inputs,
            &now,
        )
    };
    let (planner, sources) = load_plan(report_clock, log_home.files, cfg.inputs)?;
    let mut notes = match sources {
        Some(file) if web => {
            careerbrew_web::focus_views::day_housekeeping_in(&context, &now, &file)?
        }
        Some(file) => housekeeping(&file, now, tracked_urls(ctx))?,
        None => Vec::new(),
    };
    // Python's log names no checks from a list that cannot be read.
    let checked = NaiveDate::parse_from_str(&report_clock.day.to_string(), "%Y-%m-%d").ok()?;
    let due = careerbrew_projects::checks::due(root, checked).unwrap_or_default();
    notes.extend(due.iter().map(careerbrew_projects::checks::due_line));
    let other_focus;
    let (focus_planner, focus_home) = if let Some(today_home) = today_home {
        let (today_plan, _) = load_plan(&today, today_home.files, read_cfg()?.inputs)?;
        other_focus = (today_plan, today_home);
        (&other_focus.0, &other_focus.1)
    } else {
        (&planner, &log_home)
    };
    if root.join(PROJECTS).exists() && !week_gates_read(&ctx.root, &today, focus_planner) {
        return None;
    }
    let parts = focus_parts(root, focus_planner, &today, focus_home)?;

    let date = NaiveDate::parse_from_str(&report_clock.day.to_string(), "%Y-%m-%d").ok()?;
    let ahead = (1..=7).find(|n| planner.inputs.workday(day + n))?;
    let tomorrow = date.checked_add_signed(chrono::Duration::days(ahead))?;
    let week = planner.week(day, report_clock.now, ahead + 1);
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
    let originals = Default::default();
    let mut stored_tasks;
    let tasks = if let Some(rows) = today.task_rows.as_deref() {
        rows
    } else {
        stored_tasks = priorities::load(root).ok()?;
        // Log details read the task rows again, separately from the planner.
        if watch && !stored_tasks.is_empty() {
            let saved = plan::saved_tasks(root, &store)?;
            plan::saved_texts(&saved)?.read_dues(&mut stored_tasks);
        }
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
    // Python drops the advice when the focus page fails on a task's links.
    // It fails after the plan row and before the Today row.
    let focus_page = tasks.iter().all(links_read);
    // Python's focus page stops on reading such a plan, before any row. It
    // reads it only in free work time: not around a meeting or after hours.
    let free = matches!(
        focus_planner.moment(today.day.0, today.now),
        plan::Moment::Free(window) if window > 0
    );
    let skip_focus = (watch && !focus_planner.inputs.workday(today.day.0))
        || (free && matches!(focus_home.plan, Plan::Unusable));
    let advice = if focus_page && !skip_focus {
        parts.advice()
    } else {
        Vec::new()
    };
    let path = root.join(format!("day/log-{}.md", report_clock.day));
    let mut sources = log_build::Sources {
        day: date,
        tomorrow,
        rows: &[],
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
        questions,
        advice: &advice,
        zone: careerbrew_tutor::local_zone(root),
        terms: &terms,
    };
    let reads = week_reads(focus_planner, &today)?;
    // Check the plan and feed before either lock can create a folder or file.
    // Only the result-dependent part needs the locked rows.
    let preview = if log && !checking {
        Some(log_build::build(&sources).ok()?)
    } else {
        None
    };
    // A dated request must keep a log another writer saved while we built it.
    let lock = if log && !checking {
        match careerbrew_vault::lock::acquire_parent(&path) {
            Ok(lock) => Some(lock),
            Err(error) => {
                *why = crate::steps::unowned::os_error_name(&error);
                return Some(None);
            }
        }
    } else {
        None
    };
    // Read after waiting for the log. Hold the result writers' lock through
    // both replacement and timestamp-only acknowledgement of a pivot.
    let _results_lock = if watch && !checking {
        use careerbrew_vault::lock::{acquire_exact, lock_path};
        match acquire_exact(&lock_path(&root.join(results::relative(date)))) {
            Ok(guard) => Some(guard),
            Err(error) => {
                *why = crate::steps::unowned::os_error_name(&error);
                return Some(None);
            }
        }
    } else {
        None
    };
    let rows = results::load(root, date).ok()?;
    sources.rows = &rows;
    let loaded;
    if !rows.is_empty()
        && !log_parts::matching_notes(&log_build::work_rows(&sources).ok()?, events)
            .ok()?
            .is_empty()
    {
        if root.join("work/feed/originals.jsonl").is_symlink() {
            return crate::steps::rust15::linked_input();
        }
        loaded = careerbrew_feed::feed::originals(root).ok()?;
        sources.originals = &loaded;
    }
    let built = match preview {
        Some(built) if rows.is_empty() => built,
        _ => log_build::build(&sources).ok()?,
    };
    let text = log_view::render(&log_build::log_day(&built));
    let work_days = cfg_days;
    let (ladder, level) = planner.inputs.promotion_target();
    let mut saved = Saved {
        day: built,
        text,
        kept: false,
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
    let items = i64::try_from(done_count(&saved.day)).ok()?;
    if requested.is_some() {
        use careerbrew_vault::atomic::StoreError;
        match store.read_text_nofollow(&path, false) {
            Ok(text) => {
                saved.text = text;
                saved.kept = true;
                let checked = check(&saved)?;
                return Some(Some((saved, checked)));
            }
            Err(StoreError::Io(error)) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Some(None),
        }
    }
    let checked = check(&saved)?;

    // The writes and event rows, in Python's order: the week plan reads the
    // calendar each day, then the focus build, then the log.
    let calendar = &focus_planner.inputs.calendar;
    calendar_errors_on(ctx, &planner.inputs.calendar, day..=day + ahead);
    let locked = lock.is_some();
    let mut focus_failed = "";
    let focused = if skip_focus {
        Some(())
    } else {
        focus_writes(
            ctx,
            &store,
            &today,
            calendar,
            &parts,
            locked,
            focus_page,
            &mut focus_failed,
        )
    };
    if focused.is_none() {
        // As Python: a focus plan that cannot be saved drops the advice, not
        // the log. Another session's plan still stops the save.
        if focus_failed.is_empty() {
            return Some(None);
        }
        saved.day["advice"] = Value::Array(Vec::new());
        saved.text = log_view::render(&log_build::log_day(&saved.day));
    }
    let written = store
        .write_text_if_changed(&path, &saved.text)
        .map_err(|error| *why = crate::steps::unowned::store_error_name(&error))
        .ok();
    if written.is_none() {
        return Some(None);
    }
    // A pivot can advance the results file without changing the rendered
    // text. Acknowledge this rebuild under the log lock so idle turns skip it.
    if watch && written == Some(false) {
        use std::os::unix::fs::OpenOptionsExt;
        if let Err(error) = std::fs::File::options()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(&path)
            .and_then(|file| file.set_modified(std::time::SystemTime::now()))
        {
            *why = crate::steps::unowned::os_error_name(&error);
            return Some(None);
        }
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
    plan::is_workday(days, (date - NaiveDate::default()).num_days())
}

/// `priorities.links`: a text or a mapping for each link.
fn links_read(task: &Value) -> bool {
    match task.get("links") {
        Some(Value::Array(links)) => links
            .iter()
            .all(|link| link.is_string() || link.is_object()),
        Some(Value::Number(number)) => number.as_f64() == Some(0.0),
        Some(Value::Bool(set)) => !set,
        _ => true,
    }
}
