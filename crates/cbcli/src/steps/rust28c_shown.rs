//! `work focus` on the owner's terminal (#1634): each horizon's title and
//! why, as `work/focus.py` words them. It reads only; the caller writes.
use super::super::rust18::{plain_repr, py_g};
use super::Home;
use careerbrew_career::promo::Row;
use careerbrew_career::py::percent;
use careerbrew_day::focus;
use careerbrew_day::loader::{plan_time, DayPlan, Plan};
use careerbrew_day::planner as plan;
use serde_json::Value;
use std::path::Path;

/// A horizon's first item (title, why), and the line for an empty one.
pub(super) struct Horizon {
    pub(super) label: &'static str,
    pub(super) item: Option<(String, String)>,
    pub(super) empty: String,
}

/// `focus._due_text`.
fn due_text(days: i64) -> String {
    let plural = |n: i64| if n == 1 { "" } else { "s" };
    match days {
        d if d < 0 => format!("overdue by {} day{}", -d, plural(-d)),
        0 => "due today".into(),
        d => format!("due in {d} day{}", plural(d)),
    }
}

/// `focus._task_why`: the numbers `rank` used, and the task's rank.
fn task_why(planner: &plan::Planner, ri: usize, day: i64) -> Option<String> {
    let task = &planner.tasks[planner.ranked[ri].task];
    let parts = planner.parts(ri);
    let due = task
        .due
        .as_deref()
        .and_then(|d| plan::saved_due_days(d, day));
    let urgency = match due.filter(|d| *d <= 2) {
        Some(days) => format!(
            "urgency {} + 3 because it is {}",
            py_g(parts.urgency + 3.0 - 3.0)?,
            due_text(days)
        ),
        None => format!("urgency {}", py_g(parts.urgency)?),
    };
    let bonus = if parts.bonus == 0.0 {
        String::new()
    } else {
        format!(
            " + promotion bonus {} for {}",
            py_g(parts.bonus)?,
            parts.competencies.join(", ")
        )
    };
    Some(format!(
        "score {} = (impact {} + {urgency}{bonus}) / sqrt({}h); rank {} of {} open tasks by value per hour",
        plain_repr(parts.score)?,
        py_g(parts.impact)?,
        py_g(task.est.max(0.25))?,
        ri + 1,
        planner.ranked.len()
    ))
}

/// A block's why: the task's numbers, else the gate's own reason.
fn block_why(planner: &plan::Planner, id: &str, day: i64, today: i64) -> Option<String> {
    match planner.ranked_of(id) {
        Some(ri) => task_why(planner, ri, today),
        None => planner
            .gates(day)
            .iter()
            .find(|g| g.id == id)
            .map(|g| g.reason.clone()),
    }
}

/// `planner.next_step` as `focus._now` words it.
fn right_now(
    planner: &plan::Planner,
    day_plan: &DayPlan,
    home: &Home,
    parts: &focus::Build,
) -> Option<(String, String)> {
    let day = day_plan.day.0;
    let pair = |title: String, why: &str| Some((title, why.to_string()));
    let window = match planner.moment(day, day_plan.now) {
        plan::Moment::Away => return pair(plan::AWAY.into(), plan::AWAY),
        plan::Moment::Meeting => return pair(
            "You are in a meeting. Afterwards, log any decision with `careerbrew work note`".into(),
            "You are in a meeting until it ends; the best use is to capture decisions while fresh.",
        ),
        plan::Moment::Prepare(minutes) => {
            return pair(
                format!("Meeting in {minutes} min: skim its agenda and write one question"),
                "A meeting starts soon; a 5-minute prep beats starting deep work you must drop.",
            )
        }
        plan::Moment::Free(window) => window,
    };
    if window <= 0 {
        return pair(
            "Work hours are over. Run `careerbrew day results` to review the day".into(),
            "Your work hours are over; reviewing the day keeps tomorrow's plan honest.",
        );
    }
    let titled = |text: String, title: &str| match title {
        "" => text,
        title => format!("{text}: {title}"),
    };
    let (ri, text) = match parts.now_task {
        None => {
            return pair(
                format!("{window} min free and nothing fits: review a PR or clear your inbox"),
                "No planned task fits the free window; small tasks use it without breaking focus later.",
            )
        }
        Some(plan::NextTask::Gate { index, free }) => {
            let gate = &planner.gates(day)[index];
            // A kept plan's block keeps its own title, and a study block
            // its own reason.
            let (title, reason) = match &home.plan {
                Plan::Kept(ids, reasons) => {
                    let title = &home.block_titles.iter().find(|b| b.0 == gate.id)?.1;
                    let reason = if gate.project.is_some() {
                        gate.reason.clone()
                    } else {
                        let at = ids.iter().position(|id| *id == gate.id)?;
                        reasons.get(at)?.clone()?
                    };
                    (title.clone(), reason)
                }
                Plan::Missing | Plan::Unusable => (gate.title.clone(), gate.reason.clone()),
            };
            let (text, fallback) = if gate.project.is_some() {
                (
                    format!("Close this prep gate now ({free} min free)"),
                    "An event is near and its prep is not done: an open readiness gate comes before other work.",
                )
            } else {
                (
                    format!("Study now ({window} min free): open Teach me for the step"),
                    "Your upcoming goal's study block comes first in today's plan.",
                )
            };
            let why = if reason.is_empty() {
                fallback.to_string()
            } else {
                reason
            };
            return Some((titled(text, &title), why));
        }
        Some(plan::NextTask::Planned(ri) | plan::NextTask::Urgent(ri)) => {
            (ri, format!("Work on it now ({window} min free)"))
        }
        Some(plan::NextTask::Fallback(ri)) => (ri, format!("{window} min free: this task fits")),
    };
    let title = &planner.tasks[planner.ranked[ri].task].title;
    Some((titled(text, title), task_why(planner, ri, day)?))
}

