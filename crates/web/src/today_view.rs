//! `GET /api/today` (#1256): `server.today()`, today's plan, the next step,
//! the day's results and the feed health.
//!
//! The view returns None for any input it does not read as Python does, and
//! the front then forwards the request. Beyond the inputs of `GET /api/week`,
//! that is a next step that names a task outside today's plan, an open feed
//! ask, and the health inputs of `GET /api/feed/health`. Every input is read
//! before the first write.

use crate::json::{self, J};
use crate::plan_views::{load, Labels, Loaded};
use crate::server::emit;
use crate::tutor_views::cj;
use crate::{focus_views, goals_act, views, work_views};
use careerbrew_day::loader;
use careerbrew_day::planner::{self, Moment, NextTask};
use careerbrew_vault::canon::Canon;
use careerbrew_vault::transfer::Context;
use std::path::Path;

/// The result kinds that count as shipped work.
const SHIPPED: [&str; 4] = ["commit", "pr", "jira", "github"];

fn field<'a>(value: &'a J, key: &str) -> Option<&'a J> {
    match value {
        J::Obj(items) => items.iter().find(|(k, _)| k == key).map(|(_, v)| v),
        _ => None,
    }
}

fn text<'a>(value: &'a J, key: &str) -> Option<&'a str> {
    match field(value, key) {
        Some(J::Str(text)) => Some(text),
        _ => None,
    }
}

/// `dict[key] = value`: in place when the key is there, else at the end.
fn put(items: &mut Vec<(String, J)>, key: &str, value: J) {
    match items.iter_mut().find(|(k, _)| k == key) {
        Some((_, old)) => *old = value,
        None => items.push((key.to_owned(), value)),
    }
}

/// `_label_plan`: each block's project, links and why, then the titles of
/// the tasks that found no room.
fn label_plan(plan: J, loaded: &Loaded, labels: &Labels) -> Option<J> {
    let J::Obj(mut plan) = plan else {
        return None;
    };
    let mut titles = Vec::new();
    for (key, value) in &mut plan {
        if key == "unplaced" {
            let J::List(ids) = value else { return None };
            for id in ids {
                let J::Str(id) = id else { return None };
                titles.push(json::s(labels.title(id)));
            }
        }
        if key != "schedule" {
            continue;
        }
        let J::List(blocks) = value else { return None };
        for block in blocks {
            let id = text(block, "task")?.to_owned();
            let J::Obj(items) = block else { return None };
            let mut added = Vec::new();
            labels.add(&mut added, &loaded.planner, &id)?;
            for (key, value) in added {
                put(items, key, value);
            }
        }
    }
    put(&mut plan, "unplaced_titles", J::List(titles));
    Some(J::Obj(plan))
}

/// The day's result rows, as stored.
fn rows(ctx: &Context, day: &str) -> Option<Vec<J>> {
    ctx.store()
        .read_jsonl(&ctx.root.join(format!("day/{day}.jsonl")), true)
        .ok()?
        .iter()
        .map(|row| {
            let row = cj(row)?;
            matches!(row, J::Obj(_)).then_some(row)
        })
        .collect()
}

/// An open ask could be the next step. Python ranks those.
fn no_asks(ctx: &Context) -> Option<()> {
    let rows = ctx
        .store()
        .read_jsonl(&ctx.root.join("work/feed/events.jsonl"), true)
        .ok()?;
    // `feed._needs_user`: an agent's review decides, else the triage.
    let act = |row: &Canon| match cj(row) {
        Some(row) => match field(&row, "agent_analysis") {
            Some(review) => field(review, "needs_user") != Some(&J::Bool(false)),
            None => text(&row, "triage") == Some("act"),
        },
        None => true,
    };
    (!rows.iter().any(act)).then_some(())
}

