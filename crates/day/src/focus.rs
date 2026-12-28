//! `work/focus.py` `build` over the native planner: the ids and titles of the
//! horizons `work focus` and the day log print. It writes nothing; the caller
//! keeps `next_step`'s plan and emits the `day.plan` rows in Python's order.

use crate::planner::{self as plan, DAY_US};
use careerbrew_vault::canon::Canon;
use chrono::{DateTime, FixedOffset};

/// What `next_step` reads from today's saved plan.
pub struct Saved<'a> {
    /// The task of each kept block, in plan order.
    pub ids: &'a [String],
    /// Kept study blocks: each id and its planned end (local wall-clock
    /// microseconds).
    pub study_ends: &'a [(String, i64)],
}

/// One build at `now`.
pub struct Build {
    /// Right now: `next_step`'s pick; None after work hours.
    pub now_task: Option<plan::NextTask>,
    /// The plan `next_step` builds and keeps, and its item count.
    pub kept: Option<(Canon, usize)>,
    /// Items of the Today horizon's fresh build.
    pub today_n: usize,
    pub today_first: Option<String>,
    /// This week's first item: id and title.
    pub week_first: Option<(String, String)>,
    /// The day that item is planned on.
    pub week_day: Option<i64>,
    /// This month's first item, by ranked index.
    pub month_first: Option<usize>,
    /// This quarter's first item: competency id and title.
    pub quarter_first: Option<(String, String)>,
    /// This year's first competency id.
    pub year_first: Option<String>,
    /// This company's first competency id.
    pub company_first: Option<String>,
}

impl Build {
    /// `day.log.build`'s focus advice: This week, then This quarter.
    pub fn advice(&self) -> Vec<String> {
        [
            ("This week", &self.week_first),
            ("This quarter", &self.quarter_first),
        ]
        .into_iter()
        .filter_map(|(label, item)| item.as_ref().map(|(_, title)| format!("{label}: {title}")))
        .collect()
    }
}

/// The promotion horizons of the effective ladder.
#[derive(Default)]
struct Ladder {
    quarter: Option<(String, String)>,
    year: Option<String>,
    company: Option<String>,
}

fn ladder(inputs: &plan::Inputs, at: &DateTime<FixedOffset>) -> Option<Ladder> {
    let (id, level) = inputs.promotion_target();
    match careerbrew_career::promo::assess(id, level, at) {
        Ok(assessment) => Some(horizons(&assessment)),
        Err(error) if inputs.promotion.is_some() && error.class == "LadderError" => {
            Some(Ladder::default())
        }
        Err(_) => None,
    }
}

/// The quarter, year and company competencies of one assessment.
fn horizons(asm: &careerbrew_career::promo::Assessment) -> Ladder {
    let gaps = careerbrew_career::promo::gaps(asm);
    let quarter = gaps.first().map(|gap| {
        let how = if gap.how_to_close.is_empty() {
            "add evidence for this competency"
        } else {
            &gap.how_to_close
        };
        (gap.id.clone(), format!("{}: {how}", gap.name))
    });
    // This year skips both of This quarter's gaps.
    let taken: Vec<&str> = gaps.iter().take(2).map(|g| g.id.as_str()).collect();
    let short = |r: &careerbrew_career::promo::Row| (r.need - r.credit) * r.weight_f;
    let year = asm
        .rows
        .iter()
        .filter(|r| r.coverage < 1.0 && !taken.contains(&r.id.as_str()))
        .min_by(|a, b| short(b).total_cmp(&short(a)).then_with(|| a.id.cmp(&b.id)))
        .map(|r| r.id.clone());
    let top = asm.rows.iter().map(|r| r.weight_f).fold(0.0, f64::max);
    let company = asm
        .rows
        .iter()
        .filter(|r| r.weight_f == top && top > 0.0)
        .min_by(|a, b| {
            a.coverage
                .total_cmp(&b.coverage)
                .then_with(|| a.id.cmp(&b.id))
        })
        .map(|r| r.id.clone());
    Ladder {
        quarter,
        year,
        company,
    }
}