/// The first block of a fresh build of today.
fn today_item(
    root: &Path,
    planner: &plan::Planner,
    day_plan: &DayPlan,
) -> Option<Option<(String, String)>> {
    let day = day_plan.day.0;
    let built = planner.build(day, day_plan.now);
    let (title, start, end) = if let Some(&(i, start, end)) = built.gates.first() {
        (&planner.gates(day)[i].title, start, end)
    } else if let Some(&(ri, start, end)) = built.schedule.first() {
        (&planner.tasks[planner.ranked[ri].task].title, start, end)
    } else {
        return Some(None);
    };
    let clock = |wall: i64| plan_time(root, wall)?.get(11..16).map(str::to_string);
    let id = planner.ids(day, &built).into_iter().next()?;
    Some(Some((
        format!("{title} ({}–{})", clock(start)?, clock(end)?),
        block_why(planner, &id, day, day)?,
    )))
}

/// This week's first item, with the day it is planned on.
fn week_item(
    planner: &plan::Planner,
    today: i64,
    parts: &focus::Build,
) -> Option<Option<(String, String)>> {
    let (Some((id, title)), Some(day)) = (&parts.week_first, parts.week_day) else {
        return Some(None);
    };
    let date = chrono::NaiveDate::parse_from_str(&plan::iso_day(day), "%Y-%m-%d").ok()?;
    let why = format!(
        "planned for {} {date}, the first workday with room; {}",
        date.format("%a"),
        block_why(planner, id, day, today)?
    );
    Some(Some((title.clone(), why)))
}

/// This month's first item: due within 31 days, else too big for one day.
fn month_item(
    planner: &plan::Planner,
    today: i64,
    parts: &focus::Build,
) -> Option<Option<(String, String)>> {
    let Some(ri) = parts.month_first else {
        return Some(None);
    };
    let task = &planner.tasks[planner.ranked[ri].task];
    let soon = task.due.as_deref().and_then(|due| {
        let days = plan::saved_due_days(due, today).filter(|d| *d <= 31)?;
        Some(format!("{} ({due})", due_text(days)))
    });
    let reason = match soon {
        Some(reason) => reason,
        None => format!(
            "{}h is too big for one day: split it and book focus blocks",
            py_g(task.est)?
        ),
    };
    Some(Some((
        task.title.clone(),
        format!("{reason}; {}", task_why(planner, ri, today)?),
    )))
}

/// A ladder number as Python prints the stored value.
fn number(value: &Value) -> Option<String> {
    match value.as_i64() {
        Some(n) => Some(n.to_string()),
        None => plain_repr(value.as_f64()?),
    }
}

fn row<'a>(rows: &'a [Row], id: &str) -> Option<&'a Row> {
    rows.iter().find(|r| r.id == id)
}

