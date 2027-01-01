//! What the planner reads from a data folder: the clock, the planner's
//! `settings.yaml` keys, the calendar, prep gates, study blocks and tasks, as
//! `day/planner.py` loads them. Each loader answers None for an input this
//! port does not serve, so the caller hands over to Python before it writes.

use crate::meetings;
use crate::planner::{self as plan, DAY_US};
use careerbrew_vault::canon::Canon;
use careerbrew_vault::store::Store;
use chrono::{DateTime, FixedOffset, NaiveDateTime, Offset, TimeZone, Utc};
use chrono_tz::Tz;
use std::path::Path;

/// `calendar.now()` as local wall-clock microseconds since the epoch, from
/// the caller's `CAREERBREW_NOW` and local zone. None when the pin is a form
/// this port does not serve, or names no time on that clock.
pub fn local_now(pin: Option<&str>, zone: Tz) -> Option<i64> {
    let Some(pin) = pin else {
        let at = Utc::now().with_timezone(&zone);
        return Some(at.naive_local().and_utc().timestamp_micros());
    };
    if let Some((clock, offset)) = split_offset(pin) {
        return zoned(clock, offset, zone);
    }
    if !plain_pin(pin) {
        return None;
    }
    let naive = NaiveDateTime::parse_from_str(pin, "%Y-%m-%dT%H:%M:%S")
        .or_else(|_| NaiveDateTime::parse_from_str(pin, "%Y-%m-%dT%H:%M"))
        .ok()?;
    // A time that a clock change skips is Python's.
    zone.from_local_datetime(&naive).earliest()?;
    Some(naive.and_utc().timestamp_micros())
}

/// A final `+HH:MM` or `-HH:MM`, in seconds east of UTC.
fn split_offset(pin: &str) -> Option<(&str, i32)> {
    let cut = pin.len().checked_sub(6)?;
    let (clock, tail) = (pin.get(..cut)?, pin.get(cut..)?.as_bytes());
    let sign = match tail[0] {
        b'+' => 1,
        b'-' => -1,
        _ => return None,
    };
    let two = |at: usize| {
        let pair = &tail[at..at + 2];
        let digits = pair.iter().all(u8::is_ascii_digit);
        digits.then(|| i32::from(pair[0] - b'0') * 10 + i32::from(pair[1] - b'0'))
    };
    let (hours, minutes) = (two(1)?, two(4)?);
    (tail[3] == b':' && minutes < 60).then(|| (clock, sign * (hours * 3600 + minutes * 60)))
}

/// A pin with an offset reads as its plain time only when the zone has that
/// offset for the whole day. Python keeps the pin's offset, so any other
/// case would give other times (#2111).
fn zoned(clock: &str, offset: i32, zone: Tz) -> Option<i64> {
    if !plain_pin(clock) {
        return None;
    }
    let wall = local_now(Some(clock), zone)?;
    let date = clock.get(..10)?.parse::<chrono::NaiveDate>().ok()?;
    for (hour, minute) in [(0, 0), (23, 59)] {
        let edge = zone.from_local_datetime(&date.and_hms_opt(hour, minute, 0)?);
        if edge.earliest()?.offset().fix().local_minus_utc() != offset {
            return None;
        }
    }
    Some(wall)
}

/// `YYYY-MM-DDTHH:MM[:SS]` with no offset: a form both Python's
/// `fromisoformat` and `careerbrew_teacher::now_local` read alike.
fn plain_pin(pin: &str) -> bool {
    let b = pin.as_bytes();
    let digits =
        |from: usize, to: usize| (from..to).all(|i| b.get(i).is_some_and(u8::is_ascii_digit));
    let head = b.len() >= 16
        && digits(0, 4)
        && b[4] == b'-'
        && digits(5, 7)
        && b[7] == b'-'
        && digits(8, 10)
        && b[10] == b'T'
        && digits(11, 13)
        && b[13] == b':'
        && digits(14, 16);
    if !head {
        return false;
    }
    let mut rest = &b[16..];
    if rest.first() == Some(&b':') {
        if rest.len() < 3 || !rest[1].is_ascii_digit() || !rest[2].is_ascii_digit() {
            return false;
        }
        rest = &rest[3..];
    }
    rest.is_empty()
}

/// A local day as days since 1970-01-01.
#[derive(Clone, Copy, PartialEq)]
pub struct Day(pub i64);

impl Day {
    pub fn plus(self, n: i64) -> Day {
        Day(self.0 + n)
    }
}

impl std::fmt::Display for Day {
    /// ISO `YYYY-MM-DD` (Howard Hinnant's `civil_from_days`).
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let z = self.0 + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        let y = yoe + era * 400 + i64::from(m <= 2);
        write!(f, "{y:04}-{m:02}-{d:02}")
    }
}

/// The state of today's saved plan file.
#[derive(Clone, PartialEq)]
pub enum Plan {
    Missing,
    /// A non-empty map: `next_step` reads it and builds none. It holds the
    /// task ids of its schedule.
    Kept(Vec<String>, Vec<Option<String>>),
    /// A plan that Python stops on when it reads it. The day log then gives
    /// no advice and leaves the file.
    Unusable,
}

/// One field of a JSON object.
pub fn field<'a>(fields: &'a [(Canon, Canon)], name: &str) -> Option<&'a Canon> {
    fields
        .iter()
        .find(|(k, _)| matches!(k, Canon::Str(k) if k == name))
        .map(|(_, v)| v)
}