/// `focus.build(now)`: `next_step`, then the Today, This week, This month
/// and ladder horizons. `offset` writes a plan time with its zone offset;
/// `at` is the clock the ladder assessment reads.
pub fn build(
    planner: &plan::Planner,
    now: i64,
    saved: Option<Saved>,
    offset: &dyn Fn(i64) -> Option<String>,
    at: &DateTime<FixedOffset>,
) -> Option<Build> {
    let day = now.div_euclid(DAY_US);

    // Right now: `next_step`. In a meeting, or just before one, it names no
    // task and builds no plan.
    let window = match planner.moment(day, now) {
        plan::Moment::Free(window) => window,
        plan::Moment::Away | plan::Moment::Meeting | plan::Moment::Prepare(_) => 0,
    };
    let mut kept: Option<(Canon, usize)> = None;
    let now_task = if window <= 0 {
        None
    } else {
        let ids = match saved {
            // `_study_open`: a study block is open until its planned end.
            Some(saved) => saved
                .ids
                .iter()
                .filter(|id| {
                    !saved
                        .study_ends
                        .iter()
                        .any(|(s, end)| s == *id && *end <= now)
                })
                .cloned()
                .collect(),
            None => {
                let built = planner.build(day, now);
                let canon = planner.plan_canon(day, &built, offset)?;
                let ids = planner.ids(day, &built);
                kept = Some((canon, built.len()));
                ids
            }
        };
        planner.next_task(&ids, day, now, window)
    };

    // Today: the first three items of a fresh build.
    let today = planner.build(day, now);
    let mut used = planner.ids(day, &today);
    used.truncate(3);
    let today_first = used.first().cloned();
    // This week: the week plan from now, minus Today's items, three at most.
    let mut week_first = None;
    let mut week_day = None;
    let mut week_count = 0;
    for (d, built) in (day..).zip(planner.week_built(day, now, 7)) {
        let titles = built
            .gates
            .iter()
            .map(|g| planner.gates(d)[g.0].title.as_str())
            .chain(
                built
                    .schedule
                    .iter()
                    .map(|t| planner.tasks[planner.ranked[t.0].task].title.as_str()),
            );
        for (id, title) in planner.ids(d, &built).into_iter().zip(titles) {
            if used.contains(&id) || week_count >= 3 {
                continue;
            }
            week_count += 1;
            week_day.get_or_insert(d);
            week_first.get_or_insert_with(|| (id.clone(), title.to_string()));
            used.push(id);
        }
    }
    // This month: due within 31 days or 4h and more, not in Today or This week.
    let month_first = (0..planner.ranked.len()).find(|ri| {
        let t = &planner.tasks[planner.ranked[*ri].task];
        if used.contains(&t.id) {
            return false;
        }
        let due = t.due.as_deref().and_then(|d| plan::saved_due_days(d, day));
        due.is_some_and(|d| d <= 31) || t.est >= 4.0
    });
    let ladder = ladder(&planner.inputs, at)?;
    Some(Build {
        now_task,
        kept,
        today_n: today.len(),
        today_first,
        week_first,
        week_day,
        month_first,
        quarter_first: ladder.quarter,
        year_first: ladder.year,
        company_first: ladder.company,
    })
}

/// One item of a Dashboard horizon: the title, why it is there and its task,
/// gate or study block.
pub struct Item {
    pub title: String,
    pub why: String,
    pub id: String,
}

/// The This week horizon's inputs: Today's items, This week's and This
/// month's, three at most each, none twice (`focus.Build`).
pub struct Horizons {
    pub today: Vec<Item>,
    pub week: Vec<Item>,
    pub month: Vec<Item>,
    /// The blocks of the Today build, for its `day.plan` row.
    pub today_n: usize,
}

