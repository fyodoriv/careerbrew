//! Native CLI handlers owned by `rust-28c` (see `steps/mod.rs`).
//!
//! `work focus`, `day pm-grade` and `day send` all start from the planner
//! (`day/planner.py`: `next_step`, `build`, `plan_week`) and, for the last
//! two, the day log (`day/log.py`: `save`, `pm_report`). This port serves
//! them for a data folder whose only career data is `work/tasks.yaml`: no
//! settings, no results, no calendar, no projects, no feed, no evidence.
//! Then nothing is done today, the plan for the next workday comes from
//! the planner, and the PM draft is one `Other:` line (or "Nothing
//! recorded yet."). The ladder is the built-in `generic-swe` at `senior`.
//!
//! Since rust-28l (#452) it also serves the files a home that uses only
//! tasks gathers day after day: `settings.yaml` (`settings`: the work
//! hours and days, the PM title, `pm_send_via` and `pm_email`, and the
//! settings these commands never read), `metrics.jsonl` (the estimate
//! ratios `calibration` reads), every day's plan, log and shown draft
//! (yesterday's plan carries its tasks over), empty lock files, and the
//! fields `work task` and `work done` write (`source`, `why`, `added_at`,
//! an empty `links` list, `done_at`, `actual_h`).
//!
//! It also serves the files the watcher, the web app and `day next` keep
//! beside them, which these commands never read: `day/watch.json`,
//! `day/cursors.json`, `day/notifications.json`, `day/web.json`,
//! `day/web-token.json`, `day/suggestions.jsonl` and
//! `changes/snapshot.json`. And it serves `day/inbox.json` when no item
//! in it is dismissed: then every signal weight is 1.0, so the open
//! questions keep their stored order in the day log's "Open questions for
//! me" section (the PM draft never shows them).
//!
//! It refuses (exit 64, Python then runs it) before any write when:
//! - the data folder holds any other file (results, a calendar, projects,
//!   the feed, evidence, goals); today's plan must be a map
//!   with no prep or study item;
//! - a setting is one `settings` does not serve (another ladder or level,
//!   `pm_slack`, `timezone`, `project_priority`, a key it does not know)
//!   or has an odd type;
//! - a task has links, an impact record or another unknown field, or an
//!   open task's title is not plain words: only
//!   ASCII letters, spaces and the marks in `PLAIN_MARKS`, and no word a
//!   content check reads (an estimate, "take", "no action", "nothing to do");
//! - `day pm-grade --record` would record a line as evidence;
//! - the inbox has a dismissed item, an item of another status or type, or
//!   an open proposal of a kind other than `agent-task` and `goal`;
//! - stdout is a terminal or plugin policy grants business reading;
//!   both forms can show business text;
//! - `CAREERBREW_EXTRA_KNOWLEDGE` is set (it can add ladders);
//! - `CAREERBREW_NOW` is a form this port does not read, or has an offset
//!   (the work hours are read in the local zone);
//! - `day send --yes` (posts to Slack).
//!
//! Since rust-29g (#452, `rust29g_real.rs`) these three commands also
//! serve the inbox's dismissed items and signal resets (the questions'
//! weights), the `timezone` and `pm_slack` settings, `telemetry.json`,
//! `day/loops.json` and `work/feed/feed-cycle.json`, `day pm-grade
//! --record` (the tagged lines become evidence) and `day send --text`
//! (the content checks and the unlinked-reference refusal of
//! `careerbrew_day::pm_checks`, for text `pm_checks::plain_text` accepts).
//! The bare start (`prepare_save`) keeps the narrower home.
use super::Ctx;
use crate::args::Parsed;
use crate::events;
use crate::Outcome;
use careerbrew_day::focus;
use careerbrew_day::meetings;
use careerbrew_day::planner as plan;
use careerbrew_vault::canon::Canon;
use careerbrew_vault::store::Store;
use std::io::Write;
use std::path::Path;

#[path = "rust28c_daylog.rs"]
mod daylog;
#[path = "rust28c_daylog_web.rs"]
mod daylog_web;
pub use daylog_web::web_daylog;
#[path = "rust29g_real.rs"]
mod real;

/// The route keys this module serves. Each one must be routed `native` in
/// `config/native-routes.txt` and have a parity case in
/// `crates/cbcli/tests/step_rust28c.rs`.
pub const COMMANDS: &[&str] = &["work.focus", "day.pm-grade", "day.send"];

/// This module's entry in `super::STEPS`, collected by `build.rs`.
pub const STEP: super::Step = super::Step {
    id: "rust-28c",
    commands: COMMANDS,
    run,
};

/// The built-in ladder's competencies (`generic-swe`), in ladder order.
const COMPETENCIES: &[(&str, &str)] = &[
    ("delivery", "Delivery and execution"),
    ("quality", "Code quality and reliability"),
    ("impact", "Measurable impact"),
    ("design", "Technical design"),
    ("ownership", "Ownership and operations"),
    ("leadership", "Leadership and mentoring"),
    ("collaboration", "Collaboration and communication"),
];

/// The draft `pm_report` builds when nothing is recorded.
const EMPTY_DRAFT: &str = "Nothing recorded yet.";

const WHY: &str = "  why: run in your terminal or open the Dashboard view";