/// What `settings.yaml` sets for these commands: the planner's work hours
/// and days, and the PM update's title, channel and address.
#[derive(Clone)]
pub struct Cfg {
    pub inputs: plan::Inputs,
    pub title: String,
    pub via: &'static str,
    pub email: String,
    pub slack: String,
    pub level: String,
    pub ladder: String,
}

/// Settings these commands never read (`config.DEFAULTS` keys outside the
/// planner, the day log and the PM update): any value is served.
const UNREAD: &[&str] = &[
    "work_wrap_minutes",
    // The card queue limits new cards. Study blocks use the goal's minutes.
    "cards_new_per_day",
    "jobs_weakest_first",
    "jobs_last_funnel",
    // Read by the inbox, the standup, the growth goal and the feed summary.
    "questions_per_day",
    "inbox_expire_done",
    "inbox_group_min",
    "standup_me",
    "growth_share_max",
    "review_teams",
    "one_to_one_predict",
    "one_to_one_prep",
    "one_to_one_week_page",
    "proofs_fetch_tickets",
    "review_status_reactions",
    "review_scope",
    "review_all_prs",
    "review_skip_unless_asked",
    "live_review_queue",
    "feed_ask_overdue_hours",
    "backup_targets",
    "backup_icloud",
    "serve_port",
    "web_cache_seconds",
    "web_token_max_days",
    "web_tab_cache",
    "web_server",
    "start_watch",
    "start_web",
    "watch_interval_s",
    "watch_weekends",
    "first_run_checklist",
    "run_pages",
    "metrics_share",
    "jobs_scan_daily",
    "daily_lesson",
    "telemetry_consent",
    // Not a `config.DEFAULTS` key: the old switch that only telemetry reads.
    "telemetry",
    "checkup_artifact_url",
    "pro_data_url",
    "feed_keep_days",
    "feed_tool_sources",
    "live_source_max_age_minutes",
    "live_open_links",
    "project_memory_sync",
    "stt_command",
    "stt_model",
    "notify_events",
    "notify_min_priority",
    "notify_quiet_hours",
    "notify_daily_cap",
    "notify_batch_minutes",
    "notify_snooze_minutes",
    "notify_backend",
    "standup_days",
    "standup_time",
    "standup_tz",
    "standup_window",
    "standup_minutes",
    "standup_proof_minutes",
    "standup_prep_minutes",
    "agent_quiet_minutes",
    "work_session_cap",
    "work_chat_limit",
    "work_daily_budget",
    "work_repair",
    "work_restart",
    "work_loop_min_seconds",
    "operator_sends_drafts",
    "work_plan_merge",
    "work_session_reopen",
    "work_weekly_maintenance",
    "pm_standup_draft",
    "coach_page_id",
    "coach_source_file",
    "coach_published_at",
    "indie_roots",
    "indie_repos",
    "indie_red_first",
    "indie_agent_time_command",
    "indie_session_model",
    "indie_session_effort",
    "work_claim_minutes",
    "agent_keep_days",
    "outlook_client_id",
    "outlook_tenant",
    "work_steps",
    "work_step_timeout",
    "work_slow_percent",
    "work_checkouts",
    "day_branch_return",
    "day_recommended_items",
    "day_install_recommended",
    "work_signin_probe",
];

/// A work hour as `planner._at` reads it, in minutes after midnight.
fn hhmm(text: &str) -> Option<i64> {
    let (h, m) = crate::watch::python_hour(text)?;
    Some(i64::from(h) * 60 + i64::from(m))
}

/// Reads `settings.yaml` as `config.get` and `planner.settings` do; None
/// refuses a setting this port does not serve or an odd value.
pub fn settings(store: &Store, root: &Path, wide: bool) -> Option<Cfg> {
    settings_with_schedule(store, root, wide, None, false)
}

/// Planner settings for authenticated web views.
pub fn web_settings(store: &Store, root: &Path) -> Option<Cfg> {
    settings(store, root, true)
}

/// Read planner settings with validated team schedule defaults. Local
/// values take precedence, in the same order as `workflow_settings`.
pub fn settings_with_schedule(
    store: &Store,
    root: &Path,
    wide: bool,
    layers: Option<careerbrew_setup::team_settings::Layers>,
    grading: bool,
) -> Option<Cfg> {
    planner_settings(store, root, wide, layers, grading, false, false)
}

/// Day planning reads the selected promotion target and schedule.
pub fn day_planning_settings(
    store: &Store,
    root: &Path,
    layers: Option<careerbrew_setup::team_settings::Layers>,
) -> Option<Cfg> {
    planner_settings(store, root, true, layers, false, true, false)
}

/// Effective schedule and ranking for Today, Week and the planner in Focus.
pub fn web_planner_settings(store: &Store, root: &Path) -> Option<Cfg> {
    let layers = careerbrew_career::strategy::team_layers(root)?;
    planner_settings(store, root, true, Some(layers), false, true, false)
}

/// Planner settings and draft title for the web day log.
pub fn web_log_settings(store: &Store, root: &Path) -> Option<Cfg> {
    let layers = careerbrew_career::strategy::team_layers(root)?;
    planner_settings(store, root, true, Some(layers), true, true, false)
}

/// The PM draft grades against the effective ladder and target level.
pub fn settings_for_end(
    store: &Store,
    root: &Path,
    layers: Option<careerbrew_setup::team_settings::Layers>,
) -> Option<Cfg> {
    planner_settings(store, root, true, layers, true, false, true)
}

