//! The job search measure of US-116 (`jobs/search.py`), shared by the CLI
//! and the web server. None: Python must answer.
use crate::career_ops::{
    application_text, company_key, report_files_utf8, tracker_paths, tracker_stages_text,
};
use crate::clock::{py_now, zone_name};
use crate::py::py_string;
use crate::stored::py_round;
use crate::when;
use careerbrew_vault::canon::Canon;
use std::path::{Path, PathBuf};

pub const BASELINE_HOURS: f64 = 234.0;
pub const BASELINE_WEEKS: f64 = 39.0;
pub const TARGET_FACTOR: f64 = 3.0;
pub const PIVOT_FACTOR: f64 = 2.0;
pub const HOURS_PER_WEEK: f64 = 6.0;
pub const CAP_HOURS_WEEK: f64 = 8.0;
pub const FUNNEL: [&str; 4] = ["applied", "screen", "onsite", "offer"];
pub const STAGES: &[&str] = &[
    "applied",
    "screen",
    "onsite",
    "offer",
    "rejected",
    "withdrawn",
];
pub const PIVOT_LINES: &[&str] = &["past-pivot", "past-pivot-hours"];

pub struct Io<'a> {
    pub ctx: &'a careerbrew_vault::transfer::Context,
    pub root: PathBuf,
}

impl Io<'_> {
    pub fn store(&self) -> careerbrew_vault::store::Store<'_> {
        self.ctx.store()
    }

    /// `paths.sub("jobs", name)`: the parent folder is made even for a read.
    pub fn jobs(&self, name: &str) -> Option<PathBuf> {
        let dir = self.root.join("jobs");
        std::fs::create_dir_all(&dir).ok()?;
        Some(dir.join(name))
    }

    pub fn read_json(&self, path: &Path) -> Option<Canon> {
        self.ctx
            .store()
            .read_json(path, Canon::Map(Vec::new()), true)
            .ok()
    }

    pub fn read_jsonl(&self, path: &Path) -> Option<Vec<Canon>> {
        self.ctx.store().read_jsonl(path, true).ok()
    }
}

#[derive(Clone, Debug)]
pub enum J {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    List(Vec<J>),
    Map(Vec<(String, J)>),
}

impl J {
    pub fn num(&self) -> f64 {
        match self {
            J::Int(n) => *n as f64,
            J::Float(x) => *x,
            _ => 0.0,
        }
    }

    pub fn str(text: &str) -> J {
        J::Str(text.to_owned())
    }

    pub fn map(pairs: Vec<(&str, J)>) -> J {
        J::Map(pairs.into_iter().map(|(k, v)| (k.to_owned(), v)).collect())
    }

    pub fn get(&self, key: &str) -> Option<&J> {
        match self {
            J::Map(pairs) => pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn canon(&self) -> Canon {
        match self {
            J::Null => Canon::Null,
            J::Bool(b) => Canon::Bool(*b),
            J::Int(n) => Canon::Int((*n).into()),
            J::Float(x) => Canon::Float(*x),
            J::Str(s) => Canon::Str(s.clone()),
            J::List(items) => Canon::List(items.iter().map(J::canon).collect()),
            J::Map(pairs) => Canon::Map(
                pairs
                    .iter()
                    .map(|(k, v)| (Canon::Str(k.clone()), v.canon()))
                    .collect(),
            ),
        }
    }
}

/// `repr(float)` for the plain range; None outside it.
pub fn float_repr(value: f64) -> Option<String> {
    if value == 0.0 {
        return Some(
            if value.is_sign_negative() {
                "-0.0"
            } else {
                "0.0"
            }
            .into(),
        );
    }
    if !value.is_finite() || !(1e-4..1e16).contains(&value.abs()) {
        return None;
    }
    let text = format!("{value}");
    Some(if text.contains('.') {
        text
    } else {
        text + ".0"
    })
}

/// `json.dumps(value, sort_keys=True)` (compact, `indent` None) or with
/// `indent=n`. Strings must be ASCII printable (as every string here is).
pub fn dump(value: &J, indent: Option<usize>, level: usize, out: &mut String) -> Option<()> {
    match value {
        J::Null => out.push_str("null"),
        J::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        J::Int(n) => out.push_str(&n.to_string()),
        J::Float(x) => out.push_str(&float_repr(*x)?),
        J::Str(s) => {
            if !s.bytes().all(|b| (b' '..=b'~').contains(&b)) {
                return None;
            }
            py_string(s, out);
        }
        J::List(items) => {
            if items.is_empty() {
                out.push_str("[]");
                return Some(());
            }
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                sep(out, indent, level + 1, i > 0);
                dump(item, indent, level + 1, out)?;
            }
            close(out, indent, level);
            out.push(']');
        }
        J::Map(pairs) => {
            if pairs.is_empty() {
                out.push_str("{}");
                return Some(());
            }
            let mut sorted: Vec<&(String, J)> = pairs.iter().collect();
            sorted.sort_by(|a, b| a.0.cmp(&b.0));
            out.push('{');
            for (i, (key, item)) in sorted.iter().enumerate() {
                sep(out, indent, level + 1, i > 0);
                py_string(key, out);
                out.push_str(": ");
                dump(item, indent, level + 1, out)?;
            }
            close(out, indent, level);
            out.push('}');
        }
    }
    Some(())
}

pub fn sep(out: &mut String, indent: Option<usize>, level: usize, comma: bool) {
    match indent {
        Some(n) => {
            if comma {
                out.push(',');
            }
            out.push('\n');
            out.push_str(&" ".repeat(n * level));
        }
        None => {
            if comma {
                out.push_str(", ");
            }
        }
    }
}

pub fn close(out: &mut String, indent: Option<usize>, level: usize) {
    if let Some(n) = indent {
        out.push('\n');
        out.push_str(&" ".repeat(n * level));
    }
}

pub fn dumps(value: &J, indent: Option<usize>) -> Option<String> {
    let mut out = String::new();
    dump(value, indent, 0, &mut out)?;
    Some(out)
}

/// `f"{x:g}"` for values whose exponent is in -4..6; None otherwise.
pub fn fmt_g(x: f64) -> Option<String> {
    if x == 0.0 {
        return Some(if x.is_sign_negative() { "-0" } else { "0" }.into());
    }
    if !x.is_finite() {
        return None;
    }
    let sci = format!("{x:.5e}");
    let exp: i32 = sci.split_once('e')?.1.parse().ok()?;
    if !(-4..6).contains(&exp) {
        return None;
    }
    let text = format!("{:.*}", (5 - exp) as usize, x);
    Some(if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        text
    })
}

