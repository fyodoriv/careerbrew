//! `GET /api/week`, `GET /api/focus` and the planner's Dashboard blocks
//! (#1256): `server.week` and `focus.Build`, from `careerbrew_day`.
//!
//! The view returns None for any input it does not read as Python does, and
//! the front then forwards the request. Subscription failures stay in the
//! plan so the reader can see the other calendars. Every input is checked before
//! the first write (the `work/` and `day/` folders).

use crate::json::{self, J};
use crate::{focus_views, server, tutor_views, work_views};
use careerbrew_day::focus::{self, Item};
use careerbrew_day::loader::{self, DayPlan, Files, GOALS, PROJECTS};
use careerbrew_day::planner::{self, Inputs, Moment, Planner, WeekDay, WeekKind};
use careerbrew_policy::text;
use careerbrew_vault::canon::Canon;
use careerbrew_vault::transfer::Context;
use chrono::{DateTime, FixedOffset};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;

/// `priorities.LABEL_MAX` and `URL_MAX`.
const LINK_MAX: [(&str, usize); 2] = [("label", 80), ("url", 300)];

/// The focus blocks that need the planner. Only `now` writes a plan.
pub const BLOCKS: [&str; 5] = ["now", "today", "week", "month", "tomorrow"];

/// A built block's body, and the `(blocks, meetings)` of the Today build it
/// used, for the `day.plan` row.
pub struct Block {
    pub body: J,
    pub plan: Option<(usize, usize)>,
}

/// One horizon item with its project, links and why (`_with_projects`).
fn horizon_item(item: &Item, planner: &Planner, labels: &Labels) -> Option<J> {
    let mut row = vec![
        ("title", json::s(&item.title)),
        ("why", json::s(&item.why)),
        ("ref", json::s(&item.id)),
    ];
    labels.add(&mut row, planner, &item.id)?;
    Some(json::obj(row))
}

/// `focus.Build(at).block(id)` for one of `BLOCKS`, or None to forward.
pub fn block(ctx: &Context, dist: &Path, id: &str, at: DateTime<FixedOffset>) -> Option<Block> {
    request_block(
        ctx,
        Request {
            dist,
            rebuild: None,
        },
        id,
        at,
    )
}

pub(crate) fn request_block(
    ctx: &Context,
    request: Request<'_, '_>,
    id: &str,
    at: DateTime<FixedOffset>,
) -> Option<Block> {
    // Python's week plan covers 7 days. Tomorrow reads an eighth when the next
    // workday is a week away.
    let days = if id == "tomorrow" { 8 } else { 7 };
    // A plan that `now` builds prints offsets, as the week does.
    if id == "now" {
        schedule_times_ok(ctx, &at, 1)?;
    }
    let loaded = if id == "week" {
        load_week(ctx, request, &at, days)?
    } else {
        load(ctx, request, &at, days)?
    };
    let labels = Labels::load(&ctx.root, &loaded.planner)?;
    let (planner, now) = (&loaded.planner, loaded.day_plan.now);
    let mut out = vec![
        ("id", json::s(id)),
        ("at", json::s(at.format("%Y-%m-%dT%H:%M%:z").to_string())),
    ];
    let mut plan = None;
    if id == "now" {
        out.push(("horizon", right_now(ctx, &loaded, &labels, &at)?));
        return Some(Block {
            body: json::obj(out),
            plan,
        });
    }
    if id == "tomorrow" {
        out.push(("tomorrow", tomorrow(planner, now, &labels)?));
    } else {
        let horizons = focus::planned(planner, now)?;
        out.push(("horizon", planned_horizon(id, &horizons, &loaded, &labels)?));
        let day = loaded.day_plan.day.0;
        plan = Some((horizons.today_n, planner.inputs.calendar.day(day).len()));
    }
    work_views::make_dirs(ctx, &["work", "day"])?;
    Some(Block {
        body: json::obj(out),
        plan,
    })
}

/// The `tomorrow` object of the Dashboard.
fn tomorrow(planner: &Planner, now: i64, labels: &Labels) -> Option<J> {
    let next = focus::tomorrow(planner, now)?;
    let mut items = Vec::new();
    for (task, title, start, end) in &next.items {
        let project = planner.inputs.projects.get(task);
        let mut row = vec![
            ("title", json::s(title)),
            ("project", project.map_or(J::Null, json::s)),
            ("start", json::s(start)),
            ("end", json::s(end)),
            ("ref", json::s(task)),
        ];
        labels.add(&mut row, planner, task)?;
        items.push(json::obj(row));
    }
    Some(json::obj(vec![
        ("day", json::s(planner::iso_day(next.day))),
        ("items", J::List(items)),
        ("empty", json::s(next.empty)),
    ]))
}

