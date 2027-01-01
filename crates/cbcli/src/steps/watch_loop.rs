//! The day watcher's loop (`watch.loop`, #1421). `day watch on` starts
//! `careerbrew-native __day-watch`, which keeps the lock, the signals, the
//! interval and the reload of Python's loop.
//!
//! One turn runs in Rust in a quiet home, including terms-only plugins,
//! with no planned task or goal and no result today: the cycle is `rust29f_refresh`
//! and no next step can be new there. A home with planned tasks, goals or
//! results runs in Rust too (`work_turn`, #1665): the cycle, the day's plan
//! and the next step. Results files of earlier days stop neither. Any other
//! turn is one Python process (`careerbrew.day.watch --turn`), and
//! `logs/watcher.log` names its steps.
//! The native turn refuses before its first write.
use super::refresh::pop_up;
use super::{
    get_pair, key, read_state, refresh, served_extra, start_loop, state_stops_python,
    stopped_watcher, unedited, update_state, update_state_with, watch_ready, watch_running,
};
use crate::args::Parsed;
use crate::handover::{self, watch_blame};
use crate::registry::Registry;
use crate::steps::unowned::{canon_int, emit_fields, review_clock_ok};
use crate::steps::Ctx;
use crate::{events, Env, Outcome};
use careerbrew_day::meetings::CalendarRead;
use careerbrew_day::watch::{in_work_hours, next_wait};
use careerbrew_vault::canon::Canon;
use careerbrew_vault::store::Store;
use careerbrew_workexec::watch::LOOP_LOCK;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::os::fd::AsRawFd;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// The steps one Python turn runs, as the log names them.
const STEPS: &str = "feed, evidence, memory, calendar, mail, changes, finish, plan, suggest";

/// `watch.BASE_INTERVAL`.
const BASE_INTERVAL: u64 = 300;

/// An edited `settings.yaml` a watcher turn serves: a missing key reads as
/// its default, a key the turn reads holds the type `config set` writes, and
/// no other key could change what the turn reads. Some(false) and None
/// refuse.
pub(super) fn turn_settings(store: &Store<'_>) -> Option<bool> {
    settings_for_turn(store, false)
}

/// After the hours gate, the weekend switch is no longer needed. Only the recovery
/// cycle for invalid hours relaxes validation of the other settings.
fn settings_for_turn(store: &Store<'_>, invalid_hours: bool) -> Option<bool> {
    let Canon::Map(held) = careerbrew_vault::settings::read_settings(store).ok()? else {
        return Some(false);
    };
    let clock = |text: &str| careerbrew_day::watch::python_hour(text).is_some();
    Some(held.iter().all(|(name, value)| {
        let Canon::Str(name) = name else {
            return false;
        };
        if name == "watch_weekends"
            || (invalid_hours && !refresh::GAP_KEYS.contains(&name.as_str()))
        {
            return true;
        }
        match name.as_str() {
            "timezone" | "ladder" | "target_level" | "pm_slack" => matches!(value, Canon::Str(_)),
            "work_start" | "work_end" => {
                matches!(value, Canon::Str(at) if invalid_hours || clock(at))
            }
            "serve_port" => matches!(value, Canon::Int(_) | Canon::Str(_)),
            "watch_interval_s" => matches!(value, Canon::Int(_)),
            "start_watch" | "start_web" | "telemetry" => {
                matches!(value, Canon::Bool(_))
            }
            "web_server" => matches!(value, Canon::Str(v) if v == "python" || v == "native"),
            "telemetry_consent" => {
                matches!(value, Canon::Str(v) if matches!(v.as_str(), "unset" | "yes" | "no"))
            }
            "pm_send_via" => matches!(value, Canon::Str(v) if v == "slack" || v == "email"),
            "pm_email" => matches!(value, Canon::Str(_)),
            "selected_team" => matches!(value, Canon::Str(_) | Canon::Null),
            "run_pages" => matches!(value, Canon::Bool(_)),
            "work_steps" => matches!(value, Canon::List(items) if items
                .iter()
                .all(|i| matches!(i, Canon::Str(_) | Canon::Map(_)))),
            "feed_tool_sources" => text_list(value),
            other => daily_setting(other, value),
        }
    }))
}

/// A setting of daily use that no turn reads, or that the native turn
/// honors, holds the type `config set` writes. Only the interval loop
/// restricts names to `GAP_KEYS`.
fn daily_setting(name: &str, value: &Canon) -> bool {
    let list =
        |item: fn(&Canon) -> bool| matches!(value, Canon::List(items) if items.iter().all(item));
    let number = matches!(value, Canon::Int(n) if n.to_string().parse::<u32>().is_ok());
    match name {
        "work_wrap_minutes"
        | "live_source_max_age_minutes"
        | "feed_keep_days"
        | "feed_ask_overdue_hours"
        | "inbox_group_min"
        | "standup_minutes"
        | "standup_proof_minutes"
        | "standup_prep_minutes"
        | "agent_quiet_minutes"
        | "work_session_cap"
        | "growth_share_max"
        | "work_claim_minutes"
        | "agent_keep_days"
        | "work_step_timeout"
        | "work_slow_percent"
        | "questions_per_day"
        | "work_gate_seconds" => number,
        name if name.starts_with("time_baseline_") => number,
        "pm_report_title"
        | "checkup_artifact_url"
        | "pro_data_url"
        | "standup_time"
        | "standup_tz"
        | "standup_window"
        | "outlook_client_id"
        | "outlook_tenant"
        | "work_signin_probe"
        | "work_gate_root"
        | "work_gate_status"
        | "work_gate_sync"
        | "work_scope" => {
            matches!(value, Canon::Str(_))
        }
        "inbox_expire_done"
        | "project_memory_sync"
        | "daily_lesson"
        | "sessions_merge_own_approved"
        | "live_review_queue" => {
            matches!(value, Canon::Bool(_))
        }
        "standup_me"
        | "work_checkouts"
        | "project_priority"
        | "review_teams"
        | "review_scope"
        | "review_all_prs"
        | "review_skip_unless_asked" => list(|i| matches!(i, Canon::Str(_))),
        "work_days" | "standup_days" => list(|i| matches!(i, Canon::Int(_))),
        // Opt-in readers handle malformed values as off, even in interval turns.
        _ => true,
    }
}

/// A list of texts, as `config set` writes a list setting. A list with
/// mappings stays Python's.
pub(super) fn text_list(value: &Canon) -> bool {
    matches!(value, Canon::List(items) if items.iter().all(|i| matches!(i, Canon::Str(_))))
}

/// `watch.PROBE_WAIT_S`: a starting watcher waits out status probes.
const PROBE_WAIT: Duration = Duration::from_secs(2);

/// The longest one Python turn may run; a cycle takes up to about 18 minutes.
const TURN_LIMIT: Duration = Duration::from_secs(45 * 60);

/// The exit code of `__day-watch --probe`.
const PROBE_CODE: i32 = 86;
const DEFERRED_CODE: i32 = 87;
const DEFERRED_PROBE: &str = "--defer-controls";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Handoff {
    Legacy,
    Deferred,
}

/// A line for `logs/watcher.log`. A full disk must not end the watcher, so
/// a failed write is dropped (`println!` would panic).
fn log(line: &str) {
    let _ = writeln!(std::io::stdout(), "{line}");
}

static WAKE: AtomicBool = AtomicBool::new(false);
static STOP: AtomicBool = AtomicBool::new(false);
static RELOAD: AtomicBool = AtomicBool::new(false);
/// A wake that came after a stop: `day watch on` after `off` (#3058).
static CALLED_BACK: AtomicBool = AtomicBool::new(false);

const SIGINT: i32 = 2;
const SIGTERM: i32 = 15;
#[cfg(target_os = "macos")]
const SIGUSR1: i32 = 30;
#[cfg(not(target_os = "macos"))]
const SIGUSR1: i32 = 10;
#[cfg(target_os = "macos")]
const SIGUSR2: i32 = 31;
#[cfg(not(target_os = "macos"))]
const SIGUSR2: i32 = 12;

extern "C" {
    fn signal(signum: i32, handler: extern "C" fn(i32)) -> usize;
    fn getpriority(which: i32, who: u32) -> i32;
    fn nice(increment: i32) -> i32;
}

extern "C" fn on_signal(signum: i32) {
    match signum {
        SIGUSR1 => {
            CALLED_BACK.store(STOP.load(Ordering::SeqCst), Ordering::SeqCst);
            WAKE.store(true, Ordering::SeqCst);
        }
        SIGUSR2 => {
            RELOAD.store(true, Ordering::SeqCst);
            WAKE.store(true, Ordering::SeqCst);
        }
        _ => {
            STOP.store(true, Ordering::SeqCst);
            CALLED_BACK.store(false, Ordering::SeqCst);
        }
    }
}