/// `f"{x:g}"` for every finite value, with an exponent outside -4..6.
pub fn fmt_g_any(x: f64) -> Option<String> {
    if let Some(plain) = fmt_g(x) {
        return Some(plain);
    }
    if !x.is_finite() {
        return None;
    }
    let sci = format!("{x:.5e}");
    let (mantissa, exp) = sci.split_once('e')?;
    let mantissa = mantissa.trim_end_matches('0').trim_end_matches('.');
    let exp: i32 = exp.parse().ok()?;
    let sign = if exp < 0 { '-' } else { '+' };
    Some(format!("{mantissa}e{sign}{:02}", exp.abs()))
}

/// `round(sum(values), n)`: Python's `sum` of nothing is the int 0.
pub fn sum_round(values: impl Iterator<Item = f64>, n: usize) -> J {
    let mut total: Option<f64> = None;
    for v in values {
        total = Some(total.unwrap_or(0.0) + v);
    }
    match total {
        None => J::Int(0),
        Some(t) => J::Float(py_round(t, n)),
    }
}

pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

pub fn civil(z: i64) -> String {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

/// A `YYYY-MM-DD` text as a day number (the shape is already checked).
pub fn day_number(text: &str) -> Option<i64> {
    let y = text.get(0..4)?.parse().ok()?;
    let m = text.get(5..7)?.parse().ok()?;
    let d = text.get(8..10)?.parse().ok()?;
    Some(days_from_civil(y, m, d))
}

pub enum Parsed2 {
    Day(i64),
    /// Python raises: skip the value.
    Bad,
}

/// `date.fromisoformat(text)`: None when Python might parse a form this
/// module does not (refuse).
pub fn py_day(text: &str) -> Option<Parsed2> {
    match when::date(text) {
        Ok(_) => Some(Parsed2::Day(day_number(text)?)),
        Err(e) if e == "not a calendar date" => Some(Parsed2::Bad),
        // Python also reads compact and week forms (`20261130`,
        // `2026-W48-1`): text of that length that starts with a year refuses.
        Err(_)
            if (7..=10).contains(&text.len())
                && text.bytes().take(4).all(|b| b.is_ascii_digit()) =>
        {
            None
        }
        Err(_) => Some(Parsed2::Bad),
    }
}

pub fn today(root: &Path) -> Option<i64> {
    let now = py_now(root)?;
    let local = when::into(&now, when::zone(&zone_name(root)?).ok()?);
    day_number(&when::iso_seconds(&local)[..10])
}

/// `_local_day(stamp)`: the local day of a stored time, None-in-Python as
/// `Some(None)`, a form this module does not read as None (refuse).
pub fn local_day(root: &Path, value: Option<&Canon>) -> Option<Option<i64>> {
    let text = match value {
        None | Some(Canon::Null) => return Some(None),
        Some(Canon::Str(s)) if s.is_empty() => return Some(None),
        Some(Canon::Str(s)) => s.replace('Z', "+00:00"),
        Some(Canon::Bool(false)) => return Some(None),
        Some(Canon::Int(n)) if n.to_string() == "0" => return Some(None),
        Some(Canon::Float(x)) if *x == 0.0 => return Some(None),
        Some(Canon::List(v)) if v.is_empty() => return Some(None),
        Some(Canon::Map(v)) if v.is_empty() => return Some(None),
        _ => return None,
    };
    let (naive, offset) = when::parse(&text).ok()?;
    let zone = when::zone(&zone_name(root)?).ok()?;
    let at = match offset {
        Some(offset) => when::fixed(naive, offset),
        None => when::attach(naive, zone),
    };
    let local = when::into(&at, zone);
    Some(Some(day_number(&when::iso_seconds(&local)[..10])?))
}

pub struct Settings {
    pub started: Option<i64>,
    pub baseline_hours: f64,
    pub baseline_weeks: f64,
    pub cap_hours_week: f64,
    pub hours_per_week: f64,
    /// The last search's counts per stage, set with `--baseline-funnel`.
    pub baseline_funnel: Option<[i64; 4]>,
}

/// `_funnel_counts`: four nonnegative counts in descending stage order.
pub fn funnel_counts(counts: &[i64]) -> Option<[i64; 4]> {
    let counts: [i64; 4] = counts.try_into().ok()?;
    (counts.iter().all(|n| *n >= 0) && counts.windows(2).all(|w| w[0] >= w[1])).then_some(counts)
}

/// A stored funnel that is not four such counts is dropped, as in Python.
fn saved_funnel(value: Option<&Canon>) -> Option<[i64; 4]> {
    let Some(Canon::Map(saved)) = value else {
        return None;
    };
    let counts = FUNNEL
        .iter()
        .map(|stage| match get(saved, stage) {
            Some(Canon::Int(n)) => n.to_string().parse().ok(),
            _ => None,
        })
        .collect::<Option<Vec<i64>>>()?;
    funnel_counts(&counts)
}

pub fn falsy(value: &Canon) -> bool {
    match value {
        Canon::Null => true,
        Canon::Bool(b) => !b,
        Canon::Int(n) => n.to_string() == "0",
        Canon::Float(x) => *x == 0.0,
        Canon::Str(s) => s.is_empty(),
        Canon::List(v) => v.is_empty(),
        Canon::Map(v) => v.is_empty(),
        _ => false,
    }
}

pub fn int_f64(n: &impl ToString) -> Option<f64> {
    let n: i64 = n.to_string().parse().ok()?;
    if n.unsigned_abs() > (1u64 << 53) {
        return None;
    }
    Some(n as f64)
}

pub fn get<'a>(pairs: &'a [(Canon, Canon)], key: &str) -> Option<&'a Canon> {
    pairs
        .iter()
        .find(|(k, _)| matches!(k, Canon::Str(s) if s == key))
        .map(|(_, v)| v)
}