/// The `today`, `week` or `month` horizon of one build.
fn planned_horizon(
    id: &str,
    horizons: &focus::Horizons,
    loaded: &Loaded,
    labels: &Labels,
) -> Option<J> {
    let planner = &loaded.planner;
    let (label, items, empty) = match id {
        "today" => (
            "Today",
            &horizons.today,
            "Add a task with hours (Week view) and today gets a time-blocked plan.",
        ),
        "week" => (
            "This week",
            &horizons.week,
            "Nothing beyond today fits this week: add tasks with due dates.",
        ),
        "month" => (
            "This month",
            &horizons.month,
            "No task is due within 31 days or bigger than a day.",
        ),
        _ => return None,
    };
    let empty = if items.is_empty() { empty } else { "" };
    let items = items
        .iter()
        .map(|item| horizon_item(item, planner, labels))
        .collect::<Option<Vec<_>>>()?;
    let mut row = vec![
        ("id", json::s(id)),
        ("label", json::s(label)),
        ("items", J::List(items)),
        ("empty", json::s(empty)),
    ];
    if id == "week" {
        add_repairs(&mut row, loaded, 7, false);
    }
    Some(json::obj(row))
}

fn add_repairs(row: &mut Vec<(&str, J)>, loaded: &Loaded, days: i64, explain_limits: bool) {
    let mut notes = careerbrew_day::page::week_repairs(
        &loaded.planner.inputs.calendar,
        loaded.day_plan.day.0,
        days,
    );
    if explain_limits {
        notes
            .push("careerbrew could not read a calendar, so it cannot say which tasks fit.".into());
    }
    if !notes.is_empty() {
        row.push((
            "calendar_errors",
            J::List(notes.into_iter().map(json::s).collect()),
        ));
    }
}

/// `server.focus()`, which is `focus.build()`: every Dashboard block at one
/// time. The build is its own, so each plan it computes logs `day.plan`.
pub fn all(ctx: &Context, dist: &Path) -> Option<J> {
    request_all(
        ctx,
        Request {
            dist,
            rebuild: None,
        },
    )
}

pub(crate) fn request_all(ctx: &Context, request: Request<'_, '_>) -> Option<J> {
    let at = focus_views::clock(ctx)?;
    schedule_times_ok(ctx, &at, 1)?;
    // The planner refuses before it writes. Tomorrow reads an eighth day when
    // the next workday is a week away.
    let loaded = load_week(ctx, request, &at, 8)?;
    // These two can make `work/`, so they come after the planner's refusals.
    let stale = focus_views::stale(ctx, &at)?;
    let mut ladder_horizons = Vec::new();
    let mut ladder = Vec::new();
    let assessment = Default::default();
    for id in ["quarter", "year", "company"] {
        // The horizon, then `ladder` and `company_ladder`.
        let mut parts = focus_views::ladder_block(ctx, id, &at, &assessment)?.into_iter();
        ladder_horizons.push(parts.next()?.1);
        ladder = parts.collect();
    }
    let labels = Labels::load(&ctx.root, &loaded.planner)?;
    let (planner, now) = (&loaded.planner, loaded.day_plan.now);
    let next = tomorrow(planner, now, &labels)?;
    let planned = focus::planned(planner, now)?;
    let mut rows = Vec::new();
    for id in ["today", "week", "month"] {
        rows.push(planned_horizon(id, &planned, &loaded, &labels)?);
    }
    // Python's order: the plan `now` keeps and logs, then the Today build.
    let mut horizons = vec![right_now(ctx, &loaded, &labels, &at)?];
    let day = loaded.day_plan.day.0;
    plan_event(ctx, planned.today_n, planner.inputs.calendar.day(day).len());
    work_views::make_dirs(ctx, &["work", "day"])?;
    horizons.extend(rows);
    horizons.extend(ladder_horizons);
    let mut out = vec![("at", json::s(at.format("%Y-%m-%dT%H:%M%:z").to_string()))];
    out.extend(ladder);
    out.push(("stale", stale));
    out.push(("horizons", J::List(horizons)));
    out.push(("tomorrow", next));
    Some(json::obj(out))
}

