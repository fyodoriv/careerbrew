//! The start's refresh (`watch.run_cycle`, step `rust-29f`, #452) in the
//! homes the native start serves (`rust28a_start`).
//!
//! The cycle reads each due source after preflight. The feed reads its
//! configured connectors, and a calendar can add an ended meeting. A mail
//! check can add an interview and keeps its previous successful window
//! when an account fails. Each source checkpoints `day/cursors.json`. A
//! source whose cursor is younger than its gap (`MIN_GAP_S`, on the wall
//! clock as Python measures it) is skipped, and a paused watcher skips all.
//!
//! With no row added, the rebuild runs if today's log is missing or stale:
//! the project refresh (`work.project`), `inbox.regenerate` (the goal
//! proposal for the top promotion gap, as `rust13::day_inbox` merges it),
//! `daylog.save`, the sent-update locks, and the inbox notice. Otherwise only
//! the sent-update locks. A company change (`changes` pivot) is a row added
//! to the day's results, so the rebuild runs; the log, the inbox and the
//! page read nothing from such a row. Then `notify.check` (off by default) and
//! `day.cycle`, and the cycle's stats go into `day/watch.json`.
//!
//! `plan_work` is the watcher's turn in a home with planned tasks, goals or
//! results (#1665): the same sources, and a rebuild from
//! `rust13::watch` and `daylog::save_for_watch`.
//!
//! `plan` checks everything before the start's first write and returns None
//! for any home this port could read another way: a task list, a stored
//! open item other than one goal proposal, a sent update, a cursor or a
//! snapshot Python reads differently, a change to pivot on.
use super::{get_pair, key, read_state, update_state, update_state_with, Item};
use crate::handover::{watch_blame, WATCH_SUGGESTIONS};
use crate::steps::rust28c::{
    daylog::{self, Caller},
    watch_source, WatchSource,
};
use crate::steps::unowned::{canon_int, emit_fields};
use crate::steps::Ctx;
use careerbrew_vault::atomic::StoreError;
use careerbrew_vault::canon::Canon;
use careerbrew_vault::store::Store;
use std::path::{Path, PathBuf};

#[path = "rust29f_evidence.rs"]
mod evidence;

/// The evidence source of one turn, with `between` run after its plan.
pub(in crate::steps) fn evidence_source(
    ctx: &Ctx,
    store: &Store<'_>,
    day: chrono::NaiveDate,
    between: &dyn Fn(),
) -> Option<usize> {
    let source = evidence::plan(ctx, store, day)?;
    between();
    let (new, _) = source.collect(ctx, store)?;
    source.append(ctx, store, &day.to_string())?;
    Some(new)
}
use std::time::Duration;

/// `watch.SOURCES` in order, each with its `MIN_GAP_S` (0: no throttle).
const SOURCES: [(&str, i64); 6] = [
    ("feed", 900),
    ("evidence", 0),
    ("memory", 0),
    ("calendar", 900),
    ("mail", 900),
    ("changes", 3600),
];

/// The settings keys a served `settings.yaml` may hold: the ones a turn
/// reads as Python does, and the ones no turn reads.
pub(super) const GAP_KEYS: &[&str] = &[
    "ladder",
    "target_level",
    "timezone",
    "backup_targets",
    "serve_port",
    "start_watch",
    "start_web",
    "web_server",
    "work_start",
    "work_end",
    "selected_team",
    "watch_interval_s",
    "watch_weekends",
    "jobs_scan_daily",
    "daily_lesson",
    "metrics_share",
    "telemetry_consent",
    "telemetry",
    // Read by the web server, the tutor or the indie day, not by a turn.
    "web_cache_seconds",
    "web_token_max_days",
    "web_tab_cache",
    "stt_command",
    "stt_model",
    "live_open_links",
    "first_run_checklist",
    "jobs_last_funnel",
    "jobs_weakest_first",
    // Read by `/work`, the PM send, the run pages or the transcript hook,
    // not by a turn.
    "work_steps",
    "pm_send_via",
    "pm_email",
    "run_pages",
    "feed_tool_sources",
    // Where the PM update goes: the cycle finds the sent one in the feed.
    "pm_slack",
    "indie_roots",
    "indie_repos",
    "indie_agent_time_command",
    "indie_red_first",
    "indie_session_model",
    "indie_session_effort",
    "backup_icloud",
    // Daily settings: `watch_loop::daily_setting` checks each one's type.
    "work_wrap_minutes",
    "live_source_max_age_minutes",
    "feed_keep_days",
    "feed_ask_overdue_hours",
    "inbox_group_min",
    "standup_minutes",
    "standup_proof_minutes",
    "standup_prep_minutes",
    "agent_quiet_minutes",
    "work_session_cap",
    "growth_share_max",
    "review_teams",
    "review_scope",
    "review_all_prs",
    "review_skip_unless_asked",
    "live_review_queue",
    "work_claim_minutes",
    "agent_keep_days",
    "work_step_timeout",
    "work_slow_percent",
    "notify_min_priority",
    "notify_daily_cap",
    "notify_batch_minutes",
    "notify_snooze_minutes",
    "time_baseline_pm_update",
    "time_baseline_standup",
    "time_baseline_day_log",
    "time_baseline_day_plan",
    "time_baseline_evidence",
    "time_baseline_promo_doc",
    "time_baseline_job_scan",
    "time_baseline_inbox",
    "pm_report_title",
    "checkup_artifact_url",
    "pro_data_url",
    "standup_time",
    "standup_tz",
    "standup_window",
    "outlook_client_id",
    "outlook_tenant",
    "notify_quiet_hours",
    "work_signin_probe",
    "inbox_expire_done",
    "project_memory_sync",
    "standup_me",
    "work_checkouts",
    "day_branch_return",
    "day_recommended_items",
    "day_install_recommended",
    "work_days",
    "standup_days",
    "questions_per_day",
    "notify_events",
    "notify_backend",
    "project_priority",
];

/// The files `inbox.regenerate` would read besides the inbox, the settings
/// and the ladders, less the example evidence sources. `day inbox` reads more
/// of them. The source preflight already checked the connector list.
/// `{day}` is today.
const INBOX_ABSENT: [&str; 8] = [
    "day/{day}.jsonl",
    "work/tasks.yaml",
    "work/feed/events.jsonl",
    "work/feed-rules.yaml",
    "day/notifications.json",
    "work/projects.yaml",
    "goals.yaml",
    "work/evidence.jsonl",
];

/// The inbox rebuild: `_merge` runs again under the lock on the items
/// stored then, as Python's does, so a write another process made between
/// the plan and the run (the watcher's own cycle) is merged, not lost.
struct Inbox {
    lock: PathBuf,
    path: PathBuf,
    /// The one fresh candidate: the goal proposal for the top gap.
    fresh: Option<crate::steps::rust13::Goal>,
}

/// The rebuild of a home with tasks, goals or results.
struct Work {
    inbox: crate::steps::rust13::watch::Inbox,
    wall: i64,
    invalid_hour: bool,
}

/// One planned cycle, checked before any write.
pub(super) struct Refresh {
    /// Planning needs a readable calendar even between source polls.
    pub(super) calendar_error: Option<&'static str>,
    day: String,
    /// The evidence source of a work turn.
    evidence: evidence::Evidence,
    /// The connectors the `feed` source reads.
    feed: Vec<serde_json::Value>,
    /// The days the cycle learns sent updates of.
    sent: Vec<String>,
    runs: Vec<&'static str>,
    mail: Option<crate::steps::rust10::hunt::MailPlan>,
    source_errors: Vec<(&'static str, &'static str)>,
    /// The source lists this cycle read and could not use (#2694).
    pub(super) unread: Vec<&'static str>,
    cursors: Vec<(Canon, Canon)>,
    /// The snapshot and pivots from the read-only changes preview.
    changes: Option<crate::steps::rust25::Checked>,
    /// The changes today's results do not hold yet: a row's id has no time,
    /// so the same change again adds nothing.
    added: usize,
    /// The redacted pop-up about the changes.
    notice: Option<String>,
    /// The meetings that ended today, and the note of each missing calendar.
    meetings: MeetingPlan,
    // One startup or watcher turn, including failed subscription reads.
    snapshot: std::cell::OnceCell<Option<Calendar>>,
    rebuild: Option<Inbox>,
    caller: Caller,
    work: Option<Work>,
    /// The home has `work/projects.yaml`.
    projects: bool,
    backend: Option<String>,
    /// The goal proposal the page lists after the cycle.
    goal: Option<Item>,
}

fn absent(path: &Path) -> bool {
    matches!(std::fs::symlink_metadata(path), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
}

/// A restart can leave the results committed before their log. The replay
/// adds zero rows, so check the files both during preflight and at save.
fn needs_log(root: &Path, day: &str) -> bool {
    let log = root.join(format!("day/log-{day}.md"));
    let modified = |path: &Path| std::fs::symlink_metadata(path)?.modified();
    match modified(&log) {
        Ok(saved) => {
            modified(&root.join(format!("day/{day}.jsonl"))).is_ok_and(|results| results > saved)
        }
        Err(error) => error.kind() == std::io::ErrorKind::NotFound,
    }
}

/// Whether `rel` is a day's results file that holds only pivot rows (or
/// nothing): the day log, the inbox and the start page read none of them.
pub(super) fn pivot_results(root: &Path, rel: &str) -> bool {
    let Some(day) = rel
        .strip_prefix("day/")
        .and_then(|name| name.strip_suffix(".jsonl"))
        .filter(|day| day.len() == 10)
        .and_then(|day| day.parse::<chrono::NaiveDate>().ok())
    else {
        return false;
    };
    careerbrew_day::results::load(root, day).is_ok_and(|rows| {
        rows.iter()
            .all(|row| row["kind"] == "pivot" && row.get("personal").is_none())
    })
}

/// The promotion case a re-plan writes. The page reads nothing from it; the
/// day log's own checks cover the plan and the coverage rows.
pub(super) fn replan_file(rel: &str) -> bool {
    rel.strip_prefix("out/promo-")
        .is_some_and(|name| name.ends_with(".md") && !name.contains('/'))
}

fn touch(path: &Path) -> Option<()> {
    std::fs::create_dir_all(path.parent()?).ok()?;
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .ok()?;
    Some(())
}

fn text(value: &str) -> Canon {
    Canon::Str(value.to_owned())
}

fn get<'a>(value: &'a Canon, name: &str) -> Option<&'a Canon> {
    match value {
        Canon::Map(pairs) => get_pair(pairs, name),
        _ => None,
    }
}

