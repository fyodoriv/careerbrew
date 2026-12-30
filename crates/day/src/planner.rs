//! The planner of `day/planner.py` (`rank`, `free_blocks`, `build`,
//! `plan_week`, `next_step`) and the task horizons of `work/focus.py`, for a
//! home whose only career data is `work/tasks.yaml`.
//!
//! With no settings, calendar, metrics, projects, goals, feed or evidence:
//! the work hours are 09:00 to 17:30 on Monday to Friday, there are no
//! meetings (`meetings.rs` reads local calendar files), no prep gates and no
//! study blocks, the calibration is 1.0, no
//! task carries over, and the ladder is the built-in `generic-swe` at
//! `senior`. Times are local wall-clock microseconds, as Python compares
//! datetimes that share one `tzinfo`.
//!
//! `load` refuses (None) any task this port could read differently from
//! Python: a non-string id or title, a duplicate id,
//! a due that is not `YYYY-MM-DD`, a `competencies`
//! value that is not a list of strings, and a `source` or `why` that is not a
//! string.
//!
//! Since rust-28l the caller passes `Inputs`: the work hours and days of
//! `settings.yaml`, prior planned task ids (`load_carry`) and the
//! `estimate_ratio` rows of `metrics.jsonl` (`load_ratios`; `calibration`
//! with no projects: a task's source ratio, else everyone's).
use crate::meetings::Calendar;
use careerbrew_projects::project_priority;
use careerbrew_vault::canon::Canon;
use careerbrew_vault::store::Store;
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
    links: Option<Value>,
    /// The raw `source` (None when absent).
    pub source: Option<String>,
    /// The raw `why` ("" when absent).
    pub why: String,
}

/// What the planner reads besides the task list: the work hours and days
/// (`settings.yaml`), yesterday's planned task ids and the estimate ratios.
#[derive(Clone)]
pub struct Inputs {
    /// `work_start` and `work_end`, minutes after local midnight.
    pub start_min: i64,
    pub end_min: i64,
    /// `work_days`, Monday first.
    pub days: [bool; 7],
    /// Task ids from the latest workday plan in the past week.
    pub carry: BTreeSet<String>,
    /// `load_ratios`.
    pub ratios: Vec<Ratio>,
    /// `load_gates`: the open prep gates each day places first.
    pub gates: BTreeMap<i64, Vec<Gate>>,
    /// `projects.task_projects()`: task id to the first project linking it.
    pub projects: BTreeMap<String, String>,
    /// The effective promotion ladder and level for authenticated views.
    pub promotion: Option<(String, String)>,
    /// Saved ranked project entries for the web planner and day log.
    pub project_priority: Vec<Value>,
    /// `growth.push`: the bonus of an open AI task while a `grow` goal exists.
    pub growth: Option<careerbrew_projects::growth::Push>,
    /// The busy events of the local calendar files.
    pub calendar: Calendar,
    /// Set for a day command: the time this zone's clock skips is not free.
    pub skips: Option<chrono_tz::Tz>,
}

/// A block placed before the tasks: an open prep gate of an event
/// (`planner._gate_blocks`), or a study block (`goals.study_blocks`).
#[derive(Clone)]
pub struct Gate {
    pub id: String,
    pub title: String,
    /// The event's project; a study block has none.
    pub project: Option<String>,
    pub reason: String,
    pub minutes: i64,
    /// The event's start on the event day: the gate must end by then.
    pub deadline: Option<i64>,
}

impl Gate {
    /// A study block of `goals.study_blocks`.
    pub fn study(block: &Value) -> Option<Gate> {
        let text = |key: &str| block.get(key).and_then(Value::as_str).map(str::to_string);
        Some(Gate {
            id: text("id")?,
            title: text("title")?,
            project: None,
            reason: text("reason")?,
            minutes: block.get("minutes")?.as_i64()?,
            deadline: None,
        })
    }

    fn placement_reason(&self, built: &Built) -> String {
        if self.project.is_none() && built.calendar_incomplete {
            format!("{} (study time not confirmed)", self.reason)
        } else {
            self.reason.clone()
        }
    }

    /// `planner._fits` for a free block of `minutes` from `start`.
    fn fits(&self, start: i64, minutes: i64) -> bool {
        minutes >= self.minutes
            && self
                .deadline
                .is_none_or(|d| start + self.minutes * MIN_US <= d)
    }
}

/// `planner._gate_blocks(day, now)`: events up to the next workday count, so
/// a Monday event's gates show on Friday. None refuses an unread file.
pub fn load_gates(root: &Path, day: i64, inputs: &Inputs, now: i64) -> Option<Vec<Gate>> {
    load_gates_in(root, day, inputs, now, None)
}

/// Build gates against the staged project input when present.
pub fn load_gates_in(
    root: &Path,
    day: i64,
    inputs: &Inputs,
    now: i64,
    projects: Option<&Value>,
) -> Option<Vec<Gate>> {
    let next = workdays(|n| day + n, |&d| inputs.workday(d)).next();
    let last = if inputs.workday(day) {
        next.unwrap_or(day + 1)
    } else {
        day
    };
    let date = |d: i64| chrono::NaiveDate::parse_from_str(&iso_day(d), "%Y-%m-%d").ok();
    use careerbrew_projects::projects;
    let (day_date, last_date) = (date(day)?, date(last)?);
    let blocks = match projects {
        Some(every) => projects::gate_blocks_in(every, day_date, last_date),
        None => projects::gate_blocks_until(root, day_date, last_date),
    }
    .ok()?;
    let mut out = Vec::new();
    for block in blocks {
        let text = |key: &str| block.get(key).and_then(Value::as_str).map(str::to_string);
        let minutes = block.get("minutes")?.as_i64()?;
        let deadline = match block.get("before") {
            None => None,
            Some(before) => {
                let (h, m) = before.as_str()?.split_once(':')?;
                let h: i64 = h.parse().ok().filter(|h| (0..24).contains(h))?;
                let m: i64 = m.parse().ok().filter(|m| (0..60).contains(m))?;
                let deadline = at(day, h, m);
                if now.div_euclid(DAY_US) == day && now + minutes * MIN_US > deadline {
                    continue;
                }
                Some(deadline)
            }
        };
        out.push(Gate {
            id: text("id")?,
            title: text("title")?,
            project: Some(text("project")?),
            reason: text("reason")?,
            minutes,
            deadline,
        });
    }
    Some(out)
}

/// One row `planner._ratio_rows()` keeps.
#[derive(Clone)]
pub struct Ratio {
    pub value: f64,
    /// The file holds a whole number, which Python keeps as an `int`.
    pub whole: bool,
    /// The row's `source` when that is a string.
    pub source: Option<String>,
    /// The row's `task` when that is a string.
    pub task: Option<String>,
}

/// A `calibration()` result: Python prints an `int` median without a point.
#[derive(Clone, Copy)]
struct Calibration {
    value: f64,
    whole: bool,
}

/// `planner._ratio_rows()`; None refuses a row Python reads otherwise.
pub fn load_ratios(store: &Store, root: &Path) -> Option<Vec<Ratio>> {
    let mut out = Vec::new();
    for row in &store.read_jsonl(&root.join("metrics.jsonl"), false).ok()? {
        let Canon::Map(fields) = row else {
            return None;
        };
        let get = |name: &str| field(fields, name);
        if !matches!(get("metric"), Some(Canon::Str(m)) if m == "estimate_ratio") {
            continue;
        }
        // `isinstance(v, int | float)` takes ints and bools.
        let (value, whole) = match get("value") {
            Some(Canon::Float(v)) => (*v, false),
            Some(Canon::Int(n)) => (n.to_string().parse::<f64>().ok()?, true),
            Some(Canon::Bool(true)) => (1.0, false),
            _ => continue,
        };
        if !value.is_finite() || value <= 0.0 {
            continue;
        }
        let source = match get("source") {
            Some(Canon::Str(s)) => Some(s.clone()),
            _ => None,
        };
        let task = match get("task") {
            Some(Canon::Str(s)) => Some(s.clone()),
            _ => None,
        };
        out.push(Ratio {
            value,
            whole,
            source,
            task,
        });
    }
    Some(out)
}

