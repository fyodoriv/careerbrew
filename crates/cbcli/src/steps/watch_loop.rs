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
    stopped_watcher, unedited, update_state, watch_ready, watch_running,
};
use crate::args::Parsed;
use crate::registry::Registry;
use crate::steps::unowned::{canon_int, emit_fields, review_clock_ok};
use crate::steps::Ctx;
use crate::{events, Env, Outcome};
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
    let Canon::Map(held) = careerbrew_vault::settings::read_settings(store).ok()? else {
        return Some(false);
    };
    let clock = |text: &str| careerbrew_day::watch::python_hour(text).is_some();
    Some(held.iter().all(|(name, value)| {
        let Canon::Str(name) = name else {
            return false;
        };
        let typed = match name.as_str() {
            "timezone" | "ladder" | "target_level" | "pm_slack" => matches!(value, Canon::Str(_)),
            "work_start" | "work_end" => matches!(value, Canon::Str(at) if clock(at)),
            "serve_port" => matches!(value, Canon::Int(_) | Canon::Str(_)),
            "watch_interval_s" => matches!(value, Canon::Int(_)),
            "start_watch" | "start_web" | "watch_weekends" | "jobs_scan_daily"
            | "metrics_share" | "telemetry" => matches!(value, Canon::Bool(_)),
            "web_server" => matches!(value, Canon::Str(v) if v == "python" || v == "native"),
            "telemetry_consent" => {
                matches!(value, Canon::Str(v) if matches!(v.as_str(), "unset" | "yes" | "no"))
            }
            "pm_send_via" => matches!(value, Canon::Str(v) if v == "slack" || v == "email"),
            "pm_email" => matches!(value, Canon::Str(_)),
            "run_pages" => matches!(value, Canon::Bool(_)),
            "work_steps" => matches!(value, Canon::List(items) if items
                .iter()
                .all(|i| matches!(i, Canon::Str(_) | Canon::Map(_)))),
            "feed_tool_sources" => text_list(value),
            other => daily_setting(other, value),
        };
        typed && refresh::GAP_KEYS.contains(&name.as_str())
    }))
}

/// A setting of daily use that no turn reads, or that the native turn
/// honors, holds the type `config set` writes. Any other name passes here and
/// `GAP_KEYS` decides.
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
        | "agent_quiet_minutes"
        | "work_session_cap"
        | "growth_share_max"
        | "work_claim_minutes"
        | "agent_keep_days"
        | "work_step_timeout"
        | "work_slow_percent"
        | "notify_min_priority"
        | "notify_daily_cap"
        | "notify_batch_minutes"
        | "notify_snooze_minutes"
        | "questions_per_day" => number,
        name if name.starts_with("time_baseline_") => number,
        "pm_report_title"
        | "checkup_artifact_url"
        | "pro_data_url"
        | "standup_time"
        | "standup_tz"
        | "standup_window"
        | "outlook_client_id"
        | "outlook_tenant"
        | "notify_quiet_hours"
        | "work_signin_probe" => {
            matches!(value, Canon::Str(_))
        }
        "inbox_expire_done" | "project_memory_sync" => matches!(value, Canon::Bool(_)),
        "standup_me" | "work_checkouts" | "project_priority" => {
            list(|i| matches!(i, Canon::Str(_)))
        }
        "work_days" | "standup_days" => list(|i| matches!(i, Canon::Int(_))),
        "notify_events" => matches!(value, Canon::Bool(_)),
        "notify_backend" => matches!(value, Canon::Str(v)
            if matches!(v.as_str(), "auto" | "alerter" | "terminal-notifier" | "osascript")),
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

/// A line for `logs/watcher.log`. A full disk must not end the watcher, so
/// a failed write is dropped (`println!` would panic).
fn log(line: &str) {
    let _ = writeln!(std::io::stdout(), "{line}");
}