pub fn settings(io: &Io) -> Option<Settings> {
    let raw = io.read_json(&io.jobs("search.json")?)?;
    let pairs = match raw {
        Canon::Map(pairs) => pairs,
        _ => Vec::new(),
    };
    let num = |key: &str, default: f64| -> Option<f64> {
        let Some(value) = get(&pairs, key) else {
            return Some(default);
        };
        if falsy(value) {
            return Some(default);
        }
        let n = match value {
            Canon::Int(n) => int_f64(n)?,
            Canon::Float(x) => *x,
            Canon::Bool(_) => 1.0,
            // `float(text)`: underscores and digits outside ASCII stay with Python.
            Canon::Str(s) if s.is_ascii() && !s.contains('_') => {
                s.trim().parse().unwrap_or(default)
            }
            Canon::List(_) | Canon::Map(_) | Canon::Null => return Some(default),
            _ => return None,
        };
        Some(if n.is_finite() && n > 0.0 { n } else { default })
    };
    let started = match get(&pairs, "started") {
        Some(Canon::Str(s)) => match py_day(s)? {
            Parsed2::Day(d) => Some(d),
            Parsed2::Bad => None,
        },
        Some(Canon::Date(_) | Canon::DateTime(_)) => return None,
        _ => None,
    };
    Some(Settings {
        started,
        baseline_hours: num("baseline_hours", BASELINE_HOURS)?,
        baseline_weeks: num("baseline_weeks", BASELINE_WEEKS)?,
        cap_hours_week: num("cap_hours_week", CAP_HOURS_WEEK)?,
        hours_per_week: num("hours_per_week", HOURS_PER_WEEK)?,
        baseline_funnel: saved_funnel(get(&pairs, "baseline_funnel")),
    })
}

/// One owner-log row: its day (None when Python skips the day) and hours.
pub struct LogRow {
    pub day: Option<i64>,
    pub hours: f64,
}

pub fn log_rows(io: &Io) -> Option<Vec<LogRow>> {
    let mut out = Vec::new();
    for row in io.read_jsonl(&io.jobs("search-hours.jsonl")?)? {
        let Canon::Map(pairs) = row else {
            return None;
        };
        let day = match get(&pairs, "day") {
            None | Some(Canon::Null) => None,
            Some(Canon::Str(s)) => match py_day(s)? {
                Parsed2::Day(d) => Some(d),
                Parsed2::Bad => None,
            },
            _ => return None,
        };
        let hours = match get(&pairs, "hours") {
            None => 0.0,
            Some(v) if falsy(v) => 0.0,
            Some(Canon::Int(n)) => int_f64(n)?,
            Some(Canon::Float(x)) => *x,
            // Python skips a row whose hours are `true`.
            Some(Canon::Bool(_)) => 0.0,
            _ => return None,
        };
        if (0.05..=16.0).contains(&hours) {
            out.push(LogRow { day, hours });
        }
    }
    Some(out)
}

pub struct App {
    pub day: Option<i64>,
    pub stage: Option<String>,
    pub company: String,
}

pub fn applications(io: &Io) -> Option<Vec<App>> {
    applications_with(io, application_text)
}

/// The profession route reads company names with Python's whitespace rules.
pub fn applications_utf8(io: &Io) -> Option<Vec<App>> {
    applications_with(io, |_| true)
}