/// `planner._carry(day)`: the task ids the plan file of the day before
/// holds; None refuses a shape Python reads otherwise.
pub fn load_carry(store: &Store, yesterday: &Path) -> Option<BTreeSet<String>> {
    let mut carry = BTreeSet::new();
    match store.read_json(yesterday, Canon::Null, false).ok()? {
        Canon::Null => {}
        Canon::List(items) if items.is_empty() => {}
        Canon::Map(pairs) => {
            let schedule = pairs
                .iter()
                .filter(|(k, _)| matches!(k, Canon::Str(k) if k == "schedule"));
            for (_, value) in schedule {
                let Canon::List(items) = value else {
                    return None;
                };
                for item in items {
                    let Canon::Map(fields) = item else {
                        return None;
                    };
                    let Some(Canon::Str(task)) = field(fields, "task") else {
                        return None;
                    };
                    carry.insert(task.clone());
                }
            }
        }
        _ => return None,
    }
    Some(carry)
}

fn field<'a>(fields: &'a [(Canon, Canon)], name: &str) -> Option<&'a Canon> {
    fields
        .iter()
        .find(|(k, _)| matches!(k, Canon::Str(k) if k == name))
        .map(|(_, v)| v)
}

/// `planner._same_plan`: the same work, even when the clock moved both ends
/// of every block. None for a saved time this cannot read as Python does.
pub fn same_plan(saved: &Canon, plan: &Canon) -> Option<bool> {
    let (Canon::Map(saved), Canon::Map(plan)) = (saved, plan) else {
        return Some(false);
    };
    for key in [
        "day",
        "unplaced",
        "meetings",
        "calendar_connected",
        "calendar_errors",
    ] {
        if field(saved, key) != field(plan, key) {
            return Some(false);
        }
    }
    let (Some(Canon::List(old)), Some(Canon::List(new))) =
        (field(saved, "schedule"), field(plan, "schedule"))
    else {
        return Some(false);
    };
    if old.len() != new.len() {
        return Some(false);
    }
    for (old, new) in old.iter().zip(new) {
        let Canon::Map(old_fields) = old else {
            return Some(false);
        };
        if field(old_fields, "start").is_none() || field(old_fields, "end").is_none() {
            return Some(false);
        }
        if work(old)? != work(new)? {
            return Some(false);
        }
    }
    Some(true)
}

/// A block without its two times, keys sorted, and its length in seconds.
fn work(block: &Canon) -> Option<(Vec<(&str, &Canon)>, i64)> {
    let Canon::Map(pairs) = block else {
        return None;
    };
    let at = |key: &str| {
        let Canon::Str(text) = field(pairs, key)? else {
            return None;
        };
        chrono::DateTime::parse_from_str(text, "%Y-%m-%dT%H:%M%:z").ok()
    };
    let mut fields = Vec::new();
    for (key, value) in pairs {
        let Canon::Str(key) = key else {
            return None;
        };
        if key != "start" && key != "end" {
            fields.push((key.as_str(), value));
        }
    }
    fields.sort_by_key(|(key, _)| *key);
    Some((fields, (at("end")? - at("start")?).num_seconds()))
}

pub const DEFAULT_WORK_DAYS: [bool; 7] = [true, true, true, true, true, false, false];

impl Default for Inputs {
    fn default() -> Self {
        Inputs {
            start_min: 9 * 60,
            end_min: 17 * 60 + 30,
            days: DEFAULT_WORK_DAYS,
            carry: BTreeSet::new(),
            ratios: Vec::new(),
            gates: BTreeMap::new(),
            projects: BTreeMap::new(),
            promotion: None,
            project_priority: Vec::new(),
            growth: None,
            calendar: Calendar::default(),
            skips: None,
        }
    }
}

/// Look at most a week ahead or back, excluding the starting date.
pub(crate) fn workdays<T>(
    date: impl Fn(i64) -> T,
    is_workday: impl Fn(&T) -> bool,
) -> impl Iterator<Item = T> {
    (1..=7).map(date).filter(is_workday)
}

/// Test the configured Monday-first week for a day since the epoch.
pub fn is_workday(days: &[bool; 7], day: i64) -> bool {
    let wd = usize::try_from((day + 3).rem_euclid(7)).unwrap_or(0);
    days[wd]
}

impl Inputs {
    /// The ladder that supplies promotion signals for this plan.
    pub fn promotion_target(&self) -> (&str, &str) {
        self.promotion
            .as_ref()
            .map_or(("generic-swe", "senior"), |(ladder, level)| {
                (ladder.as_str(), level.as_str())
            })
    }

    /// Apply a Monday-based work week, including an explicit empty list.
    pub fn set_work_days(&mut self, value: &Canon) -> Option<()> {
        let Canon::List(items) = value else {
            return None;
        };
        let mut days = [false; 7];
        for item in items {
            let Canon::Int(n) = item else {
                return None;
            };
            *days.get_mut(n.to_string().parse::<usize>().ok()?)? = true;
        }
        self.days = days;
        Some(())
    }

    /// Workdays in the preceding week, most recent first.
    pub fn previous_workdays(&self, day: i64) -> impl Iterator<Item = i64> + '_ {
        workdays(move |n| day - n, |&d| self.workday(d))
    }

    /// `planner.is_workday(day)`.
    pub fn workday(&self, day: i64) -> bool {
        is_workday(&self.days, day)
    }
}

/// `planner._median(values)`: `min(MAX_RATIO, max(1.0, round(median, 2)))`,
/// 1.0 for none. An odd count keeps the middle row's type, unless a limit
/// replaces it.
fn median(mut rows: Vec<&Ratio>) -> Calibration {
    let one = Calibration {
        value: 1.0,
        whole: false,
    };
    if rows.is_empty() {
        return one;
    }
    rows.sort_by(|a, b| a.value.total_cmp(&b.value));
    let n = rows.len();
    let (mid, whole) = if n % 2 == 1 {
        (rows[n / 2].value, rows[n / 2].whole)
    } else {
        ((rows[n / 2 - 1].value + rows[n / 2].value) / 2.0, false)
    };
    let value = careerbrew_projects::python_round(mid, 2).clamp(1.0, 10.0);
    Calibration {
        value,
        whole: whole && value > 1.0 && value < 10.0,
    }
}

#[derive(Clone)]
struct ProjectRank {
    name: String,
    rank: usize,
    bonus: f64,
}

/// A ranked open task: `priorities.rank` with its score and promotion bonus.
pub struct Ranked {
    pub task: usize,
    score: f64,
    promo_bonus: f64,
    gaps: Vec<String>,
    ladder_dims: Vec<String>,
    growth_area: Option<String>,
    growth_bonus: f64,
    project: Option<ProjectRank>,
}

/// The numbers `priorities.rank` keeps beside one task (`parts`).
pub struct Parts<'a> {
    pub score: f64,
    pub bonus: f64,
    pub impact: f64,
    /// The stored urgency, without the 3 a near due date adds.
    pub urgency: f64,
    /// Explicit competencies or the inferred gaps that earned the bonus.
    pub competencies: &'a [String],
}

#[derive(Clone, Copy)]
pub enum NextTask {
    Planned(usize),
    Urgent(usize),
    Fallback(usize),
    /// Today's gate at `index`, with the minutes free for it.
    Gate {
        index: usize,
        free: i64,
    },
}

impl NextTask {
    /// The ranked index, when the next thing is a task.
    pub fn task(self) -> Option<usize> {
        match self {
            Self::Planned(index) | Self::Urgent(index) | Self::Fallback(index) => Some(index),
            Self::Gate { .. } => None,
        }
    }
}

/// `planner.PREP_WINDOW_MIN`.
const PREP_WINDOW_MIN: i64 = 10;

/// Why a day has no tasks, on every surface.
pub const AWAY: &str =
    "You are out all day: your calendar has an all-day busy or out-of-office event.";

/// What the calendar says about this moment (`next_step`'s first checks).
#[derive(Clone, Copy)]
pub enum Moment {
    /// One calendar event covers the whole day.
    Away,
    Meeting,
    /// A meeting starts in this many minutes.
    Prepare(i64),
    /// Minutes until the next meeting, or else until work ends.
    Free(i64),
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
    pub inputs: Inputs,
}

/// `priorities._num`: `float(value)`, or the default for what `float`
/// refuses or what is not finite.
fn number(value: Option<&Value>, default: f64) -> Option<f64> {
    match value {
        None | Some(Value::Null) => Some(default),
        Some(Value::Number(n)) => n.as_f64().filter(|v| v.is_finite()),
        Some(Value::String(text)) => Some(finite_or(text, default)),
        Some(Value::Bool(on)) => Some(f64::from(u8::from(*on))),
        Some(Value::Array(_) | Value::Object(_)) => Some(default),
    }
}

fn finite_or(text: &str, default: f64) -> f64 {
    let number = careerbrew_career::py::float(text).filter(|v| v.is_finite());
    number.unwrap_or(default)
}

