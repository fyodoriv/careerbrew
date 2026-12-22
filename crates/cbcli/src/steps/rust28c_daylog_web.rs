//! `GET /api/daylog` for the native web front (#1368): `server.daylog_view()`.
//!
//! The front runs this binary for it, because the planner loader lives here.
//! None hands the request to Python. A refusal after the log is saved costs
//! one more save of the same text there.
use super::{daylog, emit, Ctx, F};
use crate::{events, registry::Registry, Env};
use careerbrew_day::pm_report;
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

/// The `work.ladder_grade` row of the grade `pm_report` made; an unknown
/// ladder gives no grade and no row.
fn grade_event(ctx: &Ctx, ladder: &Value) -> Option<()> {
    let Some(coverage) = ladder.get("coverage").and_then(Value::as_array) else {
        return Some(());
    };
    let count = |want: &str| {
        let rows = coverage.iter().filter(|row| row["coverage"] == want);
        i64::try_from(rows.count()).ok()
    };
    let lines = ladder["lines"].as_array()?.len();
    emit(
        ctx,
        "work.ladder_grade",
        &[
            ("lines", F::I(i64::try_from(lines).ok()?)),
            ("none", F::I(count("none")?)),
            ("status", F::S("ok")),
            ("strong", F::I(count("strong")?)),
        ],
    );
    Some(())
}

/// The response body of `GET /api/daylog`, as Python's handler writes it.
pub fn web_daylog() -> Option<String> {
    let env = Env {
        columns: None,
        stdout_is_terminal: false,
        caps: events::Caps::from_env(|key| std::env::var(key).ok()),
    };
    let reg = Registry::load().ok()?;
    let root = env.caps.data_root()?;
    let ctx = Ctx {
        env: &env,
        root,
        reg: &reg,
    };
    if ctx.team_defaults_present() {
        return None;
    }
    let saved = daylog::save_today(&ctx, super::wall_now(&ctx)?, false, true)??;
    let workday = |date| daylog::is_workday(&saved.work_days, date);
    let settings = pm_report::Settings {
        title: &saved.title,
        via: saved.via,
        to: &saved.to,
        // `planner` accepts no Slack source: the source lists are empty.
        slack_source: false,
        // `settings` accepts these values only.
        ladder: ("generic-swe", "senior"),
    };
    let pm = pm_report::report(&ctx.root, &saved.day, &settings, &[], &workday).ok()?;
    grade_event(&ctx, &pm["ladder"])?;
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    let J::Obj(inbox) = careerbrew_web::day_views::inbox_get(&vault)? else {
        return None;
    };
    let history = crate::steps::rust18::log_history(&ctx.root.join("day"))?;
    let mut body = vec![
        ("log".to_owned(), ordered(&saved.day, LOG_KEYS)?),
        ("markdown".to_owned(), json::s(saved.text)),
        ("pm".to_owned(), ordered(&pm, PM_KEYS)?),
    ];
    body.extend(inbox);
    body.push((
        "history".to_owned(),
        J::List(history.into_iter().map(json::s).collect()),
    ));
    Some(json::dumps(&J::Obj(body)))
}