fn applications_with(io: &Io, accepts_company: impl Fn(&str) -> bool) -> Option<Vec<App>> {
    let rows = io
        .read_jsonl(&io.jobs("applications.jsonl")?)?
        .into_iter()
        .map(|row| match row {
            Canon::Map(pairs) => Some(pairs),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;
    application_metrics_with(&io.root, &rows, accepts_company)
}

pub(crate) fn application_metrics(root: &Path, rows: &[Vec<(Canon, Canon)>]) -> Option<Vec<App>> {
    application_metrics_with(root, rows, application_text)
}

fn application_metrics_with(
    root: &Path,
    rows: &[Vec<(Canon, Canon)>],
    accepts_company: impl Fn(&str) -> bool,
) -> Option<Vec<App>> {
    rows.iter()
        .map(|row| {
            let day = local_day(root, get(row, "at"))?;
            let stage = match get(row, "stage") {
                Some(Canon::Str(s)) => Some(s.clone()),
                _ => None,
            };
            let company = match get(row, "company") {
                None => String::new(),
                Some(v) if falsy(v) => String::new(),
                Some(Canon::Str(s)) if accepts_company(s) => company_key(s),
                _ => return None,
            };
            Some(App {
                day,
                stage,
                company,
            })
        })
        .collect()
}

/// `strategy.application_rows()`: the `jobs log` rows, then the rows of the
/// career-ops tracker (issue 715).
pub fn tracked_applications(io: &Io) -> Option<Vec<App>> {
    let mut apps = applications(io)?;
    if !tracker_paths(&io.root).iter().any(|file| file.is_file()) {
        return Some(apps);
    }
    let reports = report_files_utf8(&io.root)?;
    for row in tracker_stages_text(&io.root, &reports)? {
        if !application_text(&row.company) {
            return None;
        }
        apps.push(App {
            day: local_day(&io.root, Some(&Canon::Str(row.at)))?,
            stage: Some(row.stage),
            company: company_key(&row.company),
        });
    }
    Some(apps)
}

/// `funnel(since, before)`: companies that reached each stage.
pub fn funnel(apps: &[App], since: Option<i64>, before: Option<i64>) -> [i64; 4] {
    let mut reached: Vec<(&str, [bool; 4])> = Vec::new();
    for a in apps {
        let Some(d) = a.day else { continue };
        if since.is_some_and(|s| d < s) || before.is_some_and(|b| d >= b) {
            continue;
        }
        let Some(stage) = a.stage.as_deref() else {
            continue;
        };
        if a.company.is_empty() || !STAGES.contains(&stage) {
            continue;
        }
        let at = match reached.iter().position(|(c, _)| *c == a.company) {
            Some(i) => i,
            None => {
                reached.push((&a.company, [true, false, false, false]));
                reached.len() - 1
            }
        };
        if let Some(i) = FUNNEL.iter().position(|s| *s == stage) {
            for flag in reached[at].1.iter_mut().take(i + 1) {
                *flag = true;
            }
        }
    }
    let mut out = [0i64; 4];
    for (_, flags) in &reached {
        for (i, f) in flags.iter().enumerate() {
            out[i] += i64::from(*f);
        }
    }
    out
}

/// `_first_reached(since)`: per company, the first day on or after `since`
/// it reached each funnel stage, a later stage counting as reaching the
/// earlier ones. Issue 830: a week row counts a stage only in that week.
pub fn first_reached(apps: &[App], since: i64) -> Vec<[Option<i64>; 4]> {
    let mut first: Vec<(&str, [Option<i64>; 4])> = Vec::new();
    for a in apps {
        let Some(d) = a.day else { continue };
        let Some(stage) = a.stage.as_deref() else {
            continue;
        };
        if d < since || a.company.is_empty() || !STAGES.contains(&stage) {
            continue;
        }
        let at = match first.iter().position(|(c, _)| *c == a.company) {
            Some(i) => i,
            None => {
                first.push((&a.company, [None; 4]));
                first.len() - 1
            }
        };
        let upto = FUNNEL.iter().position(|s| *s == stage).unwrap_or(0);
        for slot in first[at].1.iter_mut().take(upto + 1) {
            if slot.is_none_or(|old| d < old) {
                *slot = Some(d);
            }
        }
    }
    first.into_iter().map(|(_, days)| days).collect()
}

/// The week row's counts: companies that first reached each stage in [lo, hi).
pub fn week_funnel(first: &[[Option<i64>; 4]], lo: i64, hi: i64) -> [i64; 4] {
    let mut out = [0i64; 4];
    for days in first {
        for (i, d) in days.iter().enumerate() {
            out[i] += i64::from(d.is_some_and(|d| lo <= d && d < hi));
        }
    }
    out
}

pub fn funnel_json(f: [i64; 4]) -> J {
    J::map(FUNNEL.iter().zip(f).map(|(k, v)| (*k, J::Int(v))).collect())
}

/// What `search.compute()` reads beside the hour log and applications.
#[derive(Default)]
pub struct Extras {
    /// `(source, day, hours)` of each timed row, in `hour_rows` order.
    pub(crate) timed: Vec<(&'static str, i64, f64)>,
    pub(crate) drills: Vec<(i64, f64)>,
    pub(crate) reviews: Vec<(i64, f64)>,
    pub(crate) plan: Option<Plan>,
}

/// `plan_target()`: the saved job-switch plan's own target.
pub struct Plan {
    pub(crate) hours: f64,
    pub(crate) weeks: f64,
    pub(crate) start: i64,
    /// First day after the last dated week.
    pub(crate) end: i64,
    pub(crate) pace: f64,
}

const STUDY: &str = "tutor/study-log.jsonl";
const TIMED: [(&str, &str); 5] = [
    ("cards", "tutor/card-reviews.jsonl"),
    ("drills", "tutor/attempts.jsonl"),
    ("exercises", "tutor/exercise-attempts.jsonl"),
    ("lessons", "teach/steps.jsonl"),
    ("drills", STUDY),
];

/// `float(row.get("score") or 0)`.
fn score(value: Option<&Canon>) -> Option<f64> {
    match value {
        None | Some(Canon::Null) | Some(Canon::Bool(false)) => Some(0.0),
        Some(Canon::Bool(true)) => Some(1.0),
        Some(Canon::Int(n)) => n.to_string().parse().ok(),
        Some(Canon::Float(x)) if x.is_finite() => Some(*x),
        _ => None,
    }
}

/// `cards.all_cards()`: the ids of every private and public card.
fn known_cards(io: &Io, public: &Path) -> Option<Vec<String>> {
    let mut known = Vec::new();
    let mut mine = Vec::new();
    let folder = std::path::Path::join(&io.root, "tutor").join("decks");
    let mut files = Vec::new();
    if folder.is_dir() {
        for entry in std::fs::read_dir(&folder).ok()? {
            let path = entry.ok()?.path();
            if path.extension().is_some_and(|ext| ext == "yaml") {
                files.push(path);
            }
        }
    }
    files.sort();
    for file in files {
        let deck = match io.store().read_yaml(&file, Canon::Null, true).ok()? {
            Canon::Null => continue,
            Canon::Map(deck) => deck,
            _ => return None,
        };
        let cards = match get(&deck, "cards") {
            None => continue,
            Some(Canon::List(cards)) => cards,
            _ => return None,
        };
        for card in cards {
            let Canon::Map(card) = card else { return None };
            let (Some(Canon::Str(id)), Some(Canon::Str(question))) =
                (get(card, "id"), get(card, "question"))
            else {
                return None;
            };
            known.push(id.clone());
            mine.extend(careerbrew_tutor::public::lookup_keys(question));
        }
    }
    for card in careerbrew_tutor::public::load_linked(&io.root, public).ok()? {
        let question = card.get("question")?.as_str()?;
        let shared = careerbrew_tutor::public::comparison_keys(
            question,
            careerbrew_tutor::strings(card.get("match")),
        )
        .iter()
        .any(|key| mine.contains(key));
        if !shared {
            known.push(card.get("id")?.as_str()?.to_owned());
        }
    }
    Some(known)
}

/// None: a practice file cannot be read, or a row has a shape Python would
/// stop on. `public` is the public card folder.
pub(crate) fn practice(io: &Io, public: &Path) -> Option<Extras> {
    let mut out = Extras::default();
    let mut known: Option<Vec<String>> = None;
    for (source, file) in TIMED {
        let path = std::path::Path::join(&io.root, file);
        if !path.exists() {
            continue;
        }
        // A study session has at most one open ask. Card time is already in reviews.
        let mut open = None;
        for row in io.read_jsonl(&path)? {
            let Canon::Map(row) = row else { return None };
            if file == STUDY {
                let Canon::Str(id) = get(&row, "id")? else {
                    return None;
                };
                let Canon::Str(kind) = get(&row, "kind")? else {
                    return None;
                };
                match kind.as_str() {
                    "ask" if open.is_none() => {
                        let Canon::Str(item) = get(&row, "item")? else {
                            return None;
                        };
                        let screen = match item.split_once(':')? {
                            ("screen", key) if !key.is_empty() => true,
                            ("card", key) if !key.is_empty() => false,
                            _ => return None,
                        };
                        open = Some((id.clone(), screen));
                        continue;
                    }
                    "close" | "answer" => {
                        let (asked, screen) = open.take()?;
                        if &asked != id {
                            return None;
                        }
                        if kind == "close" || !screen {
                            continue;
                        }
                    }
                    _ => return None,
                }
            }
            if source == "lessons"
                && (!matches!(get(&row, "kind"), Some(Canon::Str(k)) if k == "lesson")
                    || matches!(get(&row, "outcome"), Some(Canon::Str(s)) if s == "skipped"))
            {
                continue;
            }
            let day = local_day(&io.root, get(&row, "at"))?;
            let seconds = match get(&row, "seconds") {
                Some(Canon::Int(n)) => n.to_string().parse::<f64>().ok(),
                Some(Canon::Float(x)) => Some(*x),
                _ => None,
            };
            if let (Some(day), Some(sec)) = (day, seconds) {
                if sec > 0.0 && sec <= 14_400.0 {
                    out.timed.push((source, day, sec / 3600.0));
                }
            }
            let Some(day) = day else { continue };
            if source == "drills" && file != STUDY {
                out.drills.push((day, score(get(&row, "score"))?));
            }
            if source == "cards" {
                let card = match get(&row, "card") {
                    Some(Canon::Str(card)) => Some(card.clone()),
                    Some(Canon::List(_) | Canon::Map(_)) => return None,
                    _ => None,
                };
                if known.is_none() {
                    known = Some(known_cards(io, public)?);
                }
                // Python reads a rating only for a card it knows.
                if card.is_some_and(|card| known.as_ref().is_some_and(|k| k.contains(&card))) {
                    let Some(Canon::Str(rating)) = get(&row, "rating") else {
                        return None;
                    };
                    out.reviews
                        .push((day, f64::from(u8::from(rating != "again"))));
                }
            }
        }
    }
    Some(out)
}

/// `_practice(rows, key, end, days)`.
fn practiced(rows: &[(i64, f64)], end: i64, days: i64) -> (Option<f64>, i64) {
    let scores: Vec<f64> = rows
        .iter()
        .filter(|(day, _)| end - days < *day && *day <= end)
        .map(|(_, value)| *value)
        .collect();
    if scores.is_empty() {
        return (None, 0);
    }
    let mean = scores.iter().sum::<f64>() / scores.len() as f64;
    (Some(py_round(mean, 3)), scores.len() as i64)
}

/// Python's `_day(str(value)[:10])`. `Some(None)` is a date it rejects; None
/// is a spelling only Python reads (compact or week dates).
fn plan_day(value: Option<&serde_json::Value>) -> Option<Option<i64>> {
    let text = match value {
        Some(serde_json::Value::String(text)) => text.chars().take(10).collect::<String>(),
        Some(serde_json::Value::Number(n)) => n.to_string().chars().take(10).collect(),
        _ => return Some(None),
    };
    let b = text.as_bytes();
    let dashed = b.len() == 10
        && b.iter().enumerate().all(|(i, c)| match i {
            4 | 7 => *c == b'-',
            _ => c.is_ascii_digit(),
        });
    if dashed {
        return Some(day_number(&text).filter(|day| civil(*day) == text));
    }
    if b.len() >= 4 && b[..4].iter().all(u8::is_ascii_digit) {
        return None;
    }
    Some(None)
}

/// `_load(page)`: a version 1 object, `Some(None)` for a broken one.
fn plan_file(io: &Io, page: &Path) -> Option<Option<serde_json::Map<String, serde_json::Value>>> {
    let text = io
        .store()
        .read_text(page, None, false)
        .ok()?
        .unwrap_or_default();
    let text: String = text.chars().take(2_000_000).collect();
    let text = if text.is_empty() { "null" } else { &text };
    let data: serde_json::Value = match serde_json::from_str(text) {
        Ok(data) => data,
        // Python also reads NaN and Infinity.
        Err(_) if text.contains("NaN") || text.contains("Infinity") => return None,
        Err(_) => return Some(None),
    };
    let serde_json::Value::Object(data) = data else {
        return Some(None);
    };
    let one = data
        .get("version")
        .is_some_and(|v| v.as_f64() == Some(1.0) || *v == serde_json::Value::Bool(true));
    Some(one.then_some(data))
}

fn plan_weeks(data: &serde_json::Map<String, serde_json::Value>) -> &[serde_json::Value] {
    data.get("weeks")
        .and_then(serde_json::Value::as_array)
        .map_or(&[], Vec::as_slice)
}

/// The newest job-switch file in `out/reports/`, with the study plan of an
/// older one when it has none. `None` inside: no version 1 object to read.
/// The flag: some file is named like a job-switch file.
type SwitchPage = (bool, Option<serde_json::Map<String, serde_json::Value>>);

fn switch_page(io: &Io) -> Option<SwitchPage> {
    let folder = std::path::Path::join(&io.root, "out").join("reports");
    let mut files = Vec::new();
    let mut named = false;
    if folder.is_dir() {
        for entry in std::fs::read_dir(&folder).ok()? {
            let path = entry.ok()?.path();
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let Some(day) = name
                .strip_prefix("job-switch-")
                .and_then(|n| n.strip_suffix(".json"))
                .filter(|d| {
                    d.len() == 10
                        && d.bytes().enumerate().all(|(i, c)| match i {
                            4 | 7 => c == b'-',
                            _ => c.is_ascii_digit(),
                        })
                })
            else {
                continue;
            };
            named = true;
            if day_number(day).is_some_and(|n| civil(n) == day) {
                files.push((day.to_owned(), path));
            }
        }
    }
    files.sort();
    let Some((_, page)) = files.pop() else {
        return Some((named, None));
    };
    let Some(mut data) = plan_file(io, &page)? else {
        return Some((named, None));
    };
    if plan_weeks(&data).is_empty() {
        for (_, older) in files.iter().rev() {
            if let Some(old) = plan_file(io, older)? {
                if !plan_weeks(&old).is_empty() {
                    data = old;
                    break;
                }
            }
        }
    }
    Some((named, Some(data)))
}

/// One dated week of the saved job-switch plan.
pub struct SwitchWeek {
    pub day: i64,
    pub week: i64,
    pub hours: serde_json::Number,
    /// The stage words, one space apart.
    pub stage: String,
}

/// The dated weeks `jobs plan` builds from, by date. `Some(None)`: no
/// job-switch file. `Some(Some(None))`: a plan with no usable dated weeks.
pub fn switch_weeks(io: &Io) -> Option<Option<Option<Vec<SwitchWeek>>>> {
    let (named, data) = switch_page(io)?;
    let Some(data) = data else {
        return Some(named.then_some(None));
    };
    let mut weeks: Vec<SwitchWeek> = Vec::new();
    for row in plan_weeks(&data) {
        let day = match row.as_object() {
            Some(row) => plan_day(row.get("date"))?,
            None => None,
        };
        let number = row.get("week").and_then(serde_json::Value::as_i64);
        let hours = match row.get("hours") {
            Some(serde_json::Value::Number(n))
                if n.as_f64().is_some_and(|h| h.is_finite() && h > 0.0) =>
            {
                Some(n.clone())
            }
            _ => None,
        };
        let (Some(day), Some(week), Some(hours)) = (day, number, hours) else {
            return Some(Some(None));
        };
        if weeks.iter().any(|w| w.week == week) {
            return Some(Some(None));
        }
        let stage = match row.get("stage") {
            Some(serde_json::Value::String(text)) => {
                text.split_whitespace().collect::<Vec<_>>().join(" ")
            }
            _ => String::new(),
        };
        weeks.push(SwitchWeek {
            day,
            week,
            hours,
            stage,
        });
    }
    weeks.sort_by_key(|w| w.day);
    Some(Some((!weeks.is_empty()).then_some(weeks)))
}

/// `search.plan_target()`. `Some(None)`: no saved plan sets a target. None:
/// a plan file cannot be read.
fn plan_target(io: &Io, today: i64) -> Option<Option<Plan>> {
    let Some(data) = switch_page(io)?.1 else {
        return Some(None);
    };
    let mut weeks: Vec<(i64, i64, f64)> = Vec::new();
    for row in plan_weeks(&data) {
        let start = match row.as_object() {
            Some(row) => plan_day(row.get("date"))?,
            None => None,
        };
        let number = row.get("week").and_then(serde_json::Value::as_i64);
        let hours = row
            .get("hours")
            .and_then(serde_json::Value::as_f64)
            .filter(|h| h.is_finite() && *h > 0.0);
        // A broken, repeated or hourless week: the target stays 3x.
        let (Some(start), Some(number), Some(hours)) = (start, number, hours) else {
            return Some(None);
        };
        if weeks.iter().any(|w| w.1 == number) {
            return Some(None);
        }
        weeks.push((start, number, hours));
    }
    weeks.sort_by_key(|w| w.0);
    let Some(first) = weeks.first().copied() else {
        return Some(None);
    };
    let pace = weeks.iter().rfind(|w| w.0 <= today).unwrap_or(&first).2;
    Some(Some(Plan {
        hours: py_round(weeks.iter().map(|w| w.2).sum(), 1),
        weeks: weeks.len() as f64,
        start: first.0,
        end: weeks.last()?.0 + 7,
        pace,
    }))
}

/// The plan stages that send applications or follow them.
const APPLICATION_STAGES: [&str; 6] = [
    "warm-up",
    "applications",
    "top pick",
    "stretch",
    "interview loops",
    "negotiation",
];

/// The day of the saved plan's first application week (issue 1103).
/// `Ok(None)`: no plan names one. `Err`: why the fixed weeks stay. It never
/// refuses: a page that can show a damaged plan must not stop at this line.
fn application_day(io: &Io) -> Result<Option<i64>, &'static str> {
    const UNREAD: &str = "the newest job-switch file cannot be read";
    let (named, data) = switch_page(io).ok_or(UNREAD)?;
    let Some(data) = data else {
        return if named { Err(UNREAD) } else { Ok(None) };
    };
    let mut first: Option<i64> = None;
    for row in plan_weeks(&data) {
        let Some(stage) = row.get("stage").and_then(serde_json::Value::as_str) else {
            continue;
        };
        let stage = stage.split_whitespace().collect::<Vec<_>>().join(" ");
        if !APPLICATION_STAGES.contains(&stage.to_lowercase().as_str()) {
            continue;
        }
        let day = plan_day(row.get("date"))
            .flatten()
            .ok_or("an application week has no readable date")?;
        first = Some(first.map_or(day, |first| first.min(day)));
    }
    Ok(first)
}

/// A folder with a saved job-switch plan: Command center's view of it
/// (`center.switch`) stays Python.
pub fn switch_blank(root: &Path) -> Option<()> {
    let dir = root.join("out").join("reports");
    if !dir.exists() {
        return Some(());
    }
    for entry in std::fs::read_dir(&dir).ok()? {
        let name = entry.ok()?.file_name();
        let name = name.to_str()?;
        if name.starts_with("job-switch-") && name.ends_with(".json") {
            return None;
        }
    }
    Some(())
}

/// `_started()`: the set day, else the first logged day, else today.
pub fn started(s: &Settings, rows: &[LogRow], today: i64) -> i64 {
    if let Some(d) = s.started {
        return d;
    }
    rows.iter().filter_map(|r| r.day).fold(today, i64::min)
}

/// Weekly comparisons keep numeric values. A page must also check the sample size.
pub fn observed_value<'a>(data: &'a J, name: &str) -> Option<&'a J> {
    let measure = data.get("comparisons")?.get(name)?;
    if matches!(measure.get("samples"), Some(J::Int(0))) {
        return None;
    }
    data.get("values")?
        .get(name)
        .filter(|v| !matches!(v, J::Null))
}