fn planner_settings(
    store: &Store,
    root: &Path,
    wide: bool,
    layers: Option<careerbrew_setup::team_settings::Layers>,
    grading: bool,
    web: bool,
    day_end: bool,
) -> Option<Cfg> {
    let mut cfg = Cfg {
        inputs: plan::Inputs::default(),
        title: "Daily update".to_string(),
        via: "slack",
        email: String::new(),
        slack: String::new(),
        level: "senior".into(),
        ladder: "generic-swe".into(),
    };
    let mut pairs = match store
        .read_yaml(&root.join("settings.yaml"), Canon::Null, false)
        .ok()?
    {
        Canon::Null => Vec::new(),
        Canon::Map(pairs) => pairs,
        _ => return None,
    };
    for (key, (value, _)) in layers.into_iter().flatten() {
        if key == "work_wrap_minutes"
            || ((web || day_end)
                && (UNREAD.contains(&key.as_str())
                    || matches!(key.as_str(), "feed_ask_overdue_hours" | "standup_me")
                    || (key == "pm_report_title" && !grading)))
            || pairs
                .iter()
                .any(|(saved, _)| matches!(saved, Canon::Str(saved) if *saved == key))
        {
            continue;
        }
        if !(matches!(
            key.as_str(),
            "work_start" | "work_end" | "work_days" | "project_priority" | "ladder"
        ) || ((grading || web) && key == "target_level")
            || (grading && key == "pm_report_title"))
        {
            return None;
        }
        pairs.push((Canon::Str(key), value));
    }
    for (key, value) in &pairs {
        let Canon::Str(key) = key else {
            return None;
        };
        let text = move || match value {
            Canon::Str(s) => Some(s.as_str()),
            _ => None,
        };
        // These fields go through str() in the report or ladder reader.
        let display = || match value {
            Canon::Str(s) => Some(s.clone()),
            Canon::Int(n) => Some(n.to_string()),
            Canon::Float(n) => Some(careerbrew_projects::python_float(*n)),
            Canon::Bool(b) => Some(if *b { "True" } else { "False" }.to_owned()),
            Canon::Null => Some("None".to_owned()),
            _ => None,
        };
        match key.as_str() {
            "selected_team" if matches!(value, Canon::Str(_) | Canon::Null) => {}
            "work_start" => cfg.inputs.start_min = hhmm(text()?)?,
            "work_end" => cfg.inputs.end_min = hhmm(text()?)?,
            "work_days" => cfg.inputs.set_work_days(value)?,
            "ladder" => cfg.ladder = display()?,
            "target_level" => cfg.level = display()?,
            "pm_report_title" => cfg.title = display()?,
            "pm_send_via" => {
                cfg.via = match text()? {
                    "slack" => "slack",
                    "email" => "email",
                    _ => return None,
                }
            }
            "pm_email" => cfg.email = display()?,
            "timezone" if matches!(value, Canon::Null) => {}
            "pm_slack" | "timezone" if text() == Some("") => {}
            // A non-owner run never prints `pm_slack`; the zone is read
            // alike by `calendar.local_tz()` and the native clock.
            "pm_slack" if wide => cfg.slack = display()?,
            "timezone" if wide && zone_ok(text()?) => {}
            "project_priority" => {
                use serde_json::Value;
                // entries() iterates a scalar string one character at a time.
                let items = match value {
                    Canon::Str(s) => {
                        Value::Array(s.chars().map(|c| Value::String(c.to_string())).collect())
                    }
                    Canon::Null => Value::Array(Vec::new()),
                    Canon::List(items)
                        if items.iter().all(
                            |item| matches!(item, Canon::Str(s) if !s.contains(['\n', '\r'])),
                        ) =>
                    {
                        careerbrew_setup::value::from_canon(value)
                    }
                    _ => return None,
                };
                let entries = careerbrew_projects::project_priority::entries_from(&items);
                if !careerbrew_projects::project_priority::patterns_supported(&entries) {
                    return None;
                }
                cfg.inputs.project_priority = entries;
            }
            k if UNREAD.contains(&k) || k.starts_with("time_baseline_") => {}
            "selected_team" | "timezone" | "pm_slack" => return None,
            // workflow_settings keeps extra keys. Only readers of a key interpret it.
            _ => {}
        }
    }
    if web || day_end || cfg.ladder != "generic-swe" || cfg.level != "senior" {
        cfg.inputs.promotion = Some((cfg.ladder.clone(), cfg.level.clone()));
    }
    Some(cfg)
}

/// The files of the home that `planner` reads when they are there.
#[derive(Clone, Copy)]
pub struct Files {
    /// `work/tasks.yaml`.
    pub tasks: bool,
    /// `metrics.jsonl`.
    pub metrics: bool,
}

/// The `timezone` setting `calendar.local_tz()` reads the same way here:
/// empty (the machine's zone) or a zone name `chrono_tz` spells alike.
fn zone_ok(name: &str) -> bool {
    name.is_empty()
        || name
            .parse::<chrono_tz::Tz>()
            .is_ok_and(|tz| tz.name() == name)
}