/// `priorities.estimate` of a saved text: `float(text)`, or 1 hour for a
/// text that is no number or is out of range.
fn text_estimate(text: &str) -> f64 {
    let hours = finite_or(text, 1.0);
    if hours > 0.0 && hours <= MAX_HOURS {
        hours
    } else {
        1.0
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

/// The saved task values the JSON rows cannot hold as Python reads them.
#[derive(Default)]
pub struct SavedTexts {
    /// The text Python prints for a saved `impact`, by task id: the order and
    /// key types of a mapping, a number that is not finite and a time.
    pub impacts: BTreeMap<String, String>,
    /// `str(task["due"])` by task id, or None where Python reads no due date.
    /// A value this port cannot print is not listed.
    dues: BTreeMap<String, Option<String>>,
}

impl SavedTexts {
    /// Gives each row the `due` text Python reads, so that a number, a list or
    /// a time in the task file plans as it does there.
    pub fn read_dues(&self, rows: &mut [Value]) {
        for row in rows.iter_mut().filter_map(Value::as_object_mut) {
            let Some(id) = row.get("id").and_then(Value::as_str) else {
                continue;
            };
            match self.dues.get(id) {
                Some(Some(text)) => row.insert("due".into(), Value::String(text.clone())),
                Some(None) => row.remove("due"),
                None => continue,
            };
        }
    }
}

/// POST /api/tasks validates the string form but saves the original JSON value.
pub fn api_due(value: &Canon) -> bool {
    empty_due(value)
        || match value {
            Canon::Str(s) => iso_date(s).is_some(),
            Canon::Int(_) | Canon::Float(_) => py_repr(value).and_then(|s| iso_date(&s)).is_some(),
            _ => false,
        }
}

fn empty_due(value: &Canon) -> bool {
    match value {
        Canon::Null | Canon::Bool(false) => true,
        Canon::Int(n) => n.to_string() == "0",
        Canon::Float(f) => *f == 0.0,
        Canon::Str(text) => text.is_empty(),
        Canon::List(items) => items.is_empty(),
        Canon::Map(pairs) => pairs.is_empty(),
        _ => false,
    }
}

/// `str(value)` of a saved `due`, as `if task.get("due")` guards it: Some(None)
/// for a value Python counts as false, None for one this port cannot print.
fn due_text_of(value: &Canon) -> Option<Option<String>> {
    if empty_due(value) {
        return Some(None);
    }
    Some(Some(match value {
        Canon::Str(text) | Canon::Date(text) => text.clone(),
        // `str()` of the `datetime` PyYAML makes.
        Canon::DateTime(at) => at.replacen('T', " ", 1),
        other => crate::impact::repr(other)?,
    }))
}

/// Python hashes a finite number modulo 2^61 - 1. Each factor of two
/// rotates the significand one bit, including for negative exponents.
fn numeric_hash(key: &Canon) -> Option<i64> {
    const MOD: i64 = (1_i64 << 61) - 1;
    match key {
        Canon::Bool(on) => Some(i64::from(*on)),
        Canon::Int(n) => (n % MOD).to_string().parse().ok(),
        Canon::Float(f) if f.is_infinite() => Some(if f.is_sign_negative() {
            -314159
        } else {
            314159
        }),
        Canon::Float(f) if f.is_finite() => {
            let bits = f.abs().to_bits();
            let exp = (bits >> 52) as i32;
            let mut digits = bits & ((1 << 52) - 1);
            if exp != 0 {
                digits |= 1 << 52;
            }
            let shift = (exp.max(1) - 1023 - 52).rem_euclid(61);
            let hash = ((u128::from(digits) << shift) % MOD as u128) as i64;
            Some(if f.is_sign_negative() { -hash } else { hash })
        }
        _ => None,
    }
}

/// Python iterates a set in hash table order. Numeric keys have stable
/// hashes. Keep file order for keys whose hashes vary by Python process.
fn set_text(pairs: &[(Canon, Canon)]) -> Option<String> {
    let mut keys: Vec<_> = pairs.iter().map(|(key, _)| key).collect();
    let hashes = keys
        .iter()
        .map(|key| numeric_hash(key))
        .collect::<Option<Vec<_>>>();
    if let Some(hashes) = hashes {
        // PyYAML calls set.update(dict). CPython grows the initial table
        // before inserting when it would reach its load limit.
        let size = if pairs.len() <= 4 {
            8
        } else {
            (pairs.len() * 2 + 1).next_power_of_two()
        };
        let mut slots = vec![None; size];
        let mask = size - 1;
        for (key, hash) in keys.iter().zip(hashes) {
            let mut perturb = if hash == -1 { -2 } else { hash } as usize;
            let mut i = perturb & mask;
            loop {
                let end = if i + 9 < size { i + 9 } else { i };
                if let Some(slot) = slots[i..=end].iter_mut().find(|s| s.is_none()) {
                    *slot = Some(*key);
                    break;
                }
                perturb >>= 5;
                i = (i * 5 + 1 + perturb) & mask;
            }
        }
        keys = slots.into_iter().flatten().collect();
    }
    let parts = keys
        .into_iter()
        .map(crate::impact::repr)
        .collect::<Option<Vec<_>>>()?;
    Some(format!("{{{}}}", parts.join(", ")))
}

/// Read the typed task values before JSON converts date and numeric keys.
pub fn saved_tasks(root: &Path, store: &Store) -> Option<Canon> {
    let text = store
        .read_text(&root.join("work/tasks.yaml"), Some(""), true)
        .ok()??;
    careerbrew_vault::json_yaml::planner_yaml(&text, set_text).ok()
}

/// Like priorities.load, but these rows are for display only.
pub fn display_rows(saved: &Canon) -> Vec<Value> {
    let Canon::Map(fields) = saved else {
        return Vec::new();
    };
    let Some(Canon::List(rows)) = field(fields, "tasks") else {
        return Vec::new();
    };
    rows.iter()
        .map(|row| {
            let mut task = careerbrew_setup::value::from_canon(row);
            careerbrew_projects::priorities::migrate_link(&mut task);
            task
        })
        .collect()
}

/// None refuses an impact this port cannot print.
pub fn saved_texts(saved: &Canon) -> Option<SavedTexts> {
    let mut texts = SavedTexts::default();
    let Canon::Map(fields) = saved else {
        return Some(texts);
    };
    let Some(Canon::List(rows)) = field(fields, "tasks") else {
        return Some(texts);
    };
    let impacts = &mut texts.impacts;
    let mut keep = |row: &[(Canon, Canon)], text: String| {
        if let Some(Canon::Str(id)) = field(row, "id") {
            impacts.insert(id.clone(), text);
        }
    };
    for row in rows {
        let Canon::Map(row) = row else { continue };
        if let (Some(Canon::Str(id)), Some(due)) = (field(row, "id"), field(row, "due")) {
            if let Some(text) = due_text_of(due) {
                texts.dues.insert(id.clone(), text);
            }
        }
        match field(row, "impact") {
            Some(Canon::Float(value)) if !value.is_finite() => {
                keep(row, careerbrew_career::py::float_repr(*value));
            }
            // `str()` of the `datetime` PyYAML makes.
            Some(Canon::DateTime(at)) => keep(row, at.replacen('T', " ", 1)),
            Some(value @ (Canon::List(_) | Canon::Map(_))) => keep(row, py_repr(value)?),
            _ => {}
        }
    }
    Some(texts)
}

/// Can the saved impact be printed without losing a mapping key or date?
pub fn printable_impact(value: &Canon) -> bool {
    py_repr(value).is_some()
}

/// `repr(value)` of a value YAML gave. None for a type not listed here.
fn py_repr(value: &Canon) -> Option<String> {
    use careerbrew_career::py;
    let join = |parts: Option<Vec<String>>| parts.map(|parts| parts.join(", "));
    Some(match value {
        Canon::Null => "None".into(),
        Canon::Bool(true) => "True".into(),
        Canon::Bool(false) => "False".into(),
        Canon::Int(n) => n.to_string(),
        Canon::Float(f) => py::float_repr(*f),
        Canon::Str(text) => py::repr(text),
        Canon::List(items) => format!("[{}]", join(items.iter().map(py_repr).collect())?),
        // Python joins equal keys, so such a mapping prints otherwise.
        Canon::Map(pairs) if joins_keys(pairs) => return None,
        Canon::Map(pairs) => format!(
            "{{{}}}",
            join(
                pairs
                    .iter()
                    .map(|(k, v)| Some(format!("{}: {}", py_repr(k)?, py_repr(v)?)))
                    .collect()
            )?
        ),
        _ => return None,
    })
}

/// Whether a Python dict holds fewer entries than `pairs`: two keys are
/// equal (`True`, `1` and `1.0` are one key), or a key is NaN, which Python
/// may keep once or twice.
fn joins_keys(pairs: &[(Canon, Canon)]) -> bool {
    let number = |key: &Canon| match key {
        Canon::Bool(on) => Some(f64::from(u8::from(*on))),
        Canon::Int(n) => n.to_string().parse::<f64>().ok(),
        Canon::Float(f) => Some(*f),
        _ => None,
    };
    pairs.iter().enumerate().any(|(i, (key, _))| {
        let value = number(key);
        value.is_some_and(f64::is_nan)
            || pairs[..i].iter().any(|(other, _)| match value {
                Some(value) => number(other) == Some(value),
                None => other == key,
            })
    })
}

/// `priorities.load()` checked for this port; None refuses. `keeps_due`
/// names the other saved `due` texts to keep (`tasks_from_rows_keeping`).
pub fn load(root: &Path, keeps_due: fn(&str) -> bool) -> Option<Vec<Task>> {
    let rows = careerbrew_projects::priorities::load(root).ok()?;
    tasks_from_rows_keeping(&rows, keeps_due)
}

/// `impact` as Python prints it and as it scores it: `float(value)`, or 3
/// for what `float` refuses. None for a value this port could read otherwise.
fn impact_of(value: Option<&Value>) -> Option<(String, f64)> {
    match value {
        None => Some(("3".to_string(), 3.0)),
        Some(Value::Number(n)) => {
            let score = n.as_f64().filter(|v| v.is_finite())?;
            // serde_json retains all integer digits with arbitrary_precision.
            let text = if n.as_str().contains(['.', 'e', 'E']) {
                careerbrew_vault::json_yaml::python_json_float(score)
            } else {
                n.to_string()
            };
            Some((text, score))
        }
        Some(Value::Bool(true)) => Some(("True".to_string(), 1.0)),
        Some(Value::Bool(false)) => Some(("False".to_string(), 0.0)),
        // `float` refuses these; `impact_texts` gives the printed text.
        Some(Value::Array(_) | Value::Object(_)) => Some((String::new(), 3.0)),
        Some(Value::Null) => Some(("None".to_string(), 3.0)),
        Some(Value::String(text)) => Some((text.clone(), finite_or(text, 3.0))),
    }
}

/// Validate prospective task rows with the same rules as saved rows.
pub fn tasks_from_rows(rows: &[Value]) -> Option<Vec<Task>> {
    tasks_from_rows_keeping(rows, |_| false)
}

/// `tasks_from_rows` that also keeps a `due` text `keeps_due` accepts: an
/// older task's invalid date, which Python prints and does not count.
pub fn tasks_from_rows_keeping(rows: &[Value], keeps_due: fn(&str) -> bool) -> Option<Vec<Task>> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for t in rows {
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
        let (impact, impact_n) = impact_of(obj.get("impact"))?;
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
            Some(Value::String(text)) => text_estimate(text),
            // 1 hour for a list or a mapping. `float` reads a bool as 1 or 0,
            // and 0 is out of range.
            Some(Value::Bool(_) | Value::Array(_) | Value::Object(_)) => 1.0,
        };
        let due = match obj.get("due") {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) if s.is_empty() => None,
            Some(Value::String(s)) if due_shape(s) || keeps_due(s) => Some(s.clone()),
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
        let source = match obj.get("source") {
            None => None,
            Some(Value::String(s)) => Some(s.clone()),
            Some(_) => return None,
        };
        let why = match obj.get("why") {
            None => String::new(),
            Some(Value::String(s)) => s.clone(),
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
            links: obj.get("links").cloned(),
            source,
            why,
        });
    }
    Some(out)
}