fn get_str<'a>(value: &'a Canon, name: &str) -> Option<&'a str> {
    match get(value, name) {
        Some(Canon::Str(s)) => Some(s),
        _ => None,
    }
}

/// Saves one source's checkpoint over the file as it is now: another watcher
/// can have checked a source that this turn skipped (#3298). The file has its
/// own lock: a `day loop run` from before an update holds the `day` folder. A
/// failed mail check keeps the `last_good` of that fresh read.
fn save_cursor(
    store: &Store<'_>,
    root: &Path,
    mut cursors: Vec<(Canon, Canon)>,
    name: &str,
    mut cursor: Vec<(Canon, Canon)>,
) -> Result<Vec<(Canon, Canon)>, &'static str> {
    let path = root.join("day/cursors.json");
    let lock = careerbrew_vault::lock::lock_path(&path);
    let _lock = careerbrew_vault::lock::hold_exact(&lock).map_err(|_| "refresh")?;
    if let Canon::Map(saved) = store
        .read_json(&path, Canon::Null, false)
        .map_err(|_| "refresh")?
    {
        cursors = saved;
    }
    if name == "mail" && cursor.iter().any(|(k, _)| *k == key("error")) {
        if let Some(at) = mail_last_good(&Canon::Map(cursors.clone())) {
            cursor.push((key("last_good"), at.clone()));
        }
    }
    super::set_pair(&mut cursors, name, Canon::Map(cursor));
    store
        .write_json(&path, &Canon::Map(cursors.clone()))
        .map_err(|_| "refresh")?;
    Ok(cursors)
}

/// The mail cursor's `last_good` as `run_cycle` reads it: the saved one, else
/// the `at` of a check that did not fail.
pub(super) fn mail_last_good(cursors: &Canon) -> Option<&Canon> {
    let entry = crate::steps::rust14::get(cursors, "mail")?;
    let field = |name| crate::steps::rust14::get(entry, name);
    field("last_good")
        .filter(|at| truthy(at))
        .or_else(|| field("at").filter(|at| truthy(at) && field("ok").is_none_or(truthy)))
}

/// What `_mail_days` does with that time: `Some(None)` reads it, `Some(class)`
/// raises. None for text only Python can judge.
pub(super) fn mail_time_error(at: &Canon) -> Option<Option<&'static str>> {
    let Canon::Str(text) = at else {
        return Some(Some("TypeError"));
    };
    match careerbrew_vault::clock::parse(text) {
        Ok((_, None)) => Some(None),
        // Python takes no time with an offset from a time without one.
        Ok(_) => Some(Some("TypeError")),
        // The parser refuses some fractions and NULs that Python takes.
        Err(_) if text.contains(['.', ',', '\0']) => None,
        Err(_) => Some(Some("ValueError")),
    }
}

/// Python's truth value of a JSON value.
fn truthy(value: &Canon) -> bool {
    match value {
        Canon::Null => false,
        Canon::Bool(b) => *b,
        Canon::Int(n) => n.to_string() != "0",
        Canon::Float(f) => *f != 0.0,
        Canon::Str(s) => !s.is_empty(),
        Canon::List(items) => !items.is_empty(),
        Canon::Map(pairs) => !pairs.is_empty(),
        Canon::Date(_) | Canon::DateTime(_) => true,
    }
}

/// `datetime.now().isoformat(timespec="seconds")`: the local wall clock.
fn wall_now() -> chrono::NaiveDateTime {
    chrono::Local::now().naive_local()
}

/// `shutil.which(name)` on the `PATH` this process has.
fn which(name: &str) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| {
            if dir.as_os_str().is_empty() {
                PathBuf::from(".").join(name)
            } else {
                dir.join(name)
            }
        })
        .find(|full| {
            std::fs::metadata(full)
                .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
        })
}

/// `watch.notify` shows a pop-up only on macOS with notifications on.
fn pops_up() -> bool {
    cfg!(target_os = "macos") && std::env::var("CAREERBREW_NOTIFY").as_deref() != Ok("off")
}

/// The one open item the page lists, as `inbox.open_items` and
/// `runs.start` show it: None refuses (an open question, another kind, two
/// open items, a value Python formats another way).
fn open_goal(items: &[Canon]) -> Option<Option<Item>> {
    let open: Vec<&Canon> = items
        .iter()
        .filter(|item| get_str(item, "status") == Some("open"))
        .collect();
    let [item] = open.as_slice() else {
        return open.is_empty().then_some(None);
    };
    if get_str(item, "type")? != "proposal" || get_str(item, "kind")? != "goal" {
        return None;
    }
    let id = get_str(item, "id")?;
    let data = get(item, "data").cloned().unwrap_or(Canon::Null);
    let field = |name: &str| -> Option<String> {
        match get(&data, name) {
            None => Some(String::new()),
            Some(Canon::Str(s)) => Some(s.clone()),
            Some(_) => None,
        }
    };
    if !matches!(data, Canon::Map(_)) && truthy(&data) {
        return None;
    }
    let what = format!("New goal: {} by {}", field("title")?, field("date")?);
    let why = match get(item, "why") {
        None => String::new(),
        Some(Canon::Str(s)) => s.clone(),
        Some(_) => return None,
    };
    let mut goal = Item::new(
        id,
        &format!("Approve or dismiss goal proposal {id} (web app only)"),
        "careerbrew open --view today",
    );
    goal.detail = if why.is_empty() {
        what
    } else {
        format!("{what} {why}")
    };
    Some(Some(goal))
}

/// The open goal the page lists when no refresh runs (`--no-refresh`).
pub(super) fn stored_goal(store: &Store<'_>, root: &Path) -> Option<Option<Item>> {
    let (_, items) = crate::steps::rust13::inbox_items(store, &root.join("day/inbox.json"))?;
    open_goal(&items)
}

/// `inbox._merge` of `stored` with the one fresh candidate: keep every
/// decided item, drop each open item that is no longer a candidate, update
/// the fresh goal in place when it is stored open, or append it. `strict`
/// (the plan) refuses an open fresh item that is not a plain goal
/// proposal, since the page could not list it as Python does.
fn merge(
    stored: &[Canon],
    fresh: Option<&crate::steps::rust13::Goal>,
    created_at: &str,
    strict: bool,
) -> Option<Vec<Canon>> {
    let mut items: Vec<Canon> = Vec::new();
    let mut known = false;
    for item in stored {
        let id = get_str(item, "id")?;
        let open = get_str(item, "status")? == "open";
        let is_fresh = fresh.is_some_and(|(fid, ..)| fid == id);
        known |= is_fresh;
        if !open {
            items.push(item.clone());
            continue;
        }
        if !is_fresh {
            continue;
        }
        if strict
            && (get_str(item, "type") != Some("proposal")
                || get_str(item, "kind") != Some("goal")
                || get(item, "group").is_some())
        {
            return None;
        }
        let Canon::Map(mut pairs) = item.clone() else {
            return None;
        };
        let (_, new_text, why, data) = fresh?;
        super::set_pair(&mut pairs, "text", Canon::Str(new_text.clone()));
        super::set_pair(&mut pairs, "why", Canon::Str(why.clone()));
        super::set_pair(&mut pairs, "data", data.clone());
        items.push(Canon::Map(pairs));
    }
    if let (Some((id, new_text, why, data)), false) = (fresh, known) {
        items.push(Canon::Map(vec![
            (text("id"), Canon::Str(id.clone())),
            (text("type"), text("proposal")),
            (text("kind"), text("goal")),
            (text("text"), Canon::Str(new_text.clone())),
            (text("why"), Canon::Str(why.clone())),
            (text("data"), data.clone()),
            (text("status"), text("open")),
            (text("created_at"), text(created_at)),
        ]));
    }
    Some(items)
}

/// `_rebuild` records a failed step and goes on to the next one (#2040).
/// `class`: the Python name of the error that stopped the write.
fn step_failed(root: &Path, step: &str, class: &str) {
    emit_fields(
        root,
        "day.source.error",
        &[("source_kind", key(step)), ("error", key(class))],
    );
}

/// The inbox stayed as it was: record the step, and count the stored items.
fn inbox_failed(
    root: &Path,
    store: &Store<'_>,
    class: &str,
) -> Result<(usize, usize), &'static str> {
    step_failed(root, "inbox", class);
    let (_, stored) =
        crate::steps::rust13::inbox_items(store, &root.join("day/inbox.json")).ok_or("inbox")?;
    Ok(open_counts(&stored))
}

/// (proposals, questions) among the open items, as `_rebuild` counts them.
fn open_counts(items: &[Canon]) -> (usize, usize) {
    let open = |kind: &str| {
        items
            .iter()
            .filter(|i| get_str(i, "status") == Some("open") && get_str(i, "type") == Some(kind))
            .count()
    };
    (open("proposal"), open("question"))
}