/// A saved empty plan ends the search too.
pub fn prior_tasks(
    store: &Store,
    root: &Path,
    day: Day,
    inputs: &plan::Inputs,
) -> Option<std::collections::BTreeSet<String>> {
    for prior in inputs.previous_workdays(day.0) {
        let path = root.join(format!("day/plan-{}.json", Day(prior)));
        if path.try_exists().ok()? {
            let tasks = plan::load_carry(store, &path);
            // Preserve yesterday's error handling. An older damaged plan
            // must not prevent a fresh plan or hide an earlier valid one.
            if tasks.is_some() || prior == day.0 - 1 {
                return tasks;
            }
        }
    }
    Some(Default::default())
}

/// The planner inputs the home holds: the last plan and the ratios.
fn inputs(
    store: &Store,
    root: &Path,
    day: Day,
    files: Files,
    mut inputs: plan::Inputs,
) -> Option<plan::Inputs> {
    inputs.carry = prior_tasks(store, root, day, &inputs)?;
    if files.metrics {
        inputs.ratios = plan::load_ratios(store, root)?;
    }
    Some(inputs)
}

pub const PROJECTS: &str = "work/projects.yaml";

pub const GOALS: &str = "goals.yaml";

/// The teacher's providers that study blocks never reach.
struct Unserved;

impl careerbrew_teacher::seams::Runner for Unserved {
    fn run(&self, _: &serde_json::Value, _: &str) -> careerbrew_teacher::Result<serde_json::Value> {
        Err(unserved())
    }
    fn grade(
        &self,
        _: &serde_json::Value,
        _: &str,
        _: &serde_json::Value,
    ) -> careerbrew_teacher::Result<serde_json::Value> {
        Err(unserved())
    }
}

impl careerbrew_teacher::seams::Planner for Unserved {
    fn replan(&self) -> careerbrew_teacher::Result<serde_json::Value> {
        Err(unserved())
    }
}

fn unserved() -> careerbrew_teacher::TutorError {
    careerbrew_teacher::err("RuntimeError", "not served natively")
}

/// Refuses a goal file that `goals.study_blocks` could read otherwise.
fn plain_goals(root: &Path) -> Option<()> {
    use serde_json::Value;
    let store = careerbrew_vault::transfer::Context::from_env().ok()?;
    let saved = store
        .store()
        .read_yaml(&root.join(GOALS), Canon::Null, true)
        .ok()?;
    // As JSON a `.nan` is null, which would read as no value.
    if !finite_goals(&saved) {
        return None;
    }
    let data = careerbrew_setup::value::from_canon(&saved);
    // `goals.load`: an empty file holds no goals, and other keys are unread.
    if !crate::truthy(Some(&data)) {
        return Some(());
    }
    let data = data.as_object()?;
    let text = |v: &Value| v.as_str().is_some_and(|s| !s.contains('\n'));
    // `goals.load`: a file from before the queue holds one `upcoming` goal.
    let queue = match data.get("queue") {
        None | Some(Value::Null) => match data.get("upcoming") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Object(goal)) if goal.is_empty() => Vec::new(),
            Some(goal) => vec![goal.clone()],
        },
        // An empty text or mapping has no goals in Python either.
        Some(Value::String(text)) if text.is_empty() => Vec::new(),
        Some(Value::Object(map)) if map.is_empty() => Vec::new(),
        Some(queue) => queue.as_array()?.clone(),
    };
    for goal in &queue {
        let goal = goal.as_object()?;
        // `_current` may pick it, and an empty goal schedules nothing.
        if goal.is_empty() {
            continue;
        }
        // Python takes `kind` from the current goal, and an id of any type.
        // It stops on the values below that it cannot read.
        if !goal.contains_key("kind") {
            return None;
        }
        // A goal day prints the title. Python stops with none, and words
        // other values than text and whole numbers its own way.
        let dated = goal.get("date").is_some_and(|d| !d.is_null());
        let titled = goal
            .get("title")
            .is_some_and(|t| t.is_string() || t.is_i64() || t.is_u64());
        if dated && !titled {
            return None;
        }
        let ok = goal.iter().all(|(key, value)| match key.as_str() {
            _ if value.is_null() => true,
            "date" => value
                .as_str()
                .is_some_and(|d| d.len() == 10 && plan::due_days(d, 0).is_some()),
            // Topics written as one text stay with Python, which reads its letters.
            "topics" => value.as_array().is_some_and(|a| a.iter().all(text)),
            // `int(value or DEFAULT_MINUTES)`.
            // The block sizes multiply it, so a huge one stays with Python.
            "minutes_per_day" => {
                !crate::truthy(Some(value))
                    || value.is_boolean()
                    || value
                        .as_f64()
                        .or_else(|| {
                            careerbrew_projects::views::int_text(value.as_str()?).map(|m| m as f64)
                        })
                        .is_some_and(|m| m.abs() <= 1_000_000.0)
            }
            _ => true,
        });
        if !ok {
            return None;
        }
    }
    Some(())
}

/// No `.nan` and no `.inf` in the goal values that the study blocks read.
/// History rows and other fields are not read.
fn finite_goals(file: &careerbrew_vault::canon::Canon) -> bool {
    use careerbrew_vault::canon::Canon;
    let Canon::Map(pairs) = file else {
        return true;
    };
    let read = ["company", "date", "topics", "minutes_per_day"];
    let goal = |goal: &Canon| match goal {
        Canon::Map(fields) => fields.iter().all(|(key, value)| {
            !matches!(key, Canon::Str(k) if read.contains(&k.as_str())) || finite(value)
        }),
        _ => true,
    };
    pairs.iter().all(|(key, value)| match (key, value) {
        (Canon::Str(k), Canon::List(rows)) if k == "queue" => rows.iter().all(goal),
        (Canon::Str(k), _) if k == "upcoming" => goal(value),
        _ => true,
    })
}