/// The command `day watch on` and the bare start run.
pub(super) fn loop_command(interval: Option<i64>) -> Option<Command> {
    let mut cmd = Command::new(careerbrew_vault::checkout::exe()?);
    cmd.arg("__day-watch")
        .env("CAREERBREW_NATIVE_STDOUT_TTY", "0");
    if let Some(every) = interval.filter(|every| *every > 0) {
        cmd.arg(format!("--interval={every}"));
    }
    Some(cmd)
}

fn interval_problem(ctx: &Ctx, store: &Store<'_>) -> Option<String> {
    let today = crate::steps::rust18::py_now(ctx)?.date_naive();
    careerbrew_web::watch_input::saved_plan_start(store, &ctx.root, &today.to_string())
}

/// `careerbrew day watch on [--interval N]`.
pub(in super::super::super) fn watch_on(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let context = careerbrew_vault::transfer::Context::from_env().ok()?;
    let store = context.store();
    if let Some(problem) = careerbrew_web::watch_input::plugin_problem(&context) {
        return Some(crate::steps::rust23::watch_damage::stop(problem));
    }
    let terms = ctx.say_terms()?;
    // Python stops on this file too: say what to do, before any write.
    if state_stops_python(&store, &ctx.root) {
        return stopped_watcher(ctx, &store, &ctx.root, "day.watch");
    }
    let interval = args.int("interval");
    if interval.is_some_and(|n| n > 0) {
        if let Some(problem) = interval_problem(ctx, &store) {
            return Some(crate::steps::rust23::watch_damage::stop(problem));
        }
    }
    let running = match start(ctx, &store, interval)? {
        Ok(running) => running,
        Err(stuck) => {
            let stdout = match stuck {
                Some(pid) => format!("error: {}\n", super::stuck_watcher(pid)),
                None => "error: the watcher could not start (breaks US-26)\n".into(),
            };
            return Some(Outcome {
                stdout,
                stderr: String::new(),
                code: 1,
                emit_event: true,
            });
        }
    };
    // `st.get('pid')` as Python prints it, whatever a hand edit put there.
    let pid = read_state(&store, &ctx.root)
        .and_then(|state| get_pair(&state, "pid").and_then(crate::steps::rust05::py_str))
        .unwrap_or_else(|| "None".to_owned());
    let note = if running {
        " \u{2014} already running"
    } else {
        ""
    };
    let line =
        format!("day watcher on (pid {pid}){note}. Pause any time: careerbrew day watch pause");
    Some(Outcome {
        stdout: crate::steps::say_text(&line, &terms),
        stderr: String::new(),
        code: 0,
        emit_event: true,
    })
}

/// The CLI and web use the same readiness checks and detached loop.
/// Err holds the pid of an old Python watcher that did not stop.
fn start(ctx: &Ctx, store: &Store<'_>, interval: Option<i64>) -> Option<Result<bool, Option<i64>>> {
    // Python can fall back to UTC when the native clock gives no answer.
    crate::steps::rust18::py_now(ctx)?;
    let running = watch_ready(store, &ctx.root)?;
    let cmd = loop_command(interval)?;
    let running = match super::retire_python_watcher(store, &ctx.root, running) {
        Ok(running) => running,
        Err(pid) => return Some(Err(Some(pid))),
    };
    let launched = start_loop(store, &ctx.root, running, cmd);
    Some(launched.map(|_| running).ok_or(None))
}

fn now_stamp() -> String {
    chrono::Local::now().format("%Y-%m-%dT%H:%M:%S").to_string()
}

/// `int(planner.settings().get("watch_interval_s", 300))`. Read alone, so no
/// other setting can lose it; no team can default it.
fn saved_interval(store: &Store<'_>) -> u64 {
    let saved = careerbrew_vault::settings::read_settings(store).ok();
    saved
        .as_ref()
        .and_then(
            |saved| match crate::steps::rust28a::field(saved, "watch_interval_s")? {
                Canon::Int(n) => n.to_string().parse().ok(),
                Canon::Str(s) => s.trim().parse().ok(),
                Canon::Float(f) => Some(*f as u64),
                _ => None,
            },
        )
        .filter(|every| *every > 0)
        .unwrap_or(BASE_INTERVAL)
}

/// The work hours a turn's rules read.
struct Settings {
    start: String,
    end: String,
    weekends: Option<bool>,
    schedule: careerbrew_day::planner::Inputs,
}

/// `planner.settings()`: the saved settings over the plugin and team
/// defaults. None with layers Rust cannot read or a value of another type:
/// Python then decides the turn.
fn settings(ctx: &Ctx, store: &Store<'_>, check_weekends: bool) -> Option<Settings> {
    let layers = ctx.team_layers()?;
    let saved = careerbrew_vault::settings::read_settings(store).ok()?;
    let text = |name: &str, default: &str| match crate::steps::rust28a::field(&saved, name)
        .or_else(|| layers.get(name).map(|(value, _)| value))
    {
        None => Some(default.to_owned()),
        Some(Canon::Str(s)) => Some(s.clone()),
        // `_at` raises on a value that is no text, as on a text that is no time.
        Some(_) => Some(String::new()),
    };
    let weekends =
        match crate::steps::rust28a::field(&saved, "watch_weekends").filter(|_| check_weekends) {
            None => Some(false),
            Some(Canon::Bool(on)) => Some(*on),
            Some(_) => None,
        };
    let mut schedule = careerbrew_day::planner::Inputs::default();
    if let Some(value) = crate::steps::rust28a::field(&saved, "work_days")
        .or_else(|| layers.get("work_days").map(|(value, _)| value))
    {
        schedule.set_work_days(value)?;
    }
    Some(Settings {
        schedule,
        start: text("work_start", "09:00")?,
        end: text("work_end", "17:30")?,
        weekends,
    })
}

/// True for ASCII text that `planner._at` raises on: not two numbers around
/// one colon, or no time of day.
fn stops_python(text: &str) -> bool {
    text.is_ascii() && careerbrew_day::watch::python_hour(text).is_none()
}

/// The homes that take the work turn: they hold something a plan is built
/// from.
fn holds_work(root: &Path, today: &str) -> bool {
    let filled = |rel: &str| std::fs::metadata(root.join(rel)).is_ok_and(|m| m.len() > 0);
    // `_maybe_plan` reads the plan the day log saves. With a log but no
    // plan, Python builds one, as the work turn does.
    let unplanned = root.join(format!("day/log-{today}.md")).exists()
        && !root.join(format!("day/plan-{today}.json")).is_file();
    unplanned
        || [
            "work/tasks.yaml",
            "goals.yaml",
            "work/projects.yaml",
            "work/feed-rules.yaml",
            "day/suggestions.jsonl",
            "day/notifications.json",
        ]
        .iter()
            .any(|rel| root.join(rel).exists())
        // The evidence source reads these, and may make today's first result.
        // An empty feed or evidence file holds no row, and only the work turn
        // takes it.
        || filled(&format!("day/{today}.jsonl"))
        || ["work/feed/events.jsonl", "work/evidence.jsonl"]
            .iter()
            .any(|rel| root.join(rel).exists())
}

#[path = "watch_standup.rs"]
mod standup_step;

type SuggestionNotifier<'a> = &'a dyn Fn(&Path, &str) -> Option<()>;

/// The turn in Rust. None before any write: Python runs it. Some(rows) once
/// it ran; a failed write ends it with a line in the log, since a second
/// run could repeat a write.
fn native_turn(
    ctx: &Ctx,
    interval: bool,
    hours: &Settings,
    notify: SuggestionNotifier<'_>,
    unread: &mut Vec<&'static str>,
) -> Option<u64> {
    let root = ctx.root.as_path();
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    let store = vault.store();
    let examples = super::examples()?;
    let date = crate::steps::rust18::py_now(ctx)?.date_naive();
    let workday = hours
        .schedule
        .workday((date - chrono::NaiveDate::default()).num_days());
    let today = date.to_string();
    let plan = root.join(format!("day/plan-{today}.json"));
    if interval && (stops_python(&hours.start) || stops_python(&hours.end)) {
        // A bad team default is outside the local settings repair.
        if stops_python(&hours.start) && !stops_python(&hours.end) && plan.exists() {
            return None;
        }
        if !crate::steps::rust18::same_repo() || !review_clock_ok() {
            return None;
        }
        // The interval bypasses the hours gate. Only the planner fails,
        // and the cycle still collects sources and regenerates the inbox.
        unedited(&store, root, &examples, true, |_| {
            settings_for_turn(&store, true)
        })?;
        read_as_python(ctx, &store)?;
        ctx.say_terms()?;
        let cycle = refresh::interval_cycle(ctx, &store, &vault)?;
        unread.extend(&cycle.unread);
        let extra = |rel: &str| {
            watch_extra(root, &examples, rel)
                || refresh::WORK_RECORDS.contains(&rel)
                || rel == "work/feed/originals.jsonl"
        };
        return Some(
            match cycle.run_with_notifier(ctx, &store, &extra, notify, &log) {
                Ok(stats) => stats.added as u64,
                Err(step) => {
                    log(&format!(
                        "watcher: the {step} step failed; the next turn tries again"
                    ));
                    0
                }
            },
        );
    }
    if work_home(ctx, &store)? {
        return work_turn(ctx, &vault, &examples, workday, notify, unread);
    }
    let extra = |rel: &str| watch_extra(root, &examples, rel);
    let cycle = prepare_cycle(ctx, &vault, &examples, &extra)?;
    unread.extend(&cycle.unread);
    let stats = match cycle.run_with_notifier(ctx, &store, &extra, notify, &log) {
        Ok(stats) => stats,
        Err(step) => {
            log(&format!(
                "watcher: the {step} step failed; the next turn tries again"
            ));
            return Some(0);
        }
    };
    if workday
        && cycle.calendar_error.is_none()
        && maybe_plan(ctx, &store, &today, &plan, notify).is_none()
    {
        log("watcher: the plan step failed; the next turn tries again");
    }
    Some(stats.added as u64)
}