/// `(minutes after midnight)` of a local wall-clock time, as `HH:MM`.
fn clock_text(wall: i64) -> String {
    let minutes = wall.rem_euclid(DAY_US) / 60_000_000;
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

/// A ranked task's why, or the block's own reason.
fn why_of(planner: &plan::Planner, item: &plan::WeekItem, day: i64) -> String {
    planner
        .ranked_of(&item.id)
        .map_or_else(|| item.reason.clone(), |ri| planner.why(ri, day))
}

/// The Today, This week and This month horizons at `now`.
pub fn planned(planner: &plan::Planner, now: i64) -> Option<Horizons> {
    let day = now.div_euclid(DAY_US);
    let built = planner.build(day, now);
    let mut used = Vec::new();
    let mut today = Vec::new();
    for block in planner.items(day, &built, false).into_iter().take(3) {
        used.push(block.id.clone());
        today.push(Item {
            title: format!(
                "{} ({}–{})",
                block.title,
                clock_text(block.start),
                clock_text(block.end)
            ),
            why: why_of(planner, &block, day),
            id: block.id,
        });
    }
    let mut week = Vec::new();
    for planned in planner.plan_week(day, now, 7).days {
        let date =
            chrono::NaiveDate::parse_from_str(&plan::iso_day(planned.day), "%Y-%m-%d").ok()?;
        for block in planned.items {
            if used.contains(&block.id) || week.len() >= 3 {
                continue;
            }
            used.push(block.id.clone());
            week.push(Item {
                why: format!(
                    "planned for {} {date}, the first workday with room; {}",
                    date.format("%a"),
                    why_of(planner, &block, day)
                ),
                title: block.title,
                id: block.id,
            });
        }
    }
    let mut month = Vec::new();
    for (ri, ranked) in planner.ranked.iter().enumerate() {
        let task = &planner.tasks[ranked.task];
        if used.contains(&task.id) || month.len() >= 3 {
            continue;
        }
        let due = task
            .due
            .as_deref()
            .and_then(|d| plan::saved_due_days(d, day));
        let soon = due.filter(|&d| d <= 31);
        if soon.is_none() && task.est < 4.0 {
            continue;
        }
        let reason = match soon {
            Some(d) => format!("{} ({})", plan::due_text(d), task.due.as_deref()?),
            None => format!(
                "{}h is too big for one day: split it and book focus blocks",
                careerbrew_projects::python_g(task.est)
            ),
        };
        used.push(task.id.clone());
        month.push(Item {
            title: task.title.clone(),
            why: format!("{reason}; {}", planner.why(ri, day)),
            id: task.id.clone(),
        });
    }
    Some(Horizons {
        today,
        week,
        month,
        today_n: built.len(),
    })
}

/// `focus._tomorrow`: the next workday of the week plan from `now`.
pub struct Tomorrow {
    pub day: i64,
    /// The day's task blocks: each id, title, start and end.
    pub items: Vec<(String, String, String, String)>,
    pub empty: &'static str,
}

/// The planner must hold the next eight days.
pub fn tomorrow(planner: &plan::Planner, now: i64) -> Option<Tomorrow> {
    let today = now.div_euclid(DAY_US);
    let day = (today + 1..today + 8).find(|&d| planner.inputs.workday(d))?;
    let ahead = usize::try_from(day - today).ok()?;
    let days = planner.plan_week(today, now, (day - today + 1).max(7)).days;
    let work = |planned: &plan::WeekDay| {
        planned
            .items
            .iter()
            .filter(|b| !b.id.starts_with("goal:") && !b.id.starts_with("gate:"))
            .map(|b| {
                (
                    b.id.clone(),
                    b.title.clone(),
                    clock_text(b.start),
                    clock_text(b.end),
                )
            })
            .collect::<Vec<_>>()
    };
    let items = work(days.get(ahead)?);
    let empty = if !items.is_empty() {
        ""
    } else if days[..ahead].iter().any(|d| !work(d).is_empty()) {
        "Today's plan holds every open task: add a task with hours (Week view) to plan more."
    } else {
        "Add a task with hours (Week view) and tomorrow gets a proposed plan."
    };
    Some(Tomorrow { day, items, empty })
}

/// Right now: the one item `focus.Build._now` shows.
pub struct NowItem {
    pub title: String,
    pub why: String,
    /// The task, gate or study block; None for advice about the clock.
    pub id: Option<String>,
}

/// `planner.next_step` as the Dashboard shows it.
pub struct Now {
    /// None when no planned task fits: the caller still has to rule out the
    /// day's results and open asks (`nothing_fits`).
    pub item: Option<NowItem>,
    /// The plan `next_step` builds and keeps, and its item count.
    pub built: Option<(Canon, usize)>,
    /// Free minutes; None in a meeting, just before one and after work, when
    /// `next_step` reads no plan.
    pub window: Option<i64>,
    /// The minutes an open ask may take (`feed_window`).
    pub ask_window: i64,
}

/// What `next_step` reads from one schedule block.
struct Slot {
    id: String,
    title: Option<String>,
    reason: Option<String>,
    end: Option<String>,
}

fn entry<'a>(map: &'a Canon, name: &str) -> Option<&'a Canon> {
    let Canon::Map(pairs) = map else {
        return None;
    };
    crate::loader::field(pairs, name)
}

