//! Native CLI handlers owned by `rust-30`: `work growth`, the growth report of
//! a `grow` goal (US-133), its `--propose` and its `--record-day`.
//!
//! These live only here: Python's `work/growth.py` runs this program. So the
//! handler serves a home with a company plugin too. A terminal, or a plugin
//! that grants business data, shows task titles; else ids, areas and counts.
use super::rust13::{emit, inbox_items, Field};
use super::{said, Ctx, Said};
use crate::args::Parsed;
use crate::render::py_string;
use crate::Outcome;
use careerbrew_day::inbox;
use careerbrew_projects::{growth, priorities, python_float};
use careerbrew_vault::canon::Canon;
use careerbrew_vault::transfer::Context;
use serde_json::Value;

/// The route keys this module serves. Each one must be routed `native` in
/// `config/native-routes.txt` and have a parity case in
/// `crates/cbcli/tests/step_rust30.rs`.
pub const COMMANDS: &[&str] = &["work.growth"];

/// This module's entry in `super::STEPS`, collected by `build.rs`.
pub const STEP: super::Step = super::Step {
    id: "rust-30",
    commands: COMMANDS,
    run,
};

/// Python's `json.dumps(value)` for the report.
pub(super) fn dumps(value: &Canon, out: &mut String) -> Option<()> {
    match value {
        Canon::Null => out.push_str("null"),
        Canon::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Canon::Int(n) => out.push_str(&n.to_string()),
        Canon::Float(f) => out.push_str(&python_float(*f)),
        Canon::Str(text) => py_string(text, out),
        Canon::List(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                dumps(item, out)?;
            }
            out.push(']');
        }
        Canon::Map(pairs) => {
            out.push('{');
            for (i, (key, item)) in pairs.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                dumps(key, out)?;
                out.push_str(": ");
                dumps(item, out)?;
            }
            out.push('}');
        }
        _ => return None,
    }
    Some(())
}

/// The growth report as it stands now. Where the promotion ranking cannot be
/// read (a plugin's own ladder), the tasks rank without the promotion bonus.
pub(super) fn report(ctx: &Ctx, repo: &std::path::Path, show: bool) -> Option<Canon> {
    let now = careerbrew_teacher::now_local(&ctx.root);
    // Python's `day run` passes the order its own planner uses (a plugin ladder).
    // A JSON list of ids; an empty one says no task is open.
    let given = std::env::var("CAREERBREW_GROWTH_RANKED")
        .ok()
        .and_then(|list| serde_json::from_str::<Vec<String>>(&list).ok());
    let ranked = || {
        if let Some(ids) = &given {
            return Some(ids.clone());
        }
        let mut ids = careerbrew_career::ranking::open_ids(&ctx.root, now).or_else(|| {
            let rows = priorities::rank(&ctx.root, now.date_naive()).ok()?;
            let ids = rows.iter().filter_map(|r| r["id"].as_str());
            Some(ids.map(str::to_owned).collect::<Vec<_>>())
        })?;
        // Carry unfinished work first, as in the day plan.
        let carry = carried(&ctx.root, now.date_naive())?;
        ids.sort_by_key(|id| !carry.contains(id));
        Some(ids)
    };
    growth::report(&ctx.root, repo, now, show, &ranked).ok()?
}

/// The task ids of the latest workday plan.
fn carried(
    root: &std::path::Path,
    day: chrono::NaiveDate,
) -> Option<std::collections::BTreeSet<String>> {
    let context = Context::from_env().ok()?;
    let store = context.store();
    let cfg = careerbrew_day::loader::web_planner_settings(&store, root)?;
    let day = careerbrew_day::loader::Day((day - chrono::NaiveDate::default()).num_days());
    careerbrew_day::loader::prior_tasks(&store, root, day, &cfg.inputs)
}

/// Today's growth idea as a proposed task in the inbox: `(id, title)`, or
/// None when there is none. The outer None: nothing was written.
fn propose(ctx: &Ctx, repo: &std::path::Path) -> Option<Option<(String, String)>> {
    let context = Context::from_env().ok()?;
    let store = context.store();
    let path = ctx.root.join("day/inbox.json");
    // A list that cannot be read stops here, before any write.
    let (terms, _) = ctx.scan_terms()?;
    std::fs::create_dir_all(ctx.root.join("day")).ok()?;
    // Inbox decisions take the inbox lock first, then the task lock.
    let _lock = careerbrew_vault::lock::acquire_exact(&careerbrew_vault::lock::writer_lock(
        &ctx.root.join("day/inbox.json"),
    ))
    .ok()?;
    let (_, stored) = inbox_items(&store, &path)?;
    let now = careerbrew_teacher::now_local(&ctx.root);
    let mut stored = stored;
    // Puts a task's inbox entry there when it has none: (id, title, status).
    let mut offer = |task: &Value| -> Option<(String, String, &'static str)> {
        let word = |key: &str| task.get(key).and_then(Value::as_str).unwrap_or_default();
        let (id, title) = (word("id").to_owned(), word("title").to_owned());
        let (iid, item) = inbox::agent_task_item(&id, &title, word("why"), &terms).ok()?;
        let at = word("added_at").to_owned();
        let (items, status) = inbox::offer(&stored, &item, &iid, at).ok()?;
        if status == "new" {
            stored = items;
            store
                .write_text(&path, &inbox::inbox_json(&stored).ok()?)
                .ok()?;
            emit(
                ctx,
                "day.inbox.suggest",
                &[
                    ("source_kind", Field::Id("agent")),
                    ("status", Field::Id(status)),
                ],
            );
        }
        Some((id, title, status))
    };
    // A saved idea whose inbox write failed is repaired before the daily limit.
    for task in growth::waiting_ideas(&ctx.root).ok()? {
        offer(&task)?;
    }
    let Some(task) = growth::idea(&ctx.root, repo, now).ok()? else {
        return Some(None);
    };
    let task = priorities::insert_task(&ctx.root, task).ok()?;
    let (id, title, _) = offer(&task)?;
    emit(
        ctx,
        "work.task",
        &[
            ("links", Field::Int(0)),
            ("source_kind", Field::Id("agent")),
            ("status", Field::Id("proposed")),
            ("story", Field::Id("us-70")),
            ("web_links", Field::Int(0)),
        ],
    );
    emit(ctx, "growth.idea", &[("status", Field::Id("proposed"))]);
    Some(Some((id, title)))
}