pub fn ratio(n: i64, d: i64) -> f64 {
    if d == 0 {
        0.0
    } else {
        py_round(n as f64 / d as f64, 3)
    }
}

pub fn pct(value: f64, base: f64) -> f64 {
    if base == 0.0 {
        0.0
    } else {
        py_round((value - base) / base * 100.0, 1)
    }
}

/// The practice rows and the plan target. None: one of those files cannot
/// be read.
pub fn inputs(io: &Io, public: &Path) -> Option<Extras> {
    let mut extras = practice(io, public)?;
    extras.plan = plan_target(io, today(&io.root)?)?;
    Some(extras)
}

/// `search.compute(day)["values"]["hours-week"]`: the search hours in the
/// seven days that end on `day` (a day number).
pub fn hours_week(io: &Io, public: &Path, day: i64) -> Option<f64> {
    let extras = practice(io, public)?;
    let s = settings(io)?;
    let logs = log_rows(io)?;
    let since = started(&s, &logs, day);
    let logged = logs.iter().filter_map(|r| Some((r.day?, r.hours)));
    let timed = extras.timed.iter().map(|(_, at, hours)| (*at, *hours));
    let rows = logged
        .chain(timed)
        .filter(|(at, _)| *at >= since && *at <= day)
        .collect::<Vec<_>>();
    let week = sum_round(rows.iter().filter(|r| r.0 > day - 7).map(|r| r.1), 2);
    Some(week.num())
}