/// No `.nan` and no `.inf` anywhere in the value.
fn finite(value: &careerbrew_vault::canon::Canon) -> bool {
    match value {
        Canon::Float(number) => number.is_finite(),
        Canon::List(items) => items.iter().all(finite),
        Canon::Map(pairs) => pairs.iter().all(|(_, v)| finite(v)),
        _ => true,
    }
}

/// `goals.study_blocks(day)` for the days of the week plan.
fn study_blocks(
    root: &Path,
    repo: &Path,
    day: i64,
    days: i64,
    queue: Option<&[serde_json::Value]>,
    loops: Option<std::rc::Rc<dyn careerbrew_teacher::seams::Loops>>,
) -> Option<Vec<(i64, Vec<plan::Gate>)>> {
    if queue.is_none() {
        plain_goals(root)?;
    }
    let seams = careerbrew_teacher::seams::Seams {
        runner: Box::new(Unserved),
        // The web passes its own reader, which also has the researched rounds.
        loops: loops.map_or_else(
            || {
                Box::new(careerbrew_teacher::interview::KnowledgeLoops {
                    base: repo.join("knowledge"),
                }) as Box<dyn careerbrew_teacher::seams::Loops>
            },
            |loops| Box::new(loops),
        ),
        planner: Box::new(Unserved),
        plant_utc_day: false,
    };
    let teacher = careerbrew_teacher::Ctx::from_env(repo, seams).ok()?;
    if teacher.root != root {
        return None;
    }
    let mut out = Vec::new();
    for d in day..day + days {
        let date = chrono::NaiveDate::parse_from_str(&plan::iso_day(d), "%Y-%m-%d").ok()?;
        let blocks = match queue {
            Some(queue) => careerbrew_teacher::goals::study_blocks_for(&teacher, queue, Some(date)),
            None => careerbrew_teacher::goals::study_blocks(&teacher, Some(date)),
        }
        .ok()?;
        let blocks = blocks
            .iter()
            .map(plan::Gate::study)
            .collect::<Option<Vec<_>>>()?;
        out.push((d, blocks));
    }
    Some(out)
}

/// Study deadlines use Python's datetime.fromisoformat. A naive end is local.
pub fn study_end(root: &Path, end: &str) -> Option<i64> {
    let (time, offset) = careerbrew_vault::clock::comparison_time(end)?;
    let local = match offset {
        Some(zone) => zone
            .from_local_datetime(&time)
            .single()?
            .with_timezone(&careerbrew_tutor::local_zone(root))
            .naive_local(),
        None => time,
    };
    Some(local.and_utc().timestamp_micros())
}

/// Refuses a project field of a type Python would read otherwise.
fn plain_projects(file: &Canon) -> Option<()> {
    let empty = |v: &Canon| matches!(v, Canon::Null) || matches!(v, Canon::Str(s) if s.is_empty());
    let Canon::Map(top) = file else {
        return matches!(file, Canon::Null).then_some(());
    };
    let projects = match field(top, "projects") {
        None | Some(Canon::Null) => return Some(()),
        Some(Canon::Map(projects)) => projects,
        Some(_) => return None,
    };
    for (name, project) in projects {
        let (Canon::Str(_), Canon::Map(fields)) = (name, project) else {
            return None;
        };
        match field(fields, "tasks") {
            None => {}
            Some(Canon::List(tasks)) if tasks.iter().all(|t| matches!(t, Canon::Str(_))) => {}
            Some(_) => return None,
        }
        let plain = fields.iter().all(|(key, value)| match key {
            Canon::Str(key) => match key.as_str() {
                "kind" => empty(value) || matches!(value, Canon::Str(_)),
                "gates" => empty(value) || matches!(value, Canon::Map(_)),
                "quizzes" => {
                    empty(value)
                        || matches!(value, Canon::List(rows) if rows.iter().all(|r| matches!(r, Canon::Map(_))))
                }
                _ => true,
            },
            _ => false,
        });
        if !plain {
            return None;
        }
    }
    Some(())
}

/// Python's week plan reads every day's gates: false when this port cannot.
pub fn week_gates_read(root: &Path, day_plan: &DayPlan, planner: &plan::Planner) -> bool {
    let projects = day_plan
        .projects
        .as_ref()
        .map(careerbrew_setup::value::from_canon);
    (projects.is_none() && !root.join(PROJECTS).exists())
        || (day_plan.day.0..day_plan.day.0 + day_plan.days).all(|d| {
            plan::load_gates_in(
                root,
                d,
                &planner.inputs,
                day_plan.now,
                projects.as_ref().map(|value| &value["projects"]),
            )
            .is_some()
        })
}

fn has_sources(value: &serde_json::Value) -> bool {
    match value {
        serde_json::Value::Object(map) => map.iter().any(|(k, v)| {
            (k == "sources" && v.as_array().is_some_and(|a| !a.is_empty())) || has_sources(v)
        }),
        serde_json::Value::Array(items) => items.iter().any(has_sources),
        _ => false,
    }
}