fn text(map: &Canon, name: &str) -> Option<String> {
    match entry(map, name)? {
        Canon::Str(text) => Some(text.clone()),
        _ => None,
    }
}

/// `plan.get("schedule", [])`; None for a shape Python reads another way.
fn slots(plan: &Canon) -> Option<Vec<Slot>> {
    let items = match entry(plan, "schedule") {
        None => return Some(Vec::new()),
        Some(Canon::List(items)) => items,
        Some(_) => return None,
    };
    items
        .iter()
        .map(|item| {
            Some(Slot {
                id: text(item, "task")?,
                title: text(item, "title"),
                reason: text(item, "reason"),
                end: text(item, "end"),
            })
        })
        .collect()
}

/// A step that names no task.
fn advice(title: String, why: &str) -> NowItem {
    NowItem {
        title,
        why: why.to_string(),
        id: None,
    }
}

fn named(lead: String, title: &str) -> String {
    if title.is_empty() {
        lead
    } else {
        format!("{lead}: {title}")
    }
}

/// The item when no planned task fits and there is nothing to log or answer.
pub fn nothing_fits(window: i64) -> NowItem {
    advice(
        format!("{window} min free and nothing fits: review a PR or clear your inbox"),
        "No planned task fits the free window; small tasks use it without breaking focus later.",
    )
}