/// Runs one of `COMMANDS`; None refuses (exit 64) and Python runs it.
pub fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    if !hidden_view(ctx)? {
        return None;
    }
    if name == "day.send" && args.flag("yes") {
        return None;
    }
    let terms = ctx.say_terms()?;
    let plugin_lock = ctx.root.join("plugins.lock.json");
    if plugin_lock.is_file()
        && careerbrew_career::promo::ladders()
            .ok()?
            .get("generic-swe")?["origin"]
            .as_str()?
            != "base"
    {
        return None;
    }
    let started = std::time::Instant::now();
    let store_ctx = careerbrew_vault::transfer::Context::from_env().ok()?;
    let store = store_ctx.store();
    let cfg = settings(&store, &ctx.root, true)?;
    let via = match args.text("via") {
        None => cfg.via,
        Some("slack") => "slack",
        Some("email") => "email",
        Some(_) => return None,
    };
    let day_plan = DayPlan::new(local_now(&ctx.root)?);
    let day = day_plan.day;
    let focus = name == "work.focus";
    let home = home(&ctx.root, day, true, true, &|rel| {
        (focus && (rel == PROJECTS || rel == GOALS || rel == meetings::FILE))
            || output_terms_file(rel)
            // A plugin may set the title or the hours (team settings): Python.
            || (!focus
                && !plugin_lock.exists()
                && super::rust15::initial_list_ok(&ctx.root, rel))
    })?;
    let planner = planner(
        ctx,
        &store,
        &day_plan,
        &home,
        cfg.inputs,
        name != "work.focus",
    )?;
    if name == "work.focus" {
        if !week_gates_read(ctx, &day_plan, &planner) {
            return None;
        }
        return focus_tasks(ctx, &store, &day_plan, &home, &planner, &terms);
    }
    let parts = focus_parts(&ctx.root, &planner, &day_plan, &home)?;
    let log = day_log(&planner, &day_plan, &parts, &home.questions);
    let tagged = grade_lines(&log.draft)?;
    match name {
        "day.pm-grade" => {
            save_log(ctx, &store, &day_plan, &parts, &log, &tagged)?;
            grade_event(ctx, &tagged);
            let recorded = if args.flag("record") {
                real::record(ctx, &log.draft, &tagged, &day.to_string())?
            } else {
                0
            };
            let stdout = if args.flag("json") {
                grade_json(&tagged, recorded)
            } else {
                let mut out = String::from(
                    "ladder generic-swe, next level senior (for you only: never part of the sent update)\n",
                );
                for (i, (_, title)) in COMPETENCIES.iter().enumerate() {
                    let n = shown(&tagged, i);
                    out.push_str(&format!("  {:<6} {title} ({n} line(s))\n", coverage(n)));
                }
                if args.flag("record") {
                    out.push_str(&format!("recorded {recorded} tagged line(s) as evidence\n"));
                }
                out
            };
            let out = done(stdout, 0, true);
            if args.flag("json") {
                return Some(out);
            }
            super::said(out, &terms, super::Said::Lines)
        }
        "day.send" => {
            // `a.text if a.text else pm["body"]`: the free text, or the draft.
            let text = args
                .text("text")
                .filter(|t| !t.is_empty())
                .unwrap_or(&log.draft);
            if !careerbrew_day::pm_checks::plain_text(text) {
                return None;
            }
            save_log(ctx, &store, &day_plan, &parts, &log, &tagged)?;
            let checks = careerbrew_day::pm_checks::content_checks(text);
            let unlinked = careerbrew_day::pm_checks::unlinked_refs(text);
            let (stdout, code) = if unlinked > 0 {
                emit(
                    ctx,
                    "day.pm.draft",
                    &[
                        ("status", F::S("refused")),
                        (
                            "unlinked",
                            F::I(i64::try_from(unlinked).unwrap_or(i64::MAX)),
                        ),
                    ],
                );
                (
                    format!("not sent: {unlinked} line(s) name a PR or ticket with no link; add a link (for example [#12](https://...)) or remove the number\n"),
                    1,
                )
            } else if via == "email" {
                (
                    format!(
                        "mailto:{}?subject={}&body={}\nopen that link to get a draft in your mail app; you press send\n",
                        quote(&cfg.email),
                        quote(&format!("{} {day}", cfg.title)),
                        quote(text)
                    ),
                    0,
                )
            } else {
                let mut out = String::new();
                if log.draft != EMPTY_DRAFT {
                    // `_why_shown`: one owner-only note for the draft's one line.
                    out.push_str("why it matters: 1 note(s) for the owner (never sent; they read them in a terminal or the web app)\n");
                }
                if !checks.is_empty() {
                    // `dict.fromkeys`: each rule once, in order of appearance.
                    let mut rules: Vec<&str> = Vec::new();
                    for rule in &checks {
                        if !rules.contains(rule) {
                            rules.push(rule);
                        }
                    }
                    out.push_str(&format!(
                        "content checks: {} ({})\n",
                        checks.len(),
                        rules.join(", ")
                    ));
                }
                out.push_str(
                    "not sent: add --yes to post it to Slack (agents: only after the user says yes)\n",
                );
                (out, 2)
            };
            // `cli.main` adds `saves` for this command (time_saved.COMMAND_ACTION).
            let ms = i64::try_from(started.elapsed().as_millis()).unwrap_or(0);
            emit(
                ctx,
                "cli.run",
                &[
                    ("command", F::S("day.send")),
                    ("ms", F::I(ms)),
                    ("saves", F::S("pm_update")),
                    ("status", F::S(if code == 0 { "ok" } else { "fail" })),
                    ("via", F::S(ctx.env.caps.via)),
                ],
            );
            super::said(done(stdout, code, false), &terms, super::Said::Lines)
        }
        _ => None,
    }
}

fn done(stdout: String, code: i32, emit_event: bool) -> Outcome {
    Outcome {
        stdout,
        stderr: String::new(),
        code,
        emit_event,
    }
}

/// `calendar.now()` as local wall-clock microseconds since the epoch, or
/// None when the pin cannot be read (it panics) or is a form this port does
/// not serve.
fn local_now(root: &Path) -> Option<i64> {
    if let Ok(pin) = std::env::var("CAREERBREW_NOW") {
        if !plain_pin(&pin) {
            return None;
        }
    }
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let got = std::panic::catch_unwind(|| {
        let at = careerbrew_teacher::now_local(root);
        at.timestamp_micros() + i64::from(at.offset().local_minus_utc()) * 1_000_000
    })
    .ok();
    std::panic::set_hook(hook);
    got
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
    // A pin with an offset keeps that offset, while the work hours use the
    // local zone: serve only naive pins, which read in the local zone.
    rest.is_empty()
}

const DAY_US: i64 = 86_400_000_000;

/// A local day as days since 1970-01-01.
#[derive(Clone, Copy, PartialEq)]
struct Day(i64);

impl Day {
    fn add(self, n: i64) -> Day {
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
enum Plan {
    Missing,
    /// A non-empty map: `next_step` reads it and builds none. It holds the
    /// task ids of its schedule.
    Kept(Vec<String>, Vec<Option<String>>),
}

struct Home {
    plan: Plan,
    /// `work/tasks.yaml` exists.
    tasks: bool,
    /// `metrics.jsonl` exists.
    metrics: bool,
    /// Yesterday's plan file exists.
    yesterday: bool,
    /// The inbox's open questions, in the order the day log lists them.
    questions: Vec<String>,
    /// Today's kept study blocks: each id and its planned end.
    study_ends: Vec<(String, i64)>,
}

/// Bookkeeping files these commands never read: the watcher's state and
/// checkpoints, the notifications, the web app's state and token, the
/// planner's suggestion log (`day next`, the watcher) and the change
/// check's snapshot.
const UNREAD_FILES: &[&str] = &[
    "day/watch.json",
    "day/cursors.json",
    "day/notifications.json",
    "day/web.json",
    "day/web-token.json",
    "day/suggestions.jsonl",
    "changes/snapshot.json",
];

/// One field of a JSON object.
fn field<'a>(fields: &'a [(Canon, Canon)], name: &str) -> Option<&'a Canon> {
    fields
        .iter()
        .find(|(k, _)| matches!(k, Canon::Str(k) if k == name))
        .map(|(_, v)| v)
}

/// What `settings.yaml` sets for these commands: the planner's work hours
/// and days, and the PM update's title, channel and address.
struct Cfg {
    inputs: plan::Inputs,
    title: String,
    via: &'static str,
    email: String,
    slack: String,
}

/// Settings these commands never read (`config.DEFAULTS` keys outside the
/// planner, the day log and the PM update): any value is served.
const UNREAD: &[&str] = &[
    "work_wrap_minutes",
    "backup_targets",
    "backup_icloud",
    "serve_port",
    "web_cache_seconds",
    "web_token_max_days",
    "web_tab_cache",
    "web_server",
    "start_watch",
    "start_web",
    "first_run_checklist",
    "run_pages",
    "metrics_share",
    "telemetry_consent",
    "checkup_artifact_url",
    "pro_data_url",
    "feed_keep_days",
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
    "agent_quiet_minutes",
    "work_session_cap",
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
    "work_signin_probe",
];

/// `HH:MM` as `config._hhmm` accepts it, in minutes after midnight.
fn hhmm(text: &str) -> Option<i64> {
    let b = text.as_bytes();
    if b.len() != 5 || b[2] != b':' || ![0, 1, 3, 4].iter().all(|&i| b[i].is_ascii_digit()) {
        return None;
    }
    let h = i64::from(b[0] - b'0') * 10 + i64::from(b[1] - b'0');
    let m = i64::from(b[3] - b'0') * 10 + i64::from(b[4] - b'0');
    (h < 24 && m < 60).then_some(h * 60 + m)
}