/// The `day.plan` row of one build.
pub(crate) fn plan_event(ctx: &Context, tasks: usize, meetings: usize) {
    server::emit(
        &ctx.root,
        "day.plan",
        vec![
            ("status", Canon::Str("ok".into())),
            ("tasks", Canon::Int(tasks.into())),
            ("meetings", Canon::Int(meetings.into())),
        ],
    );
}

/// Today's saved plan as `next_step` reads it: None to build one. An error
/// for a file Python reads another way.
fn saved_plan(ctx: &Context, path: &Path) -> Result<Option<Canon>, ()> {
    match ctx.store().read_json(path, Canon::Null, false) {
        Ok(Canon::Null) => Ok(None),
        Ok(Canon::Map(pairs)) => Ok((!pairs.is_empty()).then_some(Canon::Map(pairs))),
        _ => Err(()),
    }
}

/// The "Right now" horizon. It makes the folders Python's `next_step` makes
/// and keeps the plan it builds; every refusal comes before them.
fn right_now(
    ctx: &Context,
    loaded: &Loaded,
    labels: &Labels,
    at: &DateTime<FixedOffset>,
) -> Option<J> {
    let (root, planner) = (&ctx.root, &loaded.planner);
    let (day, now) = (loaded.day_plan.day, loaded.day_plan.now);
    let path = root.join(format!("day/plan-{day}.json"));
    // In a meeting and after work `next_step` does not read the plan file.
    let saved = if matches!(planner.moment(day.0, now), Moment::Free(window) if window > 0) {
        saved_plan(ctx, &path).ok()?
    } else {
        None
    };
    let step = focus::now_step(planner, now, at, saved.as_ref(), &|wall| {
        plan_wall_time(root, wall)
    })?;
    let mut asks_folder = false;
    let item = match step.item {
        Some(item) => item,
        None => {
            let results = crate::today_view::rows(ctx, &day.to_string())?;
            let window = step.window?;
            let advice = crate::today_view::advice(ctx, &results, *at, window, step.ask_window)?;
            asks_folder = advice.read_feed;
            advice.horizon(window)
        }
    };
    let mut row = vec![
        ("title", json::s(&item.title)),
        ("why", json::s(&item.why)),
        ("ref", item.id.as_ref().map_or(J::Null, json::s)),
    ];
    if let Some(id) = &item.id {
        labels.add(&mut row, planner, id)?;
    }
    work_views::make_dirs(ctx, &["work"])?;
    if step.window.is_some() {
        work_views::make_dirs(ctx, &["day"])?;
    }
    if asks_folder {
        work_views::make_dirs(ctx, &["work/feed"])?;
    }
    if let Some((canon, tasks)) = &step.built {
        let canon =
            careerbrew_projects::checks::add_to_plan(canon.clone(), root, &day.to_string())?;
        ctx.store().write_json_if_changed(&path, &canon).ok()?;
        plan_event(ctx, *tasks, planner.inputs.calendar.day(day.0).len());
    }
    Some(json::obj(vec![
        ("id", json::s("now")),
        ("label", json::s("Right now")),
        ("items", J::List(vec![json::obj(row)])),
        ("empty", json::s("")),
    ]))
}

/// The first nonempty decoded value, as `parse_qs` selects it.
pub(crate) fn query_value(target: &str, field: &str) -> Option<Option<String>> {
    let query = target.split_once('?').map_or("", |(_, query)| query);
    let decode = |word: &str| crate::acts::unquote(&word.replace('+', " "));
    query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .find_map(|(key, value)| {
            (decode(key).as_deref() == Some(field) && !value.is_empty()).then(|| decode(value))
        })
}

/// One word of a query as `parse_qs` decodes it: `+` is a space, `%XX` bytes
/// are UTF-8 with U+FFFD for bad ones, and other characters stay.
fn parse_qs_word(word: &str) -> String {
    fn flush(run: &mut Vec<u8>, out: &mut String) {
        let hex = |b: Option<&u8>| b.and_then(|&b| char::from(b).to_digit(16));
        let mut bytes = Vec::with_capacity(run.len());
        let mut i = 0;
        while i < run.len() {
            match (run[i], hex(run.get(i + 1)), hex(run.get(i + 2))) {
                (b'%', Some(hi), Some(lo)) => {
                    bytes.push((hi * 16 + lo) as u8);
                    i += 3;
                }
                (byte, ..) => {
                    bytes.push(byte);
                    i += 1;
                }
            }
        }
        out.push_str(&String::from_utf8_lossy(&bytes));
        run.clear();
    }
    let (mut run, mut out) = (Vec::new(), String::new());
    for c in word.chars() {
        match u8::try_from(c) {
            Ok(b'+') => run.push(b' '),
            Ok(b) if b.is_ascii() => run.push(b),
            _ => {
                flush(&mut run, &mut out);
                out.push(c);
            }
        }
    }
    flush(&mut run, &mut out);
    out
}