/// `inbox.regenerate(day)` in a served home, planned: the fresh candidate
/// and the items the merge gives now (to list the goal and check the
/// notice). The run merges again under the lock.
fn regenerate(
    ctx: &Ctx,
    store: &Store<'_>,
    root: &Path,
    at: &careerbrew_career::when::At,
    day: chrono::NaiveDate,
) -> Option<(Inbox, Vec<Canon>)> {
    let today = day.to_string();
    for rel in INBOX_ABSENT {
        let rel = rel.replace("{day}", &today);
        if !absent(&root.join(&rel)) && !pivot_results(root, &rel) {
            return None;
        }
    }
    // Python stops on damaged resets. They only order the candidates, and
    // this rebuild has one.
    careerbrew_day::inbox::signal_resets(store, root).ok()?;
    let path = root.join("day/inbox.json");
    let lock = root.join("day/inbox.lock");
    if std::fs::symlink_metadata(&lock).is_ok_and(|m| !m.is_file()) {
        return None;
    }
    let (_, stored) = crate::steps::rust13::inbox_items(store, &path)?;
    let mut when = day;
    for _ in 0..90 {
        when = when.succ_opt()?;
    }
    let fresh = match crate::steps::rust13::top_gap_with(ctx, at)? {
        None => None,
        Some(gap) => Some(crate::steps::rust13::goal_item(gap, when.to_string())?),
    };
    let items = merge(
        &stored,
        fresh.as_ref(),
        &careerbrew_career::when::iso_seconds(at),
        true,
    )?;
    Some((Inbox { lock, path, fresh }, items))
}

/// The kept work records a watcher turn serves: each one absent, or in the
/// shape Python writes. `watch_loop::check_turn_inputs` checks them; a caller of
/// `plan_work` without that check hands over with `keeps_work_records`.
pub(super) const WORK_RECORDS: [&str; 7] = [
    WATCH_SUGGESTIONS,
    careerbrew_feed::unread::FILE,
    "work/evidence.jsonl",
    "work/feed/events.jsonl",
    "work/feed-rules.yaml",
    "work/connectors.yaml",
    "day/notifications.json",
];

pub(super) fn keeps_work_records(root: &Path) -> bool {
    WORK_RECORDS.iter().any(|rel| !absent(&root.join(rel)))
}

/// The work turn's plan. `also`: the files the caller checks itself.
pub(super) fn plan_work(
    ctx: &Ctx,
    store: &Store<'_>,
    vault: &careerbrew_vault::transfer::Context,
    watch_on: bool,
    also: &dyn Fn(&str) -> bool,
    expected_day: Option<&str>,
) -> Option<Refresh> {
    plan_turn(
        ctx,
        store,
        vault,
        watch_on,
        also,
        expected_day,
        Caller::Watch,
    )
}

pub(super) fn plan_start(
    ctx: &Ctx,
    store: &Store<'_>,
    vault: &careerbrew_vault::transfer::Context,
    watch_on: bool,
    also: &dyn Fn(&str) -> bool,
) -> Option<Refresh> {
    plan_turn(ctx, store, vault, watch_on, also, None, Caller::Start)
}

fn plan_turn(
    ctx: &Ctx,
    store: &Store<'_>,
    vault: &careerbrew_vault::transfer::Context,
    watch_on: bool,
    also: &dyn Fn(&str) -> bool,
    expected_day: Option<&str>,
    caller: Caller,
) -> Option<Refresh> {
    // The checks of the rebuild: the log and the inbox of `day`.
    let checked = |day: &str, calendar_ok: bool| -> Option<Work> {
        let wall = crate::steps::rust28c::wall_now(ctx)
            .or_else(|| watch_blame("Cannot confirm the local date"))?;
        // The log is written for the plan's day; midnight between refuses.
        let logged = chrono::DateTime::from_timestamp_micros(wall)
            .or_else(|| watch_blame("Cannot confirm the local date"))?;
        if logged.date_naive().to_string() != day {
            return watch_blame("Cannot confirm the local date");
        }
        if calendar_ok
            && daylog::save_for_watch(caller, ctx, wall, also, false, &mut "", None) != Some(true)
        {
            return watch_blame("Cannot build today's log");
        }
        let inbox = crate::steps::rust13::watch::plan(ctx, store)
            .or_else(|| watch_blame("Cannot build today's inbox"))?;
        Some(Work {
            inbox,
            wall,
            invalid_hour: false,
        })
    };
    // A source can add rows, and its plan starts `git`: check before that.
    let mut work = None;
    let mut early = |day: &str, calendar_ok: bool| {
        if expected_day.is_some_and(|expected| day != expected) {
            return None;
        }
        work = Some(checked(day, calendar_ok)?);
        Some(())
    };
    let mut cycle = plan_as(ctx, store, vault, watch_on, false, caller, &mut early)?;
    // A linked calendar can add a row after preflight even with a saved log.
    if work.is_none()
        && (cycle.added > 0
            || cycle.mail.is_some()
            || cycle.meetings.linked
            || needs_log(&ctx.root, &cycle.day))
    {
        work = Some(checked(&cycle.day, cycle.calendar_error.is_none())?);
    }
    cycle.work = work;
    Some(cycle)
}

/// An explicit interval still runs the sources when a work hour
/// would raise ValueError during the optional plan and log steps.
pub(super) fn interval_cycle(
    ctx: &Ctx,
    store: &Store<'_>,
    vault: &careerbrew_vault::transfer::Context,
) -> Option<Refresh> {
    let inbox = crate::steps::rust13::watch::plan(ctx, store)?;
    let wall = crate::steps::rust28c::wall_now(ctx)?;
    let day = chrono::DateTime::from_timestamp_micros(wall)?
        .date_naive()
        .to_string();
    // Reject a date change before a source can start git, even with invalid hours.
    let mut cycle = plan_as(
        ctx,
        store,
        vault,
        false,
        false,
        Caller::Watch,
        &mut |date, _| (date == day).then_some(()),
    )?;
    cycle.work = Some(Work {
        inbox,
        wall,
        invalid_hour: true,
    });
    Some(cycle)
}

/// The `memory` source. Notes are business content, so they go out only where
/// a plugin lets an agent read it.
/// Err names the class Python records on the `memory` cursor.
fn sync_memory(root: &Path) -> Result<(), &'static str> {
    let allowed = careerbrew_setup::plugins::effective_policy()
        .is_ok_and(|policy| policy["agent_may_read_business"] == true);
    let found = careerbrew_memory::memory_sync::run(root, allowed)
        .map_err(|error| damaged_record(root).unwrap_or(error.class))?;
    let count = |name: &str| found["in"][name].as_u64().unwrap_or(0) as usize;
    let errors = count("errors");
    if count("files") > 0 || errors > 0 {
        let status = if errors == 0 { "ok" } else { "error" };
        emit_fields(
            root,
            "work.memory.in",
            &[
                ("status", key(status)),
                ("files", canon_int(count("files"))),
                ("sources", canon_int(count("sources"))),
                ("proposed", canon_int(count("proposed"))),
                ("links", canon_int(count("links"))),
                ("count", canon_int(count("status"))),
                ("errors", canon_int(errors)),
            ],
        );
    }
    let dropped = found["out"]["removed"].as_u64().unwrap_or(0) as usize;
    if dropped > 0 {
        emit_fields(
            root,
            "work.memory.forget",
            &[("status", key("ok")), ("dropped", canon_int(dropped))],
        );
    }
    let count = |name: &str| found["out"][name].as_u64().unwrap_or(0) as usize;
    let (notes, errors) = (count("notes"), count("errors"));
    if notes > 0 || errors > 0 {
        let status = if errors == 0 { "ok" } else { "error" };
        emit_fields(
            root,
            "work.memory.out",
            &[
                ("status", key(status)),
                ("notes", canon_int(notes)),
                ("projects", canon_int(count("projects"))),
                ("errors", canon_int(errors)),
            ],
        );
    }
    Ok(())
}

/// Python's class for a notes record that is not JSON: the storage error
/// keeps none.
fn damaged_record(root: &Path) -> Option<&'static str> {
    let text = careerbrew_memory::read_text(&root.join("work/memory-sync.json")).ok()??;
    serde_json::from_str::<serde_json::Value>(&text)
        .err()
        .map(|_| "JSONDecodeError")
}

/// Some(true) for a projects file every step of a turn can read.
fn projects_ready(ctx: &Ctx, store: &Store<'_>, root: &Path) -> Option<bool> {
    if absent(&root.join("work/projects.yaml")) {
        return Some(false);
    }
    crate::steps::rust13::project_names(store, root)?;
    crate::steps::rust28a::watch_refresh(ctx, false)?;
    notes_served(ctx, root)?;
    Some(true)
}

/// The later steps of a turn read what the notes import saves, and by then
/// the turn has written. So the import is previewed here: a record the
/// refresh cannot read leaves the whole turn to Python.
fn notes_served(ctx: &Ctx, root: &Path) -> Option<()> {
    let now = careerbrew_projects::projects::load(root).ok()?;
    let next = careerbrew_memory::memory_sync::preview_in(root).ok()?;
    if next == now {
        return Some(());
    }
    // The refresh after the import reads every record again, so it says
    // here which of them it cannot read.
    crate::steps::rust28a::refresh_serves(ctx, records(&next)?)
}

fn records(projects: &serde_json::Value) -> Option<Vec<(String, Canon)>> {
    Some(
        projects
            .as_object()?
            .iter()
            .map(|(name, project)| (name.clone(), careerbrew_setup::value::to_canon(project)))
            .collect(),
    )
}