pub(super) const NO_NATIVE: &str = "The growth report needs careerbrew-native, which is missing or failed: run `cargo build --release -p careerbrew-cli`.";

/// Run the growth upkeep from day start, which never prints the proposal.
pub(super) fn keep_proposal(ctx: &Ctx, repo: &std::path::Path) -> String {
    let started = std::time::Instant::now();
    if propose(ctx, repo).is_none() {
        return format!("{NO_NATIVE}\n");
    }
    crate::events::emit_command(
        &ctx.env.caps,
        "work.growth",
        true,
        started.elapsed().as_millis().try_into().unwrap_or(u64::MAX),
    );
    String::new()
}

/// `keep("--record-day")`: day end saves the counts while a `grow` goal
/// exists, with the events of the `work growth` run Python starts for it.
/// It never stops the day end; a failed save is said and recorded.
pub(super) fn keep_counts(ctx: &Ctx) {
    if matches!(growth::grow_goal(&ctx.root), Ok(None)) {
        return;
    }
    let started = std::time::Instant::now();
    let saved = record_day(ctx).is_some();
    crate::events::emit_command(
        &ctx.env.caps,
        "work.growth",
        saved,
        started.elapsed().as_millis().try_into().unwrap_or(u64::MAX),
    );
    if !saved {
        eprintln!("{BAD_RECORDS}");
    }
}

/// Whether `keep_counts` can read the goals, and with a grow goal the tasks
/// and the saved days. A day end asks before its first write, so a damaged
/// record stops it while nothing has changed.
pub(super) fn counts_readable(ctx: &Ctx) -> Option<()> {
    let now = careerbrew_teacher::now_local(&ctx.root);
    growth::day_counts(&ctx.root, now).ok().map(|_| ())
}

/// Saves today's counts while a `grow` goal exists.
fn record_day(ctx: &Ctx) -> Option<()> {
    let now = careerbrew_teacher::now_local(&ctx.root);
    if let Some(row) = growth::record_day(&ctx.root, now).ok()? {
        let number = |key: &str| Field::Num(row[key].as_f64().unwrap_or(0.0));
        let target = row["target"].as_u64().unwrap_or(0) as usize;
        emit(
            ctx,
            "growth.day",
            &[
                ("ai_h", number("ai_h")),
                ("hours", number("hours")),
                ("target", Field::Int(target)),
            ],
        );
    }
    Some(())
}

fn done(stdout: String) -> Outcome {
    Outcome {
        stdout,
        stderr: String::new(),
        code: 0,
        emit_event: true,
    }
}

/// The refusal when a record the report reads or writes cannot be used.
/// Python's `work growth` runs this program, so it has no other reader.
pub const BAD_RECORDS: &str = "The growth records cannot be read or saved, so check goals.yaml, work/tasks.yaml and day/inbox.json with careerbrew data show.";

/// The refusal when the installed plugin policy cannot say whether task titles
/// may be printed. Python stops with exit 1 there too.
pub const BAD_POLICY: &str =
    "The installed plugin policy cannot be read, so fix or remove the broken plugin and retry.";

/// Runs one of `COMMANDS`.
pub fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    if name != "work.growth" {
        return None;
    }
    Some(growth_command(args, ctx).unwrap_or_else(|| Outcome {
        stdout: String::new(),
        stderr: format!("error: {BAD_RECORDS}\n"),
        code: 1,
        emit_event: true,
    }))
}

fn growth_command(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    if args.flag("record_day") {
        record_day(ctx)?;
        return Some(done(String::new()));
    }
    let json = args.flag("json");
    let show = if args.flag("propose") && !json {
        false
    } else {
        match ctx.business_visibility() {
            Some(show) => show,
            None => {
                return Some(Outcome {
                    stdout: String::new(),
                    stderr: format!("error: {BAD_POLICY}\n"),
                    code: 1,
                    emit_event: true,
                })
            }
        }
    };
    // Text goes through `say`'s redaction; JSON prints as it is. Read the terms
    // before any write.
    let terms = if json { Vec::new() } else { ctx.say_terms()? };
    let repo = super::unowned::repo_root()?;
    if args.flag("propose") {
        let proposed = propose(ctx, &repo)?;
        if !json {
            let line = match proposed {
                Some((id, title)) => format!("proposed {id}: {title} (waits in your inbox)\n"),
                None => "no new growth idea today\n".to_owned(),
            };
            return said(done(line), &terms, Said::One);
        }
    }
    let report = report(ctx, &repo, show)?;
    let mut stdout = String::new();
    if json {
        dumps(&report, &mut stdout)?;
        stdout.push('\n');
        Some(done(stdout))
    } else {
        stdout = growth::screen(&report);
        stdout.push('\n');
        said(done(stdout), &terms, Said::One)
    }
}