/// `priorities.MAX_HOURS`.
const MAX_HOURS: f64 = 200.0;

/// Days from `day` (days since 1970-01-01) to a `YYYY-MM-DD` due date, or
/// None when `date.fromisoformat` would fail.
pub fn due_days(due: &str, day: i64) -> Option<i64> {
    due_shape(due).then(|| saved_due_days(due, day)).flatten()
}

/// `due_days` for a saved task, which Python reads with every form that
/// `date.fromisoformat` accepts, also `YYYYMMDD` and an ISO week.
pub fn saved_due_days(due: &str, day: i64) -> Option<i64> {
    let epoch = chrono::NaiveDate::from_ymd_opt(1970, 1, 1)?;
    Some((iso_date(due)? - epoch).num_days() - day)
}

/// The calendar and week forms accepted by Python's `date.fromisoformat`.
pub fn iso_date(day: &str) -> Option<chrono::NaiveDate> {
    use chrono::{Datelike, NaiveDate};
    let day = compact_date_prefix(day).unwrap_or(day);
    if !day
        .bytes()
        .all(|c| c.is_ascii_digit() || matches!(c, b'W' | b'-'))
    {
        return None;
    }
    let date = match day.as_bytes() {
        [_, _, _, _, b'-', _, _, b'-', _, _]
            if day
                .bytes()
                .enumerate()
                .all(|(i, b)| i == 4 || i == 7 || b.is_ascii_digit()) =>
        {
            NaiveDate::parse_from_str(day, "%Y-%m-%d").ok()?
        }
        [_, _, _, _, b'-', b'W', _, _] | [_, _, _, _, b'-', b'W', _, _, b'-', _] => {
            week_day(&day[..4], &day[6..8], day.get(9..))?
        }
        [_, _, _, _, b'W', _, _] | [_, _, _, _, b'W', _, _, _] => week_day(
            &day[..4],
            &day[5..7],
            day.get(7..).filter(|s| !s.is_empty()),
        )?,
        bytes if bytes.len() == 8 && bytes.iter().all(u8::is_ascii_digit) => {
            NaiveDate::parse_from_str(day, "%Y%m%d").ok()?
        }
        _ => return None,
    };
    (1..=9999).contains(&date.year()).then_some(date)
}

// CPython's ten-byte compact form reads eight bytes. It keeps the original
// value when that date is saved with a task.
fn compact_date_prefix(day: &str) -> Option<&str> {
    (day.len() == 10 && day.as_bytes()[4] != b'-')
        .then_some(day.get(..8))
        .flatten()
}

fn week_day(year: &str, week: &str, day: Option<&str>) -> Option<chrono::NaiveDate> {
    if !year.bytes().chain(week.bytes()).all(|b| b.is_ascii_digit()) {
        return None;
    }
    let year = year.parse::<i32>().ok()?;
    if year == 0 {
        return None;
    }
    let week = week.parse::<u32>().ok()?;
    let day = day.unwrap_or("1").parse::<u32>().ok()?;
    let weekday = chrono::Weekday::try_from(day.checked_sub(1)? as u8).ok()?;
    chrono::NaiveDate::from_isoywd_opt(year, week, weekday)
}

