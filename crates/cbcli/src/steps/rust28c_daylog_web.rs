//! `GET /api/daylog` for the native web front (#1368): `server.daylog_view()`.
//!
//! The front runs this binary for it, because the planner loader lives here.
//! None hands the request to Python, so every check runs before the first
//! write: a refusal leaves the folder and the event log as they were.
use super::{daylog, emit, Ctx, DayPlan, F};
use crate::{events, registry::Registry, Env};
use careerbrew_day::pm_report;
use careerbrew_vault::canon::Canon;
use careerbrew_vault::transfer::Context;
use careerbrew_web::json::{self, J};
use serde_json::Value;

/// The keys of the log and its rows, each in the order Python adds them.
/// One list serves every object: no two of them disagree on an order.
const LOG_KEYS: &[&str] = &[
    "day",
    "tomorrow",
    "Shipped",
    "Meetings",
    "Notes",
    "Other work",
    "done",
    "planned",
    "today_holds",
    "signal",
    "channel",
    "task",
    "title",
    "due",
    "kind",
    "url",
    "repo",
    "project",
    "priority",
    "why",
    "related",
    "at",
    "event",
    "history",
    "draft",
    "state",
    "merged_at",
    "led",
    "recurring",
    "meeting_summary",
    "blockers",
    "risks",
    "housekeeping",
    "questions",
    "advice",
    "details",
    "later_today",
    "signals",
];

/// The same for `pm_report`'s answer.
const PM_KEYS: &[&str] = &[
    "subject",
    "body",
    "draft",
    "edited",
    "updated_at",
    "via",
    "slack_configured",
    "to",
    "left_out",
    "cut_context",
    "schema",
    "candidates",
    "label",
    "aliases",
    "spelling",
    "norm",
    "recorded_at",
    "report_day",
    "date_basis",
    "ladder",
    "level",
    "id",
    "name",
    "rule",
    "lines",
    "line",
    "dims",
    "coverage",
    "suggestions",
    "hint",
    "note",
    "fix",
    "why",
    "checks",
];

/// `value` with its object keys in `keys`' order. None for a key with no
/// place there.
fn ordered(value: &Value, keys: &[&str]) -> Option<J> {
    Some(match value {
        Value::Null => J::Null,
        Value::Bool(b) => J::Bool(*b),
        Value::Number(n) if n.is_i64() || n.is_u64() => J::Num(n.to_string()),
        Value::Number(_) => return None,
        Value::String(s) => J::Str(s.clone()),
        Value::Array(items) => J::List(
            items
                .iter()
                .map(|item| ordered(item, keys))
                .collect::<Option<_>>()?,
        ),
        Value::Object(map) => {
            let mut rows = map
                .iter()
                .map(|(key, value)| Some((keys.iter().position(|k| k == key)?, key, value)))
                .collect::<Option<Vec<_>>>()?;
            rows.sort_by_key(|row| row.0);
            J::Obj(
                rows.into_iter()
                    .map(|(_, key, value)| Some((key.clone(), ordered(value, keys)?)))
                    .collect::<Option<_>>()?,
            )
        }
    })
}

/// The counts of the `work.ladder_grade` row of the grade `pm_report` made:
/// lines, none, strong. An unknown ladder gives no grade and no row.
fn grade_counts(ladder: &Value) -> Option<Option<[i64; 3]>> {
    let Some(coverage) = ladder.get("coverage").and_then(Value::as_array) else {
        return Some(None);
    };
    let count = |want: &str| {
        let rows = coverage.iter().filter(|row| row["coverage"] == want);
        i64::try_from(rows.count()).ok()
    };
    let lines = i64::try_from(ladder["lines"].as_array()?.len()).ok()?;
    Some(Some([lines, count("none")?, count("strong")?]))
}

/// The response body of `GET /api/daylog`, as Python's handler writes it.
pub fn web_daylog() -> Option<String> {
    let out = run(false, true, daylog::Preview::default());
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open("/tmp/careerbrew-web-handoffs.trace")
    {
        let _ = std::io::Write::write_all(
            &mut f,
            format!("web {} done {}\n", std::process::id(), out.is_some()).as_bytes(),
        );
    }
    out
}