/// The day count, as `parse_qs` and Python's `int` read it, or Python's 400.
pub(crate) fn asked_days(target: &str, terms: &[String]) -> Option<Result<i64, String>> {
    let query = target.split_once('?').map_or("", |(_, query)| query);
    let value = query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .find(|(key, value)| parse_qs_word(key) == "days" && !value.is_empty());
    let Some((_, value)) = value else {
        return Some(Ok(7));
    };
    let value = parse_qs_word(value);
    let refuse = |message: String| {
        crate::acts::bad_request(&message)
            .err()
            .map(|(_, error)| Err(error))
    };
    // `int` strips whitespace, but not `\x1c` to `\x1f`.
    let raw = value.trim_matches(|c| text::is_space(c) && !('\x1c'..='\x1f').contains(&c));
    let body = text::ascii_digits(raw.strip_prefix(['+', '-']).unwrap_or(raw));
    let number = body
        .split('_')
        .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()));
    if !number {
        // `int` cuts the text it names at 200 characters.
        let named =
            careerbrew_policy::outputs::cut(&careerbrew_career::py::repr(&value), 200, terms);
        return refuse(format!("invalid literal for int() with base 10: {named}"));
    }
    let digits = body.replace('_', "");
    if digits.len() > 4300 {
        return refuse(format!(
            "Exceeds the limit (4300 digits) for integer string conversion: value has {} digits; use sys.set_int_max_str_digits() to increase the limit",
            digits.len()
        ));
    }
    if raw.starts_with('-') {
        return Some(Ok(1));
    }
    let digits = digits.trim_start_matches('0');
    let days = if digits.is_empty() {
        0
    } else {
        digits.parse::<i64>().unwrap_or(14)
    };
    Some(Ok(days.clamp(1, 14)))
}

/// The planner over this home, with the days it covers loaded.
pub(crate) struct Loaded {
    pub(crate) planner: Planner,
    pub(crate) day_plan: DayPlan,
}

/// The cache owns the mutex. Only this request can drop and restore its guard.
type Rebuild<'a, 'm> = (
    &'m std::sync::Mutex<()>,
    &'a mut Option<std::sync::MutexGuard<'m, ()>>,
);

pub(crate) struct Request<'a, 'm> {
    pub dist: &'a Path,
    pub rebuild: Option<Rebuild<'a, 'm>>,
}

/// Week readers can explain a failed source alongside the remaining plan.
fn load_week(
    ctx: &Context,
    request: Request<'_, '_>,
    at: &DateTime<FixedOffset>,
    days: i64,
) -> Option<Loaded> {
    load_with_lock(
        ctx,
        || tutor_views::repo(request.dist),
        at,
        days,
        true,
        request.rebuild,
    )
}

pub(crate) fn load(
    ctx: &Context,
    request: Request<'_, '_>,
    at: &DateTime<FixedOffset>,
    days: i64,
) -> Option<Loaded> {
    load_with_lock(
        ctx,
        || tutor_views::repo(request.dist),
        at,
        days,
        false,
        request.rebuild,
    )
}

/// `load` over a checkout the caller names. `notes` also serves a calendar
/// that gives an error note, for a caller that writes `work/` anyway.
pub(crate) fn load_at(
    ctx: &Context,
    checkout: impl FnOnce() -> Option<std::path::PathBuf>,
    at: &DateTime<FixedOffset>,
    days: i64,
    notes: bool,
) -> Option<Loaded> {
    load_with_lock(ctx, checkout, at, days, notes, None)
}

