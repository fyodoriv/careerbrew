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
//! (the latest workday plan carries its tasks over), empty lock files, and the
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
//! - the owner view needs UTF-8 output; the PM grade on a pipe keeps
//!   the restricted view for plugin grants;
//! - `CAREERBREW_EXTRA_KNOWLEDGE` is set to a value other than `0` or `1`;
//! - `CAREERBREW_NOW` is a form this port does not read, or names a
//!   different day from the one in the local work zone;
//! - `day send --yes`, when the web route's send decision
//!   (`careerbrew_web::pm_send`) would hand over or refuse, or the update is
//!   already marked as sent;
//! - on the owner's view, `day send` with an unlinked reference, or a preview
//!   with a content check.
//!
//! Since rust-29g (#452, `rust29g_real.rs`) these three commands also
//! serve the inbox's dismissed items and signal resets (the questions'
//! weights), the `timezone` and `pm_slack` settings, `telemetry.json`,
//! `day/loops.json` and `work/feed/feed-cycle.json`, `day pm-grade
//! --record` (the tagged lines become evidence) and `day send --text`
//! (the content checks and the unlinked-reference refusal of
//! `careerbrew_day::pm_checks`, for text `pm_checks::plain_text` accepts).
//! The bare start (`prepare_save`) keeps the narrower home.
use super::rust15::DayReader;
use super::Ctx;
use crate::args::Parsed;
use crate::events;
use crate::Outcome;
use careerbrew_day::focus;
use careerbrew_day::loader::{
    field, plan_time, settings, study_end, week_gates_read, Day, DayPlan, Files, Plan, GOALS,
    PROJECTS,
};
use careerbrew_day::meetings;
use careerbrew_day::planner as plan;
use careerbrew_vault::canon::Canon;
use careerbrew_vault::store::Store;
use serde_json::{json, Value};
use std::io::Write;
use std::path::Path;

#[path = "rust28c_shown.rs"]
mod shown;

#[path = "rust28c_daylog.rs"]
pub(super) mod daylog;
#[path = "rust28c_daylog_web.rs"]
mod daylog_web;
#[path = "rust28c_inputs.rs"]
mod inputs;
pub(super) use inputs::{goals_queue_reads, start_damage, stray_mark, DayCommand};

#[path = "rust28c_inbox_web.rs"]
mod inbox_web;
pub use daylog_web::web_daylog;
pub use inbox_web::web_inbox;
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

const NOT_YET: &str =
    "not sent: add --yes to post it to Slack (agents: only after the user says yes)";

const WHY: &str = "  why: run in your terminal or open the Dashboard view";

/// Read work hours, days and project priorities from the selected team.
/// The loader checks any other defaults against the command it serves.
fn planner_settings(
    ctx: &Ctx,
    store: &Store,
    grading: bool,
) -> Option<careerbrew_day::loader::Cfg> {
    let layers = if ctx.plugins_present() {
        if !grading {
            return careerbrew_day::loader::day_planning_settings(
                store,
                &ctx.root,
                Some(ctx.team_layers()?),
            );
        }
        Some(ctx.team_layers()?)
    } else {
        None
    };
    careerbrew_day::loader::settings_with_schedule(store, &ctx.root, true, layers, grading)
}

fn planner_hidden(ctx: &Ctx) -> Option<bool> {
    if plugin_folder_missing(ctx) {
        return Some(false);
    }
    planner_policy(ctx)
}

// The CLI reads the same company files with the default explicit or unset.
fn unsupported_knowledge_setting() -> bool {
    std::env::var_os("CAREERBREW_EXTRA_KNOWLEDGE").is_some_and(|v| v != "0" && v != "1")
}

fn planner_policy(ctx: &Ctx) -> Option<bool> {
    if ctx.terminal() || unsupported_knowledge_setting() {
        return Some(false);
    }
    let policy = careerbrew_setup::plugins::effective_policy().ok()?;
    Some(!policy.get("agent_may_read_business")?.as_bool()?)
}

/// False after a write or a calendar fetch: Python would repeat it.
pub fn may_forward() -> bool {
    !careerbrew_vault::write_mark::started() && !careerbrew_day::meetings::link_was_read()
}

/// Probe the write locks without creating a file or taking another writer's lock.
fn lock_ready(path: &Path) -> bool {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() => std::fs::OpenOptions::new().append(true).open(path).is_ok(),
        Err(error) => error.kind() == std::io::ErrorKind::NotFound,
        _ => false,
    }
}

/// Runs one of `COMMANDS`; None refuses (exit 64) and Python runs it.
pub fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    run_checked(name, args, ctx).or_else(|| {
        careerbrew_vault::write_mark::started().then(|| {
            super::rust16::fail(
                "could not finish the command after reading its saved inputs",
                "US-59",
            )
        })
    })
}

fn run_checked(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    if matches!(name, "day.pm-grade" | "day.send") && plugin_folder_missing(ctx) {
        return None;
    }
    // A terminal or an explicit plugin grant can see titles and grade hints.
    let focus_or_grade = matches!(name, "work.focus" | "day.pm-grade");
    let sender = name == "day.send";
    let owner = focus_or_grade && ctx.business_visibility()?;
    let grading = name == "day.pm-grade";
    let send_owner = sender && ctx.business_visibility()?;
    if sender && args.flag("sources") {
        return send_sources(args, ctx, send_owner);
    }
    let hidden = !owner && !send_owner && planner_hidden(ctx)?;
    let served = hidden
        || ((owner || send_owner)
            && !unsupported_knowledge_setting()
            && super::unowned::utf8_stdout());
    if !served {
        return None;
    }
    let yes = name == "day.send" && args.flag("yes");
    let terms = ctx.say_terms()?;
    if sender {
        own_ladder(ctx)?;
    }
    let started = std::time::Instant::now();
    let store_ctx = careerbrew_vault::transfer::Context::from_env().ok()?;
    let store = store_ctx.store();
    let wall = if sender || grading {
        report_wall(&ctx.root)?
    } else {
        local_now(&ctx.root)?
    };
    let mut day_plan = DayPlan::new(wall);
    day_plan.python_due = true;
    let today = day_plan.day.to_string();
    let after_hours = name == "work.focus" && after_work_hours(ctx) == Some(true);
    let saved_focus = name == "work.focus"
        && !after_hours
        && ctx.root.join(format!("day/plan-{today}.json")).exists();
    if saved_focus {
        day_plan.calendar_snapshot = careerbrew_day::loader::calendar(&ctx.root, &store, &day_plan);
    }
    let (page, story) = match name {
        "work.focus" if after_hours => (inputs::Page::FocusAfterHours, "US-88"),
        "work.focus" => (inputs::Page::Focus, "US-88"),
        "day.send" => (inputs::Page::Send, "US-59"),
        _ => (inputs::Page::Grade, "US-88"),
    };
    if (grading || sender) && !super::rust15::agent_events_ok(&ctx.root) {
        args.accept(&["again", "via", "record", "json"]);
        return Some(super::rust15::unread_record("work/agents/events.jsonl"));
    }
    if grading {
        let shown = careerbrew_day::pm_learn::shown_relative(&today);
        if ctx.root.join(&shown).is_dir() {
            args.accept(&["record", "json"]);
            return Some(super::rust15::unread_record(&shown));
        }
    }
    if let Some(message) = inputs::damage(&store, &ctx.root, &today, Some(page)) {
        args.accept(&["again", "via", "record", "json"]);
        return Some(damaged_stop(message));
    }
    match inputs::stops_on(&store, &ctx.root, &today, page) {
        Some(inputs::Unread::Stop(rel, code)) => {
            args.accept(&["again"]); // Nothing is sent.
            let line = format!("error: {} (breaks {story})\n", unread_input(&rel));
            return super::said(super::rust16::out(line, code), &terms, super::Said::One);
        }
        Some(inputs::Unread::Python) => return None,
        None => {}
    }
    let mut cfg = if focus_or_grade {
        careerbrew_day::loader::day_planning_settings(&store, &ctx.root, Some(ctx.team_layers()?))?
    } else {
        planner_settings(ctx, &store, true)?
    };
    if name == "work.focus" && !cfg.inputs.days.contains(&true) {
        let line = "No workdays are set. Add at least one day to work_days in Settings, then run careerbrew work focus again.\n";
        return super::said(super::rust16::out(line.into(), 1), &terms, super::Said::One);
    }
    if sender {
        // Python rates the gaps for the saved ladder and level.
        cfg.inputs.promotion = Some((cfg.ladder.clone(), cfg.level.clone()));
    }

    let via = match args.text("via") {
        None => cfg.via,
        Some("slack") => "slack",
        Some("email") => "email",
        Some(_) => return None,
    };
    day_plan.remote_calendars = name == "work.focus";
    day_plan.refresh_outlook = day_plan.remote_calendars;
    let day = day_plan.day;
    let mut receipt_day = None;
    if grading || sender {
        // Looking up a sent day can log an invalid receipt. Refuse links first.
        let previous = match cfg.inputs.previous_workdays(day.0).next() {
            Some(date) => Day(date),
            None if grading => day.plus(-1),
            None => return None,
        }
        .to_string();
        let reader = if grading {
            DayReader::Grade
        } else {
            DayReader::Send
        };
        let checked = walk(
            &ctx.root,
            &ctx.root,
            &mut Vec::new(),
            false,
            false,
            false,
            Some((reader, day)),
        )
        .is_some();
        let prior = if !checked {
            if crate::handover::blamed()
                && (grading || ctx.root.join("work/feed/events.jsonl").is_symlink())
            {
                return None;
            }
            previous
        } else {
            match careerbrew_day::promises::view::sent_lookup(
                &ctx.root,
                today.parse().ok()?,
                &|date| daylog::is_workday(&cfg.inputs.days, date),
                true,
            ) {
                Ok(date) => date.to_string(),
                Err(careerbrew_day::promises::view::LinkedInput::Other) => {
                    return super::rust15::linked_input()
                }
                Err(_) if grading => return super::rust15::linked_input(),
                Err(_) => {
                    args.accept(&["again"]);
                    let mut stop = super::rust16::fail(
                        "cannot read the previous workday's sent PM update; restore it from a good backup before sending",
                        "US-59",
                    );
                    stop.emit_event = false;
                    return super::said(stop, &terms, super::Said::One);
                }
            }
        };
        if let Some(stop) = super::rust15::pm_input_stop(&ctx.root, &prior) {
            args.accept(&["again", "via", "record", "json"]);
            return Some(stop);
        }
        receipt_day = checked.then_some(prior);
    }
    if name == "day.send" {
        let previous_workday = Day(cfg.inputs.previous_workdays(day.0).next()?);
        let day = day.to_string();
        let prior = previous_workday.to_string();
        let locks = [
            Some("work/feed/.lock".to_owned()),
            Some(format!("day/.pm-sent-{prior}.lock")),
            (yes && via == "slack").then(|| format!("day/.pm-sent-{day}.lock")),
        ];
        if let Some(path) = locks
            .into_iter()
            .flatten()
            .find(|path| !lock_ready(&ctx.root.join(path)))
        {
            args.accept(&["again"]); // Nothing is sent.
            return super::said(
                super::rust16::fail(
                    &format!("the PM send lock is blocked; check {path} and retry"),
                    "US-59",
                ),
                &terms,
                super::Said::One,
            );
        }
        let check = |rel: &str, valid: fn(&str) -> bool| {
            super::rust16::existing_record(&store, &ctx.root.join(rel), valid).is_ok()
        };
        let json_object =
            |text: &str| serde_json::from_str::<Value>(text).is_ok_and(|value| value.is_object());
        let unsafe_record =
            if let Some(record) = daylog::invalid_log_record(&store, &ctx.root, &day) {
                Some(record)
            } else if !check(&format!("day/pm-{day}.md"), |_| true)
                || !check(&careerbrew_day::pm_learn::shown_relative(&day), json_object)
            {
                Some("the saved PM draft")
            } else if !check(&careerbrew_day::pm_learn::sent_relative(&prior), |_| true) {
                Some("the previous workday's sent PM update")
            } else if yes && via == "slack" {
                let prior = careerbrew_day::pm_learn::day_before(&day).ok()?;
                let marks_ok = [&prior, &day].iter().all(|date| {
                    check(&format!("day/pm-sending-{date}.json"), |text| {
                        serde_json::from_str::<Value>(text).is_ok_and(|value| {
                            value.as_object().is_some_and(|marks| {
                                marks.values().all(|value| {
                                    value.as_object().is_some_and(|attempts| {
                                        attempts.values().all(Value::is_boolean)
                                    })
                                })
                            })
                        })
                    })
                });
                if !marks_ok
                    || !check(&careerbrew_day::pm_learn::sent_relative(&day), |_| true)
                    || !check(
                        &careerbrew_day::pm_learn::receipt_relative(&day),
                        json_object,
                    )
                    || !check(
                        &careerbrew_day::pm_learn::outcome_relative(&day),
                        json_object,
                    )
                {
                    Some("the PM sent-state record")
                } else {
                    None
                }
            } else {
                None
            };
        if let Some(record) = unsafe_record {
            args.accept(&["again"]); // Nothing is sent.
            return super::said(
                super::rust16::fail(
                    &format!("cannot read {record}; restore it from a good backup before sending"),
                    "US-59",
                ),
                &terms,
                super::Said::One,
            );
        }
    }
    if let Some(prior) = receipt_day {
        let _ = careerbrew_day::pm_learn::pm_sent_text_locked(&ctx.root, &prior);
    }
    let focus = name == "work.focus";
    // A replacement can keep the built-in name but omit the target level.
    let other_target = !focus
        && (cfg.inputs.promotion_target().0 != "generic-swe"
            || cfg.level != "senior"
            || ladder_replaced()?);
    if grading && other_target {
        return grade_saved_day(args, ctx, owner, cfg, &terms);
    }
    if !focus && !cfg.inputs.project_priority.is_empty() {
        return if sender {
            send_saved_day(args, ctx, cfg, &terms, started)
        } else {
            grade_saved_day(args, ctx, owner, cfg, &terms)
        };
    }
    // Python words a day log it cannot read; `send` has its own check.
    if grading {
        let log = ctx.root.join(format!("day/log-{day}.md"));
        store.read_text(&log, None, false).ok()?;
    }
    let draft_rel = format!("day/pm-{day}.md");
    let home = home(
        &ctx.root,
        day,
        true,
        true,
        Some(if focus {
            DayReader::Focus
        } else if sender {
            DayReader::Send
        } else {
            DayReader::Grade
        }),
        &|rel| {
            (focus && (rel == PROJECTS || rel == GOALS || rel == meetings::FILE || planner_records(rel)))
            // A watch cycle leaves a results file for each day. Focus only reads today's.
            || (focus && super::rust15::dated_day_file(rel, "", ".jsonl"))
            || (!focus && matches!(rel,
                careerbrew_day::pm_learn::HISTORY | careerbrew_day::pm_learn::RESETS))
            // `init` writes these; the focus horizons read neither.
            || (focus && (matches!(rel, "work/sources.yaml" | "work/connectors.yaml" | "work/outlook-auth.json" | "work/feed/events.jsonl" | "work/feed/originals.jsonl")))
            || output_terms_file(rel)
            || unread_record(rel)
            || (focus && super::rust15::pm_history_file(rel))
            // Focus opens neither the agent logs nor the live feed state.
            || (focus && (rel.starts_with("work/agents/") || rel.starts_with("work/live/")))
            // The focus page opens neither.
            || (focus && (rel == "work/sessions.json" || dated(rel, "day/work-")))
            || (!focus && session_record(ctx, rel))
            // `day send` reads the Slack connector from this list. A source
            // in `work/sources.yaml` keeps the command on Python.
            || (sender && matches!(rel, "work/sources.yaml" | "work/connectors.yaml"))
            // The marks of earlier posts; the check below reads them.
            || (name == "day.send" && send_marks_file(rel))
            || (name == "day.send" && [
                careerbrew_day::pm_learn::sent_relative(&day.to_string()),
                careerbrew_day::pm_learn::receipt_relative(&day.to_string()),
                careerbrew_day::pm_learn::outcome_relative(&day.to_string()),
            ].iter().any(|file| file == rel))
            // A plugin that may set the title or the hours (team settings)
            // is already Python's: the check above refuses it.
            || (!focus && super::rust15::initial_list_ok(&ctx.root, rel))
        },
        if page == inputs::Page::FocusAfterHours {
            SavedPlan::Unread
        } else {
            SavedPlan::Read
        },
        false,
        false,
    );
    // Asked before either draft is built, so a hand-over writes nothing.
    let impact = sender && holds_impact(&store, &ctx.root);
    // Only the focus page needs no questions. Decided before the planner, which
    // may fetch a calendar.
    let Some(home) = home.filter(|home| focus || home.questions.is_some()) else {
        if sender {
            return send_saved_day(args, ctx, cfg, &terms, started);
        }
        return grading
            .then(|| grade_saved_day(args, ctx, owner, cfg, &terms))
            .flatten();
    };
    // Python words a connector list it cannot read.
    if name == "day.send" && !careerbrew_web::pm_send::lists_read(&store_ctx) {
        return None;
    }
    // The short draft below takes only plain titles (`plain_tasks`), prints no
    // impact record and grades only the built-in ladder at `senior`; the saved
    // day's draft does all of these. Only it follows the standup board.
    let odd_tasks =
        (sender || grading) && home.files.tasks && plain_tasks(&ctx.root) == Some(false);
    if impact
        || (sender
            && (odd_tasks
                || other_target
                || careerbrew_day::pm_hints::draft_follows_standup(&ctx.root)))
    {
        return send_saved_day(args, ctx, cfg, &terms, started);
    }
    if odd_tasks {
        return grade_saved_day(args, ctx, owner, cfg, &terms);
    }
    let pending_calendar = saved_focus && day_plan.calendar_snapshot.is_none();
    if pending_calendar {
        day_plan.calendar_snapshot = Some(meetings::Calendar::default());
    }
    let (mut planner, sources) = planner_with_sources(
        ctx,
        &store,
        &day_plan,
        &home,
        cfg.inputs,
        name != "work.focus",
    )?;
    if name == "work.focus" {
        if let Some(index) = missing_plan_reason(&home, &planner, &day_plan, pending_calendar) {
            return Some(damaged_stop(inputs::missing_reason(
                &store, &ctx.root, &today, index,
            )));
        }
        if !week_gates_read(&ctx.root, &day_plan, &planner) {
            return None;
        }
        let warnings = daylog::stale_warnings(
            ctx,
            sources.as_ref(),
            careerbrew_teacher::now_local(&ctx.root),
            &terms,
        )?;
        if pending_calendar {
            planner.inputs.calendar =
                careerbrew_day::loader::calendar(&ctx.root, &store, &day_plan)?;
        }
        let mut result = focus_tasks(ctx, &store, &day_plan, &home, &planner, &terms, owner)?;
        result
            .stdout
            .insert_str(0, &crate::say_lines(&warnings, &terms));
        return Some(result);
    }
    if sources.is_some() {
        return None;
    }
    let parts = focus_parts(&ctx.root, &planner, &day_plan, &home)?;
    let log = day_log(
        &planner,
        &day_plan,
        &parts,
        home.questions.as_deref()?,
        &terms,
    );
    let saved = store
        .read_text(&ctx.root.join(&draft_rel), None, false)
        .ok()?
        .filter(|draft| !draft.is_empty());
    let learned = careerbrew_day::pm_learn::rules(&ctx.root, None).ok()?;
    let shown_draft = careerbrew_day::pm_report::learned_lines(
        &ctx.root,
        std::slice::from_ref(&log.draft),
        &[],
        Some(&learned),
    )
    .ok()?
    .join("\n");
    let body = saved.as_deref().unwrap_or(&shown_draft);
    let tagged = grade_lines(body)?;
    let log_failed = || {
        let story = if name == "day.send" { "US-59" } else { "US-88" };
        super::said(
            super::rust16::fail("could not save the day log and PM draft", story),
            &terms,
            super::Said::One,
        )
    };
    match name {
        "day.pm-grade" => {
            // The owner's view, built before the first write.
            let graded = if owner {
                Some(owner_grade(body, &cfg.level)?)
            } else {
                None
            };
            if save_log(ctx, &store, &day_plan, &parts, &log, &shown_draft, &tagged).is_none() {
                return log_failed();
            }
            finish_grade(
                args,
                ctx,
                body,
                &tagged,
                &day.to_string(),
                (&cfg.level, graded.as_ref()),
                &terms,
            )
        }
        "day.send" => {
            let text = args
                .text("text")
                .filter(|text| !text.is_empty())
                .unwrap_or(body);
            let mut checks = careerbrew_day::pm_checks::content_checks_for(text, &[], &[], &[]);
            add_claim_checks(&mut checks, &store, &ctx.root, text);
            checks.extend(careerbrew_day::pm_hints::for_day(
                &ctx.root,
                &day.to_string(),
                text,
            ));
            let refs = careerbrew_day::pm_checks::unlinked_lines(text, &[]);
            let why = if !yes && via == "slack" {
                let mut notes = std::collections::BTreeMap::new();
                if log.draft != EMPTY_DRAFT {
                    notes.insert(
                        "Other".to_owned(),
                        "Not sure: no impact recorded yet (careerbrew work impact).".to_owned(),
                    );
                }
                careerbrew_day::pm_report::why_shown(
                    &shown_draft,
                    &notes,
                    &learned,
                    saved.as_deref(),
                )
                .ok()?
            } else {
                Vec::new()
            };
            let subject = format!("{} {day}", cfg.title);
            let send = build_send(
                &store_ctx,
                args,
                via,
                send_owner,
                slack_message(&today, &cfg.slack, &subject, text),
                &refs,
            )?;
            if save_log(ctx, &store, &day_plan, &parts, &log, &shown_draft, &tagged).is_none() {
                return log_failed();
            }
            Some(render_send(
                ctx,
                &store_ctx,
                SendPreview {
                    day: &today,
                    owner: send_owner,
                    via,
                    email: &cfg.email,
                    slack: &cfg.slack,
                    subject: &subject,
                    text,
                    checks: &checks,
                    refs: &refs,
                    why: &why,
                    send,
                },
                &terms,
                started,
            ))
        }
        _ => None,
    }
}