/// Read the calendar under the decision lock and reuse it through both log saves.
pub(super) struct DecisionCalendar {
    pub wall: i64,
    pub calendar: careerbrew_day::meetings::Calendar,
}

impl DecisionCalendar {
    pub(super) fn preview(&self) -> daylog::Preview {
        daylog::Preview {
            wall: Some(self.wall),
            calendar: Some(self.calendar.clone()),
            ..daylog::Preview::default()
        }
    }
}

pub(super) fn after_inbox_decision(calendar: &DecisionCalendar) -> Option<String> {
    run(false, true, calendar.preview())
}

pub(super) fn ready(ctx: &Ctx, vault: &Context) -> Option<DecisionCalendar> {
    if !super::planner_policy(ctx)? {
        return None;
    }
    let wall = super::wall_now(ctx)?;
    let mut plan = DayPlan::new(wall);
    plan.remote_calendars = true;
    plan.outlook_refresh_started = Some(Default::default());
    let calendar = careerbrew_day::loader::calendar(&ctx.root, &vault.store(), &plan)?;
    let snapshot = DecisionCalendar { wall, calendar };
    run(true, true, snapshot.preview())?;
    Some(snapshot)
}

/// Check the prospective plan before an Inbox decision saves its task or feed files.
pub(super) fn ready_with_changes(
    tasks: Option<&[Canon]>,
    feed: Option<&[Canon]>,
    goals: Option<Vec<serde_json::Value>>,
    projects: Option<Canon>,
    calendar: &DecisionCalendar,
) -> Option<()> {
    let values = |rows: &[Canon]| {
        rows.iter()
            .map(careerbrew_setup::value::from_canon)
            .collect()
    };
    let preview = daylog::Preview {
        tasks: tasks.map(values),
        feed: feed.map(values),
        goals,
        projects,
        ..calendar.preview()
    };
    run(true, true, preview).map(|_| ())
}