/// The days `watch._learn_sent` reads: yesterday, today and the days of
/// retained own Slack originals. None for a record Python cannot read, or
/// reads another way: it then words the error.
fn sent_days(store: &Store<'_>, root: &Path, day: chrono::NaiveDate) -> Option<Vec<String>> {
    use careerbrew_day::pm_learn;
    let linked = || {
        if crate::handover::checking_watch_inputs() {
            watch_blame("data file or folder is a link")
        } else {
            crate::steps::rust15::linked_input()
        }
    };
    if root.join("work/feed/originals.jsonl").is_symlink() {
        return linked();
    }
    let mut days = pm_learn::retained_sent_days(root).ok()?;
    days.insert(day.pred_opt()?.to_string());
    days.insert(day.to_string());
    days.retain(|d| *d <= day.to_string());
    let settings = careerbrew_vault::settings::read_settings(store).ok()?;
    let target = match crate::steps::rust28a::field(&settings, "pm_slack") {
        None | Some(Canon::Null) => false,
        Some(Canon::Str(to)) => !to.trim().is_empty(),
        Some(_) => return None,
    };
    // Only a day with a saved text, or with a shown draft an own message
    // can match, reads the records below.
    let mut read = false;
    for d in &days {
        let sent = root.join(pm_learn::sent_relative(d));
        let shown = root.join(pm_learn::shown_relative(d));
        if sent.is_symlink() || target && shown.is_symlink() {
            return linked();
        }
        if absent(&sent) && (!target || absent(&shown)) {
            continue;
        }
        if [
            pm_learn::receipt_relative(d),
            pm_learn::outcome_relative(d),
            pm_learn::shown_relative(d),
            pm_learn::HISTORY.into(),
            pm_learn::RESETS.into(),
        ]
        .iter()
        .any(|rel| root.join(rel).is_symlink())
        {
            return linked();
        }
        read = true;
        store.read_text(&sent, None, false).ok()?;
        let seen = store.read_json(&shown, Canon::Null, false).ok()?;
        text_fields(&seen, &["raw", "shown"])?;
    }
    if read {
        for row in store
            .read_jsonl(&root.join(pm_learn::HISTORY), false)
            .ok()
            .or_else(|| watch_blame(pm_learn::HISTORY))?
        {
            text_fields(&row, &["day", "from", "draft", "shown", "body", "saved"])
                .or_else(|| watch_blame(pm_learn::HISTORY))?;
        }
        let resets = store
            .read_json(&root.join(pm_learn::RESETS), Canon::Null, false)
            .ok()
            .or_else(|| watch_blame(pm_learn::RESETS))?;
        match &resets {
            Canon::Null => {}
            Canon::Map(pairs) if pairs.iter().all(|(_, at)| matches!(at, Canon::Str(_))) => {}
            _ => return watch_blame(pm_learn::RESETS),
        }
    }
    Some(days.into_iter().collect())
}

/// An absent file, or a map whose `names` are text where set.
fn text_fields(value: &Canon, names: &[&str]) -> Option<()> {
    match value {
        Canon::Null => Some(()),
        Canon::Map(_) => names
            .iter()
            .all(|name| {
                matches!(
                    crate::steps::rust28a::field(value, name),
                    None | Some(Canon::Null | Canon::Str(_))
                )
            })
            .then_some(()),
        _ => None,
    }
}

/// `watch._weekly_metrics`: a failed step is named and the cycle goes on.
fn weekly_metrics(ctx: &Ctx) {
    if crate::steps::rust28e3::watch_weekly(ctx).is_none() {
        emit_fields(
            &ctx.root,
            "day.source.error",
            &[("source_kind", key("metrics")), ("error", key("OSError"))],
        );
    }
}

/// See the module doc. `watch_on`: the start turns the watcher on first,
/// so a stored pause no longer holds.
pub(super) fn plan(
    ctx: &Ctx,
    store: &Store<'_>,
    vault: &careerbrew_vault::transfer::Context,
    watch_on: bool,
    caller: Caller,
) -> Option<Refresh> {
    plan_as(ctx, store, vault, watch_on, true, caller, &mut |_, _| {
        Some(())
    })
}

use careerbrew_day::meetings::{Calendar, CalendarRead};

/// Plan and execute against the same sources as the day log, including
/// Outlook connectors that are absent from calendars.yaml.
fn calendar(
    ctx: &Ctx,
    store: &Store<'_>,
    day: chrono::NaiveDate,
    mode: CalendarRead,
) -> Option<Calendar> {
    let mut plan = careerbrew_day::loader::DayPlan::new(
        day.and_hms_opt(0, 0, 0)?.and_utc().timestamp_micros(),
    );
    // The standup page step is the one `Web` caller, and it uses one day.
    if matches!(mode, CalendarRead::Check | CalendarRead::Web) {
        plan.days = 1;
    }
    plan.remote_calendars = true;
    plan.refresh_outlook = true;
    plan.calendar_read = mode;
    let unread =
        careerbrew_web::watch_input::invalid_sources(store, &ctx.root).map(|(name, _)| name);
    careerbrew_day::loader::calendar_except(&ctx.root, store, &plan, unread)
}

/// Today's busy meetings for the standup page step. A subscription is asked at most
/// once in the calendar source's gap: in between, the last read answers,
/// the step's own or the cycle's.
pub(super) fn standup_meetings(
    ctx: &Ctx,
    store: &Store<'_>,
    day: chrono::NaiveDate,
) -> Vec<careerbrew_day::standup_prep::Meeting> {
    // A check that cannot tell is taken as remote.
    let remote = calendar(ctx, store, day, CalendarRead::Check).is_none_or(|c| c.linked);
    if remote {
        if let Some(saved) = saved_standup_read(ctx, store, day) {
            return saved;
        }
    }
    let Some(read) = calendar(ctx, store, day, CalendarRead::Web) else {
        return Vec::new();
    };
    let meetings = meetings_of(&read, day);
    if remote && worked(&read, day) {
        save_standups(ctx, store, day, meetings.clone());
    }
    meetings
}

/// Keep the day's meetings of a calendar the cycle has read, so the standup
/// page step does not ask for it again.
pub(super) fn save_standup_read(ctx: &Ctx, store: &Store<'_>, day: &str, read: &Calendar) {
    if careerbrew_day::standup::cfg(&ctx.root).is_none_or(|cfg| cfg.prep_minutes == 0) {
        return;
    }
    let Ok(day) = day.parse() else {
        return;
    };
    if read.linked && worked(read, day) {
        save_standups(ctx, store, day, meetings_of(read, day));
    }
}

/// A read with a note may lack a meeting, so it is not kept.
fn worked(read: &Calendar, day: chrono::NaiveDate) -> bool {
    read.errors_on((day - chrono::NaiveDate::default()).num_days())
        .is_empty()
}

fn meetings_of(
    read: &Calendar,
    day: chrono::NaiveDate,
) -> Vec<careerbrew_day::standup_prep::Meeting> {
    read.day((day - chrono::NaiveDate::default()).num_days())
        .iter()
        .map(|m| (m.title.clone(), m.start_text.clone(), m.end_text.clone()))
        .collect()
}

const STAMP: &str = "%Y-%m-%dT%H:%M:%S";

/// The saved read of `day`, while the calendar source's gap has not passed.
fn saved_standup_read(
    ctx: &Ctx,
    store: &Store<'_>,
    day: chrono::NaiveDate,
) -> Option<Vec<careerbrew_day::standup_prep::Meeting>> {
    let state = read_state(store, &ctx.root)?;
    let Canon::Str(text) = get_pair(&state, "standup_calendar")? else {
        return None;
    };
    let saved: serde_json::Value = serde_json::from_str(text).ok()?;
    let at = chrono::NaiveDateTime::parse_from_str(saved["at"].as_str()?, STAMP).ok()?;
    let gap = SOURCES.iter().find(|(name, _)| *name == "calendar")?.1;
    let age = (wall_now() - at).num_seconds();
    if saved["day"].as_str()? != day.to_string() || !(0..gap).contains(&age) {
        return None;
    }
    serde_json::from_value(saved["meetings"].clone()).ok()
}

fn save_standups(
    ctx: &Ctx,
    store: &Store<'_>,
    day: chrono::NaiveDate,
    meetings: Vec<careerbrew_day::standup_prep::Meeting>,
) {
    // `day/watch.json` keeps this as one string.
    let saved = serde_json::json!({
        "day": day.to_string(),
        "at": wall_now().format(STAMP).to_string(),
        "meetings": meetings,
    });
    update_state(
        store,
        &ctx.root,
        vec![("standup_calendar", key(&saved.to_string()))],
    );
}

/// Validate local inputs without fetching subscriptions or resolving tokens.
pub(super) fn local_calendar(
    ctx: &Ctx,
    store: &Store<'_>,
    day: chrono::NaiveDate,
) -> Option<Calendar> {
    let checked = calendar(ctx, store, day, CalendarRead::Check)?;
    if checked.connected {
        crate::steps::rust18::zone_file_name(ctx)?;
    }
    if checked.linked {
        // The feed classifier must be ready before any remote read.
        careerbrew_projects::team::load(&ctx.root).ok()?;
        careerbrew_day::results::load(&ctx.root, day).ok()?;
    }
    Some(checked)
}

#[derive(Default)]
struct MeetingPlan {
    rows: Vec<serde_json::Value>,
    notes: Vec<String>,
    /// A subscription can still add rows after preflight.
    linked: bool,
}

/// `watch._src_calendar`: one result for each busy meeting that ended today.
/// None for a calendar or a team roster this cannot read as Python does.
fn meetings(ctx: &Ctx, store: &Store<'_>, day: chrono::NaiveDate) -> Option<MeetingPlan> {
    let checked = local_calendar(ctx, store, day)?;
    let linked = checked.linked;
    let (events, notes) = checked.into_facts();
    let (rows, notes) = meeting_rows(ctx, store, events, notes)?;
    Some(MeetingPlan {
        rows,
        notes,
        linked,
    })
}

