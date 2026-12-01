//! The planner of `day/planner.py` (`rank`, `free_blocks`, `build`,
//! `plan_week`, `next_step`) and the task horizons of `work/focus.py`, for a
//! home whose only career data is `work/tasks.yaml`.
//!
//! With no settings, calendar, metrics, projects, goals, feed or evidence:
//! the work hours are 09:00 to 17:30 on Monday to Friday, there are no
//! meetings, no prep gates and no study blocks, the calibration is 1.0, no
//! task carries over, and the ladder is the built-in `generic-swe` at
//! `senior`. Times are local wall-clock microseconds, as Python compares
//! datetimes that share one `tzinfo`.
//!
//! `load` refuses (None) any task this port could read differently from
//! Python: a non-string id or title, a duplicate id, a non-integer impact,
//! a non-number urgency or estimate, a due that is not `YYYY-MM-DD`, and a
//! `competencies` value that is not a list of strings.
use careerbrew_vault::canon::Canon;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

pub const DAY_US: i64 = 86_400_000_000;
const MIN_US: i64 = 60_000_000;
const MIN_BLOCK_MIN: i64 = 25;

/// One open or closed task, as the planner reads it.
pub struct Task {
    pub id: String,
    pub title: String,
    pub open: bool,
    /// `priorities.estimate(t)`.
    pub est: f64,
    /// The raw `due` text when it is truthy.
    pub due: Option<String>,
    /// The raw `impact`, as Python's `str()` prints it.
    pub impact: String,
    impact_n: f64,
    urgency: f64,
    competencies: Vec<String>,
}

/// A ranked open task: `priorities.rank` with its score and promotion bonus.
pub struct Ranked {
    pub task: usize,
    score: f64,
    promo_bonus: f64,
}

/// `planner.Block`.
#[derive(Clone, Copy)]
struct Block {
    start: i64,
    end: i64,
}

impl Block {
    fn minutes(self) -> i64 {
        (self.end - self.start).div_euclid(MIN_US)
    }
}

pub struct Planner {
    pub tasks: Vec<Task>,
    /// Open tasks, best first.
    pub ranked: Vec<Ranked>,
    gp: BTreeMap<String, f64>,
}

fn number(value: Option<&Value>, default: f64) -> Option<f64> {
    match value {
        None | Some(Value::Null) => Some(default),
        Some(Value::Number(n)) => n.as_f64().filter(|v| v.is_finite()),
        _ => None,
    }
}

fn due_shape(text: &str) -> bool {
    let b = text.as_bytes();
    b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b.iter()
            .enumerate()
            .all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
}

/// `priorities.load()` checked for this port; None refuses.
pub fn load(root: &Path) -> Option<Vec<Task>> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for t in careerbrew_projects::priorities::load(root).ok()? {
        let obj = t.as_object()?;
        if obj.contains_key("link") {
            return None;
        }
        let id = obj.get("id")?.as_str()?.to_string();
        if !seen.insert(id.clone()) {
            return None;
        }
        let title = obj.get("title")?.as_str()?.to_string();
        let open = match obj.get("status") {
            None => true,
            Some(Value::String(s)) => s == "open",
            Some(_) => return None,
        };
        let impact = match obj.get("impact") {
            None => "3".to_string(),
            Some(Value::Number(n)) if n.as_i64().is_some() => n.as_i64()?.to_string(),
            Some(_) => return None,
        };
        let impact_n = impact.parse::<f64>().ok()?;
        let urgency = number(obj.get("urgency"), 3.0)?;
        let est = match obj.get("estimate_h") {
            None | Some(Value::Null) => 1.0,
            Some(Value::Number(n)) => {
                let h = n.as_f64()?;
                if h.is_finite() && h > 0.0 && h <= MAX_HOURS {
                    h
                } else {
                    1.0
                }
            }
            Some(_) => return None,
        };
        let due = match obj.get("due") {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) if s.is_empty() => None,
            Some(Value::String(s)) if due_shape(s) => Some(s.clone()),
            Some(_) => return None,
        };
        let competencies = match obj.get("competencies") {
            None => Vec::new(),
            Some(Value::Array(items)) => items
                .iter()
                .map(|c| c.as_str().map(str::to_string))
                .collect::<Option<Vec<_>>>()?,
            Some(_) => return None,
        };
        out.push(Task {
            id,
            title,
            open,
            est,
            due,
            impact,
            impact_n,
            urgency,
            competencies,
        });
    }
    Some(out)
}

/// `priorities.MAX_HOURS`.
const MAX_HOURS: f64 = 200.0;