/// `search.compute()`.
pub fn compute(io: &Io, public: &Path) -> Option<J> {
    let extras = inputs(io, public)?;
    compute_with_applications(io, tracked_applications(io)?, &extras)
}

pub(crate) fn compute_with_applications(io: &Io, apps: Vec<App>, extras: &Extras) -> Option<J> {
    let s = settings(io)?;
    let today = today(&io.root)?;
    let logs = log_rows(io)?;
    let since = started(&s, &logs, today);
    let mut rows: Vec<(i64, f64)> = logs
        .iter()
        .filter_map(|r| Some((r.day?, r.hours)))
        .filter(|(d, _)| *d >= since && *d <= today)
        .collect();
    let logged = sum_round(rows.iter().map(|r| r.1), 2);
    let timed: Vec<&(&str, i64, f64)> = extras
        .timed
        .iter()
        .filter(|(_, day, _)| since <= *day && *day <= today)
        .collect();
    rows.extend(timed.iter().map(|(_, day, hours)| (*day, *hours)));
    let source = |name: &str| sum_round(timed.iter().filter(|t| t.0 == name).map(|t| t.2), 2);
    let (drill, drills) = practiced(&extras.drills, today, 14);
    let (recall, reviewed) = practiced(&extras.reviews, today, 30);
    let total = sum_round(rows.iter().map(|r| r.1), 2);
    let week = sum_round(rows.iter().filter(|r| r.0 > today - 7).map(|r| r.1), 2);
    let before = today + 1;
    let f = funnel(&apps, Some(since), Some(before));
    let offer_day = apps
        .iter()
        .filter(|a| a.stage.as_deref() == Some("offer") && !a.company.is_empty())
        .filter_map(|a| a.day)
        .filter(|d| *d >= since && *d < before)
        .min();
    let weeks_elapsed = py_round((today - since + 1).max(0) as f64 / 7.0, 2);
    let weeks_to_offer = match offer_day {
        Some(o) => py_round((o - since + 1) as f64 / 7.0, 2),
        None => weeks_elapsed,
    };
    let hours_per_offer = if f[3] > 0 {
        J::Float(py_round(total.num() / f[3] as f64, 2))
    } else {
        total.clone()
    };
    let span = today - since + 1;
    let n_weeks = if span <= 0 { 0 } else { (span + 6) / 7 };
    let mut weeks = Vec::new();
    let mut week_hours = Vec::new();
    let first = first_reached(&apps, since);
    for i in 0..n_weeks {
        let lo = since + 7 * i;
        let hi = (lo + 7).min(before);
        let wf = week_funnel(&first, lo, hi);
        let hours = sum_round(
            rows.iter().filter(|r| lo <= r.0 && r.0 < hi).map(|r| r.1),
            2,
        );
        week_hours.push(hours.num());
        weeks.push(J::map(vec![
            ("week", J::Int(i + 1)),
            ("from", J::Str(civil(lo))),
            ("hours", hours),
            ("applied", J::Int(wf[0])),
            ("screen", J::Int(wf[1])),
            ("onsite", J::Int(wf[2])),
            ("offer", J::Int(wf[3])),
        ]));
    }
    let values = J::map(vec![
        ("hours-per-offer", hours_per_offer.clone()),
        ("weeks-to-offer", J::Float(weeks_to_offer)),
        ("hours-total", total.clone()),
        ("hours-week", week.clone()),
        ("applied-to-screen", J::Float(ratio(f[1], f[0]))),
        ("screen-to-onsite", J::Float(ratio(f[2], f[1]))),
        ("onsite-to-offer", J::Float(ratio(f[3], f[2]))),
        ("drill-score", J::Float(drill.unwrap_or(0.0))),
        ("card-retention", J::Float(recall.unwrap_or(0.0))),
    ]);
    let (bh, bw) = (s.baseline_hours, s.baseline_weeks);
    let has_offer = offer_day.is_some();
    let plan = extras.plan.as_ref();
    let target_weeks = plan.map_or_else(|| py_round(bw / TARGET_FACTOR, 1), |p| p.weeks);
    let target_hours = plan.map_or_else(|| py_round(bh / TARGET_FACTOR, 1), |p| p.hours);
    let pivot_weeks = py_round(bw / PIVOT_FACTOR, 1).max(target_weeks);
    let pivot_hours = py_round(bh / PIVOT_FACTOR, 1).max(target_hours);
    let named = if plan.is_some() { "saved plan's" } else { "3x" };
    let target_week = plan.map(|p| ((p.end - since).div_euclid(7) + 1).max(1));
    // The baseline clock starts at search start. Pause it for gaps inside
    // the plan, keeping both the warning date and its search week aligned.
    let gap_days = plan.map_or(0, |p| (p.end - p.start - 7 * p.weeks as i64).max(0));
    let baseline_days = (pivot_weeks * 7.0).floor() as i64;
    let pivot_after_days = match plan {
        Some(p) if pivot_weeks == target_weeks => p.end - since,
        Some(p) if gap_days > 0 => baseline_days.saturating_add(gap_days).max(p.end - since),
        _ => baseline_days,
    };
    let pivot_week = (pivot_after_days.div_euclid(7) + 1).max(1);
    let week_why = if plan.is_some() && pivot_weeks == target_weeks {
        format!("past the {named} pivot")
    } else {
        "under 2x better".into()
    };
    let hours_why = if pivot_hours > py_round(bh / PIVOT_FACTOR, 1) {
        format!("past the {named} pivot")
    } else {
        "under 2x better".into()
    };
    let missed_target = plan.map_or(weeks_elapsed > target_weeks, |p| today >= p.end);
    let whole = &week_hours[..week_hours.len().saturating_sub(1)];
    let over: Vec<bool> = whole.iter().map(|h| *h > s.cap_hours_week).collect();
    let hours = total.num();
    // Issue 1103: the funnel windows count from the first application week,
    // with the starter plan's gaps (applications from week 3, lines at 6 and 10).
    let (applying, damaged) = match application_day(io) {
        Ok(day) => (day, String::new()),
        Err(why) => (None, format!(" (fixed weeks: {why})")),
    };
    let applying = applying.map(|day| (day - since).div_euclid(7).max(0) + 1);
    let screens_from = applying.map_or(6, |week| week + 3);
    let onsite_from = applying.map_or(10, |week| week + 7);
    let rules = [
        ("over-cap", 1, format!("two weeks in a row over {} h: cut scope, do not add hours", fmt_g(s.cap_hours_week)?), over.windows(2).any(|w| w[0] && w[1])),
        ("few-screens", screens_from, format!("by week {screens_from}, 10+ applications but under 1 screen per 5: change positioning or ask for referrals{damaged}"), n_weeks >= screens_from && f[0] >= 10 && f[1] * 5 < f[0]),
        ("no-onsite", onsite_from, format!("by week {onsite_from}, no onsite: change the target list or the loop prep{damaged}"), n_weeks >= onsite_from && f[2] == 0),
        ("past-target", target_week.unwrap_or(target_weeks as i64 + 1), format!("past week {} with no offer: the {named} target is missed", fmt_g(target_weeks)?), !has_offer && missed_target),
        ("past-pivot", pivot_week, format!("past week {} with no offer: {week_why}, pivot the approach", fmt_g(pivot_weeks)?), !has_offer && today - since >= pivot_after_days),
        ("past-target-hours", 1, format!("over {} h with no offer: the {named} hours target is missed", fmt_g_any(target_hours)?), !has_offer && hours > target_hours),
        ("past-pivot-hours", 1, format!("over {} h with no offer: {hours_why}, pivot the approach", fmt_g_any(pivot_hours)?), !has_offer && hours > pivot_hours),
    ];
    let mut lines = Vec::new();
    let mut any = false;
    let mut pivot = false;
    for (id, from, rule, crossed) in rules {
        any |= crossed;
        pivot |= crossed && PIVOT_LINES.contains(&id);
        lines.push(J::map(vec![
            ("id", J::str(id)),
            ("from_week", J::Int(from)),
            ("rule", J::Str(rule)),
            ("tripped", J::Bool(crossed)),
        ]));
    }
    // The planned pace never passes the weekly limit, as in Python.
    let pace = plan
        .map_or(s.hours_per_week, |p| p.pace)
        .min(s.cap_hours_week);
    let comparison = |base: J, target: f64, pivot: f64, line: &str| {
        J::map(vec![
            ("baseline", base),
            ("target", J::Float(target)),
            ("pivot", J::Float(pivot)),
            ("line", J::str(line)),
        ])
    };
    // Saved plans and the no-offer warnings use whole-search hours. Only
    // normalize the comparison, and never infer a divisor from old logs.
    let saved_offers = if has_offer {
        s.baseline_funnel.map_or(0, |counts| counts[3])
    } else {
        0
    };
    let divisor = saved_offers.max(1) as f64;
    let per_offer = bh / divisor;
    let mut offer_cost = vec![
        ("baseline", J::Float(per_offer)),
        ("target", J::Float(target_hours / divisor)),
        ("pivot", J::Float(pivot_hours / divisor)),
        ("line", J::str("past-pivot-hours")),
    ];
    if saved_offers > 0 {
        offer_cost.push(("unit", J::str("hours per offer")));
    }
    let mut comparisons = vec![
        (
            "hours-total",
            comparison(J::Float(bh), target_hours, pivot_hours, "past-pivot-hours"),
        ),
        ("hours-per-offer", J::map(offer_cost)),
        (
            "weeks-to-offer",
            comparison(J::Float(bw), target_weeks, pivot_weeks, "past-pivot"),
        ),
        (
            "hours-week",
            comparison(
                J::Float(py_round(bh / bw, 3)),
                pace,
                s.cap_hours_week,
                "over-cap",
            ),
        ),
    ];
    let prior = s
        .baseline_funnel
        .unwrap_or_else(|| funnel(&apps, None, Some(since.min(before))));
    for (name, index, target, pivot, id) in [
        ("applied-to-screen", Some(0usize), 0.25, 0.2, "few-screens"),
        (
            "screen-to-onsite",
            Some(1),
            0.5,
            0.25,
            "low-screen-to-onsite",
        ),
        ("onsite-to-offer", Some(2), 0.5, 0.25, "low-onsite-to-offer"),
        ("drill-score", None, 0.7, 0.3, "low-drill-score"),
        ("card-retention", None, 0.8, 0.6, "low-card-retention"),
    ] {
        let day_before = since - 1;
        let seen = match name {
            "drill-score" => Some((practiced(&extras.drills, day_before, 14).0, drills, drill)),
            "card-retention" => Some((
                practiced(&extras.reviews, day_before, 30).0,
                reviewed,
                recall,
            )),
            _ => None,
        };
        let base = match seen {
            Some((history, _, _)) => history.map_or(J::Null, J::Float),
            None => index
                .filter(|&i| prior[i] > 0)
                .map_or(J::Null, |i| J::Float(ratio(prior[i + 1], prior[i]))),
        };
        let mut measure = comparison(base, target, pivot, id);
        if let J::Map(fields) = &mut measure {
            let samples = seen.map_or_else(|| index.map_or(0, |i| f[i]), |s| s.1);
            fields.push(("samples".into(), J::Int(samples)));
        }
        comparisons.push((name, measure));
        if id != "few-screens" {
            let value = match seen {
                Some((_, samples, value)) => (samples > 0).then(|| value.unwrap_or(0.0)),
                None => index.filter(|&i| f[i] > 0).map(|i| ratio(f[i + 1], f[i])),
            };
            let crossed = n_weeks >= 6 && value.is_some_and(|value| value < pivot);
            any |= crossed;
            lines.push(J::map(vec![
                ("id", J::str(id)),
                ("from_week", J::Int(6)),
                (
                    "rule",
                    J::Str(format!(
                        "from week 6, {name} below {pivot} with observations"
                    )),
                ),
                ("tripped", J::Bool(crossed)),
            ]));
        }
    }
    let status = if has_offer {
        "offer"
    } else if pivot {
        "pivot"
    } else if !any {
        "on-track"
    } else {
        "watch"
    };
    let change = |v: f64| {
        if has_offer {
            J::Float(pct(v, per_offer))
        } else {
            J::Null
        }
    };
    let weeks_change = if has_offer {
        J::Float(pct(weeks_to_offer, bw))
    } else {
        J::Null
    };
    Some(J::map(vec![
        ("started", J::Str(civil(since))),
        ("set", J::Bool(s.started.is_some())),
        ("today", J::Str(civil(today))),
        ("weeks_elapsed", J::Float(weeks_elapsed)),
        (
            "pace",
            J::map(vec![
                ("plan", J::Float(pace)),
                ("cap", J::Float(s.cap_hours_week)),
            ]),
        ),
        ("offers", J::Int(f[3])),
        ("funnel", funnel_json(f)),
        ("baseline_funnel", funnel_json(prior)),
        ("values", values),
        ("comparisons", J::map(comparisons)),
        (
            "baseline",
            J::map(vec![
                ("hours", J::Float(bh)),
                ("weeks", J::Float(bw)),
                ("target_hours", J::Float(target_hours)),
                ("target_weeks", J::Float(target_weeks)),
                (
                    "target_source",
                    J::str(if plan.is_some() { "plan" } else { "factor" }),
                ),
                ("pivot_hours", J::Float(pivot_hours)),
                ("pivot_weeks", J::Float(pivot_weeks)),
            ]),
        ),
        (
            "change_pct",
            J::map(vec![
                ("hours-per-offer", change(hours_per_offer.num())),
                ("weeks-to-offer", weeks_change),
                (
                    "hours-week",
                    if span >= 7 {
                        J::Float(pct(week.num(), bh / bw))
                    } else {
                        J::Null
                    },
                ),
            ]),
        ),
        (
            "used_pct",
            J::map(vec![
                ("hours", J::Float(py_round(hours / bh * 100.0, 1))),
                ("weeks", J::Float(py_round(weeks_elapsed / bw * 100.0, 1))),
            ]),
        ),
        (
            "sources",
            J::map(vec![
                ("log", logged),
                ("cards", source("cards")),
                ("drills", source("drills")),
                ("exercises", source("exercises")),
                ("lessons", source("lessons")),
            ]),
        ),
        ("weeks", J::List(weeks)),
        ("lines", J::List(lines)),
        ("status", J::str(status)),
    ]))
}