fn meeting_rows(
    ctx: &Ctx,
    store: &Store<'_>,
    events: Vec<careerbrew_sources::calendar::Event>,
    notes: Vec<String>,
) -> Option<(Vec<serde_json::Value>, Vec<String>)> {
    let root = ctx.root.as_path();
    let now = crate::steps::rust18::py_now(ctx)?;
    let ended: Vec<_> = events
        .into_iter()
        .filter(|event| event.busy && event.end <= now)
        .collect();
    if ended.is_empty() {
        return Some((Vec::new(), notes));
    }
    // Feed cuts cover overlapping terms, even when Python's print order varies.
    let (terms, _) = ctx.scan_terms()?;
    // A team roster adds its own matches to the feed rules.
    let roster = careerbrew_feed::feed::roster(root).ok()?;
    // A personal mark alone cannot replace a saved result. Wait for rules
    // before inserting the meeting. Each pull rereads today's ended events.
    let Some(rules) = careerbrew_web::watch_input::watch_rules(store, root) else {
        return Some((Vec::new(), notes));
    };
    // The owner's marks on feed events, by event id.
    let marks: Vec<serde_json::Value> = store
        .read_jsonl(&root.join("work/feed/events.jsonl"), false)
        .ok()?
        .iter()
        .map(careerbrew_setup::value::from_canon)
        .collect();
    let mut rows = Vec::new();
    for event in ended {
        let start = event.start.format("%Y-%m-%dT%H:%M:%S%:z").to_string();
        let end = event.end.format("%Y-%m-%dT%H:%M:%S%:z").to_string();
        let title = careerbrew_vault::helpers::digest(&[key(&event.title)]).ok()?;
        let id = format!("meeting:{start}:{}", title.get(..8)?);
        let shown = if event.title.is_empty() {
            "Meeting"
        } else {
            &event.title
        };
        let (mark_id, source) = if event.uid.is_empty() {
            (&id, "calendar")
        } else {
            (&event.uid, "outlook")
        };
        let probe = serde_json::json!({
            "id": mark_id, "at": start, "title": shown,
            "text": event.title, "source": source, "kind": "meeting",
        });
        let mark = match marks
            .iter()
            .rev()
            .find(|row| row["id"] == probe["id"] && row.get("marked").is_some())
        {
            Some(row) => Some(row["marked"].as_bool()?),
            None => None,
        };
        let probe = careerbrew_feed::feed::clean_with_terms(&probe, "event", &terms).ok()?;
        let read = careerbrew_feed::feed::analyze(&probe, &rules, "user", mark, &roster);
        let mut row = serde_json::json!({
            "id": id, "at": end, "kind": "meeting",
            "title": event.title, "source": "calendar", "origin": "user",
        });
        if !event.uid.is_empty() {
            row["ref"] = event.uid.clone().into();
        }
        if event.personal || read["personal"].as_bool()? {
            row["personal"] = true.into();
        }
        if event.led {
            row["led"] = true.into();
        }
        if event.recurring {
            row["recurring"] = true.into();
        }
        rows.push(row);
    }
    Some((rows, notes))
}

/// Installed manifests have passed validation. As in Python, the settings
/// loader reads only known workflow keys and leaves the other keys alone.
fn watcher_plugin(ctx: &Ctx) -> Option<()> {
    for plugin in careerbrew_setup::redaction::installed()? {
        if !careerbrew_setup::redaction::plain_tree(&plugin.root) {
            return None;
        }
    }
    ctx.team_layers()?;
    careerbrew_setup::plugins::effective_policy().ok()?;
    Some(())
}

/// `quiet`: the rebuild and the page's goal of a home with no work.
/// `early`: the caller's checks, run before a configured source starts `git`.
fn plan_as(
    ctx: &Ctx,
    store: &Store<'_>,
    vault: &careerbrew_vault::transfer::Context,
    watch_on: bool,
    quiet: bool,
    caller: Caller,
    early: &mut dyn FnMut(&str, bool) -> Option<()>,
) -> Option<Refresh> {
    let root = ctx.root.as_path();
    // Both refresh paths use the installed team's work hours and read policy.
    if ctx.plugins_present() {
        watcher_plugin(ctx)?;
    }
    // A home with no work collects no source.
    if quiet && crate::steps::rust28b2_collect::any_source(root, store)? {
        return None;
    }
    let at = crate::steps::rust18::py_now(ctx)?;
    let day = at.date_naive();
    let sent = sent_days(store, root, day)?;
    let state =
        read_state(store, root).or_else(|| watch_blame("Cannot check the inputs for this turn"))?;
    let paused = !watch_on && get_pair(&state, "state") == Some(&key("paused"));
    match get_pair(&state, "cpu_history") {
        None | Some(Canon::List(_)) => {}
        Some(other) if !truthy(other) => {}
        Some(_) => return watch_blame("cpu_history field"),
    }
    let cursors = match store
        .read_json(&root.join("day/cursors.json"), Canon::Null, false)
        .ok()?
    {
        Canon::Map(pairs) => pairs,
        other if !truthy(&other) => Vec::new(),
        _ => return watch_blame("Cannot use the source cursors"),
    };
    let now = wall_now();
    let mut runs = Vec::new();
    if !paused {
        for (name, gap) in SOURCES {
            let last = match get_pair(&cursors, name) {
                None => None,
                Some(Canon::Map(entry)) => match get_pair(entry, "at") {
                    None => None,
                    Some(Canon::Str(s)) if s.is_empty() => None,
                    Some(Canon::Str(s)) => Some(s.clone()),
                    Some(other) if !truthy(other) => None,
                    Some(_) => return watch_blame("Cannot use the source cursors"),
                },
                Some(other) if !truthy(other) => None,
                Some(_) => return watch_blame("Cannot use the source cursors"),
            };
            if let Some(last) = last {
                let Ok((last, None)) = careerbrew_vault::clock::parse(&last) else {
                    return watch_blame("Cannot use the source cursors");
                };
                if gap > 0 && now - last < chrono::Duration::seconds(gap) {
                    continue;
                }
            }
            runs.push(name);
        }
    }
    // Only due sources participate. A bad source still gets its checkpoint,
    // and the rest of this cycle runs normally.
    let mut source_errors = Vec::new();
    let mut unread = Vec::new();
    let mut mail = None;
    if runs.contains(&"mail") {
        let last = Canon::Map(cursors.clone());
        let time_error = match mail_last_good(&last) {
            Some(at) => mail_time_error(at)?,
            None => None,
        };
        if let Some(class) = time_error {
            source_errors.push(("mail", class));
        } else {
            match watch_source(store, root, "mail")? {
                WatchSource::Failed(class) => {
                    source_errors.push(("mail", class));
                    unread.push("mail.yaml");
                }
                WatchSource::Mail => {
                    mail = Some(crate::steps::rust10::hunt::plan_mail(root, store, true)?);
                }
                _ => {}
            }
        }
    }
    let changes = if runs.contains(&"changes") {
        let checked = crate::steps::rust25::snapshot_check(ctx, vault)?;
        (checked.old.as_deref() != Some(checked.text.as_str())).then_some(checked)
    } else {
        None
    };
    let rules_unreadable = careerbrew_web::watch_input::invalid_rules(store, root);
    if rules_unreadable {
        // Skip collection and its cursor, but keep the shared snapshot for planning.
        runs.retain(|name| *name != "calendar");
    }
    let source = watch_source(store, root, "calendar")?;
    if quiet && matches!(source, WatchSource::Linked) {
        return None;
    }
    let calendar_error = source.failure();
    // Every turn reads this list and leaves the day log out when it is
    // damaged, so every turn says so, also when the calendar is not due.
    if calendar_error.is_some() {
        unread.push("day/calendars.yaml");
    }
    let pivots = changes.as_ref().and_then(|preview| preview.pivots.as_ref());
    let meetings = if runs.contains(&"calendar") {
        match source {
            WatchSource::Mail => return None,
            WatchSource::Failed(class) => {
                source_errors.push(("calendar", class));
                MeetingPlan::default()
            }
            // An empty calendars file still allows Outlook from a plugin.
            WatchSource::Empty if quiet => MeetingPlan::default(),
            WatchSource::Local | WatchSource::Linked if quiet => return None,
            WatchSource::Local | WatchSource::Linked | WatchSource::Empty => {
                meetings(ctx, store, day)?
            }
        }
    } else {
        MeetingPlan {
            // Even a fresh cursor may have a linked Outlook source outside calendars.yaml.
            linked: matches!(source, WatchSource::Linked)
                || (!quiet
                    && calendar_error.is_none()
                    && calendar(ctx, store, day, CalendarRead::Check)?.linked),
            ..Default::default()
        }
    };
    let mut notice = None;
    let mut added = 0;
    if !meetings.rows.is_empty() {
        let held = careerbrew_day::results::load(root, day).ok()?;
        for row in &meetings.rows {
            let same = |have: &serde_json::Value| {
                have["id"] == row["id"]
                    && careerbrew_day::results::VERSION_FIELDS
                        .iter()
                        .all(|field| have[*field] == row[*field])
            };
            added += usize::from(!held.iter().any(same));
        }
    }
    if let Some(pivots) = pivots {
        // The rows are appended to these two logs: both must be readable.
        let events = root.join("changes/events.jsonl");
        store.read_text(&events, None, false).ok()?;
        // A work turn reads its results; the rows filter pivots by kind.
        if quiet && !pivot_results(root, &format!("day/{day}.jsonl")) {
            return None;
        }
        let held = careerbrew_day::results::load(root, day).ok()?;
        // A row with no id stops the append, after the events are written.
        if held.iter().any(|row| !row["id"].is_string()) {
            return None;
        }
        for row in pivots.results("")? {
            added += usize::from(!held.iter().any(|have| have["id"] == row["id"]));
        }
        if pops_up() {
            let text = format!(
                "{} change(s) in ladders, plugins, or company data: careerbrew re-planned. Details: careerbrew day results",
                pivots.len()
            );
            // An unreadable term list hands over here; `pop_up` redacts.
            ctx.say_terms()?;
            notice = Some(text);
        }
    }
    let log = root.join(format!("day/log-{day}.md"));
    let (rebuild, goal) = if !quiet {
        (None, None)
    } else if absent(&log) || added > 0 || mail.is_some() {
        let (inbox, items) = regenerate(ctx, store, root, &at, day)
            .or_else(|| watch_blame("Cannot build today's inbox"))?;
        let goal = open_goal(&items)?;
        (Some(inbox), goal)
    } else {
        (None, stored_goal(store, root)?)
    };
    let projects = projects_ready(ctx, store, root)?;
    let backend = crate::steps::rust14::watch_backend(root);
    if backend.is_none() {
        unread.push("settings.yaml");
    }
    let missing = careerbrew_web::watch_input::invalid_sources(store, root).map(|(name, _)| name);
    if let Some(file) = missing {
        unread.push(file);
        source_errors.push(("evidence", "ValueError"));
    }
    let feed = if rules_unreadable {
        unread.push("work/feed-rules.yaml");
        source_errors.push(("feed", "ValueError"));
        Vec::new()
    } else if runs.contains(&"feed") {
        if careerbrew_web::watch_input::live_sources_problem(store, root).is_some() {
            unread.push(careerbrew_web::watch_input::LIVE_SOURCES);
            source_errors.push(("feed", "ValueError"));
            Vec::new()
        } else {
            crate::steps::rust09::populated::turn_sources(ctx, missing)?
        }
    } else {
        Vec::new()
    };
    // A home with no work and saved evidence or a feed hands over.
    if quiet && !feed.is_empty() {
        return None;
    }
    // A missing list could also hold Outlook. Keep the previous log and plan.
    let outlook = careerbrew_web::watch_input::invalid_outlook(store, root);
    if outlook.is_some() {
        unread.push("outlook");
    }
    let calendar_error = calendar_error.or(missing.or(outlook).map(|_| "ValueError"));
    let sourced = !quiet && missing.is_none() && runs.contains(&"evidence");
    if sourced && crate::steps::rust28b2_collect::any_source(root, store)? {
        // The evidence plan starts `git`: what can hand over comes first.
        early(&day.to_string(), calendar_error.is_none())?;
    }
    let evidence = if sourced {
        evidence::plan(ctx, store, day)?
    } else {
        evidence::Evidence::default()
    };
    added += evidence.added;
    Some(Refresh {
        calendar_error,
        day: day.to_string(),
        evidence,
        feed,
        sent,
        runs,
        source_errors,
        unread,
        mail,
        cursors,
        changes,
        added,
        notice,
        meetings,
        snapshot: Default::default(),
        rebuild,
        caller,
        work: None,
        projects,
        backend,
        goal,
    })
}