/// `next_step(now)` over the saved plan (a non-empty map), or over a fresh
/// build when there is none. `at` is the same instant as `now`.
pub fn now_step(
    planner: &plan::Planner,
    now: i64,
    at: &DateTime<FixedOffset>,
    saved: Option<&Canon>,
    offset: &dyn Fn(i64) -> Option<String>,
) -> Option<Now> {
    let day = now.div_euclid(DAY_US);
    let clock = |item| {
        Some(Now {
            item: Some(item),
            built: None,
            window: None,
            ask_window: 0,
        })
    };
    let window = match planner.moment(day, now) {
        plan::Moment::Away => return clock(advice(plan::AWAY.to_string(), plan::AWAY)),
        plan::Moment::Meeting => return clock(advice(
            "You are in a meeting. Afterwards, log any decision with `careerbrew work note`"
                .to_string(),
            "You are in a meeting until it ends; the best use is to capture decisions while fresh.",
        )),
        plan::Moment::Prepare(minutes) => {
            return clock(advice(
                format!("Meeting in {minutes} min: skim its agenda and write one question"),
                "A meeting starts soon; a 5-minute prep beats starting deep work you must drop.",
            ))
        }
        plan::Moment::Free(window) if window <= 0 => {
            return clock(advice(
                "Work hours are over. Run `careerbrew day results` to review the day".to_string(),
                "Your work hours are over; reviewing the day keeps tomorrow's plan honest.",
            ))
        }
        plan::Moment::Free(window) => window,
    };
    let meeting_next = planner
        .inputs
        .calendar
        .day(day)
        .iter()
        .any(|e| e.start > now);
    let work_left = (plan::at(day, 0, planner.inputs.end_min) - now).div_euclid(60_000_000);
    let ask_window = if meeting_next {
        window.min(work_left)
    } else {
        window
    };
    let (slots, built) = match saved {
        Some(saved) => (slots(saved)?, None),
        None => {
            let built = planner.build(day, now);
            let canon = planner.plan_canon(day, &built, offset)?;
            (slots(&canon)?, Some((canon, built.len())))
        }
    };
    // `_study_open`: a study block is open until its planned end.
    let mut ids = Vec::new();
    for slot in &slots {
        if slot.id.starts_with("goal:") {
            let end = DateTime::parse_from_str(slot.end.as_deref()?, "%Y-%m-%dT%H:%M%:z").ok()?;
            if end <= *at {
                continue;
            }
        }
        ids.push(slot.id.clone());
    }
    let item = match planner.next_task(&ids, day, now, window) {
        None => None,
        Some(plan::NextTask::Gate { index, free }) => {
            let gate = &planner.gates(day)[index];
            let slot = slots.iter().find(|slot| slot.id == gate.id)?;
            let (lead, why, fallback) = if gate.project.is_some() {
                (
                    format!("Close this prep gate now ({free} min free)"),
                    gate.reason.clone(),
                    "An event is near and its prep is not done: an open readiness gate comes before other work.",
                )
            } else {
                (
                    format!("Study now ({window} min free): open Teach me for the step"),
                    slot.reason.clone()?,
                    "Your upcoming goal's study block comes first in today's plan.",
                )
            };
            Some(NowItem {
                title: named(lead, slot.title.as_deref()?),
                why: if why.is_empty() {
                    fallback.to_string()
                } else {
                    why
                },
                id: Some(slot.id.clone()),
            })
        }
        Some(next) => {
            let ri = next.task()?;
            let task = &planner.tasks[planner.ranked[ri].task];
            let lead = if matches!(next, plan::NextTask::Fallback(_)) {
                format!("{window} min free: this task fits")
            } else {
                format!("Work on it now ({window} min free)")
            };
            Some(NowItem {
                title: named(lead, &task.title),
                why: planner.why(ri, day),
                id: Some(task.id.clone()),
            })
        }
    };
    Some(Now {
        item,
        built,
        window: Some(window),
        ask_window,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// `focus.py` `_quarter`, `_year`, `_company` with evidence: the year
    /// skips both of the quarter's gaps, and a tie at the top weight goes to
    /// the lower coverage, not the first id.
    #[test]
    fn evidence_skips_quarter_gaps_and_breaks_the_company_tie() {
        let comp = |id: &str, weight: i64| {
            json!({"id": id, "name": id, "weight": weight, "effort": 1,
                   "signals": {}, "expect": {"senior": 4}})
        };
        let ladder = json!({"origin": "base", "levels": ["senior"], "competencies": [
            comp("alpha", 3), comp("beta", 3), comp("gamma", 2), comp("delta", 1),
        ]});
        let at = careerbrew_vault::clock::aware_at("2026-11-30T10:00:00+00:00").unwrap();
        let evidence = [json!({"title": "synthetic", "tags": ["dim:alpha"],
                               "at": "2026-11-20T10:00:00+00:00"})];
        let asm = careerbrew_career::promo::assess_inputs(
            "synthetic",
            "senior",
            &at,
            &ladder,
            &evidence,
            &Default::default(),
        );
        let got = horizons(&asm);
        assert_eq!(got.quarter.map(|q| q.0).as_deref(), Some("beta"));
        // alpha has the largest shortfall, but the quarter already names it.
        assert_eq!(got.year.as_deref(), Some("gamma"));
        assert_eq!(got.company.as_deref(), Some("beta"));
    }
}