/// None when a plugin's evidence source names Outlook, or cannot be read.
/// The parsed values count, not the file text: YAML can escape a letter.
pub fn no_plugin_outlook(store: &Store) -> Option<()> {
    fn names_outlook(value: &Canon) -> bool {
        match value {
            Canon::Str(text) => text.contains("outlook"),
            Canon::List(items) => items.iter().any(names_outlook),
            Canon::Map(items) => items.iter().any(|(_, value)| names_outlook(value)),
            _ => false,
        }
    }
    // No lock file means no plugin here.
    let plugins = careerbrew_setup::redaction::installed()?;
    for (_, path) in careerbrew_setup::redaction::plugin_resources(&plugins, "evidence_sources")? {
        let source = store.read_yaml(&path, Canon::Null, false).ok()?;
        if names_outlook(&source) {
            return None;
        }
    }
    Some(())
}

/// Read local calendars and the web planner's supported Graph sources.
pub fn calendar(root: &Path, store: &Store, plan: &DayPlan) -> Option<meetings::Calendar> {
    calendar_inputs(root, store, plan, None, false)
}

/// A watcher can still read direct subscriptions beside a failed source list.
pub fn calendar_except(
    root: &Path,
    store: &Store,
    plan: &DayPlan,
    unread: Option<&str>,
) -> Option<meetings::Calendar> {
    calendar_inputs(root, store, plan, unread, true)
}

/// Watcher preflight rejects malformed connector fields before any reader runs.
pub fn invalid_outlook(fields: &[(Canon, Canon)]) -> bool {
    matches!(field(fields, "kind"), Some(Canon::Str(kind)) if kind == "outlook")
        && (matches!(field(fields,"api"), Some(value) if !matches!(value, Canon::Str(_)))
            || matches!(field(fields,"token"),Some(value) if !matches!(value, Canon::Str(t) if !t.trim().is_empty())))
}

fn calendar_inputs(
    root: &Path,
    store: &Store,
    plan: &DayPlan,
    unread: Option<&str>,
    watching: bool,
) -> Option<meetings::Calendar> {
    let mut outlook = if unread.is_none()
        && plan.refresh_outlook
        && careerbrew_setup::plugins::lock_path(root).exists()
    {
        careerbrew_feed::sources::inventory(root)
            .ok()?
            .iter()
            .filter(|row| row["kind"] == "outlook")
            .map(careerbrew_setup::value::to_canon)
            .map(|row| match row {
                Canon::Map(entries) => Some(entries),
                _ => None,
            })
            .collect::<Option<Vec<_>>>()?
    } else {
        let mut sources = Vec::new();
        for (file, key) in [
            ("work/sources.yaml", "sources"),
            ("work/connectors.yaml", "connectors"),
        ] {
            if unread != Some(file) {
                sources.extend(source_rows(store, &root.join(file), &[key])?);
            }
        }
        if plan.remote_calendars {
            let plugins = careerbrew_setup::redaction::installed()?;
            sources.extend(plugin_source_rows(store, &plugins)?);
        } else {
            no_plugin_outlook(store)?;
        }
        sources
            .into_iter()
            .filter(|row| matches!(field(row, "kind"), Some(Canon::Str(kind)) if kind == "outlook"))
            .collect::<Vec<_>>()
    };
    if watching {
        outlook.retain(|row| !invalid_outlook(row));
    }
    // Match connectors.graph_sources without changing the evidence sources.
    outlook.retain(|row| careerbrew_projects::views::truthy(field(row, "token")));
    if (!plan.remote_calendars && !outlook.is_empty())
        || (plan.refresh_outlook
            && outlook.iter().any(|row| {
                !matches!(field(row, "token"), Some(Canon::Str(token)) if !token.trim().is_empty())
            }))
    {
        return None;
    }
    if !root.join(meetings::FILE).exists() && outlook.is_empty() {
        return Some(meetings::Calendar::default());
    }
    let zone = careerbrew_tutor::local_zone(root);
    let home = std::env::var_os("HOME")?;
    meetings::load(
        store,
        root,
        Path::new(&home),
        zone.name(),
        plan.day.0..plan.day.0 + plan.days,
        plan.remote_calendars.then_some(outlook),
        plan.outlook_refresh_started.as_deref(),
        plan.calendar_fetch,
        plan.calendar_checks_only,
        &plan.calendar_links,
        plan.calendar_read,
    )
}

/// Evidence source rows in the same order as the connector picker.
pub fn evidence_source_rows(
    ctx: &careerbrew_vault::transfer::Context,
) -> Option<Vec<Vec<(Canon, Canon)>>> {
    let store = ctx.store();
    let mut sources = source_rows(&store, &ctx.root.join("work/sources.yaml"), &["sources"])?;
    sources.extend(source_rows(
        &store,
        &ctx.root.join("work/connectors.yaml"),
        &["connectors"],
    )?);
    let plugins = careerbrew_setup::plugins::installed_in(ctx, true).ok()?;
    sources.extend(plugin_source_rows(&store, &plugins)?);
    Some(sources)
}

/// The installed plugins' source and connector rows in evidence source order.
pub fn plugin_source_rows(
    store: &Store,
    plugins: &[careerbrew_setup::plugins::Installed],
) -> Option<Vec<Vec<(Canon, Canon)>>> {
    let mut sources = Vec::new();
    for (_, path) in careerbrew_setup::redaction::plugin_resources(plugins, "evidence_sources")? {
        sources.extend(source_rows(store, &path, &["sources", "connectors"])?);
    }
    Some(sources)
}