/// Keep Python-only interpretations separate from damage. A plugin may
/// omit the timestamp entirely, or supply a local time with no zone.
/// Return whether promotion scoring will raise TypeError on these rows.
pub(super) fn read_as_python(ctx: &Ctx, store: &Store<'_>) -> Option<bool> {
    let root = ctx.root.as_path();
    let field = crate::steps::rust14::get;
    ["machine.yaml", "work/team.yaml"]
        .iter()
        .all(|rel| python_reads(store, root, rel))
        .then_some(())?;
    let cursors = store
        .read_json(&root.join("day/cursors.json"), Canon::Null, false)
        .ok()?;
    refresh::mail_last_good(&cursors)
        .is_none_or(|at| refresh::mail_time_error(at).is_some())
        .then_some(())?;
    let promo_failed = if root.join("work/evidence.jsonl").exists() {
        let rows = store
            .read_jsonl(&root.join("work/evidence.jsonl"), false)
            .ok()?;
        rows.iter()
            .all(|row| match field(row, "at") {
                None => true,
                Some(Canon::Str(at)) => careerbrew_web::watch_input::evidence_time(at),
                _ => false,
            })
            .then_some(())?;
        crate::steps::rust28c::promo_time_error(&rows, root)
    } else {
        false
    };
    if !crate::steps::rust19ops::watch_scan_readable(ctx, store) {
        return watch_blame("Cannot check whether the daily scan is due");
    }
    crate::steps::rust28e3::watch_weekly_readable(ctx).then_some(promo_failed)
}

/// `watch.turn` in a home with planned tasks, goals or results (#1665).
/// None before any write, as `native_turn`.
fn work_turn(
    ctx: &Ctx,
    vault: &careerbrew_vault::transfer::Context,
    examples: &[(String, String)],
    workday: bool,
    notify: SuggestionNotifier<'_>,
    unread: &mut Vec<&'static str>,
) -> Option<u64> {
    if !crate::steps::rust18::same_repo() || !review_clock_ok() {
        return None;
    }
    let root = ctx.root.as_path();
    let store = vault.store();
    unedited(&store, root, examples, true, |_| turn_settings(&store))?;
    let promo_failed = read_as_python(ctx, &store)?;
    // A work turn also serves the kept records `read_as_python` checked.
    let extra = |rel: &str| work_extra(root, examples, rel);
    // An unreadable term list hands over before any write.
    ctx.say_terms()?;
    // Every refusal of the plan and the next step comes before the first
    // write, and before `plan_work` starts `git`.
    let day = crate::steps::rust18::py_now(ctx)?.date_naive().to_string();
    let planned = get_pair(&read_state(&store, root)?, "last_plan_day") == Some(&key(&day));
    if workday
        && careerbrew_web::watch_input::invalid_sources(&store, root).is_none()
        && careerbrew_web::watch_input::invalid_outlook(&store, root).is_none()
        && crate::steps::rust28c::watch_source(&store, root, "calendar")?
            .failure()
            .is_none()
    {
        if !planned && !promo_failed {
            crate::steps::rust28c::task_plan_with(ctx, Some(&day), &extra)?;
            refresh::local_calendar(ctx, &store, day.parse().ok()?)?;
        }
        crate::steps::rust28c::next_step(ctx, &extra, CalendarRead::Check, promo_failed, None)?;
    }
    let cycle = refresh::plan_work(ctx, &store, vault, false, &extra, Some(&day))?;
    unread.extend(&cycle.unread);
    // One day for the whole turn, so midnight cannot split it.
    let today = cycle.day();
    // The checks above are for `day`: a new day hands over.
    if today != day {
        return None;
    }
    let stats = match cycle.run_with_notifier(ctx, &store, &extra, notify, &log) {
        Ok(stats) => stats,
        Err(step) => {
            log(&format!(
                "watcher: the {step} step failed; the next turn tries again"
            ));
            return Some(0);
        }
    };
    // Collection can run on a day off without plan or suggestion notices.
    if cycle.calendar_error.is_some() || !workday {
        return Some(stats.added as u64);
    }
    // A promise in a message learned just now makes the project file.
    let learned = |rel: &str| extra(rel) || rel == "work/projects.yaml";
    // The evidence source may have added a matching note since preflight.
    let promo_failed = crate::steps::rust28c::watch_promo_fails(&store, root);
    let Ok(snapshot) = cycle.calendar_snapshot(ctx, &store) else {
        log("watcher: the calendar step failed; the next turn tries again");
        return Some(stats.added as u64);
    };
    if let Some(read) = snapshot {
        super::refresh::save_standup_read(ctx, &store, today, read);
    }
    if !planned
        && !promo_failed
        && plan_work(ctx, &store, today, &learned, snapshot, notify).is_none()
    {
        log("watcher: the plan step failed; the next turn tries again");
    }
    if suggest(ctx, &store, &learned, notify, promo_failed, snapshot).is_none() {
        log("watcher: the suggest step failed; the next turn tries again");
    }
    Some(stats.added as u64)
}

/// `watch._maybe_plan` where no plan is saved by the cycle: `planner.build`,
/// then the notice.
fn plan_work(
    ctx: &Ctx,
    store: &Store<'_>,
    today: &str,
    extra: &dyn Fn(&str) -> bool,
    snapshot: Option<&careerbrew_day::meetings::Calendar>,
    notify: SuggestionNotifier<'_>,
) -> Option<()> {
    let root = ctx.root.as_path();
    let built = crate::steps::rust28c::watch_plan(ctx, today, extra, snapshot)?;
    let path = root.join(format!("day/plan-{today}.json"));
    let record = careerbrew_projects::checks::add_to_plan(built.record, root, today)?;
    {
        let _lock = careerbrew_vault::lock::acquire_parent(&path).ok()?;
        let saved = store.read_json(&path, Canon::Null, false).ok()?;
        let checks = |plan: &Canon| crate::steps::rust28a::field(plan, "recurring_checks").cloned();
        if saved == Canon::Null
            || !careerbrew_day::planner::same_plan(&saved, &record)?
            || checks(&saved) != checks(&record)
        {
            store.write_json(&path, &record).ok()?;
        }
    }
    maybe_plan(ctx, store, today, &path, notify)
}

/// `watch._maybe_suggest`: a changed next step is kept and said once.
fn suggest(
    ctx: &Ctx,
    store: &Store<'_>,
    extra: &dyn Fn(&str) -> bool,
    notify: SuggestionNotifier<'_>,
    promo_failed: bool,
    snapshot: Option<&careerbrew_day::meetings::Calendar>,
) -> Option<()> {
    let root = ctx.root.as_path();
    let (_, nudge) = crate::steps::rust28c::next_step(
        ctx,
        extra,
        CalendarRead::WatchPlan,
        promo_failed,
        snapshot,
    )?;
    let Some(nudge) = nudge else {
        return Some(());
    };
    let found = match nudge.kind {
        "gate" => format!(
            "gate:{}",
            careerbrew_vault::helpers::digest(&[key(&nudge.task)]).ok()?
        ),
        kind => format!("{kind}:{}", nudge.task),
    };
    let state = read_state(store, root)?;
    if get_pair(&state, "last_suggestion") == Some(&key(&found)) {
        return Some(());
    }
    update_state(store, root, vec![("last_suggestion", key(&found))])?;
    if let Some(row) = nudge.row {
        store
            .append_jsonl(&root.join("day/suggestions.jsonl"), &[row])
            .ok()?;
    }
    // `pop_up` redacts once, as `watch.notify` does: a second pass would
    // match a term inside `[REDACTED]`.
    notify(
        root,
        &suggestion_message(nudge.kind, &nudge.title, &nudge.text),
    )
}

/// The text of a next-step pop-up before redaction.
fn suggestion_message(kind: &str, title: &str, text: &str) -> String {
    if kind == "gate" {
        "Next: close the open prep gate in today's plan.".to_owned()
    } else if title.is_empty() {
        format!("Next: \u{2014} {text}")
    } else {
        format!("Next: {title} \u{2014} {text}")
    }
}