#[repr(C)]
struct TimeVal {
    sec: i64,
    #[cfg(target_os = "macos")]
    usec: i32,
    #[cfg(not(target_os = "macos"))]
    usec: i64,
}

#[repr(C)]
struct RUsage {
    utime: TimeVal,
    stime: TimeVal,
    /// `ru_maxrss` first, then the other counters.
    rest: [i64; 14],
}

extern "C" {
    fn getrusage(who: i32, usage: *mut RUsage) -> i32;
}

/// (CPU seconds, peak RSS in MB) of this process, as `resource` reads them.
fn usage() -> (f64, f64) {
    let mut out = RUsage {
        utime: TimeVal { sec: 0, usec: 0 },
        stime: TimeVal { sec: 0, usec: 0 },
        rest: [0; 14],
    };
    // SAFETY: `out` is a writable `struct rusage` for RUSAGE_SELF (0).
    if unsafe { getrusage(0, &mut out) } != 0 {
        return (0.0, 0.0);
    }
    let secs = |t: &TimeVal| t.sec as f64 + t.usec as f64 / 1e6;
    let unit = if cfg!(target_os = "macos") {
        1024.0 * 1024.0
    } else {
        1024.0
    };
    (
        secs(&out.utime) + secs(&out.stime),
        out.rest[0] as f64 / unit,
    )
}

/// The text of a pop-up as `watch.notify` sends it: redacted, then cut to
/// 180 characters.
fn popup_text(message: &str, terms: &[String]) -> String {
    let said = careerbrew_policy::outputs::redact(message, terms);
    said.chars().take(180).collect()
}

/// `watch.notify(text)`: `osascript` shows one pop-up (10 s at most). Every
/// pop-up is redacted here. With a term list that cannot be read, none is shown.
pub(super) fn pop_up(root: &Path, message: &str) -> Option<()> {
    if !pops_up() {
        return Some(());
    }
    pop_up_through(root, message, &|args| {
        if show(args).is_none() {
            step_failed(root, "notify", "OSError");
        }
        Some(())
    })
}

/// `pop_up` without the platform gate, with `send` in place of `osascript`.
pub(super) fn pop_up_through(
    root: &Path,
    message: &str,
    send: &dyn Fn(&[String]) -> Option<()>,
) -> Option<()> {
    let (terms, _) = crate::all_terms(root)?;
    send(&pop_up_args(&popup_text(message, &terms)))
}

/// The message stays one argument: it is never part of the script.
fn pop_up_args(message: &str) -> Vec<String> {
    [
        "-e",
        "on run argv",
        "-e",
        "display notification (item 1 of argv) with title \"careerbrew\"",
        "-e",
        "end run",
        message,
    ]
    .map(str::to_owned)
    .to_vec()
}