/// Reads `settings.yaml` as `config.get` and `planner.settings` do; None
/// refuses a setting this port does not serve or an odd value.
fn settings(store: &Store, root: &Path, wide: bool) -> Option<Cfg> {
    let mut cfg = Cfg {
        inputs: plan::Inputs::default(),
        title: "Daily update".to_string(),
        via: "slack",
        email: String::new(),
        slack: String::new(),
    };
    let pairs = match store
        .read_yaml(&root.join("settings.yaml"), Canon::Null, false)
        .ok()?
    {
        Canon::Null => return Some(cfg),
        Canon::Map(pairs) => pairs,
        _ => return None,
    };
    for (key, value) in &pairs {
        let Canon::Str(key) = key else {
            return None;
        };
        let text = move || match value {
            Canon::Str(s) => Some(s.as_str()),
            _ => None,
        };
        match key.as_str() {
            "work_start" => cfg.inputs.start_min = hhmm(text()?)?,
            "work_end" => cfg.inputs.end_min = hhmm(text()?)?,
            "work_days" => {
                let Canon::List(items) = value else {
                    return None;
                };
                let mut days = [false; 7];
                for item in items {
                    let Canon::Int(n) = item else {
                        return None;
                    };
                    let n: usize = n.to_string().parse().ok()?;
                    *days.get_mut(n)? = true;
                }
                if !days.contains(&true) {
                    return None;
                }
                cfg.inputs.days = days;
            }
            "ladder" if text()? == "generic-swe" => {}
            "target_level" if text()? == "senior" => {}
            "pm_report_title" => cfg.title = text()?.to_string(),
            "pm_send_via" => {
                cfg.via = match text()? {
                    "slack" => "slack",
                    "email" => "email",
                    _ => return None,
                }
            }
            "pm_email" => cfg.email = text()?.to_string(),
            "pm_slack" | "timezone" if text()?.is_empty() => {}
            // A non-owner run never prints `pm_slack`; the zone is read
            // alike by `calendar.local_tz()` and the native clock.
            "pm_slack" if wide => cfg.slack = text()?.to_string(),
            "timezone" if wide && real::zone_ok(text()?) => {}
            "project_priority" if matches!(value, Canon::List(l) if l.is_empty()) => {}
            k if UNREAD.contains(&k) || k.starts_with("time_baseline_") => {}
            _ => return None,
        }
    }
    Some(cfg)
}

/// `day/<prefix><YYYY-MM-DD><suffix>`: another day's plan, log or shown
/// draft.
fn day_file(rel: &str) -> Option<&str> {
    for (prefix, suffix) in [
        ("day/plan-", ".json"),
        ("day/log-", ".md"),
        ("day/pm-shown-", ".json"),
    ] {
        if let Some(day) = rel
            .strip_prefix(prefix)
            .and_then(|r| r.strip_suffix(suffix))
        {
            if plan::due_days(day, 0).is_some() && day.len() == 10 {
                return Some(day);
            }
        }
    }
    None
}

/// The planner inputs the home holds: yesterday's plan and the ratios.
fn inputs(
    store: &Store,
    root: &Path,
    day: Day,
    home: &Home,
    mut inputs: plan::Inputs,
) -> Option<plan::Inputs> {
    if home.yesterday {
        let path = root.join(format!("day/plan-{}.json", day.add(-1)));
        inputs.carry = plan::load_carry(store, &path)?;
    }
    if home.metrics {
        inputs.ratios = plan::load_ratios(store, root)?;
    }
    Some(inputs)
}

const PROJECTS: &str = "work/projects.yaml";
const GOALS: &str = "goals.yaml";

/// The teacher's providers that study blocks never reach. An interview goal
/// that names a company needs `interview.loop_for`, so it fails here and
/// Python runs the command.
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