/// The records of daily work that the day log save passes over (#2456):
/// Python writes the same files with each one whole or cut. A machine record
/// or team file that Python cannot read stays with it (`python_reads`).
pub(super) fn daily_record(root: &Path, rel: &str) -> bool {
    if crate::steps::rust15::BOARD_FILES.contains(&rel) {
        return true;
    }
    match rel {
        "work/sessions.json"
        | "work/agents/events.jsonl"
        | "work/agents/.lock"
        | "work/agents/.events.jsonl.lock" => true,
        "day/loops.json" | "day/work-history.json" => true,
        "growth/days.jsonl" => true,
        "machine.yaml" | "work/team.yaml" => careerbrew_vault::transfer::Context::from_env()
            .is_ok_and(|context| python_reads(&context.store(), root, rel)),
        _ => rel
            .strip_prefix("day/work-")
            .and_then(|name| name.strip_suffix(".json"))
            .is_some_and(|day| day.len() == 10 && careerbrew_day::iso_day(day).is_ok()),
    }
}

/// What Python's `or {}` and `or []` take for an absent value.
fn empty(value: &Canon) -> bool {
    match value {
        Canon::Null | Canon::Bool(false) => true,
        Canon::Int(number) => number.to_string() == "0",
        Canon::Float(number) => *number == 0.0,
        Canon::Str(text) => text.is_empty(),
        Canon::List(items) => items.is_empty(),
        Canon::Map(pairs) => pairs.is_empty(),
        _ => false,
    }
}

/// True when Python reads `machine.yaml` or `work/team.yaml` with no error:
/// its sources log one for a file they cannot read, or for a `team` that
/// cannot be walked. An absent or empty file is fine.
fn python_reads(store: &Store<'_>, root: &Path, rel: &str) -> bool {
    let Ok(saved) = store.read_yaml(&root.join(rel), Canon::Null, false) else {
        return false;
    };
    if empty(&saved) {
        return true;
    }
    if !matches!(saved, Canon::Map(_)) {
        return false;
    }
    // The study blocks read the role; a role this cannot read is Python's.
    if rel == "machine.yaml" {
        return careerbrew_setup::machine::role().is_ok();
    }
    rel != "work/team.yaml"
        || crate::steps::rust14::get(&saved, "team").is_none_or(|team| {
            empty(team) || matches!(team, Canon::List(_) | Canon::Str(_) | Canon::Map(_))
        })
}

fn watch_extra(root: &Path, examples: &[(String, String)], rel: &str) -> bool {
    crate::steps::rust28c::output_terms_file(rel)
        // Feed preflight checks the live declaration before a pull.
        || matches!(rel, "work/connectors.yaml" | careerbrew_web::watch_input::LIVE_SOURCES)
        || daily_record(root, rel)
        || served_extra(root, examples, rel)
        || results_file(rel)
        // The git source keeps one entry for each repository head.
        || (rel.starts_with("cache/") && rel.ends_with(".json"))
        // The projects and the record of their memory files.
        || matches!(rel, "work/projects.yaml" | "work/.projects.yaml.lock")
        || matches!(rel, "work/memory-sync.json" | "work/.memory-sync.lock")
        // The standup page keeps the agent notes beside its rows.
        || matches!(rel, "work/standup.json" | "work/standup-notes.json" | "work/.standup-notes.json.lock")
        // The inbox merge reads them.
        || rel == "day/signal-resets.json"
        // The sent updates the cycle learns from, and the drafts beside them.
        || rel.starts_with("day/pm-")
        // A watch turn reads neither the startup stamp nor the render record.
        || matches!(rel, "work/update-success.json" | "work/update-chat.json")
        // The watcher uses search.json, never the career center's target or weekly plan.
        || matches!(rel, "jobs/daily-scan.json" | "jobs/inbox.jsonl" | "jobs/target.yaml" | "jobs/search-plan.json")
        || rel.starts_with("career-ops/")
        // The weekly numbers keep their machine id and review rows.
        || matches!(rel, "metrics-share.json" | "review.jsonl" | ".review.jsonl.lock")
}

/// `day/<YYYY-MM-DD>.jsonl`: one day's results. A turn reads only today's.
fn results_file(rel: &str) -> bool {
    rel.strip_prefix("day/")
        .and_then(|name| name.strip_suffix(".jsonl"))
        .is_some_and(|day| day.len() == 10 && careerbrew_day::iso_day(day).is_ok())
}

/// Check the source inputs and the rebuild before writing any checkpoint.
/// A home with work takes the work turn's plan, as the loop does.
fn prepare_cycle(
    ctx: &Ctx,
    vault: &careerbrew_vault::transfer::Context,
    examples: &[(String, String)],
    extra: &dyn Fn(&str) -> bool,
) -> Option<refresh::Refresh> {
    if !crate::steps::rust18::same_repo() {
        return watch_blame("Cannot match the program to this checkout");
    }
    if !review_clock_ok() {
        return watch_blame("Cannot use the clock override");
    }
    let store = vault.store();
    // The owner's profile only adds redaction terms: no turn reads it
    // for what it writes. Any other edited file may change the turn.
    unedited(&store, &ctx.root, examples, false, |_| {
        turn_settings(&store)
            .filter(|ok| *ok)
            .or_else(|| watch_blame("Cannot use the watcher settings"))
    })
    .or_else(|| watch_blame("Cannot check the inputs for this turn"))?;
    read_as_python(ctx, &store).or_else(|| watch_blame("Cannot check the inputs for this turn"))?;
    // Both log builders call this as they walk the saved records. Name a
    // damaged record at the rejection, before the outer check names the log.
    let log_input = |rel: &str| {
        let allowed = extra(rel);
        if !allowed
            && rel == handover::WATCH_TODAY
            && crate::steps::rust23::watch_damage::unreadable(&store, &ctx.root, rel).is_some()
        {
            let _ = watch_blame::<()>(handover::WATCH_TODAY);
        }
        allowed
    };
    if work_home(ctx, &store)? {
        return refresh::plan_work(ctx, &store, vault, false, &log_input, None)
            .or_else(|| watch_blame("Cannot check the inputs for this turn"));
    }
    let cycle = refresh::plan(
        ctx,
        &store,
        vault,
        false,
        crate::steps::rust28c::daylog::Caller::Watch,
    )
    .or_else(|| watch_blame("Cannot check the inputs for this turn"))?;
    if cycle.calendar_error.is_none() {
        crate::steps::rust28c::prepare_save(ctx, true, &log_input)
            .or_else(|| watch_blame("Cannot build today's log"))?;
    }
    Some(cycle)
}

/// A home with work, or with a source that the turn collects evidence from.
fn work_home(ctx: &Ctx, store: &Store<'_>) -> Option<bool> {
    use crate::steps::rust28c::{watch_source, WatchSource};
    let today = crate::steps::rust18::py_now(ctx)
        .or_else(|| watch_blame("Cannot confirm the local date"))?
        .date_naive()
        .to_string();
    Some(
        holds_work(&ctx.root, &today)
            || careerbrew_web::watch_input::invalid_sources(store, &ctx.root).is_some()
            || careerbrew_web::watch_input::invalid_rules(store, &ctx.root)
            || crate::steps::rust28b2_collect::any_source(&ctx.root, store)
                .or_else(|| watch_blame("Cannot list evidence sources"))?
            // A calendar or mailbox can create the first result in an empty home.
            || matches!(watch_source(store, &ctx.root, "calendar"), Some(WatchSource::Linked | WatchSource::Local))
            || matches!(watch_source(store, &ctx.root, "mail"), Some(WatchSource::Mail)),
    )
}

/// `day watch once` runs the cycle outside work hours and does not send
/// the loop's plan and next-step notices.
pub(in super::super::super) fn watch_once(ctx: &Ctx) -> Option<Outcome> {
    let vault = careerbrew_vault::transfer::Context::from_env().ok();
    ctx.guard(vault.is_none(), "home");
    let vault = vault.or_else(|| handover::blame("data folder is unavailable"))?;
    if let Some(problem) = crate::steps::rust23::watch_damage::manual_turn(ctx, &vault) {
        return Some(crate::steps::rust23::watch_damage::stop(problem));
    }
    if let Some(stop) = crate::steps::rust28c::watch_problem(&vault.store(), &ctx.root) {
        return Some(stop);
    }
    if let Some(out) = run_once(ctx, &vault) {
        return Some(out);
    }
    if let Some((code, problem)) = handover::watch_record_error() {
        return Some(Outcome {
            code,
            ..crate::steps::rust23::watch_damage::stop(problem)
        });
    }
    if let Some(problem) =
        crate::steps::rust23::watch_damage::manual_files(&vault.store(), &ctx.root)
    {
        handover::clear_blame();
        return Some(crate::steps::rust23::watch_damage::stop(problem));
    }
    debug_assert!(handover::blamed(), "unnamed day watch once refusal");
    None
}

fn work_extra(root: &Path, examples: &[(String, String)], rel: &str) -> bool {
    watch_extra(root, examples, rel)
        || refresh::WORK_RECORDS.contains(&rel)
        || rel == "work/feed/originals.jsonl"
}