/// This quarter, This year and This company for the effective ladder.
fn ladder_items(
    root: &Path,
    planner: &plan::Planner,
    parts: &focus::Build,
) -> Option<[Option<(String, String)>; 3]> {
    let (ladder_id, level) = planner.inputs.promotion_target();
    let asm =
        careerbrew_career::promo::assess(ladder_id, level, &careerbrew_teacher::now_local(root))
            .ok()?;
    let ladders = careerbrew_career::promo::ladders().ok()?;
    let ladder = ladders.get(ladder_id)?;

    let quarter = if let Some((id, title)) = &parts.quarter_first {
        let gap = row(&asm.rows, id)?;
        let competency = ladder["competencies"]
            .as_array()?
            .iter()
            .find(|c| c["id"].as_str() == Some(id.as_str()))?;
        let effort = match competency.get("effort") {
            Some(value) => number(value)?,
            None => "2".into(),
        };
        Some((
            title.clone(),
            format!(
                "priority {} = weight {} x (1 - coverage {}) / effort {effort}: the most promotion value per unit of effort",
                plain_repr(gap.priority)?, number(&gap.weight)?, percent(gap.coverage)
            ),
        ))
    } else {
        None
    };
    let year = if let Some(id) = &parts.year_first {
        let short = row(&asm.rows, id)?;
        let window = ladder
            .get("window_months")
            .map_or(Some(12), Value::as_i64)?;
        Some((
            format!("Reach the {level} bar in {}", short.name),
            format!(
                "{} of {} pieces of evidence ({}); weight {}. A promotion needs every competency at the bar within {window} months; after this quarter's gaps, this is the largest weighted shortfall: start collecting evidence now.",
                py_g(short.credit)?, py_g(short.need)?, percent(short.coverage), number(&short.weight)?
            ),
        ))
    } else {
        None
    };
    let company = if let Some(id) = &parts.company_first {
        let top = row(&asm.rows, id)?;
        let tied = asm
            .rows
            .iter()
            .filter(|r| r.weight_f == top.weight_f)
            .count();
        let tie = match tied {
            0 | 1 => String::new(),
            n => format!(
                ", tied with {} other{}; lowest coverage first",
                n - 1,
                if n == 2 { "" } else { "s" }
            ),
        };
        let end = if top.coverage >= 1.0 {
            ": the bar is met, so keep the evidence fresh.".to_string()
        } else {
            format!(
                ": the highest-weighted competencies count most toward overall coverage ({} now).",
                percent(asm.overall)
            )
        };
        let weight = number(&top.weight)?;
        let why = if asm.origin.starts_with("plugin:") {
            format!(
                "Your company's ladder gives {} the top weight ({weight}{tie})",
                top.name
            )
        } else {
            format!("The generic ladder gives {} the top weight ({weight}{tie}); install your company plugin for its real rubric", top.name)
        };
        Some((
            format!(
                "Be known for {} ({} of the {level} bar)",
                top.name,
                percent(top.coverage)
            ),
            format!("{why}{end}"),
        ))
    } else {
        None
    };
    Some([quarter, year, company])
}

/// Python's words for a ladder or target level that cannot be used.
fn ladder_fault(root: &Path, planner: &plan::Planner) -> Option<String> {
    let (ladder_id, level) = planner.inputs.promotion_target();
    let now = careerbrew_teacher::now_local(root);
    careerbrew_career::promo::assess(ladder_id, level, &now)
        .err()
        .filter(|error| error.class == "LadderError")
        .map(|error| format!("Fix the ladder first: {}", error.message))
}

/// The line of each ladder horizon that has nothing: with a ladder that cannot
/// be used, the reason, as in Python.
pub(super) fn ladder_empty(root: &Path, planner: &plan::Planner) -> Option<[String; 3]> {
    if let Some(line) = ladder_fault(root, planner) {
        return Some([line.clone(), line.clone(), line]);
    }
    let (ladder_id, level) = planner.inputs.promotion_target();
    let ladders = careerbrew_career::promo::ladders().ok()?;
    let ladder = ladders.get(ladder_id)?;
    let company = if ladder["origin"].as_str()?.starts_with("plugin:") {
        "Your company ladder has no weighted competencies: add them to the plugin's ladder, then `careerbrew plugin refresh`."
    } else {
        "Install your company plugin: `careerbrew plugin new <company>`."
    };
    Some([
        format!("Every competency meets the {level} bar: ask your manager to start the promotion process."),
        format!("Beyond this quarter's gaps you meet the {level} bar: pick the next level and set target_level with `careerbrew data edit settings.yaml`."),
        company.to_owned(),
    ])
}

/// The seven horizons, in Python's order. None hands the command over.
pub(super) fn horizons(
    root: &Path,
    planner: &plan::Planner,
    day_plan: &DayPlan,
    home: &Home,
    parts: &focus::Build,
    hint: Option<(String, String)>,
) -> Option<Vec<Horizon>> {
    let today = day_plan.day.0;
    let [quarter, year, company] = match ladder_fault(root, planner) {
        Some(_) => [None, None, None],
        None => ladder_items(root, planner, parts)?,
    };
    let [quarter_empty, year_empty, company_empty] = ladder_empty(root, planner)?;
    let at = |label, item, empty: &str| Horizon {
        label,
        item,
        empty: empty.to_owned(),
    };
    Some(vec![
        at(
            "Right now",
            Some(match hint {
                Some(hint) => hint,
                None => right_now(planner, day_plan, home, parts)?,
            }),
            "",
        ),
        at(
            "Today",
            today_item(root, planner, day_plan)?,
            "Add a task with hours (Week view) and today gets a time-blocked plan.",
        ),
        at(
            "This week",
            week_item(planner, today, parts)?,
            "Nothing beyond today fits this week: add tasks with due dates.",
        ),
        at(
            "This month",
            month_item(planner, today, parts)?,
            "No task is due within 31 days or bigger than a day.",
        ),
        at("This quarter", quarter, &quarter_empty),
        at("This year", year, &year_empty),
        at("This company", company, &company_empty),
    ])
}
