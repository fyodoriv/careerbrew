//! `GET /api/today` (#1256): `server.today()`, today's plan, the next step,
//! the day's results and the feed health.
//!
//! The view returns None for any input it does not read as Python does, and
//! the front then forwards the request. Beyond the inputs of `GET /api/week`,
//! those are the health inputs of `GET /api/feed/health` and optional work
//! reminders. A bad usage or sign-in record leaves its reminder out.

use crate::json::{self, J};
use crate::plan_views::{load, plan_wall_time, Labels, Loaded};
use crate::server::emit;
use crate::tutor_views::cj;
use crate::{focus_views, goals_act, views, work_views};
use careerbrew_day::focus::NowItem;
use careerbrew_day::planner::{self, Moment, NextTask};
use careerbrew_policy::text::{is_printable, is_space};
use careerbrew_vault::canon::Canon;
use careerbrew_vault::transfer::Context;
use chrono::{DateTime, FixedOffset};
use serde_json::Value;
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
pub(crate) fn rows(ctx: &Context, day: &str) -> Option<Vec<J>> {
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

/// The next step when no task fits. The same decision feeds Today and Right now.
pub(crate) struct Advice {
    kind: &'static str,
    text: String,
    ask: Option<(String, String)>,
    pub(crate) read_feed: bool,
}

impl Advice {
    fn fields(self) -> Vec<(&'static str, J)> {
        let mut fields = vec![("kind", json::s(self.kind))];
        if let Some((title, url)) = self.ask {
            fields.push(("title", json::s(title)));
            fields.push(("text", json::s(self.text)));
            fields.push((
                "links",
                J::List(vec![json::obj(vec![
                    ("label", json::s("Open source")),
                    ("url", json::s(url)),
                ])]),
            ));
        } else {
            fields.push(("text", json::s(self.text)));
        }
        fields
    }

    pub(crate) fn horizon(self, window: i64) -> NowItem {
        let (title, why) = match self.kind {
            "log" => (
                self.text.trim_end_matches('.').to_owned(),
                "Shipped work with no note is evidence your promotion case will miss.",
            ),
            "feed" => {
                let (title, _) = self.ask.expect("a feed recommendation has a title");
                (
                    format!("{}: {title}", self.text.trim_end_matches('.')),
                    "Next step from your plan and calendar.",
                )
            }
            _ => return careerbrew_day::focus::nothing_fits(window),
        };
        NowItem {
            title,
            why: why.to_owned(),
            id: None,
        }
    }
}

fn safe_ask_link(link: &str) -> bool {
    if link.contains('\\') || link.chars().any(|c| is_space(c) || !is_printable(c)) {
        return false;
    }
    let Some((_, tail)) = link.split_once("://") else {
        return false;
    };
    let authority = tail.split(['/', '?', '#']).next().unwrap_or_default();
    !authority.is_empty()
        && !authority.contains('@')
        && url::Url::parse(link)
            .is_ok_and(|url| matches!(url.scheme(), "http" | "https") && url.host().is_some())
}

/// The oldest open ask that fits `ask_window` minutes and can be opened:
/// its title, link and minutes. Rows that tie are taken by id.
fn first_ask(
    rows: &[Value],
    at: DateTime<FixedOffset>,
    ask_window: i64,
) -> Option<(&str, &str, i64)> {
    rows.iter()
        .filter_map(|row| {
            let review = matches!(
                row.get("kind").and_then(Value::as_str),
                Some("review" | "review-request" | "review_request")
            );
            let minutes = if review { 10 } else { 5 };
            let id = row.get("id")?.as_str()?;
            let title = row.get("title")?.as_str()?;
            let link = row.get("url")?.as_str()?;
            let stamp = careerbrew_vault::clock::aware_at(row.get("at")?.as_str()?)?;
            (minutes <= ask_window
                && !id.is_empty()
                && !title.trim_matches(is_space).is_empty()
                && safe_ask_link(link)
                && stamp <= at)
                .then_some((stamp, id, title, link, minutes))
        })
        .min_by_key(|(stamp, id, _, _, _)| (*stamp, *id))
        .map(|(_, _, title, link, minutes)| (title, link, minutes))
}

pub(crate) fn advice(
    ctx: &Context,
    results: &[J],
    at: DateTime<FixedOffset>,
    window: i64,
    ask_window: i64,
) -> Option<Advice> {
    let shipped = results
        .iter()
        .any(|row| text(row, "kind").is_some_and(|kind| SHIPPED.contains(&kind)));
    let noted = results.iter().any(|row| text(row, "kind") == Some("note"));
    if shipped && !noted {
        return Some(Advice {
            kind: "log",
            text: "You shipped work today with no note yet: record the impact with `careerbrew work note`.".into(),
            ask: None,
            read_feed: false,
        });
    }
    let read_feed = ask_window >= 5;
    if read_feed {
        let feed = careerbrew_feed::feed::load(&ctx.root).ok()?;
        let rows = careerbrew_feed::feed::open_asks_in(&ctx.root, &feed, false).ok()?;
        if let Some((title, link, minutes)) = first_ask(&rows, at, ask_window) {
            let instruction = if minutes == 10 {
                "Start reviewing this request"
            } else {
                "Read and respond to this ask"
            };
            return Some(Advice {
                kind: "feed",
                text: format!("{instruction} ({minutes} min)."),
                ask: Some((title.to_owned(), link.to_owned())),
                read_feed,
            });
        }
    }
    Some(Advice {
        kind: "small",
        text: format!("{window} min free and nothing fits: review a PR or clear your inbox."),
        ask: None,
        read_feed,
    })
}

/// `planner.next_step(live_plan=plan)`, and whether it read the feed.
fn next_step(
    ctx: &Context,
    loaded: &Loaded,
    ids: &[String],
    results: &[J],
    at: DateTime<FixedOffset>,
) -> Option<(Vec<(&'static str, J)>, bool)> {
    let planner = &loaded.planner;
    let (day, now) = (loaded.day_plan.day.0, loaded.day_plan.now);
    let kind = |kind: &str| ("kind", json::s(kind));
    let upcoming = || planner.inputs.calendar.day(day).iter();
    let window = match planner.moment(day, now) {
        moment @ (Moment::Away | Moment::Meeting) => {
            let current = upcoming().find(|m| m.start <= now && now < m.end)?;
            let line =
                "You are in a meeting. Afterwards, log any decision with `careerbrew work note`.";
            let next = vec![
                kind("meeting"),
                (
                    "text",
                    json::s(if matches!(moment, Moment::Away) {
                        careerbrew_day::planner::AWAY
                    } else {
                        line
                    }),
                ),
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
        Some(NextTask::Fallback(ri)) => {
            let ranked = &planner.ranked[ri];
            let task = &planner.tasks[ranked.task];
            vec![
                kind("task"),
                ("task", json::s(&task.id)),
                ("title", json::s(&task.title)),
                (
                    "text",
                    json::s(format!("{window} min free: {} fits.", task.id)),
                ),
                (
                    "plain",
                    json::s(format!("{window} min free: this task fits.")),
                ),
                ("reason", json::s(planner.reason(ranked))),
            ]
        }
        None => {
            let work_left =
                (planner::at(day, 0, planner.inputs.end_min) - now).div_euclid(60_000_000);
            let shown = advice(ctx, results, at, window, window.min(work_left))?;
            let read_feed = shown.read_feed;
            return Some((shown.fields(), read_feed));
        }
    };
    Some((next, false))
}

/// Only personal lessons get a separate card. Its Practice link is personal-only.
fn daily_lesson(ctx: &Context, dist: &Path, next: &mut J) -> Option<Option<J>> {
    let repo = crate::tutor_views::repo(dist)?;
    let public = crate::tutor_views::public_dir(dist)?;
    let Some(lesson) = crate::teach_view::daily_lesson(ctx, repo, public)? else {
        return Some(None);
    };
    if lesson.get("work")?.as_bool()? {
        let title = lesson.get("title")?.as_str()?;
        let why = lesson.get("why")?.as_str()?;
        let line = format!("Today's lesson: {title} {why} Run careerbrew teach next --daily");
        // Today shows the plain detail only under a title. Keep the original
        // instruction visible for both titled tasks and text-only advice.
        let instruction = text(next, "text")?;
        let (heading, detail) = if text(next, "title").is_some() {
            let existing = text(next, "plain").unwrap_or(instruction);
            (None, format!("{existing} {line}"))
        } else {
            (Some(json::s(instruction)), line)
        };
        let J::Obj(fields) = next else { return None };
        if let Some(title) = heading {
            put(fields, "title", title);
        }
        put(fields, "plain", json::s(detail));
        return Some(None);
    }
    let part = |key: &str| Some(json::s(lesson.get(key)?.as_str()?));
    Some(Some(json::obj(vec![
        ("kind", part("kind")?),
        ("title", part("title")?),
        ("why", part("why")?),
    ])))
}

/// The body of `GET /api/today`, or None to forward.
pub(crate) fn today(ctx: &Context, request: crate::plan_views::Request<'_, '_>) -> Option<J> {
    let dist = request.dist;
    let at = focus_views::clock(ctx)?;
    let loaded = load(ctx, request, &at, 1)?;
    let labels = Labels::load(&ctx.root, &loaded.planner)?;
    let planner = &loaded.planner;
    let (day, now) = (loaded.day_plan.day.0, loaded.day_plan.now);
    let iso = planner::iso_day(day);

    let built = planner.build(day, now);
    let file = planner.plan_canon(day, &built, &|wall| plan_wall_time(&ctx.root, wall))?;
    let path = ctx.root.join(format!("day/plan-{iso}.json"));
    // An unreadable saved plan is rebuilt, as Python does.
    let same = match ctx.store().read_json(&path, Canon::Null, false) {
        Ok(saved) => careerbrew_day::planner::same_plan(&saved, &file)?,
        Err(_) => false,
    };
    let plan = label_plan(goals_act::plan_answer(&file)?, &loaded, &labels)?;

    let results = rows(ctx, &iso)?;
    let (mut next, read_feed) = next_step(ctx, &loaded, &planner.ids(day, &built), &results, at)?;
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

    let outlook = crate::setup_views::today_outlook(ctx, planner.inputs.calendar.errors_on(day));
    let budget = crate::setup_views::budget_warning(ctx);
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
    let mut next = json::obj(next);
    let lesson = daily_lesson(ctx, dist, &mut next);
    let mut out = vec![
        ("plan", plan),
        ("next", next),
        ("results", J::List(shown)),
        ("summary", summary),
        ("feed_health", health),
    ];
    if let Some(step) = outlook {
        out.push(step);
    }
    if let Some(warning) = budget {
        out.push(("budget_warning", json::s(warning)));
    }
    if let Some(notice) = crate::review_view::last_notice(&ctx.store()) {
        out.push(("review_notice", json::s(notice)));
    }
    match lesson {
        Some(Some(lesson)) => out.push(("lesson", lesson)),
        Some(None) => {}
        None => out.push((
            "lesson_error",
            json::s("Check your saved lesson and study settings, then retry."),
        )),
    }
    Some(json::obj(out))
}

#[cfg(test)]
mod open_ask_tests {
    use super::first_ask;

    use serde_json::{json, Value};

    fn row(id: &str, kind: &str, minute: u8, url: &str) -> Value {
        let at = format!("2026-11-20T09:{minute:02}:00+00:00");
        json!({"id": id, "kind": kind, "at": at, "title": id, "url": url})
    }

    #[test]
    fn only_an_ask_that_fits_and_opens_safely_is_offered() {
        let at = careerbrew_vault::clock::aware_at("2026-11-20T09:30:00+00:00").unwrap();
        let safe = "https://example.com/a";
        for url in ["javascript:alert(1)", "https://user:word@example.com/a", ""] {
            assert_eq!(first_ask(&[row("a", "dm", 1, url)], at, 30), None, "{url}");
        }
        assert_eq!(first_ask(&[row("a", "dm", 45, safe)], at, 30), None);
        let mut untimed = row("a", "dm", 1, safe);
        untimed["at"] = json!("soon");
        assert_eq!(first_ask(&[untimed], at, 30), None);
        for (kind, minutes) in [("review", 10), ("dm", 5)] {
            let rows = [row("a", kind, 1, safe)];
            assert_eq!(first_ask(&rows, at, minutes), Some(("a", safe, minutes)));
            assert_eq!(first_ask(&rows, at, minutes - 1), None, "{kind}");
        }
        let rows = [
            row("c", "dm", 1, safe),
            row("b", "dm", 1, safe),
            row("a", "dm", 2, safe),
        ];
        assert_eq!(first_ask(&rows, at, 30), Some(("b", safe, 5)));
    }
}