fn load_with_lock(
    ctx: &Context,
    checkout: impl FnOnce() -> Option<std::path::PathBuf>,
    at: &DateTime<FixedOffset>,
    days: i64,
    notes: bool,
    rebuild: Option<Rebuild<'_, '_>>,
) -> Option<Loaded> {
    let root = &ctx.root;
    // The planner's crates read the data folder of the environment.
    if Context::from_env().ok()?.root != *root
        || careerbrew_teacher::interview::extra_knowledge_named()
    {
        return None;
    }
    let store = ctx.store();
    careerbrew_setup::plugins::installed().ok()?;
    let settings = careerbrew_day::meetings::SubscriptionSettings::capture(&store, root)?;
    let cfg = loader::web_planner_settings(&store, root)?;
    // Python keeps a pin's own offset: it names the day, and it is printed on
    // the blocks that start now. Another offset is Python's.
    let zone = careerbrew_tutor::local_zone(root);
    if at.with_timezone(&zone).naive_local() != at.naive_local() {
        return None;
    }
    // A link to nowhere cannot be made. Refuse before the planner makes `work/`.
    let blocked = |name: &str| {
        let path = root.join(name);
        std::fs::symlink_metadata(&path).is_ok() && !path.is_dir()
    };
    if blocked("work") || blocked("day") {
        return None;
    }
    one_clock_today(ctx, at, &cfg.inputs)?;
    focus_views::plain_evidence(ctx)?;
    let mut day_plan = DayPlan::new(at.naive_local().and_utc().timestamp_micros());
    day_plan.days = days;
    day_plan.next_step = false;
    day_plan.calendar_notes = notes;
    day_plan.remote_calendars = true;
    day_plan.calendar_read = careerbrew_day::meetings::CalendarRead::Web;
    day_plan.python_due = true;
    let exists = |rel: &str| root.join(rel).try_exists().ok();
    let read_files = || {
        Some(Files {
            tasks: exists("work/tasks.yaml")?,
            metrics: exists("metrics.jsonl")?,
        })
    };
    if let Some(settings) = settings {
        let mut rebuild = rebuild;
        if let Some((_, guard)) = &mut rebuild {
            drop(guard.take());
        }
        let calendar =
            loader::subscription_calendar(root, &store, &day_plan, read_files()?, &cfg.inputs)?;
        if let Some((lock, guard)) = rebuild {
            *guard = Some(lock.lock().expect("response cache rebuild"));
        }
        settings.unchanged(&store, root)?;
        day_plan.calendar_snapshot = Some(calendar);
    }
    let files = read_files()?;
    // Only the planner decides whether to open goals. A first save can
    // finish between this setup and that read, so keep the checkout ready.
    let repo = checkout();
    day_plan.interview_loops = repo
        .as_deref()
        .map(|repo| crate::jobs_views::planning_loops(ctx, repo));
    #[cfg(test)]
    first_save::save_if_requested(ctx);
    let planner = loader::planner(
        root,
        repo.as_deref(),
        &store,
        &day_plan,
        files,
        cfg.inputs,
        at,
    )
    .or_else(|| {
        let reason = if repo.is_none() && root.join(GOALS).is_file() {
            "goals present without checkout"
        } else {
            "planner inputs unavailable"
        };
        eprintln!("careerbrew serve: focus plan failed ({reason})");
        None
    })?;
    if exists(PROJECTS)? && !loader::week_gates_read(root, &day_plan, &planner) {
        return None;
    }
    Some(Loaded { planner, day_plan })
}

/// Python counts the free time after a pin with its own offset in elapsed
/// minutes. After any other clock it counts wall-clock minutes, as the planner
/// here does. The two differ when the clocks change during today's working
/// hours, so that pin goes to Python.
fn one_clock_today(ctx: &Context, at: &DateTime<FixedOffset>, inputs: &Inputs) -> Option<()> {
    if careerbrew_vault::clock::aware().is_none() {
        return Some(());
    }
    let midnight = at.date_naive().and_hms_opt(0, 0, 0)?.and_utc();
    let offset = at.format("%:z").to_string();
    for minute in [inputs.start_min, inputs.end_min] {
        let wall = midnight.timestamp_micros() + minute * 60_000_000;
        if !loader::plan_time(&ctx.root, wall)?.ends_with(&offset) {
            return None;
        }
    }
    Some(())
}

pub(crate) type TaskContext = BTreeMap<String, (Vec<Value>, String)>;