/// Days from `day` (days since 1970-01-01) to a `YYYY-MM-DD` due date, or
/// None when `date.fromisoformat` would fail.
pub fn due_days(due: &str, day: i64) -> Option<i64> {
    let date = chrono::NaiveDate::parse_from_str(due, "%Y-%m-%d").ok()?;
    let epoch = chrono::NaiveDate::from_ymd_opt(1970, 1, 1)?;
    Some((date - epoch).num_days() - day)
}

impl Planner {
    /// `priorities.rank(planner._gap_priorities(), today=day)`.
    pub fn new(
        tasks: Vec<Task>,
        day: i64,
        at: &chrono::DateTime<chrono::FixedOffset>,
    ) -> Option<Planner> {
        let asm = careerbrew_career::promo::assess("generic-swe", "senior", at).ok()?;
        let gp: BTreeMap<String, f64> = careerbrew_career::promo::gaps(&asm)
            .into_iter()
            .map(|g| (g.id, g.priority))
            .collect();
        let top = {
            let m = gp.values().copied().fold(None, |acc: Option<f64>, v| {
                Some(acc.map_or(v, |a| a.max(v)))
            });
            match m {
                Some(v) if v != 0.0 => v,
                _ => 1.0,
            }
        };
        let mut ranked = Vec::new();
        for (i, t) in tasks.iter().enumerate() {
            if !t.open {
                continue;
            }
            let mut urgency = t.urgency;
            if let Some(due) = &t.due {
                if due_days(due, day).is_some_and(|d| d <= 2) {
                    urgency += 3.0;
                }
            }
            let dims: Vec<String> = if t.competencies.is_empty() {
                careerbrew_career::ladder_grade::dims_of(&t.title, Some("generic-swe"))
                    .ok()?
                    .into_iter()
                    .map(|v| v.as_str().map(str::to_string))
                    .collect::<Option<Vec<_>>>()?
            } else {
                t.competencies.clone()
            };
            let best = dims
                .iter()
                .map(|c| gp.get(c).copied().unwrap_or(0.0))
                .fold(None, |acc: Option<f64>, v| {
                    Some(acc.map_or(v, |a| a.max(v)))
                })
                .unwrap_or(0.0);
            let bonus = 3.0 * best / top;
            let size = t.est.max(0.25);
            let s = (t.impact_n + urgency + bonus + 0.0) / size.sqrt();
            ranked.push(Ranked {
                task: i,
                score: careerbrew_projects::python_round(s, 2),
                promo_bonus: careerbrew_projects::python_round(bonus, 2),
            });
        }
        ranked.sort_by(|a, b| {
            b.score
                .total_cmp(&a.score)
                .then_with(|| tasks[a.task].id.cmp(&tasks[b.task].id))
        });
        Some(Planner { tasks, ranked, gp })
    }

    /// `int(priorities.estimate(t) * 60 * calibration(t))` with calibration 1.0.
    fn need(&self, task: usize) -> i64 {
        #[allow(clippy::cast_possible_truncation)]
        let n = (self.tasks[task].est * 60.0 * 1.0) as i64;
        n
    }

    /// `planner._reason(t, gp)`.
    pub fn reason(&self, r: &Ranked) -> String {
        let t = &self.tasks[r.task];
        let mut bits = Vec::new();
        if let Some(due) = &t.due {
            bits.push(format!("due {due}"));
        }
        if r.promo_bonus != 0.0 {
            let gaps: Vec<&str> = t
                .competencies
                .iter()
                .filter(|c| self.gp.contains_key(c.as_str()))
                .map(String::as_str)
                .collect();
            bits.push(format!("closes promotion gap {}", gaps.join(",")));
        }
        bits.push(format!("impact {}", t.impact));
        bits.join("; ")
    }

    /// Places `order` (indexes into `ranked`) into `blocks` first-fit;
    /// returns the schedule and what did not fit, in order.
    fn place(
        &self,
        mut blocks: Vec<Block>,
        order: &[usize],
    ) -> (Vec<(usize, i64, i64)>, Vec<usize>) {
        let free: i64 = blocks.iter().map(|b| b.minutes()).sum();
        #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
        let mut budget = (free as f64 * 0.8) as i64;
        let (mut schedule, mut left) = (Vec::new(), Vec::new());
        for &ri in order {
            let need = self.need(self.ranked[ri].task);
            let slot = blocks.iter().position(|b| b.minutes() >= need);
            let Some(slot) = slot.filter(|_| need <= budget) else {
                left.push(ri);
                continue;
            };
            budget -= need;
            let s = blocks[slot].start;
            let e = s + need * MIN_US;
            schedule.push((ri, s, e));
            blocks[slot].start = e + 5 * MIN_US;
            blocks.retain(|b| b.minutes() >= MIN_BLOCK_MIN);
        }
        (schedule, left)
    }
}

/// Local wall-clock microseconds of `hh:mm` on `day`.
pub fn at(day: i64, hh: i64, mm: i64) -> i64 {
    day * DAY_US + (hh * 60 + mm) * MIN_US
}