/// The turn of `watch_once` after its input checks. None refuses.
fn run_once(ctx: &Ctx, vault: &careerbrew_vault::transfer::Context) -> Option<Outcome> {
    let terms = ctx
        .say_terms()
        .or_else(|| handover::blame("redaction rules or error text"))?;
    let examples =
        super::examples().or_else(|| handover::blame("Cannot check the inputs for this turn"))?;
    // The work turn also serves the kept records `read_as_python` checked.
    let work = handover::watch_preflight(|| work_home(ctx, &vault.store()))?;
    let extra = |rel: &str| {
        if work {
            work_extra(&ctx.root, &examples, rel)
        } else {
            watch_extra(&ctx.root, &examples, rel)
        }
    };
    let cycle = handover::watch_preflight(|| prepare_cycle(ctx, vault, &examples, &extra))?;
    // The loop says this in `turn`; a manual turn does not pass through it.
    if let Some(line) = day_folder_held(&ctx.root) {
        eprintln!("{line}");
    }
    let (line, code) = match cycle.run(ctx, &vault.store(), &extra) {
        Ok(stats) => (
            format!(
                "cycle: {} new result(s), {} ms CPU, {:?} MB peak memory",
                stats.added, stats.cpu_ms, stats.rss_mb
            ),
            0,
        ),
        Err(step) => (format!("error: the {step} step failed (breaks US-26)"), 1),
    };
    Some(Outcome {
        stdout: crate::steps::say_text(&line, &terms),
        stderr: crate::steps::rust23::watch_damage::loops_warning(&vault.store(), &ctx.root)
            + &crate::steps::rust23::watch_damage::skipped_sources(
                &vault.store(),
                &ctx.root,
                &cycle.unread,
            ),
        code,
        emit_event: true,
    })
}