pub(crate) fn read_task_context(root: &Path) -> Option<TaskContext> {
    let mut context = BTreeMap::new();
    let ctx = careerbrew_projects::context().ok()?;
    let terms = std::cell::LazyCell::new(|| careerbrew_setup::redaction::terms_for_print(root));
    for mut task in planner::display_rows(&planner::saved_tasks(root, &ctx.store())?) {
        // Match priorities.links on the display copy, counting characters, not bytes.
        if let Some(links) = task.get_mut("links").filter(|v| !v.is_null()) {
            for link in links.as_array_mut()? {
                if link.is_string() {
                    continue;
                }
                let fields = link.as_object_mut()?;
                for (key, max) in LINK_MAX {
                    if let Some(value) = fields.get_mut(key) {
                        let Value::String(text) = value else {
                            return None;
                        };
                        if text.chars().nth(max).is_some() {
                            *text =
                                careerbrew_policy::outputs::cut(text, max, terms.as_ref().ok()?);
                        }
                    }
                }
            }
        }
        let id = task.get("id")?.as_str()?.to_owned();
        let why = task.get("why").and_then(Value::as_str).unwrap_or_default();
        context.insert(
            id,
            (
                careerbrew_projects::priorities::links(&task),
                why.to_owned(),
            ),
        );
    }
    Some(context)
}