/// `planner.next_step(live_plan=plan)`, and whether it read the feed.
fn next_step(
    ctx: &Context,
    loaded: &Loaded,
    ids: &[String],
    results: &[J],
) -> Option<(Vec<(&'static str, J)>, bool)> {
    let planner = &loaded.planner;
    let (day, now) = (loaded.day_plan.day.0, loaded.day_plan.now);
    let kind = |kind: &str| ("kind", json::s(kind));
    let upcoming = || planner.inputs.calendar.day(day).iter();
    let window = match planner.moment(day, now) {
        Moment::Meeting => {
            let current = upcoming().find(|m| m.start <= now && now < m.end)?;
            let line =
                "You are in a meeting. Afterwards, log any decision with `careerbrew work note`.";
            let next = vec![
                kind("meeting"),
                ("text", json::s(line)),
                ("until", json::s(&current.end_text)),
            ];
            return Some((next, false));
        }
        Moment::Prepare(minutes) => {
            let meeting = upcoming().find(|m| m.start > now)?;
            let line = format!("Meeting in {minutes} min: skim its agenda and write one question.");
            let next = vec![
                kind("prepare"),
                ("text", json::s(line)),
                ("meeting", json::s(&meeting.title)),
            ];
            return Some((next, false));
        }
        Moment::Free(window) => window,
    };
    if window <= 0 {
        let line = "Work hours are over. Run `careerbrew day results` to review the day.";
        return Some((vec![kind("done"), ("text", json::s(line))], false));
    }
    let next = match planner.next_task(ids, day, now, window) {
        Some(NextTask::Gate { index, free }) => {
            let gate = &planner.gates(day)[index];
            let mut next = vec![
                kind(if gate.project.is_some() {
                    "gate"
                } else {
                    "study"
                }),
                ("task", json::s(&gate.id)),
                ("title", json::s(&gate.title)),
            ];
            if gate.project.is_some() {
                let line = format!("Close this prep gate now ({free} min free).");
                next.push(("text", json::s(line)));
            } else {
                let line = format!(
                    "Study now ({window} min free): run `careerbrew teach next` for the step."
                );
                let plain = format!("Study now ({window} min free): open Teach me for the step.");
                next.push(("text", json::s(line)));
                next.push(("plain", json::s(plain)));
            }
            next.push(("reason", json::s(&gate.reason)));
            next
        }
        Some(NextTask::Planned(ri) | NextTask::Urgent(ri)) => {
            let ranked = &planner.ranked[ri];
            let task = &planner.tasks[ranked.task];
            vec![
                kind("task"),
                ("task", json::s(&task.id)),
                ("title", json::s(&task.title)),
                (
                    "text",
                    json::s(format!("Work on {} now ({window} min free).", task.id)),
                ),
                (
                    "plain",
                    json::s(format!("Work on it now ({window} min free).")),
                ),
                ("reason", json::s(planner.reason(ranked))),
            ]
        }
        // Python words a task outside the plan without the promotion gaps.
        Some(NextTask::Fallback(_)) => return None,
        None => {
            let kinds: Vec<&str> = results.iter().filter_map(|r| text(r, "kind")).collect();
            if kinds.iter().any(|k| SHIPPED.contains(k)) && !kinds.contains(&"note") {
                let line = "You shipped work today with no note yet: record the impact with `careerbrew work note`.";
                return Some((vec![kind("log"), ("text", json::s(line))], false));
            }
            let feed = window >= 5;
            if feed {
                no_asks(ctx)?;
            }
            let line =
                format!("{window} min free and nothing fits: review a PR or clear your inbox.");
            return Some((vec![kind("small"), ("text", json::s(line))], feed));
        }
    };
    Some((next, false))
}

/// The body of `GET /api/today`, or None to forward.
pub fn today(ctx: &Context, dist: &Path) -> Option<J> {
    let at = focus_views::clock(ctx)?;
    let loaded = load(ctx, dist, &at, 1)?;
    let labels = Labels::load(&ctx.root, &loaded.planner)?;
    let planner = &loaded.planner;
    let (day, now) = (loaded.day_plan.day.0, loaded.day_plan.now);
    let iso = planner::iso_day(day);

    let built = planner.build(day, now);
    let file = planner.plan_canon(day, &built, &|wall| loader::plan_time(&ctx.root, wall))?;
    let path = ctx.root.join(format!("day/plan-{iso}.json"));
    // An unreadable saved plan is rebuilt, as Python does.
    let same = match ctx.store().read_json(&path, Canon::Null, false) {
        Ok(saved) => goals_act::same_plan(&saved, &file)?,
        Err(_) => false,
    };
    let plan = label_plan(goals_act::plan_answer(&file)?, &loaded, &labels)?;

    let results = rows(ctx, &iso)?;
    let (mut next, read_feed) = next_step(ctx, &loaded, &planner.ids(day, &built), &results)?;
    let task = next.iter().find_map(|(key, value)| match value {
        J::Str(id) if *key == "task" => Some(id.clone()),
        _ => None,
    });
    if let Some(id) = task {
        // Only the task's own links and why: `next` names no project.
        let mut added = Vec::new();
        labels.add(&mut added, planner, &id)?;
        next.extend(added.into_iter().filter(|(key, _)| *key != "project"));
    }

    let health = views::feed_health_get(ctx)?;
    let Some(J::List(sources)) = field(&health, "sources") else {
        return None;
    };
    let mut summary: Vec<(String, i64)> = Vec::new();
    let mut shown = Vec::new();
    for row in results {
        let kind = match field(&row, "kind") {
            None => "other".to_owned(),
            Some(J::Str(kind)) => kind.clone(),
            Some(_) => return None,
        };
        match summary.iter_mut().find(|(k, _)| *k == kind) {
            Some((_, count)) => *count += 1,
            None => summary.push((kind, 1)),
        }
        let source = match field(&row, "feed_source") {
            None => None,
            Some(J::Str(name)) => sources.iter().find(|s| text(s, "name") == Some(name)),
            Some(_) => return None,
        };
        let source = source.cloned().unwrap_or_else(|| {
            json::obj(vec![
                ("health", json::s("unknown")),
                ("age_seconds", J::Null),
                ("acquired_at", J::Null),
                ("checked_at", J::Null),
            ])
        });
        let J::Obj(mut row) = row else { return None };
        put(&mut row, "source_health", source);
        shown.push(J::Obj(row));
    }
    let summary = J::Obj(summary.into_iter().map(|(k, n)| (k, J::Int(n))).collect());

    // Every input is read: write as Python does.
    let mut dirs = vec!["work", "day"];
    if read_feed {
        dirs.push("work/feed");
    }
    work_views::make_dirs(ctx, &dirs)?;
    if !same {
        ctx.store().write_json(&path, &file).ok()?;
    }
    let count = |n: usize| Canon::Int((n as i64).into());
    emit(
        &ctx.root,
        "day.plan",
        vec![
            ("status", Canon::Str("ok".into())),
            ("tasks", count(built.len())),
            ("meetings", count(planner.inputs.calendar.day(day).len())),
        ],
    );
    Some(json::obj(vec![
        ("plan", plan),
        ("next", json::obj(next)),
        ("results", J::List(shown)),
        ("summary", summary),
        ("feed_health", health),
    ]))
}