/// `free_blocks(day, [], now)` with the default work hours.
fn free_blocks(day: i64, now: Option<i64>) -> Vec<Block> {
    let (mut start, end) = (at(day, 9, 0), at(day, 17, 30));
    if let Some(now) = now {
        if now > start {
            start = now.max(start).min(end);
        }
    }
    let b = Block { start, end };
    if start < end && b.minutes() >= 1 {
        vec![b]
    } else {
        Vec::new()
    }
}

/// Monday to Friday.
pub fn workday(day: i64) -> bool {
    (day + 3).rem_euclid(7) < 5
}

/// One built day plan (`planner.build(day, now)`).
pub struct Built {
    pub schedule: Vec<(usize, i64, i64)>,
    pub unplaced: Vec<usize>,
    pub free: i64,
}

impl Planner {
    pub fn build(&self, day: i64, now: i64) -> Built {
        let blocks = free_blocks(day, Some(now));
        let free = blocks.iter().map(|b| b.minutes()).sum();
        let order: Vec<usize> = (0..self.ranked.len()).collect();
        let (schedule, unplaced) = self.place(blocks, &order);
        Built {
            schedule,
            unplaced,
            free,
        }
    }

    /// `plan_week(day, 7, now)`: each day's schedule, by ranked index.
    pub fn week(&self, day: i64, now: i64) -> Vec<Vec<usize>> {
        let mut remaining: Vec<usize> = (0..self.ranked.len()).collect();
        let mut out = Vec::new();
        for i in 0..7 {
            let d = day + i;
            let blocks = if workday(d) {
                free_blocks(d, (now.div_euclid(DAY_US) == d).then_some(now))
            } else {
                Vec::new()
            };
            let (schedule, left) = self.place(blocks, &remaining);
            remaining = left;
            out.push(schedule.into_iter().map(|(ri, _, _)| ri).collect());
        }
        out
    }

    /// The plan file `build` keeps, as Canon (keys sorted, as the store writes).
    pub fn plan_canon(
        &self,
        day: i64,
        built: &Built,
        offset: &dyn Fn(i64) -> Option<String>,
    ) -> Option<Canon> {
        let s = |t: &str| Canon::Str(t.to_string());
        let mut items = Vec::new();
        for &(ri, start, end) in &built.schedule {
            let r = &self.ranked[ri];
            let t = &self.tasks[r.task];
            items.push(Canon::Map(vec![
                (s("carry_over"), Canon::Bool(false)),
                (s("end"), Canon::Str(offset(end)?)),
                (s("reason"), Canon::Str(self.reason(r))),
                (s("start"), Canon::Str(offset(start)?)),
                (s("task"), s(&t.id)),
                (s("title"), s(&t.title)),
            ]));
        }
        #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
        let focus = (built.free as f64 * 0.8) as i64;
        Some(Canon::Map(vec![
            (s("calendar_connected"), Canon::Bool(false)),
            (s("calendar_errors"), Canon::List(vec![])),
            (s("calibration"), Canon::Float(1.0)),
            (s("day"), s(&iso_day(day))),
            (s("focus_minutes"), Canon::Int(focus.into())),
            (s("free_minutes"), Canon::Int(built.free.into())),
            (s("meetings"), Canon::List(vec![])),
            (s("schedule"), Canon::List(items)),
            (
                s("unplaced"),
                Canon::List(
                    built
                        .unplaced
                        .iter()
                        .map(|&ri| s(&self.tasks[self.ranked[ri].task].id))
                        .collect(),
                ),
            ),
        ]))
    }

    /// The ranked index of a task id.
    pub fn ranked_of(&self, id: &str) -> Option<usize> {
        self.ranked.iter().position(|r| self.tasks[r.task].id == id)
    }

    /// `next_step`'s task when a planned item fits the window, else the
    /// first ranked task that fits; `plan` lists the day plan's task ids.
    pub fn next_task(&self, plan: &[String], window: i64) -> Option<usize> {
        #[allow(clippy::cast_precision_loss)]
        let fits = |ri: usize| self.tasks[self.ranked[ri].task].est * 60.0 * 1.0 <= window as f64;
        for id in plan {
            if let Some(ri) = self.ranked_of(id) {
                if fits(ri) {
                    return Some(ri);
                }
            }
        }
        (0..self.ranked.len()).find(|&ri| fits(ri))
    }
}

/// `YYYY-MM-DD` of days since 1970-01-01.
pub fn iso_day(day: i64) -> String {
    let epoch = chrono::NaiveDate::from_ymd_opt(1970, 1, 1).unwrap_or_default();
    (epoch + chrono::Duration::days(day))
        .format("%Y-%m-%d")
        .to_string()
}