pub(crate) fn add_task_context(
    context: &TaskContext,
    block: &mut Vec<(&'static str, J)>,
    id: &str,
) -> Option<()> {
    let Some((links, why)) = context.get(id) else {
        return Some(());
    };
    let links = links
        .iter()
        .map(|link| {
            Some(json::obj(vec![
                ("label", json::s(link.get("label")?.as_str()?)),
                ("url", json::s(link.get("url")?.as_str()?)),
            ]))
        })
        .collect::<Option<Vec<_>>>()?;
    block.push(("links", J::List(links)));
    block.push(("task_why", json::s(why)));
    Some(())
}

/// Each task's title, and the `{links, task_why}` of `priorities.context`.
pub(crate) struct Labels {
    titles: BTreeMap<String, String>,
    context: TaskContext,
}

impl Labels {
    pub(crate) fn load(root: &Path, planner: &Planner) -> Option<Labels> {
        let context = read_task_context(root)?;
        let titles = planner
            .tasks
            .iter()
            .map(|t| (t.id.clone(), t.title.clone()))
            .collect();
        Some(Labels { titles, context })
    }

    pub(crate) fn title(&self, id: &str) -> String {
        self.titles.get(id).map_or(id, String::as_str).to_owned()
    }

    /// `_label_plan` on one schedule block: its project, links and why.
    pub(crate) fn add(
        &self,
        block: &mut Vec<(&'static str, J)>,
        planner: &Planner,
        id: &str,
    ) -> Option<()> {
        if let Some(project) = planner.inputs.projects.get(id) {
            // A block that already names a project keeps its place.
            match block.iter_mut().find(|(key, _)| *key == "project") {
                Some((_, value)) => *value = json::s(project),
                None => block.push(("project", json::s(project))),
            }
        }
        add_task_context(&self.context, block, id)
    }
}

/// Format a scheduled local minute with the same fold as Python zoneinfo.
pub(crate) fn plan_wall_time(root: &Path, wall: i64) -> Option<String> {
    let zone = careerbrew_tutor::local_zone(root);
    let naive = chrono::DateTime::from_timestamp_micros(wall)?.naive_utc();
    let at = careerbrew_career::when::attach(naive, zone);
    (at.offset().local_minus_utc() % 60 == 0).then(|| at.format("%Y-%m-%dT%H:%M%:z").to_string())
}

/// The meetings and schedule blocks of one planned day.
fn day_parts(root: &Path, loaded: &Loaded, labels: &Labels, day: &WeekDay) -> Option<(J, J)> {
    let time = |wall| plan_wall_time(root, wall);
    let meetings = loaded
        .planner
        .inputs
        .calendar
        .day(day.day)
        .iter()
        .map(|m| {
            json::obj(vec![
                ("start", json::s(&m.start_text)),
                ("end", json::s(&m.end_text)),
                ("title", json::s(&m.title)),
            ])
        })
        .collect();
    let mut schedule = Vec::new();
    for item in &day.items {
        let mut block = vec![
            ("task", json::s(&item.id)),
            ("title", json::s(&item.title)),
            ("start", json::s(time(item.start)?)),
            ("end", json::s(time(item.end)?)),
            ("carry_over", J::Bool(item.carry_over)),
            ("reason", json::s(&item.reason)),
        ];
        match &item.kind {
            WeekKind::Task => {}
            WeekKind::Gate(project) => {
                block.push(("gate", J::Bool(true)));
                block.push(("project", json::s(project)));
            }
            WeekKind::Goal => block.push(("goal", J::Bool(true))),
        }
        labels.add(&mut block, &loaded.planner, &item.id)?;
        schedule.push(json::obj(block));
    }
    Some((J::List(meetings), J::List(schedule)))
}

/// Check historical offset precision before the planner makes `work/`.
fn schedule_times_ok(ctx: &Context, at: &DateTime<FixedOffset>, days: i64) -> Option<()> {
    const DAY_MINUTES: i64 = 24 * 60;
    let inputs = loader::web_planner_settings(&ctx.store(), &ctx.root)?.inputs;
    let midnight = at.date_naive().and_hms_opt(0, 0, 0)?.and_utc();
    for day in 0..days {
        let minutes = (inputs.start_min..inputs.end_min).step_by(15);
        for minute in minutes.chain([inputs.end_min]) {
            let wall = midnight.timestamp_micros() + (day * DAY_MINUTES + minute) * 60_000_000;
            plan_wall_time(&ctx.root, wall)?;
        }
    }
    Some(())
}

/// The body of `GET /api/week`, or None to forward.
pub(crate) fn week(ctx: &Context, request: Request<'_, '_>, days: i64) -> Option<J> {
    let at = focus_views::clock(ctx)?;
    schedule_times_ok(ctx, &at, days)?;
    let loaded = load_week(ctx, request, &at, days)?;
    let labels = Labels::load(&ctx.root, &loaded.planner)?;
    let plan = loaded
        .planner
        .plan_week(loaded.day_plan.day.0, loaded.day_plan.now, days);
    let inputs = &loaded.planner.inputs;
    let calendar = &inputs.calendar;
    let mut out = Vec::new();
    for (i, day) in plan.days.iter().enumerate() {
        let (meetings, schedule) = day_parts(&ctx.root, &loaded, &labels, day)?;
        let date = planner::iso_day(day.day);
        let weekday = chrono::NaiveDate::parse_from_str(&date, "%Y-%m-%d")
            .ok()?
            .format("%a")
            .to_string();
        let last = i + 1 == plan.days.len();
        let unplaced: &[String] = if last { &plan.unplaced } else { &[] };
        let failed = calendar.incomplete_on(day.day);
        let unknown = failed && !calendar.readable_on(day.day);
        let mut row = vec![
            ("day", json::s(date)),
            ("weekday", json::s(weekday)),
            ("workday", J::Bool(day.workday)),
            ("meetings", meetings),
            ("schedule", schedule),
            (
                "free_minutes",
                if unknown { J::Null } else { J::Int(day.free) },
            ),
            ("unplaced", J::List(unplaced.iter().map(json::s).collect())),
            ("calendar_connected", J::Bool(calendar.connected)),
        ];
        if unknown && day.workday {
            let clock = |m: i64| format!("{:02}:{:02}", m / 60, m % 60);
            row.push((
                "work_hours",
                json::s(format!(
                    "{}–{}",
                    clock(inputs.start_min),
                    clock(inputs.end_min)
                )),
            ));
        } else if failed && !unknown {
            row.push(("free_minutes_at_most", J::Bool(true)));
        }
        if let Some(limit) = plan.day_focus.filter(|_| last) {
            let big = plan
                .too_big
                .iter()
                .map(|(id, minutes)| {
                    json::obj(vec![
                        ("task", json::s(id)),
                        ("minutes", J::Int(*minutes)),
                        ("title", json::s(labels.title(id))),
                    ])
                })
                .collect();
            row.push(("too_big", J::List(big)));
            row.push(("day_focus_minutes", J::Int(limit)));
        }
        let titles = unplaced
            .iter()
            .map(|id| json::s(labels.title(id)))
            .collect();
        row.push(("unplaced_titles", J::List(titles)));
        out.push(json::obj(row));
    }
    // Python's carry-over lookup makes `day/`.
    work_views::make_dirs(ctx, &["work", "day"])?;
    let mut answer = vec![("days", J::List(out))];
    add_repairs(&mut answer, &loaded, days, plan.day_focus.is_none());
    Some(json::obj(answer))
}

#[cfg(test)]
mod asked_days_tests {
    use super::asked_days;

    #[test]
    fn invalid_days_keep_a_short_private_term() {
        let error = asked_days("/api/week?days=Zorblatt", &["Zorblatt".into()])
            .unwrap()
            .unwrap_err();
        assert!(error.ends_with("base 10: 'Zorblatt'"), "{error}");
    }

    #[test]
    fn invalid_days_hide_the_term_before_repr_is_cut() {
        let target = format!("/api/week?days={}+Zorblatt", "q".repeat(194));
        let error = asked_days(&target, &["Zorblatt".into()])
            .unwrap()
            .unwrap_err();
        assert!(error.contains("qqqq") && !error.contains("Zorb"));
    }

    /// Catches a day count that Python reads and native hands over, and a
    /// refusal in other words than Python's.
    #[test]
    fn asked_days_reads_every_value_as_python_does() {
        let days = |query: &str| asked_days(&format!("/api/week?{query}"), &[]).unwrap();
        for (query, want) in [
            ("", 7),
            ("days=", 7),
            ("days=%D9%A3", 3),
            ("days=%C2%A05", 5),
            ("days=+1_0+", 10),
            ("days=-99999999999999999999", 1),
            ("days=99999999999999999999", 14),
            ("days=000", 1),
        ] {
            assert_eq!(days(query), Ok(want), "{query}");
        }
        let long = "1".repeat(4301);
        for (query, words) in [
            ("days=%FF", "base 10: '\u{fffd}'"),
            ("days=%1C5", "base 10: '\\x1c5'"),
            ("days=1__0", "base 10: '1__0'"),
            (&format!("days={long}"), "value has 4301 digits"),
            (&format!("days={long}x"), "invalid literal for int()"),
        ] {
            let message = days(query).unwrap_err();
            assert!(message.contains(words), "{words}: {message}");
        }
    }
}

#[cfg(test)]
mod first_save {
    use super::{Context, GOALS};
    use crate::http::Request;
    use crate::server::{Outcome, State};
    use std::{cell::Cell, fs, path::PathBuf};

    thread_local! {
        static SAVE: Cell<bool> = const { Cell::new(false) };
    }

    fn checkout() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .canonicalize()
            .unwrap()
    }

    // Finish the first Goals edit after the view has chosen its dependencies
    // and before the day planner opens the saved queue.
    pub(super) fn save_if_requested(ctx: &Context) {
        if SAVE.replace(false) {
            assert!(!ctx.root.join(GOALS).exists());
            let body = serde_json::json!({"queue":[]});
            crate::goals_act::post(ctx, checkout(), body.as_object().unwrap())
                .expect("Goals edit was forwarded")
                .expect("first Goals edit failed");
            assert!(ctx.root.join(GOALS).is_file());
        }
    }

    #[test]
    #[ignore = "runs in an isolated home in the next test"]
    fn week_child() {
        let ctx = Context::from_env().unwrap();
        let state = State::new(
            ctx,
            8765,
            Some("synthetic".into()),
            checkout().join("web/dist"),
        );
        let request = Request {
            method: "GET".into(),
            target: "/api/focus/week".into(),
            headers: vec![
                ("Host".into(), "127.0.0.1:8765".into()),
                ("X-Careerbrew-Token".into(), "synthetic".into()),
            ],
            http09: false,
        };
        SAVE.set(true);
        let response = state.handle(&request, b"");
        assert!(!SAVE.get(), "week request never reached the planner");
        let Outcome::Answer(answer) = response else {
            panic!("week request forwarded after first save")
        };
        assert_eq!(answer.status, 200);
        let body: serde_json::Value = serde_json::from_slice(&answer.body).unwrap();
        assert_eq!(body["id"], "week");
        assert!(body["horizon"].is_object());
    }

    #[test]
    fn week_survives_first_goals_save() {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join("data");
        fs::create_dir(&data).unwrap();
        fs::write(data.join(".plaintext"), "").unwrap();
        fs::write(
            data.join("settings.yaml"),
            "timezone: America/Toronto\nwork_start: '09:00'\nwork_end: '17:00'\n",
        )
        .unwrap();
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "plan_views::first_save::week_child",
                "--ignored",
                "--nocapture",
            ])
            .env_clear()
            .env("HOME", tmp.path())
            .env("CAREERBREW_HOME", data)
            .env("CAREERBREW_KEY_FILE", tmp.path().join("key"))
            .env("CAREERBREW_NOW", "2026-11-20T09:20")
            .env("CAREERBREW_EVENTS", "off")
            .env("DO_NOT_TRACK", "1")
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success() && text.contains("1 passed"),
            "{text}{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}