fn source_rows(store: &Store, path: &Path, keys: &[&str]) -> Option<Vec<Vec<(Canon, Canon)>>> {
    let top = match store.read_yaml(path, Canon::Null, false).ok()? {
        Canon::Null => return Some(Vec::new()),
        Canon::Map(top) => top,
        _ => return None,
    };
    let mut sources = Vec::new();
    for key in keys {
        let rows = match field(&top, key) {
            None => continue,
            Some(Canon::List(rows)) => rows,
            // `for s in {}` gives Python no source.
            Some(Canon::Map(pairs)) if pairs.is_empty() => continue,
            Some(_) => return None,
        };
        for row in rows {
            let Canon::Map(row) = row else {
                return None;
            };
            sources.push(row.clone());
        }
    }
    Some(sources)
}

/// The planner over the task list and the home's other inputs. `repo` is the
/// careerbrew checkout, whose files the study blocks read; `at` is the
/// caller's clock.
pub fn planner(
    root: &Path,
    repo: Option<&Path>,
    store: &Store,
    day_plan: &DayPlan,
    files: Files,
    cfg_inputs: plan::Inputs,
    at: &DateTime<FixedOffset>,
) -> Option<plan::Planner> {
    let (planner, sources) =
        planner_with_sources(root, repo, store, day_plan, files, cfg_inputs, at)?;
    // `day next` also reports stale project sources, which only the day log
    // handles here.
    (sources.is_none() || !day_plan.next_step).then_some(planner)
}

/// Keep the planner's local refusals before the first subscription GET.
/// The planner reads these inputs again after the wait in case they changed.
pub fn subscription_calendar(
    root: &Path,
    store: &Store,
    day_plan: &DayPlan,
    files: Files,
    cfg_inputs: &plan::Inputs,
) -> Option<meetings::Calendar> {
    before_calendar(root, store, day_plan, files, cfg_inputs.clone())?;
    calendar(root, store, day_plan)
}

fn before_calendar(
    root: &Path,
    store: &Store,
    day_plan: &DayPlan,
    files: Files,
    cfg_inputs: plan::Inputs,
) -> Option<(Vec<plan::Task>, Vec<serde_json::Value>, plan::Inputs)> {
    // Staged rows come from the same file, so the check covers both.
    let document = if !files.tasks {
        Canon::Null
    } else if day_plan.python_due {
        plan::saved_tasks(root, store)?
    } else {
        store
            .read_yaml(&root.join("work/tasks.yaml"), Canon::Null, true)
            .ok()?
    };
    let saved = plan::saved_texts(&document)?;
    let keeps_due: fn(&str) -> bool = if day_plan.python_due {
        |_| true
    } else {
        |_| false
    };
    let mut rows = match day_plan.task_rows.as_deref() {
        Some(rows) => rows.to_vec(),
        None => plan::display_rows(&document),
    };
    if day_plan.python_due {
        saved.read_dues(&mut rows);
    }
    let mut tasks = plan::tasks_from_rows_keeping(&rows, keeps_due)?;
    for task in &mut tasks {
        if let Some(text) = saved.impacts.get(&task.id) {
            task.impact.clone_from(text);
        }
    }
    let inputs = inputs(store, root, day_plan.day, files, cfg_inputs)?;
    Some((tasks, rows, inputs))
}

/// Also return the ordered project file when the caller needs to check sources.
pub fn planner_with_sources(
    root: &Path,
    repo: Option<&Path>,
    store: &Store,
    day_plan: &DayPlan,
    files: Files,
    cfg_inputs: plan::Inputs,
    at: &DateTime<FixedOffset>,
) -> Option<(plan::Planner, Option<Canon>)> {
    let mut sources = None;
    let (tasks, rows, mut inputs) = before_calendar(root, store, day_plan, files, cfg_inputs)?;
    inputs.calendar = match &day_plan.calendar_snapshot {
        Some(snapshot) => snapshot.clone(),
        None => calendar(root, store, day_plan)?,
    };
    if !day_plan.calendar_notes && !inputs.calendar.only_repair_notes() {
        return None;
    }
    inputs.growth = careerbrew_projects::growth::push_with_tasks(
        root,
        careerbrew_teacher::today(root),
        (files.tasks && day_plan.task_rows.is_none()).then_some(rows.as_slice()),
    )
    .ok()?;
    // Only the plan commands accept this file (`home`).
    let changed = day_plan
        .projects
        .as_ref()
        .map(careerbrew_setup::value::from_canon);
    if changed.is_some() || root.join(PROJECTS).exists() {
        let day = day_plan.day.0;
        for d in day..day + day_plan.days {
            // Only `work focus` reads the later days, and it checks them
            // itself (`week_gates_read`).
            let gates = plan::load_gates_in(
                root,
                d,
                &inputs,
                day_plan.now,
                changed.as_ref().map(|value| &value["projects"]),
            );
            let gates = if d == day {
                gates?
            } else {
                gates.unwrap_or_default()
            };
            inputs.gates.insert(d, gates);
        }
        // In file order: Python gives a task to the first project that links it.
        let every = match &day_plan.projects {
            Some(projects) => projects.clone(),
            None => store
                .read_yaml(&root.join(PROJECTS), Canon::Null, false)
                .ok()?,
        };
        plain_projects(&every)?;
        for (task, project) in careerbrew_projects::projects::task_projects(root).ok()? {
            inputs.projects.insert(task, project.as_str()?.to_string());
        }
        if has_sources(&careerbrew_setup::value::from_canon(&every)) {
            sources = Some(every);
        }
    }
    if root.join(GOALS).exists() || day_plan.goal_queue.is_some() {
        // After the prep gates, as `build` lists them.
        for (d, blocks) in study_blocks(
            root,
            repo?,
            day_plan.day.0,
            day_plan.days,
            day_plan.goal_queue.as_deref(),
            day_plan.interview_loops.clone(),
        )? {
            inputs.gates.entry(d).or_default().extend(blocks);
        }
    }
    let planner = plan::Planner::new(tasks, day_plan.day.0, at, inputs)?;
    Some((planner, sources))
}