impl Planner {
    /// `priorities.rank(planner._gap_priorities(), today=day)`.
    pub fn new(
        tasks: Vec<Task>,
        day: i64,
        at: &chrono::DateTime<chrono::FixedOffset>,
        inputs: Inputs,
    ) -> Option<Planner> {
        let (ladder, level) = inputs.promotion_target();
        let gp: BTreeMap<String, f64> = match careerbrew_career::promo::assess(ladder, level, at) {
            Ok(assessment) => careerbrew_career::promo::gaps(&assessment)
                .into_iter()
                .map(|gap| (gap.tag_key(), gap.priority))
                .collect(),
            // Web plans still schedule work when the saved ladder or level is gone.
            Err(error) if inputs.promotion.is_some() && error.class == "LadderError" => {
                BTreeMap::new()
            }
            Err(_) => return None,
        };
        let top = {
            let m = gp.values().copied().fold(None, |acc: Option<f64>, v| {
                Some(acc.map_or(v, |a| a.max(v)))
            });
            match m {
                Some(v) if v != 0.0 => v,
                _ => 1.0,
            }
        };
        let linked = inputs
            .projects
            .iter()
            .map(|(task, project)| (task.clone(), Value::String(project.clone())))
            .collect();
        let mut ranked = Vec::new();
        // (score with the goal off, due soon), for `growth::capped`.
        let mut soon = Vec::new();
        for (i, t) in tasks.iter().enumerate() {
            if !t.open {
                continue;
            }
            let mut urgency = t.urgency;
            if let Some(due) = &t.due {
                if saved_due_days(due, day).is_some_and(|d| d <= 2) {
                    urgency += 3.0;
                }
            }
            let tags = careerbrew_projects::growth::ladder_tags(
                t.competencies.iter().cloned(),
                inputs.growth.is_some(),
            );
            let inferred = tags.is_empty();
            let dims: Vec<String> = if inferred {
                careerbrew_career::ladder_grade::dims_of(&t.title, Some(ladder))
                    .ok()?
                    .into_iter()
                    .map(|v| v.as_str().map(str::to_string))
                    .collect::<Option<Vec<_>>>()?
            } else {
                tags
            };
            let growth_area = inputs
                .growth
                .as_ref()
                .and_then(|push| push.area(&t.title, &t.competencies));
            let grown = inputs
                .growth
                .as_ref()
                .filter(|_| growth_area.is_some())
                .map_or(0.0, |push| push.bonus);
            let ladder = |dims: &[String]| {
                let best = dims
                    .iter()
                    .map(|c| gp.get(c).copied().unwrap_or(0.0))
                    .fold(None, |acc: Option<f64>, v| {
                        Some(acc.map_or(v, |a| a.max(v)))
                    })
                    .unwrap_or(0.0);
                (3.0 * best / top, best)
            };
            let (bonus, priority) = ladder(&dims);
            // The goal drops `ai-*` tags; the goal-off score keeps them.
            let own = if t.competencies.is_empty() {
                bonus
            } else {
                ladder(&t.competencies).0
            };
            let project = if inputs.project_priority.is_empty() {
                None
            } else {
                let task = serde_json::json!({"id": t.id, "title": t.title, "links": t.links});
                match project_priority::of_task(&task, &linked, &inputs.project_priority) {
                    Some(entry) => {
                        let rank = usize::try_from(entry["rank"].as_u64()?).ok()?;
                        Some(ProjectRank {
                            name: entry["name"].as_str()?.to_owned(),
                            rank,
                            bonus: project_priority::bonus(rank, inputs.project_priority.len()),
                        })
                    }
                    None => None,
                }
            };
            let project_bonus = project.as_ref().map_or(0.0, |rank| rank.bonus);
            let size = t.est.max(0.25);
            let s = (t.impact_n + urgency + bonus + project_bonus + grown) / size.sqrt();
            let reference = (t.impact_n + urgency + own + project_bonus) / size.sqrt();
            let due = t.due.as_ref().and_then(|due| saved_due_days(due, day));
            soon.push((
                careerbrew_projects::python_round(reference, 2),
                due.is_some_and(|d| d <= 2),
            ));
            ranked.push(Ranked {
                task: i,
                score: careerbrew_projects::python_round(s, 2),
                growth_area,
                growth_bonus: grown,
                promo_bonus: careerbrew_projects::python_round(bonus, 2),
                gaps: dims
                    .iter()
                    .filter(|c| {
                        !c.trim().is_empty()
                            && gp.get(*c).is_some_and(|p| !inferred || *p >= priority)
                    })
                    .cloned()
                    .collect(),
                ladder_dims: dims,
                project,
            });
        }
        let seen = ranked
            .iter()
            .zip(&soon)
            .map(|(r, (base, due))| (tasks[r.task].id.as_str(), *base, r.score, *due))
            .collect::<Vec<_>>();
        let scores = careerbrew_projects::growth::capped(&seen);
        for (r, score) in ranked.iter_mut().zip(scores) {
            // A due task can cap the growth lift after ranking.
            if score != r.score {
                let size = tasks[r.task].est.max(0.25);
                r.growth_bonus = careerbrew_projects::python_round(
                    r.growth_bonus + (score - r.score) * size.sqrt(),
                    2,
                );
            }
            r.score = score;
        }
        ranked.sort_by(|a, b| {
            b.score
                .total_cmp(&a.score)
                .then_with(|| tasks[a.task].id.cmp(&tasks[b.task].id))
        });
        Some(Planner {
            tasks,
            ranked,
            inputs,
        })
    }

    /// `calibration()`: everyone's ratio.
    fn global_cal(&self) -> Calibration {
        median(self.inputs.ratios.iter().collect())
    }

    /// `calibration(t, rows, of)`: the ratio of the task's project, then of
    /// its source, when that has `CALIBRATE_MIN` (3) rows; else everyone's.
    fn cal(&self, task: usize) -> f64 {
        let of = &self.inputs.projects;
        if let Some(project) = of.get(&self.tasks[task].id) {
            let mine: Vec<&Ratio> = self
                .inputs
                .ratios
                .iter()
                .filter(|r| r.task.as_ref().and_then(|t| of.get(t)) == Some(project))
                .collect();
            if mine.len() >= 3 {
                return median(mine).value;
            }
        }
        let src = match self.tasks[task].source.as_deref() {
            None | Some("") => "user",
            Some(s) => s,
        };
        let same: Vec<&Ratio> = self
            .inputs
            .ratios
            .iter()
            .filter(|r| r.source.as_deref() == Some(src))
            .collect();
        if same.len() >= 3 {
            median(same).value
        } else {
            self.global_cal().value
        }
    }

    /// `priorities.estimate(t) * 60 * calibration(t, rows, of)`.
    fn need_f(&self, task: usize) -> f64 {
        self.tasks[task].est * 60.0 * self.cal(task)
    }

    /// `int(priorities.estimate(t) * 60 * calibration(t, rows, of))`.
    fn need(&self, task: usize) -> i64 {
        #[allow(clippy::cast_possible_truncation)]
        let n = self.need_f(task) as i64;
        n
    }

    /// Yesterday's plan holds this ranked task.
    fn carried(&self, ri: usize) -> bool {
        self.inputs
            .carry
            .contains(&self.tasks[self.ranked[ri].task].id)
    }

    /// `planner._reason(t, gp)`.
    pub fn reason(&self, r: &Ranked) -> String {
        let t = &self.tasks[r.task];
        let mut bits = Vec::new();
        if let Some(due) = &t.due {
            bits.push(format!("due {due}"));
        }
        if let Some(project) = &r.project {
            bits.push(format!(
                "project {} (priority {} of {})",
                project.name,
                project.rank,
                self.inputs.project_priority.len()
            ));
        }
        if r.promo_bonus != 0.0 && !r.gaps.is_empty() {
            bits.push(format!("closes promotion gap {}", r.gaps.join(",")));
        }
        bits.push(format!("impact {}", t.impact));
        bits.join("; ")
    }

    /// The rank numbers of the task at ranked index `ri`.
    pub fn parts(&self, ri: usize) -> Parts<'_> {
        let r = &self.ranked[ri];
        let t = &self.tasks[r.task];
        Parts {
            score: r.score,
            bonus: r.promo_bonus,
            impact: t.impact_n,
            urgency: t.urgency,
            competencies: if t.competencies.is_empty() {
                &r.gaps
            } else {
                &t.competencies
            },
        }
    }

    /// The gates of `day`, in the order they are placed.
    pub fn gates(&self, day: i64) -> &[Gate] {
        self.inputs.gates.get(&day).map_or(&[], Vec::as_slice)
    }

    /// Places `gates`, then `order` (indexes into `ranked`), into `blocks`
    /// first-fit; `free` is the whole day's free minutes.
    fn place(&self, day: i64, mut blocks: Vec<Block>, gates: &[Gate], order: &[usize]) -> Built {
        let free = free_minutes(&blocks);
        #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
        let mut budget = (free as f64 * 0.8) as i64;
        let (mut schedule, mut left) = (Vec::new(), Vec::new());
        let (mut placed, mut gates_left) = (Vec::new(), Vec::new());
        for (i, gate) in gates.iter().enumerate() {
            let slot = blocks.iter().position(|b| gate.fits(b.start, b.minutes()));
            let Some(slot) = slot.filter(|_| gate.minutes <= budget) else {
                gates_left.push(i);
                continue;
            };
            budget -= gate.minutes;
            let s = blocks[slot].start;
            let e = s + gate.minutes * MIN_US;
            placed.push((i, s, e));
            blocks[slot].start = e + 5 * MIN_US;
            blocks.retain(|b| b.minutes() >= MIN_BLOCK_MIN);
        }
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
        Built {
            calendar_incomplete: self.inputs.calendar.incomplete_on(day),
            schedule,
            unplaced: left,
            free,
            gates: placed,
            gates_unplaced: gates_left,
        }
    }
}

/// Local wall-clock microseconds of `hh:mm` on `day`.
pub fn at(day: i64, hh: i64, mm: i64) -> i64 {
    day * DAY_US + (hh * 60 + mm) * MIN_US
}