/// The line for a turn that finds the `day` folder held for two seconds, as a
/// `day loop run` from before an update holds it (#3309). Saving today's plan
/// or log waits for that folder.
fn day_folder_held(root: &Path) -> Option<&'static str> {
    let folder = File::open(root.join("day")).ok()?;
    let start = Instant::now();
    while matches!(folder.try_lock(), Err(std::fs::TryLockError::WouldBlock)) {
        if start.elapsed() >= Duration::from_secs(2) {
            return Some("watcher: another program holds the day folder, so saving today's plan or log waits. If `day loop run` started before an update, stop it and start it again (breaks US-26)");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    None
}

/// `watch._maybe_plan`: once a day, count the saved plan and say it is ready.
fn maybe_plan(
    ctx: &Ctx,
    store: &Store<'_>,
    today: &str,
    plan: &Path,
    notify: SuggestionNotifier<'_>,
) -> Option<()> {
    let root = ctx.root.as_path();
    let state = read_state(store, root)?;
    if get_pair(&state, "last_plan_day") == Some(&key(today)) {
        return Some(());
    }
    let Canon::Map(saved) = store.read_json(plan, Canon::Null, false).ok()? else {
        return None;
    };
    let count = |name: &str| match get_pair(&saved, name) {
        Some(Canon::List(items)) => Some(items.len()),
        _ => None,
    };
    let (tasks, meetings) = (count("schedule")?, count("meetings")?);
    emit_fields(
        root,
        "day.plan",
        &[
            ("meetings", canon_int(meetings)),
            ("status", key("ok")),
            ("tasks", canon_int(tasks)),
        ],
    );
    update_state(store, root, vec![("last_plan_day", key(today))])?;
    notify(root, &plan_notice(&saved, tasks, meetings))
}

fn plan_notice(saved: &[(Canon, Canon)], tasks: usize, meetings: usize) -> String {
    if let Some(Canon::List(errors)) = get_pair(saved, "calendar_errors") {
        let notes = errors.iter().filter_map(|error| match error {
            Canon::Str(note) => Some(note.as_str()),
            _ => None,
        });
        if let Some(repair) = careerbrew_day::page::saved_calendar_repair(notes) {
            let known = match meetings {
                0 => String::new(),
                1 => ", 1 known meeting".into(),
                n => format!(", {n} known meetings"),
            };
            return format!(
                "{repair} Today's plan has {tasks} task(s){known}. Free time is unknown."
            );
        }
    }
    format!(
        "Today's plan is ready: {tasks} task(s) around {meetings} meeting(s). Run: careerbrew day plan"
    )
}

/// The stamp and row count of the last cycle.
fn last_cycle(store: &Store<'_>, root: &Path) -> (String, u64) {
    let state = read_state(store, root).unwrap_or_default();
    let Some(Canon::Map(last)) = get_pair(&state, "last_cycle") else {
        return (String::new(), 0);
    };
    let at = match get_pair(last, "at") {
        Some(Canon::Str(at)) => at.clone(),
        _ => String::new(),
    };
    let added = match get_pair(last, "added") {
        Some(Canon::Int(n)) => n.to_string().parse().unwrap_or(0),
        _ => 0,
    };
    (at, added)
}

/// The child keeps the watcher's lock: if this process is killed, no second
/// watcher starts a cycle while the child still runs one.
fn keep_lock(cmd: &mut Command, lock: &File) {
    let fd = lock.as_raw_fd();
    // SAFETY: fcntl is async-signal-safe; it clears close-on-exec on the
    // child's copy of a descriptor that stays open until the child ends.
    unsafe {
        cmd.pre_exec(move || match libc::fcntl(fd, libc::F_SETFD, 0) {
            -1 => Err(std::io::Error::last_os_error()),
            _ => Ok(()),
        });
    }
}

/// One Python process runs the turn. Returns the new rows when a cycle ran.
fn python_turn(store: &Store<'_>, root: &Path, interval: Option<u64>, lock: &File) -> Option<u64> {
    let Some(python) = crate::steps::rust28a::checkout_python() else {
        log(&format!(
            "watcher: a turn needs Python and none was found; steps skipped: {STEPS}"
        ));
        return None;
    };
    log(&format!(
        "watcher: a turn starts Python; steps not native here: {STEPS}"
    ));
    let before = last_cycle(store, root);
    let mut cmd = Command::new(python);
    cmd.args(["-m", "careerbrew.day.watch", "--turn"]);
    keep_lock(&mut cmd, lock);
    if let Some(every) = interval {
        cmd.arg(format!("--interval={every}"));
    }
    // Its own group, so the limit stops what the turn started too. A stop
    // signal waits for the turn, as in Python's loop.
    cmd.process_group(0);
    let limit = std::env::var("CAREERBREW_TURN_LIMIT_S")
        .ok()
        .and_then(|s| s.parse().ok())
        .map_or(TURN_LIMIT, Duration::from_secs);
    match bounded(cmd, limit) {
        Some(Ended::Status(status)) if status.success() => {}
        Some(Ended::Stopped) => log(&format!(
            "watcher: the Python turn ran over {} s and was stopped",
            limit.as_secs()
        )),
        _ => log("watcher: the Python turn failed"),
    }
    let after = last_cycle(store, root);
    (after != before).then_some(after.1)
}

/// `watch.turn(interval)`: the new rows when a cycle ran, else None.
fn turn(
    ctx: &Ctx,
    vault: &careerbrew_vault::transfer::Context,
    interval: Option<u64>,
    lock: &File,
    notify: SuggestionNotifier<'_>,
    wake_in: &mut Option<u64>,
    told: &mut Vec<&'static str>,
) -> Option<u64> {
    *wake_in = None;
    let store = &vault.store();
    let state = read_state(store, &ctx.root)?;
    if get_pair(&state, "state") != Some(&key("on")) {
        return None;
    }
    crate::steps::work_repair::turn(ctx, store, log);
    if interval.is_some() {
        if let Some(problem) = interval_problem(ctx, store) {
            log(&problem);
            return Some(0);
        }
    }
    if let Some(problem) = crate::steps::rust23::watch_damage::background(ctx, vault) {
        log(&problem);
        return Some(0);
    }
    if let Some(stop) = crate::steps::rust28c::watch_problem(store, &ctx.root) {
        log(stop.stderr.trim_end());
        return Some(0);
    }
    if let Some(line) = day_folder_held(&ctx.root) {
        log(line);
    }
    let mut unread = Vec::new();
    let rows = cycle(ctx, vault, interval, lock, notify, &mut unread);
    warn_once(store, &ctx.root, &unread, told);
    // After every hand-over to Python is decided, so this step has written
    // nothing when Python starts. Outside work hours too: a standup can open
    // the day.
    // The unreadable list may hold a moved Outlook standup.
    if careerbrew_web::watch_input::invalid_sources(store, &ctx.root).is_none() {
        *wake_in = standup_step::tick(ctx, vault, notify);
    }
    rows
}

/// Log each damaged file once. `told` lives as long as this watcher process
/// and drops a file when it reads again, so new damage is logged again.
fn warn_once(
    store: &Store<'_>,
    root: &Path,
    unread: &[&'static str],
    told: &mut Vec<&'static str>,
) {
    use crate::steps::rust23::watch_damage;
    // A source that is not due is not read, so absence here is no repair.
    told.retain(|file| watch_damage::still_damaged(store, root, file));
    let loops = watch_damage::loops_warning(store, root);
    if !loops.is_empty() && !told.contains(&"day/loops.json") {
        log(loops.trim_end());
        told.push("day/loops.json");
    }
    for &file in unread {
        if !told.contains(&file) {
            log(watch_damage::skipped_sources(store, root, &[file]).trim_end());
            told.push(file);
        }
    }
}

/// The rest of a turn: the work-hours gate, then the cycle.
fn cycle(
    ctx: &Ctx,
    vault: &careerbrew_vault::transfer::Context,
    interval: Option<u64>,
    lock: &File,
    notify: SuggestionNotifier<'_>,
    unread: &mut Vec<&'static str>,
) -> Option<u64> {
    let store = &vault.store();
    use chrono::Datelike;
    let now = match interval {
        None => Some(crate::steps::rust18::py_now(ctx)?.naive_local()),
        Some(_) => None,
    };
    let weekend = now.is_some_and(|time| time.weekday().number_from_monday() > 5);
    let Some(s) = settings(ctx, store, weekend) else {
        if let Some(problem) = careerbrew_web::watch_input::plugin_lock(store, &ctx.root) {
            log(&problem);
            return Some(0);
        }
        return python_turn(store, &ctx.root, interval, lock);
    };
    if let Some(now) = now {
        let day = (now.date() - chrono::NaiveDate::default()).num_days();
        // A scheduled day does not need the weekend override.
        let Some(weekends) = s
            .weekends
            .or_else(|| s.schedule.workday(day).then_some(false))
        else {
            log("watcher: weekend collection skipped. Run `careerbrew data edit settings.yaml` and set `watch_weekends: true` or `watch_weekends: false` (breaks US-26)");
            return Some(0);
        };
        match in_work_hours(now, &s.start, &s.end, weekends, &s.schedule) {
            Some(true) => {}
            Some(false) => return None,
            // Python's turn stops here before it writes; no need to start it.
            None if stops_python(&s.start) || stops_python(&s.end) => {
                let (name, example) = if stops_python(&s.start) {
                    ("work_start", "09:00")
                } else {
                    ("work_end", "17:30")
                };
                log(&format!("watcher: {name} is not a time; fix it with `careerbrew config set {name} {example}` (breaks US-26)"));
                return None;
            }
            None => return python_turn(store, &ctx.root, interval, lock),
        }
    }
    let rows = native_turn(ctx, interval.is_some(), &s, notify, unread).or_else(|| {
        handover::clear_blame();
        python_turn(store, &ctx.root, interval, lock)
    });
    // The one scheduler also brings the daily lesson (#279); off by default.
    if rows.is_some() {
        crate::steps::rust21::remind_daily_lesson(ctx, vault);
    }
    rows
}

/// `watch._announce`: put this loop's pid in `LOOP_LOCK`, locked before the
/// file gets its name, so no reader sees it without its owner.
fn announce(root: &Path) -> Option<File> {
    let pid = std::process::id();
    let tmp = root.join(format!("day/watch.loop.{pid}.lock"));
    let mut fh = File::create(&tmp).ok()?;
    fh.try_lock().ok()?;
    write!(fh, "{pid}").ok()?;
    std::fs::rename(&tmp, root.join(LOOP_LOCK)).ok()?;
    Some(fh)
}

/// `watch._hold_lock`: the exclusive lock of the one watcher.
fn hold_lock(root: &Path, wait: Duration) -> Option<File> {
    let day = root.join("day");
    std::fs::create_dir_all(&day).ok()?;
    let fh = OpenOptions::new()
        .read(true)
        .append(true)
        .create(true)
        .open(day.join("watch.lock"))
        .ok()?;
    let start = Instant::now();
    loop {
        match fh.try_lock() {
            Ok(()) => return Some(fh),
            Err(std::fs::TryLockError::WouldBlock) => {}
            Err(std::fs::TryLockError::Error(_)) => return None,
        }
        // Only a watcher refuses this start; a status probe is waited out.
        let waited = start.elapsed();
        if waited >= wait && (watch_running(root) != Some(false) || waited >= PROBE_WAIT) {
            return None;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn walk(dir: &Path, out: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        // A linked folder is not followed: a link loop would never end.
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            walk(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "py") {
            out.extend(stamp_of(&path));
        }
    }
}

fn stamp_of(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    let changed = meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH);
    Some(format!(
        "{}:{}:{}",
        path.display(),
        meta.len(),
        changed.ok()?.as_nanos()
    ))
}

fn code_dir() -> Option<PathBuf> {
    match std::env::var_os("CAREERBREW_CODE_DIR") {
        Some(dir) if !dir.is_empty() => Some(PathBuf::from(dir)),
        _ => Some(crate::checkout()?.into()).map(|root: PathBuf| root.join("src/careerbrew")),
    }
}

/// `watch.code_stamp`, plus this binary: a change of either reloads.
fn code_stamp(binary: &Path) -> String {
    let mut parts = Vec::new();
    if let Some(dir) = code_dir() {
        walk(&dir, &mut parts);
    }
    parts.sort();
    parts.extend(stamp_of(binary));
    careerbrew_day::sha256_hex(&parts.join("\n"))
}

/// How a bounded child ended.
enum Ended {
    Status(ExitStatus),
    /// It ran over its limit, and its process group was killed.
    Stopped,
}

/// Run `cmd`, which leads its own process group, for at most `limit`. None
/// when it did not start. No pipe: a child cannot block on output that
/// nothing reads.
fn bounded(mut cmd: Command, limit: Duration) -> Option<Ended> {
    let mut child = cmd.spawn().ok()?;
    let until = Instant::now() + limit;
    let mut said = false;
    while Instant::now() < until {
        if !said && STOP.load(Ordering::SeqCst) {
            said = true;
            log("watcher: stopping once the running step ends");
        }
        match child.try_wait() {
            Ok(Some(status)) => return Some(Ended::Status(status)),
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(_) => break,
        }
    }
    let group = i32::try_from(child.id()).ok()?;
    // SAFETY: the child is not reaped yet, so its group id is still its own.
    unsafe { libc::kill(-group, libc::SIGKILL) };
    let _ = child.wait();
    Some(Ended::Stopped)
}

/// The exit status of a check whose output nobody reads, within Python's 60 s.
fn check(mut cmd: Command) -> Option<ExitStatus> {
    cmd.stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);
    match bounded(cmd, Duration::from_secs(60))? {
        Ended::Status(status) => Some(status),
        Ended::Stopped => None,
    }
}

/// `watch.precheck`: a broken update keeps the old code running.
fn precheck() -> bool {
    const CHECK: &str = "import pathlib, sys\nfor p in pathlib.Path(sys.argv[1]).rglob('*.py'):\n    compile(p.read_text(encoding='utf-8'), str(p), 'exec')\nimport careerbrew.day.watch, careerbrew.cli\n";
    let custom = std::env::var("CAREERBREW_RELOAD_PRECHECK").unwrap_or_default();
    let mut words = custom.split_whitespace();
    let cmd = match words.next() {
        Some(program) => {
            let mut cmd = Command::new(program);
            cmd.args(words);
            cmd
        }
        None => {
            // Without Python there is no Python code to break, and the
            // binary has its own check.
            let Some(python) = crate::steps::rust28a::checkout_python() else {
                return true;
            };
            let Some(dir) = code_dir() else {
                return false;
            };
            // Without a Python file there is nothing to check: a checkout
            // without `src/` (#2244), or the `__pycache__` folders that stay
            // after Python leaves (#3058).
            let mut sources = Vec::new();
            walk(&dir, &mut sources);
            if sources.is_empty() {
                return true;
            }
            let mut cmd = Command::new(python);
            cmd.args(["-c", CHECK]).arg(dir);
            cmd
        }
    };
    check(cmd).is_some_and(|status| status.success())
}

/// Older watchers ignore the extra argument and return 86. Only a watcher
/// that promises to unblock signals can inherit a blocked mask.
fn probe_watcher(binary: &Path) -> Option<Handoff> {
    let mut cmd = Command::new(binary);
    cmd.args(["__day-watch", "--probe", DEFERRED_PROBE]);
    match check(cmd)?.code()? {
        PROBE_CODE => Some(Handoff::Legacy),
        DEFERRED_CODE => Some(Handoff::Deferred),
        _ => None,
    }
}

fn emit_status(root: &Path, event: &str, status: &str) {
    emit_fields(root, event, &[("status", key(status))]);
}

/// `careerbrew-native __day-watch [--interval=N] [--turns=N]`; `--turns` is
/// `loop(max_cycles=N)`. Returns the exit code.
pub fn run_watcher(args: &[String]) -> i32 {
    run_loop(args, &pop_up)
}

/// Run one background turn with the redacted mail, plan and suggestion notices sent to a callback
/// instead of the platform presenter.
pub fn watch_turn_with_notifier(send: &dyn Fn(&[String]) -> Option<()>) -> i32 {
    run_loop(
        &["--interval=1".into(), "--turns=1".into()],
        &|root, message| refresh::pop_up_through(root, message, send),
    )
}

fn run_loop(args: &[String], notify: SuggestionNotifier<'_>) -> i32 {
    if args.iter().any(|a| a == "--probe") {
        return if args.iter().any(|a| a == DEFERRED_PROBE) {
            DEFERRED_CODE
        } else {
            PROBE_CODE
        };
    }
    let number = |flag: &str| {
        args.iter()
            .find_map(|a| a.strip_prefix(flag))
            .and_then(|n| n.parse::<u64>().ok())
            .filter(|n| *n > 0)
    };
    let (interval, turns) = (number("--interval="), number("--turns="));
    let start_only = args.first().is_some_and(|arg| arg == "--start");
    let get = |name: &str| std::env::var(name).ok();
    let env = Env {
        columns: get("COLUMNS"),
        stdout_is_terminal: false,
        caps: events::Caps::from_env(get),
    };
    let (Some(root), Ok(reg)) = (env.caps.data_root(), Registry::load()) else {
        log("error: the watcher cannot read its data root or registry (breaks US-26)");
        return 1;
    };
    std::env::set_var("CAREERBREW_HOME", &root);
    let ctx = Ctx {
        env: &env,
        root: root.clone(),
        reg: &reg,
        reason: Default::default(),
    };
    // An exec resumes a running watcher. Let its turn report a bad edit
    // and retry it, just as it would without a reload.
    // An older caller already counted this reload and left signals enabled.
    let handoff = match get("CAREERBREW_RELOADED").as_deref() {
        Some("1") if !start_only => Some(Handoff::Legacy),
        Some("2") if !start_only => Some(Handoff::Deferred),
        _ => None,
    };
    std::env::remove_var("CAREERBREW_RELOADED");
    if handoff.is_none() && interval.is_some() {
        if let Ok(vault) = careerbrew_vault::transfer::Context::from_env() {
            if let Some(problem) = interval_problem(&ctx, &vault.store()) {
                eprintln!("{problem}");
                return 1;
            }
        }
    }
    if start_only {
        if !crate::steps::rust18::named_same_repo() {
            return crate::UNSUPPORTED;
        }
        let Ok(vault) = careerbrew_vault::transfer::Context::from_env() else {
            return crate::UNSUPPORTED;
        };
        let interval = interval.and_then(|n| i64::try_from(n).ok());
        return match start(&ctx, &vault.store(), interval) {
            Some(Ok(_)) => 0,
            Some(Err(stuck)) => {
                if let Some(pid) = stuck {
                    eprintln!("error: {}", super::stuck_watcher(pid));
                }
                1
            }
            None => crate::UNSUPPORTED,
        };
    }
    watch(&ctx, interval, turns, notify, handoff).unwrap_or_else(|message| {
        log(&format!("error: {message}"));
        1
    })
}

fn watch(
    ctx: &Ctx,
    interval: Option<u64>,
    turns: Option<u64>,
    notify: SuggestionNotifier<'_>,
    handoff: Option<Handoff>,
) -> Result<i32, &'static str> {
    const STATE: &str = "cannot read or write the watcher state (breaks US-26)";
    let root = ctx.root.as_path();
    let reloaded = handoff.is_some();
    // Lock first: a second watcher fails before any other side effect. After
    // a reload the old image's lock closes on exec.
    let wait = Duration::from_secs(if reloaded { 5 } else { 0 });
    let lock = hold_lock(root, wait)
        .ok_or("another watcher is already running (see `careerbrew day watch status`)")?;
    // SAFETY: the handler only stores to atomics; getpriority and nice only
    // read and lower this process's own priority.
    unsafe {
        for signum in [SIGINT, SIGTERM, SIGUSR1, SIGUSR2] {
            signal(signum, on_signal);
        }
        if getpriority(0, 0) < 10 {
            nice(10);
        }
    }
    if handoff == Some(Handoff::Deferred) && !control_mask(libc::SIG_UNBLOCK) {
        return Err("cannot restore watcher signals after reload (breaks US-30)");
    }
    // After the handlers: a signal to an announced loop must not end it.
    let _announced = announce(root).ok_or(STATE)?;
    let vault = careerbrew_vault::transfer::Context::from_env().map_err(|_| STATE)?;
    let store = vault.store();
    let binary = careerbrew_vault::checkout::exe().ok_or("cannot find this binary")?;
    let mut stamp = code_stamp(&binary);
    let mut fields = vec![
        ("pid", Canon::Int(i64::from(std::process::id()).into())),
        ("code_stamp", key(&stamp)),
    ];
    if handoff == Some(Handoff::Deferred) {
        // Status readers can request another reload as soon as this count
        // changes. Publish it only after the replacement can take signals.
        record_reload(&store, root, fields).ok_or(STATE)?;
    } else {
        if !reloaded {
            fields.push(("started_at", key(&now_stamp())));
        }
        update_state(&store, root, fields).ok_or(STATE)?;
    }
    emit_status(
        root,
        "day.watch.start",
        if reloaded { "reloaded" } else { "ok" },
    );
    let base = interval.unwrap_or_else(|| saved_interval(&store));
    let mut every = base;
    let mut ran = 0;
    let mut told = Vec::new();
    while !STOP.load(Ordering::SeqCst) || called_back(&store, root) {
        // Cleared before any read: a signal during this pass skips the sleep.
        WAKE.store(false, Ordering::SeqCst);
        if RELOAD.swap(false, Ordering::SeqCst) || code_stamp(&binary) != stamp {
            reload(&store, root, &binary, interval);
            stamp = code_stamp(&binary);
        }
        let state = read_state(&store, root).ok_or(STATE)?;
        if get_pair(&state, "state") == Some(&key("off")) {
            break;
        }
        if get_pair(&state, "state") == Some(&key("paused")) {
            log("watcher: paused");
        }
        let mut wake_in = None;
        if let Some(added) = turn(
            ctx,
            &vault,
            interval,
            &lock,
            notify,
            &mut wake_in,
            &mut told,
        ) {
            every = next_wait(base, every, added);
            ran += 1;
            if turns == Some(ran) {
                break;
            }
        }
        // Wake when the standup page window opens (#100).
        let pause = wake_in.map_or(every, |seconds| seconds.min(every));
        let until = Instant::now() + Duration::from_secs(pause);
        while Instant::now() < until && !WAKE.load(Ordering::SeqCst) && !STOP.load(Ordering::SeqCst)
        {
            let left = until.saturating_duration_since(Instant::now());
            std::thread::sleep(left.min(Duration::from_millis(200)));
        }
    }
    // A data root removed under the watcher stays removed.
    if root.is_dir() {
        update_state(&store, root, vec![("pid", Canon::Null)]).ok_or(STATE)?;
        emit_status(root, "day.watch.stop", "ok");
    }
    // The standalone watcher reports clean shutdown. Bounded turns only
    // print diagnostics, and a closed log must not turn success into failure.
    if turns.is_none() {
        log(r#"{"exit": "ok"}"#);
    }
    Ok(0)
}

/// `off`, then `on` during a long turn: `on` saw this loop's lock and only
/// woke it, so this loop stays (#3058).
fn called_back(store: &Store<'_>, root: &Path) -> bool {
    let back = CALLED_BACK.swap(false, Ordering::SeqCst)
        && read_state(store, root)
            .is_some_and(|state| get_pair(&state, "state") == Some(&key("on")));
    if back {
        STOP.store(false, Ordering::SeqCst);
    }
    back
}

/// A sender can validate the old loop lock and signal the same PID after
/// exec. The calling thread's signal mask survives exec, but handlers do
/// not. Keep wake and reload pending until the new loop installs them.
fn control_mask(how: libc::c_int) -> bool {
    // SAFETY: sigemptyset initializes the local set before use. Both
    // signals are valid and the optional previous mask is not requested.
    unsafe {
        let mut set = std::mem::MaybeUninit::<libc::sigset_t>::uninit();
        libc::sigemptyset(set.as_mut_ptr()) == 0
            && libc::sigaddset(set.as_mut_ptr(), SIGUSR1) == 0
            && libc::sigaddset(set.as_mut_ptr(), SIGUSR2) == 0
            && libc::pthread_sigmask(how, set.as_ptr(), std::ptr::null_mut()) == 0
    }
}

/// The caller counts a legacy handoff. The replacement counts a deferred one.
fn record_reload(store: &Store<'_>, root: &Path, mut fields: Vec<(&str, Canon)>) -> Option<()> {
    update_state_with(store, root, |state| {
        let reloads = match get_pair(state, "reloads") {
            Some(Canon::Int(n)) => n.to_string().parse::<i64>().unwrap_or(0),
            _ => 0,
        };
        fields.extend([
            ("reloads", Canon::Int(reloads.saturating_add(1).into())),
            ("reloaded_at", key(&now_stamp())),
            ("reload_error", Canon::Null),
        ]);
        Some(fields)
    })?;
    emit_status(root, "day.watch.reload", "ok");
    Some(())
}

/// Replace this process with the updated code when it passes the check:
/// same pid, same state file, same results.
fn reload(store: &Store<'_>, root: &Path, binary: &Path, interval: Option<u64>) {
    let failed = if !precheck() {
        "the updated code failed its import check; still running the previous version"
    } else if let Some(handoff) = probe_watcher(binary) {
        let mut cmd = Command::new(binary);
        cmd.arg("__day-watch");
        if let Some(every) = interval {
            cmd.arg(format!("--interval={every}"));
        }
        if handoff == Handoff::Legacy {
            if record_reload(store, root, Vec::new()).is_some() {
                let _ = cmd.env("CAREERBREW_RELOADED", "1").exec();
            }
        } else if control_mask(libc::SIG_BLOCK) {
            let _ = cmd.env("CAREERBREW_RELOADED", "2").exec();
            // Only a failed exec returns to the old loop.
            if !control_mask(libc::SIG_UNBLOCK) {
                log("watcher: cannot restore signals after failed reload (breaks US-30)");
            }
        }
        "the updated binary did not start; still running the previous version"
    } else {
        "the updated binary cannot run the watcher; still running the previous version"
    };
    update_state(store, root, vec![("reload_error", key(failed))]);
    emit_status(root, "day.watch.reload", "failed");
    let _ = pop_up(
        root,
        "careerbrew update failed its check; the watcher keeps running the previous version",
    );
}

#[test]
fn every_day_input_has_a_watch_decision() {
    use crate::steps::{rust15, rust28c::daylog};
    use std::fs;

    // The store reads its root from the environment. Isolate it from other tests.
    if std::env::var_os("CB_WATCH_INPUT_TEST").is_none() {
        let home = tempfile::tempdir().unwrap();
        let result = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                std::thread::current().name().unwrap(),
                "--nocapture",
            ])
            .env_clear()
            .env("HOME", home.path())
            .env("CAREERBREW_HOME", home.path().join("records"))
            .env("CB_WATCH_INPUT_TEST", "1")
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
        return;
    }
    let root = PathBuf::from(std::env::var_os("CAREERBREW_HOME").unwrap());
    fs::create_dir(&root).unwrap();
    fs::write(root.join(".plaintext"), "").unwrap();
    let samples = [
        "plugins/sample/plugin.yaml",
        "ladders/sample.yaml",
        "work/agents/events.jsonl",
        "work/live/state.json",
        "day/handoff-2026-12-02.json",
        "day/log-2026-12-02.md",
        "day/plan-2026-12-02.json",
        "day/pm-2026-12-02.md",
        "day/work-2026-12-02.json",
        "day/2026-12-02.jsonl",
        "out/reports/job-switch-sample.json",
    ];
    // Without a lock the watcher cannot verify plugin inputs.
    let refused = ["plugins/sample/plugin.yaml"];
    let extra = |rel: &str| work_extra(&root, &[], rel);
    for rel in rust15::DAY_INPUTS
        .iter()
        .flat_map(|names| names.iter().copied())
        .chain(samples)
    {
        assert!(rust15::day_input(rel), "{rel}");
        let path = root.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        // Use a nonempty lock so the general empty-lock rule cannot mask a gap.
        fs::write(&path, if rel.ends_with(".lock") { "held" } else { "" }).unwrap();
        assert_eq!(
            daylog::accepts_watch_inputs(&root, &extra),
            !refused.contains(&rel),
            "{rel}"
        );
        if rel != ".plaintext" {
            fs::remove_file(path).unwrap();
        }
    }
}