fn show(args: &[String]) -> Option<()> {
    if !pops_up() {
        return Some(());
    }
    let mut child = std::process::Command::new(which("osascript")?)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .ok()?;
    for _ in 0..200 {
        if child.try_wait().ok()?.is_some() {
            return Some(());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = child.kill();
    let _ = child.wait();
    None
}

pub(super) struct CycleStats {
    /// The result rows the cycle added: 0 when the changes source failed.
    pub(super) added: usize,
    pub(super) cpu_ms: i64,
    pub(super) rss_mb: f64,
}

impl Refresh {
    /// Only startup previews the goal before the model runs. If a failed replan
    /// would leave a different goal, startup builds the page after the work turn.
    pub(super) fn page_goal(&mut self, store: &Store<'_>, root: &Path) -> Option<Option<Item>> {
        if self.rebuild.is_some()
            && self
                .changes
                .as_ref()
                .and_then(|c| c.pivots.as_ref())
                .is_some_and(|p| p.calls_model())
            && !absent(&root.join(format!("day/log-{}.md", self.day)))
        {
            let shown = |goal: &Option<Item>| {
                goal.as_ref()
                    .map(|item| (item.label.clone(), item.detail.clone()))
            };
            if shown(&stored_goal(store, root)?) != shown(&self.goal) {
                return None;
            }
        }
        Some(self.goal.take())
    }

    /// A fresh cursor skips the poll. Fetch only if a later plan needs it.
    pub(super) fn calendar_snapshot(
        &self,
        ctx: &Ctx,
        store: &Store<'_>,
    ) -> Result<Option<&Calendar>, &'static str> {
        if !self.meetings.linked {
            return Ok(None);
        }
        self.snapshot
            .get_or_init(|| calendar(ctx, store, self.day.parse().ok()?, CalendarRead::Facts))
            .as_ref()
            .map(Some)
            .ok_or("calendar")
    }

    /// The day the plan was made for.
    pub(super) fn day(&self) -> &str {
        &self.day
    }

    /// `watch._src_changes`: the pivots, the pop-up, and the day's result
    /// rows. Ok(Err) holds the class of the exception a model reply raises.
    fn record(
        &self,
        ctx: &Ctx,
        pivots: &crate::steps::rust25::Prepared,
        snapshot: &str,
    ) -> Option<Result<usize, String>> {
        let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
        // A change re-assesses the promotion case from the saved evidence, and
        // the rows of a connector or `gh` are saved only by now. The plan
        // already read this home, and its result stays if this read fails.
        let late = if self.evidence.collects() {
            crate::steps::rust25::snapshot_check(ctx, &vault).and_then(|checked| checked.pivots)
        } else {
            None
        };
        let pivots = late.as_ref().unwrap_or(pivots);
        match pivots.apply(ctx, &vault, snapshot) {
            Ok(()) => {}
            Err(Some(class)) => return Some(Err(class)),
            Err(None) => return None,
        }
        if let Some(notice) = &self.notice {
            pop_up(&ctx.root, notice)?;
        }
        let at = careerbrew_career::when::iso_seconds(&crate::steps::rust18::py_now(ctx)?);
        let rows = pivots.results(&at)?;
        careerbrew_day::results::append(&ctx.root, &rows, self.day.parse().ok()?)
            .ok()
            .map(Ok)
    }

    /// `watch._learn_sent`: a failed day is named and ends the learning.
    fn learn_sent(&self, ctx: &Ctx) {
        let writer = careerbrew_day::promises::WithWriter(crate::steps::rust17::save_pm_projects);
        for day in &self.sent {
            if careerbrew_day::pm_learn::learn_sent(&ctx.root, day, &writer).is_err() {
                emit_fields(
                    &ctx.root,
                    "day.source.error",
                    &[("source_kind", key("pm-sent")), ("error", key("OSError"))],
                );
                return;
            }
        }
    }

    /// The cycle's writes, in Python's order. `extra`: the files the
    /// start's `daylog.save` accepts. Err names the step that failed.
    pub(super) fn run(
        &self,
        ctx: &Ctx,
        store: &Store<'_>,
        extra: &dyn Fn(&str) -> bool,
    ) -> Result<CycleStats, &'static str> {
        self.run_with_notifier(ctx, store, extra, &pop_up, &|_| {})
    }

    pub(super) fn run_with_notifier(
        &self,
        ctx: &Ctx,
        store: &Store<'_>,
        extra: &dyn Fn(&str) -> bool,
        notify: &dyn Fn(&Path, &str) -> Option<()>,
        log: &dyn Fn(&str),
    ) -> Result<CycleStats, &'static str> {
        let root = ctx.root.as_path();
        let (cpu_before, _) = usage();
        let mut cursors = self.cursors.clone();
        let mut calendar_added = false;
        let results_lock = root.join(format!("day/.{}.jsonl.lock", self.day));
        let mut added = 0;
        let mut new_mail = 0;
        use careerbrew_feed::unread::MissingList;
        let partial_feed = self.unread.iter().find_map(|file| match *file {
            "work/sources.yaml" => Some(MissingList::Sources),
            "work/connectors.yaml" => Some(MissingList::Connectors),
            _ => None,
        });
        for name in &self.runs {
            let state = read_state(store, root).ok_or("refresh")?;
            if get_pair(&state, "state") == Some(&key("paused")) {
                break;
            }
            let mail_started = (*name == "mail").then(wall_now);
            // A source that fails keeps its error in its cursor.
            let mut failed = self
                .source_errors
                .iter()
                .find(|(source, _)| source == name)
                .map(|(_, class)| (*class).to_owned());
            match *name {
                _ if failed.is_some() => {}
                // The pull logs its own rows.
                "feed" if !self.feed.is_empty() => {
                    failed = match crate::steps::rust09::populated::pull_turn(
                        root,
                        &self.feed,
                        partial_feed,
                    ) {
                        Ok(note) => {
                            if let Some(note) = note {
                                log(&format!("note: {note}"));
                            }
                            None
                        }
                        Err(class) => Some(class.to_owned()),
                    };
                }
                "feed" => {
                    // A removed source takes its message with it (#3332). A
                    // list that cannot be written fails no turn.
                    if partial_feed.is_none() {
                        let _ = careerbrew_feed::unread::clear(root);
                    }
                    emit_fields(
                        root,
                        "work.feed.pull",
                        &[
                            ("errors", canon_int(0)),
                            ("new", canon_int(0)),
                            ("sources", canon_int(0)),
                            ("status", key("ok")),
                        ],
                    )
                }
                "evidence" => {
                    if self.evidence.collects() {
                        // The step logs its own rows.
                        failed = crate::steps::rust28b2_collect::collect_turn(ctx)
                            .ok_or("refresh")?
                            .map(str::to_owned);
                    } else if let Some(class) = self.evidence.interrupted(ctx, store) {
                        failed = Some(class.to_owned());
                    } else {
                        let (new, errors) = self.evidence.collect(ctx, store).ok_or("refresh")?;
                        emit_fields(
                            root,
                            "work.collect",
                            &[
                                ("errors", canon_int(errors)),
                                ("new", canon_int(new)),
                                ("status", key("ok")),
                            ],
                        );
                    }
                    if failed.is_none() {
                        added += self
                            .evidence
                            .append(ctx, store, &self.day)
                            .ok_or("refresh")?;
                    }
                }
                "memory" => {
                    touch(&root.join("work/.projects.yaml.lock")).ok_or("refresh")?;
                    touch(&root.join("work/.memory-sync.lock")).ok_or("refresh")?;
                    if self.projects {
                        failed = sync_memory(root).err().map(str::to_owned);
                    }
                }
                "calendar" => {
                    let day = self.day.parse().map_err(|_| "calendar")?;
                    let fetched;
                    let (rows, notes) = if let Some(loaded) = self.calendar_snapshot(ctx, store)? {
                        let (events, errors) = loaded.clone().into_facts();
                        fetched = meeting_rows(ctx, store, events, errors).ok_or("calendar")?;
                        (&fetched.0, &fetched.1)
                    } else {
                        (&self.meetings.rows, &self.meetings.notes)
                    };
                    let notes = notes.iter().map(String::as_str);
                    crate::steps::rust28c::calendar_note_events(ctx, notes);
                    if !rows.is_empty() {
                        let saved = careerbrew_day::results::append(root, rows, day)
                            .map_err(|_| "refresh")?;
                        calendar_added = saved > 0;
                        added += saved;
                    }
                    if self.unread.contains(&"outlook") {
                        failed = Some("ValueError".to_owned());
                    }
                }
                "mail" => {
                    if let (Some(plan), Some(started)) = (&self.mail, mail_started) {
                        let last = Canon::Map(cursors.clone());
                        let days = mail_last_good(&last)
                            .and_then(|v| match v {
                                Canon::Str(at) => careerbrew_vault::clock::parse(at).ok(),
                                _ => None,
                            })
                            .map_or(1, |(at, _)| ((started - at).num_days() + 1).clamp(1, 14));
                        let day = self.day.parse().map_err(|_| "refresh")?;
                        match plan.poll(ctx, store, days, day) {
                            Ok((count, partial)) => {
                                added += count;
                                new_mail = count;
                                if partial {
                                    failed = Some("RuntimeError".to_owned());
                                }
                            }
                            Err(class) => failed = Some(class.to_owned()),
                        }
                    }
                }
                "changes" => {
                    if let Some(changes) = &self.changes {
                        let _lock =
                            crate::steps::rust25::lock_changes(root).map_err(|_| "refresh")?;
                        let path = root.join("changes/snapshot.json");
                        let saved = store.read_text(&path, None, false).map_err(|_| "refresh")?;
                        // Another check committed after the preview. Keep
                        // its hashes and leave this source due for a retry.
                        if saved != changes.old {
                            continue;
                        }
                        if let Some(pivots) = &changes.pivots {
                            match self.record(ctx, pivots, &changes.text).ok_or("refresh")? {
                                Ok(rows) => added += rows,
                                Err(class) => failed = Some(class),
                            }
                        } else if let Err(error) = store.write_text(&path, &changes.text) {
                            // A failed write of the snapshot is Python's error
                            // for this source, and the cycle keeps it.
                            let StoreError::Io(error) = error else {
                                return Err("refresh");
                            };
                            failed = Some(crate::steps::unowned::os_error_name(&error).to_owned());
                        }
                    }
                }
                _ => {}
            }
            if failed.is_none() {
                touch(&results_lock).ok_or("refresh")?;
            }
            let stamp = wall_now().format("%Y-%m-%dT%H:%M:%S").to_string();
            let mut cursor = vec![
                (key("at"), Canon::Str(stamp)),
                (key("ok"), Canon::Bool(failed.is_none())),
            ];
            if let Some(class) = failed {
                emit_fields(
                    root,
                    "day.source.error",
                    &[
                        ("source_kind", key(name)),
                        ("error", Canon::Str(class.to_ascii_lowercase())),
                        ("story", key("us-26")),
                    ],
                );
                cursor.push((key("error"), Canon::Str(class)));
            } else if let Some(started) = mail_started {
                let now = Canon::Str(started.format("%Y-%m-%dT%H:%M:%S").to_string());
                cursor.push((key("last_good"), now));
            }
            cursors = save_cursor(store, root, cursors, name, cursor)?;
        }
        // `_rebuild`'s notice, against the state as it is now.
        let notice = |p: usize, q: usize| -> Result<(), &'static str> {
            let wanted = format!("{p}:{q}");
            let last = read_state(store, root).ok_or("refresh")?;
            if p + q > 0 && get_pair(&last, "last_inbox") != Some(&Canon::Str(wanted.clone())) {
                update_state(store, root, vec![("last_inbox", Canon::Str(wanted))])
                    .ok_or("refresh")?;
                let text = format!(
                    "careerbrew has {p} proposal(s) and {q} question(s) for you. Open: careerbrew"
                );
                pop_up(root, &text).ok_or("refresh")?;
            }
            Ok(())
        };
        let refreshed = || {
            touch(&root.join("work/.projects.yaml.lock")).ok_or("refresh")?;
            // The refresh logs its own row.
            if self.projects {
                crate::steps::rust28a::watch_refresh(ctx, true).ok_or("research")?;
                return Ok(());
            }
            emit_fields(
                root,
                "work.project",
                &[
                    ("action", key("refresh")),
                    ("count", canon_int(0)),
                    ("status", key("ok")),
                ],
            );
            Ok::<(), &'static str>(())
        };
        let rebuilds = added > 0 || needs_log(root, &self.day);
        // A row saved while the turn planned: the plan made no rebuild.
        let late = self.work.is_none() && added > 0 && (self.evidence.runs || calendar_added);
        let wall = match &self.work {
            Some(work) => Some(work.wall),
            None if late => Some(crate::steps::rust28c::wall_now(ctx).ok_or("day-log")?),
            None => None,
        };
        // Such a row is a kept work record, which a start's list leaves out.
        let also = |rel: &str| extra(rel) || (late && WORK_RECORDS.contains(&rel));
        if let Some(wall) = wall.filter(|_| rebuilds) {
            refreshed()?;
            // New result rows can change what the inbox proposes, and Python
            // reads the projects the two steps above may rewrite.
            let fresh;
            let inbox = match &self.work {
                Some(work) if added == 0 && !self.projects && self.feed.is_empty() => {
                    Some(&work.inbox)
                }
                _ => {
                    fresh = crate::steps::rust13::watch::plan(ctx, store);
                    fresh.as_ref()
                }
            };
            let promo_failed = crate::steps::rust28c::watch_promo_fails(store, root);
            let written = match inbox {
                Some(inbox) if promo_failed && inbox.failed.is_none() => Err("TypeError"),
                // The plan already knows that Python's inbox step fails.
                Some(inbox) => match inbox.failed {
                    Some(class) => Err(class),
                    None => inbox.write(ctx, store),
                },
                None => Err("ValueError"),
            };
            let (p, q) = match written {
                Ok(counts) => counts,
                Err(class) => inbox_failed(root, store, class)?,
            };
            // Broken notices can mask unreadable inbox inputs. Keep the log
            // stale for those inputs so needs_log retries after repair.
            let deferred = (partial_feed.is_some()
                || self.unread.contains(&"work/feed-rules.yaml"))
            .then_some("ValueError");
            if let Some(class) = self.calendar_error.or(deferred) {
                step_failed(root, "log", class);
            } else if self.work.as_ref().is_some_and(|work| work.invalid_hour) {
                step_failed(root, "log", "ValueError");
            } else if promo_failed {
                step_failed(root, "log", "TypeError");
            } else {
                let mut why = "OSError";
                let saved = daylog::save_for_watch(
                    self.caller,
                    ctx,
                    wall,
                    &also,
                    true,
                    &mut why,
                    self.calendar_snapshot(ctx, store)?,
                );
                if saved != Some(true) {
                    step_failed(root, "log", why);
                }
            }
            self.learn_sent(ctx);
            weekly_metrics(ctx);
            notice(p, q)?;
        } else if let Some(inbox) = self.rebuild.as_ref().filter(|_| rebuilds) {
            refreshed()?;
            // `_merge` under the lock reads the items stored now.
            let created_at = crate::steps::rust18::py_now(ctx)
                .map(|at| careerbrew_career::when::iso_seconds(&at))
                .ok_or("inbox")?;
            let written = careerbrew_vault::lock::with_exact_lock(&inbox.lock, || {
                let (_, stored) =
                    crate::steps::rust13::inbox_items(store, &inbox.path).ok_or("ValueError")?;
                let items =
                    merge(&stored, inbox.fresh.as_ref(), &created_at, false).ok_or("ValueError")?;
                let body = careerbrew_vault::json_yaml::json_write(&Canon::Map(vec![(
                    text("items"),
                    Canon::List(items.clone()),
                )]))
                .map_err(|_| "ValueError")?;
                store
                    .write_text(&inbox.path, &body)
                    .map_err(|error| crate::steps::unowned::store_error_name(&error))?;
                Ok::<_, &'static str>(open_counts(&items))
            })
            .map_err(|error| crate::steps::unowned::os_error_name(&error))
            .and_then(|counts| counts);
            let (p, q) = match written {
                Ok((p, q)) => {
                    emit_fields(
                        root,
                        "day.inbox",
                        &[("items", canon_int(p + q)), ("status", key("ok"))],
                    );
                    (p, q)
                }
                Err(class) => inbox_failed(root, store, class)?,
            };
            if let Some(class) = self.calendar_error {
                step_failed(root, "log", class);
            } else {
                let mut why = "OSError";
                let watched = matches!(self.caller, Caller::Watch);
                let saved = crate::steps::rust28c::prepare_save(ctx, watched, extra)
                    .and_then(|saved| saved.write_why(ctx, &mut why));
                if saved.is_none() {
                    step_failed(root, "log", why);
                }
            }
            self.learn_sent(ctx);
            weekly_metrics(ctx);
            notice(p, q)?;
        } else {
            self.learn_sent(ctx);
        }
        // `watch._notify_events`: a failure never stops the cycle.
        if self.backend.is_none() {
            step_failed(root, "notify", "ValueError");
        } else if !crate::steps::rust14::watch_notify_on(root) {
            emit_fields(
                root,
                "notify.check",
                &[
                    ("batched", canon_int(0)),
                    ("capped", canon_int(0)),
                    ("held", canon_int(0)),
                    ("new", canon_int(0)),
                    ("sent", canon_int(0)),
                    (
                        "source_kind",
                        key(self.backend.as_deref().unwrap_or("none")),
                    ),
                    ("status", key("off")),
                ],
            );
        } else if let Err(error) = crate::steps::rust14::watch_notify(ctx) {
            // Python's reader fails on broken notices with its JSON error.
            let class = if crate::steps::rust13::watch::broken_notices(store, root) {
                "JSONDecodeError"
            } else {
                error.class
            };
            emit_fields(
                root,
                "day.source.error",
                &[
                    ("error", Canon::Str(class.to_ascii_lowercase())),
                    ("source_kind", key("notify")),
                    ("story", key("us-62")),
                ],
            );
        }
        // `watch._telemetry`: a watcher makes the day's send too (#1947).
        crate::steps::rust24::daily_send(ctx);
        crate::steps::rust19ops::watch_scan(ctx, store, pop_up);
        let (cpu_after, rss) = usage();
        let cpu_ms = (((cpu_after - cpu_before) * 1000.0) as i64).max(0);
        let rss_mb = (rss * 10.0).round() / 10.0;
        if new_mail > 0 {
            notify(root,&format!("{new_mail} new interview email(s). Log each stage with: careerbrew jobs log <company> <tier> <stage>")).ok_or("refresh")?;
        }
        emit_fields(
            root,
            "day.cycle",
            &[
                ("added", canon_int(added)),
                ("cpu_ms", Canon::Int(cpu_ms.into())),
                ("rss_mb", Canon::Float(rss_mb)),
            ],
        );
        let stats = Canon::Map(vec![
            (key("added"), canon_int(added)),
            (key("cpu_ms"), Canon::Int(cpu_ms.into())),
            (key("rss_mb"), Canon::Float(rss_mb)),
            (
                key("at"),
                Canon::Str(wall_now().format("%Y-%m-%dT%H:%M:%S").to_string()),
            ),
        ]);
        // `(s.get("cpu_history") or [])[-49:] + [cpu_ms]`, read under the
        // state lock so a cycle the watcher ends at the same time keeps its
        // entry.
        update_state_with(store, root, |state| {
            let mut history = match get_pair(state, "cpu_history") {
                Some(Canon::List(items)) => items.clone(),
                Some(other) if truthy(other) => return None,
                _ => Vec::new(),
            };
            if history.len() > 49 {
                history.drain(..history.len() - 49);
            }
            history.push(Canon::Int(cpu_ms.into()));
            Some(vec![
                ("last_cycle", stats),
                ("cpu_history", Canon::List(history)),
            ])
        })
        .ok_or("refresh")?;
        Ok(CycleStats {
            added,
            cpu_ms,
            rss_mb,
        })
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_pop_up_is_redacted_then_cut() {
        let terms = vec!["proposal".to_owned()];
        let said = super::popup_text("careerbrew has 1 proposal(s)", &terms);
        assert_eq!(said, "careerbrew has 1 [REDACTED](s)");
        let long = format!("{} proposal", "x".repeat(170));
        let said = super::popup_text(&long, &terms);
        assert_eq!(said, format!("{} [REDACTED", "x".repeat(170)));
        assert_eq!(said.chars().count(), 180);
    }

    use super::*;

    fn item(id: &str, status: &str, created_at: &str) -> Canon {
        Canon::Map(vec![
            (text("id"), text(id)),
            (text("type"), text("proposal")),
            (text("kind"), text("goal")),
            (text("text"), text("old text")),
            (text("why"), text("old why")),
            (text("data"), Canon::Map(Vec::new())),
            (text("status"), text(status)),
            (text("created_at"), text(created_at)),
        ])
    }

    fn fresh() -> crate::steps::rust13::Goal {
        (
            "goal-1".into(),
            "new text".into(),
            "new why".into(),
            Canon::Map(vec![(text("title"), text("Close the gap"))]),
        )
    }

    /// The run merges what is stored under the lock, as `_merge` does: a
    /// goal another process wrote after the plan keeps its own
    /// `created_at` and gets the fresh words; a decided item stays; a
    /// stale open item goes.
    #[test]
    fn the_run_merges_an_inbox_written_after_the_plan() {
        let stored = vec![
            item("stale", "open", "2026-11-29T08:00:00"),
            item("goal-1", "open", "2026-11-30T09:00:01"),
            item("done", "accepted", "2026-11-28T08:00:00"),
        ];
        let fresh = fresh();
        let items = merge(&stored, Some(&fresh), "2026-11-30T09:00:00", false).unwrap();
        let ids: Vec<&str> = items.iter().map(|i| get_str(i, "id").unwrap()).collect();
        assert_eq!(ids, ["goal-1", "done"]);
        assert_eq!(
            get_str(&items[0], "created_at"),
            Some("2026-11-30T09:00:01")
        );
        assert_eq!(get_str(&items[0], "text"), Some("new text"));
        assert_eq!(get_str(&items[0], "why"), Some("new why"));
        assert_eq!(get(&items[0], "data"), Some(&fresh.3));
        assert_eq!(open_counts(&items), (1, 0));
    }

    /// With nothing stored the fresh goal is appended with the run's stamp;
    /// a decided goal of the same id is kept and nothing is appended.
    #[test]
    fn the_merge_appends_only_an_unknown_goal() {
        let fresh = fresh();
        let items = merge(&[], Some(&fresh), "2026-11-30T09:00:00", false).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(
            get_str(&items[0], "created_at"),
            Some("2026-11-30T09:00:00")
        );
        assert_eq!(get_str(&items[0], "status"), Some("open"));
        let decided = vec![item("goal-1", "dismissed", "2026-11-29T08:00:00")];
        let items = merge(&decided, Some(&fresh), "2026-11-30T09:00:00", false).unwrap();
        assert_eq!(items, decided);
        assert_eq!(open_counts(&items), (0, 0));
    }
}