/// The wall time of `day` that no clock in `zone` shows.
fn skipped(zone: chrono_tz::Tz, day: i64) -> Option<(i64, i64)> {
    use chrono::TimeZone;
    // Every zone changes by a multiple of this step.
    const STEP: u8 = 15;
    let missing: Vec<i64> = (0..24 * 60_i64)
        .step_by(usize::from(STEP))
        .map(|minute| at(day, 0, minute))
        .filter(|&wall| {
            chrono::DateTime::from_timestamp_micros(wall).is_some_and(|utc| {
                zone.from_local_datetime(&utc.naive_utc())
                    .earliest()
                    .is_none()
            })
        })
        .collect();
    Some((
        *missing.first()?,
        missing.last()? + i64::from(STEP) * MIN_US,
    ))
}

/// `free_blocks(day, evs, now)` with the given work hours.
fn free_blocks(inputs: &Inputs, day: i64, now: Option<i64>) -> Vec<Block> {
    let (mut start, end) = (at(day, 0, inputs.start_min), at(day, 0, inputs.end_min));
    if let Some(now) = now {
        if now > start {
            // The schedule displays whole minutes. Start at or after the clock time.
            let next_minute = now + (MIN_US - now.rem_euclid(MIN_US)).rem_euclid(MIN_US);
            start = next_minute.min(end);
        }
    }
    let (mut blocks, mut current) = (Vec::new(), start);
    let mut busy: Vec<(i64, i64)> = inputs
        .calendar
        .day(day)
        .iter()
        .map(|event| (event.start, event.end))
        .collect();
    if let Some(zone) = inputs.skips {
        busy.extend(skipped(zone, day));
        busy.sort_unstable();
    }
    for (from, to) in busy {
        if to <= current || from >= end {
            continue;
        }
        if from > current {
            blocks.push(Block {
                start: current,
                end: from.min(end),
            });
        }
        current = current.max(to);
    }
    if current < end {
        blocks.push(Block {
            start: current,
            end,
        });
    }
    blocks.retain(|b| b.minutes() >= 1);
    blocks
}

fn free_minutes(blocks: &[Block]) -> i64 {
    blocks.iter().map(|b| b.minutes()).sum()
}

impl Inputs {
    /// The short plan uses the same work hours and missing times as build.
    pub fn free_minutes(&self, day: i64, now: Option<i64>) -> i64 {
        free_minutes(&free_blocks(self, day, now))
    }

    /// Keep the ordinary pre-work countdown unless the work window
    /// crosses a clock change. Then count only scheduled wall minutes,
    /// stopping at the next meeting even if more blocks follow.
    pub fn next_minutes(&self, day: i64, now: i64, end: i64) -> i64 {
        use chrono::{Offset, TimeZone};
        let changes = self.skips.is_some_and(|zone| {
            let offset = |minute| {
                let wall = chrono::DateTime::from_timestamp_micros(at(day, 0, minute))?;
                zone.from_local_datetime(&wall.naive_utc())
                    .single()
                    .map(|t| t.offset().fix())
            };
            !matches!((offset(self.start_min), offset(self.end_min)), (Some(a), Some(b)) if a == b)
        });
        // A meeting before the shift still has a countdown. Zero would
        // tell the caller that work hours are over.
        if !changes || end <= at(day, 0, self.start_min) {
            return (end - now).div_euclid(MIN_US);
        }
        let mut blocks = free_blocks(self, day, Some(now));
        blocks.retain(|b| b.start < end);
        if let Some(last) = blocks.last_mut() {
            last.end = last.end.min(end);
        }
        free_minutes(&blocks)
    }
}

/// One built day plan (`planner.build(day, now)`).
pub struct Built {
    /// Gaps between known meetings are provisional when any source failed.
    pub calendar_incomplete: bool,
    pub schedule: Vec<(usize, i64, i64)>,
    pub unplaced: Vec<usize>,
    pub free: i64,
    /// Placed gates, by index into `Planner::gates`; they come before the
    /// tasks.
    pub gates: Vec<(usize, i64, i64)>,
    pub gates_unplaced: Vec<usize>,
}