static WAKE: AtomicBool = AtomicBool::new(false);
static STOP: AtomicBool = AtomicBool::new(false);
static RELOAD: AtomicBool = AtomicBool::new(false);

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
        SIGUSR1 => WAKE.store(true, Ordering::SeqCst),
        SIGUSR2 => {
            RELOAD.store(true, Ordering::SeqCst);
            WAKE.store(true, Ordering::SeqCst);
        }
        _ => STOP.store(true, Ordering::SeqCst),
    }
}

/// The command `day watch on` and the bare start run.
pub(super) fn loop_command(interval: Option<i64>) -> Option<Command> {
    let mut cmd = Command::new(std::env::current_exe().ok()?);
    cmd.arg("__day-watch")
        .env("CAREERBREW_NATIVE_STDOUT_TTY", "0");
    if let Some(every) = interval.filter(|every| *every > 0) {
        cmd.arg(format!("--interval={every}"));
    }
    Some(cmd)
}

/// `careerbrew day watch on [--interval N]`.
pub(in super::super::super) fn watch_on(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let terms = ctx.say_terms()?;
    let context = careerbrew_vault::transfer::Context::from_env().ok()?;
    let store = context.store();
    // Python stops on this file too: say what to do, before any write.
    if state_stops_python(&store, &ctx.root) {
        return stopped_watcher(ctx, &store, &ctx.root, "day.watch");
    }
    let running = match start(ctx, &store, args.int("interval"))? {
        Ok(running) => running,
        Err(()) => {
            return Some(Outcome {
                stdout: "error: the watcher could not start (breaks US-26)\n".into(),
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
fn start(ctx: &Ctx, store: &Store<'_>, interval: Option<i64>) -> Option<Result<bool, ()>> {
    // Python can fall back to UTC when the native clock gives no answer.
    crate::steps::rust18::py_now(ctx)?;
    let running = watch_ready(store, &ctx.root)?;
    let cmd = loop_command(interval)?;
    let launched = start_loop(store, &ctx.root, running, cmd);
    Some(launched.map(|_| running).ok_or(()))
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
    weekends: bool,
}

/// `planner.settings()`: the saved settings over the plugin and team
/// defaults. None with layers Rust cannot read or a value of another type:
/// Python then decides the turn.
fn settings(ctx: &Ctx, store: &Store<'_>) -> Option<Settings> {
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
    let weekends = match crate::steps::rust28a::field(&saved, "watch_weekends") {
        None => false,
        Some(Canon::Bool(on)) => *on,
        Some(_) => return None,
    };
    Some(Settings {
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

type SuggestionNotifier<'a> = &'a dyn Fn(&Path, &str) -> Option<()>;

/// The turn in Rust. None before any write: Python runs it. Some(rows) once
/// it ran; a failed write ends it with a line in the log, since a second
/// run could repeat a write.
fn native_turn(ctx: &Ctx, notify: SuggestionNotifier<'_>) -> Option<u64> {
    let root = ctx.root.as_path();
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    let store = vault.store();
    let examples = super::examples()?;
    let today = crate::steps::rust18::py_now(ctx)?.date_naive().to_string();
    let plan = root.join(format!("day/plan-{today}.json"));
    if work_home(ctx, &store)? {
        return work_turn(ctx, &vault, &examples, notify);
    }
    let extra = |rel: &str| watch_extra(root, &examples, rel);
    let cycle = prepare_cycle(ctx, &vault, &examples, &extra)?;
    let stats = match cycle.run(ctx, &store, &extra) {
        Ok(stats) => stats,
        Err(step) => {
            log(&format!(
                "watcher: the {step} step failed; the next turn tries again"
            ));
            return Some(0);
        }
    };
    if cycle.calendar_error.is_none() && maybe_plan(ctx, &store, &today, &plan).is_none() {
        log("watcher: the plan step failed; the next turn tries again");
    }
    Some(stats.added as u64)
}

/// Saved shapes Python stops on, or reads in another way than the turn
/// does. None before any write: Python runs the turn (#2083).
pub(super) fn read_as_python(ctx: &Ctx, store: &Store<'_>) -> Option<()> {
    let root = ctx.root.as_path();
    let today = crate::steps::rust18::py_now(ctx)?.date_naive();
    let rows = |rel: &str| store.read_jsonl(&root.join(rel), false).ok();
    let text = |value: Option<&Canon>| matches!(value, Some(Canon::Str(_)));
    let field = crate::steps::rust14::get;

    // Here, not only at the day log save: a later run of the day can write
    // without one.
    ["machine.yaml", "work/team.yaml"]
        .iter()
        .all(|rel| python_reads(store, root, rel))
        .then_some(())?;

    // Saving new results reads each stored row.
    let results_read = rows(&format!("day/{today}.jsonl"))?.iter().all(|row| {
        matches!(row, Canon::Map(_))
            && !matches!(
                field(row, "id"),
                None | Some(Canon::List(_) | Canon::Map(_))
            )
            && matches!(
                field(row, "title"),
                None | Some(Canon::Null | Canon::Str(_))
            )
    });
    // Learning from sent updates maps the originals by id.
    let originals_read = rows("work/feed/originals.jsonl")?
        .iter()
        .all(|row| text(field(row, "id")));

    let tasks = store
        .read_yaml(&root.join("work/tasks.yaml"), Canon::Null, false)
        .ok()?;
    let tasks_read = match field(&tasks, "tasks") {
        Some(Canon::List(tasks)) => tasks.iter().all(|task| {
            // A date id is written another way, and Python walks `links`.
            text(field(task, "id"))
                && match field(task, "links") {
                    None | Some(Canon::Null) => true,
                    Some(Canon::List(links)) => links
                        .iter()
                        .all(|link| matches!(link, Canon::Str(_) | Canon::Map(_))),
                    Some(_) => false,
                }
        }),
        _ => true,
    };

    // Python walks the long-term goals; an empty `long_term:` stops it too.
    let goals = store
        .read_yaml(&root.join("goals.yaml"), Canon::Null, false)
        .ok()?;
    let goals_read = match field(&goals, "long_term") {
        None => true,
        Some(Canon::List(goals)) => goals.iter().all(|goal| matches!(goal, Canon::Map(_))),
        Some(_) => false,
    };

    // Python builds a plan again; the turn counts the saved one.
    let path = root.join(format!("day/plan-{today}.json"));
    let plan_read = !path.exists() || {
        let plan = store.read_json(&path, Canon::Null, false).ok()?;
        ["schedule", "meetings"]
            .iter()
            .all(|name| matches!(field(&plan, name), Some(Canon::List(_))))
    };

    let scan_read = crate::steps::rust19ops::watch_scan_readable(ctx, store);

    (results_read && originals_read && tasks_read && goals_read && plan_read && scan_read)
        .then_some(())?;
    records_read(ctx, store)?;
    crate::steps::rust14::watch_notify_readable(&ctx.root).then_some(())?;
    crate::steps::rust28e3::watch_weekly_readable(ctx).then_some(())
}

/// The values of one owner rule, as `feed._check_rule` takes them.
fn rule_values(rule: &Canon) -> bool {
    let word = |value: &Canon| matches!(value, Canon::Str(text) if !text.is_empty());
    let Canon::Map(pairs) = rule else {
        return false;
    };
    let triage = matches!(
        crate::steps::rust14::get(rule, "triage"),
        None | Some(Canon::Str(_))
    );
    // Python proposes no rule beside one with a flag of another type.
    let flags = ["personal", "evidence"].iter().all(|name| {
        matches!(
            crate::steps::rust14::get(rule, name),
            None | Some(Canon::Bool(_))
        )
    });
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
    let field = crate::steps::rust14::get;
    field(event, "agent_analysis").is_none_or(|review| {
        matches!(field(review, "needs_user"), Some(Canon::Bool(_)))
            && ["summary", "project"]
                .iter()
                .all(|name| matches!(field(review, name), Some(Canon::Str(_))))
    })
}

/// The evidence source turns each marked event into evidence by these fields.
fn markable(event: &Canon) -> bool {
    ["evidence", "personal"].iter().all(|name| {
        matches!(
            crate::steps::rust14::get(event, name),
            None | Some(Canon::Null | Canon::Bool(_))
        )
    })
}

/// Checks `refresh::WORK_RECORDS`. A broken one hands the turn over before
/// its first write.
fn records_read(ctx: &Ctx, store: &Store<'_>) -> Option<()> {
    let root = ctx.root.as_path();
    let field = crate::steps::rust14::get;
    let there = |rel: &str| root.join(rel).exists();
    let text = |value: Option<&Canon>| matches!(value, Some(Canon::Str(_)));
    let map = |value: &Canon| matches!(value, Canon::Map(_));
    let mut notices = Vec::new();
    if there("work/evidence.jsonl") {
        let rows = store
            .read_jsonl(&root.join("work/evidence.jsonl"), false)
            .ok()?;
        // A plugin command can write a row with no `title` or `at`, or with an
        // empty `at`; Python takes it. A time with no zone is Python's to
        // read, and so is a null one: the inbox and the log fail on it.
        let text_or_none = |value: Option<&Canon>| matches!(value, None | Some(Canon::Str(_)));
        let zoned = |at: Option<&Canon>| match at {
            None => true,
            Some(Canon::Str(at)) => {
                at.is_empty() || careerbrew_vault::clock::aware_at(at).is_some()
            }
            Some(_) => false,
        };
        rows.iter()
            .all(|row| {
                text(field(row, "id"))
                    && text_or_none(field(row, "title"))
                    && zoned(field(row, "at"))
                    && match field(row, "tags") {
                        None => true,
                        Some(Canon::List(tags)) => tags.iter().all(|tag| text(Some(tag))),
                        Some(_) => false,
                    }
            })
            .then_some(())?;
    }
    if there("work/feed/events.jsonl") {
        let rows = store
            .read_jsonl(&root.join("work/feed/events.jsonl"), false)
            .ok()?;
        rows.iter()
            .all(|row| text(field(row, "id")) && reviewed(row) && markable(row))
            .then_some(())?;
    }
    if there("work/feed-rules.yaml") {
        let saved = store
            .read_yaml(&root.join("work/feed-rules.yaml"), Canon::Null, false)
            .ok()?;
        let listed = saved == Canon::Null
            || (map(&saved) && matches!(field(&saved, "rules"), None | Some(Canon::List(_))));
        listed.then_some(())?;
        careerbrew_feed::feed::rules(root).ok()?;
        if let Some(Canon::List(rules)) = field(&saved, "rules") {
            rules.iter().all(rule_values).then_some(())?;
        }
    }
    if there("day/notifications.json") && !crate::steps::rust13::watch::broken_notices(store, root)
    {
        let saved = store
            .read_json(&root.join("day/notifications.json"), Canon::Null, false)
            .ok()?;
        let Some(Canon::List(items)) = field(&saved, "items") else {
            return None;
        };
        items
            .iter()
            .all(|item| text(field(item, "id")) && text(field(item, "key")))
            .then_some(())?;
        notices.clone_from(items);
    }
    feed_shapes(&notices)
}

/// A dismissed notice names the events that count for a feed rule; each name
/// must be text. A place of any type prints as Python prints it.
fn feed_shapes(notices: &[Canon]) -> Option<()> {
    let field = crate::steps::rust14::get;
    let text = |value: Option<&Canon>| matches!(value, None | Some(Canon::Null | Canon::Str(_)));
    let refs = notices.iter().all(|notice| {
        text(field(notice, "ref"))
            && match field(notice, "refs") {
                Some(Canon::List(refs)) => refs.iter().all(|id| text(Some(id))),
                other => text(other),
            }
    });
    refs.then_some(())
}

/// `watch.turn` in a home with planned tasks, goals or results (#1665).
/// None before any write, as `native_turn`.
fn work_turn(
    ctx: &Ctx,
    vault: &careerbrew_vault::transfer::Context,
    examples: &[(String, String)],
    notify: SuggestionNotifier<'_>,
) -> Option<u64> {
    if !crate::steps::rust18::same_repo() || !review_clock_ok() {
        return None;
    }
    let root = ctx.root.as_path();
    let store = vault.store();
    unedited(&store, root, examples, false, |_| turn_settings(&store))?;
    read_as_python(ctx, &store)?;
    // A work turn also serves the kept records `read_as_python` checked.
    let extra = |rel: &str| {
        watch_extra(root, examples, rel)
            || refresh::WORK_RECORDS.contains(&rel)
            || rel == "work/feed/originals.jsonl"
    };
    // An unreadable term list hands over before any write.
    ctx.say_terms()?;
    // Every refusal of the plan and the next step comes before the first
    // write, and before `plan_work` starts `git`.
    let day = crate::steps::rust18::py_now(ctx)?.date_naive().to_string();
    if crate::steps::rust28c::watch_source(&store, root, "calendar")?
        .failure()
        .is_none()
    {
        if get_pair(&read_state(&store, root)?, "last_plan_day") != Some(&key(&day)) {
            crate::steps::rust28c::task_plan_with(ctx, Some(&day), &extra)?;
            refresh::local_calendar(ctx, &store, day.parse().ok()?)?;
        }
        crate::steps::rust28c::next_step(ctx, &extra, false)?;
    }
    let cycle = refresh::plan_work(ctx, &store, vault, false, true, &extra)?;
    // One day for the whole turn, so midnight cannot split it.
    let today = cycle.day();
    // The checks above are for `day`: a new day hands over.
    if today != day {
        return None;
    }
    let planned = get_pair(&read_state(&store, root)?, "last_plan_day") == Some(&key(today));
    let stats = match cycle.run(ctx, &store, &extra) {
        Ok(stats) => stats,
        Err(step) => {
            log(&format!(
                "watcher: the {step} step failed; the next turn tries again"
            ));
            return Some(0);
        }
    };
    if cycle.calendar_error.is_some() {
        return Some(stats.added as u64);
    }
    // A promise in a message learned just now makes the project file.
    let learned = |rel: &str| extra(rel) || rel == "work/projects.yaml";
    if !planned && plan_work(ctx, &store, today, &learned).is_none() {
        log("watcher: the plan step failed; the next turn tries again");
    }
    if suggest(ctx, &store, &learned, notify).is_none() {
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
) -> Option<()> {
    let root = ctx.root.as_path();
    let built = crate::steps::rust28c::task_plan_with(ctx, Some(today), extra)?;
    // Python's build logs each missing calendar.
    let (_, notes) = refresh::local_calendar(ctx, store, today.parse().ok()?)?;
    crate::steps::rust28c::calendar_note_events(ctx, notes.iter().map(String::as_str));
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
    maybe_plan(ctx, store, today, &path)
}

/// `watch._maybe_suggest`: a changed next step is kept and said once.
fn suggest(
    ctx: &Ctx,
    store: &Store<'_>,
    extra: &dyn Fn(&str) -> bool,
    notify: SuggestionNotifier<'_>,
) -> Option<()> {
    let root = ctx.root.as_path();
    let (_, nudge) = crate::steps::rust28c::next_step(ctx, extra, true)?;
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
    match rel {
        "work/sessions.json" | "work/agents/events.jsonl" | "work/agents/.lock" => true,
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
        || daily_record(root, rel)
        || served_extra(root, examples, rel)
        || results_file(rel)
        // The git source keeps one entry for each repository head.
        || (rel.starts_with("cache/") && rel.ends_with(".json"))
        // The projects and the record of their memory files.
        || matches!(rel, "work/projects.yaml" | "work/.projects.yaml.lock")
        || matches!(rel, "work/memory-sync.json" | "work/.memory-sync.lock")
        // The inbox merge reads them.
        || rel == "day/signal-resets.json"
        // The sent updates the cycle learns from, and the drafts beside them.
        || rel.starts_with("day/pm-")
        // The daily scan keeps its own record and career-ops its own data.
        || rel == "jobs/daily-scan.json"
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
    if !crate::steps::rust18::same_repo() || !review_clock_ok() {
        return None;
    }
    let store = vault.store();
    // The owner's profile only adds redaction terms: no turn reads it
    // for what it writes. Any other edited file may change the turn.
    unedited(&store, &ctx.root, examples, false, |_| {
        turn_settings(&store)
    })?;
    read_as_python(ctx, &store)?;
    if work_home(ctx, &store)? {
        return refresh::plan_work(ctx, &store, vault, false, true, extra);
    }
    let cycle = refresh::plan(ctx, &store, vault, false, true)?;
    if cycle.calendar_error.is_none() {
        crate::steps::rust28c::prepare_save(ctx, true, extra)?;
    }
    Some(cycle)
}

/// A home with work, or with a source that the turn collects evidence from.
fn work_home(ctx: &Ctx, store: &Store<'_>) -> Option<bool> {
    let today = crate::steps::rust18::py_now(ctx)?.date_naive().to_string();
    Some(
        holds_work(&ctx.root, &today)
            || crate::steps::rust28b2_collect::any_source(&ctx.root, store)?,
    )
}

/// `day watch once` runs the cycle outside work hours and does not send
/// the loop's plan and next-step notices.
pub(in super::super::super) fn watch_once(ctx: &Ctx) -> Option<Outcome> {
    let terms = ctx.say_terms()?;
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    let examples = super::examples()?;
    // The work turn also serves the kept records `read_as_python` checked.
    let work = work_home(ctx, &vault.store())?;
    let extra = |rel: &str| {
        watch_extra(&ctx.root, &examples, rel)
            || (work
                && (refresh::WORK_RECORDS.contains(&rel) || rel == "work/feed/originals.jsonl"))
    };
    let cycle = prepare_cycle(ctx, &vault, &examples, &extra)?;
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
        stderr: String::new(),
        code,
        emit_event: true,
    })
}

/// `watch._maybe_plan`: once a day, count the saved plan and say it is ready.
fn maybe_plan(ctx: &Ctx, store: &Store<'_>, today: &str, plan: &Path) -> Option<()> {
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
    let ready = format!(
        "Today's plan is ready: {tasks} task(s) around {meetings} meeting(s). Run: careerbrew day plan"
    );
    pop_up(root, &ready)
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
    store: &Store<'_>,
    interval: Option<u64>,
    lock: &File,
    notify: SuggestionNotifier<'_>,
) -> Option<u64> {
    let state = read_state(store, &ctx.root)?;
    if get_pair(&state, "state") != Some(&key("on")) {
        return None;
    }
    if let Some(stop) = crate::steps::rust28c::watch_problem(store, &ctx.root) {
        log(stop.stderr.trim_end());
        return Some(0);
    }
    if interval.is_none() {
        let Some(s) = settings(ctx, store) else {
            return python_turn(store, &ctx.root, interval, lock);
        };
        let now = crate::steps::rust18::py_now(ctx)?.naive_local();
        match in_work_hours(now, &s.start, &s.end, s.weekends) {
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
    if let Some(error) = std::env::var_os("HOME").and_then(|home| {
        careerbrew_day::meetings::damage::local_problem(store, &ctx.root, Path::new(&home))
    }) {
        log(&error);
        return Some(0);
    }
    native_turn(ctx, notify).or_else(|| python_turn(store, &ctx.root, interval, lock))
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
            // A checkout without `src/` has no Python code to break (#2244).
            if !dir.is_dir() {
                return true;
            }
            let mut cmd = Command::new(python);
            cmd.args(["-c", CHECK]).arg(dir);
            cmd
        }
    };
    check(cmd).is_some_and(|status| status.success())
}

/// Whether the binary on disk has the watcher: an older build does not, and
/// replacing this process with it would end the watcher.
fn knows_watcher(binary: &Path) -> bool {
    let mut cmd = Command::new(binary);
    cmd.args(["__day-watch", "--probe"]);
    check(cmd).and_then(|status| status.code()) == Some(PROBE_CODE)
}

fn emit_status(root: &Path, event: &str, status: &str) {
    emit_fields(root, event, &[("status", key(status))]);
}

/// `careerbrew-native __day-watch [--interval=N] [--turns=N]`; `--turns` is
/// `loop(max_cycles=N)`. Returns the exit code.
pub fn run_watcher(args: &[String]) -> i32 {
    run_loop(args, &pop_up)
}

/// Run one background turn with the redacted suggestion sent to a callback
/// instead of the platform presenter.
pub fn watch_turn_with_notifier(send: &dyn Fn(&[String]) -> Option<()>) -> i32 {
    run_loop(
        &["--interval=1".into(), "--turns=1".into()],
        &|root, message| refresh::pop_up_through(root, message, send),
    )
}

fn run_loop(args: &[String], notify: SuggestionNotifier<'_>) -> i32 {
    if args.iter().any(|a| a == "--probe") {
        return PROBE_CODE;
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
            Some(Err(())) => 1,
            None => crate::UNSUPPORTED,
        };
    }
    watch(&ctx, interval, turns, notify).unwrap_or_else(|message| {
        log(&format!("error: {message}"));
        1
    })
}

fn watch(
    ctx: &Ctx,
    interval: Option<u64>,
    turns: Option<u64>,
    notify: SuggestionNotifier<'_>,
) -> Result<i32, &'static str> {
    const STATE: &str = "cannot read or write the watcher state (breaks US-26)";
    let root = ctx.root.as_path();
    let reloaded = std::env::var_os("CAREERBREW_RELOADED").is_some_and(|v| v == "1");
    std::env::remove_var("CAREERBREW_RELOADED");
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
    // After the handlers: a signal to an announced loop must not end it.
    let _announced = announce(root).ok_or(STATE)?;
    let vault = careerbrew_vault::transfer::Context::from_env().map_err(|_| STATE)?;
    let store = vault.store();
    let binary = std::env::current_exe().map_err(|_| "cannot find this binary")?;
    let mut stamp = code_stamp(&binary);
    let mut fields = vec![
        ("pid", Canon::Int(i64::from(std::process::id()).into())),
        ("code_stamp", key(&stamp)),
    ];
    if !reloaded {
        fields.push(("started_at", key(&now_stamp())));
    }
    update_state(&store, root, fields).ok_or(STATE)?;
    emit_status(
        root,
        "day.watch.start",
        if reloaded { "reloaded" } else { "ok" },
    );
    let base = interval.unwrap_or_else(|| saved_interval(&store));
    let mut every = base;
    let mut ran = 0;
    while !STOP.load(Ordering::SeqCst) {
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
        if let Some(added) = turn(ctx, &store, interval, &lock, notify) {
            every = next_wait(base, every, added);
            ran += 1;
            if turns == Some(ran) {
                break;
            }
        }
        let until = Instant::now() + Duration::from_secs(every);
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
    Ok(0)
}

/// Replace this process with the updated code when it passes the check:
/// same pid, same state file, same results.
fn reload(store: &Store<'_>, root: &Path, binary: &Path, interval: Option<u64>) {
    let failed = if !precheck() {
        "the updated code failed its import check; still running the previous version"
    } else if !knows_watcher(binary) {
        "the updated binary cannot run the watcher; still running the previous version"
    } else {
        let reloads = match read_state(store, root)
            .as_deref()
            .and_then(|s| get_pair(s, "reloads"))
        {
            Some(Canon::Int(n)) => n.to_string().parse::<i64>().unwrap_or(0),
            _ => 0,
        };
        update_state(
            store,
            root,
            vec![
                ("reloads", Canon::Int((reloads + 1).into())),
                ("reloaded_at", key(&now_stamp())),
                ("reload_error", Canon::Null),
            ],
        );
        emit_status(root, "day.watch.reload", "ok");
        let mut cmd = Command::new(binary);
        cmd.arg("__day-watch").env("CAREERBREW_RELOADED", "1");
        if let Some(every) = interval {
            cmd.arg(format!("--interval={every}"));
        }
        let _ = cmd.exec();
        "the updated binary did not start; still running the previous version"
    };
    update_state(store, root, vec![("reload_error", key(failed))]);
    emit_status(root, "day.watch.reload", "failed");
    let _ = pop_up(
        root,
        "careerbrew update failed its check; the watcher keeps running the previous version",
    );
}

#[cfg(test)]
mod popup_tests {
    use super::super::refresh::pop_up_through;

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