pub fn plan_time(root: &Path, wall: i64) -> Option<String> {
    let zone = careerbrew_tutor::local_zone(root);

    let naive = chrono::DateTime::from_timestamp_micros(wall)?.naive_utc();
    // Python's `fold=0`, on the days when the clock changes too.
    let secs = careerbrew_memory::memory_sync::local_naive(zone, naive)?
        .offset()
        .fix()
        .local_minus_utc();
    if secs % 60 != 0 {
        return None;
    }
    let (sign, abs) = if secs < 0 { ('-', -secs) } else { ('+', secs) };
    Some(format!(
        "{}{sign}{:02}:{:02}",
        naive.format("%Y-%m-%dT%H:%M"),
        abs / 3600,
        abs % 3600 / 60
    ))
}

/// The clock of one run.
pub struct DayPlan {
    /// Local wall-clock microseconds since the epoch.
    pub now: i64,
    pub day: Day,
    /// How many days, from `day`, the gates, study blocks and calendar cover.
    pub days: i64,
    /// The run also names stale project sources (`next_step`), which this
    /// port does not: refuse a project that has sources.
    pub next_step: bool,
    /// False refuses notes without a known repair before the planner,
    /// whose gap reading makes the `work/` folder.
    pub calendar_notes: bool,
    /// Read a configured Graph calendar while building the web planner.
    pub remote_calendars: bool,
    pub calendar_read: meetings::CalendarRead,
    /// This caller can return an error after a token refresh changes connector state.
    pub refresh_outlook: bool,
    /// Task rows staged under the Inbox decision lock for a dry rebuild.
    pub task_rows: Option<Vec<serde_json::Value>>,
    /// Feed rows after applying a staged Inbox rule.
    pub feed_rows: Option<Vec<serde_json::Value>>,
    /// A goal queue staged before it is saved.
    pub goal_queue: Option<Vec<serde_json::Value>>,
    /// Project file staged by an Inbox source decision.
    pub projects: Option<Canon>,
    /// The web interview reader for a goal with a company.
    pub interview_loops: Option<std::rc::Rc<dyn careerbrew_teacher::seams::Loops>>,
    /// A calendar read before a decision changes the saved records.
    pub calendar_snapshot: Option<meetings::Calendar>,
    pub calendar_fetch: meetings::Fetch,
    pub outlook_refresh_started: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    /// Make every calendar check that can hand over, and ask no calendar.
    pub calendar_checks_only: bool,
    /// The secret links this run has looked up.
    pub calendar_links: meetings::Links,
    /// Read each saved `due` as Python does: any true value is printed, and
    /// every `date.fromisoformat` form counts. False refuses all but
    /// `YYYY-MM-DD` text.
    pub python_due: bool,
}

impl DayPlan {
    pub fn new(now: i64) -> Self {
        DayPlan {
            now,
            day: Day(now.div_euclid(DAY_US)),
            days: 7,
            next_step: true,
            calendar_notes: true,
            remote_calendars: false,
            calendar_read: meetings::CalendarRead::Plan,
            refresh_outlook: false,
            task_rows: None,
            feed_rows: None,
            goal_queue: None,
            projects: None,
            interview_loops: None,
            calendar_snapshot: None,
            calendar_fetch: meetings::Fetch::default(),
            outlook_refresh_started: None,
            calendar_checks_only: false,
            calendar_links: Default::default(),
            python_due: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_zone_name_reads_only_as_python_spells_it() {
        assert!(zone_ok("America/New_York") && zone_ok("") && !zone_ok("nowhere"));
    }

    #[test]
    fn a_pin_reads_as_wall_time_and_a_bad_one_is_refused_without_a_panic() {
        let zone = chrono_tz::America::Toronto;
        assert_eq!(local_now(Some("1970-01-02T00:00"), zone), Some(DAY_US));
        assert_eq!(
            local_now(Some("1970-01-02T00:00:01"), zone),
            Some(DAY_US + 1_000_000)
        );
        for pin in [
            "2027-03-14T02:30",
            "2026-13-01T00:00",
            "2026-11-01T00:00Z",
            "noon",
            // Another zone's offset, a clock-change day and odd offset forms.
            "1970-01-02T00:00+00:00",
            "2026-11-01T09:00-05:00",
            "1970-01-02T00:00-0500",
            "1970-01-02T00:00-04:60",
            "1970-01-02T00:00-05:00-05:00",
        ] {
            assert_eq!(local_now(Some(pin), zone), None, "{pin}");
        }
        assert_eq!(
            local_now(Some("1970-01-02T00:00-05:00"), zone),
            Some(DAY_US)
        );
        assert!(local_now(None, zone).is_some());
    }
}