impl Built {
    /// The number of placed blocks.
    pub fn len(&self) -> usize {
        self.gates.len() + self.schedule.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl Planner {
    /// Whether `now` is in a meeting, just before one, or free.
    pub fn moment(&self, day: i64, now: i64) -> Moment {
        let calendar = &self.inputs.calendar;
        let end_min = self.inputs.end_min;
        let end = at(day, 0, end_min);
        if now >= end {
            return Moment::Free(0);
        }
        let (first, next_day) = (at(day, 0, 0), at(day + 1, 0, 0));
        let mut events = calendar.day(day).iter();
        if events.any(|e| e.start <= first && e.end >= next_day) {
            return Moment::Away;
        }
        let upcoming = || {
            calendar
                .day(day)
                .iter()
                .filter(|e| e.end > now && e.start < end)
        };
        if upcoming().any(|e| e.start <= now) {
            return Moment::Meeting;
        }
        let next = upcoming().find(|e| e.start > now).map(|e| e.start);
        match next {
            Some(start) if start - now <= PREP_WINDOW_MIN * MIN_US => {
                Moment::Prepare((start - now).div_euclid(MIN_US))
            }
            _ => {
                let end = next.unwrap_or(end);
                Moment::Free(self.inputs.next_minutes(day, now, end))
            }
        }
    }

    pub fn build(&self, day: i64, now: i64) -> Built {
        let blocks = free_blocks(&self.inputs, day, Some(now));
        // Carry unfinished work first, preserving rank order within each group.
        let mut order: Vec<usize> = (0..self.ranked.len()).collect();
        order.sort_by_key(|&ri| !self.carried(ri));
        self.place(day, blocks, self.gates(day), &order)
    }

    /// The ids of `built`'s blocks, in schedule order.
    pub fn ids(&self, day: i64, built: &Built) -> Vec<String> {
        let gates = self.gates(day);
        built
            .gates
            .iter()
            .map(|g| gates[g.0].id.clone())
            .chain(
                built
                    .schedule
                    .iter()
                    .map(|t| self.tasks[self.ranked[t.0].task].id.clone()),
            )
            .collect()
    }

    fn carry_day(&self, day: i64, days: i64) -> Option<i64> {
        (day..day + days.min(7)).find(|&d| self.inputs.workday(d))
    }

    /// `plan_week(day, days, now)`: each day's placed blocks. Gates take
    /// room on workdays only.
    pub fn week_built(&self, day: i64, now: i64, days: i64) -> Vec<Built> {
        let mut remaining: Vec<usize> = (0..self.ranked.len()).collect();
        let carry_day = self.carry_day(day, days);
        let mut out = Vec::new();
        for i in 0..days {
            let d = day + i;
            let workday = self.inputs.workday(d);
            let blocks = if workday {
                free_blocks(
                    &self.inputs,
                    d,
                    (now.div_euclid(DAY_US) == d).then_some(now),
                )
            } else {
                Vec::new()
            };
            let mut order = remaining.clone();
            if Some(d) == carry_day && !self.inputs.carry.is_empty() {
                order.sort_by_key(|&ri| !self.carried(ri));
            }
            let gates = if workday { self.gates(d) } else { &[] };
            let built = self.place(d, blocks, gates, &order);
            // Back in rank order after the carry-over day.
            remaining.clone_from(&built.unplaced);
            remaining.sort_unstable();
            out.push(built);
        }
        out
    }

    /// `week_built`'s tasks, by ranked index.
    pub fn week(&self, day: i64, now: i64, days: i64) -> Vec<Vec<usize>> {
        self.week_built(day, now, days)
            .into_iter()
            .map(|b| b.schedule.into_iter().map(|(ri, _, _)| ri).collect())
            .collect()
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
        let gates = self.gates(day);
        for &(i, start, end) in &built.gates {
            let gate = &gates[i];
            let mut item = vec![
                (s("carry_over"), Canon::Bool(false)),
                (s("end"), Canon::Str(offset(end)?)),
                (
                    s(if gate.project.is_some() {
                        "gate"
                    } else {
                        "goal"
                    }),
                    Canon::Bool(true),
                ),
                (s("reason"), Canon::Str(gate.placement_reason(built))),
                (s("start"), Canon::Str(offset(start)?)),
                (s("task"), s(&gate.id)),
                (s("title"), s(&gate.title)),
            ];
            if let Some(project) = &gate.project {
                // Keys stay sorted: `project` follows `gate`.
                item.insert(3, (s("project"), s(project)));
            }
            items.push(Canon::Map(item));
        }
        for &(ri, start, end) in &built.schedule {
            let r = &self.ranked[ri];
            let t = &self.tasks[r.task];
            items.push(Canon::Map(vec![
                (s("carry_over"), Canon::Bool(self.carried(ri))),
                (s("end"), Canon::Str(offset(end)?)),
                (s("reason"), Canon::Str(self.reason(r))),
                (s("start"), Canon::Str(offset(start)?)),
                (s("task"), s(&t.id)),
                (s("title"), s(&t.title)),
            ]));
        }
        #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
        let focus = (built.free as f64 * 0.8) as i64;
        let cal = self.global_cal();
        #[allow(clippy::cast_possible_truncation)]
        let cal = if cal.whole {
            Canon::Int((cal.value as i64).into())
        } else {
            Canon::Float(cal.value)
        };
        Some(Canon::Map(vec![
            (
                s("calendar_connected"),
                Canon::Bool(self.inputs.calendar.connected),
            ),
            (
                s("calendar_errors"),
                Canon::List(
                    self.inputs
                        .calendar
                        .errors_on(day)
                        .iter()
                        .map(|e| s(e))
                        .collect(),
                ),
            ),
            (s("calibration"), cal),
            (s("day"), s(&iso_day(day))),
            (s("focus_minutes"), Canon::Int(focus.into())),
            (s("free_minutes"), Canon::Int(built.free.into())),
            (
                s("meetings"),
                Canon::List(
                    self.inputs
                        .calendar
                        .day(day)
                        .iter()
                        .map(|m| {
                            Canon::Map(vec![
                                (s("end"), s(&m.end_text)),
                                (s("start"), s(&m.start_text)),
                                (s("title"), s(&m.title)),
                            ])
                        })
                        .collect(),
                ),
            ),
            (s("schedule"), Canon::List(items)),
            (
                s("unplaced"),
                Canon::List(
                    built
                        .gates_unplaced
                        .iter()
                        .map(|&i| s(&gates[i].id))
                        .chain(
                            built
                                .unplaced
                                .iter()
                                .map(|&ri| s(&self.tasks[self.ranked[ri].task].id)),
                        )
                        .collect(),
                ),
            ),
        ]))
    }

    /// The ranked index of a task id.
    pub fn ranked_of(&self, id: &str) -> Option<usize> {
        self.ranked.iter().position(|r| self.tasks[r.task].id == id)
    }

    /// The smallest whole-minute window that can select this schedule row.
    /// Python reads its reason before considering an urgent replacement.
    #[allow(clippy::cast_possible_truncation)]
    pub fn saved_window(&self, id: &str, day: i64, now: i64) -> Option<(i64, bool)> {
        if let Some(gate) = self.gates(day).iter().find(|gate| gate.id == id) {
            return gate
                .fits(now, gate.minutes)
                .then_some((gate.minutes.max(1), gate.project.is_none()));
        }
        let task = self.ranked[self.ranked_of(id)?].task;
        Some(((self.need_f(task).ceil() as i64).max(1), true))
    }

    /// Prefer the first fitting planned task unless a higher-ranked,
    /// unscheduled task due today or earlier also fits.
    /// An open gate kept in the plan wins in its plan order.
    pub fn next_task(&self, plan: &[String], day: i64, now: i64, window: i64) -> Option<NextTask> {
        #[allow(clippy::cast_precision_loss)]
        let fits = |ri: usize| self.need_f(self.ranked[ri].task) <= window as f64;
        let gates = self.gates(day);
        let mut found = None;
        for id in plan {
            if let Some(index) = gates.iter().position(|g| g.id == *id) {
                let gate = &gates[index];
                if gate.fits(now, window) {
                    let end = now + window * MIN_US;
                    let end = gate.deadline.map_or(end, |d| end.min(d));
                    let free = (end - now).div_euclid(MIN_US);
                    return Some(NextTask::Gate { index, free });
                }
            }
            if let Some(ri) = self.ranked_of(id).filter(|&ri| fits(ri)) {
                found = Some(ri);
                break;
            }
        }
        if let Some(planned) = found {
            let urgent = self
                .ranked
                .iter()
                .enumerate()
                .take(planned)
                .find(|&(ri, ranked)| {
                    let task = &self.tasks[ranked.task];
                    ranked.score > self.ranked[planned].score
                        && !plan.contains(&task.id)
                        && task
                            .due
                            .as_deref()
                            .and_then(|due| saved_due_days(due, day))
                            .is_some_and(|days| days <= 0)
                        && fits(ri)
                });
            return Some(urgent.map_or(NextTask::Planned(planned), |(ri, _)| NextTask::Urgent(ri)));
        }
        (0..self.ranked.len())
            .find(|&ri| fits(ri))
            .map(NextTask::Fallback)
    }
}

/// One placed block of a week plan.
pub struct WeekItem {
    pub id: String,
    pub title: String,
    pub start: i64,
    pub end: i64,
    pub carry_over: bool,
    pub reason: String,
    pub kind: WeekKind,
}

pub enum WeekKind {
    Task,
    /// A prep gate of this project.
    Gate(String),
    /// A study block.
    Goal,
}

/// One day of a week plan.
pub struct WeekDay {
    pub day: i64,
    pub workday: bool,
    pub free: i64,
    pub items: Vec<WeekItem>,
}

/// `plan_week(day, days, now)`, with what its last day lists as left over.
pub struct Week {
    pub days: Vec<WeekDay>,
    /// The ids of the tasks the days had no room for, in rank order.
    pub unplaced: Vec<String>,
    /// The ids and minutes of the tasks longer than any day's focus time.
    pub too_big: Vec<(String, i64)>,
    /// The longest focus block, unknown if any workday has missing events.
    pub day_focus: Option<i64>,
}

impl Planner {
    /// The blocks of one built day; `first` marks yesterday's tasks.
    pub fn items(&self, d: i64, built: &Built, first: bool) -> Vec<WeekItem> {
        let gates = self.gates(d);
        let mut items = Vec::new();
        for &(g, start, end) in &built.gates {
            let gate = &gates[g];
            items.push(WeekItem {
                id: gate.id.clone(),
                title: gate.title.clone(),
                start,
                end,
                carry_over: false,
                reason: gate.placement_reason(built),
                kind: gate.project.clone().map_or(WeekKind::Goal, WeekKind::Gate),
            });
        }
        for &(ri, start, end) in &built.schedule {
            let task = &self.tasks[self.ranked[ri].task];
            items.push(WeekItem {
                id: task.id.clone(),
                title: task.title.clone(),
                start,
                end,
                carry_over: first && self.carried(ri),
                reason: self.reason(&self.ranked[ri]),
                kind: WeekKind::Task,
            });
        }
        items
    }

    /// `focus._task_why`: the numbers `rank` used and the task's rank.
    pub fn why(&self, ri: usize, day: i64) -> String {
        let r = &self.ranked[ri];
        let t = &self.tasks[r.task];
        let project = r.project.as_ref();
        careerbrew_projects::focus::Rank {
            score: r.score,
            impact: t.impact_n,
            urgency: t.urgency,
            due: t.due.as_deref().and_then(|due| saved_due_days(due, day)),
            size: t.est.max(0.25),
            promotion: r.promo_bonus,
            dimensions: &r.ladder_dims,
            project: project.map_or("", |p| p.name.as_str()),
            project_bonus: project.map_or(0.0, |p| p.bonus),
            project_rank: project.map_or(0, |p| p.rank),
            projects: self.inputs.project_priority.len(),
            growth: r.growth_bonus,
            area: r.growth_area.as_deref().unwrap_or_default(),
        }
        .explain(ri + 1, self.ranked.len())
    }

    pub fn plan_week(&self, day: i64, now: i64, days: i64) -> Week {
        let mut remaining: BTreeSet<usize> = (0..self.ranked.len()).collect();
        let mut day_focus: Option<i64> = Some(0);
        let carry_day = self.carry_day(day, days);
        let mut out = Vec::new();
        for (d, built) in (day..).zip(self.week_built(day, now, days)) {
            let workday = self.inputs.workday(d);
            if workday && built.calendar_incomplete {
                day_focus = None;
            } else if workday && day_focus.is_some() {
                let whole = free_blocks(&self.inputs, d, None);
                let free = free_minutes(&whole);
                #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
                let focus = (free as f64 * 0.8) as i64;
                let longest = whole.iter().map(|b| b.minutes()).max().unwrap_or(0);
                day_focus = day_focus.map(|limit| limit.max(focus.min(longest)));
            }
            for &(ri, _, _) in &built.schedule {
                remaining.remove(&ri);
            }
            let items = self.items(d, &built, Some(d) == carry_day);
            out.push(WeekDay {
                day: d,
                workday,
                free: built.free,
                items,
            });
        }
        let (mut unplaced, mut too_big) = (Vec::new(), Vec::new());
        if let Some(limit) = day_focus {
            for ri in remaining {
                let task = self.ranked[ri].task;
                let id = self.tasks[task].id.clone();
                let need = self.need(task);
                if limit > 0 && need > limit {
                    too_big.push((id, need));
                } else {
                    unplaced.push(id);
                }
            }
        }
        Week {
            days: out,
            unplaced,
            too_big,
            day_focus,
        }
    }
}

/// `focus._due_text`.
pub fn due_text(days: i64) -> String {
    let s = |n: i64| if n == 1 { "" } else { "s" };
    match days {
        d if d < 0 => format!("overdue by {} day{}", -d, s(-d)),
        0 => "due today".to_string(),
        d => format!("due in {d} day{}", s(d)),
    }
}

/// `YYYY-MM-DD` of days since 1970-01-01.
pub fn iso_day(day: i64) -> String {
    let epoch = chrono::NaiveDate::from_ymd_opt(1970, 1, 1).unwrap_or_default();
    (epoch + chrono::Duration::days(day))
        .format("%Y-%m-%d")
        .to_string()
}

#[cfg(test)]
mod calibration_tests {
    use super::{tasks_from_rows, Inputs, Planner, Ratio};
    use serde_json::json;

    fn ratio(task: &str, value: f64, source: &str) -> Ratio {
        Ratio {
            value,
            whole: false,
            source: Some(source.to_owned()),
            task: Some(task.to_owned()),
        }
    }

    #[test]
    fn calibration_uses_the_project_then_the_source_then_everyone() {
        let rows = [
            json!({"id": "new-billing", "title": "a", "source": "user"}),
            json!({"id": "new-user", "title": "b", "source": "user"}),
            json!({"id": "new-agent", "title": "c", "source": "agent"}),
            json!({"id": "new-plugin", "title": "d", "source": "plugin"}),
        ];
        let mut inputs = Inputs::default();
        inputs
            .projects
            .insert("new-billing".into(), "billing".into());
        for id in ["b1", "b2", "b3"] {
            inputs.projects.insert(id.into(), "billing".into());
            inputs.ratios.push(ratio(id, 2.0, "user"));
        }
        for id in ["o1", "o2", "o3", "o4", "o5"] {
            inputs.ratios.push(ratio(id, 1.0, "user"));
        }
        for id in ["g1", "g2", "g3"] {
            inputs.ratios.push(ratio(id, 1.5, "agent"));
        }
        let planner = Planner {
            tasks: tasks_from_rows(&rows).unwrap(),
            ranked: Vec::new(),
            inputs,
        };
        // The project's three rows, the user's eight, the agent's three, and
        // everyone's eleven for a source with no rows.
        let got: Vec<f64> = (0..4).map(|task| planner.cal(task)).collect();
        assert_eq!(got, [2.0, 1.0, 1.5, 1.5]);
        assert!((planner.global_cal().value - 1.5).abs() < f64::EPSILON);
    }
}

#[cfg(test)]
mod week_tests {
    use super::{at, tasks_from_rows, Inputs, Planner, Ranked, Week};
    use chrono::NaiveDate;
    use serde_json::json;
    fn day(day: u32) -> i64 {
        let date = NaiveDate::from_ymd_opt(2026, 10, day).unwrap();
        (date - NaiveDate::default()).num_days()
    }

    /// Tasks `t001`, `t002`, …, ranked in the order given.
    fn planner(hours: &[f64], inputs: Inputs) -> Planner {
        let rows: Vec<_> = hours
            .iter()
            .enumerate()
            .map(|(i, h)| json!({"id": format!("t{:03}", i + 1), "title": "a", "estimate_h": h}))
            .collect();
        Planner {
            tasks: tasks_from_rows(&rows).unwrap(),
            ranked: (0..hours.len())
                .map(|task| Ranked {
                    task,
                    score: 0.0,
                    promo_bonus: 0.0,
                    gaps: Vec::new(),
                    ladder_dims: Vec::new(),
                    growth_area: None,
                    growth_bonus: 0.0,
                    project: None,
                })
                .collect(),
            inputs,
        }
    }

    #[test]
    fn a_negative_growth_adjustment_is_a_limit() {
        let mut plan = planner(&[1.0], Inputs::default());
        plan.ranked[0].growth_bonus = -0.5;
        plan.ranked[0].score = 5.5;
        let why = plan.why(0, day(23));
        assert!(why.contains("growth limit -0.5"), "{why}");
    }

    fn placed(week: &Week) -> Vec<&str> {
        let items = week.days.iter().flat_map(|day| &day.items);
        items.map(|item| item.id.as_str()).collect()
    }

    #[test]
    fn a_week_places_each_task_once_and_only_on_workdays() {
        // Friday 2026-10-23 to Monday.
        let week = planner(&[6.0, 2.0, 1.0], Inputs::default()).plan_week(day(23), 0, 4);
        let workdays: Vec<bool> = week.days.iter().map(|day| day.workday).collect();
        assert_eq!(workdays, [true, false, false, true]);
        assert!(week.days[1].items.is_empty() && week.days[2].items.is_empty());
        let mut ids = placed(&week);
        ids.sort_unstable();
        assert_eq!(ids, ["t001", "t002", "t003"]);
    }

    #[test]
    fn failed_calendar_keeps_study_but_cannot_set_week_limits() {
        let monday = day(19);
        let mut inputs = Inputs::default();
        inputs.calendar.connected = true;
        inputs
            .calendar
            .errors
            .push(crate::meetings::RECONNECT.into());
        let study = super::Gate::study(&json!({
            "id":"goal:lesson", "title":"Graphs", "reason":"your goal", "minutes":30
        }))
        .unwrap();
        inputs.gates.insert(monday, vec![study]);
        let plan = planner(&[6.0, 6.0, 12.0], inputs);
        let now = at(monday, 8, 0);
        let week = plan.plan_week(monday, now, 1);
        let study = &week.days[0].items[0];
        assert_eq!(study.id, "goal:lesson");
        assert!(study.reason.contains("not confirmed"));
        let saved = plan
            .plan_canon(monday, &plan.build(monday, now), &|t| Some(t.to_string()))
            .unwrap();
        assert!(saved.to_json().to_string().contains("not confirmed"));
        assert!(week.unplaced.is_empty() && week.too_big.is_empty());
    }

    #[test]
    fn a_task_longer_than_a_days_focus_is_too_big_not_out_of_room() {
        let week = planner(&[12.0], Inputs::default()).plan_week(day(19), 0, 14);
        assert!(week.unplaced.is_empty(), "{:?}", week.unplaced);
        assert_eq!(week.too_big, [("t001".to_owned(), 720)]);
        assert_eq!(week.day_focus, Some(408));
    }

    #[test]
    fn full_days_leave_tasks_waiting_apart_from_the_too_big_one() {
        let week = planner(&[6.0, 6.0, 6.0, 6.0, 12.0], Inputs::default()).plan_week(day(19), 0, 2);
        assert_eq!(week.unplaced, ["t003", "t004"]);
        assert_eq!(week.too_big, [("t005".to_owned(), 720)]);
    }

    #[test]
    fn the_first_day_of_a_week_is_todays_plan_with_yesterdays_tasks_first() {
        let inputs = Inputs {
            carry: ["t003".to_owned()].into(),
            ..Inputs::default()
        };
        let planner = planner(&[2.0, 1.0, 1.5], inputs);
        let now = at(day(19), 14, 0);
        let week = planner.plan_week(day(19), now, 3);
        let first = &week.days[0];
        assert_eq!((first.free, first.items[0].id.as_str()), (210, "t003"));
        assert!(first.items[0].carry_over);
        assert!(first.items.iter().skip(1).all(|item| !item.carry_over));
        let today: Vec<(String, i64)> = planner
            .build(day(19), now)
            .schedule
            .iter()
            .map(|&(ri, start, _)| (planner.tasks[ri].id.clone(), start))
            .collect();
        let shown: Vec<(String, i64)> = first
            .items
            .iter()
            .map(|item| (item.id.clone(), item.start))
            .collect();
        assert_eq!(shown, today);
    }
}