#[cfg(test)]
#[test]
fn a_refused_background_turn_leaves_no_cause_for_the_next_refusal() {
    // Isolate the watcher's environment in a child.
    if std::env::var_os("WATCH_REFUSAL_CHILD").is_some() {
        let env = Env {
            columns: None,
            stdout_is_terminal: false,
            caps: events::Caps::from_env(|name| std::env::var(name).ok()),
        };
        let ctx = Ctx {
            env: &env,
            root: env.caps.data_root().unwrap(),
            reg: &Registry::load().unwrap(),
            reason: Default::default(),
        };
        let vault = careerbrew_vault::transfer::Context::from_env().unwrap();
        let lock = hold_lock(&ctx.root, Duration::ZERO).unwrap();
        // Seed the thread so this catches a missing clear even outside manual
        // preflight. The full loop retries refused cycles indefinitely.
        let cause = "cpu_history field";
        handover::blame::<()>(cause);
        assert_eq!(
            cycle(&ctx, &vault, Some(1), &lock, &pop_up, &mut Vec::new()),
            None
        );
        assert!(!crate::handover::blamed());
        let next = crate::handover::refuse("day.watch", "redaction");
        assert!(next.stderr.contains("redaction rules or error text"));
        assert!(!next.stderr.contains("cpu_history"));
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = careerbrew_vault::test_home::marked(dir.path().join("sample"));
    std::fs::create_dir_all(root.join("day")).unwrap();
    std::fs::write(root.join(".plaintext"), "").unwrap();
    std::fs::write(
        root.join("day/watch.json"),
        r#"{"state":"on","cpu_history":1}"#,
    )
    .unwrap();
    let out = Command::new(std::env::current_exe().unwrap())
        .arg("a_refused_background_turn_leaves_no_cause")
        .env_clear()
        .env("WATCH_REFUSAL_CHILD", "1")
        .env("HOME", dir.path())
        .env("CAREERBREW_HOME", &root)
        .env("CAREERBREW_NOW", "2026-12-03T10:00:00")
        .env("CAREERBREW_NATIVE_PYTHON", "/nonexistent/python")
        .env("TZ", "UTC")
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert!(!root.join("day/cursors.json").exists());
}

#[cfg(test)]
mod popup_tests {
    use super::super::refresh::pop_up_through;

    #[test]
    fn morning_counts_only_complete_calendars() {
        use super::{key, plan_notice, Canon};
        let errors = key("calendar_errors");
        let empty = [(errors.clone(), Canon::List(vec![]))];
        let normal =
            "Today's plan is ready: 2 task(s) around 0 meeting(s). Run: careerbrew day plan";
        assert_eq!(plan_notice(&[], 2, 0), normal);
        assert_eq!(plan_notice(&empty, 2, 0), normal);
        let failed = [(
            errors,
            Canon::List(vec![key(careerbrew_day::meetings::RECONNECT)]),
        )];
        for meetings in [0, 1] {
            let notice = plan_notice(&failed, 2, meetings);
            assert!(notice.contains("Calendar Outlook could not be read. Run `careerbrew connect outlook` in your terminal."));
            assert!(!notice.contains("around") && !notice.contains("0 meeting"));
            if meetings == 1 {
                assert!(notice.contains("1 known meeting"));
            }
        }
    }

    /// The employer of `profile.yaml` and the terms of
    /// `sensitive-terms.txt` leave a pop-up, and the message is one argument.
    /// Both pop-ups go through `pop_up`, which redacts once.
    #[test]
    fn a_suggestion_pop_up_hides_the_terms_of_your_files() {
        let home = tempfile::tempdir().unwrap();
        let root = home.path().canonicalize().unwrap();
        std::env::set_var("CAREERBREW_HOME", &root);
        std::env::set_var("CAREERBREW_KEY_FILE", root.join("backup.key"));
        std::fs::write(root.join(".plaintext"), "").unwrap();
        std::fs::write(root.join("profile.yaml"), "employer: CANARYCORP\n").unwrap();
        // `act` is also inside `[REDACTED]`: a second pass would match it.
        std::fs::write(root.join("sensitive-terms.txt"), "PROJECTZEBRA\nact\n").unwrap();
        let sent = |message: &str| {
            let calls = std::cell::RefCell::new(Vec::new());
            pop_up_through(&root, message, &|given| {
                calls.borrow_mut().push(given.to_vec());
                Some(())
            })
            .unwrap();
            let mut calls = calls.into_inner();
            assert_eq!(calls.len(), 1);
            calls.pop().unwrap()
        };

        let title = r#"migrate PROJECTZEBRA for CANARYCORP "quoted" \"#;
        let args = sent(&super::suggestion_message("task", title, "Work on t001."));
        let (message, script) = args.split_last().unwrap();
        assert!(message.starts_with("Next: migrate"), "{message}");
        assert!(message.contains("\"quoted\""), "{message}");
        let all = args.join(" ");
        assert!(
            !all.contains("PROJECTZEBRA") && !all.contains("CANARYCORP"),
            "{all}"
        );
        assert_eq!(
            script,
            [
                "-e",
                "on run argv",
                "-e",
                r#"display notification (item 1 of argv) with title "careerbrew""#,
                "-e",
                "end run",
            ]
        );

        let args = sent("1 change(s): act now.");
        assert_eq!(args.last().unwrap(), "1 change(s): [REDACTED] now.");
    }
}