struct PreparedSend {
    live: careerbrew_web::pm_send::Live,
    preview: Option<String>,
}

type LiveSend = Option<Result<PreparedSend, String>>;

// The day log also refreshes pm-shown for learning. Only an explicit
// Slack preview may replace the message the owner is confirming.
const SLACK_PREVIEW: &str = "day/slack-preview.json";

fn channel_label(channel: &str) -> &str {
    if channel.is_empty() {
        "(pm_slack not set)"
    } else {
        channel
    }
}

fn slack_message(day: &str, slack: &str, subject: &str, text: &str) -> Value {
    serde_json::json!({"day": day, "to": slack.trim(), "text": format!("*{subject}*\n{text}")})
}

fn confirmed_message(
    store: &careerbrew_vault::transfer::Context,
    current: Value,
    owner: bool,
) -> Result<(Value, Option<String>), String> {
    use careerbrew_vault::atomic::StoreError;
    let retry = if owner {
        "nothing was sent. Run careerbrew day send to preview again"
    } else {
        "nothing was sent. Run careerbrew day send in the owner's terminal to preview again"
    };
    let unreadable = || format!("cannot read the Slack preview. {retry}");
    let raw = match store
        .store()
        .read_text_nofollow(&store.root.join(SLACK_PREVIEW), false)
    {
        Ok(raw) => raw,
        Err(StoreError::Io(error)) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok((current, None))
        }
        Err(_) => return Err(unreadable()),
    };
    let shown: Value = serde_json::from_str(&raw).map_err(|_| unreadable())?;
    let day = shown["day"].as_str().ok_or_else(unreadable)?;
    chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d").map_err(|_| unreadable())?;
    if shown["day"] != current["day"] {
        return Ok((current, Some(raw)));
    }
    let before = shown["to"].as_str().ok_or_else(unreadable)?;
    let now = current["to"].as_str().ok_or_else(unreadable)?;
    if shown != current {
        let mut message = if before == now {
            "the Slack update changed".to_owned()
        } else {
            "the Slack destination changed".to_owned()
        };
        if owner {
            message.push_str(&format!(
                " (preview: {}, current: {})",
                channel_label(before),
                channel_label(now)
            ));
        }
        return Err(format!("{message}. {retry}"));
    }
    // The web decision checks this saved target against settings again.
    Ok((shown, Some(raw)))
}

// A newer preview may have replaced this one while Slack was replying.
fn consume_preview(store: &careerbrew_vault::transfer::Context, preview: &str) -> bool {
    let path = store.root.join(SLACK_PREVIEW);
    let Ok(_lock) = careerbrew_vault::lock::acquire_parent(&path) else {
        return false;
    };
    match store.store().read_text_nofollow(&path, false) {
        Ok(saved) if saved == preview => std::fs::remove_file(path).is_ok(),
        Ok(_) => true,
        Err(_) => !path.exists(),
    }
}

fn build_send(
    store: &careerbrew_vault::transfer::Context,
    args: &Parsed,
    via: &str,
    owner: bool,
    message: Value,
    unlinked: &[String],
) -> Option<LiveSend> {
    if via != "slack" || !args.flag("yes") || !unlinked.is_empty() {
        args.accept(&["again"]); // Nothing is sent.
        return Some(None);
    }
    let again = args.flag("again");
    let (mut body, preview) = match confirmed_message(store, message, owner) {
        Ok(body) => body,
        Err(reason) => return Some(Some(Err(reason))),
    };
    let body = body.as_object_mut()?;
    body.remove("day");
    body.insert("again".into(), Value::Bool(again));
    Some(Some(
        careerbrew_web::pm_send::prepare_cli(store, body)?
            .map(|live| PreparedSend { live, preview }),
    ))
}

struct SendPreview<'a> {
    day: &'a str,
    owner: bool,
    via: &'a str,
    email: &'a str,
    slack: &'a str,
    subject: &'a str,
    text: &'a str,
    checks: &'a [careerbrew_day::pm_checks::Check],
    refs: &'a [String],
    why: &'a [serde_json::Value],
    send: LiveSend,
}