impl careerbrew_teacher::seams::Loops for Unserved {
    fn loop_steps(
        &self,
        _: &str,
    ) -> careerbrew_teacher::Result<careerbrew_teacher::seams::InterviewLoop> {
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
    let data = careerbrew_tutor::read_yaml(root, GOALS, Value::Null).ok()?;
    let data = data.as_object()?;
    if data
        .keys()
        .any(|k| !["long_term", "queue", "upcoming", "history"].contains(&k.as_str()))
    {
        return None;
    }
    let text = |v: &Value| v.as_str().is_some_and(|s| !s.contains('\n'));
    for goal in data.get("queue")?.as_array()? {
        let goal = goal.as_object()?;
        if !["id", "kind", "title"]
            .iter()
            .all(|k| goal.get(*k).is_some_and(text))
        {
            return None;
        }
        let ok = goal.iter().all(|(key, value)| match key.as_str() {
            _ if value.is_null() => true,
            "date" => value
                .as_str()
                .is_some_and(|d| d.len() == 10 && plan::due_days(d, 0).is_some()),
            "topics" => value.as_array().is_some_and(|a| a.iter().all(text)),
            "company" => text(value),
            "minutes_per_day" => value.as_i64().is_some_and(|m| (1..=1440).contains(&m)),
            _ => true,
        });
        if !ok {
            return None;
        }
    }
    Some(())
}

/// `goals.study_blocks(day)` for the seven days of the week plan.
fn study_blocks(ctx: &Ctx, day: i64) -> Option<Vec<(i64, Vec<plan::Gate>)>> {
    plain_goals(&ctx.root)?;
    let seams = careerbrew_teacher::seams::Seams {
        runner: Box::new(Unserved),
        loops: Box::new(Unserved),
        planner: Box::new(Unserved),
        plant_utc_day: false,
    };
    let teacher = careerbrew_teacher::Ctx::from_env(&super::rust21::repo()?, seams).ok()?;
    if teacher.root != ctx.root {
        return None;
    }
    let mut out = Vec::new();
    for d in day..day + 7 {
        let date = chrono::NaiveDate::parse_from_str(&plan::iso_day(d), "%Y-%m-%d").ok()?;
        let blocks = careerbrew_teacher::goals::study_blocks(&teacher, Some(date)).ok()?;
        let blocks = blocks
            .iter()
            .map(plan::Gate::study)
            .collect::<Option<Vec<_>>>()?;
        out.push((d, blocks));
    }
    Some(out)
}

/// A kept study block's planned end as local wall-clock microseconds, for the
/// two forms a plan holds; a time with no zone is local time.
fn study_end(root: &Path, end: &str) -> Option<i64> {
    if let Ok(at) = chrono::DateTime::parse_from_str(end, "%Y-%m-%dT%H:%M%:z") {
        let local = at.with_timezone(&careerbrew_tutor::local_zone(root));
        return Some(local.naive_local().and_utc().timestamp_micros());
    }
    chrono::NaiveDateTime::parse_from_str(end, "%Y-%m-%dT%H:%M")
        .ok()
        .map(|at| at.and_utc().timestamp_micros())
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
fn week_gates_read(ctx: &Ctx, day_plan: &DayPlan, planner: &plan::Planner) -> bool {
    !ctx.root.join(PROJECTS).exists()
        || (day_plan.day.0..day_plan.day.0 + 7)
            .all(|d| plan::load_gates(&ctx.root, d, &planner.inputs, day_plan.now).is_some())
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

/// The local calendar files of the home; None refuses a source Python reads
/// and this port cannot: a remote one, or a plugin's Outlook connector.
fn calendar(ctx: &Ctx, store: &Store, day: i64) -> Option<meetings::Calendar> {
    // No lock file means no plugin here.
    let plugins = careerbrew_setup::redaction::installed()?;
    for (_, path) in careerbrew_setup::redaction::plugin_resources(&plugins, "evidence_sources")? {
        if std::fs::read_to_string(path).ok()?.contains("outlook") {
            return None;
        }
    }
    if !ctx.root.join(meetings::FILE).exists() {
        return Some(meetings::Calendar::default());
    }
    let zone = careerbrew_tutor::local_zone(&ctx.root);
    let home = std::env::var_os("HOME")?;
    meetings::load(
        store,
        &ctx.root,
        Path::new(&home),
        zone.name(),
        day..day + 7,
    )
}

/// The planner over the task list (checked by `plain_tasks` when `plain`)
/// and the home's other inputs.
fn planner(
    ctx: &Ctx,
    store: &Store,
    day_plan: &DayPlan,
    home: &Home,
    cfg_inputs: plan::Inputs,
    plain: bool,
) -> Option<plan::Planner> {
    let tasks = if home.tasks {
        if plain {
            plain_tasks(&ctx.root)?;
        }
        plan::load(&ctx.root)?
    } else {
        Vec::new()
    };
    let mut inputs = inputs(store, &ctx.root, day_plan.day, home, cfg_inputs)?;
    let today = careerbrew_teacher::today(&ctx.root);
    inputs.growth = careerbrew_projects::growth::push(&ctx.root, today).ok()?;
    inputs.calendar = calendar(ctx, store, day_plan.day.0)?;
    // Only the plan commands accept this file (`home`).
    if ctx.root.join(PROJECTS).exists() {
        let day = day_plan.day.0;
        for d in day..day + 7 {
            // Only `work focus` reads the later days, and it checks them
            // itself (`week_gates_read`).
            let gates = plan::load_gates(&ctx.root, d, &inputs, day_plan.now);
            let gates = if d == day {
                gates?
            } else {
                gates.unwrap_or_default()
            };
            inputs.gates.insert(d, gates);
        }
        // In file order: Python gives a task to the first project that links it.
        let every = store
            .read_yaml(&ctx.root.join(PROJECTS), Canon::Null, false)
            .ok()?;
        plain_projects(&every)?;
        for (task, project) in careerbrew_projects::projects::task_projects(&ctx.root).ok()? {
            inputs.projects.insert(task, project.as_str()?.to_string());
        }
        // `day next` also reports stale project sources.
        if has_sources(&careerbrew_setup::value::from_canon(&every)) {
            return None;
        }
    }
    if ctx.root.join(GOALS).exists() {
        // After the prep gates, as `build` lists them.
        for (d, blocks) in study_blocks(ctx, day_plan.day.0)? {
            inputs.gates.entry(d).or_default().extend(blocks);
        }
    }
    let at = careerbrew_teacher::now_local(&ctx.root);
    plan::Planner::new(tasks, day_plan.day.0, &at, inputs)
}

/// Checks that the data folder holds no career data other than
/// `work/tasks.yaml` (only when `allow_tasks`) and the files `extra`
/// accepts (the caller checks those itself); returns today's plan file
/// state, or None to refuse.
fn home(
    root: &Path,
    day: Day,
    allow_tasks: bool,
    wide: bool,
    extra: &dyn Fn(&str) -> bool,
) -> Option<Home> {
    if !root.exists() {
        return Some(Home {
            plan: Plan::Missing,
            tasks: false,
            metrics: false,
            yesterday: false,
            questions: Vec::new(),
            study_ends: Vec::new(),
        });
    }
    let mut files = Vec::new();
    let skip_plugins = extra("plugins.lock.json") && root.join("plugins.lock.json").is_file();
    walk(root, root, &mut files, skip_plugins)?;
    let mut kept = false;
    let mut tasks = false;
    let mut metrics = false;
    let mut yesterday = false;
    let mut inbox = false;
    let prior = day.add(-1).to_string();
    for rel in files {
        let size = std::fs::symlink_metadata(root.join(&rel)).ok()?.len();
        // An empty lock file holds no data (`work/feed/.lock`,
        // `.settings.yaml.lock`, `day/.pm-sent-<day>.lock`, ...).
        let empty_lock = size == 0 && rel.ends_with(".lock");
        if rel.starts_with("logs/") || empty_lock || rel == "settings.yaml" {
            continue;
        }
        if rel == "metrics.jsonl" {
            metrics = true;
            continue;
        }
        if UNREAD_FILES.contains(&rel.as_str()) || (wide && real::UNREAD.contains(&rel.as_str())) {
            continue;
        }
        if rel == "day/inbox.json" {
            inbox = true;
            continue;
        }
        if rel == format!("day/log-{day}.md") || rel == format!("day/pm-shown-{day}.json") {
            continue;
        }
        if rel == format!("day/plan-{day}.json") {
            kept = true;
            continue;
        }
        if allow_tasks && rel == "work/tasks.yaml" {
            tasks = true;
            continue;
        }
        if day_file(&rel).is_some() {
            if rel == format!("day/plan-{prior}.json") {
                yesterday = true;
            }
            continue;
        }
        if extra(&rel) {
            continue;
        }
        return None;
    }
    let ctx = careerbrew_vault::transfer::Context::from_env().ok()?;
    let questions = if inbox {
        real::questions(&ctx.store(), root, wide)?
    } else {
        Vec::new()
    };
    if !kept {
        return Some(Home {
            plan: Plan::Missing,
            tasks,
            metrics,
            yesterday,
            questions,
            study_ends: Vec::new(),
        });
    }
    let path = root.join(format!("day/plan-{day}.json"));
    let Canon::Map(pairs) = ctx.store().read_json(&path, Canon::Null, false).ok()? else {
        return None;
    };
    if pairs.is_empty() {
        return None;
    }
    let mut ids = Vec::new();
    let mut reasons = Vec::new();
    let mut study_ends = Vec::new();
    for (key, value) in &pairs {
        if !matches!(key, Canon::Str(k) if k == "schedule") {
            continue;
        }
        let Canon::List(items) = value else {
            return None;
        };
        for item in items {
            let Canon::Map(fields) = item else {
                return None;
            };
            let get = |name: &str| {
                fields
                    .iter()
                    .find(|(k, _)| matches!(k, Canon::Str(k) if k == name))
                    .map(|(_, v)| v)
            };
            let Some(Canon::Str(task)) = get("task") else {
                return None;
            };
            reasons.push(match get("reason")? {
                Canon::Str(reason) => Some(reason.clone()),
                _ => None,
            });
            if (task.starts_with("goal:") && !extra(GOALS))
                || (task.starts_with("gate:") && !extra(PROJECTS))
            {
                return None;
            }
            if task.starts_with("goal:") {
                let Some(Canon::Str(end)) = get("end") else {
                    return None;
                };
                study_ends.push((task.clone(), study_end(root, end)?));
            }
            ids.push(task.clone());
        }
    }
    Some(Home {
        plan: Plan::Kept(ids, reasons),
        tasks,
        metrics,
        yesterday,
        questions,
        study_ends,
    })
}

fn plan_time(root: &Path, wall: i64) -> Option<String> {
    let zone = careerbrew_tutor::local_zone(root);

    use chrono::{Offset, TimeZone};
    let naive = chrono::DateTime::from_timestamp_micros(wall)?.naive_utc();
    let secs = zone
        .from_local_datetime(&naive)
        .single()?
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

/// The served views hide business text and use local workflow defaults.
fn hidden_view(ctx: &Ctx) -> Option<bool> {
    if ctx.terminal() || std::env::var_os("CAREERBREW_EXTRA_KNOWLEDGE").is_some() {
        return Some(false);
    }
    let policy = careerbrew_setup::plugins::effective_policy().ok()?;
    Some(!policy.get("agent_may_read_business")?.as_bool()? && !ctx.team_defaults_present())
}

/// These files are inputs to redaction and policy, not the planner.
fn output_terms_file(rel: &str) -> bool {
    matches!(
        rel,
        "profile.yaml" | "sensitive-terms.txt" | "plugins.lock.json"
    )
}

/// The `calendar.error` rows of `calls` runs of `calendar.events_for`.
pub(super) fn calendar_errors(ctx: &Ctx, errors: usize, calls: usize) {
    // The only note `meetings::load` makes is a missing file.
    for _ in 0..errors * calls {
        emit(
            ctx,
            "calendar.error",
            &[
                ("error", F::S("filenotfounderror")),
                ("source_kind", F::S("ics")),
            ],
        );
    }
}

/// A standalone plan uses the remaining time in today's work hours.
pub(super) fn task_plan(ctx: &Ctx) -> Option<(String, Canon, usize)> {
    if !hidden_view(ctx)? {
        return None;
    }
    let context = careerbrew_vault::transfer::Context::from_env().ok()?;
    let store = context.store();
    let root = &ctx.root;
    if store.encryption_enabled()
        || !matches!(
            careerbrew_projects::read_yaml(root, "settings.yaml", serde_json::Value::Null)
                .ok()?
                .get("run_pages"),
            Some(serde_json::Value::Bool(false))
        )
    {
        return None;
    }
    let cfg = settings(&store, root, true)?;
    let today = DayPlan::new(local_now(root)?);
    let home = home(root, today.day, true, true, &|rel| {
        rel == ".plaintext"
            || rel == PROJECTS
            || rel == GOALS
            || rel == meetings::FILE
            || output_terms_file(rel)
    })?;
    let planner = planner(ctx, &store, &today, &home, cfg.inputs, false)?;
    let day = today.day.0;
    let built = planner.build(day, today.now);
    // The caller redacts line by line. Legacy task IDs can span lines.
    if planner.tasks.iter().any(|task| task.id.contains('\n')) && !ctx.say_terms()?.is_empty() {
        return None;
    }
    let plan = planner.plan_canon(day, &built, &|wall| plan_time(root, wall))?;
    Some((today.day.to_string(), plan, built.len()))
}

/// The clock of a run. Python keeps the offset of a pin, so a pin whose
/// offset is not the local one could name another day: it is Python's.
fn wall_now(ctx: &Ctx) -> Option<i64> {
    let pin = std::env::var("CAREERBREW_NOW").ok();
    let Some(at) = pin.and_then(|s| chrono::DateTime::parse_from_rfc3339(&s).ok()) else {
        return local_now(&ctx.root);
    };
    let local = at
        .with_timezone(&careerbrew_tutor::local_zone(&ctx.root))
        .naive_local();
    (local == at.naive_local()).then(|| local.and_utc().timestamp_micros())
}

fn today_focus(
    ctx: &Ctx,
    store: &Store,
    plain: bool,
) -> Option<(DayPlan, Home, plan::Planner, focus::Build)> {
    if !hidden_view(ctx)? {
        return None;
    }
    let cfg = settings(store, &ctx.root, true)?;
    let wall = wall_now(ctx)?;
    let today = DayPlan::new(wall);
    let home = home(&ctx.root, today.day, true, true, &|rel| {
        rel == ".plaintext"
            || (!plain && (rel == PROJECTS || rel == GOALS || rel == meetings::FILE))
            || output_terms_file(rel)
    })?;
    let planner = planner(ctx, store, &today, &home, cfg.inputs, plain)?;
    let parts = focus_parts(&ctx.root, &planner, &today, &home)?;
    Some((today, home, planner, parts))
}

pub(super) fn task_next(ctx: &Ctx) -> Option<Outcome> {
    let context = careerbrew_vault::transfer::Context::from_env().ok()?;
    let store = context.store();
    let (today, home, planner, parts) = today_focus(ctx, &store, false)?;
    let errors = planner.inputs.calendar.errors.len();
    let window = match planner.moment(today.day.0, today.now) {
        plan::Moment::Meeting => {
            calendar_errors(ctx, errors, 1);
            let line = "next: You are in a meeting. Afterwards, log any decision with `careerbrew work note`.\n";
            return Some(super::rust16::out(line.into(), 0));
        }
        plan::Moment::Prepare(minutes) => {
            calendar_errors(ctx, errors, 1);
            let line = format!(
                "next: Meeting in {minutes} min: skim its agenda and write one question.\n"
            );
            return Some(super::rust16::out(line, 0));
        }
        plan::Moment::Free(window) => window,
    };
    let next = parts.now_task?;
    if matches!(next, plan::NextTask::Fallback(_)) {
        return None;
    }
    let (id, text, reason, kind) = if let plan::NextTask::Gate { index, free } = next {
        let gate = &planner.gates(today.day.0)[index];
        let (text, kind) = if gate.project.is_some() {
            (
                format!("Close this prep gate now ({free} min free)."),
                "gate",
            )
        } else {
            (
                format!("Study now ({window} min free): run `careerbrew teach next` for the step."),
                "study",
            )
        };
        let reason = match &home.plan {
            Plan::Kept(ids, reasons) if gate.project.is_none() => {
                let position = ids.iter().position(|id| *id == gate.id)?;
                reasons.get(position)?.clone()?
            }
            _ => gate.reason.clone(),
        };
        (gate.id.as_str(), text, reason, Some(kind))
    } else {
        let ranked = &planner.ranked[next.task()?];
        let id = planner.tasks[ranked.task].id.as_str();
        let reason = if matches!(next, plan::NextTask::Urgent(_)) {
            planner.reason(ranked)
        } else {
            match &home.plan {
                Plan::Kept(ids, reasons) => {
                    let position = ids.iter().position(|task| task == id)?;
                    reasons.get(position)?.clone()?
                }
                Plan::Missing => {
                    let (record, _) = parts.kept.as_ref()?;
                    let plan = careerbrew_setup::value::from_canon(record);
                    plan["schedule"]
                        .as_array()?
                        .iter()
                        .find(|v| v["task"].as_str() == Some(id))?["reason"]
                        .as_str()?
                        .to_owned()
                }
            }
        };
        let text = format!("Work on {id} now ({window} min free).");
        (id, text, reason, None)
    };
    // The caller redacts line by line. Python passes each message as a whole.
    if (id.contains('\n') || reason.contains('\n')) && !ctx.say_terms()?.is_empty() {
        return None;
    }
    let mut line = format!("next: {text}\n");
    if !reason.is_empty() {
        line.push_str(&format!("why: {reason}\n"));
    }
    let mut row = vec![
        (
            Canon::Str("at".into()),
            Canon::Str(plan_time(&ctx.root, today.now)?),
        ),
        (Canon::Str("task".into()), Canon::Str(id.to_string())),
    ];
    if let Some(kind) = kind {
        row.push((Canon::Str("kind".into()), Canon::Str(kind.into())));
    }
    let row = Canon::Map(row);
    let failure = || {
        Some(super::rust16::out(
            "error: could not save the suggestion (breaks US-24)\n".into(),
            1,
        ))
    };
    calendar_errors(ctx, errors, 1);
    if let Some((record, count)) = &parts.kept {
        let path = ctx.root.join(format!("day/plan-{}.json", today.day));
        if store.write_json_if_changed(&path, record).is_err() {
            return failure();
        }
        calendar_errors(ctx, errors, 1);
        plan_event(ctx, planner.inputs.calendar.day(today.day.0).len(), *count);
    }
    // `log_suggestion` keeps task and gate suggestions only.
    if kind != Some("study")
        && store
            .append_jsonl(&ctx.root.join("day/suggestions.jsonl"), &[row])
            .is_err()
    {
        return failure();
    }
    Some(super::rust16::out(line, 0))
}

pub(super) fn log_today(ctx: &Ctx, show: bool) -> Option<(String, bool)> {
    let wall = wall_now(ctx)?;
    let today = DayPlan::new(wall).day;
    let Some((saved, ())) = daylog::save_today(ctx, wall, show, |_| Some(()))? else {
        return Some((String::new(), false));
    };
    let built = &saved.day;
    let count = |key: &str| built[key].as_array().map_or(0, Vec::len);
    let line = format!(
        "log for {today}: {} done, {} planned for {}, {} blocker(s), {} question(s)\n",
        daylog::done_count(built),
        count("planned"),
        built["tomorrow"].as_str()?,
        count("blockers"),
        count("questions")
    );
    Some((line, true))
}

/// `focus::build(now)` over today's kept plan, with no writes.
fn focus_parts(
    root: &Path,
    planner: &plan::Planner,
    day_plan: &DayPlan,
    home: &Home,
) -> Option<focus::Build> {
    let saved = match &home.plan {
        Plan::Kept(ids, _) => Some(focus::Saved {
            ids,
            study_ends: &home.study_ends,
        }),
        Plan::Missing => None,
    };
    focus::build(
        planner,
        day_plan.now,
        saved,
        &|wall| plan_time(root, wall),
        &careerbrew_teacher::now_local(root),
    )
}

/// The writes and `day.plan` rows of `focus.build(now)`: `next_step` keeps
/// today's plan when it builds one, and each build emits one row.
fn focus_writes(
    ctx: &Ctx,
    store: &Store,
    day_plan: &DayPlan,
    calendar: &meetings::Calendar,
    parts: &focus::Build,
) -> Option<()> {
    let (errors, meetings) = (calendar.errors.len(), calendar.day(day_plan.day.0).len());
    // `next_step` reads the day, and again when it builds a plan.
    // The write comes first: a failed one must leave no row.
    if let Some((canon, _)) = &parts.kept {
        let path = ctx.root.join(format!("day/plan-{}.json", day_plan.day));
        store.write_json_if_changed(&path, canon).ok()?;
    }
    calendar_errors(ctx, errors, 1);
    if let Some((_, n)) = &parts.kept {
        calendar_errors(ctx, errors, 1);
        plan_event(ctx, meetings, *n);
    }
    calendar_errors(ctx, errors, 1);
    plan_event(ctx, meetings, parts.today_n);
    Some(())
}

/// `work focus` for a non-owner (stdout is not a terminal): `focus.build`
/// over the native planner, then each horizon's top ref, never its title.
/// Everything is computed before the first write, so a refusal leaves
/// nothing behind.
fn focus_tasks(
    ctx: &Ctx,
    store: &Store,
    day_plan: &DayPlan,
    home: &Home,
    planner: &plan::Planner,
    terms: &[String],
) -> Option<Outcome> {
    let parts = focus_parts(&ctx.root, planner, day_plan, home)?;

    let id = |ri: usize| planner.tasks[planner.ranked[ri].task].id.clone();
    let say = |text: &str| super::say_text(text, terms);
    let mut out = say(&format!(
        "Right now: {}",
        parts.now_task.map_or_else(
            || "see the web app".to_string(),
            |next| match next {
                plan::NextTask::Gate { index, .. } => {
                    planner.gates(day_plan.day.0)[index].id.clone()
                }
                plan::NextTask::Planned(ri)
                | plan::NextTask::Urgent(ri)
                | plan::NextTask::Fallback(ri) => id(ri),
            }
        )
    ));
    out.push_str(&say(WHY));
    let mut horizons = 1;
    let mut line = |label: &str, first: Option<String>, empty: &str| match first {
        Some(first) => {
            horizons += 1;
            out.push_str(&say(&format!("{label}: {first}")));
            out.push_str(&say(WHY));
        }
        None => out.push_str(&say(&format!("{label}: nothing yet. {empty}"))),
    };
    line(
        "Today",
        parts.today_first.clone(),
        "Add a task with hours (Week view) and today gets a time-blocked plan.",
    );
    line(
        "This week",
        parts.week_first.as_ref().map(|(id, _)| id.clone()),
        "Nothing beyond today fits this week: add tasks with due dates.",
    );
    line(
        "This month",
        parts.month_first.map(id),
        "No task is due within 31 days or bigger than a day.",
    );
    // Python prints another line for a horizon with nothing left: refuse.
    let quarter = parts.quarter_first.as_ref().map(|(id, _)| id.clone())?;
    line("This quarter", Some(quarter), "");
    line("This year", Some(parts.year_first.clone()?), "");
    line("This company", Some(parts.company_first.clone()?), "");

    // No workday at all refuses, before a write.
    let reads = week_reads(planner, day_plan)?;
    focus_writes(ctx, store, day_plan, &planner.inputs.calendar, &parts)?;
    calendar_errors(ctx, planner.inputs.calendar.errors.len(), reads);
    emit(
        ctx,
        "work.focus",
        &[("horizons", F::I(horizons)), ("status", F::S("ok"))],
    );
    Some(done(out, 0, true))
}

/// The calendar days `focus.build` reads after `focus_writes`: the week plan
/// reads seven, and `tomorrow` plans again only when the next workday is a
/// week away. None with no workday at all.
fn week_reads(planner: &plan::Planner, day_plan: &DayPlan) -> Option<usize> {
    let ahead = (1..8).find(|n| planner.inputs.workday(day_plan.day.0 + n))?;
    let again = if ahead < 7 { 0 } else { ahead + 1 };
    Some(7 + usize::try_from(again).ok()?)
}

/// Every regular file under `dir`, relative to `root`; None on a symlink
/// or an unreadable folder.
fn walk(root: &Path, dir: &Path, out: &mut Vec<String>, skip_plugins: bool) -> Option<()> {
    for entry in std::fs::read_dir(dir).ok()? {
        let path = entry.ok()?.path();
        let meta = std::fs::symlink_metadata(&path).ok()?;
        if meta.is_dir() {
            if !skip_plugins || path != root.join("plugins") {
                walk(root, &path, out, skip_plugins)?;
            }
        } else if meta.is_file() {
            out.push(path.strip_prefix(root).ok()?.to_str()?.to_string());
        } else {
            return None;
        }
    }
    Some(())
}

/// The clock of one run.
struct DayPlan {
    /// Local wall-clock microseconds since the epoch.
    now: i64,
    day: Day,
}

impl DayPlan {
    fn new(now: i64) -> Self {
        DayPlan {
            now,
            day: Day(now.div_euclid(DAY_US)),
        }
    }
}

pub(super) fn plan_event(ctx: &Ctx, meetings: usize, tasks: usize) {
    emit(
        ctx,
        "day.plan",
        &[
            (
                "meetings",
                F::I(i64::try_from(meetings).unwrap_or(i64::MAX)),
            ),
            ("status", F::S("ok")),
            ("tasks", F::I(i64::try_from(tasks).unwrap_or(i64::MAX))),
        ],
    );
}

/// The `work.ladder_grade` row of one grade of the draft.
fn grade_event(ctx: &Ctx, tagged: &[Vec<usize>]) {
    let count = |want: &str| {
        let n = (0..COMPETENCIES.len())
            .filter(|&i| coverage(shown(tagged, i)) == want)
            .count();
        i64::try_from(n).unwrap_or(i64::MAX)
    };
    emit(
        ctx,
        "work.ladder_grade",
        &[
            (
                "lines",
                F::I(i64::try_from(tagged.len()).unwrap_or(i64::MAX)),
            ),
            ("none", F::I(count("none"))),
            ("status", F::S("ok")),
            ("strong", F::I(count("strong"))),
        ],
    );
}

/// The lines of `tagged` that show competency `i`.
fn shown(tagged: &[Vec<usize>], i: usize) -> usize {
    tagged.iter().filter(|dims| dims.contains(&i)).count()
}

/// `ladder_grade.grade`'s coverage word for `n` lines (`STRONG` is 2).
fn coverage(n: usize) -> &'static str {
    match n {
        0 => "none",
        1 => "some",
        _ => "strong",
    }
}

/// `daylog.build` and `render`, and the draft `pm_report` shows.
struct DayLog {
    text: String,
    draft: String,
    /// What `runs.start` reads from the log dict: the next workday, the
    /// planned count, the due-soon count, and each overdue task's id, due
    /// day and title (`details.blockers`).
    tomorrow: String,
    planned: usize,
    risks: usize,
    overdue: Vec<(String, String, String)>,
    /// The previous workday (`pm_promises.previous_workday`).
    prior: Day,
}

/// `daylog.build`'s plan label suffix: " (added by <source>: <why>)" for a
/// task someone else added with a reason.
fn added_by(t: &plan::Task) -> String {
    let who = t.source.as_deref().unwrap_or("user");
    if who != "user" && !t.why.is_empty() {
        format!(" (added by {who}: {})", t.why)
    } else {
        String::new()
    }
}

/// The last words `_plain` drops from a title (`_TAIL`).
const TAIL: &[&str] = &[
    "for", "in", "on", "of", "to", "from", "re", "via", "and", "with", "closes", "fixes",
];

/// The marks a plain title may hold besides ASCII letters and spaces.
const PLAIN_MARKS: &[char] = &['-', '\'', ',', '&', '/', '(', ')'];

/// `daylog.build(day)` then `render` and `_pm_build` for a home whose only
/// career data is its task list: nothing is done today; the plan for the
/// next workday is the last day of `plan_week`, and the days before it
/// are what today still holds.
fn day_log(
    planner: &plan::Planner,
    day_plan: &DayPlan,
    parts: &focus::Build,
    questions: &[String],
) -> DayLog {
    let day = day_plan.day;
    let workday = |d: &Day| planner.inputs.workday(d.0);
    let tomorrow = (1..=7)
        .map(|n| day.add(n))
        .find(workday)
        .unwrap_or(day.add(1));
    let prior = (1..=7)
        .map(|n| day.add(-n))
        .find(workday)
        .unwrap_or(day.add(-1));
    let week = planner.week(day.0, day_plan.now, tomorrow.0 - day.0 + 1);
    let days = &week[..];
    let held: Vec<usize> = days[..days.len() - 1].iter().flatten().copied().collect();
    let planned: &[usize] = &days[days.len() - 1];
    let task = |ri: usize| &planner.tasks[planner.ranked[ri].task];
    let (today, next_day) = (day.to_string(), tomorrow.to_string());
    let open: Vec<&plan::Task> = planner.tasks.iter().filter(|t| t.open).collect();
    let overdue: Vec<&plan::Task> = open
        .iter()
        .copied()
        .filter(|t| t.due.as_deref().is_some_and(|d| d < today.as_str()))
        .collect();
    let risks: Vec<&plan::Task> = open
        .iter()
        .copied()
        .filter(|t| {
            t.due
                .as_deref()
                .is_some_and(|d| today.as_str() <= d && d <= next_day.as_str())
        })
        .collect();

    let mut text = format!(
        "# Work log {day}\n\n## Done today\n\n- Nothing recorded yet. Add what tools miss: `careerbrew work note \"...\"`.\n\n## Plan for {tomorrow}\n\n"
    );
    if planned.is_empty() {
        if held.is_empty() {
            text.push_str("- No task fits yet: add one with `careerbrew work task`.\n");
        } else {
            text.push_str(&format!(
                "- Nothing left for {tomorrow}: today's plan holds every open task.\n"
            ));
        }
    }
    for &ri in planned {
        let t = task(ri);
        text.push_str(&format!("- {} {}{}\n", t.id, t.title, added_by(t)));
    }
    text.push('\n');
    if !overdue.is_empty() {
        text.push_str("## Blockers\n\n");
        for t in &overdue {
            let due = t.due.as_deref().unwrap_or_default();
            text.push_str(&format!("- {} {} is overdue (due {due})\n", t.id, t.title));
        }
        text.push('\n');
    }
    if !risks.is_empty() {
        text.push_str("## Risks\n\n");
        for t in &risks {
            let due = t.due.as_deref().unwrap_or_default();
            text.push_str(&format!("- {} {} is due {due}\n", t.id, t.title));
        }
        text.push('\n');
    }
    if !questions.is_empty() {
        text.push_str("## Open questions for me\n\n");
        for q in questions {
            text.push_str(&format!("- {q}\n"));
        }
        text.push('\n');
    }
    let advice = parts.advice();
    if !advice.is_empty() {
        text.push_str("## Focus\n\n");
        for line in advice {
            text.push_str(&format!("- {line}\n"));
        }
    }

    // `_pm_build`: every row has no project, repo or ticket, so all go on
    // the `Other` line: work later today and on the next workday, then
    // overdue work.
    let late_ids: Vec<&str> = overdue.iter().map(|t| t.id.as_str()).collect();
    let mut next: Vec<String> = held
        .iter()
        .chain(planned)
        .map(|&ri| task(ri))
        .filter(|t| !late_ids.contains(&t.id.as_str()))
        .map(|t| plain(&t.title))
        .filter(|p| !p.is_empty())
        .collect();
    next.sort_by_key(|t| starts_review(t));
    let late: Vec<String> = overdue
        .iter()
        .map(|t| {
            format!(
                "{} (due {})",
                plain(&t.title),
                t.due.as_deref().unwrap_or_default()
            )
        })
        .collect();
    let mut bits = Vec::new();
    if !next.is_empty() {
        bits.push(format!("next: {}", few(&next)));
    }
    if !late.is_empty() {
        bits.push(format!("overdue: {}", few(&late)));
    }
    let draft = if bits.is_empty() {
        EMPTY_DRAFT.to_string()
    } else {
        format!("Other: {}.", bits.join("; "))
    };
    DayLog {
        text,
        draft,
        tomorrow: next_day,
        planned: planned.len(),
        risks: risks.len(),
        overdue: overdue
            .iter()
            .map(|t| {
                (
                    t.id.clone(),
                    t.due.clone().unwrap_or_default(),
                    t.title.clone(),
                )
            })
            .collect(),
        prior,
    }
}

/// `re.match(r"review\b", t, re.I)`.
fn starts_review(t: &str) -> bool {
    let lower = t.to_ascii_lowercase();
    lower.starts_with("review")
        && !lower[6..]
            .chars()
            .next()
            .is_some_and(|c| c.is_alphanumeric() || c == '_')
}

/// `_few`: "a and b", or "a, b, and 3 more".
fn few(items: &[String]) -> String {
    if items.len() <= 2 {
        items.join(" and ")
    } else {
        format!("{}, {}, and {} more", items[0], items[1], items.len() - 2)
    }
}

/// `_plain(title)` for a title `plain_tasks` passed: no commit prefix,
/// task id, ticket key or PR number can be in it, so only the spacing, the
/// trailing marks and words, the length and the first letter change.
fn plain(title: &str) -> String {
    let marks = |c: char| " :-,;.".contains(c);
    let mut t = title
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .trim_matches(marks)
        .to_string();
    while let Some(pos) = t.rfind(' ') {
        if !TAIL.contains(&t[pos + 1..].to_ascii_lowercase().as_str()) {
            break;
        }
        t = t[..pos].trim_matches(marks).to_string();
    }
    if t.chars().count() > 70 {
        let head: String = t.chars().take(70).collect();
        let cut = head.rsplit_once(' ').map_or(head.as_str(), |(a, _)| a);
        t = format!("{}…", cut.trim_end_matches(marks));
    }
    let mut chars = t.chars();
    match (chars.next(), chars.next()) {
        (Some(a), b) if a.is_ascii_uppercase() && !b.is_some_and(|b| b.is_ascii_uppercase()) => {
            format!("{}{}", a.to_ascii_lowercase(), &t[1..])
        }
        _ => t,
    }
}

/// Refuses (None) a task list this port could draft differently: a task
/// with a field the planner does not read (links, a source, an impact
/// record), or an open task whose title is not plain words.
fn plain_tasks(root: &Path) -> Option<()> {
    const KEYS: &[&str] = &[
        "id",
        "title",
        "status",
        "impact",
        "urgency",
        "estimate_h",
        "due",
        "competencies",
        "source",
        "why",
        "added_at",
        "done_at",
        "actual_h",
        "links",
    ];
    for t in careerbrew_projects::priorities::load(root).ok()? {
        let obj = t.as_object()?;
        if obj.keys().any(|k| !KEYS.contains(&k.as_str())) {
            return None;
        }
        // A link can name a repo the PM line is labeled with.
        match obj.get("links") {
            None | Some(serde_json::Value::Null) => {}
            Some(serde_json::Value::Array(items)) if items.is_empty() => {}
            Some(_) => return None,
        }
        let open = obj.get("status").is_none_or(|s| s.as_str() == Some("open"));
        if open && !plain_title(obj.get("title")?.as_str()?) {
            return None;
        }
    }
    Some(())
}

/// ASCII letters, spaces and `PLAIN_MARKS` only (no digit, so no ticket
/// key, PR number, task id, estimate or claim), and no word a content
/// check reads.
fn plain_title(title: &str) -> bool {
    if !title
        .chars()
        .all(|c| c.is_ascii_alphabetic() || c == ' ' || PLAIN_MARKS.contains(&c))
    {
        return false;
    }
    let lower = title.to_ascii_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_ascii_alphabetic())
        .filter(|w| !w.is_empty())
        .collect();
    let has = |seq: &[&str]| words.windows(seq.len()).any(|w| w == seq);
    !(words
        .iter()
        .any(|w| *w == "eta" || *w == "take" || w.starts_with("estimat"))
        || has(&["no", "action"])
        || has(&["nothing", "to", "do"]))
}

/// The competency indexes each non-blank draft line shows, by the ladder's
/// own signals (`ladder_grade.grade`).
fn grade_lines(draft: &str) -> Option<Vec<Vec<usize>>> {
    let mut out = Vec::new();
    for line in draft.lines().filter(|l| !l.trim().is_empty()) {
        let mut dims = Vec::new();
        for id in careerbrew_career::ladder_grade::dims_of(line, Some("generic-swe")).ok()? {
            let id = id.as_str()?;
            dims.push(COMPETENCIES.iter().position(|(c, _)| *c == id)?);
        }
        out.push(dims);
    }
    Some(out)
}

/// `daylog.save()` then `daylog.pm_report()`: the writes and event rows,
/// in Python's order.
fn save_log(
    ctx: &Ctx,
    store: &Store,
    day_plan: &DayPlan,
    parts: &focus::Build,
    log: &DayLog,
    tagged: &[Vec<usize>],
) -> Option<()> {
    let day = day_plan.day;
    // `feed.personal_ids` reads the feed under its lock.
    touch(&ctx.root.join("work/feed/.lock"))?;
    save_core(ctx, store, day_plan, parts, log)?;
    // `pm_promises.report_lines` reads the previous workday's sent text under its lock.
    let prior = log.prior;
    touch(&ctx.root.join(format!("day/.pm-sent-{prior}.lock")))?;
    let s = |t: &str| Canon::Str(t.to_string());
    store
        .write_json_if_changed(
            &ctx.root.join(format!("day/pm-shown-{day}.json")),
            &Canon::Map(vec![(s("raw"), s(&log.draft)), (s("shown"), s(&log.draft))]),
        )
        .ok()?;
    // `pm_report` grades the draft against the ladder once.
    grade_event(ctx, tagged);
    Some(())
}

/// `daylog.save()` alone: the focus build's plan write and `day.plan`
/// rows, the log file, and the `day.log` row.
fn save_core(
    ctx: &Ctx,
    store: &Store,
    day_plan: &DayPlan,
    parts: &focus::Build,
    log: &DayLog,
) -> Option<()> {
    // The day log's homes hold no calendar file (`home`).
    focus_writes(ctx, store, day_plan, &meetings::Calendar::default(), parts)?;
    store
        .write_text_if_changed(
            &ctx.root.join(format!("day/log-{}.md", day_plan.day)),
            &log.text,
        )
        .ok()?;
    emit(
        ctx,
        "day.log",
        &[("items", F::I(0)), ("status", F::S("ok"))],
    );
    Some(())
}

/// `daylog.save()` for another handler (the bare `careerbrew` start),
/// computed before any write. `prepare_save` refuses (None) on the homes
/// `day send` refuses, except the files `extra` accepts (the caller checks
/// those), and `write` does the writes.
pub(crate) struct SavedLog {
    day_plan: DayPlan,
    parts: focus::Build,
    log: DayLog,
}

impl SavedLog {
    /// The next workday, as `YYYY-MM-DD`.
    pub(crate) fn tomorrow(&self) -> &str {
        &self.log.tomorrow
    }

    pub(crate) fn planned(&self) -> usize {
        self.log.planned
    }

    pub(crate) fn risks(&self) -> usize {
        self.log.risks
    }

    /// Each overdue task's id, due day and title, in log order.
    pub(crate) fn overdue(&self) -> &[(String, String, String)] {
        &self.log.overdue
    }

    pub(crate) fn write(&self, ctx: &Ctx) -> Option<()> {
        let store_ctx = careerbrew_vault::transfer::Context::from_env().ok()?;
        save_core(
            ctx,
            &store_ctx.store(),
            &self.day_plan,
            &self.parts,
            &self.log,
        )
    }
}

/// See `SavedLog`.
pub(crate) fn prepare_save(ctx: &Ctx, extra: &dyn Fn(&str) -> bool) -> Option<SavedLog> {
    if ctx.terminal() || std::env::var_os("CAREERBREW_EXTRA_KNOWLEDGE").is_some() {
        return None;
    }
    let store_ctx = careerbrew_vault::transfer::Context::from_env().ok()?;
    let store = store_ctx.store();
    if ctx.team_defaults_present() {
        return None;
    }
    let cfg = settings(&store, &ctx.root, false)?;
    let day_plan = DayPlan::new(local_now(&ctx.root)?);
    let home = home(&ctx.root, day_plan.day, true, false, extra)?;
    let planner = planner(ctx, &store, &day_plan, &home, cfg.inputs, true)?;
    let parts = focus_parts(&ctx.root, &planner, &day_plan, &home)?;
    let log = day_log(&planner, &day_plan, &parts, &home.questions);
    Some(SavedLog {
        day_plan,
        parts,
        log,
    })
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

/// `day pm-grade --json` for a non-owner: line text and hints left out.
fn grade_json(tagged: &[Vec<usize>], recorded: usize) -> String {
    let mut out = String::from(
        "{\n  \"ladder\": \"generic-swe\",\n  \"level\": \"senior\",\n  \"lines\": [\n",
    );
    for (n, dims) in tagged.iter().enumerate() {
        out.push_str("    {\n      \"dims\": ");
        if dims.is_empty() {
            out.push_str("[]");
        } else {
            out.push_str("[\n");
            for (k, &i) in dims.iter().enumerate() {
                let comma = if k + 1 < dims.len() { "," } else { "" };
                out.push_str(&format!("        \"{}\"{comma}\n", COMPETENCIES[i].0));
            }
            out.push_str("      ]");
        }
        let comma = if n + 1 < tagged.len() { "," } else { "" };
        out.push_str(&format!("\n    }}{comma}\n"));
    }
    out.push_str("  ],\n  \"coverage\": [\n");
    let n = COMPETENCIES.len();
    for (i, (id, title)) in COMPETENCIES.iter().enumerate() {
        let lines = shown(tagged, i);
        out.push_str(&format!(
            "    {{\n      \"id\": \"{id}\",\n      \"name\": \"{title}\",\n      \"coverage\": \"{}\",\n      \"line_count\": {lines}\n    }}{}\n",
            coverage(lines),
            if i + 1 < n { "," } else { "" }
        ));
    }
    let hints: Vec<&str> = (0..n)
        .filter(|&i| coverage(shown(tagged, i)) != "strong")
        .map(|i| COMPETENCIES[i].0)
        .collect();
    if hints.is_empty() {
        out.push_str("  ],\n  \"suggestions\": [],\n");
    } else {
        out.push_str("  ],\n  \"suggestions\": [\n");
        for (k, id) in hints.iter().enumerate() {
            let comma = if k + 1 < hints.len() { "," } else { "" };
            out.push_str(&format!("    {{\n      \"id\": \"{id}\"\n    }}{comma}\n"));
        }
        out.push_str("  ],\n");
    }
    out.push_str(&format!("  \"recorded\": {recorded}\n}}\n"));
    out
}

/// `urllib.parse.quote(text)`: letters, digits, `_.-~` and `/` stay; every
/// other UTF-8 byte is `%XX`.
fn quote(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"_.-~/".contains(&b) {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub(super) enum F<'a> {
    S(&'a str),
    I(i64),
    Float(f64),
}

/// Appends one row as `events.emit` writes it: `ts`, `v`, `event` and the
/// fields, keys sorted, Python's `json.dumps` spelling.
pub(super) fn emit(ctx: &Ctx, event: &str, fields: &[(&str, F)]) {
    if !ctx.env.caps.events_on {
        return;
    }
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let quote = |text: &str| {
        let mut out = String::new();
        crate::render::py_string(text, &mut out);
        out
    };
    let mut rows: Vec<(&str, String)> = vec![
        ("event", quote(event)),
        ("ts", quote(&events::stamp(secs))),
        ("v", quote(events::version())),
    ];
    for (key, value) in fields {
        rows.push((
            key,
            match value {
                F::S(text) => quote(text),
                F::I(n) => n.to_string(),
                F::Float(n) => careerbrew_career::py::float_repr(*n),
            },
        ));
    }
    rows.sort_by(|a, b| a.0.cmp(b.0));
    let mut line = String::from("{");
    for (i, (key, value)) in rows.iter().enumerate() {
        if i > 0 {
            line.push_str(", ");
        }
        line.push_str(&quote(key));
        line.push_str(": ");
        line.push_str(value);
    }
    line.push_str("}\n");
    let logs = ctx.root.join("logs");
    if std::fs::create_dir_all(&logs).is_err() {
        return;
    }
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(logs.join("events.jsonl"))
    {
        let _ = file.write_all(line.as_bytes());
    }
}