fn run(dry: bool, remote_calendars: bool, preview: daylog::Preview) -> Option<String> {
    let env = Env {
        columns: None,
        stdout_is_terminal: false,
        caps: events::Caps::from_env(|key| std::env::var(key).ok()),
    };
    let reg = Registry::load().ok()?;
    let root = env.caps.data_root()?;
    let ctx = Ctx {
        reason: Default::default(),
        env: &env,
        root,
        reg: &reg,
    };
    let vault = Context::from_env().ok()?;
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open("/tmp/careerbrew-web-handoffs.trace")
    {
        let _ = std::io::Write::write_all(
            &mut f,
            format!("web {} vault\n", std::process::id()).as_bytes(),
        );
    }
    let slack_source = has_slack_source(&ctx, &vault)?;
    // The inbox and the kept days are read first: the save changes neither,
    // but for today's own log.
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open("/tmp/careerbrew-web-handoffs.trace")
    {
        let _ = std::io::Write::write_all(
            &mut f,
            format!("web {} slack\n", std::process::id()).as_bytes(),
        );
    }
    let J::Obj(inbox) = careerbrew_web::day_views::inbox_get(&vault)? else {
        return None;
    };
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open("/tmp/careerbrew-web-handoffs.trace")
    {
        let _ = std::io::Write::write_all(
            &mut f,
            format!("web {} inbox\n", std::process::id()).as_bytes(),
        );
    }
    let days = ctx.root.join("day");
    let mut history = if days.try_exists().ok()? {
        crate::steps::rust18::log_history(&days)?
    } else {
        Vec::new()
    };
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open("/tmp/careerbrew-web-handoffs.trace")
    {
        let _ = std::io::Write::write_all(
            &mut f,
            format!("web {} history\n", std::process::id()).as_bytes(),
        );
    }
    let wall = preview.wall.or_else(|| super::wall_now(&ctx))?;
    let passed = std::cell::Cell::new(false);
    let staged_projects = preview
        .projects
        .as_ref()
        .map(careerbrew_setup::value::from_canon);
    let staged = pm_report::StagedInputs {
        tasks: preview.tasks.as_deref(),
        projects: staged_projects.as_ref().map(|value| &value["projects"]),
    };
    let check = |saved: &daylog::Saved| {
        let workday = |date| daylog::is_workday(&saved.work_days, date);
        let settings = pm_report::Settings {
            title: &saved.title,
            via: saved.via,
            to: &saved.to,
            slack_source,
            ladder: (&saved.promotion.0, &saved.promotion.1),
        };
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open("/tmp/careerbrew-web-handoffs.trace")
        {
            let _ = std::io::Write::write_all(
                &mut f,
                format!("web {} check\n", std::process::id()).as_bytes(),
            );
        }
        let pm = pm_report::draft_in(
            &ctx.root,
            &saved.day,
            &settings,
            &saved.ranked,
            &workday,
            staged,
        )
        .ok()?;
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open("/tmp/careerbrew-web-handoffs.trace")
        {
            let _ = std::io::Write::write_all(
                &mut f,
                format!("web {} draft\n", std::process::id()).as_bytes(),
            );
        }
        let grade = grade_counts(&pm.answer["ladder"])?;
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open("/tmp/careerbrew-web-handoffs.trace")
        {
            let _ = std::io::Write::write_all(
                &mut f,
                format!("web {} grade\n", std::process::id()).as_bytes(),
            );
        }
        let log = ordered(&saved.day, LOG_KEYS)?;
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open("/tmp/careerbrew-web-handoffs.trace")
        {
            let _ = std::io::Write::write_all(
                &mut f,
                format!("web {} log\n", std::process::id()).as_bytes(),
            );
        }
        let J::Obj(report) = ordered(&pm.answer, PM_KEYS)? else {
            return None;
        };
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open("/tmp/careerbrew-web-handoffs.trace")
        {
            let _ = std::io::Write::write_all(
                &mut f,
                format!("web {} report\n", std::process::id()).as_bytes(),
            );
        }
        if dry {
            passed.set(true);
            return None;
        }
        // The first write of the run, and it leaves no event row.
        pm.remember(&ctx.root).ok()?;
        Some((pm, grade, log, report))
    };
    let saved = daylog::save_web(&ctx, wall, remote_calendars, &preview, check);
    if dry {
        return passed.get().then(String::new);
    }
    let (saved, (pm, grade, log, mut report)) = saved??;
    // No refusal from here: Python would repeat the event rows.
    let updated = pm.updated_at(&ctx.root).unwrap_or_default();
    for (key, value) in &mut report {
        if key == "updated_at" {
            *value = json::s(updated.clone());
        }
    }
    if let Some([lines, none, strong]) = grade {
        emit(
            &ctx,
            "work.ladder_grade",
            &[
                ("lines", F::I(lines)),
                ("none", F::I(none)),
                ("status", F::S("ok")),
                ("strong", F::I(strong)),
            ],
        );
    }
    history.push(DayPlan::new(wall).day.to_string());
    history.sort();
    history.dedup();
    history.reverse();
    history.truncate(60);
    let mut body = vec![
        ("log".to_owned(), log),
        ("markdown".to_owned(), json::s(saved.text)),
        ("pm".to_owned(), J::Obj(report)),
    ];
    body.extend(inbox);
    body.push((
        "history".to_owned(),
        J::List(history.into_iter().map(json::s).collect()),
    ));
    Some(json::dumps(&J::Obj(body)))
}

/// `_slack_source()`: a Slack row of the owner's sources, of `careerbrew
/// connect` or of a plugin turns on the draft's Send button. No connector runs
/// here, and Outlook still uses the day planner's calendar preflight.
fn has_slack_source(ctx: &Ctx, vault: &Context) -> Option<bool> {
    use careerbrew_day::loader::{evidence_source_rows, field};
    use careerbrew_setup::plugins;
    // The last removed plugin can leave a valid empty lock without a folder.
    if ctx.plugins_present()
        && super::plugin_folder_missing(ctx)
        && !plugins::lock_entries(&plugins::lock(vault).ok()?)
            .ok()?
            .is_empty()
    {
        return None;
    }
    Some(
        evidence_source_rows(vault)?
            .iter()
            .any(|row| matches!(field(row, "kind"), Some(Canon::Str(kind)) if kind == "slack")),
    )
}