fn render_send(
    ctx: &Ctx,
    store: &careerbrew_vault::transfer::Context,
    preview: SendPreview<'_>,
    terms: &[String],
    started: std::time::Instant,
) -> Outcome {
    let SendPreview {
        day,
        owner,
        via,
        email,
        slack,
        subject,
        text,
        checks,
        refs,
        why,
        send,
    } = preview;
    let mut lines = Vec::new();
    let code = if !refs.is_empty() {
        let count = refs.len();
        emit(
            ctx,
            "day.pm.draft",
            &[
                ("status", F::S("refused")),
                ("unlinked", F::I(i64::try_from(count).unwrap_or(i64::MAX))),
            ],
        );
        lines.push(format!("not sent: {count} line(s) name a PR or ticket with no link; add a link (for example [#12](https://...)) or remove the number"));
        if owner {
            lines.push(
                refs.iter()
                    .map(|line| format!("  {line}"))
                    .collect::<Vec<_>>()
                    .join("\n"),
            );
        }
        1
    } else if via == "email" {
        lines.push(format!(
            "mailto:{}?subject={}&body={}",
            quote(email),
            quote(subject),
            quote(text)
        ));
        lines.push("open that link to get a draft in your mail app; you press send".to_owned());
        0
    } else if let Some(send) = send {
        let result = send
            .map_err(careerbrew_web::pm_send::Failure::Send)
            .and_then(|ready| {
                let sent = careerbrew_web::pm_send::send_live(store, &ready.live)?;
                let shown = ready.preview.as_deref().and_then(|raw| serde_json::from_str::<Value>(raw).ok());
                if let Some(shown) = shown.as_ref().and_then(|shown| shown["day"].as_str()) {
                    if shown != day {
                        lines.push(format!("this is the update of {day}; your preview was of {shown}"));
                    }
                }
                if ready.preview.as_deref().is_some_and(|raw| !consume_preview(store, raw)) {
                    lines.push("Slack accepted the update but the preview could not be cleared. Do not resend.".to_owned());
                }
                Ok(sent)
            });
        match result {
            Ok(sent) => {
                let warning = if sent.saved {
                    String::new()
                } else {
                    format!(
                        " ({}. Check the conversation before you send again.)",
                        careerbrew_web::pm_send::NOT_SAVED
                    )
                };
                lines.push(format!("sent to Slack {}{warning}", sent.to));
                0
            }
            Err(error) => {
                return send_failed(ctx, error, terms).unwrap_or_else(|| {
                    super::rust16::fail("could not finish the PM send", "US-59")
                })
            }
        }
    } else {
        // A restricted run shows neither field. It cannot replace a visible preview.
        if owner {
            let message = slack_message(day, slack, subject, text);
            let path = store.root.join(SLACK_PREVIEW);
            if !careerbrew_vault::lock::acquire_parent(&path).is_ok_and(|_lock| {
                store
                    .store()
                    .write_text(&path, &message.to_string())
                    .is_ok()
            }) {
                return super::rust16::fail(
                    "could not save the Slack preview. Run careerbrew day send again",
                    "US-59",
                );
            }
            let to = channel_label(slack.trim());
            lines.push(format!("would post to {to}:\n{subject}\n\n{text}"));
        }
        if !why.is_empty() {
            if owner {
                let details = why
                    .iter()
                    .map(|row| {
                        format!(
                            "  {}: {}",
                            row["label"].as_str().unwrap_or_default(),
                            row["note"].as_str().unwrap_or_default()
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                lines.push(format!(
                    "\nWhy it matters (for you only, never sent):\n{details}"
                ));
            } else {
                lines.push(format!("why it matters: {} note(s) for the owner (never sent; they read them in a terminal or the web app)", why.len()));
            }
        }
        if !checks.is_empty() {
            let mut rules = Vec::new();
            for check in checks {
                if !rules.contains(&check.rule) {
                    rules.push(check.rule);
                }
            }
            lines.push(format!(
                "content checks: {} ({})",
                checks.len(),
                rules.join(", ")
            ));
            if owner {
                lines.push(
                    checks
                        .iter()
                        .map(|check| format!("  {}: {}", check.fix, check.line))
                        .collect::<Vec<_>>()
                        .join("\n"),
                );
            }
        }
        lines.push(NOT_YET.to_owned());
        2
    };
    crate::events::ran();
    emit(
        ctx,
        "cli.run",
        &[
            ("command", F::S("day.send")),
            (
                "ms",
                F::I(i64::try_from(started.elapsed().as_millis()).unwrap_or(0)),
            ),
            ("saves", F::S("pm_update")),
            ("status", F::S(if code == 0 { "ok" } else { "fail" })),
            ("via", F::S(ctx.env.caps.via)),
        ],
    );
    done(
        lines
            .iter()
            .map(|line| super::say_text(line, terms))
            .collect(),
        code,
        false,
    )
}

const BAD_IMPACT: &str = "A task has an expected_impact or measured_impact that the day report cannot read, so correct it with careerbrew data edit work/tasks.yaml; nothing was sent.";

fn send_saved_day(
    args: &Parsed,
    ctx: &Ctx,
    cfg: careerbrew_day::loader::Cfg,
    terms: &[String],
    started: std::time::Instant,
) -> Option<Outcome> {
    use careerbrew_day::{pm_checks, pm_learn, pm_report};
    let owner = ctx.business_visibility()?;
    let store = careerbrew_vault::transfer::Context::from_env().ok()?;
    let wall = report_wall(&ctx.root)?;
    let day = DayPlan::new(wall).day.to_string();
    let edited = format!("day/pm-{day}.md");
    let via = args.text("via").unwrap_or(cfg.via);
    let email = cfg.email.clone();
    let slack = cfg.slack.clone();
    let ladder = cfg.inputs.promotion_target().0.to_owned();
    let level = cfg.level.clone();
    let mut bad_impact = false;
    let saved = daylog::save_for_sending(
        ctx,
        wall,
        cfg,
        &|rel| {
            rel == edited
                || matches!(
                    rel,
                    pm_learn::HISTORY
                        | pm_learn::RESETS
                        | "work/connectors.yaml"
                        | "work/sources.yaml"
                )
                || send_marks_file(rel)
                || rel.starts_with("day/pm-sent-")
                || unread_record(rel)
                || session_record(ctx, rel)
        },
        |log| {
            let settings = pm_report::Settings {
                title: &log.title,
                via: log.via,
                to: &log.to,
                slack_source: false,
                ladder: (&ladder, &level),
            };
            let workday = |date| daylog::is_workday(&log.work_days, date);
            let draft = pm_report::draft(&ctx.root, &log.day, &settings, &log.ranked, &workday)
                .map_err(|error| bad_impact = pm_report::is_impact_crash(&error))
                .ok()?;
            let subject = draft.answer["subject"].as_str()?.to_owned();
            let body = draft.answer["body"].as_str()?;
            let text = args
                .text("text")
                .filter(|text| !text.is_empty())
                .unwrap_or(body)
                .to_owned();
            let mut checks = pm_report::checks_for_day(&text, &log.day, &log.ranked).ok()?;
            checks.extend(careerbrew_day::pm_hints::for_day(&ctx.root, &day, &text));
            let ranked = log.ranked.clone();
            let refs = pm_checks::unlinked_lines(&text, &ranked);
            let send = build_send(
                &store,
                args,
                via,
                owner,
                slack_message(&day, &slack, &subject, &text),
                &refs,
            )?;
            Some((draft, subject, text, checks, ranked, send))
        },
    );
    if bad_impact {
        args.accept(&["again"]); // Nothing is sent.
        return super::said(
            super::rust16::fail(BAD_IMPACT, "US-59"),
            terms,
            super::Said::One,
        );
    }
    let Some((_, (draft, subject, text, checks, ranked, send))) = saved? else {
        args.accept(&["again"]); // Nothing is sent.
        return super::said(
            super::rust16::fail("could not save the day log for sending", "US-59"),
            terms,
            super::Said::One,
        );
    };
    if draft.remember(&ctx.root).is_err() {
        return super::said(
            super::rust16::fail("could not keep the PM draft before sending", "US-59"),
            terms,
            super::Said::One,
        );
    }
    saved_grade_event(ctx, &draft.answer["ladder"]);
    let refs = pm_checks::unlinked_lines(&text, &ranked);
    let mut checks = checks;
    add_claim_checks(&mut checks, &store.store(), &ctx.root, &text);
    let why = draft.answer["why"]
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    Some(render_send(
        ctx,
        &store,
        SendPreview {
            day: &day,
            owner,
            via,
            email: &email,
            slack: &slack,
            subject: &subject,
            text: &text,
            checks: &checks,
            refs: &refs,
            why,
            send,
        },
        terms,
        started,
    ))
}

/// The claim hints of each send path (#5): a draft against the proof store.
fn add_claim_checks(
    checks: &mut Vec<careerbrew_day::pm_checks::Check>,
    store: &careerbrew_vault::store::Store,
    root: &std::path::Path,
    text: &str,
) {
    let hints = match careerbrew_career::claims::load(store, root) {
        Some(proofs) => careerbrew_career::claims::hints(&proofs, text),
        None => vec![(
            "claim-unchecked",
            "the proof store could not be read: no claim was checked",
            "work/proofs/records.jsonl".to_owned(),
        )],
    };
    checks.extend(
        hints
            .into_iter()
            .map(|(rule, fix, line)| careerbrew_day::pm_checks::Check { rule, line, fix }),
    );
}

/// The same grade renderer applies to a task-only or a populated day log.
fn finish_grade(
    args: &Parsed,
    ctx: &Ctx,
    body: &str,
    tagged: &[Vec<usize>],
    day: &str,
    grade: (&str, Option<&Value>),
    terms: &[String],
) -> Option<Outcome> {
    let (level, graded) = grade;
    grade_event(ctx, tagged);
    let recorded = if args.flag("record") {
        match real::record(ctx, body, tagged, day) {
            Some(recorded) => recorded,
            None => {
                return super::said(
                    super::rust16::fail(
                        "could not write evidence; check work/evidence.jsonl before retrying",
                        "US-88",
                    ),
                    terms,
                    super::Said::One,
                )
            }
        }
    } else {
        0
    };
    let stdout = if args.flag("json") {
        grade_json(tagged, recorded, level, graded)
    } else {
        let mut out = format!(
            "ladder generic-swe, next level {level} (for you only: never part of the sent update)\n",
        );
        for (i, (_, title)) in COMPETENCIES.iter().enumerate() {
            let n = shown(tagged, i);
            out.push_str(&format!("  {:<6} {title} ({n} line(s))\n", coverage(n)));
        }
        for hint in graded.iter().flat_map(|g| rows(g, "suggestions")) {
            let line = match word(hint, "line") {
                "" => String::new(),
                line => format!("\"{line}\": "),
            };
            out.push_str(&format!(
                "  hint {}: {line}{}\n",
                word(hint, "id"),
                word(hint, "hint")
            ));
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
    super::said(out, terms, super::Said::One)
}

fn grade_saved_day(
    args: &Parsed,
    ctx: &Ctx,
    owner: bool,
    cfg: careerbrew_day::loader::Cfg,
    terms: &[String],
) -> Option<Outcome> {
    use careerbrew_day::{pm_learn, pm_report};
    let wall = report_wall(&ctx.root)?;
    let day = DayPlan::new(wall).day.to_string();
    let edited = format!("day/pm-{day}.md");
    let ladder = cfg.inputs.promotion_target().0.to_owned();
    let level = cfg.level.clone();
    // Python saves and remembers the draft before reporting a missing level
    // on a replacement ladder. Decide whether we can handle it before a lock.
    let level_error = match careerbrew_career::ladder_grade::levels(&ladder, &level) {
        Ok(_) => None,
        Err(error) if error.class == "LadderError" => Some(error.message),
        Err(_) => return None,
    };
    let failure = |message| {
        super::said(
            super::rust16::fail(message, "US-88"),
            terms,
            super::Said::One,
        )
    };
    if args.flag("record") {
        let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
        if daylog::invalid_log_record(&vault.store(), &ctx.root, &day).is_some() {
            return failure("cannot read the saved log or evidence; restore it before recording");
        }
    }
    let saved = daylog::save_for_grading(
        ctx,
        wall,
        cfg,
        &|rel| {
            rel == edited
                || matches!(rel, pm_learn::HISTORY | pm_learn::RESETS)
                || rel.starts_with("day/pm-sent-")
                || unread_record(rel)
                || session_record(ctx, rel)
        },
        |logged| {
            let settings = pm_report::Settings {
                title: &logged.title,
                via: logged.via,
                to: &logged.to,
                slack_source: false,
                ladder: (&ladder, &level),
            };
            let workday = |date| daylog::is_workday(&logged.work_days, date);
            let pm = pm_report::draft(&ctx.root, &logged.day, &settings, &logged.ranked, &workday)
                .ok()?;
            if level_error.is_none() {
                pm.answer["ladder"]["coverage"].as_array()?;
            }
            Some(pm)
        },
    )?;
    let Some((_, pm)) = saved else {
        return failure("could not save the day log for grading");
    };
    if pm.remember(&ctx.root).is_err() {
        return failure("could not keep the draft for grading");
    }
    if let Some(message) = level_error {
        args.accept(&["json"]);
        return failure(&message);
    }
    let grade = &pm.answer["ladder"];
    let count = |want: &str| {
        i64::try_from(
            rows(grade, "coverage")
                .iter()
                .filter(|row| row["coverage"] == want)
                .count(),
        )
        .unwrap_or(i64::MAX)
    };
    for _ in 0..2 {
        emit(
            ctx,
            "work.ladder_grade",
            &[
                (
                    "lines",
                    F::I(i64::try_from(rows(grade, "lines").len()).unwrap_or(i64::MAX)),
                ),
                ("none", F::I(count("none"))),
                ("strong", F::I(count("strong"))),
                ("status", F::S("ok")),
            ],
        );
    }
    let recorded = if args.flag("record") {
        let Ok(recorded) = careerbrew_career::ladder_grade::record(grade, &day) else {
            return failure("could not write evidence; check work/evidence.jsonl before retrying");
        };
        for _ in 0..recorded {
            emit(ctx, "work.note", &[("status", F::S("ok"))]);
        }
        recorded
    } else {
        0
    };
    if args.flag("json") {
        return Some(done(full_grade_json(grade, recorded, owner), 0, true));
    }
    let mut stdout = super::say_text(
        &format!(
            "ladder {ladder}, next level {level} (for you only: never part of the sent update)"
        ),
        terms,
    );
    for row in rows(grade, "coverage") {
        let label = word(row, "coverage");
        let name = word(row, "name");
        let count = rows(row, "lines").len();
        stdout.push_str(&super::say_text(
            &format!("  {label:<6} {name} ({count} line(s))"),
            terms,
        ));
    }
    if owner {
        for hint in rows(grade, "suggestions") {
            let line = word(hint, "line");
            let quoted = if line.is_empty() {
                String::new()
            } else {
                format!("\"{line}\": ")
            };
            stdout.push_str(&super::say_text(
                &format!(
                    "  hint {}: {quoted}{}",
                    word(hint, "id"),
                    word(hint, "hint")
                ),
                terms,
            ));
        }
    }
    if args.flag("record") {
        stdout.push_str(&super::say_text(
            &format!("recorded {recorded} tagged line(s) as evidence"),
            terms,
        ));
    }
    Some(done(stdout, 0, true))
}

fn full_grade_json(grade: &Value, recorded: usize, owner: bool) -> String {
    let text = |row: &Value, key| json_field(key, &json_text(word(row, key)));
    let list = |values: &[String], pad| json_block('[', ']', values, pad);
    let list_of_text = |row: &Value, key| {
        let items = rows(row, key)
            .iter()
            .map(|value| json_text(value.as_str().unwrap_or_default()))
            .collect::<Vec<_>>();
        json_field(key, &list(&items, 6))
    };
    let lines = rows(grade, "lines")
        .iter()
        .map(|row| {
            let mut fields = Vec::new();
            if owner {
                fields.push(text(row, "line"));
            }
            fields.push(list_of_text(row, "dims"));
            json_block('{', '}', &fields, 4)
        })
        .collect::<Vec<_>>();
    let coverage = rows(grade, "coverage")
        .iter()
        .map(|row| {
            let mut fields = vec![text(row, "id"), text(row, "name")];
            if owner {
                fields.push(list_of_text(row, "lines"));
            }
            fields.push(text(row, "coverage"));
            if !owner {
                fields.push(json_field(
                    "line_count",
                    &rows(row, "lines").len().to_string(),
                ));
            }
            json_block('{', '}', &fields, 4)
        })
        .collect::<Vec<_>>();
    let hints = rows(grade, "suggestions")
        .iter()
        .map(|row| {
            let mut fields = vec![text(row, "id")];
            if owner {
                fields.extend([text(row, "line"), text(row, "hint")]);
            }
            json_block('{', '}', &fields, 4)
        })
        .collect::<Vec<_>>();
    let fields = [
        text(grade, "ladder"),
        text(grade, "level"),
        json_field("lines", &list(&lines, 2)),
        json_field("coverage", &list(&coverage, 2)),
        json_field("suggestions", &list(&hints, 2)),
        json_field("recorded", &recorded.to_string()),
    ];
    format!("{}\n", json_block('{', '}', &fields, 0))
}

/// A send that failed, as `cli.main` ends Python's exception.
fn send_failed(
    ctx: &Ctx,
    failure: careerbrew_web::pm_send::Failure,
    terms: &[String],
) -> Option<Outcome> {
    use careerbrew_web::pm_send::{Failure, UNCERTAIN};
    let (class, message) = match failure {
        Failure::Mark => ("oserror", "the send could not be marked".to_string()),
        Failure::Already(text) => ("alreadysenterror", text),
        Failure::Send(text) | Failure::Transport(text) => ("senderror", text),
        Failure::Json => ("jsondecodeerror", UNCERTAIN.to_string()),
        Failure::NotObject => ("attributeerror", UNCERTAIN.to_string()),
    };
    let out = super::rust14::cli_error(ctx, "day.send", class, &message);
    super::said(out, terms, super::Said::One)
}

/// `day send --sources`: what the writer of the update reads first (#103).
/// Prints only; nothing is saved or sent, with or without `--yes`.
fn send_sources(args: &Parsed, ctx: &Ctx, owner: bool) -> Option<Outcome> {
    use careerbrew_day::pm_shape;
    use careerbrew_sessions::sessions;
    args.accept(&["again", "via", "yes", "json"]);
    let terms = ctx.say_terms()?;
    let today = DayPlan::new(report_wall(&ctx.root)?).day.to_string();
    let day = chrono::NaiveDate::parse_from_str(&today, "%Y-%m-%d").ok()?;
    let (Ok(state), Ok(sent)) = (
        sessions::load(&ctx.root),
        pm_shape::recent_sent(&ctx.root, day),
    ) else {
        let out = super::rust16::fail("could not read the sessions and sent updates", "US-59");
        return super::said(out, &terms, super::Said::One);
    };
    let field = |row: &Value, key: &str| row[key].as_str().unwrap_or_default().to_owned();
    let rows: Vec<&Value> = state["sessions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|row| {
            ["day", "ended", "handoff_at"]
                .iter()
                .any(|key| field(row, key).starts_with(&today))
        })
        .collect();
    let without = rows
        .iter()
        .filter(|row| field(row, "handoff").is_empty())
        .count();
    let draft = args.text("text").unwrap_or_default();
    let last = sent.first().map(|(_, text)| text.as_str());
    let answer = if owner {
        let listed: Vec<Value> = rows
            .iter()
            .map(|row| {
                let id = field(row, "id");
                let handoff = field(row, "handoff");
                json!({
                    "id": id,
                    "project": field(row, "project"),
                    "state": sessions::session_state(row, day),
                    "handoff": handoff,
                    "link": field(row, "handoff_link"),
                    "rebuild": if handoff.is_empty() { sessions::rebuild_line(&id) } else { String::new() },
                })
            })
            .collect();
        let hints: Vec<Value> = if draft.is_empty() {
            Vec::new()
        } else {
            pm_shape::checks(draft, last)
                .iter()
                .map(|check| json!({"rule": check.rule, "line": check.line, "fix": check.fix}))
                .collect()
        };
        json!({
            "day": today,
            "sessions": listed,
            "sent": sent.iter().map(|(day, text)| json!({"day": day, "text": text})).collect::<Vec<_>>(),
            "checks": hints,
            "rules": pm_shape::RULES,
        })
    } else {
        json!({
            "day": today,
            "sessions": rows.len(),
            "without_handoff": without,
            "sent": sent.len(),
            "rules": pm_shape::RULES,
            "hidden": "session and update text is business data; the person runs this command in a terminal",
        })
    };
    // Redact the complete text.
    Some(done(super::say_text(&answer.to_string(), &terms), 0, false))
}

fn done(stdout: String, code: i32, emit_event: bool) -> Outcome {
    Outcome {
        stdout,
        stderr: String::new(),
        code,
        emit_event,
    }
}

struct Home {
    plan: Plan,
    files: Files,
    /// The inbox's open questions, in the order the day log lists them.
    /// None: the inbox cannot be read, which stops only a command that lists them.
    questions: Option<Vec<String>>,
    /// Today's kept study blocks: each id and its planned end.
    study_ends: Vec<(String, i64)>,
    schedule_rows: Vec<usize>,
    /// The stored title of each kept gate and study block, by id.
    block_titles: Vec<(String, String)>,
}

/// A run page or its summary as `report.write` names them: the planner
/// reads none of them.
fn run_page_file(rel: &str) -> bool {
    let Some(name) = rel.strip_prefix("out/reports/") else {
        return false;
    };
    let Some((stem, "html" | "json")) = name.rsplit_once('.') else {
        return false;
    };
    stem == "latest"
        || (!stem.is_empty()
            && stem
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'))
}

/// Plans, logs and PM drafts have one file per date. Only the selected
/// day's draft is read, and the PM reader validates it separately.
fn day_file(rel: &str) -> Option<&str> {
    for (prefix, suffix) in [
        ("day/plan-", ".json"),
        ("day/log-", ".md"),
        ("day/pm-", ".md"),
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

/// `day/pm-sending-<YYYY-MM-DD>.json`.
pub(super) fn send_marks_file(rel: &str) -> bool {
    rel.strip_prefix("day/pm-sending-")
        .and_then(|rest| rest.strip_suffix(".json"))
        .is_some_and(|day| day.len() == 10 && plan::due_days(day, 0).is_some())
}

/// `calendar.now()` for this process: its pin and the home's zone.
/// PM reports and end-of-day use the wall clock of an explicit pin.
pub(super) fn report_wall(root: &Path) -> Option<i64> {
    if let Some(at) = careerbrew_vault::clock::aware() {
        return Some(at.naive_local().and_utc().timestamp_micros());
    }
    local_now(root)
}

fn local_now(root: &Path) -> Option<i64> {
    let pin = careerbrew_vault::clock::read().ok();
    let zone = careerbrew_tutor::local_zone(root);
    careerbrew_day::loader::local_now(pin.as_deref(), zone).or_else(|| {
        // Python picks the day from the pin, but compares instants against
        // local meetings and work hours. Keep both on the same day.
        let at = careerbrew_vault::clock::aware_at(pin.as_deref()?)?;
        // `pin_clock` gives a time that the clock skips the offset before the
        // change. Python keeps its wall time.
        let wall = careerbrew_memory::memory_sync::local_naive(zone, at.naive_local())?;
        if wall.offset() == at.offset() {
            return Some(at.naive_local().and_utc().timestamp_micros());
        }
        let local = at.with_timezone(&zone);
        (at.date_naive() == local.date_naive())
            .then(|| local.naive_local().and_utc().timestamp_micros())
    })
}

/// `loader::planner` over this home; `plain` first checks the task list for
/// the PM update (`plain_tasks`).
fn planner(
    ctx: &Ctx,
    store: &Store,
    day_plan: &DayPlan,
    home: &Home,
    inputs: plan::Inputs,
    plain: bool,
) -> Option<plan::Planner> {
    let (planner, sources) = planner_with_sources(ctx, store, day_plan, home, inputs, plain)?;
    (sources.is_none() || !day_plan.next_step).then_some(planner)
}

fn planner_with_sources(
    ctx: &Ctx,
    store: &Store,
    day_plan: &DayPlan,
    home: &Home,
    mut inputs: plan::Inputs,
    plain: bool,
) -> Option<(plan::Planner, Option<Canon>)> {
    inputs.skips = Some(careerbrew_tutor::local_zone(&ctx.root));
    if home.files.tasks && plain && !plain_tasks(&ctx.root)? {
        return None;
    }
    let repo = super::rust21::repo();
    let at = careerbrew_teacher::now_local(&ctx.root);
    let repo = repo.as_deref();
    careerbrew_day::loader::planner_with_sources(
        &ctx.root, repo, store, day_plan, home.files, inputs, &at,
    )
}

/// The files Python also reads for a day command. A broken one stops Python,
/// or makes it answer in another way, so the command is Python's then.
fn python_reads(root: &Path, files: &[String]) -> Option<()> {
    super::rust28b::day::machine_ok(root)?;
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    let store = vault.store();
    let falsy =
        |value: &Canon| !careerbrew_day::truthy(Some(&careerbrew_setup::value::from_canon(value)));
    // A goal makes Python read the exercise records, and a job-search goal
    // with a saved job-switch plan the search settings.
    let goal = files.iter().any(|rel| rel == GOALS);
    let switch = goal
        && files
            .iter()
            .any(|rel| rel.starts_with("out/reports/job-switch-"))
        && DayReader::Plan.opens_link(root, "jobs/search.json", careerbrew_teacher::today(root));
    for rel in files {
        let path = root.join(rel);
        let ok = match rel.as_str() {
            GOALS => goals_ok(&store.read_yaml(&path, Canon::Null, false).ok()?, &falsy),
            "work/tasks.yaml" => {
                let data = store.read_yaml(&path, Canon::Null, false).ok()?;
                tasks_ok(&data) || falsy(&data)
            }
            "work/evidence.jsonl" => store
                .read_jsonl(&path, false)
                .ok()?
                .iter()
                .all(|row| matches!(row, Canon::Map(_))),
            "tutor/synced-solved.json" if goal => {
                let data = store.read_json(&path, Canon::Null, false).ok()?;
                falsy(&data) || synced_ok(&data)
            }
            "tutor/exercise-attempts.jsonl" if goal => {
                store.read_jsonl(&path, false).ok()?.iter().all(attempt_ok)
            }
            "jobs/search.json" if goal && switch => {
                store.read_json(&path, Canon::Null, false).is_ok()
            }
            _ => true,
        };
        if !ok {
            return None;
        }
    }
    Some(())
}

/// `work/tasks.yaml` as `priorities.load` reads it: a map whose `tasks`, when
/// it has that key, is a list of maps. Python stops on any other value.
fn tasks_ok(data: &Canon) -> bool {
    matches!(data, Canon::Map(_))
        && match entry(data, "tasks") {
            None => true,
            Some(Canon::List(rows)) => rows.iter().all(|row| matches!(row, Canon::Map(_))),
            Some(Canon::Map(rows)) => rows.is_empty(),
            Some(_) => false,
        }
}

/// A field of a map record.
fn entry<'a>(map: &'a Canon, name: &str) -> Option<&'a Canon> {
    match map {
        Canon::Map(pairs) => pairs
            .iter()
            .find(|(key, _)| matches!(key, Canon::Str(k) if k == name))
            .map(|(_, value)| value),
        _ => None,
    }
}

/// `tutor/synced-solved.json` as `exercises.status` reads it: a map whose
/// `exercises` list, when it has one, holds ids.
fn synced_ok(data: &Canon) -> bool {
    matches!(data, Canon::Map(_))
        && match entry(data, "exercises") {
            None => true,
            Some(Canon::List(ids)) => ids.iter().all(|id| matches!(id, Canon::Str(_))),
            Some(_) => false,
        }
}

/// One attempt row with the fields `exercises.status` indexes and compares.
fn attempt_ok(row: &Canon) -> bool {
    let number = |value: &Canon| careerbrew_setup::value::from_canon(value).is_number();
    matches!(entry(row, "exercise"), Some(Canon::Str(_)))
        && entry(row, "score").is_some_and(number)
        && entry(row, "correct").is_some()
        && entry(row, "seconds").is_none_or(|value| matches!(value, Canon::Null) || number(value))
}

/// A goal file `goals.load` and its readers accept: a map, or nothing, whose
/// queue (or the older `upcoming` goal) holds maps with a text date or none.
/// The check reads the YAML itself: in JSON a date looks like text.
fn goals_ok(goals: &Canon, falsy: &dyn Fn(&Canon) -> bool) -> bool {
    let goal_ok = |goal: &Canon| {
        matches!(goal, Canon::Map(_))
            && entry(goal, "date").is_none_or(|date| {
                if matches!(date, Canon::Str(_)) || falsy(date) {
                    return true;
                }
                let _ = crate::handover::watch_blame::<()>(crate::handover::WATCH_GOAL_DATE);
                false
            })
    };
    match goals {
        Canon::Null => true,
        Canon::List(items) => items.is_empty(),
        Canon::Map(_) => match entry(goals, "queue") {
            Some(Canon::List(queue)) => queue.iter().all(goal_ok),
            None | Some(Canon::Null) => {
                entry(goals, "upcoming").is_none_or(|goal| falsy(goal) || goal_ok(goal))
            }
            Some(Canon::Str(text)) => text.is_empty(),
            Some(Canon::Map(rows)) => rows.is_empty(),
            Some(_) => false,
        },
        _ => false,
    }
}

/// `work_days` of the settings, Monday first.
fn work_days(ctx: &Ctx, store: &Store) -> Option<[bool; 7]> {
    let layers = Some(ctx.team_layers()?);
    careerbrew_day::loader::day_planning_settings(store, &ctx.root, layers)
        .map(|cfg| cfg.inputs.days)
}

/// The answer of a day command when a saved file would stop Python: one line
/// that names the file, before the first write. `Some(None)` goes on, and
/// `None` hands over: Python may not read that file.
pub(super) fn day_input_stop(ctx: &Ctx, day: &str, command: DayCommand) -> Option<Option<Outcome>> {
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    let store = vault.store();
    if matches!(command, DayCommand::Plan | DayCommand::End) {
        if let Some(problem) = inputs::check_damage(&store, &ctx.root, day).or_else(|| {
            inputs::saved_block_damage(&store, &ctx.root, day, command == DayCommand::Plan)
        }) {
            return Some(Some(damaged_stop(problem)));
        }
    }
    if command != DayCommand::NextAfterHours {
        if let Some(stop) = damaged_day(&store, &ctx.root, command, Some(day)) {
            return Some(Some(stop));
        }
    }
    let days = work_days(ctx, &store);
    let Some(rel) = inputs::python_stops_on(&store, &ctx.root, day, command, days) else {
        return Some(None);
    };
    if inputs::python_may_skip(&store, &ctx.root, day, &rel, command, days) {
        return None;
    }
    let story = match command {
        DayCommand::Log | DayCommand::End => "US-59",
        _ => "US-24",
    };
    Some(Some(super::rust16::fail(&unread_input(&rel), story)))
}

pub(super) fn damaged_stop(message: String) -> Outcome {
    Outcome {
        code: 1,
        stdout: String::new(),
        stderr: format!("{message}\n"),
        emit_event: false,
    }
}

pub(super) fn damaged_day(
    store: &Store,
    root: &Path,
    command: DayCommand,
    day: Option<&str>,
) -> Option<Outcome> {
    use careerbrew_day::saved_inputs::{self, Reader};
    let log = matches!(command, DayCommand::Log | DayCommand::End);
    if let Some(problem) =
        saved_inputs::tasks(store, root, Reader::Day).or_else(|| saved_inputs::goals(store, root))
    {
        return Some(damaged_stop(problem));
    }
    if !log {
        return None;
    }
    if let (DayCommand::Log, Some(day)) = (command, day) {
        if let Some(problem) = inputs::check_damage(store, root, day)
            .or_else(|| inputs::saved_block_damage(store, root, day, false))
        {
            return Some(damaged_stop(problem));
        }
    }
    damaged_loop(store, root).or_else(|| {
        if command == DayCommand::End && day.is_some_and(|d| inputs::day_ended(store, root, d)) {
            return None;
        }
        inputs::signal_damage(store, root).map(damaged_stop)
    })
}

pub(super) use inputs::{promo_time_error, watch_promo_fails};

/// A source failure belongs to its cursor. Check the configuration before any request.
pub(super) enum WatchSource {
    Mail,
    Empty,
    Linked,
    Local,
    Failed(&'static str),
}

pub(super) fn watch_source(store: &Store, root: &Path, source: &str) -> Option<WatchSource> {
    use careerbrew_vault::{atomic::StoreError, pyyaml_read};
    use WatchSource::{Empty, Failed, Local};
    let (file, key) = match source {
        "calendar" => (meetings::FILE, "calendars"),
        "mail" => ("mail.yaml", "accounts"),
        _ => return None,
    };
    let text = match store.read_text(&root.join(file), None, false) {
        Ok(Some(text)) => text,
        Ok(None) => return Some(Empty),
        Err(StoreError::Utf8) => return Some(Failed("UnicodeDecodeError")),
        Err(StoreError::Vault | StoreError::NoKey) => return Some(Failed("VaultError")),
        Err(error) => return Some(Failed(super::unowned::store_error_name(&error))),
    };
    let value = match pyyaml_read::read(&text) {
        Ok(value) => value,
        Err(_) => {
            return Some(Failed(
                pyyaml_read::syntax_error_class(&text).unwrap_or("ValueError"),
            ))
        }
    };
    // Python calls list((saved or {}).get(key, [])), then row.get("kind").
    let filled = |v: &Canon| careerbrew_day::truthy(Some(&careerbrew_setup::value::from_canon(v)));
    if !filled(&value) {
        return Some(Empty);
    }
    if !matches!(value, Canon::Map(_)) {
        return Some(Failed("AttributeError"));
    }
    let Some(items) = super::rust14::get(&value, key) else {
        return Some(Empty);
    };
    let rows = match items {
        Canon::List(rows) => rows,
        Canon::Str(_) | Canon::Map(_) if !filled(items) => return Some(Empty),
        Canon::Str(_) | Canon::Map(_) => return Some(Failed("AttributeError")),
        _ => return Some(Failed("TypeError")),
    };
    if rows.is_empty() {
        return Some(Empty);
    }
    if rows.iter().any(|row| !matches!(row, Canon::Map(_))) {
        return Some(Failed("AttributeError"));
    }
    if source == "mail" {
        return Some(WatchSource::Mail);
    }
    if std::env::var_os("HOME")
        .and_then(|home| meetings::damage::local_problem(store, root, Path::new(&home)))
        .is_some()
    {
        return Some(Failed("ValueError"));
    }
    let mut calendar = Local;
    for row in rows {
        let text = |key| match super::rust14::get(row, key) {
            Some(Canon::Str(value)) => Some(value.as_str()),
            _ => None,
        };
        if meetings::ignored_kind(super::rust14::get(row, "kind")) {
            continue;
        }
        match text("kind") {
            Some("ics") if text("path").is_some_and(|path| !path.is_empty()) => (),
            Some("ics") if text("url").is_some() => calendar = WatchSource::Linked,
            // With neither path nor URL the planner records an ICS KeyError.
            Some("ics") if super::rust14::get(row, "url").is_none() => (),
            // A wrong field type is source damage. Address policy stays in
            // the shared preflight before any calendar command runs.
            Some("graph")
                if text("token").is_some()
                    && matches!(super::rust14::get(row, "api"), None | Some(Canon::Str(_))) =>
            {
                calendar = WatchSource::Linked
            }
            _ => return Some(Failed("ValueError")),
        }
    }
    Some(calendar)
}

impl WatchSource {
    pub(super) fn failure(&self) -> Option<&'static str> {
        match self {
            Self::Failed(class) => Some(*class),
            _ => None,
        }
    }
}

/// Read only the configuration needed before startup or a watcher turn.
/// A failed parse alone is insufficient if the Python-compatible reader succeeds.
pub(super) fn startup_problem(store: &Store, root: &Path) -> Option<Outcome> {
    use careerbrew_vault::{atomic::StoreError, damaged, json_yaml};
    let filled = |v: &Canon| careerbrew_day::truthy(Some(&careerbrew_setup::value::from_canon(v)));
    for (file, key) in [
        ("machine.yaml", "role"),
        ("work/team.yaml", "team"),
        ("settings.yaml", "work_days"),
    ] {
        let (bytes, sealed) = match store.read_record(&root.join(file), false) {
            Ok(Some(record)) => record,
            Err(StoreError::NoKey | StoreError::Vault) => {
                return Some(damaged_stop(damaged::message(
                    file,
                    &format!("item 1, key {key}"),
                    "cannot open the sealed record",
                    "restore the file and its matching key from a backup",
                )));
            }
            _ => continue,
        };
        let stop = |line: usize, wrong: &str| {
            let place = if sealed {
                format!("item 1, key {key}")
            } else {
                format!("line {line}")
            };
            Some(damaged_stop(damaged::message(
                file,
                &place,
                wrong,
                "restore it from a backup",
            )))
        };
        let Ok(text) = std::str::from_utf8(&bytes) else {
            return stop(1, &format!("invalid text in the {key} record"));
        };
        let Ok(saved) =
            json_yaml::yaml_read(text).or_else(|_| careerbrew_vault::pyyaml_read::read(text))
        else {
            let Some(line) = json_yaml::yaml_error_line(text) else {
                continue;
            };
            return stop(
                line.clamp(1, text.lines().count().max(1)),
                &format!("invalid YAML in the {key} record"),
            );
        };
        if !filled(&saved) {
            continue;
        }
        if !matches!(saved, Canon::Map(_)) {
            return stop(1, &format!("expected a mapping for {key}"));
        }
        let Some(value) = super::rust14::get(&saved, key) else {
            continue;
        };
        let wrong = match key {
            "team"
                if filled(value)
                    && !matches!(value, Canon::List(_) | Canon::Str(_) | Canon::Map(_)) =>
            {
                "team must be a list"
            }
            "work_days"
                if matches!(
                    value,
                    Canon::Str(_) | Canon::Bool(_) | Canon::Int(_) | Canon::Float(_) | Canon::Null
                ) =>
            {
                "work_days must be a list of weekday numbers"
            }
            _ => continue,
        };
        return stop(damaged::line_of(text, "yaml", &[key]).unwrap_or(1), wrong);
    }
    None
}

pub(super) fn watch_problem(store: &Store, root: &Path) -> Option<Outcome> {
    // watch_damage::turn already checked tasks and goals.
    // Startup settings take precedence over the focus inputs for this turn.
    startup_problem(store, root)
        .or_else(|| damaged_loop(store, root))
        .or_else(|| {
            let day = wall_day(local_now(root)?);
            inputs::watch_damage(store, root, &day).map(damaged_stop)
        })
}

fn damaged_loop(store: &Store, root: &Path) -> Option<Outcome> {
    use careerbrew_day::saved_inputs::Record;
    let record = Record::read(store, root, "day/loops.json")?;
    let state: serde_json::Value = serde_json::from_str(record.text()).ok()?;
    let rows = state.get("loops")?.as_array()?;
    rows.iter().enumerate().find_map(|(i, row)| {
        let key = careerbrew_workexec::watch::invalid_loop_key(row)?;
        Some(damaged_stop(record.problem(
            "loops",
            i,
            key,
            &format!("invalid {key} field in the loop record"),
            "restore the file from a backup",
        )))
    })
}

fn unread_input(rel: &str) -> String {
    format!("cannot read {rel}; fix it with `careerbrew data edit {rel}` or restore it from a good backup")
}

/// A damaged file that `day next` does not read after hours, in a home with no
/// project source, whose age Python would name first. A file with a second
/// byte-order mark is not damaged: PyYAML may read it (#2175).
pub(super) fn only_the_hours_line(ctx: &Ctx, day: &str) -> bool {
    let Ok(vault) = careerbrew_vault::transfer::Context::from_env() else {
        return false;
    };
    let store = vault.store();
    inputs::python_stops_on(&store, &ctx.root, day, DayCommand::Next, None)
        .is_some_and(|rel| !inputs::stray_mark(&store, &ctx.root, &rel))
        && !ctx.root.join("work/projects.yaml").exists()
}

/// True from the end of work on, when `day next` has nothing to plan.
pub(super) fn after_work_hours(ctx: &Ctx) -> Option<bool> {
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    let cfg = careerbrew_day::loader::day_planning_settings(
        &vault.store(),
        &ctx.root,
        Some(ctx.team_layers()?),
    )?;
    let now = wall_now(ctx)?;
    let end = DayPlan::new(now).day.0 * 86_400_000_000 + cfg.inputs.end_min * 60_000_000;
    Some((end - now).div_euclid(60_000_000) <= 0)
}

/// The shapes the app writes in the files the replan of `changes` plans from
/// (#1995). Python stops, or answers in another way, on other shapes, so those
/// homes stay with it. Call it before the first write. `planner.build` never
/// opens the sessions, inbox, handoff or shown-PM files, so they are not here.
pub(super) fn replan_damage(store: &Store<'_>, root: &Path, day: &str) -> Option<String> {
    inputs::damage(store, root, day, None)
}

pub(super) fn day_inputs_ok(root: &Path, day: &str) -> Option<()> {
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    let store = vault.store();
    // None: no such file. Some(None): Python cannot read it.
    let text = |rel: &str| {
        let path = root.join(rel);
        // Python reads a link to a file not there yet as no file.
        (std::fs::symlink_metadata(&path).is_ok() && !super::rust25::links_to_new_file(&path))
            .then(|| store.read_text(&path, None, false).ok().flatten())
    };
    let json = |rel: &str| {
        text(rel).map(|text| text.and_then(|text| serde_json::from_str::<Value>(&text).ok()))
    };
    let yaml = |rel: &str| {
        text(rel).map(|_| {
            careerbrew_projects::read_yaml(root, rel, Value::Null)
                .ok()
                .filter(Value::is_object)
        })
    };
    let ok = |read: Option<Option<Value>>, check: &dyn Fn(&Value) -> bool| {
        read.is_none_or(|data| data.is_some_and(|data| check(&data)))
    };
    let list_of = |value: Option<&Value>, check: &dyn Fn(&Value) -> bool| {
        value.is_none_or(|value| value.as_array().is_some_and(|rows| rows.iter().all(check)))
    };
    let text_or_absent = |value: Option<&Value>| value.is_none_or(Value::is_string);

    let evidence = |row: &Value| {
        row.is_object()
            && text_or_absent(row.get("title"))
            && row.get("at").is_none_or(|at| {
                at.as_str()
                    .is_some_and(|at| careerbrew_vault::clock::aware_at(at).is_some())
            })
            && list_of(row.get("tags"), &Value::is_string)
    };
    if let Some(body) = text("work/evidence.jsonl") {
        let body = body?;
        for line in body.lines().filter(|line| !line.trim().is_empty()) {
            evidence(&serde_json::from_str(line).ok()?).then_some(())?;
        }
    }
    let task = |task: &Value| {
        task.is_object()
            && list_of(task.get("links"), &|link| {
                link.is_string() || link.get("url").is_some_and(Value::is_string)
            })
    };
    ok(yaml("work/tasks.yaml"), &|data| {
        list_of(data.get("tasks"), &task)
    })
    .then_some(())?;
    ok(yaml("goals.yaml"), &|data| {
        list_of(data.get("long_term"), &Value::is_object)
    })
    .then_some(())?;
    ok(yaml("work/projects.yaml"), &|data| {
        data.get("projects").is_none_or(|projects| {
            projects.as_object().is_some_and(|projects| {
                projects
                    .values()
                    .all(|project| project.get("sources").is_some_and(Value::is_array))
            })
        })
    })
    .then_some(())?;
    ok(json(&format!("day/plan-{day}.json")), &|data| {
        list_of(data.get("schedule"), &|row| {
            let titled = row.get("title").is_some_and(Value::is_string);
            let extra = row
                .get("task")
                .and_then(Value::as_str)
                .is_some_and(|id| id.starts_with("goal:") || id.starts_with("gate:"));
            (titled || (!extra && row.get("title").is_none()))
                && row.get("carry_over").is_none_or(Value::is_boolean)
        })
    })
    .then_some(())?;
    if root.join(careerbrew_projects::checks::FILE).exists() {
        careerbrew_projects::checks::list(root, day.parse().ok()?).ok()?;
    }
    Some(())
}

/// The first lock of a first day end that exists and cannot be opened.
/// Python stops on each after some of its writes, so the end refuses before
/// the first one. None hands over: a link to nowhere, which an open creates.
pub(super) fn blocked_day_lock(root: &Path, day: &str) -> Option<Option<String>> {
    for rel in [
        format!("day/.work-{day}.json.lock"),
        format!("day/.handoff-{day}.json.lock"),
        "work/.sessions.json.lock".to_owned(),
        "day/.loops.json.lock".to_owned(),
    ] {
        // Python opens the loop lock with `a+`, so it must be readable too.
        let path = root.join(&rel);
        if std::fs::symlink_metadata(&path).is_ok()
            && std::fs::OpenOptions::new()
                .read(rel.ends_with(".loops.json.lock"))
                .append(true)
                .open(&path)
                .is_err()
        {
            return std::fs::metadata(&path).is_ok().then_some(Some(rel));
        }
    }
    Some(None)
}

/// How a command uses today's saved plan.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum SavedPlan {
    /// `day plan` builds anew and never reads the one it replaces.
    Unread,
    Read,
    /// The day log builds anew too, but keeps a plan it can use.
    Rebuilt,
}

/// A map that `next_step` can read: each schedule row is a map whose task
/// Python can put in a set.
fn usable_plan(saved: &Canon) -> bool {
    let field = |map: &Canon, name: &str| match map {
        Canon::Map(pairs) => pairs
            .iter()
            .find(|(k, _)| matches!(k, Canon::Str(k) if k == name))
            .map(|(_, v)| v.clone()),
        _ => None,
    };
    matches!(saved, Canon::Map(_))
        && match field(saved, "schedule") {
            None => true,
            // Python walks an empty text or map as no rows.
            Some(Canon::Str(rows)) => rows.is_empty(),
            Some(Canon::Map(rows)) => rows.is_empty(),
            Some(Canon::List(rows)) => rows.iter().all(|row| {
                !matches!(
                    field(row, "task"),
                    None | Some(Canon::List(_) | Canon::Map(_))
                )
            }),
            _ => false,
        }
}

/// Checks that the data folder holds no career data other than
/// `work/tasks.yaml` (only when `allow_tasks`) and the files `extra`
/// accepts (the caller checks those itself); returns today's plan file
/// state, or None to refuse.
#[allow(clippy::too_many_arguments)]
fn home(
    root: &Path,
    day: Day,
    allow_tasks: bool,
    wide: bool,
    reader: Option<DayReader>,
    extra: &dyn Fn(&str) -> bool,
    uses: SavedPlan,
    replan: bool,
    linked_folders: bool,
) -> Option<Home> {
    if !root.exists() {
        return Some(Home {
            plan: Plan::Missing,
            files: Files {
                tasks: false,
                metrics: false,
            },
            questions: Some(Vec::new()),
            study_ends: Vec::new(),
            schedule_rows: Vec::new(),
            block_titles: Vec::new(),
        });
    }
    let mut files = Vec::new();
    let skip_plugins = extra("plugins.lock.json") && root.join("plugins.lock.json").is_file();
    walk(
        root,
        root,
        &mut files,
        skip_plugins,
        replan,
        linked_folders,
        reader.map(|r| (r, day)),
    )?;
    python_reads(root, &files)?;
    let mut kept = false;
    let mut tasks = false;
    let mut metrics = false;
    let mut inbox = false;
    for rel in files {
        // `walk` let in only the links a replan may write.
        let size = std::fs::metadata(root.join(&rel)).ok()?.len();
        // An empty lock file holds no data (`work/feed/.lock`,
        // `.settings.yaml.lock`, `day/.pm-sent-<day>.lock`, ...).
        let empty_lock = size == 0 && rel.ends_with(".lock");
        // The watcher loop's pid files hold no user data (#1498).
        let loop_file = careerbrew_workexec::watch::is_loop_file(&rel);
        if rel.starts_with("logs/") || empty_lock || loop_file || rel == "settings.yaml" {
            continue;
        }
        if rel == "metrics.jsonl" {
            metrics = true;
            continue;
        }
        if super::rust15::planner_ignores(&rel)
            || rel == "day/suggestions.jsonl"
            || (wide && real::UNREAD.contains(&rel.as_str()))
            || run_page_file(&rel)
        {
            continue;
        }
        if rel == "day/inbox.json" {
            inbox = !replan;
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
            continue;
        }
        if super::rust15::day_input(&rel)
            && !reader.is_some_and(|r| r.handled(&rel))
            && !extra(&rel)
        {
            return None;
        }
    }
    let ctx = careerbrew_vault::transfer::Context::from_env().ok()?;
    let questions = if inbox {
        // A watcher rebuild ranks questions after dismissals and signal resets.
        real::questions(&ctx.store(), root, wide || reader == Some(DayReader::Log))
    } else {
        Some(Vec::new())
    };
    let home = Home {
        plan: Plan::Missing,
        files: Files { tasks, metrics },
        questions,
        study_ends: Vec::new(),
        schedule_rows: Vec::new(),
        block_titles: Vec::new(),
    };
    if !kept || uses == SavedPlan::Unread {
        return Some(home);
    }
    read_saved_plan(home, &ctx.store(), root, day, uses, extra)
}

/// A local calendar tells us which row wins. Before a remote read, a later
/// row can only win in a window too short for every earlier row.
fn missing_plan_reason(
    home: &Home,
    planner: &plan::Planner,
    today: &DayPlan,
    pending: bool,
) -> Option<usize> {
    let Plan::Kept(ids, reasons) = &home.plan else {
        return None;
    };
    if reasons.iter().all(Option::is_some) {
        return None;
    }
    let day = today.day.0;
    let mut window = if pending {
        (plan::at(day, 0, planner.inputs.end_min) - today.now).div_euclid(60_000_000)
    } else {
        match planner.moment(day, today.now) {
            plan::Moment::Free(minutes) => minutes,
            _ => return None,
        }
    };
    for (index, id) in ids.iter().enumerate() {
        if home
            .study_ends
            .iter()
            .any(|(task, end)| task == id && *end <= today.now)
        {
            continue;
        }
        let Some((need, uses_reason)) = planner.saved_window(id, day, today.now) else {
            continue;
        };
        if need > window {
            continue;
        }
        if uses_reason && reasons[index].is_none() {
            return Some(home.schedule_rows[index]);
        }
        if !pending {
            break;
        }
        window = need - 1;
    }
    None
}

fn read_saved_plan(
    home: Home,
    store: &Store,
    root: &Path,
    day: Day,
    uses: SavedPlan,
    extra: &dyn Fn(&str) -> bool,
) -> Option<Home> {
    let path = root.join(format!("day/plan-{day}.json"));
    let rebuilt = uses == SavedPlan::Rebuilt;
    let saved = match store.read_json(&path, Canon::Null, false) {
        Ok(saved) => saved,
        Err(careerbrew_vault::atomic::StoreError::Codec(_)) if rebuilt => Canon::Str("?".into()),
        Err(_) => return None,
    };
    // `next_step` builds the plan again when the saved one is empty.
    let empty = !careerbrew_day::truthy(Some(&careerbrew_setup::value::from_canon(&saved)));
    if empty || (rebuilt && !usable_plan(&saved)) {
        return Some(Home {
            plan: if empty { Plan::Missing } else { Plan::Unusable },
            ..home
        });
    }
    let Canon::Map(pairs) = saved else {
        return None;
    };
    let mut ids = Vec::new();
    let mut reasons = Vec::new();
    let mut study_ends = Vec::new();
    let mut schedule_rows = Vec::new();
    let mut block_titles = Vec::new();
    for (key, value) in &pairs {
        if !matches!(key, Canon::Str(k) if k == "schedule") {
            continue;
        }
        let items: &[Canon] = match value {
            Canon::List(items) => items,
            Canon::Map(rows) if rows.is_empty() => &[],
            Canon::Str(rows) if rows.is_empty() => &[],
            _ => return None,
        };
        for (index, item) in items.iter().enumerate() {
            let Canon::Map(fields) = item else {
                return None;
            };
            let get = |name: &str| {
                fields
                    .iter()
                    .find(|(k, _)| matches!(k, Canon::Str(k) if k == name))
                    .map(|(_, v)| v)
            };
            let task = match get("task") {
                Some(Canon::Str(task)) => task,
                // No task has such an id, so `next_step` passes over the row.
                Some(other) if !matches!(other, Canon::List(_) | Canon::Map(_)) => continue,
                _ => return None,
            };
            schedule_rows.push(index);
            reasons.push(get("reason").map(super::rust19levels::py_str));
            if (task.starts_with("goal:") && !extra(GOALS))
                || (task.starts_with("gate:") && !extra(PROJECTS))
            {
                return None;
            }
            if task.starts_with("goal:") {
                // Python treats an absent or unparseable end as a closed block.
                let end = get("end").and_then(|v| study_end(root, &super::rust19levels::py_str(v)));
                study_ends.push((task.clone(), end.unwrap_or(i64::MIN)));
            }
            if task.starts_with("goal:") || task.starts_with("gate:") {
                if let Some(title) = get("title") {
                    let text = if careerbrew_day::inbox::truthy(title) {
                        super::rust19levels::py_str(title)
                    } else {
                        String::new()
                    };
                    block_titles.push((task.clone(), text));
                }
            }
            ids.push(task.clone());
        }
    }
    Some(Home {
        plan: Plan::Kept(ids, reasons),
        study_ends,
        schedule_rows,
        block_titles,
        ..home
    })
}

/// The served views hide business text and use local workflow defaults.
fn hidden_view(ctx: &Ctx) -> Option<bool> {
    if ctx.terminal() || unsupported_knowledge_setting() {
        return Some(false);
    }
    let policy = careerbrew_setup::plugins::effective_policy().ok()?;
    Some(!policy.get("agent_may_read_business")?.as_bool()? && !ctx.team_defaults_present())
}

/// A lock with no entries needs no installed plugin directory. Keep the
/// refusal for a missing installation, unreadable lock or blocked path.
pub(super) fn plugin_folder_missing(ctx: &Ctx) -> bool {
    let folder = ctx.root.join("plugins");
    ctx.plugins_present()
        && !folder.is_dir()
        && (folder.symlink_metadata().is_ok() || ctx.incomplete_feed_plugins())
}

fn ladder_replaced() -> Option<bool> {
    let ladders = careerbrew_career::promo::ladders().ok()?;
    Some(ladders.get("generic-swe")?["origin"].as_str()? != "base")
}

/// None when a plugin replaces the `generic-swe` ladder: Python then ranks
/// and grades with the plugin's.
fn own_ladder(ctx: &Ctx) -> Option<()> {
    if !ctx.plugins_present() {
        return Some(());
    }
    (!ladder_replaced()?).then_some(())
}

/// These files are inputs to redaction and policy, not the planner.
pub(super) fn output_terms_file(rel: &str) -> bool {
    matches!(
        rel,
        "profile.yaml" | "sensitive-terms.txt" | "plugins.lock.json"
    ) || super::rust15::ladder_file(rel)
}

/// The `calendar.error` row of each note `calendar.events_for` added.
pub(super) fn calendar_note_events<'a>(ctx: &Ctx, notes: impl IntoIterator<Item = &'a str>) {
    for note in notes {
        let failed = if note == meetings::RECONNECT {
            Some(("graph", "ReconnectNeeded"))
        } else {
            meetings::damage::event_fields(note)
        };
        if let Some((kind, error)) = failed {
            if error == "ReconnectNeeded" && meetings::sign_in_expired() {
                emit(
                    ctx,
                    "connector.reconnect",
                    &[
                        ("source_kind", F::S("outlook")),
                        ("status", F::S("expired")),
                    ],
                );
            }
            if error == "MissingSecretError" {
                let store = meetings::missing_secret_store();
                emit(ctx, "secret.missing", &[("source_kind", F::S(store))]);
            }
            emit(
                ctx,
                "calendar.error",
                &[
                    ("error", F::S(&error.to_ascii_lowercase())),
                    ("source_kind", F::S(kind)),
                ],
            );
        }
    }
}

fn calendar_errors_on(
    ctx: &Ctx,
    calendar: &meetings::Calendar,
    days: impl IntoIterator<Item = i64>,
) {
    for day in days {
        calendar_note_events(ctx, calendar.errors_on(day).iter().map(String::as_str));
    }
}

/// A plan built from the task list, and how its run prints.
pub(super) struct TaskPlan {
    pub(super) day: String,
    pub(super) record: Canon,
    pub(super) tasks: usize,
    /// True when the terminal or plugin policy allows task titles.
    pub(super) titles: bool,
    /// The run writes a run page (`run_pages`, on by default).
    pub(super) pages: bool,
}

/// A standalone plan uses all work hours on a date other than today.
pub(super) fn task_plan(ctx: &Ctx, date: Option<&str>) -> Option<TaskPlan> {
    build_task_plan(
        ctx,
        date,
        &|rel| super::rust15::other_record(&ctx.root, rel) || super::rust15::used_day_file(rel),
        PlanUse::Standalone,
    )
}

#[derive(Clone, Copy)]
enum PlanUse<'a> {
    Standalone,
    Replan,
    CheckWatch,
    Watch(Option<&'a meetings::Calendar>),
}

/// Preflight only. A watcher must not resolve secrets or fetch links here.
pub(super) fn task_plan_with(
    ctx: &Ctx,
    date: Option<&str>,
    also: &dyn Fn(&str) -> bool,
) -> Option<TaskPlan> {
    build_task_plan(ctx, date, also, PlanUse::CheckWatch)
}

pub(super) fn watch_plan(
    ctx: &Ctx,
    date: &str,
    also: &dyn Fn(&str) -> bool,
    snapshot: Option<&meetings::Calendar>,
) -> Option<TaskPlan> {
    build_task_plan(ctx, Some(date), also, PlanUse::Watch(snapshot))
}

/// Today's plan for the replan of `changes`: it takes linked outputs and
/// reads no inbox.
pub(super) fn replan_task_plan(ctx: &Ctx, also: &dyn Fn(&str) -> bool) -> Option<TaskPlan> {
    build_task_plan(ctx, None, also, PlanUse::Replan)
}

fn build_task_plan(
    ctx: &Ctx,
    date: Option<&str>,
    also: &dyn Fn(&str) -> bool,
    usage: PlanUse<'_>,
) -> Option<TaskPlan> {
    let titles = ctx.business_visibility()?;
    let readable = if titles {
        super::unowned::utf8_stdout() && !unsupported_knowledge_setting()
    } else {
        planner_hidden(ctx)?
    };
    if !readable {
        return None;
    }
    let context = careerbrew_vault::transfer::Context::from_env().ok()?;
    let store = context.store();
    let root = &ctx.root;
    let pages = match careerbrew_projects::read_yaml(root, "settings.yaml", serde_json::Value::Null)
        .ok()?
        .get("run_pages")
    {
        None => true,
        Some(serde_json::Value::Bool(on)) => *on,
        Some(_) => return None,
    };
    let cfg =
        careerbrew_day::loader::day_planning_settings(&store, root, Some(ctx.team_layers()?))?;
    let now = local_now(root)?;
    let mut clock = DayPlan::new(now);
    if let Some(date) = date.filter(|date| !date.is_empty()) {
        let day = chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d").ok()?;
        if day.to_string() != date {
            return None;
        }
        let requested = DayPlan::new(day.and_hms_opt(0, 0, 0)?.and_utc().timestamp_micros());
        // A pin's offset must also hold on the requested day.
        let pin = careerbrew_vault::clock::read().unwrap_or_default();
        let offset = pin.get(pin.len().saturating_sub(6)..).unwrap_or_default();
        if offset.starts_with(['+', '-']) && offset.contains(':') {
            let noon = format!("{date}T12:00{offset}");
            careerbrew_day::loader::local_now(Some(&noon), careerbrew_tutor::local_zone(root))?;
        }
        if requested.day != clock.day {
            clock = requested;
        }
    }
    // Standalone plans do not print project source freshness warnings.
    clock.next_step = false;
    // Python prints any true `due` and counts a day for every ISO form.
    clock.python_due = true;
    clock.days = 1;
    clock.remote_calendars = true;
    clock.refresh_outlook = true;
    if matches!(usage, PlanUse::CheckWatch) {
        clock.calendar_read = meetings::CalendarRead::Check;
    } else if let PlanUse::Watch(snapshot) = usage {
        clock.calendar_snapshot = snapshot.cloned();
        clock.calendar_read = meetings::CalendarRead::WatchPlan;
    }
    let home = home(
        root,
        clock.day,
        true,
        true,
        (!matches!(usage, PlanUse::Replan)).then_some(DayReader::Plan),
        &|rel| {
            rel == ".plaintext"
                || rel == PROJECTS
                || rel == GOALS
                || rel == meetings::FILE
                || matches!(
                    rel,
                    "work/sources.yaml"
                        | "work/connectors.yaml"
                        // Written when an Outlook sign-in expires.
                        | "work/outlook-auth.json"
                        | "work/feed/events.jsonl"
                        | "work/feed/originals.jsonl"
                )
                || planner_records(rel)
                || output_terms_file(rel)
                || rel == format!("day/{0}.jsonl", clock.day)
                || also(rel)
        },
        SavedPlan::Unread,
        matches!(usage, PlanUse::Replan),
        false,
    )?;
    let planner = planner(ctx, &store, &clock, &home, cfg.inputs, false)?;
    let day = clock.day.0;
    let built = planner.build(day, clock.now);
    // The standalone CLI redacts the entire answer with Said::One.
    if !matches!(usage, PlanUse::Standalone)
        && planner.tasks.iter().any(|task| task.id.contains('\n'))
        && !ctx.say_terms()?.is_empty()
    {
        return None;
    }
    let record = planner.plan_canon(day, &built, &|wall| plan_time(root, wall))?;
    if matches!(usage, PlanUse::Watch(_)) {
        calendar_errors_on(ctx, &planner.inputs.calendar, [day]);
    }
    Some(TaskPlan {
        day: clock.day.to_string(),
        record,
        tasks: built.len(),
        titles,
        pages,
    })
}

/// Use the local instant for work hours without changing the pin's date.
pub(super) fn wall_now(ctx: &Ctx) -> Option<i64> {
    let Some(at) = careerbrew_vault::clock::aware() else {
        return local_now(&ctx.root);
    };
    let local = at
        .with_timezone(&careerbrew_tutor::local_zone(&ctx.root))
        .naive_local();
    (local.date() == at.date_naive()).then(|| local.and_utc().timestamp_micros())
}

/// The planner's day of a `wall_now` instant.
pub(super) fn wall_day(wall: i64) -> String {
    DayPlan::new(wall).day.to_string()
}

/// `day/<prefix><YYYY-MM-DD>.json`.
fn dated(rel: &str, prefix: &str) -> bool {
    rel.strip_prefix(prefix)
        .and_then(|name| name.strip_suffix(".json"))
        .is_some_and(|day| day.len() == 10 && plan::due_days(day, 0).is_some())
}

/// Stores whose content does not change what `work.focus`, `day.pm-grade`
/// and `day.send` answer. Python never opens most of them. A goal makes it
/// read the exercise records under `tutor/`, and a job-search goal with a
/// saved job-switch plan reads `jobs/search.json`: `python_reads` hands over
/// when one of these is damaged (#1995).
fn unread_record(rel: &str) -> bool {
    // The planner applies the corporate study rule itself. Validate the role
    // for both the short and the saved PM draft.
    if rel == "machine.yaml" {
        return careerbrew_setup::machine::role()
            .is_ok_and(|role| matches!(role.as_str(), "personal" | "corporate"));
    }
    super::rust15::BOARD_FILES.contains(&rel) || matches!(
        rel,
        "day/work-history.json"
            | "growth/days.jsonl"
            | "jobs/search.json"
            | "work/agents/events.jsonl"
            | "work/update-success.json"
            | "work/team.yaml"
    ) || dated(rel, "day/handoff-")
        // Python never opens a sync copy of a handoff file here.
        || super::rust15::handoff_copy(rel)
        || ["indie/", "learn/", "library/", "teach/", "tutor/"]
            .iter()
            .any(|folder| rel.starts_with(folder))
}

/// PM updates use sessions and open questions to mark promises as covered.
/// The input check reports damaged records before this file filter runs.
fn session_record(ctx: &Ctx, rel: &str) -> bool {
    if rel == "work/sessions.json" {
        return super::rust15::sessions_ok(&ctx.root);
    }
    // The PM input check reads the question window oldest first. Other
    // dated work records do not participate in this update.
    dated(rel, "day/work-")
}

/// Saved records that do not participate in planning or picking a next task.
fn planner_records(relative: &str) -> bool {
    matches!(relative, "work/evidence.jsonl" | "day/loops.json")
        || super::rust15::handoff_copy(relative)
        || relative
            .strip_prefix("day/handoff-")
            .and_then(|name| name.strip_suffix(".json"))
            .is_some_and(|day| day.len() == 10 && plan::due_days(day, 0).is_some())
}

/// A suggestion the watcher may repeat: `planner.next_step`'s kind, task,
/// title and words, and the row `log_suggestion` keeps.
pub(super) struct Nudge {
    pub(super) kind: &'static str,
    pub(super) task: String,
    pub(super) title: String,
    pub(super) text: String,
    pub(super) row: Option<Canon>,
}

struct NextHint {
    kind: &'static str,
    text: String,
    title: String,
    why: &'static str,
}

fn next_without_task(
    ctx: &Ctx,
    planner: &plan::Planner,
    today: &DayPlan,
    window: i64,
    show: bool,
) -> Option<Result<NextHint, Outcome>> {
    use careerbrew_day::results;
    use careerbrew_feed::feed;
    let day = today.day.to_string().parse().ok()?;
    let rel = results::relative(day);
    let path = ctx.root.join(&rel);
    if path.is_symlink() {
        return super::rust15::linked_input();
    }
    if path.is_dir() {
        return None;
    }
    let Ok(results) = results::load(&ctx.root, day) else {
        return Some(Err(super::rust15::unread_record(&rel)));
    };
    let shipped = results.iter().any(|row| {
        matches!(
            row["kind"].as_str(),
            Some("commit" | "pr" | "jira" | "github")
        )
    });
    if shipped && !results.iter().any(|row| row["kind"] == "note") {
        return Some(Ok(NextHint {
            kind: "log",
            text: "You shipped work today with no note yet: record the impact with `careerbrew work note`.".into(),
            title: String::new(),
            why: "Shipped work with no note is evidence your promotion case will miss.",
        }));
    }
    let now = careerbrew_teacher::now_local(&ctx.root);
    let work_end = planner.inputs.end_min * 60_000_000;
    let wall = today.now.rem_euclid(86_400_000_000);
    let available = window.min((work_end - wall).div_euclid(60_000_000));
    if available >= 5 {
        let rel = "work/feed/events.jsonl";
        if ctx.root.join(rel).is_symlink() {
            return super::rust15::linked_input();
        }
        let Ok(rows) = feed::load(&ctx.root) else {
            return Some(Err(super::rust15::unread_record(rel)));
        };
        let best = feed::open_asks_ranked(&rows, false, &planner.inputs.project_priority)
            .into_iter()
            .filter_map(|row| {
                let review = matches!(
                    row["kind"].as_str(),
                    Some("review" | "review-request" | "review_request")
                );
                let minutes = if review { 10 } else { 5 };
                let title = row["title"].as_str()?.to_owned();
                let id = row["id"].as_str()?.to_owned();
                let url = row["url"].as_str()?;
                let at = careerbrew_workexec::parse_iso(row["at"].as_str()?)?;
                let careerbrew_workexec::Stamp::Aware(at) = at else {
                    return None;
                };
                if minutes > available
                    || title.trim().is_empty()
                    || id.is_empty()
                    || at > now
                    || url.contains('\\')
                    || url
                        .chars()
                        .any(|c| c.is_whitespace() || !careerbrew_policy::text::is_printable(c))
                    || careerbrew_sources::http::parse_url(url).is_err()
                {
                    return None;
                }
                Some((at, id, minutes, title, review))
            })
            .min_by(|a, b| (&a.0, &a.1).cmp(&(&b.0, &b.1)));
        if let Some((_, _, minutes, title, review)) = best {
            if show && title.contains(['\n', '\r']) && !ctx.say_terms()?.is_empty() {
                return None;
            }
            let action = if review {
                "Start reviewing this request"
            } else {
                "Read and respond to this ask"
            };
            return Some(Ok(NextHint {
                kind: "feed",
                text: format!("{action} ({minutes} min)."),
                title: if show { title } else { String::new() },
                why: "Next step from your plan and calendar.",
            }));
        }
    }
    Some(Ok(NextHint {
        kind: "small",
        text: format!("{window} min free and nothing fits: review a PR or clear your inbox."),
        title: String::new(),
        why:
            "No planned task fits the free window; small tasks use it without breaking focus later.",
    }))
}

pub(super) fn task_next(ctx: &Ctx) -> Option<Outcome> {
    let used = |rel: &str| {
        super::rust15::other_record(&ctx.root, rel) || super::rust15::used_day_file(rel)
    };
    let (outcome, nudge) = next_step(ctx, &used, meetings::CalendarRead::Plan, false, None)?;
    if let Some(row) = nudge.and_then(|nudge| nudge.row) {
        let context = careerbrew_vault::transfer::Context::from_env().ok()?;
        if context
            .store()
            .append_jsonl(&ctx.root.join("day/suggestions.jsonl"), &[row])
            .is_err()
        {
            return suggestion_failed();
        }
    }
    Some(outcome)
}

fn suggestion_failed() -> Option<Outcome> {
    Some(super::rust16::out(
        "error: could not save the suggestion (breaks US-24)\n".into(),
        1,
    ))
}

/// `planner.next_step` with the plan it saves, as `day next` words it, and
/// the suggestion it found. `also`: files the caller checks itself.
/// The watcher's calendar preflight checks the home without writing.
pub(super) fn next_step(
    ctx: &Ctx,
    also: &dyn Fn(&str) -> bool,
    mode: meetings::CalendarRead,
    promo_failed: bool,
    snapshot: Option<&meetings::Calendar>,
) -> Option<(Outcome, Option<Nudge>)> {
    let show = ctx.business_visibility()?;
    if (show && !super::unowned::utf8_stdout()) || unsupported_knowledge_setting() {
        return None;
    }
    let context = careerbrew_vault::transfer::Context::from_env().ok()?;
    let store = context.store();
    let plan_path = ctx.root.join("day/plan.json");
    // Refusal must leave a fresh home without a day folder. Lock an existing
    // folder before reading its plan, or create it when the plan is ready.
    let mut lock = match std::fs::symlink_metadata(ctx.root.join("day")) {
        Ok(meta) if meta.is_dir() => Some(careerbrew_vault::lock::acquire_parent(&plan_path).ok()?),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        _ => return None,
    };
    let settings = if snapshot.is_none() && mode != meetings::CalendarRead::Check && lock.is_some()
    {
        meetings::SubscriptionSettings::capture(&store, &ctx.root)?
    } else {
        None
    };
    let cfg =
        careerbrew_day::loader::day_planning_settings(&store, &ctx.root, Some(ctx.team_layers()?))?;
    let mut today = DayPlan::new(wall_now(ctx)?);
    today.days = 1;
    today.calendar_snapshot = snapshot.cloned();
    today.remote_calendars = true;
    today.refresh_outlook = true;
    let write = mode != meetings::CalendarRead::Check;
    today.calendar_read = mode;
    today.python_due = true;
    let result_file = format!("day/{}.jsonl", today.day);
    let read_home = || {
        home(
            &ctx.root,
            today.day,
            true,
            true,
            Some(DayReader::Next),
            &|rel| {
                rel == ".plaintext"
                    || rel == PROJECTS
                    || rel == GOALS
                    || rel == meetings::FILE
                    || rel == result_file
                    || matches!(
                        rel,
                        "work/sources.yaml"
                        | "work/connectors.yaml"
                        // Written when an Outlook sign-in expires.
                        | "work/outlook-auth.json"
                        | "work/feed/events.jsonl"
                        | "work/feed/originals.jsonl"
                    )
                    || planner_records(rel)
                    || output_terms_file(rel)
                    || also(rel)
            },
            SavedPlan::Read,
            false,
            false,
        )
    };
    let mut home = read_home()?;
    if let Some(settings) = settings {
        drop(lock.take());
        let calendar = careerbrew_day::loader::subscription_calendar(
            &ctx.root,
            &store,
            &today,
            home.files,
            &cfg.inputs,
        )?;
        if !std::fs::symlink_metadata(ctx.root.join("day"))
            .ok()?
            .is_dir()
        {
            return None;
        }
        lock = Some(careerbrew_vault::lock::acquire_parent(&plan_path).ok()?);
        settings.unchanged(&store, &ctx.root)?;
        // A writer may have saved today's plan while the GET was in flight.
        home = read_home()?;
        today.calendar_snapshot = Some(calendar);
    }
    let (planner, sources) = planner_with_sources(ctx, &store, &today, &home, cfg.inputs, false)?;
    let parts = focus_parts(&ctx.root, &planner, &today, &home)?;
    let warnings = daylog::stale_warnings(
        ctx,
        sources.as_ref(),
        careerbrew_teacher::now_local(&ctx.root),
        &ctx.say_terms()?,
    )?;
    let report = |line: String| super::rust16::out(warnings + &line, 0);
    let noted = || {
        if write {
            calendar_errors_on(ctx, &planner.inputs.calendar, [today.day.0]);
        }
    };
    let window = match planner.moment(today.day.0, today.now) {
        plan::Moment::Away => {
            noted();
            return Some((report(format!("next: {}\n", plan::AWAY)), None));
        }
        plan::Moment::Meeting => {
            noted();
            let line = "next: You are in a meeting. Afterwards, log any decision with `careerbrew work note`.\n";
            return Some((report(line.into()), None));
        }
        plan::Moment::Prepare(minutes) => {
            noted();
            let text = format!("Meeting in {minutes} min: skim its agenda and write one question.");
            let outcome = report(format!("next: {text}\n"));
            let nudge = Nudge {
                kind: "prepare",
                task: String::new(),
                title: String::new(),
                text,
                row: None,
            };
            return Some((outcome, Some(nudge)));
        }
        plan::Moment::Free(window) => window,
    };
    if window <= 0 {
        noted();
        let line = "next: Work hours are over. Run `careerbrew day results` to review the day.\n";
        return Some((report(line.into()), None));
    }
    // Meeting and after-hours suggestions precede promotion scoring.
    if promo_failed {
        noted();
        return Some((report(String::new()), None));
    }
    let failure = || suggestion_failed().map(|outcome| (outcome, None));
    let save_plan = || {
        if !write {
            return Some(());
        }
        noted();
        if let Some((record, count)) = &parts.kept {
            let path = ctx.root.join(format!("day/plan-{}.json", today.day));
            let _new_lock = if lock.is_none() {
                let lock = careerbrew_vault::lock::acquire_parent(&path).ok()?;
                // Another writer may have created the day while we validated it.
                if std::fs::symlink_metadata(&path).is_ok() {
                    return None;
                }
                Some(lock)
            } else {
                None
            };
            let day = today.day.to_string();
            let record = careerbrew_projects::checks::add_to_plan(record.clone(), &ctx.root, &day)?;
            store.write_json_if_changed(&path, &record).ok()?;
            noted();
            plan_event(ctx, planner.inputs.calendar.day(today.day.0).len(), *count);
        }
        Some(())
    };
    let Some(next) = parts.now_task else {
        let hint = match next_without_task(ctx, &planner, &today, window, show)? {
            Ok(hint) => hint,
            Err(stop) => return Some((stop, None)),
        };
        let title = if hint.title.is_empty() {
            String::new()
        } else {
            format!(" — {}", hint.title)
        };
        let line = format!("next: {}{title}\n", hint.text);
        if save_plan().is_none() {
            return failure();
        }
        let nudge = (hint.kind == "log").then(|| Nudge {
            kind: "log",
            task: String::new(),
            title: hint.title,
            text: hint.text,
            row: None,
        });
        return Some((report(line), nudge));
    };
    let (id, text, reason, title, kind) = if let plan::NextTask::Gate { index, free } = next {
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
        let title = if show && matches!(home.plan, Plan::Kept(..)) {
            home.block_titles
                .iter()
                .find(|(id, _)| *id == gate.id)?
                .1
                .as_str()
        } else {
            &gate.title
        };
        (gate.id.as_str(), text, reason, title, Some(kind))
    } else {
        let ranked = &planner.ranked[next.task()?];
        let task = &planner.tasks[ranked.task];
        let id = task.id.as_str();
        let fallback = matches!(next, plan::NextTask::Fallback(_));
        let reason = if fallback || matches!(next, plan::NextTask::Urgent(_)) {
            planner.reason(ranked)
        } else {
            match &home.plan {
                Plan::Kept(ids, reasons) => {
                    let position = ids.iter().position(|task| task == id)?;
                    let saved = reasons.get(position)?.as_ref()?;
                    if saved.contains("closes promotion gap ;") {
                        planner.reason(ranked)
                    } else {
                        saved.clone()
                    }
                }
                Plan::Missing | Plan::Unusable => {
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
        let text = if fallback {
            format!("{window} min free: {id} fits.")
        } else {
            format!("Work on {id} now ({window} min free).")
        };
        (id, text, reason, task.title.as_str(), None)
    };
    let nudge_title = title.to_owned();
    // Only the standalone CLI passes the entire answer through Said::One.
    let title = if show { title } else { "" };
    if !matches!(mode, meetings::CalendarRead::Plan)
        && [id, &reason, title]
            .iter()
            .any(|text| text.contains(['\n', '\r']))
        && !ctx.say_terms()?.is_empty()
    {
        return None;
    }
    let mut line = if title.is_empty() {
        format!("next: {text}\n")
    } else {
        format!("next: {text} — {title}\n")
    };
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
    let nudge = Nudge {
        kind: kind.unwrap_or("task"),
        task: id.to_owned(),
        title: nudge_title,
        text,
        // `log_suggestion` keeps task and gate suggestions only.
        row: (kind != Some("study")).then_some(Canon::Map(row)),
    };
    if save_plan().is_none() {
        return failure();
    }
    Some((report(line), Some(nudge)))
}

pub(super) fn rebuild_log(
    ctx: &Ctx,
    requested: Option<chrono::NaiveDate>,
    show: bool,
    terms: &[String],
) -> Option<(String, bool)> {
    let wall = wall_now(ctx)?;
    let day = requested.map_or_else(|| DayPlan::new(wall).day.to_string(), |day| day.to_string());
    let context = careerbrew_vault::transfer::Context::from_env().ok()?;
    if let Some(record) = daylog::invalid_log_record(&context.store(), &ctx.root, &day) {
        return Some((
            super::say_text(
                &format!("error: cannot read {record}; restore it from a good backup before rebuilding (breaks US-59)"),
                terms,
            ),
            false,
        ));
    }
    let (store, command) = (context.store(), DayCommand::Log);
    let days = work_days(ctx, &store);
    if let Some(rel) = inputs::python_stops_on(&store, &ctx.root, &day, command, days) {
        if inputs::python_may_skip(&store, &ctx.root, &day, &rel, command, days) {
            return None;
        }
        let line = format!("error: {} (breaks US-59)", unread_input(&rel));
        return Some((super::say_text(&line, terms), false));
    }
    let used = |rel: &str| {
        super::rust15::other_record(&ctx.root, rel) || super::rust15::used_day_file(rel)
    };
    let Some((saved, ())) = daylog::save_log(ctx, wall, requested, &used)? else {
        return Some((String::new(), false));
    };
    if saved.kept {
        let line = if show {
            super::say_text(&saved.text, terms)
        } else {
            String::new()
        };
        return Some((line, true));
    }
    let built = &saved.day;
    let count = |key: &str| built[key].as_array().map_or(0, Vec::len);
    let tomorrow = built["tomorrow"].as_str().unwrap_or_default();
    let mut line = super::say_text(
        &format!(
            "log for {day}: {} done, {} planned for {tomorrow}, {} blocker(s), {} question(s)",
            daylog::done_count(built),
            count("planned"),
            count("blockers"),
            count("questions")
        ),
        terms,
    );
    if show {
        line.push_str(&super::say_text(&saved.text, terms));
    }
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
        Plan::Missing | Plan::Unusable => None,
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
#[allow(clippy::too_many_arguments)]
fn focus_writes(
    ctx: &Ctx,
    store: &Store,
    day_plan: &DayPlan,
    calendar: &meetings::Calendar,
    parts: &focus::Build,
    day_locked: bool,
    today_row: bool,
    why: &mut &'static str,
) -> Option<()> {
    let day = day_plan.day.0;
    let meetings = calendar.day(day).len();
    // `next_step` reads the day, and again when it builds a plan.
    // The write comes first: a failed one must leave no row.
    if let Some((canon, _)) = &parts.kept {
        let path = ctx.root.join(format!("day/plan-{}.json", day_plan.day));
        let _lock = if day_locked {
            None
        } else {
            Some(
                careerbrew_vault::lock::acquire_parent(&path)
                    .map_err(|error| *why = crate::steps::unowned::os_error_name(&error))
                    .ok()?,
            )
        };
        let current = store
            .read_json(&path, Canon::Null, false)
            .map_err(|error| *why = crate::steps::unowned::store_error_name(&error))
            .ok()?;
        // Missing, or an empty value that `next_step` builds over.
        if !careerbrew_day::truthy(Some(&careerbrew_setup::value::from_canon(&current))) {
            let day = day_plan.day.to_string();
            let canon = careerbrew_projects::checks::add_to_plan(canon.clone(), &ctx.root, &day)?;
            store
                .write_json_if_changed(&path, &canon)
                .map_err(|error| *why = crate::steps::unowned::store_error_name(&error))
                .ok()?;
        } else if !careerbrew_day::planner::same_plan(&current, canon)? {
            // Another session saved different work while this run built its report.
            return None;
        }
    }
    calendar_errors_on(ctx, calendar, [day]);
    if let Some((_, n)) = &parts.kept {
        calendar_errors_on(ctx, calendar, [day]);
        plan_event(ctx, meetings, *n);
    }
    if today_row {
        calendar_errors_on(ctx, calendar, [day]);
        plan_event(ctx, meetings, parts.today_n);
    }
    Some(())
}

/// `work focus`: `focus.build` over the native planner, then each horizon's
/// top title and why for the owner, else its ref and never its title.
/// Everything is computed before the first write, so a refusal leaves
/// nothing behind.
fn focus_tasks(
    ctx: &Ctx,
    store: &Store,
    day_plan: &DayPlan,
    home: &Home,
    planner: &plan::Planner,
    terms: &[String],
    owner: bool,
) -> Option<Outcome> {
    let parts = focus_parts(&ctx.root, planner, day_plan, home)?;
    let hint = match planner.moment(day_plan.day.0, day_plan.now) {
        plan::Moment::Free(window) if window > 0 && parts.now_task.is_none() => {
            let hint = match next_without_task(ctx, planner, day_plan, window, owner)? {
                Ok(hint) => hint,
                Err(stop) => return Some(stop),
            };
            let text = hint.text.trim_end_matches('.');
            let title = if hint.title.is_empty() {
                text.to_owned()
            } else {
                format!("{text}: {}", hint.title)
            };
            owner.then(|| (title, hint.why.to_owned()))
        }
        _ => None,
    };

    let id = |ri: usize| planner.tasks[planner.ranked[ri].task].id.clone();
    let now = parts.now_task.map(|next| match next {
        plan::NextTask::Gate { index, .. } => planner.gates(day_plan.day.0)[index].id.clone(),
        plan::NextTask::Planned(ri) | plan::NextTask::Urgent(ri) | plan::NextTask::Fallback(ri) => {
            id(ri)
        }
    });
    let week = parts.week_first.as_ref().map(|(id, _)| id.clone());
    let month = parts.month_first.map(id);
    // Each line is one `say` text; `said` redacts them at the end. A legacy task
    // id, or a gate id with a project's name, can span lines.
    let spans = [&now, &parts.today_first, &week, &month]
        .into_iter()
        .flatten()
        .any(|ref_| ref_.contains('\n'));
    if spans && !owner && !terms.is_empty() {
        return None;
    }
    let say = |text: &str| format!("{text}\n");
    let mut out = say(&format!(
        "Right now: {}",
        now.unwrap_or_else(|| "see the web app".to_string())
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
        week,
        "Nothing beyond today fits this week: add tasks with due dates.",
    );
    line(
        "This month",
        month,
        "No task is due within 31 days or bigger than a day.",
    );
    let [quarter_empty, year_empty, company_empty] = shown::ladder_empty(&ctx.root, planner)?;
    let quarter = parts.quarter_first.as_ref().map(|(id, _)| id.clone());
    line("This quarter", quarter, &quarter_empty);
    line("This year", parts.year_first.clone(), &year_empty);
    line("This company", parts.company_first.clone(), &company_empty);

    // The owner's lines are one `say` text each, redacted whole.
    if owner {
        out = String::new();
        for h in shown::horizons(&ctx.root, planner, day_plan, home, &parts, hint)? {
            match h.item {
                Some((title, why)) => {
                    out.push_str(&super::say_text(&format!("{}: {title}", h.label), terms));
                    out.push_str(&super::say_text(&format!("  why: {why}"), terms));
                }
                None => {
                    let line = format!("{}: nothing yet. {}", h.label, h.empty);
                    out.push_str(&super::say_text(&line, terms));
                }
            }
        }
    }

    // No workday at all refuses, before a write.
    let reads = week_reads(planner, day_plan)?;
    if focus_writes(
        ctx,
        store,
        day_plan,
        &planner.inputs.calendar,
        &parts,
        false,
        true,
        &mut "",
    )
    .is_none()
    {
        return Some(super::rust16::fail(
            "could not save the focus plan",
            "US-24",
        ));
    }
    calendar_errors_on(ctx, &planner.inputs.calendar, reads);
    for repair in careerbrew_day::page::week_repairs(&planner.inputs.calendar, day_plan.day.0, 7) {
        if owner {
            out.push_str(&super::say_text(&repair, terms));
        } else {
            out.push_str(&say(&repair));
        }
    }
    emit(
        ctx,
        "work.focus",
        &[("horizons", F::I(horizons)), ("status", F::S("ok"))],
    );
    let out = done(out, 0, true);
    if owner {
        return Some(out);
    }
    super::said(out, terms, super::Said::Lines)
}

/// The calendar days `focus.build` reads after `focus_writes`: the week plan
/// reads seven, and `tomorrow` plans again only when the next workday is a
/// week away. None with no workday at all.
fn week_reads(planner: &plan::Planner, day_plan: &DayPlan) -> Option<impl Iterator<Item = i64>> {
    let day = day_plan.day.0;
    let ahead = (1..8).find(|n| planner.inputs.workday(day + n))?;
    let again = if ahead < 7 { 0 } else { ahead + 1 };
    Some((day..day + 7).chain(day..day + again))
}

/// A folder with a record's file name. Python stops when it reads it.
pub(super) fn folder_as_record(dir: &Path) -> bool {
    // The day log has its own refusal for a saved log it cannot read.
    let day_log = dir
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.starts_with("log-") && name.ends_with(".md"));
    !day_log
        && matches!(
            dir.extension().and_then(|ext| ext.to_str()),
            Some("json" | "jsonl" | "yaml" | "md" | "txt")
        )
}

/// Every regular file in the folders with day input (`day_folder`), relative
/// to `root`; None on a link in the place of an input or an unreadable folder.
/// A linked `settings.yaml` is followed. With `linked_folders`, `work` and `day` may
/// link to a folder that does not hold the data root.
fn walk(
    root: &Path,
    dir: &Path,
    out: &mut Vec<String>,
    skip_plugins: bool,
    replan: bool,
    linked_folders: bool,
    reader: Option<(DayReader, Day)>,
) -> Option<()> {
    for entry in std::fs::read_dir(dir).ok()? {
        let path = entry.ok()?.path();
        let rel = path.strip_prefix(root).ok()?.to_str()?;
        if super::rust15::day_input(rel)
            && reader.is_some_and(|(r, _)| !r.reads(rel) || r.deferred(rel))
        {
            continue;
        }
        // Another writer's temp file holds no data yet, and may be gone next.
        if path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(careerbrew_vault::atomic::is_tmp_name)
        {
            continue;
        }
        let mut meta = std::fs::symlink_metadata(&path).ok()?;
        if meta.is_symlink() {
            let rel = path.strip_prefix(root).ok()?.to_str()?;
            if !super::rust15::day_input(rel) && !super::rust15::day_folder(rel, &path) {
                continue;
            }
            if let Some((r, day)) = reader {
                if super::rust15::day_input(rel)
                    && !r.opens_link(root, rel, day.to_string().parse().ok()?)
                {
                    continue;
                }
            }
            let settings = rel == "settings.yaml" && path.is_file();
            let kept = linked_folders
                && matches!(rel, "work" | "day")
                && path.is_dir()
                && !root
                    .canonicalize()
                    .ok()?
                    .starts_with(path.canonicalize().ok()?);
            if settings || kept || (replan && super::rust16::linked_output(rel)) {
                // Python reads a link to a file not there yet as no file.
                if super::rust25::links_to_new_file(&path) {
                    continue;
                }
                meta = std::fs::metadata(&path).ok()?;
            }
        }
        if meta.is_dir() {
            let rel = path.strip_prefix(root).ok()?.to_str()?;
            if super::rust15::day_input(rel) && folder_as_record(&path) {
                // A folder as the loop record is judged like a cut one: the
                // caller's filter takes it or refuses it.
                if rel != "day/loops.json" {
                    return crate::handover::watch_blame("data file or folder is a link");
                }
                out.push(rel.to_string());
            }
            if super::rust15::day_folder(rel, &path) && (!skip_plugins || rel != "plugins") {
                walk(
                    root,
                    &path,
                    out,
                    skip_plugins,
                    replan,
                    linked_folders,
                    reader,
                )?;
            }
        } else if meta.is_file() {
            out.push(path.strip_prefix(root).ok()?.to_str()?.to_string());
        } else if meta.is_symlink() {
            return super::rust15::linked_input();
        } else {
            return None;
        }
    }
    Some(())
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

/// The `work.ladder_grade` row of the saved day's grade. A target that the
/// ladders do not have gives no grade and no row, as in Python.
fn saved_grade_event(ctx: &Ctx, graded: &Value) {
    let (Some(lines), Some(coverage)) = (graded["lines"].as_array(), graded["coverage"].as_array())
    else {
        return;
    };
    let count = |want: &str| {
        let n = coverage.iter().filter(|r| r["coverage"] == want).count();
        i64::try_from(n).unwrap_or(i64::MAX)
    };
    emit(
        ctx,
        "work.ladder_grade",
        &[
            (
                "lines",
                F::I(i64::try_from(lines.len()).unwrap_or(i64::MAX)),
            ),
            ("none", F::I(count("none"))),
            ("status", F::S("ok")),
            ("strong", F::I(count("strong"))),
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
    /// `text` without the focus advice, for a failed focus plan save.
    unadvised: String,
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
    terms: &[String],
) -> DayLog {
    let day = day_plan.day;
    let workday = |d: &Day| planner.inputs.workday(d.0);
    let tomorrow = (1..=7)
        .map(|n| day.plus(n))
        .find(workday)
        .unwrap_or(day.plus(1));
    let prior = Day(planner
        .inputs
        .previous_workdays(day.0)
        .next()
        .unwrap_or(day.0 - 1));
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
    let mut unadvised = text.clone();
    unadvised.pop();
    let advice = parts.advice();
    if advice.is_empty() {
        // Python joins its lines, so the last section ends with one newline.
        text.pop();
    } else {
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
        .map(|t| plain(&t.title, terms))
        .filter(|p| !p.is_empty())
        .collect();
    next.sort_by_key(|t| starts_review(t));
    let late: Vec<String> = overdue
        .iter()
        .map(|t| {
            format!(
                "{} (due {})",
                plain(&t.title, terms),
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
        unadvised,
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
fn plain(title: &str, terms: &[String]) -> String {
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
        t = careerbrew_policy::outputs::cut_at_word(&t, 70, " :-,;.", terms);
    }
    let mut chars = t.chars();
    match (chars.next(), chars.next()) {
        (Some(a), b) if a.is_ascii_uppercase() && !b.is_some_and(|b| b.is_ascii_uppercase()) => {
            format!("{}{}", a.to_ascii_lowercase(), &t[1..])
        }
        _ => t,
    }
}

/// The task fields the planner and the draft read the same way as Python.
const PLAIN_KEYS: &[&str] = &[
    "effort_hours",
    "project",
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

/// Whether a task holds an expected or measured impact (`work impact`).
fn holds_impact(store: &Store, root: &Path) -> bool {
    let Ok(saved) = store.read_yaml(&root.join("work/tasks.yaml"), Canon::Null, true) else {
        // The draft's own reader answers for a file nobody can read.
        return false;
    };
    let get = |map: &Canon, key: &str| match map {
        Canon::Map(fields) => fields
            .iter()
            .find(|(name, _)| matches!(name, Canon::Str(name) if name == key))
            .map(|(_, value)| value.clone()),
        _ => None,
    };
    let Some(Canon::List(tasks)) = get(&saved, "tasks") else {
        return false;
    };
    tasks.iter().any(|task| {
        ["expected_impact", "measured_impact"]
            .iter()
            .any(|key| get(task, key).is_some())
    })
}

/// Whether the short draft can name every task: none has a field the planner
/// does not read (links, a source, an impact record), and each open title is
/// plain words. None: the task list cannot be read.
fn plain_tasks(root: &Path) -> Option<bool> {
    for t in careerbrew_projects::priorities::load(root).ok()? {
        let obj = t.as_object()?;
        let open = obj.get("status").is_none_or(|s| s.as_str() == Some("open"));
        if plain_task(obj, open).is_none() {
            return Some(false);
        }
    }
    Some(true)
}

/// One task of `plain_tasks`; `open` when its title reaches the draft.
fn plain_task(obj: &serde_json::Map<String, serde_json::Value>, open: bool) -> Option<()> {
    if obj.keys().any(|k| !PLAIN_KEYS.contains(&k.as_str())) {
        return None;
    }
    // A link can name a repo the PM line is labeled with.
    match obj.get("links") {
        None | Some(serde_json::Value::Null) => {}
        Some(serde_json::Value::Array(items)) if items.is_empty() => {}
        Some(_) => return None,
    }
    (!open || plain_title(obj.get("title")?.as_str()?)).then_some(())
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

/// The non-blank lines of a draft, split and tested as Python's
/// `str.splitlines` and `str.strip` do.
fn draft_lines(draft: &str) -> Vec<String> {
    let mut lines = careerbrew_day::splitlines(draft);
    lines.retain(|line| !careerbrew_day::strip(line).is_empty());
    lines
}

/// The competency indexes each non-blank draft line shows, by the ladder's
/// own signals (`ladder_grade.grade`).
fn grade_lines(draft: &str) -> Option<Vec<Vec<usize>>> {
    let mut out = Vec::new();
    for line in draft_lines(draft) {
        let mut dims = Vec::new();
        for id in careerbrew_career::ladder_grade::dims_of(&line, Some("generic-swe")).ok()? {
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
    shown: &str,
    tagged: &[Vec<usize>],
) -> Option<()> {
    let day = day_plan.day;
    // `feed.personal_ids` reads the feed under its lock.
    touch(&ctx.root.join("work/feed/.lock"))?;
    save_core(
        ctx,
        store,
        day_plan,
        Some(parts),
        log,
        &meetings::Calendar::default(),
        &mut "",
    )?;
    // `pm_promises.report_lines` reads the previous workday's sent text under its lock.
    let prior = log.prior;
    touch(&ctx.root.join(format!("day/.pm-sent-{prior}.lock")))?;
    let s = |t: &str| Canon::Str(t.to_string());
    store
        .write_json_if_changed(
            &ctx.root.join(format!("day/pm-shown-{day}.json")),
            &Canon::Map(vec![(s("raw"), s(&log.draft)), (s("shown"), s(shown))]),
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
    parts: Option<&focus::Build>,
    log: &DayLog,
    calendar: &meetings::Calendar,
    why: &mut &'static str,
) -> Option<()> {
    let text = if let Some(parts) = parts {
        let mut focus_failed = "";
        let focused = focus_writes(
            ctx,
            store,
            day_plan,
            calendar,
            parts,
            false,
            true,
            &mut focus_failed,
        );
        // As Python: a focus plan that cannot be saved drops the advice, not
        // the log. Another session's plan still stops the save.
        match focused {
            Some(()) => &log.text,
            None if !focus_failed.is_empty() => &log.unadvised,
            None => return None,
        }
    } else {
        &log.unadvised
    };
    store
        .write_text_if_changed(&ctx.root.join(format!("day/log-{}.md", day_plan.day)), text)
        .map_err(|error| *why = crate::steps::unowned::store_error_name(&error))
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
    calendar: meetings::Calendar,
    day_plan: DayPlan,
    parts: Option<focus::Build>,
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
        self.write_why(ctx, &mut "")
    }

    /// `write`, with the Python name of the error that stopped it in `why`.
    pub(crate) fn write_why(&self, ctx: &Ctx, why: &mut &'static str) -> Option<()> {
        let store_ctx = careerbrew_vault::transfer::Context::from_env().ok()?;
        save_core(
            ctx,
            &store_ctx.store(),
            &self.day_plan,
            self.parts.as_ref(),
            &self.log,
            &self.calendar,
            why,
        )
    }
}

/// See `SavedLog`.
/// `watched`: the watcher's turn, which takes a plugin that sets team work
/// hours.
pub(crate) fn prepare_save(
    ctx: &Ctx,
    watched: bool,
    extra: &dyn Fn(&str) -> bool,
) -> Option<SavedLog> {
    // `daylog.save` reads no terminal. A terminal matters only when a plugin
    // may hold business text to show there.
    let shown = ctx.terminal() && ctx.plugins_present();
    if shown {
        return None;
    }
    if watched && super::unowned::knowledge_changed() {
        return crate::handover::watch_blame("Unset CAREERBREW_EXTRA_KNOWLEDGE");
    }
    if unsupported_knowledge_setting() {
        return None;
    }
    let store_ctx = careerbrew_vault::transfer::Context::from_env().ok()?;
    let store = store_ctx.store();
    let cfg = if !ctx.team_defaults_present() {
        // A turn has already checked the delivery settings for sent drafts.
        settings(&store, &ctx.root, watched)?
    } else if watched {
        planner_settings(ctx, &store, false)?
    } else {
        return None;
    };
    let mut day_plan = DayPlan::new(local_now(&ctx.root)?);
    day_plan.python_due = true;
    let home = home(
        &ctx.root,
        day_plan.day,
        true,
        false,
        Some(if watched {
            DayReader::Log
        } else {
            DayReader::Start
        }),
        extra,
        SavedPlan::Read,
        false,
        false,
    )?;
    home.questions.as_ref()?;
    let planner = planner(ctx, &store, &day_plan, &home, cfg.inputs, true)?;
    let parts = focus_parts(&ctx.root, &planner, &day_plan, &home)?;
    // A list that cannot be read stops here. Overlapping terms are joined by
    // the cut, so they are all given to it.
    let (terms, _) = ctx.scan_terms()?;
    let log = day_log(
        &planner,
        &day_plan,
        &parts,
        home.questions.as_deref()?,
        &terms,
    );
    // A watcher may collect on a day off without saving a work plan.
    let plan_today = !watched || planner.inputs.workday(day_plan.day.0);
    Some(SavedLog {
        calendar: planner.inputs.calendar,
        day_plan,
        parts: plan_today.then_some(parts),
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

/// `ladder_grade.grade` of the draft: every line's text and the hints,
/// which only the owner sees.
fn owner_grade(draft: &str, level: &str) -> Option<Value> {
    let lines = draft_lines(draft);
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    careerbrew_career::ladder_grade::grade(&lines, "generic-swe", level).ok()
}

fn rows<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value[key].as_array().map_or(&[], Vec::as_slice)
}

fn word<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or("")
}

fn json_text(text: &str) -> String {
    let mut out = String::new();
    crate::render::py_string(text, &mut out);
    out
}

/// Encoded items as `json.dumps(indent=2)` nests a list or an object
/// whose closing mark sits at `pad` spaces.
fn json_block(open: char, close: char, items: &[String], pad: usize) -> String {
    if items.is_empty() {
        return format!("{open}{close}");
    }
    let inner = " ".repeat(pad + 2);
    let body = items.join(&format!(",\n{inner}"));
    format!("{open}\n{inner}{body}\n{}{close}", " ".repeat(pad))
}

fn json_field(key: &str, value: &str) -> String {
    format!("\"{key}\": {value}")
}

/// `json.dumps({**g, "recorded": added}, indent=2)`; `owner` is the full
/// grade, and without it the line texts and hints stay out.
fn grade_json(
    tagged: &[Vec<usize>],
    recorded: usize,
    level: &str,
    owner: Option<&Value>,
) -> String {
    let list = |items: &[String], pad| json_block('[', ']', items, pad);
    let object = |fields: &[String]| json_block('{', '}', fields, 4);
    let texts = |values: &[Value], pad| {
        let items: Vec<String> = values
            .iter()
            .map(|v| json_text(v.as_str().unwrap_or("")))
            .collect();
        list(&items, pad)
    };
    let lines: Vec<String> = tagged
        .iter()
        .enumerate()
        .map(|(n, dims)| {
            let ids: Vec<String> = dims.iter().map(|&i| json_text(COMPETENCIES[i].0)).collect();
            let mut fields = Vec::new();
            if let Some(g) = owner {
                fields.push(json_field("line", &json_text(word(&g["lines"][n], "line"))));
            }
            fields.push(json_field("dims", &list(&ids, 6)));
            object(&fields)
        })
        .collect();
    let table: Vec<String> = COMPETENCIES
        .iter()
        .enumerate()
        .map(|(i, (id, title))| {
            let n = shown(tagged, i);
            let mut fields = vec![
                json_field("id", &json_text(id)),
                json_field("name", &json_text(title)),
            ];
            if let Some(g) = owner {
                fields.push(json_field(
                    "lines",
                    &texts(rows(&g["coverage"][i], "lines"), 6),
                ));
            }
            fields.push(json_field("coverage", &json_text(coverage(n))));
            if owner.is_none() {
                fields.push(json_field("line_count", &n.to_string()));
            }
            object(&fields)
        })
        .collect();
    let hints: Vec<String> = match owner {
        Some(g) => rows(g, "suggestions")
            .iter()
            .map(|h| object(&["id", "line", "hint"].map(|k| json_field(k, &json_text(word(h, k))))))
            .collect(),
        None => (0..COMPETENCIES.len())
            .filter(|&i| coverage(shown(tagged, i)) != "strong")
            .map(|i| object(&[json_field("id", &json_text(COMPETENCIES[i].0))]))
            .collect(),
    };
    let top = [
        json_field("ladder", &json_text("generic-swe")),
        json_field("level", &json_text(level)),
        json_field("lines", &list(&lines, 2)),
        json_field("coverage", &list(&table, 2)),
        json_field("suggestions", &list(&hints, 2)),
        json_field("recorded", &recorded.to_string()),
    ];
    format!("{}\n", json_block('{', '}', &top, 0))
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
